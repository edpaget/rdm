//! Review REST endpoints: list, create, show, comment, submit, transition,
//! and delete document reviews.
//!
//! Unlike the task/roadmap/phase handlers, these routes are **API-only**
//! (HAL+JSON in, HAL+JSON out; errors as RFC 9457 Problem+JSON) — the web UI
//! over them is the review forms ([`crate::handlers::review_forms`]).
//!
//! Every route is one or more calls of the reviews extension's operations
//! (`review.list`, `review.start`, `review.show`, `review.add-comment`,
//! `review.edit-comment`, `review.submit`, `review.update`,
//! `review.delete`): all lifecycle rules (draft-only structural edits,
//! submitted-only resolutions, verdict-gated submit, resolved-comments-
//! required `addressed`) are the operations'. This layer maps requests onto
//! their inputs and their outputs onto HAL; a resource's data is its
//! operation's output, as `rdm review show --format json` prints it.

use axum::extract::rejection::JsonRejection;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use rdm_core::model::ReviewTarget;
use rdm_host::{ErrorClass, ExtensionError};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::content_type::ResponseFormat;
use crate::error::{
    extension_error_response, json_rejection_response, problem_detail_into_response,
};
use crate::extract::{hal_created_response, hal_response};
use crate::host::{RequestCall, request_actor};
use crate::problem::ProblemDetail;
use crate::state::AppState;
use rdm_html::hal::{HalLink, HalResource};

/// Builds a `400 Bad Request` Problem+JSON response with the given detail.
fn bad_request(detail: String) -> Response {
    problem_detail_into_response(ProblemDetail {
        problem_type: "about:blank".to_string(),
        title: "Bad Request".to_string(),
        status: 400,
        detail: Some(detail),
        instance: None,
    })
}

/// Deserializes a field that must distinguish "key absent" (keep) from
/// "key present with `null`" (clear) from "key present with a value" (set).
///
/// Pair with `#[serde(default, deserialize_with = "tri_state")]` on an
/// `Option<Option<T>>` field: `default` supplies the outer `None` (keep)
/// when the key is missing; when the key *is* present this fn runs and wraps
/// whatever `Option<T>` comes out (`None` for `null`, `Some(v)` for a value)
/// in an outer `Some`, so `null` becomes `Some(None)` (clear) instead of
/// collapsing into the same `None` a missing key produces.
fn tri_state<'de, D, T>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    T: serde::Deserialize<'de>,
    D: serde::Deserializer<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

/// The calls of a review request on `project`.
fn request(project: &str, headers: &HeaderMap) -> RequestCall {
    RequestCall::new(project, request_actor(headers))
}

/// Wraps a review (`review.show`'s output) as a HAL resource with `self`,
/// `project`, and `target` links, plus a `follows` link to the followed
/// review when the review is a follow-up.
fn review_resource(project: &str, review: Value) -> HalResource<Value> {
    let id = review["id"].as_str().unwrap_or_default().to_string();
    let target = review["target"]["ref"]
        .as_str()
        .and_then(|reference| reference.parse::<ReviewTarget>().ok())
        .map_or_else(
            || format!("/projects/{project}"),
            |target| crate::review_views::target_detail_href(project, &target),
        );
    let follows = review["follows"].as_str().map(str::to_string);
    let resource = HalResource::new(review, format!("/projects/{project}/reviews/{id}"))
        .with_link("project", HalLink::new(format!("/projects/{project}")))
        .with_link("target", HalLink::new(target));
    match follows {
        Some(followed) => resource.with_link(
            "follows",
            HalLink::new(format!("/projects/{project}/reviews/{followed}")),
        ),
        None => resource,
    }
}

/// `input` with `key` set to `value` when it is given.
fn set(input: &mut Value, key: &str, value: Option<Value>) {
    if let (Some(value), Some(input)) = (value, input.as_object_mut()) {
        input.insert(key.to_string(), value);
    }
}

/// Query parameters for filtering the review list.
#[derive(Debug, Deserialize, Default)]
pub struct ReviewFilters {
    /// Keep only reviews of this target: `roadmap/<slug>`,
    /// `phase/<roadmap-slug>/<stem-or-number>`, `task/<slug>`,
    /// `plan/<slug>`, or `change/<sha>`.
    pub on: Option<String>,
    /// Keep only reviews in this state (draft, submitted, addressed,
    /// dismissed).
    pub state: Option<String>,
    /// Keep only reviews with this verdict (approve, request-changes,
    /// comment).
    pub verdict: Option<String>,
    /// Keep only reviews by this author.
    pub author: Option<String>,
    /// When `true`, keep only reviews holding at least one open comment (a
    /// comment that is neither addressed nor wont-fix). Absent or `false`
    /// is no criterion.
    pub open_comments: Option<bool>,
}

/// `GET /projects/:project/reviews` — list reviews with optional filters,
/// newest first, as `review.list` gives them.
pub async fn list_reviews(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(project): Path<String>,
    Query(filters): Query<ReviewFilters>,
) -> Result<Response, Response> {
    let mut input = json!({ "project": project });
    set(&mut input, "on", filters.on.map(Value::from));
    set(&mut input, "state", filters.state.map(Value::from));
    set(&mut input, "verdict", filters.verdict.map(Value::from));
    set(&mut input, "author", filters.author.map(Value::from));
    set(
        &mut input,
        "open_comments",
        filters.open_comments.map(Value::from),
    );
    let listed = state
        .run(
            ResponseFormat::HalJson,
            request(&project, &headers),
            |session| Ok(session.call("review.list", input)?.output),
        )
        .await?;
    let embedded = listed
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .map(|review| {
            serde_json::to_value(review_resource(&project, review))
                .expect("list item serialization cannot fail")
        })
        .collect();
    let resource = HalResource::new(Map::new(), format!("/projects/{project}/reviews"))
        .with_link("project", HalLink::new(format!("/projects/{project}")))
        .with_embedded("reviews", embedded);
    Ok(hal_response(resource))
}

/// Request body for `POST /projects/:project/reviews`.
#[derive(Deserialize)]
pub struct CreateReviewRequest {
    /// The item under review: `roadmap/<slug>`,
    /// `phase/<roadmap-slug>/<stem-or-number>`, `task/<slug>`,
    /// `plan/<slug>`, or `change/<sha>`.
    target: String,
    /// Review author. Defaults to `"api"` when omitted or blank — the
    /// server process's OS user does not represent the HTTP caller, so the
    /// CLI's `$USER` fallback is deliberately not mirrored here.
    author: Option<String>,
    /// Initial summary body for the draft (Markdown).
    summary: Option<String>,
}

/// `POST /projects/:project/reviews` — start a new draft review
/// (`review.start`).
pub async fn create_review(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(project): Path<String>,
    payload: Result<axum::Json<CreateReviewRequest>, JsonRejection>,
) -> Result<Response, Response> {
    let axum::Json(req) = payload.map_err(json_rejection_response)?;
    let author = req
        .author
        .filter(|a| !a.trim().is_empty())
        .unwrap_or_else(|| "api".to_string());
    let mut input = json!({ "project": project, "on": req.target, "author": author });
    set(&mut input, "body", req.summary.map(Value::from));
    let review = state
        .run(
            ResponseFormat::HalJson,
            request(&project, &headers),
            |session| Ok(session.call("review.start", input)?.output),
        )
        .await?;
    let location = format!(
        "/projects/{project}/reviews/{}",
        review["id"].as_str().unwrap_or_default()
    );
    Ok(hal_created_response(
        review_resource(&project, review),
        &location,
    ))
}

/// `GET /projects/:project/reviews/:review_id` — full review detail,
/// including each comment's anchor resolution (resolved / drifted /
/// unresolved, with the quoted text and which body the range indexes) so
/// clients can highlight without extra calls.
pub async fn get_review(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((project, review_id)): Path<(String, String)>,
) -> Result<Response, Response> {
    let input = json!({ "project": project, "review_id": review_id });
    let review = state
        .run(
            ResponseFormat::HalJson,
            request(&project, &headers),
            |session| Ok(session.call("review.show", input)?.output),
        )
        .await?;
    Ok(hal_response(review_resource(&project, review)))
}

/// A comment's document scope in a request body: `{"kind": "phase",
/// "stem": …}`.
#[derive(Debug, Deserialize)]
pub struct DocScope {
    /// Always `phase`.
    kind: String,
    /// The phase's stem.
    stem: String,
}

impl DocScope {
    /// The scope as an operation's `doc` reference: `phase/<stem>`.
    fn reference(&self) -> String {
        format!("{}/{}", self.kind, self.stem)
    }
}

/// Request body for `POST /projects/:project/reviews/:review_id/comments`.
#[derive(Deserialize)]
pub struct AddCommentRequest {
    /// The comment text (Markdown). Must not be blank.
    body: String,
    /// Optional document scope (roadmap reviews only): points the comment
    /// at one of the roadmap's phases (`{"kind": "phase", "stem": ...}`).
    doc: Option<DocScope>,
    /// Optional anchor into the target's body (tagged on `anchor_type`).
    /// Unrecognized anchor types are stored and echoed back untouched. A
    /// `line-range` anchor is refused (400): request one with `line`.
    anchor: Option<Value>,
    /// A range of 1-based body lines to anchor to, `"N"` or `"N-M"`. rdm
    /// captures the lines' text from the document at the review's
    /// `created_commit` as the anchor's snippet.
    line: Option<String>,
    /// Why an anchorless comment has no anchor — one of the known anchor
    /// states. Omitted, an anchorless comment is stamped `whole-document`.
    /// Refused alongside `anchor`.
    anchor_state: Option<String>,
    /// The repo-relative source path an anchorless `change/` review comment
    /// is about. Refused alongside `anchor` and on any other review kind.
    intended_path: Option<String>,
    /// The plan-repo document an anchorless `change/` review comment is
    /// about: `phase/<roadmap>/<stem-or-number>`, `task/<slug>`,
    /// `plan/<slug>` or `roadmap/<slug>`.
    document: Option<String>,
}

/// `POST /projects/:project/reviews/:review_id/comments` — add a comment to
/// a draft review (`review.add-comment`).
pub async fn add_comment(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((project, review_id)): Path<(String, String)>,
    payload: Result<axum::Json<AddCommentRequest>, JsonRejection>,
) -> Result<Response, Response> {
    let axum::Json(req) = payload.map_err(json_rejection_response)?;
    let mut input = json!({ "project": project, "review_id": review_id, "body": req.body });
    set(
        &mut input,
        "doc",
        req.doc.as_ref().map(|doc| Value::from(doc.reference())),
    );
    set(&mut input, "anchor", req.anchor);
    set(&mut input, "line", req.line.map(Value::from));
    set(
        &mut input,
        "anchor_state",
        req.anchor_state.map(Value::from),
    );
    set(
        &mut input,
        "intended_path",
        req.intended_path.map(Value::from),
    );
    set(&mut input, "document", req.document.map(Value::from));
    let review = state
        .run(
            ResponseFormat::HalJson,
            request(&project, &headers),
            |session| Ok(session.call("review.add-comment", input)?.output),
        )
        .await?;
    let comment_id = review["comments"]
        .as_array()
        .and_then(|comments| comments.last())
        .and_then(|comment| comment["id"].as_u64())
        .unwrap_or_default();
    let location = format!("/projects/{project}/reviews/{review_id}/comments/{comment_id}");
    Ok(hal_created_response(
        review_resource(&project, review),
        &location,
    ))
}

/// Request body for
/// `PATCH /projects/:project/reviews/:review_id/comments/:comment_id`.
///
/// Structural fields (`body`, `anchor`, `doc`) are draft-only; resolution
/// fields (`status`, `applied_commit`, `reply`) are submitted-only. Which
/// set is legal given the review's current state is the operation's rule.
///
/// `anchor` and `doc` are tri-state: omit the key to keep the current
/// value, send `null` to clear it, or send a value to replace it.
#[derive(Deserialize, Default)]
pub struct UpdateCommentRequest {
    /// New comment text; omit to keep the existing body. Draft-only.
    body: Option<String>,
    /// Anchor update (omit = keep, `null` = clear, value = set). Draft-only.
    #[serde(default, deserialize_with = "tri_state")]
    anchor: Option<Option<Value>>,
    /// Document-scope update (omit = keep, `null` = clear, value = set).
    /// Draft-only.
    #[serde(default, deserialize_with = "tri_state")]
    doc: Option<Option<DocScope>>,
    /// New resolution status (addressed or wont-fix); omit to keep.
    /// Submitted-only.
    status: Option<String>,
    /// Commit recorded when the comment was addressed — a SHA, `HEAD`, a
    /// branch or a tag, resolved to the full SHA in the repository the
    /// review's target implies, then the other one; omit to keep.
    /// Submitted-only.
    applied_commit: Option<String>,
    /// Agent reply note; omit to keep. Submitted-only.
    reply: Option<String>,
}

/// `PATCH /projects/:project/reviews/:review_id/comments/:comment_id` —
/// update one comment (structure while draft, resolution once submitted),
/// through `review.edit-comment`.
pub async fn update_comment(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((project, review_id, comment_id)): Path<(String, String, String)>,
    payload: Result<axum::Json<UpdateCommentRequest>, JsonRejection>,
) -> Result<Response, Response> {
    // Parsed by hand (rather than a typed `Path<u32>` segment) so a
    // non-numeric id yields Problem+JSON instead of axum's plain-text
    // rejection.
    let comment_id: u32 = comment_id.parse().map_err(|_| {
        bad_request(format!(
            "invalid comment id '{comment_id}' — expected the comment's numeric id \
             (listed in the review's comments)"
        ))
    })?;
    let axum::Json(req) = payload.map_err(json_rejection_response)?;
    let mut input = json!({ "project": project, "review_id": review_id, "comment": comment_id });
    set(&mut input, "body", req.body.map(Value::from));
    set(
        &mut input,
        "anchor",
        req.anchor.map(|anchor| anchor.unwrap_or(Value::Null)),
    );
    set(
        &mut input,
        "doc",
        req.doc
            .map(|doc| doc.map_or(Value::Null, |doc| Value::from(doc.reference()))),
    );
    set(&mut input, "status", req.status.map(Value::from));
    set(
        &mut input,
        "applied_commit",
        req.applied_commit.map(Value::from),
    );
    set(&mut input, "reply", req.reply.map(Value::from));
    let review = state
        .run(
            ResponseFormat::HalJson,
            request(&project, &headers),
            |session| Ok(session.call("review.edit-comment", input)?.output),
        )
        .await?;
    Ok(hal_response(review_resource(&project, review)))
}

/// Request body for `POST /projects/:project/reviews/:review_id/submit`.
#[derive(Deserialize, Default)]
pub struct SubmitReviewRequest {
    /// Overall verdict (approve, request-changes, or comment). Omitting it,
    /// or leaving it blank, is refused (400).
    verdict: Option<String>,
    /// Replaces the review's summary body before submitting, if given. A
    /// blank value never replaces a non-empty summary, and is otherwise
    /// ignored — `review.submit`'s `body` rule.
    summary: Option<String>,
}

/// The verdict a submit of `review_id` names, trimmed.
///
/// `review.submit`'s input requires one, and the host's refusal of an input
/// without it names the operation and a JSON pointer, so the submit routes
/// check for it before the call.
///
/// # Errors
///
/// A missing or blank verdict, with a message naming the three it can be.
pub(crate) fn submit_verdict<'a>(
    review_id: &str,
    verdict: Option<&'a str>,
) -> Result<&'a str, ExtensionError> {
    verdict
        .map(str::trim)
        .filter(|verdict| !verdict.is_empty())
        .ok_or_else(|| {
            ExtensionError::new(
                "server.missing-verdict",
                format!(
                    "review '{review_id}' cannot be submitted without a verdict — provide \
                     approve, request-changes, or comment"
                ),
                ErrorClass::InvalidInput,
            )
        })
}

/// `POST /projects/:project/reviews/:review_id/submit` — submit a draft
/// review with a verdict, locking its comment structure (`review.submit`).
pub async fn submit_review(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((project, review_id)): Path<(String, String)>,
    payload: Result<axum::Json<SubmitReviewRequest>, JsonRejection>,
) -> Result<Response, Response> {
    let axum::Json(req) = payload.map_err(json_rejection_response)?;
    let verdict = submit_verdict(&review_id, req.verdict.as_deref())
        .map_err(|e| extension_error_response(e, ResponseFormat::HalJson))?;
    let mut input = json!({ "project": project, "review_id": review_id, "verdict": verdict });
    set(&mut input, "body", req.summary.map(Value::from));
    let review = state
        .run(
            ResponseFormat::HalJson,
            request(&project, &headers),
            |session| Ok(session.call("review.submit", input)?.output),
        )
        .await?;
    Ok(hal_response(review_resource(&project, review)))
}

/// Request body for `PATCH /projects/:project/reviews/:review_id`.
#[derive(Deserialize)]
pub struct UpdateReviewRequest {
    /// Terminal state to transition to: `addressed` or `dismissed`.
    state: Value,
}

/// `PATCH /projects/:project/reviews/:review_id` — transition a review to a
/// terminal state (`addressed` or `dismissed`) through `review.update`.
pub async fn update_review(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((project, review_id)): Path<(String, String)>,
    payload: Result<axum::Json<UpdateReviewRequest>, JsonRejection>,
) -> Result<Response, Response> {
    let axum::Json(req) = payload.map_err(json_rejection_response)?;
    let input = json!({ "project": project, "review_id": review_id, "state": req.state });
    let review = state
        .run(
            ResponseFormat::HalJson,
            request(&project, &headers),
            |session| Ok(session.call("review.update", input)?.output),
        )
        .await?;
    Ok(hal_response(review_resource(&project, review)))
}

/// `DELETE /projects/:project/reviews/:review_id` — delete a draft review
/// (`review.delete`).
///
/// Submitted and terminal reviews are part of the record and return `409
/// Conflict`; there is no force override at the API layer.
pub async fn delete_review(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((project, review_id)): Path<(String, String)>,
) -> Result<Response, Response> {
    let input = json!({ "project": project, "review_id": review_id });
    state
        .run(
            ResponseFormat::HalJson,
            request(&project, &headers),
            |session| session.call("review.delete", input).map(|_| ()),
        )
        .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

#[cfg(test)]
mod tests {
    use axum::body::to_bytes;
    use axum::http::Request;
    use rdm_extkit::test_support::seed::{SeedTask, seed_task};
    use tempfile::TempDir;
    use tower::ServiceExt;

    use crate::router::build_router;
    use crate::state::AppState;

    /// A plan repo with project `demo`, roadmap `alpha` (one phase,
    /// `phase-1-one`), and task `fix-login`.
    fn setup() -> (TempDir, AppState) {
        let dir = TempDir::new().unwrap();
        let mut store = rdm_store_fs::FsStore::new(dir.path());
        rdm_core::ops::init::init(&mut store).unwrap();
        rdm_core::ops::project::create_project(&mut store, "demo", "Demo").unwrap();
        rdm_extkit::test_support::seed::seed_roadmap(
            &mut store,
            rdm_extkit::test_support::seed::SeedRoadmap {
                project: "demo",
                slug: "alpha",
                title: "Alpha",
                body: Some("Roadmap body with a roadmap span here.\n"),
                ..Default::default()
            },
        )
        .unwrap();
        rdm_extkit::test_support::seed::seed_phase(
            &mut store,
            rdm_extkit::test_support::seed::SeedPhase {
                project: "demo",
                roadmap: "alpha",
                slug: "one",
                title: "One",
                number: Some(1),
                body: Some("Phase body with a phase span here.\n"),
                ..Default::default()
            },
        )
        .unwrap();
        seed_task(
            &mut store,
            SeedTask {
                project: "demo",
                slug: "fix-login",
                title: "Fix login",
                body: Some("Task body with the quoted span here.\n"),
                ..Default::default()
            },
        )
        .unwrap();
        rdm_kernel::store::Store::commit(&mut store).unwrap();
        let state = AppState {
            host: crate::test_host(),
            loopback_only: false,
            plan_root: dir.path().to_path_buf(),
            quick_filters: Vec::new(),
            ..Default::default()
        };
        (dir, state)
    }

    fn get_req(uri: &str) -> Request<axum::body::Body> {
        Request::get(uri)
            .header("accept", "application/hal+json")
            .body(axum::body::Body::empty())
            .unwrap()
    }

    fn post_json(uri: &str, body: &str) -> Request<axum::body::Body> {
        Request::post(uri)
            .header("accept", "application/hal+json")
            .header("content-type", "application/json")
            .body(axum::body::Body::from(body.to_string()))
            .unwrap()
    }

    fn patch_json(uri: &str, body: &str) -> Request<axum::body::Body> {
        Request::patch(uri)
            .header("accept", "application/hal+json")
            .header("content-type", "application/json")
            .body(axum::body::Body::from(body.to_string()))
            .unwrap()
    }

    fn delete_req(uri: &str) -> Request<axum::body::Body> {
        Request::delete(uri)
            .header("accept", "application/hal+json")
            .body(axum::body::Body::empty())
            .unwrap()
    }

    /// Sends one request through a fresh router over the shared state.
    async fn send(state: &AppState, req: Request<axum::body::Body>) -> axum::response::Response {
        build_router(state.clone()).oneshot(req).await.unwrap()
    }

    async fn json_body(response: axum::response::Response) -> serde_json::Value {
        let body = to_bytes(response.into_body(), 262144).await.unwrap();
        serde_json::from_slice(&body).unwrap()
    }

    /// Writes a draft `change/<head>` review by `author` straight to the
    /// plan repo at `root` — `review.start` refuses a change target on a
    /// project with no source repository — and returns its id.
    fn seed_change_draft(root: &std::path::Path, head: &str, author: &str) -> String {
        let id = "2026-09-26-0900-cafe".to_string();
        let mut store = rdm_store_fs::FsStore::new(root);
        rdm_ext_reviews::io::write_review(
            &mut store,
            "demo",
            &id,
            &rdm_core::document::Document {
                frontmatter: rdm_ext_reviews::model::Review {
                    id: id.clone(),
                    author: author.to_string(),
                    target: rdm_core::model::ReviewTarget::Change {
                        head: head.to_string(),
                        base: None,
                    },
                    state: rdm_ext_reviews::model::ReviewState::Draft,
                    verdict: None,
                    created: chrono::Utc::now(),
                    submitted: None,
                    created_commit: None,
                    implements: None,
                    change_branch: None,
                    follows: None,
                    comments: Vec::new(),
                },
                body: String::new(),
                unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
            },
        )
        .unwrap();
        rdm_kernel::store::Store::commit(&mut store).unwrap();
        id
    }

    /// Creates a draft review via the API and returns its id.
    async fn create_draft(state: &AppState, target: &str, author: &str) -> String {
        let body = serde_json::json!({ "target": target, "author": author }).to_string();
        let response = send(state, post_json("/projects/demo/reviews", &body)).await;
        assert_eq!(response.status(), 201);
        json_body(response).await["id"]
            .as_str()
            .unwrap()
            .to_string()
    }

    /// Adds a comment via the API, asserting success.
    async fn add_comment_ok(state: &AppState, review_id: &str, body: serde_json::Value) {
        let uri = format!("/projects/demo/reviews/{review_id}/comments");
        let response = send(state, post_json(&uri, &body.to_string())).await;
        assert_eq!(response.status(), 201);
    }

    /// Submits a review via the API, asserting success.
    async fn submit_ok(state: &AppState, review_id: &str, verdict: &str) {
        let uri = format!("/projects/demo/reviews/{review_id}/submit");
        let body = serde_json::json!({ "verdict": verdict, "summary": "Overall summary." });
        let response = send(state, post_json(&uri, &body.to_string())).await;
        assert_eq!(response.status(), 200);
    }

    /// A `git` command in `dir`, isolated from the developer's ambient git
    /// config and identity — the same construction
    /// `rdm-server/tests/change_reviews.rs` uses.
    #[cfg(feature = "git")]
    fn git(dir: &std::path::Path, args: &[&str]) -> std::process::Output {
        let out = std::process::Command::new("git")
            .args(args)
            .current_dir(dir)
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_INDEX_FILE")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .env("GIT_AUTHOR_NAME", "Fixture")
            .env("GIT_AUTHOR_EMAIL", "fixture@example.com")
            .env("GIT_COMMITTER_NAME", "Fixture")
            .env("GIT_COMMITTER_EMAIL", "fixture@example.com")
            .env("GIT_TERMINAL_PROMPT", "0")
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        out
    }

    /// Git-initializes `state.plan_root` with one commit and returns its
    /// full HEAD sha. `setup()` writes plan data through `FsStore`, which
    /// never touches git, so a test exercising `applied_commit`'s
    /// existence-check against the **plan repo** (a non-`change/<sha>`
    /// review target) needs this explicitly.
    #[cfg(feature = "git")]
    fn git_init_plan_root(state: &AppState) -> String {
        let dir = &state.plan_root;
        git(dir, &["init", "-b", "main"]);
        git(dir, &["add", "."]);
        git(dir, &["commit", "-m", "seed"]);
        String::from_utf8_lossy(&git(dir, &["rev-parse", "HEAD"]).stdout)
            .trim()
            .to_string()
    }

    // -- list --

    #[tokio::test]
    async fn list_reviews_empty_returns_empty_collection() {
        let (_dir, state) = setup();
        let response = send(&state, get_req("/projects/demo/reviews")).await;
        assert_eq!(response.status(), 200);
        assert_eq!(
            response.headers().get("content-type").unwrap(),
            "application/hal+json"
        );
        let json = json_body(response).await;
        assert_eq!(json["_links"]["self"]["href"], "/projects/demo/reviews");
        assert!(
            json.get("_embedded").is_none()
                || json["_embedded"]["reviews"].as_array().unwrap().is_empty()
        );
    }

    #[tokio::test]
    async fn list_reviews_embeds_the_list_operations_items() {
        let (_dir, state) = setup();
        let id = create_draft(&state, "task/fix-login", "ed").await;
        add_comment_ok(
            &state,
            &id,
            serde_json::json!({
                "body": "Tighten this.",
                "anchor": {
                    "anchor_type": "text-quote",
                    "quote": "quoted span",
                    "prefix": "the ",
                    "suffix": " here"
                }
            }),
        )
        .await;
        create_draft(&state, "roadmap/alpha", "bot").await;

        let response = send(&state, get_req("/projects/demo/reviews")).await;
        assert_eq!(response.status(), 200);
        let json = json_body(response).await;
        let items = json["_embedded"]["reviews"].as_array().unwrap();
        assert_eq!(items.len(), 2);
        let item = items
            .iter()
            .find(|i| i["id"] == serde_json::json!(id))
            .expect("created review present in list");
        // An item is the review as `review.list` gives it.
        assert_eq!(item["comments"].as_array().unwrap().len(), 1);
        assert_eq!(item["state"], "draft");
        assert_eq!(item["author"], "ed");
        assert_eq!(item["target"]["kind"], "task");
        assert_eq!(
            item["_links"]["self"]["href"],
            format!("/projects/demo/reviews/{id}")
        );
        assert_eq!(
            item["_links"]["target"]["href"],
            "/projects/demo/tasks/fix-login"
        );
        assert_eq!(item["_links"]["project"]["href"], "/projects/demo");
        assert_eq!(json["_links"]["project"]["href"], "/projects/demo");
    }

    #[tokio::test]
    async fn list_reviews_returns_newest_first() {
        let (_dir, state) = setup();
        // Review ids carry a random suffix within a minute, so id order is
        // arbitrary. Keep creating until creation order is not strictly
        // id-descending: then id order and newest-first order must differ,
        // so this test cannot pass by accident under an id-ordered listing.
        let mut created_ids = vec![
            create_draft(&state, "task/fix-login", "ed").await,
            create_draft(&state, "roadmap/alpha", "ed").await,
        ];
        while created_ids.windows(2).all(|w| w[0] > w[1]) {
            assert!(created_ids.len() < 16, "ids kept descending");
            created_ids.push(create_draft(&state, "task/fix-login", "ed").await);
        }

        let response = send(&state, get_req("/projects/demo/reviews")).await;
        assert_eq!(response.status(), 200);
        let json = json_body(response).await;
        let items = json["_embedded"]["reviews"].as_array().unwrap();
        assert_eq!(items.len(), created_ids.len());
        let keys: Vec<(chrono::DateTime<chrono::Utc>, String)> = items
            .iter()
            .map(|r| {
                (
                    r["created"].as_str().unwrap().parse().unwrap(),
                    r["id"].as_str().unwrap().to_string(),
                )
            })
            .collect();
        let mut sorted = keys.clone();
        sorted.sort_by(|a, b| b.cmp(a));
        assert_eq!(keys, sorted, "reviews not listed newest first");
    }

    #[tokio::test]
    async fn list_reviews_filter_by_on() {
        let (_dir, state) = setup();
        create_draft(&state, "task/fix-login", "ed").await;
        create_draft(&state, "roadmap/alpha", "ed").await;

        let response = send(&state, get_req("/projects/demo/reviews?on=roadmap/alpha")).await;
        assert_eq!(response.status(), 200);
        let json = json_body(response).await;
        let items = json["_embedded"]["reviews"].as_array().unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0]["target"]["kind"], "roadmap");
    }

    #[tokio::test]
    async fn list_reviews_filter_by_state_and_verdict() {
        let (_dir, state) = setup();
        let submitted = create_draft(&state, "task/fix-login", "ed").await;
        submit_ok(&state, &submitted, "request-changes").await;
        create_draft(&state, "roadmap/alpha", "ed").await;

        let response = send(&state, get_req("/projects/demo/reviews?state=submitted")).await;
        let json = json_body(response).await;
        let items = json["_embedded"]["reviews"].as_array().unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0]["id"], serde_json::json!(submitted));

        let response = send(
            &state,
            get_req("/projects/demo/reviews?verdict=request-changes"),
        )
        .await;
        let json = json_body(response).await;
        let items = json["_embedded"]["reviews"].as_array().unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0]["verdict"], "request-changes");

        // A draft with no verdict never matches a verdict filter.
        let response = send(&state, get_req("/projects/demo/reviews?verdict=approve")).await;
        let json = json_body(response).await;
        assert!(
            json.get("_embedded").is_none()
                || json["_embedded"]["reviews"].as_array().unwrap().is_empty()
        );
    }

    #[tokio::test]
    async fn list_reviews_filter_by_author() {
        let (_dir, state) = setup();
        create_draft(&state, "task/fix-login", "ed").await;
        create_draft(&state, "roadmap/alpha", "bot").await;

        let response = send(&state, get_req("/projects/demo/reviews?author=bot")).await;
        let json = json_body(response).await;
        let items = json["_embedded"]["reviews"].as_array().unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0]["author"], "bot");
    }

    #[tokio::test]
    async fn list_reviews_filter_by_open_comments() {
        let (_dir, state) = setup();
        // One open comment.
        let open = create_draft(&state, "task/fix-login", "ed").await;
        add_comment_ok(&state, &open, serde_json::json!({ "body": "Still open." })).await;
        // Its only comment is resolved.
        let resolved = create_draft(&state, "task/fix-login", "ed").await;
        add_comment_ok(
            &state,
            &resolved,
            serde_json::json!({ "body": "Declined." }),
        )
        .await;
        submit_ok(&state, &resolved, "comment").await;
        let uri = format!("/projects/demo/reviews/{resolved}/comments/1");
        let response = send(
            &state,
            patch_json(&uri, r#"{"status":"wont-fix","reply":"Not needed."}"#),
        )
        .await;
        assert_eq!(response.status(), 200);
        // No comments at all.
        create_draft(&state, "task/fix-login", "ed").await;

        let response = send(
            &state,
            get_req("/projects/demo/reviews?on=task/fix-login&open_comments=true"),
        )
        .await;
        assert_eq!(response.status(), 200);
        let json = json_body(response).await;
        let items = json["_embedded"]["reviews"].as_array().unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0]["id"], serde_json::json!(open));

        // `false` is no criterion, the same as leaving the parameter out.
        let response = send(
            &state,
            get_req("/projects/demo/reviews?open_comments=false"),
        )
        .await;
        let json = json_body(response).await;
        assert_eq!(json["_embedded"]["reviews"].as_array().unwrap().len(), 3);
    }

    #[tokio::test]
    async fn list_reviews_invalid_state_returns_400() {
        let (_dir, state) = setup();
        let response = send(&state, get_req("/projects/demo/reviews?state=bogus")).await;
        assert_eq!(response.status(), 400);
        assert_eq!(
            response.headers().get("content-type").unwrap(),
            "application/problem+json"
        );
        let json = json_body(response).await;
        let detail = json["detail"].as_str().unwrap();
        assert!(detail.contains("bogus"));
        assert!(
            detail.contains("draft"),
            "must list accepted values: {detail}"
        );
    }

    #[tokio::test]
    async fn list_reviews_invalid_verdict_returns_400() {
        let (_dir, state) = setup();
        let response = send(&state, get_req("/projects/demo/reviews?verdict=bogus")).await;
        assert_eq!(response.status(), 400);
        let json = json_body(response).await;
        assert!(json["detail"].as_str().unwrap().contains("approve"));
    }

    #[tokio::test]
    async fn list_reviews_invalid_on_returns_400() {
        let (_dir, state) = setup();
        let response = send(&state, get_req("/projects/demo/reviews?on=widget/alpha")).await;
        assert_eq!(response.status(), 400);
        let json = json_body(response).await;
        assert!(
            json["detail"].as_str().unwrap().contains("roadmap/<slug>"),
            "must show accepted forms"
        );
    }

    #[tokio::test]
    async fn list_reviews_project_not_found_returns_404() {
        let (_dir, state) = setup();
        let response = send(&state, get_req("/projects/nonexistent/reviews")).await;
        assert_eq!(response.status(), 404);
        assert_eq!(
            response.headers().get("content-type").unwrap(),
            "application/problem+json"
        );
        let json = json_body(response).await;
        let detail = json["detail"].as_str().unwrap();
        assert!(detail.contains("project not found"), "got: {detail}");
        assert!(detail.contains("nonexistent"), "got: {detail}");
    }

    // -- create --

    #[tokio::test]
    async fn create_review_returns_201_with_location() {
        let (_dir, state) = setup();
        let response = send(
            &state,
            post_json(
                "/projects/demo/reviews",
                r#"{"target":"phase/alpha/1","author":"ed"}"#,
            ),
        )
        .await;
        assert_eq!(response.status(), 201);
        assert_eq!(
            response.headers().get("content-type").unwrap(),
            "application/hal+json"
        );
        let location = response
            .headers()
            .get("location")
            .unwrap()
            .to_str()
            .unwrap()
            .to_string();
        let json = json_body(response).await;
        let id = json["id"].as_str().unwrap();
        assert_eq!(location, format!("/projects/demo/reviews/{id}"));
        assert_eq!(json["state"], "draft");
        assert_eq!(json["author"], "ed");
        // The phase-number reference resolved to the stem.
        assert_eq!(json["target"]["kind"], "phase");
        assert_eq!(json["target"]["stem"], "phase-1-one");
        assert_eq!(
            json["_links"]["target"]["href"],
            "/projects/demo/roadmaps/alpha/phases/phase-1-one"
        );
    }

    #[tokio::test]
    async fn create_review_with_summary_and_default_author() {
        let (_dir, state) = setup();
        let response = send(
            &state,
            post_json(
                "/projects/demo/reviews",
                r#"{"target":"task/fix-login","summary":"Initial notes."}"#,
            ),
        )
        .await;
        assert_eq!(response.status(), 201);
        let json = json_body(response).await;
        assert_eq!(json["body"], "Initial notes.");
        assert_eq!(json["author"], "api");
    }

    #[tokio::test]
    async fn create_review_invalid_target_returns_400() {
        let (_dir, state) = setup();
        let response = send(
            &state,
            post_json("/projects/demo/reviews", r#"{"target":"widget/alpha"}"#),
        )
        .await;
        assert_eq!(response.status(), 400);
        let json = json_body(response).await;
        assert!(json["detail"].as_str().unwrap().contains("roadmap/<slug>"));
    }

    #[tokio::test]
    async fn create_review_target_missing_returns_404() {
        let (_dir, state) = setup();
        let response = send(
            &state,
            post_json("/projects/demo/reviews", r#"{"target":"task/nonexistent"}"#),
        )
        .await;
        assert_eq!(response.status(), 404);
        let json = json_body(response).await;
        assert!(json["detail"].as_str().unwrap().contains("nonexistent"));
    }

    // -- get --

    #[tokio::test]
    async fn get_review_returns_detail_with_resolution() {
        let (_dir, state) = setup();
        let id = create_draft(&state, "task/fix-login", "ed").await;
        add_comment_ok(
            &state,
            &id,
            serde_json::json!({
                "body": "Tighten this.",
                "anchor": {
                    "anchor_type": "text-quote",
                    "quote": "quoted span",
                    "prefix": "the ",
                    "suffix": " here"
                }
            }),
        )
        .await;

        let response = send(&state, get_req(&format!("/projects/demo/reviews/{id}"))).await;
        assert_eq!(response.status(), 200);
        let json = json_body(response).await;
        assert_eq!(json["id"], serde_json::json!(id));
        assert_eq!(json["_links"]["project"]["href"], "/projects/demo");
        let c = &json["comments"][0];
        assert_eq!(c["body"], "Tighten this.");
        assert_eq!(c["anchor"]["anchor_type"], "text-quote");
        // FsStore has no history, so resolution lands on the current body.
        assert_eq!(c["resolution"]["state"], "resolved");
        assert_eq!(c["resolution"]["quote"], "quoted span");
        assert_eq!(c["resolution"]["body"], "current");
        assert!(c["resolution"]["range_start"].is_u64());
        assert!(c["resolution"]["range_end"].is_u64());
    }

    #[tokio::test]
    async fn get_review_unknown_anchor_round_trips_untouched() {
        let (_dir, state) = setup();
        let id = create_draft(&state, "task/fix-login", "ed").await;
        add_comment_ok(
            &state,
            &id,
            serde_json::json!({
                "body": "Future anchor kind.",
                "anchor": {
                    "anchor_type": "heading-path",
                    "start": 3,
                    "end": 7,
                    "extra": "keep-me"
                }
            }),
        )
        .await;

        let response = send(&state, get_req(&format!("/projects/demo/reviews/{id}"))).await;
        assert_eq!(response.status(), 200);
        let json = json_body(response).await;
        let anchor = &json["comments"][0]["anchor"];
        assert_eq!(anchor["anchor_type"], "heading-path");
        assert_eq!(anchor["start"], 3);
        assert_eq!(anchor["end"], 7);
        assert_eq!(anchor["extra"], "keep-me");
        assert_eq!(json["comments"][0]["resolution"]["state"], "unresolved");
    }

    #[tokio::test]
    async fn get_review_not_found_returns_404() {
        let (_dir, state) = setup();
        let response = send(&state, get_req("/projects/demo/reviews/nope")).await;
        assert_eq!(response.status(), 404);
        assert_eq!(
            response.headers().get("content-type").unwrap(),
            "application/problem+json"
        );
    }

    // -- add comment --

    #[tokio::test]
    async fn add_comment_returns_201_with_location() {
        let (_dir, state) = setup();
        let id = create_draft(&state, "task/fix-login", "ed").await;
        let uri = format!("/projects/demo/reviews/{id}/comments");
        let response = send(
            &state,
            post_json(&uri, r#"{"body":"Whole-document note."}"#),
        )
        .await;
        assert_eq!(response.status(), 201);
        assert_eq!(
            response
                .headers()
                .get("location")
                .unwrap()
                .to_str()
                .unwrap(),
            format!("/projects/demo/reviews/{id}/comments/1")
        );
        let json = json_body(response).await;
        assert_eq!(json["comments"][0]["id"], 1);
        assert_eq!(json["comments"][0]["status"], "open");
        assert_eq!(json["comments"][0]["resolution"]["state"], "unresolved");
    }

    #[tokio::test]
    async fn add_comment_records_anchor_state_and_intended_path() {
        let (dir, state) = setup();
        let head = "a".repeat(40);
        let id = seed_change_draft(dir.path(), &head, "ed");
        let uri = format!("/projects/demo/reviews/{id}/comments");
        let body = serde_json::json!({
            "body": "Dropped before asking.",
            "anchor_state": "outside-hunk",
            "intended_path": "src/lib.rs",
        });
        let response = send(&state, post_json(&uri, &body.to_string())).await;
        assert_eq!(response.status(), 201);
        let json = json_body(response).await;
        assert_eq!(json["comments"][0]["anchor_state"], "outside-hunk");
        assert_eq!(json["comments"][0]["intended_path"], "src/lib.rs");
    }

    #[tokio::test]
    async fn add_comment_without_anchor_or_state_is_whole_document() {
        let (_dir, state) = setup();
        let id = create_draft(&state, "task/fix-login", "ed").await;
        let uri = format!("/projects/demo/reviews/{id}/comments");
        let response = send(&state, post_json(&uri, r#"{"body":"Overall."}"#)).await;
        assert_eq!(response.status(), 201);
        let json = json_body(response).await;
        assert_eq!(json["comments"][0]["anchor_state"], "whole-document");
    }

    #[tokio::test]
    async fn add_comment_document_stores_the_plan_document_and_targets_it() {
        let (dir, state) = setup();
        let head = "a".repeat(40);
        let id = seed_change_draft(dir.path(), &head, "ed");
        let uri = format!("/projects/demo/reviews/{id}/comments");
        // A phase named by number is stored as its stem.
        let body = serde_json::json!({
            "body": "The second criterion contradicts the first.",
            "document": "phase/alpha/1",
        });
        let response = send(&state, post_json(&uri, &body.to_string())).await;
        assert_eq!(response.status(), 201);
        let json = json_body(response).await;
        let comment = &json["comments"][0];
        assert_eq!(comment["document"], "rdm:phase/alpha/phase-1-one");
        assert_eq!(comment["anchor_state"], "whole-document");
        assert_eq!(comment["target"]["level"], "plan-item");
        assert_eq!(comment["target"]["link"], "rdm:phase/alpha/phase-1-one");
        assert_eq!(json["anchors_degraded"], 0);

        // The count is carried by every response of the shared review JSON.
        let lost = serde_json::json!({
            "body": "Dropped before asking.",
            "anchor_state": "outside-hunk",
            "intended_path": "src/lib.rs",
        });
        let response = send(&state, post_json(&uri, &lost.to_string())).await;
        assert_eq!(response.status(), 201);
        assert_eq!(json_body(response).await["anchors_degraded"], 1);
        let fetched = send(&state, get_req(&format!("/projects/demo/reviews/{id}"))).await;
        let fetched = json_body(fetched).await;
        assert_eq!(fetched["anchors_degraded"], 1);
        assert_eq!(
            fetched["comments"][0]["document"],
            "rdm:phase/alpha/phase-1-one"
        );
    }

    #[tokio::test]
    async fn add_comment_unparsable_document_returns_400() {
        let (dir, state) = setup();
        let head = "a".repeat(40);
        let id = seed_change_draft(dir.path(), &head, "ed");
        let uri = format!("/projects/demo/reviews/{id}/comments");
        let response = send(
            &state,
            post_json(&uri, r#"{"body":"x","document":"not-a-ref"}"#),
        )
        .await;
        assert_eq!(response.status(), 400);
        let json = json_body(response).await;
        assert!(
            json["detail"].as_str().unwrap().contains("not-a-ref"),
            "{json}"
        );
    }

    /// Core's refusal of a `document` on a review that is not a change
    /// review surfaces as a 400, like the other comment-field usage errors.
    #[tokio::test]
    async fn add_comment_document_on_a_task_review_returns_400() {
        let (_dir, state) = setup();
        let id = create_draft(&state, "task/fix-login", "ed").await;
        let uri = format!("/projects/demo/reviews/{id}/comments");
        let response = send(
            &state,
            post_json(&uri, r#"{"body":"x","document":"phase/alpha/1"}"#),
        )
        .await;
        assert_eq!(response.status(), 400);
        let json = json_body(response).await;
        let detail = json["detail"].as_str().unwrap();
        assert!(detail.contains("task/fix-login"), "{detail}");
        assert!(detail.contains("`doc`"), "{detail}");
        // Nothing was stored.
        let fetched = send(&state, get_req(&format!("/projects/demo/reviews/{id}"))).await;
        assert_eq!(
            json_body(fetched).await["comments"]
                .as_array()
                .unwrap()
                .len(),
            0
        );
    }

    #[tokio::test]
    async fn add_comment_document_naming_a_change_or_an_intended_path_returns_400() {
        let (dir, state) = setup();
        let head = "a".repeat(40);
        let id = seed_change_draft(dir.path(), &head, "ed");
        let uri = format!("/projects/demo/reviews/{id}/comments");
        for body in [
            serde_json::json!({ "body": "x", "document": format!("change/{head}") }),
            serde_json::json!({
                "body": "x",
                "document": "task/fix-login",
                "intended_path": "src/lib.rs",
            }),
        ] {
            let response = send(&state, post_json(&uri, &body.to_string())).await;
            assert_eq!(response.status(), 400, "{body}");
        }
    }

    #[tokio::test]
    async fn add_comment_unknown_anchor_state_returns_400_listing_accepted_values() {
        let (_dir, state) = setup();
        let id = create_draft(&state, "task/fix-login", "ed").await;
        let uri = format!("/projects/demo/reviews/{id}/comments");
        let response = send(
            &state,
            post_json(&uri, r#"{"body":"x","anchor_state":"bogus"}"#),
        )
        .await;
        assert_eq!(response.status(), 400);
        let json = json_body(response).await;
        let detail = json["detail"].as_str().unwrap();
        for known in rdm_core::model::AnchorState::KNOWN {
            assert!(detail.contains(known.as_str()), "{detail}");
        }
    }

    /// Rewrites task `fix-login`'s body to four numbered lines.
    fn set_lined_task_body(state: &AppState) {
        let mut store = rdm_store_fs::FsStore::new(&state.plan_root);
        let mut task = rdm_ext_tasks::io::load_task(&store, "demo", "fix-login").unwrap();
        task.body = "one\ntwo\nthree\nfour\n".to_string();
        rdm_ext_tasks::io::write_task(&mut store, "demo", "fix-login", &task).unwrap();
        rdm_kernel::store::Store::commit(&mut store).unwrap();
    }

    #[tokio::test]
    async fn add_comment_line_stores_a_line_range_anchor_with_a_captured_snippet() {
        let (_dir, state) = setup();
        set_lined_task_body(&state);
        let id = create_draft(&state, "task/fix-login", "ed").await;
        let uri = format!("/projects/demo/reviews/{id}/comments");
        let response = send(
            &state,
            post_json(&uri, r#"{"body":"These two.","line":"2-3"}"#),
        )
        .await;
        assert_eq!(response.status(), 201);
        let posted = json_body(response).await;
        let expected = serde_json::json!({
            "anchor_type": "line-range",
            "start_line": 2,
            "end_line": 3,
            "snippet": "two\nthree",
        });
        assert_eq!(posted["comments"][0]["anchor"], expected);
        assert!(posted["comments"][0].get("anchor_state").is_none());

        let response = send(&state, get_req(&format!("/projects/demo/reviews/{id}"))).await;
        assert_eq!(response.status(), 200);
        let json = json_body(response).await;
        assert_eq!(json["comments"][0]["anchor"], expected);
        assert_eq!(json["comments"][0]["resolution"]["quote"], "two\nthree");
    }

    #[tokio::test]
    async fn add_comment_malformed_line_returns_400() {
        let (_dir, state) = setup();
        let id = create_draft(&state, "task/fix-login", "ed").await;
        let uri = format!("/projects/demo/reviews/{id}/comments");
        for bad in ["0", "3-1", "two", ""] {
            let body = serde_json::json!({ "body": "x", "line": bad });
            let response = send(&state, post_json(&uri, &body.to_string())).await;
            assert_eq!(response.status(), 400, "{bad:?}");
            let json = json_body(response).await;
            assert!(json["detail"].as_str().unwrap().contains("line"), "{json}");
        }
    }

    #[tokio::test]
    async fn add_comment_line_with_anchor_anchor_state_or_intended_path_returns_400() {
        let (_dir, state) = setup();
        let id = create_draft(&state, "task/fix-login", "ed").await;
        let uri = format!("/projects/demo/reviews/{id}/comments");
        for extra in [
            serde_json::json!({
                "anchor": {
                    "anchor_type": "text-quote",
                    "quote": "quoted span",
                    "prefix": "the ",
                    "suffix": " here"
                }
            }),
            serde_json::json!({ "anchor_state": "whole-document" }),
            serde_json::json!({ "intended_path": "src/lib.rs" }),
        ] {
            let mut body = serde_json::json!({ "body": "x", "line": "1" });
            body.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            let response = send(&state, post_json(&uri, &body.to_string())).await;
            assert_eq!(response.status(), 400, "{body}");
            let json = json_body(response).await;
            assert!(
                json["detail"].as_str().unwrap().contains("cannot"),
                "{body}: {json}"
            );
        }
    }

    /// A line range past the end of the document is a refusal of the
    /// caller's input: 400, its class in the reviews extension (it was 422
    /// while the refusal was a core error).
    #[tokio::test]
    async fn add_comment_out_of_range_line_returns_400() {
        let (_dir, state) = setup();
        let id = create_draft(&state, "task/fix-login", "ed").await;
        let uri = format!("/projects/demo/reviews/{id}/comments");
        let response = send(&state, post_json(&uri, r#"{"body":"x","line":"50"}"#)).await;
        assert_eq!(response.status(), 400);
        let json = json_body(response).await;
        assert!(
            json["detail"]
                .as_str()
                .unwrap()
                .contains("line 50 out of range"),
            "{json}"
        );
    }

    #[tokio::test]
    async fn add_comment_raw_line_range_anchor_returns_400_pointing_at_line() {
        let (_dir, state) = setup();
        let id = create_draft(&state, "task/fix-login", "ed").await;
        let uri = format!("/projects/demo/reviews/{id}/comments");
        let body = serde_json::json!({
            "body": "Forged.",
            "anchor": {
                "anchor_type": "line-range",
                "start_line": 1,
                "end_line": 1,
                "snippet": "not what the task says"
            }
        });
        let response = send(&state, post_json(&uri, &body.to_string())).await;
        assert_eq!(response.status(), 400);
        let json = json_body(response).await;
        assert!(
            json["detail"].as_str().unwrap().contains("`line`"),
            "{json}"
        );
    }

    #[tokio::test]
    async fn add_comment_anchor_with_anchor_state_returns_400() {
        let (_dir, state) = setup();
        let id = create_draft(&state, "task/fix-login", "ed").await;
        let uri = format!("/projects/demo/reviews/{id}/comments");
        let body = serde_json::json!({
            "body": "Both at once.",
            "anchor": {
                "anchor_type": "text-quote",
                "quote": "quoted span",
                "prefix": "the ",
                "suffix": " here"
            },
            "anchor_state": "outside-hunk",
        });
        let response = send(&state, post_json(&uri, &body.to_string())).await;
        assert_eq!(response.status(), 400);
        let json = json_body(response).await;
        assert!(
            json["detail"]
                .as_str()
                .unwrap()
                .contains("anchor cannot be combined with"),
            "{json}"
        );
    }

    #[tokio::test]
    async fn add_comment_empty_body_returns_400() {
        let (_dir, state) = setup();
        let id = create_draft(&state, "task/fix-login", "ed").await;
        let uri = format!("/projects/demo/reviews/{id}/comments");
        let response = send(&state, post_json(&uri, r#"{"body":"   "}"#)).await;
        assert_eq!(response.status(), 400);
        let json = json_body(response).await;
        assert!(
            json["detail"]
                .as_str()
                .unwrap()
                .contains("must not be empty")
        );
    }

    #[tokio::test]
    async fn add_comment_doc_scope_on_roadmap_review_succeeds() {
        let (_dir, state) = setup();
        let id = create_draft(&state, "roadmap/alpha", "ed").await;
        let uri = format!("/projects/demo/reviews/{id}/comments");
        let response = send(
            &state,
            post_json(
                &uri,
                r#"{"body":"Phase-scoped.","doc":{"kind":"phase","stem":"phase-1-one"}}"#,
            ),
        )
        .await;
        assert_eq!(response.status(), 201);
        let json = json_body(response).await;
        assert_eq!(json["comments"][0]["doc"]["stem"], "phase-1-one");
    }

    #[tokio::test]
    async fn add_comment_doc_on_task_review_returns_400() {
        let (_dir, state) = setup();
        let id = create_draft(&state, "task/fix-login", "ed").await;
        let uri = format!("/projects/demo/reviews/{id}/comments");
        let response = send(
            &state,
            post_json(
                &uri,
                r#"{"body":"Bad scope.","doc":{"kind":"phase","stem":"phase-1-one"}}"#,
            ),
        )
        .await;
        assert_eq!(response.status(), 400);
        let json = json_body(response).await;
        assert!(
            json["detail"].as_str().unwrap().contains("roadmap review"),
            "must explain doc scoping"
        );
    }

    #[tokio::test]
    async fn add_comment_doc_out_of_scope_returns_400() {
        let (_dir, state) = setup();
        let id = create_draft(&state, "roadmap/alpha", "ed").await;
        let uri = format!("/projects/demo/reviews/{id}/comments");
        let response = send(
            &state,
            post_json(
                &uri,
                r#"{"body":"Ghost phase.","doc":{"kind":"phase","stem":"ghost"}}"#,
            ),
        )
        .await;
        assert_eq!(response.status(), 400);
        let json = json_body(response).await;
        let detail = json["detail"].as_str().unwrap();
        assert!(detail.contains("out of scope"), "got: {detail}");
        assert!(detail.contains("ghost"), "got: {detail}");
    }

    #[tokio::test]
    async fn add_comment_after_submit_returns_409() {
        let (_dir, state) = setup();
        let id = create_draft(&state, "task/fix-login", "ed").await;
        submit_ok(&state, &id, "comment").await;
        let uri = format!("/projects/demo/reviews/{id}/comments");
        let response = send(&state, post_json(&uri, r#"{"body":"Too late."}"#)).await;
        assert_eq!(response.status(), 409);
        let json = json_body(response).await;
        assert!(json["detail"].as_str().unwrap().contains("not a draft"));
    }

    #[tokio::test]
    async fn add_comment_review_not_found_returns_404() {
        let (_dir, state) = setup();
        let response = send(
            &state,
            post_json("/projects/demo/reviews/nope/comments", r#"{"body":"x"}"#),
        )
        .await;
        assert_eq!(response.status(), 404);
        assert_eq!(
            response.headers().get("content-type").unwrap(),
            "application/problem+json"
        );
        let json = json_body(response).await;
        let detail = json["detail"].as_str().unwrap();
        assert!(detail.contains("review not found"), "got: {detail}");
        assert!(detail.contains("nope"), "got: {detail}");
    }

    // -- update comment --

    /// Creates a draft on the task with one anchored comment; returns the id.
    async fn draft_with_anchored_comment(state: &AppState) -> String {
        let id = create_draft(state, "task/fix-login", "ed").await;
        add_comment_ok(
            state,
            &id,
            serde_json::json!({
                "body": "Tighten this.",
                "anchor": {
                    "anchor_type": "text-quote",
                    "quote": "quoted span",
                    "prefix": "the ",
                    "suffix": " here"
                }
            }),
        )
        .await;
        id
    }

    #[tokio::test]
    async fn update_comment_draft_edits_body() {
        let (_dir, state) = setup();
        let id = draft_with_anchored_comment(&state).await;
        let uri = format!("/projects/demo/reviews/{id}/comments/1");
        let response = send(&state, patch_json(&uri, r#"{"body":"Reworded."}"#)).await;
        assert_eq!(response.status(), 200);
        let json = json_body(response).await;
        assert_eq!(json["comments"][0]["body"], "Reworded.");
        // Anchor untouched: absent key means keep.
        assert_eq!(json["comments"][0]["anchor"]["quote"], "quoted span");
    }

    #[tokio::test]
    async fn update_comment_empty_patch_keeps_everything() {
        let (_dir, state) = setup();
        let id = draft_with_anchored_comment(&state).await;
        let uri = format!("/projects/demo/reviews/{id}/comments/1");
        let response = send(&state, patch_json(&uri, "{}")).await;
        assert_eq!(response.status(), 200);
        let json = json_body(response).await;
        assert_eq!(json["comments"][0]["body"], "Tighten this.");
        assert_eq!(json["comments"][0]["anchor"]["quote"], "quoted span");
    }

    #[tokio::test]
    async fn update_comment_null_anchor_clears() {
        let (_dir, state) = setup();
        let id = draft_with_anchored_comment(&state).await;
        let uri = format!("/projects/demo/reviews/{id}/comments/1");
        let response = send(&state, patch_json(&uri, r#"{"anchor":null}"#)).await;
        assert_eq!(response.status(), 200);
        let json = json_body(response).await;
        assert!(json["comments"][0].get("anchor").is_none());
        assert_eq!(json["comments"][0]["resolution"]["state"], "unresolved");
    }

    #[tokio::test]
    async fn update_comment_anchor_value_sets() {
        let (_dir, state) = setup();
        let id = create_draft(&state, "task/fix-login", "ed").await;
        add_comment_ok(&state, &id, serde_json::json!({ "body": "No anchor yet." })).await;
        let uri = format!("/projects/demo/reviews/{id}/comments/1");
        let body = serde_json::json!({
            "anchor": {
                "anchor_type": "text-quote",
                "quote": "quoted span",
                "prefix": "the ",
                "suffix": " here"
            }
        });
        let response = send(&state, patch_json(&uri, &body.to_string())).await;
        assert_eq!(response.status(), 200);
        let json = json_body(response).await;
        assert_eq!(json["comments"][0]["anchor"]["quote"], "quoted span");
        assert_eq!(json["comments"][0]["resolution"]["state"], "resolved");
    }

    #[tokio::test]
    async fn update_comment_doc_set_and_clear() {
        let (_dir, state) = setup();
        let id = create_draft(&state, "roadmap/alpha", "ed").await;
        add_comment_ok(&state, &id, serde_json::json!({ "body": "Scoped later." })).await;
        let uri = format!("/projects/demo/reviews/{id}/comments/1");

        let response = send(
            &state,
            patch_json(&uri, r#"{"doc":{"kind":"phase","stem":"phase-1-one"}}"#),
        )
        .await;
        assert_eq!(response.status(), 200);
        let json = json_body(response).await;
        assert_eq!(json["comments"][0]["doc"]["stem"], "phase-1-one");

        let response = send(&state, patch_json(&uri, r#"{"doc":null}"#)).await;
        assert_eq!(response.status(), 200);
        let json = json_body(response).await;
        assert!(json["comments"][0].get("doc").is_none());
    }

    #[tokio::test]
    async fn update_comment_blank_body_returns_400() {
        let (_dir, state) = setup();
        let id = draft_with_anchored_comment(&state).await;
        let uri = format!("/projects/demo/reviews/{id}/comments/1");
        let response = send(&state, patch_json(&uri, r#"{"body":"   "}"#)).await;
        assert_eq!(response.status(), 400);
        let json = json_body(response).await;
        assert!(
            json["detail"]
                .as_str()
                .unwrap()
                .contains("must not be empty")
        );

        // The comment survives untouched.
        let response = send(&state, get_req(&format!("/projects/demo/reviews/{id}"))).await;
        let json = json_body(response).await;
        assert_eq!(json["comments"][0]["body"], "Tighten this.");
    }

    #[tokio::test]
    async fn update_comment_absent_doc_keeps_existing() {
        let (_dir, state) = setup();
        let id = create_draft(&state, "roadmap/alpha", "ed").await;
        add_comment_ok(
            &state,
            &id,
            serde_json::json!({
                "body": "Phase-scoped.",
                "doc": { "kind": "phase", "stem": "phase-1-one" }
            }),
        )
        .await;
        let uri = format!("/projects/demo/reviews/{id}/comments/1");
        // The `doc` key is absent from the patch: tri-state Keep, not Clear.
        let response = send(&state, patch_json(&uri, r#"{"body":"Reworded."}"#)).await;
        assert_eq!(response.status(), 200);
        let json = json_body(response).await;
        assert_eq!(json["comments"][0]["body"], "Reworded.");
        assert_eq!(json["comments"][0]["doc"]["stem"], "phase-1-one");
    }

    #[tokio::test]
    async fn update_comment_doc_out_of_scope_returns_400() {
        let (_dir, state) = setup();
        let id = create_draft(&state, "roadmap/alpha", "ed").await;
        add_comment_ok(&state, &id, serde_json::json!({ "body": "Scoped later." })).await;
        let uri = format!("/projects/demo/reviews/{id}/comments/1");
        let response = send(
            &state,
            patch_json(&uri, r#"{"doc":{"kind":"phase","stem":"ghost"}}"#),
        )
        .await;
        assert_eq!(response.status(), 400);
    }

    #[tokio::test]
    async fn update_comment_structural_after_submit_returns_409() {
        let (_dir, state) = setup();
        let id = draft_with_anchored_comment(&state).await;
        submit_ok(&state, &id, "request-changes").await;
        let uri = format!("/projects/demo/reviews/{id}/comments/1");
        let response = send(&state, patch_json(&uri, r#"{"body":"Late edit."}"#)).await;
        assert_eq!(response.status(), 409);
        let json = json_body(response).await;
        assert!(json["detail"].as_str().unwrap().contains("not a draft"));
    }

    #[tokio::test]
    async fn update_comment_resolution_before_submit_returns_409() {
        let (_dir, state) = setup();
        let id = draft_with_anchored_comment(&state).await;
        let uri = format!("/projects/demo/reviews/{id}/comments/1");
        let response = send(&state, patch_json(&uri, r#"{"status":"addressed"}"#)).await;
        assert_eq!(response.status(), 409);
        let json = json_body(response).await;
        assert!(
            json["detail"]
                .as_str()
                .unwrap()
                .contains("not been submitted")
        );
    }

    #[cfg(feature = "git")]
    #[tokio::test]
    async fn update_comment_resolution_after_submit_succeeds() {
        let (_dir, state) = setup();
        // A resolvable SHA from the fixture's own git repo — `applied_commit`
        // is now existence-checked against the plan repo for a non-`change`
        // target, so an arbitrary literal like the old "abc123" would be
        // refused. An abbreviated prefix proves the resolved full SHA is
        // what's stored.
        let head = git_init_plan_root(&state);
        let id = draft_with_anchored_comment(&state).await;
        submit_ok(&state, &id, "request-changes").await;
        let uri = format!("/projects/demo/reviews/{id}/comments/1");
        let body = serde_json::json!({
            "status": "addressed",
            "applied_commit": head[..8],
            "reply": "Done."
        });
        let response = send(&state, patch_json(&uri, &body.to_string())).await;
        assert_eq!(response.status(), 200);
        let json = json_body(response).await;
        assert_eq!(json["comments"][0]["status"], "addressed");
        assert_eq!(json["comments"][0]["applied_commit"], head.as_str());
        // The repository the SHA resolved in travels with it.
        assert_eq!(json["comments"][0]["applied_commit_repo"], "plan");
        assert_eq!(json["comments"][0]["reply"], "Done.");
    }

    /// The no-git sibling of `update_comment_resolution_after_submit_succeeds`:
    /// `status`/`reply` alone (no `applied_commit`, which requires git to
    /// verify) still resolve on a submitted review in a build with no git
    /// support at all. Keeps no-git coverage of the resolution path from
    /// shrinking to nothing now that the `applied_commit` case is git-only.
    #[cfg(not(feature = "git"))]
    #[tokio::test]
    async fn update_comment_resolution_status_and_reply_succeed_without_git() {
        let (_dir, state) = setup();
        let id = draft_with_anchored_comment(&state).await;
        submit_ok(&state, &id, "request-changes").await;
        let uri = format!("/projects/demo/reviews/{id}/comments/1");
        let body = serde_json::json!({
            "status": "addressed",
            "reply": "Done."
        });
        let response = send(&state, patch_json(&uri, &body.to_string())).await;
        assert_eq!(response.status(), 200);
        let json = json_body(response).await;
        assert_eq!(json["comments"][0]["status"], "addressed");
        assert_eq!(json["comments"][0]["reply"], "Done.");
    }

    /// AC11's no-git half: `applied_commit` cannot be verified without git,
    /// so it is refused outright — never silently accepted (which would be
    /// the fail-open failure mode a stub returning `Ok(sha.to_string())`
    /// would produce) — with a message naming the actual remedy.
    #[cfg(not(feature = "git"))]
    #[tokio::test]
    async fn update_comment_applied_commit_requires_git_support() {
        let (_dir, state) = setup();
        let id = draft_with_anchored_comment(&state).await;
        submit_ok(&state, &id, "request-changes").await;
        let uri = format!("/projects/demo/reviews/{id}/comments/1");
        let body =
            serde_json::json!({ "applied_commit": "c2d9db220824277d2518d7cbeab8560ddd7f9448" });
        let response = send(&state, patch_json(&uri, &body.to_string())).await;
        assert_eq!(response.status(), 400);
        let json = json_body(response).await;
        let detail = json["detail"].as_str().unwrap();
        assert!(detail.contains("does not resolve to a commit"), "{detail}");
        assert!(detail.contains("no git support"), "{detail}");
    }

    #[cfg(feature = "git")]
    #[tokio::test]
    async fn update_comment_applied_commit_nonexistent_sha_returns_400() {
        let (_dir, state) = setup();
        git_init_plan_root(&state);
        let id = draft_with_anchored_comment(&state).await;
        submit_ok(&state, &id, "request-changes").await;
        let uri = format!("/projects/demo/reviews/{id}/comments/1");
        let body = serde_json::json!({
            "applied_commit": "0123456789abcdef0123456789abcdef01234567",
        });
        let response = send(&state, patch_json(&uri, &body.to_string())).await;
        assert_eq!(response.status(), 400);
        let json = json_body(response).await;
        let detail = json["detail"].as_str().unwrap();
        assert!(
            detail.starts_with("`applied_commit` '0123456789abcdef0123456789abcdef01234567' does"),
            "{detail}"
        );
        assert!(detail.contains("does not resolve to a commit"), "{detail}");
        // Both places looked are named: the plan repo by its path, and the
        // source repo this project does not configure.
        assert!(
            detail.contains(&state.plan_root.display().to_string()),
            "{detail}"
        );
        assert!(
            detail.contains("the project's configured source repo"),
            "{detail}"
        );
    }

    /// A name such as `HEAD` resolves only in the repository the review's
    /// kind implies. On a change review whose source repo is unavailable it
    /// is refused, never resolved against the plan repo's unrelated `HEAD`.
    #[cfg(feature = "git")]
    #[tokio::test]
    async fn applied_commit_head_never_falls_through_to_the_other_repository() {
        let (dir, state) = setup();
        let head = "a".repeat(40);
        let id = seed_change_draft(dir.path(), &head, "ed");
        let uri = format!("/projects/demo/reviews/{id}/comments");
        let comment = serde_json::json!({ "body": "x", "intended_path": "src/lib.rs" });
        let response = send(&state, post_json(&uri, &comment.to_string())).await;
        assert_eq!(response.status(), 201);
        submit_ok(&state, &id, "request-changes").await;
        let plan_head = git_init_plan_root(&state);

        let uri = format!("/projects/demo/reviews/{id}/comments/1");
        let body = serde_json::json!({ "status": "addressed", "applied_commit": "HEAD" });
        let response = send(&state, patch_json(&uri, &body.to_string())).await;
        assert_eq!(response.status(), 400);
        let refusal = json_body(response).await["detail"]
            .as_str()
            .unwrap()
            .to_string();
        assert!(
            refusal.contains("does not resolve to a commit"),
            "{refusal}"
        );
        assert!(!refusal.contains("the plan repo at"), "{refusal}");

        // The plan repo's SHA itself is commit-shaped, so it does fall through.
        let body = serde_json::json!({ "status": "addressed", "applied_commit": plan_head });
        let response = send(&state, patch_json(&uri, &body.to_string())).await;
        assert_eq!(response.status(), 200);
        let json = json_body(response).await;
        assert_eq!(json["comments"][0]["applied_commit"], plan_head.as_str());
        assert_eq!(json["comments"][0]["applied_commit_repo"], "plan");
    }

    #[cfg(feature = "git")]
    #[tokio::test]
    async fn update_comment_applied_commit_correctable_after_addressed() {
        let (_dir, state) = setup();
        let head = git_init_plan_root(&state);
        let id = draft_with_anchored_comment(&state).await;
        submit_ok(&state, &id, "request-changes").await;
        let uri = format!("/projects/demo/reviews/{id}/comments/1");
        let addressed = send(
            &state,
            patch_json(
                &uri,
                &serde_json::json!({
                    "status": "addressed",
                    "applied_commit": head[..8],
                })
                .to_string(),
            ),
        )
        .await;
        assert_eq!(addressed.status(), 200);
        let review_uri = format!("/projects/demo/reviews/{id}");
        let close = send(&state, patch_json(&review_uri, r#"{"state":"addressed"}"#)).await;
        assert_eq!(close.status(), 200);

        // Correcting applied_commit/reply after the review has closed
        // succeeds, and neither the review's state nor the comment's status
        // changes.
        let correction = send(
            &state,
            patch_json(
                &uri,
                &serde_json::json!({
                    "applied_commit": head.as_str(),
                    "reply": "Corrected note.",
                })
                .to_string(),
            ),
        )
        .await;
        assert_eq!(correction.status(), 200);
        let json = json_body(correction).await;
        assert_eq!(json["state"], "addressed");
        assert_eq!(json["comments"][0]["status"], "addressed");
        assert_eq!(json["comments"][0]["applied_commit"], head.as_str());
        assert_eq!(json["comments"][0]["reply"], "Corrected note.");

        // A status change is still refused — 409, naming the real state.
        let status_change = send(&state, patch_json(&uri, r#"{"status":"wont-fix"}"#)).await;
        assert_eq!(status_change.status(), 409);
        let json = json_body(status_change).await;
        assert!(json["detail"].as_str().unwrap().contains("addressed"));
    }

    #[tokio::test]
    async fn update_comment_unknown_id_returns_404() {
        let (_dir, state) = setup();
        let id = draft_with_anchored_comment(&state).await;
        let uri = format!("/projects/demo/reviews/{id}/comments/99");
        let response = send(&state, patch_json(&uri, r#"{"body":"x"}"#)).await;
        assert_eq!(response.status(), 404);
        let json = json_body(response).await;
        assert!(json["detail"].as_str().unwrap().contains("99"));
    }

    #[tokio::test]
    async fn update_comment_non_numeric_id_returns_problem_json_400() {
        let (_dir, state) = setup();
        let id = draft_with_anchored_comment(&state).await;
        let uri = format!("/projects/demo/reviews/{id}/comments/first");
        let response = send(&state, patch_json(&uri, r#"{"body":"x"}"#)).await;
        assert_eq!(response.status(), 400);
        // Must be Problem+JSON, not axum's plain-text path rejection.
        assert_eq!(
            response.headers().get("content-type").unwrap(),
            "application/problem+json"
        );
        let json = json_body(response).await;
        let detail = json["detail"].as_str().unwrap();
        assert!(detail.contains("'first'"), "must name the bad id: {detail}");
        assert!(
            detail.contains("numeric id"),
            "must be actionable: {detail}"
        );
    }

    // -- submit --

    #[tokio::test]
    async fn submit_review_missing_verdict_returns_400() {
        let (_dir, state) = setup();
        let id = draft_with_anchored_comment(&state).await;
        let uri = format!("/projects/demo/reviews/{id}/submit");
        for body in [
            r#"{"summary":"Looks fine."}"#,
            r#"{"verdict":"","summary":"Looks fine."}"#,
            r#"{"verdict":"  ","summary":"Looks fine."}"#,
        ] {
            let response = send(&state, post_json(&uri, body)).await;
            assert_eq!(response.status(), 400, "{body}");
            let json = json_body(response).await;
            assert_eq!(
                json["detail"],
                format!(
                    "review '{id}' cannot be submitted without a verdict — provide approve, \
                     request-changes, or comment"
                ),
                "{body}"
            );
        }
        // The refused submits keep nothing, the summary included.
        let doc = rdm_ext_reviews::ops::get_review(&state.store(), "demo", &id).unwrap();
        assert_eq!(
            doc.frontmatter.state,
            rdm_ext_reviews::model::ReviewState::Draft
        );
        assert_eq!(doc.body, "");
    }

    #[tokio::test]
    async fn submit_empty_review_returns_400() {
        let (_dir, state) = setup();
        let id = create_draft(&state, "task/fix-login", "ed").await;
        let uri = format!("/projects/demo/reviews/{id}/submit");
        let response = send(&state, post_json(&uri, r#"{"verdict":"approve"}"#)).await;
        assert_eq!(response.status(), 400);
        let json = json_body(response).await;
        assert!(
            json["detail"]
                .as_str()
                .unwrap()
                .contains("no comments and no summary")
        );
    }

    #[tokio::test]
    async fn submit_review_succeeds_with_verdict_and_summary() {
        let (_dir, state) = setup();
        let id = create_draft(&state, "task/fix-login", "ed").await;
        let uri = format!("/projects/demo/reviews/{id}/submit");
        let response = send(
            &state,
            post_json(&uri, r#"{"verdict":"approve","summary":"Ship it."}"#),
        )
        .await;
        assert_eq!(response.status(), 200);
        let json = json_body(response).await;
        assert_eq!(json["state"], "submitted");
        assert_eq!(json["verdict"], "approve");
        // Stored bodies are normalized with a trailing newline.
        assert_eq!(json["body"], "Ship it.\n");
        assert!(json["submitted"].is_string());
    }

    /// `review.submit`'s `body` rule: a blank summary never replaces a
    /// non-empty one — refused as input, nothing submitted.
    #[tokio::test]
    async fn submit_blank_summary_returns_400_and_preserves_existing() {
        let (_dir, state) = setup();
        let response = send(
            &state,
            post_json(
                "/projects/demo/reviews",
                r#"{"target":"task/fix-login","author":"ed","summary":"Initial notes."}"#,
            ),
        )
        .await;
        assert_eq!(response.status(), 201);
        let id = json_body(response).await["id"]
            .as_str()
            .unwrap()
            .to_string();

        let uri = format!("/projects/demo/reviews/{id}/submit");
        let response = send(
            &state,
            post_json(&uri, r#"{"verdict":"approve","summary":"   "}"#),
        )
        .await;
        assert_eq!(response.status(), 400);
        let json = json_body(response).await;
        let detail = json["detail"].as_str().unwrap();
        assert!(detail.contains("blank"), "got: {detail}");

        let response = send(&state, get_req(&format!("/projects/demo/reviews/{id}"))).await;
        let json = json_body(response).await;
        assert_eq!(json["state"], "draft");
        assert_eq!(json["body"], "Initial notes.\n");
    }

    /// With no comments and no summary, a blank summary leaves nothing to
    /// submit: refused as input, the review still a draft.
    #[tokio::test]
    async fn submit_blank_summary_without_comments_is_refused() {
        let (_dir, state) = setup();
        let id = create_draft(&state, "task/fix-login", "ed").await;
        let uri = format!("/projects/demo/reviews/{id}/submit");
        let response = send(
            &state,
            post_json(&uri, r#"{"verdict":"approve","summary":""}"#),
        )
        .await;
        assert_eq!(response.status(), 400);
        let response = send(&state, get_req(&format!("/projects/demo/reviews/{id}"))).await;
        assert_eq!(json_body(response).await["state"], "draft");
    }

    #[tokio::test]
    async fn submit_twice_returns_409() {
        let (_dir, state) = setup();
        let id = create_draft(&state, "task/fix-login", "ed").await;
        submit_ok(&state, &id, "approve").await;
        let uri = format!("/projects/demo/reviews/{id}/submit");
        let response = send(&state, post_json(&uri, r#"{"verdict":"approve"}"#)).await;
        assert_eq!(response.status(), 409);
    }

    // -- transition (PATCH review) --

    #[tokio::test]
    async fn patch_review_dismiss_draft_succeeds() {
        let (_dir, state) = setup();
        let id = create_draft(&state, "task/fix-login", "ed").await;
        let uri = format!("/projects/demo/reviews/{id}");
        let response = send(&state, patch_json(&uri, r#"{"state":"dismissed"}"#)).await;
        assert_eq!(response.status(), 200);
        let json = json_body(response).await;
        assert_eq!(json["state"], "dismissed");
    }

    #[tokio::test]
    async fn patch_review_addressed_before_submit_returns_409() {
        let (_dir, state) = setup();
        let id = create_draft(&state, "task/fix-login", "ed").await;
        let uri = format!("/projects/demo/reviews/{id}");
        let response = send(&state, patch_json(&uri, r#"{"state":"addressed"}"#)).await;
        assert_eq!(response.status(), 409);
        let json = json_body(response).await;
        assert!(json["detail"].as_str().unwrap().contains("cannot move"));
    }

    #[tokio::test]
    async fn patch_review_addressed_with_open_comments_returns_409() {
        let (_dir, state) = setup();
        let id = draft_with_anchored_comment(&state).await;
        submit_ok(&state, &id, "request-changes").await;
        let uri = format!("/projects/demo/reviews/{id}");
        let response = send(&state, patch_json(&uri, r#"{"state":"addressed"}"#)).await;
        assert_eq!(response.status(), 409);
        let json = json_body(response).await;
        assert!(json["detail"].as_str().unwrap().contains("open comment"));
    }

    #[tokio::test]
    async fn patch_review_addressed_succeeds_after_comments_resolved() {
        let (_dir, state) = setup();
        let id = draft_with_anchored_comment(&state).await;
        submit_ok(&state, &id, "request-changes").await;
        let comment_uri = format!("/projects/demo/reviews/{id}/comments/1");
        let response = send(
            &state,
            patch_json(&comment_uri, r#"{"status":"addressed"}"#),
        )
        .await;
        assert_eq!(response.status(), 200);

        let uri = format!("/projects/demo/reviews/{id}");
        let response = send(&state, patch_json(&uri, r#"{"state":"addressed"}"#)).await;
        assert_eq!(response.status(), 200);
        let json = json_body(response).await;
        assert_eq!(json["state"], "addressed");
    }

    #[tokio::test]
    async fn patch_review_terminal_rejects_further_transition() {
        let (_dir, state) = setup();
        let id = create_draft(&state, "task/fix-login", "ed").await;
        let uri = format!("/projects/demo/reviews/{id}");
        let response = send(&state, patch_json(&uri, r#"{"state":"dismissed"}"#)).await;
        assert_eq!(response.status(), 200);
        let response = send(&state, patch_json(&uri, r#"{"state":"dismissed"}"#)).await;
        assert_eq!(response.status(), 409);
    }

    #[tokio::test]
    async fn patch_review_draft_state_value_returns_400() {
        let (_dir, state) = setup();
        let id = create_draft(&state, "task/fix-login", "ed").await;
        let uri = format!("/projects/demo/reviews/{id}");
        let response = send(&state, patch_json(&uri, r#"{"state":"draft"}"#)).await;
        assert_eq!(response.status(), 400);
        let json = json_body(response).await;
        let detail = json["detail"].as_str().unwrap();
        assert!(
            detail.contains("addressed") && detail.contains("dismissed"),
            "{detail}"
        );
    }

    // -- delete --

    #[tokio::test]
    async fn delete_draft_returns_204_and_removes() {
        let (_dir, state) = setup();
        let id = create_draft(&state, "task/fix-login", "ed").await;
        let uri = format!("/projects/demo/reviews/{id}");
        let response = send(&state, delete_req(&uri)).await;
        assert_eq!(response.status(), 204);
        let response = send(&state, get_req(&uri)).await;
        assert_eq!(response.status(), 404);
    }

    #[tokio::test]
    async fn delete_submitted_returns_409() {
        let (_dir, state) = setup();
        let id = create_draft(&state, "task/fix-login", "ed").await;
        submit_ok(&state, &id, "approve").await;
        let uri = format!("/projects/demo/reviews/{id}");
        let response = send(&state, delete_req(&uri)).await;
        assert_eq!(response.status(), 409);
        // Still there.
        let response = send(&state, get_req(&uri)).await;
        assert_eq!(response.status(), 200);
    }

    #[tokio::test]
    async fn delete_not_found_returns_404() {
        let (_dir, state) = setup();
        let response = send(&state, delete_req("/projects/demo/reviews/nope")).await;
        assert_eq!(response.status(), 404);
        assert_eq!(
            response.headers().get("content-type").unwrap(),
            "application/problem+json"
        );
        let json = json_body(response).await;
        let detail = json["detail"].as_str().unwrap();
        assert!(detail.contains("review not found"), "got: {detail}");
        assert!(detail.contains("nope"), "got: {detail}");
    }
    #[tokio::test]
    async fn malformed_stored_change_identity_refuses_read_and_list() {
        for field in ["head", "base"] {
            let (dir, state) = setup();
            let id = create_draft(&state, "task/fix-login", "tester").await;
            let path = dir.path().join(format!("projects/demo/reviews/{id}.md"));
            let mut doc = rdm_core::document::Document::<rdm_ext_reviews::model::Review>::parse(
                &std::fs::read_to_string(&path).unwrap(),
            )
            .unwrap();
            doc.frontmatter.target = rdm_core::model::ReviewTarget::Change {
                head: if field == "head" {
                    "--output=unsafe".into()
                } else {
                    "a".repeat(40)
                },
                base: Some(if field == "base" {
                    "HEAD".into()
                } else {
                    "b".repeat(40)
                }),
            };
            std::fs::write(path, doc.render().unwrap()).unwrap();
            for uri in [
                format!("/projects/demo/reviews/{id}"),
                "/projects/demo/reviews".into(),
            ] {
                let response = send(&state, get_req(&uri)).await;
                assert_eq!(response.status(), 500);
                let body = json_body(response).await;
                assert_eq!(body["status"], 500);
                assert!(body.get("detail").is_none());
            }
        }
    }
}
