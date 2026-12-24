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
//!    an operation hint. One the list does not name is refused (403), and so
//!    is one that reaches a remote unless the server lets requests sync
//!    ([`AppState::sync`]).
//! 3. An operation whose hints set `local` acts on the adapter's machine,
//!    so it is refused (403), naming the command to run at the server's
//!    shell.
//! 4. An operation the request's [`Access`] does not reach is refused (403),
//!    naming the level it needs, before its input is looked at: that of its
//!    row in the allowlist for a plan-repo operation, else what a write takes
//!    ([`AppState::write_level`]) for one that mutates and `read` for the
//!    rest. What an operation does that it did not declare is held to the
//!    same by the session.
//! 5. `project.update` given a `source_repo` that is not plainly a remote
//!    URL is refused (403): the server opens a project's local source
//!    repository, so only the operator, at a shell, may name one.
//!    Rules 3 and 5 hold for every call the operation goes on to make too
//!    ([`serves`]): one refused below it is 403 as well, unless the
//!    operation answers without it.
//! 6. Every other operation runs as one top-level call over the request's
//!    store — the store pinned to the server's own changeset, the one every
//!    HTTP mutation journals to and `X-Rdm-Changeset` names. Its actor is
//!    the request's ([`Access::actor`]), and its workspace that of the
//!    input's `project`, when that is a string
//!    ([`crate::source_repo::WorkspaceOwner`]).
//!
//! Only a JSON body is accepted (anything else is 415). The answer is
//! `{output, warnings}`, or problem details whose status the error's class
//! gives: input the operation's schema refuses is 400, a `pre-write` or
//! `validate` refusal 409. A mutating operation's response — whatever its
//! status, but for the refusal of rule 4 — tells the router so
//! ([`OpMutates`]), which marks it `X-Rdm-Staged`; a successful one runs the
//! mutation policy ([`AppState::post_mutate`]) as a mutating resource route
//! does.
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
use axum::extract::rejection::JsonRejection;
use axum::extract::{Path, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use rdm_host::adapter::AccessLevel;
use rdm_host::{CommandShape, ExtensionHost, OperationSpec, RepoExtension, Warning};
use serde::Serialize;
use serde_json::{Value, json};

use crate::access::{Access, lacks, sentence};
use crate::content_type::Representation;
use crate::error::problem_detail_into_response;
use crate::hook::Question;
use crate::host::{BuiltHost, RequestCall, Session, home, unknown_operation};
use crate::problem::ProblemDetail;
use crate::router::OpMutates;
use crate::source_repo::names_a_remote;
use crate::state::AppState;
use crate::templates::{OpDetailPage, OpRow, OpsPage};
use rdm_html::hal::{HalLink, HalResource};

/// What to do instead of calling an operation that is not served with this
/// input, or `None` when it is served.
type InputCheck = fn(&Value) -> Option<&'static str>;

/// What the server does with an operation the policy names when it is called
/// over HTTP.
#[derive(Debug, Clone, Copy)]
enum Policy {
    /// Answered to a request of this level, unless an input the check
    /// refuses is given.
    Allowed(AccessLevel, InputCheck),
    /// Answered as [`Policy::Allowed`], but refused (403) while a merge is
    /// in progress, which the operation would end: the server never starts
    /// one, so the merge is the operator's. The operator runs the command
    /// named at the server's shell.
    AllowedOutsideMerge(AccessLevel, InputCheck, &'static str),
    /// Reaches a remote or tells of one. Answered as [`Policy::Allowed`] to a
    /// request of [`AccessLevel::Sync`] when the server lets requests sync
    /// ([`AppState::sync`]), else refused (403): the operator runs the
    /// command named at the server's shell.
    Sync(InputCheck, &'static str),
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

/// `repo.status`: a fetch is `remote.fetch`'s, which takes another level.
fn status_input(input: &Value) -> Option<&'static str> {
    set(input, "fetch")
        .then_some("call `remote.fetch` first, or run `rdm status --fetch` at the server's shell")
}

/// `remote.push`: a forced one drops the commits of whoever pushed before.
fn push_input(input: &Value) -> Option<&'static str> {
    set(input, "force").then_some("run `rdm remote push --force` at the server's shell")
}

/// `repo.commit`: only the server's own changeset. Another session's, or
/// the whole tree, is the operator's call at a shell. Outside a merge only
/// ([`Policy::AllowedOutsideMerge`]): a commit resets git's index to what it
/// lands, and with it the merge in progress is gone, its files left as they
/// are.
fn commit_input(input: &Value) -> Option<&'static str> {
    if set(input, "all") {
        Some("run `rdm commit --all` at the server's shell")
    } else if input.get("changeset").is_some() {
        Some("run `rdm commit --changeset <id>` at the server's shell")
    } else {
        None
    }
}

/// `repo.discard`: only the server's own changeset; `all` destroys every
/// session's work. Outside a merge only ([`Policy::AllowedOutsideMerge`]):
/// a discard aborts the merge in progress first, and with it every
/// resolution the operator has made.
fn discard_input(input: &Value) -> Option<&'static str> {
    set(input, "all").then_some("run `rdm discard --force --all` at the server's shell")
}

/// The HTTP policy for plan-repo operation `op`, or `None` when the list
/// does not name it (403). One that is served states the level it takes:
/// these operations change the plan repo without staging a write, so nothing
/// else would hold a request to one.
fn policy(op: &str) -> Option<Policy> {
    Some(match op {
        "repo.status" => Policy::Allowed(AccessLevel::Read, status_input),
        "repo.commit" => {
            Policy::AllowedOutsideMerge(AccessLevel::Commit, commit_input, "rdm resolve <file>")
        }
        "repo.discard" => {
            Policy::AllowedOutsideMerge(AccessLevel::Commit, discard_input, "rdm discard --force")
        }
        "repo.conflicts" | "session.id" | "session.journal" | "session.list" => {
            Policy::Allowed(AccessLevel::Read, any_input)
        }
        // Completes or edits a merge the operator is running in the tree.
        "repo.resolve" => Policy::Refused("rdm resolve <file>"),
        // Re-point or delete changeset state that CLI sessions own.
        "session.adopt" => Policy::Refused("rdm session adopt <id>"),
        "session.discard" => Policy::Refused("rdm session discard <id> --force"),
        "session.gc" => Policy::Refused("rdm session gc"),
        // Which remotes there are is the operator's: whoever could add one
        // could then push the plan repo to it.
        "remote.add" => Policy::Refused("rdm remote add <name> <url>"),
        "remote.remove" => Policy::Refused("rdm remote remove <name>"),
        "remote.list" => Policy::Sync(any_input, "rdm remote list"),
        "remote.fetch" => Policy::Sync(any_input, "rdm remote fetch"),
        "remote.push" => Policy::Sync(push_input, "rdm remote push"),
        "remote.pull" => Policy::Sync(any_input, "rdm remote pull"),
        _ => return None,
    })
}

/// The level plan-repo operation `op` takes on a server that lets requests
/// sync when `syncs`, or `None` when it is not served over HTTP: what
/// [`Session::call`] holds every one to.
pub(crate) fn host_operation_level(op: &str, syncs: bool) -> Option<AccessLevel> {
    match policy(op)? {
        Policy::Allowed(level, _) | Policy::AllowedOutsideMerge(level, _, _) => Some(level),
        Policy::Sync(..) => syncs.then_some(AccessLevel::Sync),
        Policy::Refused(_) => None,
    }
}

/// What an authorization hook is asked about `POST /ops/{name}` on a server
/// whose host is `host`: the level that [`call_operation`] holds operation
/// `name` to. One it answers without running is a read of nothing.
pub(crate) fn question(state: &AppState, host: &ExtensionHost<'_>, name: &str) -> Question {
    let level = host.operation(name).and_then(|(extension, spec)| {
        if extension == RepoExtension::NAME {
            host_operation_level(name, state.sync.is_some())
        } else {
            (!spec.hints.local).then(|| state.operation_level(spec.mutates))
        }
    });
    level.map_or_else(Question::read, |level| Question {
        level,
        operation: Some(name.to_string()),
    })
}

/// `project.update`: a `source_repo` naming a path on the server's machine
/// is the operator's to set, since the server opens the repository there and
/// answers with its content. One that is not a string is the operation's own
/// schema's to refuse.
fn source_input(input: &Value) -> Option<&'static str> {
    let source_repo = input.get("source_repo")?.as_str()?;
    (!names_a_remote(source_repo))
        .then_some("run `rdm project update <name> --source-repo <path>` at the server's shell")
}

/// The check of the input of operation `op` of an extension other than the
/// host's own `repo`, or `None` when nothing restricts it.
fn extension_policy(op: &str) -> Option<InputCheck> {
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
        Some(Some(instead)) => Err(format!(
            "with this input it is not served over HTTP — {instead}"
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
    access: Access,
    built: Option<Extension<BuiltHost>>,
    Path(name): Path<String>,
    payload: Result<Json<Value>, JsonRejection>,
) -> Response {
    let answered = state.blocking(move |state| {
        let built = built.and_then(|Extension(built)| built.take());
        let host = built.unwrap_or_else(|| state.host());
        let Some((extension, spec)) = host
            .operation(&name)
            .map(|(extension, spec)| (extension.to_string(), spec.clone()))
        else {
            return unknown(&name);
        };
        let mut response = answer(state, host, &name, &extension, &spec, access, payload);
        if spec.mutates && response.extensions().get::<OpMutates>().is_none() {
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
    access: Access,
    payload: Result<Json<Value>, JsonRejection>,
) -> Response {
    // Why the request may not run it, the check of its input, and the command
    // to run instead during a merge it would end.
    let lacking = |level| (access.level() < level).then(|| lacks(level));
    let (lacking, check, ends_merge): (_, InputCheck, _) = if extension == RepoExtension::NAME {
        match policy(name) {
            Some(Policy::Allowed(level, check)) => (lacking(level), check, None),
            Some(Policy::AllowedOutsideMerge(level, check, command)) => {
                (lacking(level), check, Some(command))
            }
            Some(Policy::Sync(check, _)) if state.sync.is_some() => {
                (lacking(AccessLevel::Sync), check, None)
            }
            Some(Policy::Sync(_, command)) => {
                return forbidden(format!(
                    "`{name}` is served over HTTP only when the server is started with \
                     `--allow-sync` — run `{command}` at the server's shell"
                ));
            }
            Some(Policy::Refused(command)) => {
                return forbidden(format!(
                    "`{name}` is not served over HTTP — run `{command}` at the server's shell"
                ));
            }
            None => {
                return forbidden(format!(
                    "`{name}` is not served over HTTP — run `rdm op call {name}` at the \
                     server's shell"
                ));
            }
        }
    } else if spec.hints.local {
        return forbidden(format!(
            "`{name}` acts on the machine it runs on, so it is not served over HTTP — run \
             `{}` at the server's shell",
            shell_command(spec)
        ));
    } else {
        let refused = spec.mutates.then(|| state.refuses_writes(&access));
        let check = extension_policy(name).unwrap_or(any_input);
        (refused.flatten(), check, None)
    };
    if let Some(why) = lacking {
        let mut response = forbidden(sentence(&why));
        response.extensions_mut().insert(OpMutates(false));
        return response;
    }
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
    if let Some(instead) = check(&input) {
        return forbidden(format!(
            "`{name}` with this input is not served over HTTP — {instead}"
        ));
    }
    if let Some(command) = ends_merge
        && let Some(response) = refuse_during_merge(state, name, command)
    {
        return response;
    }
    let request = RequestCall {
        project: input
            .get("project")
            .and_then(Value::as_str)
            .map(str::to_string),
        access,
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
            Some(
                Policy::Allowed(_, check)
                | Policy::AllowedOutsideMerge(_, check, _)
                | Policy::Sync(check, _),
            ) => check(&input).is_none(),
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
        assert!(allowed("remote.push", json!({ "remote": "o" })));
        assert!(!allowed("remote.push", json!({ "force": true })));
        for op in ["remote.list", "remote.fetch", "remote.push", "remote.pull"] {
            assert_eq!(host_operation_level(op, true), Some(AccessLevel::Sync));
            assert_eq!(host_operation_level(op, false), None, "{op}");
        }
        for op in [
            "repo.resolve",
            "session.adopt",
            "session.discard",
            "session.gc",
            "remote.add",
            "remote.remove",
        ] {
            assert!(matches!(policy(op), Some(Policy::Refused(_))), "{op}");
            assert_eq!(host_operation_level(op, true), None, "{op}");
        }
        assert!(policy("task.create").is_none());
    }
}
