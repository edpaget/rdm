//! Review REST endpoints: list, create, show, comment, submit, transition,
//! and delete document reviews.
//!
//! Unlike the task/roadmap/phase handlers, these routes are **API-only**
//! (HAL+JSON in, HAL+JSON out; errors as RFC 9457 Problem+JSON) — the web UI
//! over them arrives in a later phase, so there is no `Accept`-negotiated
//! HTML rendering here.
//!
//! All lifecycle rules (draft-only structural edits, submitted-only
//! resolutions, verdict-gated submit, resolved-comments-required
//! `addressed`) are enforced by `rdm_ext_reviews::ops` — this layer only
//! maps requests onto core ops and core errors onto Problem+JSON.

use axum::extract::rejection::JsonRejection;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use rdm_core::document::Document;
use rdm_core::model::{AnchorState, ReviewTarget};
use rdm_core::ops::BodyUpdate;
use rdm_ext_reviews::anchor::LineRange;
use rdm_ext_reviews::json::ReviewJson;
use rdm_ext_reviews::model::{
    Anchor, CommentDoc, Review, ReviewCommentStatus, ReviewState, Verdict,
};
use rdm_ext_reviews::ops::{
    AddComment, AnchorRequest, AnchorUpdate, CreateReview, DocUpdate, OnAnchorFailure,
    ReviewFilter, ReviewResolution, ReviewTransition, UpdateComment,
};

use crate::error::{json_rejection_response, problem_detail_into_response, validation_error};
use crate::extract::{hal_created_response, hal_response};
use crate::hal::{HalLink, HalResource};
use crate::problem::ProblemDetail;
use crate::state::AppState;

/// Maps a review or core error to its Problem+JSON response (reviews are
/// API-only, so there is no HTML error-page branch).
fn core_error(err: impl Into<rdm_ext_reviews::Error>) -> Response {
    crate::error::review_error_response(err.into(), crate::content_type::ResponseFormat::HalJson)
}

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

/// Builds the `target` link relation for a review: the reviewed roadmap,
/// phase, or task resource.
fn target_link(project: &str, target: &ReviewTarget) -> HalLink {
    HalLink::new(crate::review_views::target_detail_href(project, target))
}

/// Wraps a full review detail (metadata, summary, comments with resolution)
/// as a HAL resource with `self`, `project`, and `target` links, plus a
/// `follows` link to the followed review when the review is a follow-up.
///
/// `reading` is the one per-review read from
/// [`crate::source_repo::resolve_review_for_project`] — every endpoint that
/// returns a review detail calls it, so a change review's resolutions, notes,
/// source note, and per-comment targets are exactly what
/// `rdm review show --format json` reports.
fn review_resource(
    project: &str,
    id: &str,
    doc: &Document<Review>,
    reading: &ReviewResolution,
) -> HalResource<ReviewJson> {
    let resource = HalResource::new(
        rdm_ext_reviews::json::review_to_json(
            id,
            doc,
            &reading.resolutions,
            &reading.comment_notes,
            &reading.targets,
        )
        .with_source_note(reading.source_note.clone()),
        format!("/projects/{project}/reviews/{id}"),
    )
    .with_link("project", HalLink::new(format!("/projects/{project}")))
    .with_link("target", target_link(project, &doc.frontmatter.target));
    match &doc.frontmatter.follows {
        Some(followed) => resource.with_link(
            "follows",
            HalLink::new(format!("/projects/{project}/reviews/{followed}")),
        ),
        None => resource,
    }
}

/// Empty data for the reviews collection wrapper.
#[derive(Serialize)]
struct ReviewsCollection {}

/// One review in the list response: metadata only.
///
/// Deliberately lighter than the detail shape: the summary body, the
/// comments, and each comment's anchor resolution are omitted — resolving
/// anchors costs store reads per comment, so only
/// `GET /projects/:project/reviews/:id` pays for the resolution pass.
/// Clients follow an item's `self` link for the full detail.
#[derive(Serialize)]
struct ReviewListItem {
    /// Review id (also the file stem under `reviews/`).
    id: String,
    /// Who authored the review.
    author: String,
    /// The plan item under review (tagged on `kind`).
    target: ReviewTarget,
    /// Lifecycle state.
    state: ReviewState,
    /// Verdict stamped on submit; absent on drafts.
    #[serde(skip_serializing_if = "Option::is_none")]
    verdict: Option<Verdict>,
    /// When the review was started.
    created: DateTime<Utc>,
    /// When the review was submitted; absent on drafts.
    #[serde(skip_serializing_if = "Option::is_none")]
    submitted: Option<DateTime<Utc>>,
    /// Plan-repo HEAD when the review started, if recorded.
    #[serde(skip_serializing_if = "Option::is_none")]
    created_commit: Option<String>,
    /// Number of comments on the review.
    comment_count: usize,
}

impl ReviewListItem {
    /// Builds a list item from a loaded review document.
    fn from_doc(id: &str, doc: &Document<Review>) -> Self {
        let fm = &doc.frontmatter;
        ReviewListItem {
            id: id.to_string(),
            author: fm.author.clone(),
            target: fm.target.clone(),
            state: fm.state,
            verdict: fm.verdict,
            created: fm.created,
            submitted: fm.submitted,
            created_commit: fm.created_commit.clone(),
            comment_count: fm.comments.len(),
        }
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
/// newest first (see [`rdm_ext_reviews::ops::query_reviews`]).
pub async fn list_reviews(
    State(state): State<AppState>,
    Path(project): Path<String>,
    Query(filters): Query<ReviewFilters>,
) -> Result<Response, Response> {
    let store = state.store();

    let target = match &filters.on {
        Some(reference) => Some(
            rdm_core::model::parse_review_target_ref(state.kinds(), &store, &project, reference)
                .map_err(core_error)?,
        ),
        None => None,
    };
    let state_filter = match &filters.state {
        Some(s) => Some(s.parse::<ReviewState>().map_err(|_| {
            bad_request(format!(
                "invalid state filter: '{s}' (expected draft, submitted, addressed, or dismissed)"
            ))
        })?),
        None => None,
    };
    let verdict_filter = match &filters.verdict {
        Some(v) => Some(v.parse::<Verdict>().map_err(|_| {
            bad_request(format!(
                "invalid verdict filter: '{v}' (expected approve, request-changes, or comment)"
            ))
        })?),
        None => None,
    };

    // Newest first — the same listing `rdm review list` returns.
    let filtered = rdm_ext_reviews::ops::query_reviews(
        &store,
        &project,
        &ReviewFilter {
            target,
            state: state_filter,
            verdict: verdict_filter,
            author: filters.author.clone(),
            open_comments: filters.open_comments.unwrap_or(false),
            ..Default::default()
        },
    )
    .map_err(core_error)?;

    // Deliberately no anchor-resolution pass here: the list shape is
    // metadata-only (see `ReviewListItem`); only the detail route resolves.
    let mut embedded = Vec::new();
    for (id, doc) in &filtered {
        let item = HalResource::new(
            ReviewListItem::from_doc(id, doc),
            format!("/projects/{project}/reviews/{id}"),
        )
        .with_link("project", HalLink::new(format!("/projects/{project}")))
        .with_link("target", target_link(&project, &doc.frontmatter.target));
        embedded.push(serde_json::to_value(&item).expect("list item serialization cannot fail"));
    }

    let resource = HalResource::new(ReviewsCollection {}, format!("/projects/{project}/reviews"))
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

/// `POST /projects/:project/reviews` — start a new draft review.
pub async fn create_review(
    State(state): State<AppState>,
    Path(project): Path<String>,
    payload: Result<axum::Json<CreateReviewRequest>, JsonRejection>,
) -> Result<Response, Response> {
    let axum::Json(req) = payload.map_err(json_rejection_response)?;
    let mut store = state.store();
    let target =
        rdm_core::model::parse_review_target_ref(state.kinds(), &store, &project, &req.target)
            .map_err(core_error)?;
    let author = req
        .author
        .filter(|a| !a.trim().is_empty())
        .unwrap_or_else(|| "api".to_string());

    let mut host = state.host();

    let doc = rdm_core::ops::mutate_with(&mut store, |s| {
        rdm_ext_reviews::ops::create_review(
            &mut crate::host::hosted(s, &mut host),
            CreateReview {
                project: &project,
                author: &author,
                target: target.clone(),
                body: req.summary.as_deref(),
                implements: None,
                change_branch: None,
                follows: None,
            },
        )
    })
    .map_err(core_error)?;
    // One shared post-mutate helper for all 22 handler mutation
    // sites — the policy lives in `AppState`, and no handler ever
    // touches a commit primitive itself.
    state.post_mutate();

    let id = doc.frontmatter.id.clone();
    let location = format!("/projects/{project}/reviews/{id}");
    // A freshly created review has no comments, so the resolution slice is
    // empty by construction — but a change review still reports whether this
    // server could reach a source repository at all, so the note is never
    // silently absent on the create response either.
    let reading = crate::source_repo::resolve_review_for_project(
        state.kinds(),
        &store,
        &project,
        &doc.frontmatter,
    );
    Ok(hal_created_response(
        review_resource(&project, &id, &doc, &reading),
        &location,
    ))
}

/// `GET /projects/:project/reviews/:review_id` — full review detail,
/// including each comment's anchor resolution (resolved / drifted /
/// unresolved, with the quoted text and which body the range indexes) so
/// clients can highlight without extra calls.
pub async fn get_review(
    State(state): State<AppState>,
    Path((project, review_id)): Path<(String, String)>,
) -> Result<Response, Response> {
    let store = state.store();
    let doc = rdm_ext_reviews::ops::get_review(&store, &project, &review_id).map_err(core_error)?;
    let reading = crate::source_repo::resolve_review_for_project(
        state.kinds(),
        &store,
        &project,
        &doc.frontmatter,
    );
    Ok(hal_response(review_resource(
        &project, &review_id, &doc, &reading,
    )))
}

/// Request body for `POST /projects/:project/reviews/:review_id/comments`.
#[derive(Deserialize)]
pub struct AddCommentRequest {
    /// The comment text (Markdown). Must not be blank.
    body: String,
    /// Optional document scope (roadmap reviews only): points the comment
    /// at one of the roadmap's phases (`{"kind": "phase", "stem": ...}`).
    doc: Option<CommentDoc>,
    /// Optional anchor into the target's body (tagged on `anchor_type`).
    /// Unrecognized anchor types are stored and echoed back untouched. A
    /// `line-range` anchor is refused (400): request one with `line`.
    anchor: Option<Anchor>,
    /// A range of 1-based body lines to anchor to, `"N"` or `"N-M"` — the
    /// same grammar as `rdm review comment --line`. rdm captures the lines'
    /// text from the document at the review's `created_commit` as the
    /// anchor's snippet. A malformed value is a 422; a range past the end of
    /// that document is a 422; `line` alongside `anchor`, `anchor_state` or
    /// `intended_path` (or on a `change/` review) is a 400.
    line: Option<String>,
    /// Why an anchorless comment has no anchor — one of the
    /// [`rdm_core::model::AnchorState::KNOWN`] values. Parsed with
    /// `AnchorState::from_str` rather than deserialized, so an unknown value
    /// is a 422 instead of being stored as `Unknown`. Omitted, an anchorless
    /// comment is stamped `whole-document`. Refused alongside `anchor`.
    anchor_state: Option<String>,
    /// The repo-relative source path an anchorless `change/` review comment
    /// is about. Refused alongside `anchor` and on any other review kind.
    intended_path: Option<String>,
    /// The plan-repo document an anchorless `change/` review comment is
    /// about: `phase/<roadmap>/<stem-or-number>`, `task/<slug>`,
    /// `plan/<slug>` or `roadmap/<slug>` — the same grammar as
    /// `rdm review comment --document`. An unparsable reference is a 422; a
    /// reference to a missing item is a 404; `document` alongside `anchor`,
    /// `line`, `intended_path` or a lost-anchor `anchor_state`, on any other
    /// review kind, or naming a `change/` reference is a 400.
    document: Option<String>,
}

/// `POST /projects/:project/reviews/:review_id/comments` — add a comment to
/// a draft review.
pub async fn add_comment(
    State(state): State<AppState>,
    Path((project, review_id)): Path<(String, String)>,
    payload: Result<axum::Json<AddCommentRequest>, JsonRejection>,
) -> Result<Response, Response> {
    let axum::Json(req) = payload.map_err(json_rejection_response)?;
    if req.body.trim().is_empty() {
        return Err(validation_error(
            "comment body must not be empty".to_string(),
        ));
    }
    let anchor_state = match req.anchor_state.as_deref() {
        None => None,
        Some(raw) => Some(
            raw.parse::<AnchorState>()
                .map_err(|e| validation_error(e.to_string()))?,
        ),
    };
    let lines = match req.line.as_deref() {
        None => None,
        Some(raw) => Some(
            raw.parse::<LineRange>()
                .map_err(|e| validation_error(e.to_string()))?,
        ),
    };
    let mut store = state.store();
    // Parsed here so a phase number is stored as its stem; every refusal
    // about where a document may appear is core's.
    let document = match req.document.as_deref() {
        None => None,
        Some(raw) => Some(
            rdm_core::model::parse_review_target_ref(state.kinds(), &store, &project, raw)
                .map_err(|e| match e {
                    rdm_core::error::Error::InvalidReviewTargetRef(_) => {
                        validation_error(e.to_string())
                    }
                    other => core_error(other),
                })?,
        ),
    };
    let comment = AddComment {
        project: &project,
        review_id: &review_id,
        body: &req.body,
        doc: req.doc,
        anchor: req.anchor,
        anchor_state,
        intended_path: req.intended_path.as_deref(),
        document,
    };
    // A line anchor is captured at the review's `created_commit` (not
    // against the rendered current body, as a browser selection is): a line
    // number names a line of the version under review. With no `line`, the
    // empty request makes core fall through to a plain `add_comment`.
    let mut host = state.host();
    let doc = rdm_core::ops::mutate_with(&mut store, |s| {
        rdm_ext_reviews::ops::add_comment_with_anchor(
            &mut crate::host::hosted(s, &mut host),
            None::<&rdm_kernel::source::MemorySourceRepo>,
            comment,
            AnchorRequest {
                lines,
                ..Default::default()
            },
            OnAnchorFailure::Refuse,
        )
        .map(|added| added.doc)
    })
    .map_err(core_error)?;
    // One shared post-mutate helper for all 22 handler mutation
    // sites — the policy lives in `AppState`, and no handler ever
    // touches a commit primitive itself.
    state.post_mutate();

    let comment_id = doc
        .frontmatter
        .comments
        .last()
        .map(|c| c.id)
        .unwrap_or_default();
    let location = format!("/projects/{project}/reviews/{review_id}/comments/{comment_id}");
    let reading = crate::source_repo::resolve_review_for_project(
        state.kinds(),
        &store,
        &project,
        &doc.frontmatter,
    );
    Ok(hal_created_response(
        review_resource(&project, &review_id, &doc, &reading),
        &location,
    ))
}

/// Request body for
/// `PATCH /projects/:project/reviews/:review_id/comments/:comment_id`.
///
/// Structural fields (`body`, `anchor`, `doc`) are draft-only; resolution
/// fields (`status`, `applied_commit`, `reply`) are submitted-only. Which
/// set is legal given the review's current state is enforced by core, not
/// re-implemented here.
///
/// `anchor` and `doc` are tri-state: omit the key to keep the current
/// value, send `null` to clear it, or send a value to replace it.
#[derive(Deserialize, Default)]
pub struct UpdateCommentRequest {
    /// New comment text; omit to keep the existing body. Draft-only.
    body: Option<String>,
    /// Anchor update (omit = keep, `null` = clear, value = set). Draft-only.
    #[serde(default, deserialize_with = "tri_state")]
    anchor: Option<Option<Anchor>>,
    /// Document-scope update (omit = keep, `null` = clear, value = set).
    /// Draft-only.
    #[serde(default, deserialize_with = "tri_state")]
    doc: Option<Option<CommentDoc>>,
    /// New resolution status (addressed or wont-fix); omit to keep.
    /// Submitted-only.
    status: Option<ReviewCommentStatus>,
    /// Commit SHA recorded when the comment was addressed; omit to keep.
    /// Submitted-only.
    applied_commit: Option<String>,
    /// Agent reply note; omit to keep. Submitted-only.
    reply: Option<String>,
}

/// `PATCH /projects/:project/reviews/:review_id/comments/:comment_id` —
/// update one comment (structure while draft, resolution once submitted).
pub async fn update_comment(
    State(state): State<AppState>,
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
    // Same guard as add_comment: a blank replacement body would silently
    // empty the comment.
    if req.body.as_deref().is_some_and(|b| b.trim().is_empty()) {
        return Err(validation_error(
            "comment body must not be empty".to_string(),
        ));
    }

    let anchor = match req.anchor {
        None => AnchorUpdate::Keep,
        Some(None) => AnchorUpdate::Clear,
        Some(Some(a)) => AnchorUpdate::Set(a),
    };
    let doc_update = match req.doc {
        None => DocUpdate::Keep,
        Some(None) => DocUpdate::Clear,
        Some(Some(d)) => DocUpdate::Set(d),
    };

    let mut store = state.store();
    // `applied_commit` is resolved (format + existence, in the repository
    // the review's target kind implies, then in the other one) before the
    // mutation starts — a hard refusal, not the read path's
    // degrade-with-a-note pattern — so a SHA that fails validation never
    // reaches `update_comment`. The resolved full SHA is what gets stored,
    // not the caller's literal input, with the repository it resolved in.
    let resolved_applied_commit = match req.applied_commit.as_deref() {
        Some(sha) => {
            let review_doc = rdm_ext_reviews::ops::get_review(&store, &project, &review_id)
                .map_err(core_error)?;
            Some(
                crate::source_repo::resolve_applied_commit(
                    &store,
                    &project,
                    &state.plan_root,
                    &review_doc.frontmatter.target,
                    sha,
                )
                .map_err(bad_request)?,
            )
        }
        None => None,
    };
    let mut host = state.host();
    let doc = rdm_core::ops::mutate_with(&mut store, |s| {
        rdm_ext_reviews::ops::update_comment(
            &mut crate::host::hosted(s, &mut host),
            UpdateComment {
                project: &project,
                review_id: &review_id,
                comment_id,
                body: req.body.as_deref(),
                anchor,
                doc: doc_update,
                status: req.status,
                applied_commit: resolved_applied_commit
                    .as_ref()
                    .map(|(sha, _)| sha.as_str()),
                applied_commit_repo: resolved_applied_commit.as_ref().map(|(_, repo)| *repo),
                reply: req.reply.as_deref(),
            },
        )
    })
    .map_err(core_error)?;
    // One shared post-mutate helper for all 22 handler mutation
    // sites — the policy lives in `AppState`, and no handler ever
    // touches a commit primitive itself.
    state.post_mutate();

    let reading = crate::source_repo::resolve_review_for_project(
        state.kinds(),
        &store,
        &project,
        &doc.frontmatter,
    );
    Ok(hal_response(review_resource(
        &project, &review_id, &doc, &reading,
    )))
}

/// Request body for `POST /projects/:project/reviews/:review_id/submit`.
#[derive(Deserialize, Default)]
pub struct SubmitReviewRequest {
    /// Overall verdict (approve, request-changes, or comment). Omitting it
    /// surfaces core's "cannot be submitted without a verdict" error.
    verdict: Option<Verdict>,
    /// Replaces the review's summary body before submitting, if given.
    ///
    /// A blank (empty or whitespace-only) value is rejected with a 422
    /// rather than treated as "no summary": silently keeping the old
    /// summary would gaslight the caller, and passing it through would
    /// either clobber a non-empty summary with whitespace or produce a
    /// misleading "no comments and no summary" error. Omit the field to
    /// keep the existing summary. (Mirrors the CLI's blank `--body`
    /// handling in spirit.)
    summary: Option<String>,
}

/// `POST /projects/:project/reviews/:review_id/submit` — submit a draft
/// review with a verdict, locking its comment structure.
pub async fn submit_review(
    State(state): State<AppState>,
    Path((project, review_id)): Path<(String, String)>,
    payload: Result<axum::Json<SubmitReviewRequest>, JsonRejection>,
) -> Result<Response, Response> {
    let axum::Json(req) = payload.map_err(json_rejection_response)?;
    // A blank summary is rejected outright (see `SubmitReviewRequest`):
    // never passed to `set_summary`, so it can neither clobber an existing
    // summary nor fall through to a misleading "no summary" submit error.
    if req.summary.as_deref().is_some_and(|s| s.trim().is_empty()) {
        return Err(validation_error(
            "summary must not be blank — pass non-empty text, or omit the field to keep \
             the existing summary"
                .to_string(),
        ));
    }
    let mut store = state.store();
    let mut host = state.host();
    let doc = rdm_core::ops::mutate_with(&mut store, |s| {
        if let Some(summary) = &req.summary {
            rdm_ext_reviews::ops::set_summary(
                s,
                &project,
                &review_id,
                BodyUpdate::Set(summary.clone()),
            )?;
        }
        rdm_ext_reviews::ops::submit_review(
            &mut crate::host::hosted(s, &mut host),
            &project,
            &review_id,
            req.verdict,
        )
    });
    // One shared post-mutate helper for all 22 handler mutation sites — the
    // policy lives in `AppState`, and no handler ever touches a commit
    // primitive itself. It runs *after* `ops::mutate` returns (so the store's
    // staged writes are flushed and journaled before anything tries to commit
    // them) and *unconditionally* (a verdict submission with no summary is
    // still a mutation), exactly like the other 21 sites.
    state.post_mutate();
    let doc = doc.map_err(core_error)?;

    let reading = crate::source_repo::resolve_review_for_project(
        state.kinds(),
        &store,
        &project,
        &doc.frontmatter,
    );
    Ok(hal_response(review_resource(
        &project, &review_id, &doc, &reading,
    )))
}

/// Request body for `PATCH /projects/:project/reviews/:review_id`.
#[derive(Deserialize)]
pub struct UpdateReviewRequest {
    /// Terminal state to transition to: `addressed` or `dismissed`.
    state: ReviewState,
}

/// `PATCH /projects/:project/reviews/:review_id` — transition a review to a
/// terminal state (`addressed` or `dismissed`).
pub async fn update_review(
    State(state): State<AppState>,
    Path((project, review_id)): Path<(String, String)>,
    payload: Result<axum::Json<UpdateReviewRequest>, JsonRejection>,
) -> Result<Response, Response> {
    let axum::Json(req) = payload.map_err(json_rejection_response)?;
    let transition = match req.state {
        ReviewState::Addressed => ReviewTransition::Addressed,
        ReviewState::Dismissed => ReviewTransition::Dismissed,
        other => {
            return Err(validation_error(format!(
                "'{other}' is not a valid transition — pass 'addressed' or 'dismissed' \
                 (submission goes through POST .../submit, and nothing returns to draft)"
            )));
        }
    };
    let mut store = state.store();
    let doc = rdm_core::ops::mutate_with(&mut store, |s| {
        rdm_ext_reviews::ops::update_review(s, &project, &review_id, transition)
    })
    .map_err(core_error)?;
    // One shared post-mutate helper for all 22 handler mutation
    // sites — the policy lives in `AppState`, and no handler ever
    // touches a commit primitive itself.
    state.post_mutate();

    let reading = crate::source_repo::resolve_review_for_project(
        state.kinds(),
        &store,
        &project,
        &doc.frontmatter,
    );
    Ok(hal_response(review_resource(
        &project, &review_id, &doc, &reading,
    )))
}

/// `DELETE /projects/:project/reviews/:review_id` — delete a draft review.
///
/// Submitted and terminal reviews are part of the record and return `409
/// Conflict`; there is no force override at the API layer.
pub async fn delete_review(
    State(state): State<AppState>,
    Path((project, review_id)): Path<(String, String)>,
) -> Result<Response, Response> {
    let mut store = state.store();
    rdm_core::ops::mutate_with(&mut store, |s| {
        rdm_ext_reviews::ops::delete_review(s, &project, &review_id, false)
    })
    .map_err(core_error)?;
    // One shared post-mutate helper for all 22 handler mutation
    // sites — the policy lives in `AppState`, and no handler ever
    // touches a commit primitive itself.
    state.post_mutate();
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
    async fn list_reviews_returns_summaries_without_resolution() {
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
        // Metadata-only list shape: no body, no comments array, and — the
        // deliberate design point — no per-comment resolution pass.
        assert!(item.get("body").is_none());
        assert!(item.get("comments").is_none());
        assert_eq!(item["comment_count"], 1);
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
        let resolution_leak = serde_json::to_string(item).unwrap();
        assert!(
            !resolution_leak.contains("resolution"),
            "list items must not carry resolution: {resolution_leak}"
        );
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
        let (_dir, state) = setup();
        let head = "a".repeat(40);
        let id = create_draft(&state, &format!("change/{head}"), "ed").await;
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
        let (_dir, state) = setup();
        let head = "a".repeat(40);
        let id = create_draft(&state, &format!("change/{head}"), "ed").await;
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
    async fn add_comment_unparsable_document_returns_422() {
        let (_dir, state) = setup();
        let head = "a".repeat(40);
        let id = create_draft(&state, &format!("change/{head}"), "ed").await;
        let uri = format!("/projects/demo/reviews/{id}/comments");
        let response = send(
            &state,
            post_json(&uri, r#"{"body":"x","document":"not-a-ref"}"#),
        )
        .await;
        assert_eq!(response.status(), 422);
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
        assert!(detail.contains("--doc"), "{detail}");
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
        let (_dir, state) = setup();
        let head = "a".repeat(40);
        let id = create_draft(&state, &format!("change/{head}"), "ed").await;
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
    async fn add_comment_unknown_anchor_state_returns_422_listing_accepted_values() {
        let (_dir, state) = setup();
        let id = create_draft(&state, "task/fix-login", "ed").await;
        let uri = format!("/projects/demo/reviews/{id}/comments");
        let response = send(
            &state,
            post_json(&uri, r#"{"body":"x","anchor_state":"bogus"}"#),
        )
        .await;
        assert_eq!(response.status(), 422);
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
    async fn add_comment_malformed_line_returns_422() {
        let (_dir, state) = setup();
        let id = create_draft(&state, "task/fix-login", "ed").await;
        let uri = format!("/projects/demo/reviews/{id}/comments");
        for bad in ["0", "3-1", "two", ""] {
            let body = serde_json::json!({ "body": "x", "line": bad });
            let response = send(&state, post_json(&uri, &body.to_string())).await;
            assert_eq!(response.status(), 422, "{bad:?}");
            let json = json_body(response).await;
            assert!(
                json["detail"].as_str().unwrap().contains("line range"),
                "{json}"
            );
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
                json["detail"]
                    .as_str()
                    .unwrap()
                    .contains("anchored comment cannot also carry"),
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
                .contains("anchored comment cannot also carry"),
            "{json}"
        );
    }

    #[tokio::test]
    async fn add_comment_empty_body_returns_422() {
        let (_dir, state) = setup();
        let id = create_draft(&state, "task/fix-login", "ed").await;
        let uri = format!("/projects/demo/reviews/{id}/comments");
        let response = send(&state, post_json(&uri, r#"{"body":"   "}"#)).await;
        assert_eq!(response.status(), 422);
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
    async fn update_comment_blank_body_returns_422() {
        let (_dir, state) = setup();
        let id = draft_with_anchored_comment(&state).await;
        let uri = format!("/projects/demo/reviews/{id}/comments/1");
        let response = send(&state, patch_json(&uri, r#"{"body":"   "}"#)).await;
        assert_eq!(response.status(), 422);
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
        assert!(
            json["detail"]
                .as_str()
                .unwrap()
                .contains("requires git support")
        );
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
    #[test]
    fn applied_commit_head_never_falls_through_to_the_other_repository() {
        let (_dir, state) = setup();
        let plan_head = git_init_plan_root(&state);
        let store = state.store();
        let change = rdm_core::model::ReviewTarget::Change {
            head: "a".repeat(40),
            base: None,
        };
        let refusal = crate::source_repo::resolve_applied_commit(
            &store,
            "demo",
            &state.plan_root,
            &change,
            "HEAD",
        )
        .unwrap_err();
        assert!(
            refusal.contains("does not resolve to a commit"),
            "{refusal}"
        );
        assert!(!refusal.contains("the plan repo at"), "{refusal}");

        // The plan repo's SHA itself is commit-shaped, so it does fall through.
        assert_eq!(
            crate::source_repo::resolve_applied_commit(
                &store,
                "demo",
                &state.plan_root,
                &change,
                &plan_head,
            )
            .unwrap(),
            (plan_head, rdm_ext_reviews::model::CommitRepo::Plan)
        );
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
        let response = send(&state, post_json(&uri, "{}")).await;
        assert_eq!(response.status(), 400);
        let json = json_body(response).await;
        assert!(json["detail"].as_str().unwrap().contains("verdict"));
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

    #[tokio::test]
    async fn submit_blank_summary_returns_422_and_preserves_existing() {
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
        assert_eq!(response.status(), 422);
        let json = json_body(response).await;
        let detail = json["detail"].as_str().unwrap();
        assert!(detail.contains("must not be blank"), "got: {detail}");
        assert!(detail.contains("omit the field"), "got: {detail}");

        // Neither submitted nor clobbered: still a draft with the original
        // summary.
        let response = send(&state, get_req(&format!("/projects/demo/reviews/{id}"))).await;
        let json = json_body(response).await;
        assert_eq!(json["state"], "draft");
        assert_eq!(json["body"], "Initial notes.\n");
    }

    #[tokio::test]
    async fn submit_blank_summary_without_comments_names_the_blank_summary() {
        // With no comments and no existing summary, a blank summary must
        // fail on the blank value itself — not with core's "no comments and
        // no summary", which would gaslight a caller who *did* pass one.
        let (_dir, state) = setup();
        let id = create_draft(&state, "task/fix-login", "ed").await;
        let uri = format!("/projects/demo/reviews/{id}/submit");
        let response = send(
            &state,
            post_json(&uri, r#"{"verdict":"approve","summary":""}"#),
        )
        .await;
        assert_eq!(response.status(), 422);
        let json = json_body(response).await;
        let detail = json["detail"].as_str().unwrap();
        assert!(
            detail.contains("summary must not be blank"),
            "got: {detail}"
        );
        assert!(
            !detail.contains("no comments and no summary"),
            "must not claim no summary was passed: {detail}"
        );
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
    async fn patch_review_draft_state_value_returns_422() {
        let (_dir, state) = setup();
        let id = create_draft(&state, "task/fix-login", "ed").await;
        let uri = format!("/projects/demo/reviews/{id}");
        let response = send(&state, patch_json(&uri, r#"{"state":"draft"}"#)).await;
        assert_eq!(response.status(), 422);
        let json = json_body(response).await;
        assert!(
            json["detail"]
                .as_str()
                .unwrap()
                .contains("'addressed' or 'dismissed'")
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
