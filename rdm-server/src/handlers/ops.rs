//! `/ops`: every operation the server's host registers, over HTTP, under
//! one stated policy.
//!
//! `POST /ops/{name}` runs operation `name` on the request body, a JSON
//! object, as its input ([`call_operation`]). In order:
//!
//! 1. An operation the host does not register is 404.
//! 2. The host's own plan-repo operations (`repo.*`, `session.*`,
//!    `remote.*`, the `repo` extension's) are answered only as the
//!    allowlist below says ([`policy`]) — security by a stated list, not by
//!    an operation hint. One the list does not name is refused (403).
//! 3. An operation whose hints set `local` acts on the adapter's machine,
//!    so it is refused (403), naming the command to run at the server's
//!    shell.
//! 4. `project.update` given a `source_repo` that is not plainly a remote
//!    URL is refused (403): the server opens a project's local source
//!    repository, so only the operator, at a shell, may name one.
//!    Rules 3 and 4 hold for every call the operation goes on to make too
//!    ([`serves`]): one refused below it is 403 as well, unless the
//!    operation answers without it.
//! 5. Every other operation runs as one top-level call over the request's
//!    store — the store pinned to the server's own changeset, the one every
//!    HTTP mutation journals to and `X-Rdm-Changeset` names. Its actor is
//!    the request's `X-Rdm-Actor` header, and its workspace that of the
//!    input's `project`, when that is a string
//!    ([`crate::source_repo::WorkspaceOwner`]).
//!
//! Only a JSON body is accepted (anything else is 415). The answer is
//! `{output, warnings}`, or problem details whose status the error's class
//! gives: input the operation's schema refuses is 400, a `pre-write` or
//! `validate` refusal 409. A mutating operation's response — whatever its
//! status — tells the router so ([`OpMutates`]), which marks it
//! `X-Rdm-Staged`; a successful one runs the mutation policy
//! ([`AppState::post_mutate`]) as a mutating resource route does.
//!
//! Each of these requests runs whole on a blocking thread, over the one
//! host it builds, so one that waits for an executable extension's process
//! holds up no request that does not involve it.
//!
//! `GET /ops` lists the registered operations and the extensions refused at
//! registration, as `rdm op list` lists them, and `GET /ops/{name}` gives
//! one operation's spec — each in JSON, HAL and HTML ([`Representation`]).
//!
//! The request-forgery layer ([`crate::forgery`]) guards `/ops` as it
//! guards every route.

use askama::Template;
use axum::Json;
use axum::extract::rejection::JsonRejection;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use rdm_host::{CommandShape, ExtensionHost, OperationSpec, RepoExtension, Warning};
use serde::Serialize;
use serde_json::{Value, json};

use crate::content_type::Representation;
use crate::error::problem_detail_into_response;
use crate::host::{RequestCall, Session, home, request_actor, unknown_operation};
use crate::problem::ProblemDetail;
use crate::router::OpMutates;
use crate::source_repo::names_a_remote;
use crate::state::AppState;
use crate::templates::{OpDetailPage, OpRow, OpsPage};
use rdm_html::hal::{HalLink, HalResource};

/// What the server does with an operation the policy names when it is called
/// over HTTP.
#[derive(Debug, Clone, Copy)]
enum Policy {
    /// Answered, unless an input the check refuses is given.
    Allowed(fn(&Value) -> Option<&'static str>),
    /// Answered as [`Policy::Allowed`], but refused (403) while a merge is
    /// in progress, which the operation would end: the server never starts
    /// one, so the merge is the operator's. The operator runs the command
    /// named at the server's shell.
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
/// the whole tree, is the operator's call at a shell. Outside a merge only
/// ([`Policy::AllowedOutsideMerge`]): a commit resets git's index to what it
/// lands, and with it the merge in progress is gone, its files left as they
/// are.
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

/// The HTTP policy for plan-repo operation `op`, or `None` when the list
/// does not name it (403).
///
/// The `remote.*` refusals are the current policy pending task
/// `remote-commands-over-http`, which tracks serving fetch, push, pull and
/// list over HTTP.
fn policy(op: &str) -> Option<Policy> {
    Some(match op {
        "repo.status" => Policy::Allowed(status_input),
        "repo.commit" => Policy::AllowedOutsideMerge(commit_input, "rdm resolve <file>"),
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

/// `project.update`: a `source_repo` naming a path on the server's machine
/// is the operator's to set, since the server opens the repository there and
/// answers with its content. One that is not a string is the operation's own
/// schema's to refuse.
fn source_input(input: &Value) -> Option<&'static str> {
    let source_repo = input.get("source_repo")?.as_str()?;
    (!names_a_remote(source_repo)).then_some("rdm project update <name> --source-repo <path>")
}

/// The check of the input of operation `op` of an extension other than the
/// host's own `repo`, or `None` when nothing restricts it.
fn extension_policy(op: &str) -> Option<fn(&Value) -> Option<&'static str>> {
    (op == "project.update").then_some(source_input)
}

/// What every host the server builds checks each extension operation call
/// against, at every depth ([`ServerHost`](crate::host::ServerHost)): the
/// rules for `local` operations and local source repositories. The host's
/// own `repo` operations run at top level only, under [`policy`].
///
/// # Errors
///
/// Why the call is refused, naming the command that does it at a shell.
pub(crate) fn serves(spec: &OperationSpec, input: &Value) -> Result<(), String> {
    if spec.hints.local {
        return Err(format!(
            "it acts on the machine it runs on, so it is not served over HTTP — run `{}` at the \
             server's shell",
            shell_command(spec)
        ));
    }
    match extension_policy(&spec.name).map(|check| check(input)) {
        Some(Some(command)) => Err(format!(
            "with this input it is not served over HTTP — run `{command}` at the server's shell"
        )),
        _ => Ok(()),
    }
}

/// The command that runs `spec` at a shell: `rdm` and the words of the
/// command its hints generate, else `rdm op call`.
fn shell_command(spec: &OperationSpec) -> String {
    match CommandShape::new(spec, &[]) {
        Ok(shape) if !shape.path.is_empty() => format!("rdm {}", shape.path.join(" ")),
        _ => format!("rdm op call {} --input '<json>'", spec.name),
    }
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

/// A 404 for an operation `host` does not register.
fn unknown(name: &str) -> Response {
    problem(StatusCode::NOT_FOUND, "Not Found", unknown_operation(name))
}

/// The successful response: the operation's output and the warnings it
/// recorded.
#[derive(Serialize)]
struct OpResponse {
    output: Value,
    warnings: Vec<Warning>,
}

/// `POST /ops/{name}` — runs operation `name` on the request body as its
/// input, under the [module](self)'s policy.
pub async fn call_operation(
    State(state): State<AppState>,
    Path(name): Path<String>,
    headers: HeaderMap,
    payload: Result<Json<Value>, JsonRejection>,
) -> Response {
    let actor = request_actor(&headers);
    let answered = state.blocking(move |state| {
        let host = state.host();
        let Some((extension, spec)) = host
            .operation(&name)
            .map(|(extension, spec)| (extension.to_string(), spec.clone()))
        else {
            return unknown(&name);
        };
        let mut response = answer(state, host, &name, &extension, &spec, actor, payload);
        if spec.mutates {
            response.extensions_mut().insert(OpMutates(true));
        }
        response
    });
    answered.await.unwrap_or_else(|err| {
        let mut response = problem_detail_into_response(ProblemDetail::from(&err));
        // It may have written before it panicked.
        response.extensions_mut().insert(OpMutates(true));
        response
    })
}

/// The answer `f` makes on a blocking thread ([`AppState::blocking`]).
async fn blocking(
    state: &AppState,
    f: impl FnOnce(&AppState) -> Response + Send + 'static,
) -> Response {
    let answered = state.blocking(f).await;
    answered.unwrap_or_else(|err| problem_detail_into_response(ProblemDetail::from(&err)))
}

/// The answer to `POST /ops/{name}` for operation `spec` of `extension`,
/// which `host` registers.
fn answer(
    state: &AppState,
    host: ExtensionHost<'static>,
    name: &str,
    extension: &str,
    spec: &OperationSpec,
    actor: Option<String>,
    payload: Result<Json<Value>, JsonRejection>,
) -> Response {
    let call_policy = if extension == RepoExtension::NAME {
        let Some(policy) = policy(name) else {
            return forbidden(format!(
                "`{name}` is not served over HTTP — run `rdm op call {name}` at the server's \
                 shell"
            ));
        };
        Some(policy)
    } else if spec.hints.local {
        return forbidden(format!(
            "`{name}` acts on the machine it runs on, so it is not served over HTTP — run \
             `{}` at the server's shell",
            shell_command(spec)
        ));
    } else {
        extension_policy(name).map(Policy::Allowed)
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
    if let Some(policy) = call_policy {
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
        if let Policy::AllowedOutsideMerge(_, command) = policy
            && let Some(response) = refuse_during_merge(state, name, command)
        {
            return response;
        }
    }
    let request = RequestCall {
        project: input
            .get("project")
            .and_then(Value::as_str)
            .map(str::to_string),
        actor,
        entries: Vec::new(),
    };
    let session = Session::over(state, host, request);
    match state.run(session, |session| session.call(name, input)) {
        Ok(outcome) => (
            StatusCode::OK,
            Json(OpResponse {
                output: outcome.output,
                warnings: outcome.warnings,
            }),
        )
            .into_response(),
        Err(err) => problem_detail_into_response(ProblemDetail::from(&err)),
    }
}

/// The refusal (403) of `name` while a merge is in progress in the plan
/// repo, or `None` when none is.
fn refuse_during_merge(state: &AppState, name: &str, command: &str) -> Option<Response> {
    let mut store = state.store();
    let repo = store.plan_repo()?;
    match repo.merge_in_progress() {
        Ok(false) => None,
        Ok(true) => Some(forbidden(format!(
            "`{name}` is not served over HTTP while a merge is in progress: it would end the \
             operator's merge — run `{command}` at the server's shell"
        ))),
        Err(err) => Some(problem_detail_into_response(ProblemDetail::from(
            &rdm_core::error::Error::from(err),
        ))),
    }
}

/// `spec` as JSON, with the extension that registers it.
fn spec_json(extension: &str, spec: &OperationSpec) -> Value {
    let mut entry = serde_json::to_value(spec).unwrap_or(Value::Null);
    entry["extension"] = json!(extension);
    entry
}

/// The operations `host` registers and the extensions it refused, as
/// `rdm op list --format json` prints them.
fn listing(host: &ExtensionHost<'_>) -> Value {
    let operations: Vec<Value> = host
        .operations()
        .into_iter()
        .map(|(extension, spec)| spec_json(extension, spec))
        .collect();
    let refused: Vec<Value> = host
        .refusals()
        .iter()
        .map(|refusal| {
            let mut entry = serde_json::to_value(refusal).unwrap_or(Value::Null);
            entry["message"] = json!(refusal.to_string());
            entry
        })
        .collect();
    json!({ "operations": operations, "refused": refused })
}

/// `body` as `content_type`.
fn typed(content_type: &'static str, body: String) -> Response {
    ([(header::CONTENT_TYPE, content_type)], body).into_response()
}

/// `value` as `application/json`.
fn json_body(value: &impl Serialize) -> Response {
    typed(
        "application/json",
        serde_json::to_string(value).unwrap_or_default(),
    )
}

/// `value` as `application/hal+json`.
fn hal_body(value: &impl Serialize) -> Response {
    typed(
        "application/hal+json",
        serde_json::to_string(value).unwrap_or_default(),
    )
}

/// `page` rendered as `text/html`.
fn html_body(page: &impl Template) -> Response {
    typed(
        "text/html; charset=utf-8",
        page.render().expect("template rendering cannot fail"),
    )
}

/// `GET /ops` — the registered operations and the refused extensions.
pub async fn list_operations(
    State(state): State<AppState>,
    representation: Representation,
) -> Response {
    blocking(&state, move |state| list(&state.host(), representation)).await
}

/// The answer to `GET /ops` of a server whose host is `host`.
fn list(host: &ExtensionHost<'_>, representation: Representation) -> Response {
    match representation {
        Representation::Json => json_body(&listing(host)),
        Representation::Hal => {
            let links = host
                .operations()
                .into_iter()
                .map(|(_, spec)| HalLink {
                    href: format!("/ops/{}", spec.name),
                    title: Some(spec.summary.clone()),
                    templated: None,
                })
                .collect();
            hal_body(&HalResource::new(listing(host), "/ops").with_links("rdm:operation", links))
        }
        Representation::Html => html_body(&OpsPage {
            home: home(host),
            operations: host
                .operations()
                .into_iter()
                .map(|(extension, spec)| OpRow {
                    name: spec.name.clone(),
                    extension: extension.to_string(),
                    access: if spec.mutates { "mutates" } else { "read-only" },
                    local: spec.hints.local,
                    summary: spec.summary.clone(),
                })
                .collect(),
            refused: host.refusals().iter().map(ToString::to_string).collect(),
        }),
    }
}

/// `GET /ops/{name}` — one operation's spec.
pub async fn describe_operation(
    State(state): State<AppState>,
    Path(name): Path<String>,
    representation: Representation,
) -> Response {
    blocking(&state, move |state| {
        describe(&state.host(), &name, representation)
    })
    .await
}

/// The answer to `GET /ops/{name}` of a server whose host is `host`.
fn describe(host: &ExtensionHost<'_>, name: &str, representation: Representation) -> Response {
    let Some((extension, spec)) = host.operation(name) else {
        return unknown(name);
    };
    match representation {
        Representation::Json => json_body(&spec_json(extension, spec)),
        Representation::Hal => hal_body(
            &HalResource::new(spec_json(extension, spec), format!("/ops/{name}"))
                .with_link("collection", HalLink::new("/ops")),
        ),
        Representation::Html => {
            let pretty = |schema: &Value| serde_json::to_string_pretty(schema).unwrap_or_default();
            html_body(&OpDetailPage {
                home: home(host),
                name: spec.name.clone(),
                extension: extension.to_string(),
                summary: spec.summary.clone(),
                access: if spec.mutates { "mutates" } else { "read-only" },
                local: spec.hints.local,
                input: pretty(&spec.input),
                output: pretty(&spec.output),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use axum::body::Body;
    use axum::http::Request;
    use tower::ServiceExt;

    use super::*;
    use crate::test_ext::{self, Latch};

    /// Building a host can wait for an extension's process to start. This
    /// runtime has one thread, which that wait must not take.
    #[tokio::test]
    async fn a_host_being_built_does_not_hold_up_another_request() {
        let latch = Arc::new(Latch::default());
        let slow = Arc::new(AtomicBool::new(false));
        let state = AppState {
            host: {
                let (latch, slow) = (latch.clone(), slow.clone());
                test_ext::host_with(move || {
                    if slow.load(Ordering::SeqCst) {
                        latch.park();
                    }
                    Vec::new()
                })
            },
            ..Default::default()
        };
        let app = crate::router::build_router(state);
        slow.store(true, Ordering::SeqCst);

        for (method, path) in [
            ("GET", "/ops"),
            ("GET", "/ops/note.show"),
            ("POST", "/ops/note.sign"),
        ] {
            let request = Request::builder()
                .method(method)
                .uri(path)
                .header("content-type", "application/json")
                .header("accept", "application/json")
                .header("host", "localhost")
                .header("x-rdm-actor", "tester")
                .body(Body::from("{}"))
                .unwrap();
            let building = tokio::spawn(app.clone().oneshot(request));
            latch.parked(1).await;
            let healthy = Request::get("/healthz").header("host", "localhost");
            let healthy = healthy.body(Body::empty()).unwrap();
            let healthy = app.clone().oneshot(healthy).await.unwrap();
            assert_eq!(healthy.status(), StatusCode::OK);
            assert!(!building.is_finished(), "{method} {path} built no host");
            latch.open();
            let built = building.await.unwrap().unwrap();
            assert_eq!(built.status(), StatusCode::OK, "{method} {path}");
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
