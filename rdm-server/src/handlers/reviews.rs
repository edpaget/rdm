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
