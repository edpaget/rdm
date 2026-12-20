//! `POST /ops/{name}`: the host's plan-repo operations over HTTP, under an
//! explicit policy.
//!
//! The route serves only the host's own operations (`repo.*`, `session.*`,
//! `remote.*`), each one top-level call over the request's store — the
//! store pinned to the server's own changeset, the one every HTTP mutation
//! journals to and `X-Rdm-Changeset` names. Which of them a remote caller
//! may run, and with which inputs, is the allowlist below ([`policy`]), not
//! an operation hint: security by a stated list, documented in
//! `docs/rest-api.md`. Every other operation is 404 here until the generic
//! operation route serves them.
//!
//! The body is the operation's input as a JSON object, and only a JSON body
//! is accepted (anything else is 415), so a cross-site form cannot post one.
//! While the server is bound to loopback ([`AppState::loopback_only`]), a
//! request whose `Host` header does not name a loopback host is refused
//! (403), which defeats DNS rebinding.
//!
//! Each call's context carries the remotes the plan repo's config names
//! (`rdm_core::config::ConfiguredRemotes`, read on each call), as the CLI's
//! does, so `repo.status` reports the same sync as `rdm status`.

use axum::Json;
use axum::extract::rejection::JsonRejection;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use rdm_host::{CallContext, ExtensionError, Ports, Warning};
use serde::Serialize;
use serde_json::Value;

use crate::error::problem_detail_into_response;
use crate::problem::ProblemDetail;
use crate::state::AppState;

/// What the server does with one host operation called over HTTP.
#[derive(Debug, Clone, Copy)]
enum Policy {
    /// Answered, unless an input the check refuses is given.
    Allowed(fn(&Value) -> Option<&'static str>),
    /// Answered as [`Policy::Allowed`], but refused (403) while a merge is
    /// in progress, which the operation would abort: the server never
    /// starts one, so the merge is the operator's. The operator runs the
    /// command named at the server's shell.
    AllowedOutsideMerge(fn(&Value) -> Option<&'static str>, &'static str),
    /// Refused (403): the operator runs it at the server's shell, with the
    /// command named.
    Refused(&'static str),
}

/// No input of the operation is refused.
fn any_input(_: &Value) -> Option<&'static str> {
    None
}

/// Whether `input` sets boolean property `property` to `true`.
fn set(input: &Value, property: &str) -> bool {
    input.get(property) == Some(&Value::Bool(true))
}

/// `repo.status`: a fetch is network access from the server process.
fn status_input(input: &Value) -> Option<&'static str> {
    set(input, "fetch").then_some("rdm status --fetch")
}

/// `repo.commit`: only the server's own changeset. Another session's, or
/// the whole tree, is the operator's call at a shell.
fn commit_input(input: &Value) -> Option<&'static str> {
    if set(input, "all") {
        Some("rdm commit --all")
    } else if input.get("changeset").is_some() {
        Some("rdm commit --changeset <id>")
    } else {
        None
    }
}

/// `repo.discard`: only the server's own changeset; `all` destroys every
/// session's work. Outside a merge only ([`Policy::AllowedOutsideMerge`]):
/// a discard aborts the merge in progress first, and with it every
/// resolution the operator has made.
fn discard_input(input: &Value) -> Option<&'static str> {
    set(input, "all").then_some("rdm discard --force --all")
}

/// The HTTP policy for host operation `op`, or `None` when `op` is not one
/// (404).
///
/// The `remote.*` refusals are the current policy pending task
/// `remote-commands-over-http`, which tracks serving fetch, push, pull and
/// list over HTTP.
fn policy(op: &str) -> Option<Policy> {
    Some(match op {
        "repo.status" => Policy::Allowed(status_input),
        "repo.commit" => Policy::Allowed(commit_input),
        "repo.discard" => Policy::AllowedOutsideMerge(discard_input, "rdm discard --force"),
        "repo.conflicts" | "session.id" | "session.journal" | "session.list" => {
            Policy::Allowed(any_input)
        }
        // Completes or edits a merge the operator is running in the tree.
        "repo.resolve" => Policy::Refused("rdm resolve <file>"),
        // Re-point or delete changeset state that CLI sessions own.
        "session.adopt" => Policy::Refused("rdm session adopt <id>"),
        "session.discard" => Policy::Refused("rdm session discard <id> --force"),
        "session.gc" => Policy::Refused("rdm session gc"),
        // Add then push exfiltrates the plan repo, fetch and pull pull
        // foreign content in, every one is network access, and a remote URL
        // can embed a token.
        "remote.add" => Policy::Refused("rdm remote add <name> <url>"),
        "remote.remove" => Policy::Refused("rdm remote remove <name>"),
        "remote.list" => Policy::Refused("rdm remote list"),
        "remote.fetch" => Policy::Refused("rdm remote fetch"),
        "remote.push" => Policy::Refused("rdm remote push"),
        "remote.pull" => Policy::Refused("rdm remote pull"),
        _ => return None,
    })
}

/// Whether `host`, a `Host` header's value, names a loopback host, on any
/// port: `localhost`, `127.0.0.1` or `[::1]`.
fn is_loopback_host(host: &str) -> bool {
    let name = if let Some(rest) = host.strip_prefix('[') {
        match rest.split_once(']') {
            Some((name, port)) if port.is_empty() || port.starts_with(':') => name,
            _ => return false,
        }
    } else {
        host.split_once(':').map_or(host, |(name, _)| name)
    };
    matches!(
        name.to_ascii_lowercase().as_str(),
        "localhost" | "127.0.0.1" | "::1"
    )
}

/// A Problem Details response of `status` and `title` carrying `detail`.
fn problem(status: StatusCode, title: &str, detail: String) -> Response {
    problem_detail_into_response(ProblemDetail {
        problem_type: "about:blank".to_string(),
        title: title.to_string(),
        status: status.as_u16(),
        detail: Some(detail),
        instance: None,
    })
}

/// A 403 carrying `detail`.
fn forbidden(detail: String) -> Response {
    problem(StatusCode::FORBIDDEN, "Forbidden", detail)
}

/// The successful response: the operation's output and the warnings it
/// recorded.
#[derive(Serialize)]
struct OpResponse {
    output: Value,
    warnings: Vec<Warning>,
}

/// `POST /ops/{name}` — runs host operation `name` on the request body as
/// its input, under the [module](self)'s policy.
pub async fn call_operation(
    State(state): State<AppState>,
    Path(name): Path<String>,
    headers: HeaderMap,
    payload: Result<Json<Value>, JsonRejection>,
) -> Response {
    if state.loopback_only {
        let host = headers
            .get(header::HOST)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default();
        if !is_loopback_host(host) {
            return forbidden(format!(
                "this server is bound to loopback and answers /ops only for a loopback Host \
                 header, not `{host}`"
            ));
        }
    }
    let Some(policy) = policy(&name) else {
        return problem(
            StatusCode::NOT_FOUND,
            "Not Found",
            format!("/ops serves only the host's plan-repo operations, not `{name}`"),
        );
    };
    let input = match payload {
        Ok(Json(input)) => input,
        Err(rejection) => {
            let status = rejection.status();
            return problem(
                status,
                status.canonical_reason().unwrap_or("Bad Request"),
                rejection.body_text(),
            );
        }
    };
    let refused_with = match policy {
        Policy::Refused(command) => Some(command),
        Policy::Allowed(check) | Policy::AllowedOutsideMerge(check, _) => check(&input),
    };
    if let Some(command) = refused_with {
        return forbidden(format!(
            "`{name}` with this input is not served over HTTP — run `{command}` at the \
             server's shell"
        ));
    }

    let mut store = state.store();
    if let Policy::AllowedOutsideMerge(_, command) = policy
        && let Some(repo) = store.plan_repo()
    {
        match repo.merge_in_progress() {
            Ok(false) => {}
            Ok(true) => {
                return forbidden(format!(
                    "`{name}` is not served over HTTP while a merge is in progress: it would \
                     abort the operator's merge — run `{command}` at the server's shell"
                ));
            }
            Err(err) => {
                return problem_detail_into_response(ProblemDetail::from(
                    &rdm_core::error::Error::from(err),
                ));
            }
        }
    }
    // Read on each call, so a long-lived server sees a `remote.default` set
    // after it started.
    let remotes = rdm_core::config::ConfiguredRemotes::at(&state.plan_root);
    let context =
        rdm_host::repo_ops::with_remotes(CallContext::new(None), remotes.status, remotes.default);
    let outcome = crate::host::host().call(Ports::new(&mut store, &context), &name, input);
    match outcome {
        Ok(outcome) => {
            for report in &outcome.reports {
                eprintln!("WARN: {name}: {report}");
            }
            (
                StatusCode::OK,
                Json(OpResponse {
                    output: outcome.output,
                    warnings: outcome.warnings,
                }),
            )
                .into_response()
        }
        Err(err) => problem_detail_into_response(ProblemDetail::from(&ExtensionError::from(err))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn loopback_hosts_are_recognised_on_any_port() {
        for host in [
            "localhost",
            "localhost:3000",
            "LOCALHOST:1",
            "127.0.0.1",
            "127.0.0.1:8080",
            "[::1]",
            "[::1]:3000",
        ] {
            assert!(is_loopback_host(host), "{host}");
        }
        for host in [
            "",
            "evil.example",
            "evil.example:3000",
            "localhost.evil.example",
            "127.0.0.2",
            "[::2]:3000",
            "[::1]x",
        ] {
            assert!(!is_loopback_host(host), "{host}");
        }
    }

    #[test]
    fn the_policy_refuses_the_inputs_that_reach_beyond_the_server_s_changeset() {
        let allowed = |op: &str, input: Value| match policy(op) {
            Some(Policy::Allowed(check) | Policy::AllowedOutsideMerge(check, _)) => {
                check(&input).is_none()
            }
            _ => false,
        };
        assert!(allowed("repo.status", json!({})));
        assert!(allowed("repo.status", json!({ "all": true })));
        assert!(!allowed("repo.status", json!({ "fetch": true })));
        assert!(allowed("repo.commit", json!({ "message": "m" })));
        assert!(allowed("repo.commit", json!({ "all": false })));
        assert!(!allowed("repo.commit", json!({ "all": true })));
        assert!(!allowed("repo.commit", json!({ "changeset": "x" })));
        assert!(allowed("repo.discard", json!({ "force": true })));
        assert!(!allowed(
            "repo.discard",
            json!({ "force": true, "all": true })
        ));
        for op in [
            "repo.resolve",
            "session.adopt",
            "session.discard",
            "session.gc",
            "remote.add",
            "remote.remove",
            "remote.list",
            "remote.fetch",
            "remote.push",
            "remote.pull",
        ] {
            assert!(matches!(policy(op), Some(Policy::Refused(_))), "{op}");
        }
        assert!(policy("task.create").is_none());
    }
}
