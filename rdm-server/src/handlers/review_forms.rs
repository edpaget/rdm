//! Plain-HTML-form endpoints for authoring reviews from the detail pages.
//!
//! These routes exist because native `<form>` elements only speak
//! `GET`/`POST` with urlencoded bodies, while the review REST API
//! (`crate::handlers::reviews`) is JSON-only and needs `PATCH`/`DELETE`
//! for half its operations. Each handler here is a thin urlencoded shim
//! over the reviews extension's operations — no business rule is
//! re-implemented at this layer.
//!
//! Every action follows Post/Redirect/Get: on success it `303`s back to
//! the reviewed document's detail page (with a `#review-draft` or
//! `#review-<id>` fragment); on a validation or lifecycle error it `303`s
//! back with the actionable error message in a `?draft_error=` query
//! parameter, which the detail page renders as an inline banner — never a
//! raw Problem+JSON body. Only requests that cannot name a page to return
//! to (unknown review id, malformed target reference from a tampered
//! hidden field) render the HTML error page directly.
//!
//! # Author identity
//!
//! There is no authentication. The visitor's name comes from the start
//! form's `author` field and is remembered in an `rdm_author` cookie
//! (percent-encoded, first `rdm_author=` pair wins when the `Cookie`
//! header carries several, and a blank or undecodable value counts as no
//! identity at all). The cookie only scopes which *draft* the panel
//! resumes — it is a convenience, not a security boundary.
//!
//! # Accepted limitations
//!
//! Consistent with the JSON API's no-auth posture, there are no ownership
//! checks anywhere in the server: any visitor can dismiss any submitted
//! review or delete any draft. The submit form treats a blank summary
//! textarea as "keep the current summary" (it sends no `body`) — the
//! textarea is pre-filled, so deliberate clearing is not possible from this
//! form.

use askama::Template;
use axum::extract::{Form, Path, State};
use axum::http::header::{ACCEPT, CONTENT_TYPE, COOKIE, SET_COOKIE};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use serde::Deserialize;

use rdm_core::model::ReviewTarget;
use rdm_host::{ErrorClass, ExtensionError};
use serde_json::{Value, json};

use crate::content_type::ResponseFormat;
use crate::error::extension_error_response;
use crate::extract::see_other_response;
use crate::handlers::reviews::submit_verdict;
use crate::host::{RequestCall, Session, request_actor};
use crate::review_views::{ReviewData, target_detail_href};
use crate::state::AppState;
use crate::templates::DraftPanelFragment;

/// Name of the cookie remembering the visitor's review-author identity.
const AUTHOR_COOKIE: &str = "rdm_author";

/// Fragment for draft-panel actions: the panel's DOM id on detail pages.
const DRAFT_FRAGMENT: &str = "review-draft";

/// Percent-encoding set for cookie and query values: everything outside
/// RFC 3986's unreserved characters (alphanumerics, `-`, `.`, `_`, `~`).
const ENCODE_SET: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

/// Percent-encodes a value for a cookie or query-string slot.
fn encode_value(value: &str) -> String {
    utf8_percent_encode(value, ENCODE_SET).to_string()
}

/// Reads the visitor's author identity from the `rdm_author` cookie.
///
/// Precedence: the first `rdm_author=` pair across the request's `Cookie`
/// headers wins; later duplicates are ignored. A value that fails
/// percent-decoding, is not UTF-8, or is blank after trimming counts as
/// **absent** identity (`None`) — it never becomes an empty author.
pub fn read_author_cookie(headers: &HeaderMap) -> Option<String> {
    let raw = headers
        .get_all(COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|header| header.split(';'))
        .find_map(|pair| pair.trim().strip_prefix("rdm_author="))?;
    let decoded = percent_decode_str(raw).decode_utf8().ok()?;
    let trimmed = decoded.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

/// Builds the `Set-Cookie` header remembering the author identity for a
/// year. `HttpOnly` (no script access needed), `SameSite=Lax`, path-wide.
fn author_cookie_header(author: &str) -> HeaderValue {
    HeaderValue::from_str(&format!(
        "{AUTHOR_COOKIE}={}; Path=/; Max-Age=31536000; SameSite=Lax; HttpOnly",
        encode_value(author)
    ))
    .expect("percent-encoded cookie value is always a valid header value")
}

/// `303 See Other` back to the detail page with a fragment.
fn redirect_ok(target_href: &str, fragment: &str) -> Response {
    see_other_response(&format!("{target_href}#{fragment}"))
}

/// `303 See Other` back to the detail page carrying an inline error
/// message in `?draft_error=`.
fn redirect_err(target_href: &str, fragment: &str, message: &str) -> Response {
    see_other_response(&format!(
        "{target_href}?draft_error={}#{fragment}",
        encode_value(message)
    ))
}

/// Whether the request asked for a JSON response (`Accept:
/// application/json`) — the progressively-enhanced client's signal. No-JS
/// browser form posts send `text/html` accepts and keep the PRG redirects.
///
/// Deliberately separate from `crate::content_type::ResponseFormat`, which
/// negotiates `application/hal+json` vs `text/html` for the resource
/// routes: this checks for the *bare* `application/json` the enhanced
/// client sends for panel-fragment responses. If a third consumer of
/// plain-JSON responses appears, promote this to a
/// `ResponseFormat::Json` variant instead of duplicating the check.
fn wants_json(headers: &HeaderMap) -> bool {
    headers
        .get(ACCEPT)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.contains("application/json"))
}

/// `{"error": …}` JSON with `status`, for the enhanced client's inline
/// error rendering.
fn json_error(status: StatusCode, message: &str) -> Response {
    (
        status,
        [(CONTENT_TYPE, "application/json")],
        serde_json::json!({ "error": message }).to_string(),
    )
        .into_response()
}

/// The answer to an action that failed with `err`.
///
/// A refusal by a rule — a `pre-write` or `validate` subscriber's, or a
/// gate's — is `409`: the HTML error page, or `{"error"}` for the enhanced
/// client. Every other failure (input the operation refused, something
/// named that does not exist, a conflict) is the PRG redirect back with
/// the message in `?draft_error=`, or a `400` `{"error"}` for the enhanced
/// client.
fn failed(err: &ExtensionError, json: bool, target_href: &str, fragment: &str) -> Response {
    match (err.class, json) {
        (ErrorClass::Refused, true) => json_error(StatusCode::CONFLICT, &err.message),
        (ErrorClass::Refused, false) => extension_error_response(err.clone(), ResponseFormat::Html),
        (_, true) => json_error(StatusCode::BAD_REQUEST, &err.message),
        (_, false) => redirect_err(target_href, fragment, &err.message),
    }
}

/// The HTML error page for `err`: for a request that cannot name a page to
/// return to.
fn error_page(err: ExtensionError) -> Response {
    extension_error_response(err, ResponseFormat::Html)
}

/// Renders the draft panel for `target` (a review target reference) as a
/// standalone HTML fragment (the same `_draft_panel.html` the detail pages
/// embed).
///
/// # Errors
///
/// A failing `roadmap.show` or `review.list`.
fn render_panel_fragment(
    session: &mut Session,
    project: &str,
    target: &str,
    author: Option<&str>,
) -> Result<String, ExtensionError> {
    let phases = match target.strip_prefix("roadmap/") {
        Some(roadmap) => crate::review_views::phases_of(
            &session
                .call(
                    "roadmap.show",
                    json!({ "project": project, "slug": roadmap, "no_body": true }),
                )?
                .output,
        ),
        None => Vec::new(),
    };
    let panel = crate::review_views::draft_panel(session, project, target, &phases, author)?;
    Ok(DraftPanelFragment {
        project: project.to_string(),
        panel,
    }
    .render()
    .expect("template rendering cannot fail"))
}

/// `200 OK` JSON `{"panel_html": …}` response carrying the re-rendered
/// draft panel (plus an optional `outcome` marker for the anchor route:
/// `"anchored"` or `"fallback"`).
fn json_panel_response(
    session: &mut Session,
    project: &str,
    target: &str,
    author: Option<&str>,
    outcome: Option<&str>,
) -> Response {
    match render_panel_fragment(session, project, target, author) {
        Ok(panel_html) => {
            let mut body = serde_json::json!({ "panel_html": panel_html });
            if let Some(o) = outcome {
                body["outcome"] = Value::from(o);
            }
            (
                StatusCode::OK,
                [(CONTENT_TYPE, "application/json")],
                body.to_string(),
            )
                .into_response()
        }
        Err(e) => json_error(StatusCode::BAD_REQUEST, &e.message),
    }
}

/// The review `review_id` (`review.show`) and the detail-page href of the
/// document it targets — the redirect destination for every action on an
/// existing review.
///
/// # Errors
///
/// The read's failure (an unknown review among them): there is no page to
/// return to.
fn review_and_href(
    session: &mut Session,
    project: &str,
    review_id: &str,
) -> Result<(ReviewData, String), ExtensionError> {
    let review: ReviewData = session.read(
        "review.show",
        json!({ "project": project, "review_id": review_id }),
    )?;
    let href = review.review_target().map_or_else(
        || format!("/projects/{project}"),
        |target| target_detail_href(project, &target),
    );
    Ok((review, href))
}

/// The operation `doc` reference of the flat `doc_stem` form field: blank
/// or absent means whole-document, anything else names a phase stem.
fn doc_reference(doc_stem: &str) -> Option<String> {
    let stem = doc_stem.trim();
    (!stem.is_empty()).then(|| format!("phase/{stem}"))
}

/// What one form action needs to run its calls: the request, whether the
/// enhanced client asked, and the visitor's identity.
struct FormRequest {
    call: RequestCall,
    json: bool,
    author: Option<String>,
}

impl FormRequest {
    /// The action's request on `project`, from `headers`.
    fn new(project: &str, headers: &HeaderMap) -> Self {
        FormRequest {
            call: RequestCall::new(project, request_actor(headers)),
            json: wants_json(headers),
            author: read_author_cookie(headers),
        }
    }
}

/// Runs `f` over one session for `request`, answering its response, or the
/// error page when the session itself failed.
async fn run_form(
    state: &AppState,
    request: RequestCall,
    f: impl FnOnce(&mut Session) -> Response + Send + 'static,
) -> Response {
    state.session(request, f).await.unwrap_or_else(error_page)
}

/// Form body for `POST /projects/:project/reviews/form`.
#[derive(Deserialize)]
pub struct StartReviewForm {
    /// The page document's target reference (hidden field).
    #[serde(default)]
    target: String,
    /// The visitor's name.
    #[serde(default)]
    author: String,
}

/// `POST /projects/:project/reviews/form` — start (or resume) the
/// visitor's draft review on a document.
///
/// If an open draft by the same author already exists on the target it is
/// resumed instead of duplicated (`review.list`), else one is started
/// (`review.start`). Sets the `rdm_author` cookie on success.
pub async fn start_review_form(
    State(state): State<AppState>,
    Path(project): Path<String>,
    headers: HeaderMap,
    Form(req): Form<StartReviewForm>,
) -> Response {
    // A bad target reference means a tampered or stale hidden field — there
    // is no trustworthy page to bounce back to, so error page it is.
    let target = match req.target.parse::<ReviewTarget>() {
        Ok(t) => t,
        Err(e) => {
            return error_page(ExtensionError::new(
                "server.invalid-target",
                e.to_string(),
                ErrorClass::InvalidInput,
            ));
        }
    };
    let target_href = target_detail_href(&project, &target);
    let author = req.author.trim().to_string();
    if author.is_empty() {
        return redirect_err(
            &target_href,
            DRAFT_FRAGMENT,
            "your name is required to start a review — enter it and try again",
        );
    }
    let request = FormRequest::new(&project, &headers);
    let on = req.target.trim().to_string();
    let cookie_author = author.clone();
    let mut response = run_form(&state, request.call, move |session| {
        let started =
            crate::review_views::own_draft(session, &project, &on, &author).and_then(|existing| {
                match existing {
                    // Resume semantics: one open draft per (document, author).
                    Some(_) => Ok(()),
                    None => session
                        .call(
                            "review.start",
                            json!({ "project": project, "on": on, "author": author }),
                        )
                        .map(|_| ()),
                }
            });
        match started {
            Ok(()) => redirect_ok(&target_href, DRAFT_FRAGMENT),
            Err(e) => failed(&e, false, &target_href, DRAFT_FRAGMENT),
        }
    })
    .await;
    if response.status() == StatusCode::SEE_OTHER
        && !response
            .headers()
            .get(axum::http::header::LOCATION)
            .and_then(|l| l.to_str().ok())
            .is_some_and(|l| l.contains("draft_error="))
    {
        response
            .headers_mut()
            .insert(SET_COOKIE, author_cookie_header(&cookie_author));
    }
    response
}

/// Form body for `POST /projects/:project/reviews/:review_id/form/comments`.
#[derive(Deserialize)]
pub struct AddCommentForm {
    /// Comment text (Markdown). Must not be blank.
    #[serde(default)]
    body: String,
    /// Optional phase stem scoping the comment (roadmap reviews only);
    /// blank means whole-document.
    #[serde(default)]
    doc_stem: String,
}

/// `POST /projects/:project/reviews/:review_id/form/comments` — add a
/// whole-document (or `doc`-scoped) comment to the draft
/// (`review.add-comment`).
///
/// Content-negotiated: browser form posts get the PRG `303`; the enhanced
/// client (`Accept: application/json`) gets `{"panel_html": …}` back so it
/// can refresh the panel without a page reload. The mutation is identical
/// either way.
pub async fn add_comment_form(
    State(state): State<AppState>,
    Path((project, review_id)): Path<(String, String)>,
    headers: HeaderMap,
    Form(req): Form<AddCommentForm>,
) -> Response {
    let request = FormRequest::new(&project, &headers);
    let (json, author) = (request.json, request.author);
    run_form(&state, request.call, move |session| {
        let (review, target_href) = match review_and_href(session, &project, &review_id) {
            Ok(read) => read,
            Err(e) => return error_page(e),
        };
        let mut input = json!({ "project": project, "review_id": review_id, "body": req.body });
        if let Some(doc) = doc_reference(&req.doc_stem) {
            input["doc"] = Value::from(doc);
        }
        match session.call("review.add-comment", input) {
            Ok(_) if json => json_panel_response(
                session,
                &project,
                &review.target.reference,
                author.as_deref(),
                None,
            ),
            Ok(_) => redirect_ok(&target_href, DRAFT_FRAGMENT),
            Err(e) => failed(&e, json, &target_href, DRAFT_FRAGMENT),
        }
    })
    .await
}

/// Form body for
/// `POST /projects/:project/reviews/:review_id/form/comments/anchor`.
///
/// Posted by the select-to-anchor client. `sel_start`/`sel_end` are byte
/// offsets into the markdown **source** of the document named by
/// `doc_stem` (blank = the review target's own body), and `rendered_text`
/// is the visible text the user selected. The offsets are treated as a
/// hint only — `review.anchor-selection` decides whether an anchor is
/// stored.
#[derive(Deserialize)]
pub struct AnchorCommentForm {
    /// Comment text (Markdown). Must not be blank.
    #[serde(default)]
    body: String,
    /// Document the offsets index: blank for the review target's own
    /// body, or a phase stem (roadmap reviews only).
    #[serde(default)]
    doc_stem: String,
    /// Selection start, as a byte offset into the source. Absent or
    /// unparsable values degrade to the no-anchor fallback.
    #[serde(default)]
    sel_start: String,
    /// Selection end, exclusive byte offset into the source.
    #[serde(default)]
    sel_end: String,
    /// The visible text the user selected in the rendered page.
    #[serde(default)]
    rendered_text: String,
}

/// Builds the fallback comment body when a selection could not be mapped:
/// the selected text as a blockquote plus a visible no-anchor note, ahead
/// of the user's comment.
fn fallback_comment_body(rendered_text: &str, comment: &str) -> String {
    let mut out = String::new();
    if !rendered_text.trim().is_empty() {
        for line in rendered_text.lines() {
            out.push_str("> ");
            out.push_str(line);
            out.push('\n');
        }
        out.push('\n');
    }
    out.push_str(
        "*(No anchor attached — the selection could not be mapped to the document source.)*\n\n",
    );
    out.push_str(comment);
    out
}

/// `POST /projects/:project/reviews/:review_id/form/comments/anchor` —
/// add a text-quote-anchored comment from a validated selection, degrading
/// to a general comment (selected text quoted, visible no-anchor note)
/// whenever the selection cannot be verified. A wrong anchor is never
/// stored.
///
/// `review.anchor-selection` validates the selection against the
/// **current** body of the comment's own document — the body the client's
/// offsets were computed against — and `review.add-comment` stores the
/// result.
pub async fn anchor_comment_form(
    State(state): State<AppState>,
    Path((project, review_id)): Path<(String, String)>,
    headers: HeaderMap,
    Form(req): Form<AnchorCommentForm>,
) -> Response {
    let request = FormRequest::new(&project, &headers);
    let (json, author) = (request.json, request.author);
    run_form(&state, request.call, move |session| {
        let (review, target_href) = match review_and_href(session, &project, &review_id) {
            Ok(read) => read,
            Err(e) => return error_page(e),
        };
        if req.body.trim().is_empty() {
            let message = "comment body must not be empty";
            return if json {
                json_error(StatusCode::BAD_REQUEST, message)
            } else {
                redirect_err(&target_href, DRAFT_FRAGMENT, message)
            };
        }
        let doc = doc_reference(&req.doc_stem);
        let anchor = match (
            req.sel_start.trim().parse::<u64>(),
            req.sel_end.trim().parse::<u64>(),
        ) {
            (Ok(start), Ok(end)) => {
                let mut input = json!({
                    "project": project,
                    "review_id": review_id,
                    "start": start,
                    "end": end,
                    "text": req.rendered_text,
                });
                if let Some(doc) = &doc {
                    input["doc"] = Value::from(doc.clone());
                }
                match session.call("review.anchor-selection", input) {
                    Ok(outcome) => outcome.output["anchor"].clone(),
                    Err(e) => return failed(&e, json, &target_href, DRAFT_FRAGMENT),
                }
            }
            _ => Value::Null,
        };
        let (anchor, body, outcome_label) = if anchor.is_null() {
            (
                None,
                fallback_comment_body(&req.rendered_text, &req.body),
                "fallback",
            )
        } else {
            (Some(anchor), req.body.clone(), "anchored")
        };
        let mut input = json!({ "project": project, "review_id": review_id, "body": body });
        if let Some(doc) = doc {
            input["doc"] = Value::from(doc);
        }
        if let Some(anchor) = anchor {
            input["anchor"] = anchor;
        }
        match session.call("review.add-comment", input) {
            Ok(_) if json => json_panel_response(
                session,
                &project,
                &review.target.reference,
                author.as_deref(),
                Some(outcome_label),
            ),
            Ok(_) => redirect_ok(&target_href, DRAFT_FRAGMENT),
            Err(e) => failed(&e, json, &target_href, DRAFT_FRAGMENT),
        }
    })
    .await
}

/// Form body for
/// `POST /projects/:project/reviews/:review_id/form/comments/:comment_id/edit`.
///
/// Full-state replacement (matching the other web edit forms): `body` is
/// the complete new text and `doc_stem` the complete new scope (blank =
/// whole document). Anchors are untouched by this form.
///
/// A posted scope equal to the comment's current one is not sent at all
/// (keep) rather than re-set: the operation revalidates a set scope against
/// the live phase list, so an untouched (possibly stale, deleted-phase)
/// scope must not be re-asserted just because the select posted its value
/// back.
#[derive(Deserialize)]
pub struct EditCommentForm {
    /// Replacement comment text (Markdown). Must not be blank.
    #[serde(default)]
    body: String,
    /// Replacement phase scope; blank clears back to whole-document.
    #[serde(default)]
    doc_stem: String,
}

/// The 404 for a comment id in a form URL that is not a number: a tampered
/// URL, not a user mistake worth a friendly banner.
fn bad_comment_id(review_id: &str, comment_id: &str) -> Response {
    error_page(ExtensionError::new(
        "server.comment-not-found",
        format!("review '{review_id}' has no comment '{comment_id}'"),
        ErrorClass::NotFound,
    ))
}

/// `POST /projects/:project/reviews/:review_id/form/comments/:comment_id/edit`
/// — replace a pending comment's text and scope (`review.edit-comment`).
pub async fn edit_comment_form(
    State(state): State<AppState>,
    Path((project, review_id, comment_id)): Path<(String, String, String)>,
    headers: HeaderMap,
    Form(req): Form<EditCommentForm>,
) -> Response {
    let Ok(comment) = comment_id.parse::<u32>() else {
        return bad_comment_id(&review_id, &comment_id);
    };
    let request = FormRequest::new(&project, &headers);
    let (json, author) = (request.json, request.author);
    run_form(&state, request.call, move |session| {
        let (review, target_href) = match review_and_href(session, &project, &review_id) {
            Ok(read) => read,
            Err(e) => return error_page(e),
        };
        let posted = req.doc_stem.trim();
        let current = review
            .comments
            .iter()
            .find(|c| c.id == comment)
            .and_then(|c| c.doc.as_ref())
            .map(|doc| doc.stem.as_str());
        let mut input = json!({
            "project": project,
            "review_id": review_id,
            "comment": comment,
            "body": req.body,
        });
        if Some(posted).filter(|stem| !stem.is_empty()) != current {
            input["doc"] = doc_reference(posted).map_or(Value::Null, Value::from);
        }
        match session.call("review.edit-comment", input) {
            Ok(_) if json => json_panel_response(
                session,
                &project,
                &review.target.reference,
                author.as_deref(),
                None,
            ),
            Ok(_) => redirect_ok(&target_href, DRAFT_FRAGMENT),
            Err(e) => failed(&e, json, &target_href, DRAFT_FRAGMENT),
        }
    })
    .await
}

/// `POST /projects/:project/reviews/:review_id/form/comments/:comment_id/remove`
/// — remove a pending comment from the draft (`review.remove-comment`).
pub async fn remove_comment_form(
    State(state): State<AppState>,
    Path((project, review_id, comment_id)): Path<(String, String, String)>,
    headers: HeaderMap,
) -> Response {
    let Ok(comment) = comment_id.parse::<u32>() else {
        return bad_comment_id(&review_id, &comment_id);
    };
    let request = FormRequest::new(&project, &headers);
    let (json, author) = (request.json, request.author);
    run_form(&state, request.call, move |session| {
        let (review, target_href) = match review_and_href(session, &project, &review_id) {
            Ok(read) => read,
            Err(e) => return error_page(e),
        };
        let input = json!({ "project": project, "review_id": review_id, "comment": comment });
        match session.call("review.remove-comment", input) {
            Ok(_) if json => json_panel_response(
                session,
                &project,
                &review.target.reference,
                author.as_deref(),
                None,
            ),
            Ok(_) => redirect_ok(&target_href, DRAFT_FRAGMENT),
            Err(e) => failed(&e, json, &target_href, DRAFT_FRAGMENT),
        }
    })
    .await
}

/// Form body for `POST /projects/:project/reviews/:review_id/form/submit`.
#[derive(Deserialize)]
pub struct SubmitReviewForm {
    /// Verdict radio value; empty when none was picked, which is refused.
    #[serde(default)]
    verdict: String,
    /// Summary textarea. Blank keeps the current summary: no `body` is
    /// sent.
    #[serde(default)]
    summary: String,
}

/// `POST /projects/:project/reviews/:review_id/form/submit` — submit the
/// draft with a verdict, making it public in the Reviews section
/// (`review.submit`).
pub async fn submit_review_form(
    State(state): State<AppState>,
    Path((project, review_id)): Path<(String, String)>,
    headers: HeaderMap,
    Form(req): Form<SubmitReviewForm>,
) -> Response {
    let request = FormRequest::new(&project, &headers);
    run_form(&state, request.call, move |session| {
        let target_href = match review_and_href(session, &project, &review_id) {
            Ok((_, href)) => href,
            Err(e) => return error_page(e),
        };
        let verdict = match submit_verdict(&review_id, Some(&req.verdict)) {
            Ok(verdict) => verdict,
            Err(e) => return failed(&e, false, &target_href, DRAFT_FRAGMENT),
        };
        let mut input = json!({ "project": project, "review_id": review_id, "verdict": verdict });
        if !req.summary.trim().is_empty() {
            input["body"] = Value::from(req.summary.clone());
        }
        match session.call("review.submit", input) {
            Ok(_) => redirect_ok(&target_href, &format!("review-{review_id}")),
            Err(e) => failed(&e, false, &target_href, DRAFT_FRAGMENT),
        }
    })
    .await
}

/// `POST /projects/:project/reviews/:review_id/form/dismiss` — dismiss a
/// submitted review from its public card (`review.update`).
pub async fn dismiss_review_form(
    State(state): State<AppState>,
    Path((project, review_id)): Path<(String, String)>,
    headers: HeaderMap,
) -> Response {
    let request = FormRequest::new(&project, &headers);
    run_form(&state, request.call, move |session| {
        let target_href = match review_and_href(session, &project, &review_id) {
            Ok((_, href)) => href,
            Err(e) => return error_page(e),
        };
        let fragment = format!("review-{review_id}");
        let input = json!({ "project": project, "review_id": review_id, "state": "dismissed" });
        match session.call("review.update", input) {
            Ok(_) => redirect_ok(&target_href, &fragment),
            Err(e) => failed(&e, false, &target_href, &fragment),
        }
    })
    .await
}

/// `POST /projects/:project/reviews/:review_id/form/delete` — delete the
/// visitor's draft (`review.delete`; submitted reviews are part of the
/// record, the operation refuses them and the error surfaces inline).
pub async fn delete_review_form(
    State(state): State<AppState>,
    Path((project, review_id)): Path<(String, String)>,
    headers: HeaderMap,
) -> Response {
    let request = FormRequest::new(&project, &headers);
    run_form(&state, request.call, move |session| {
        // Resolve the redirect destination *before* deleting the review.
        let target_href = match review_and_href(session, &project, &review_id) {
            Ok((_, href)) => href,
            Err(e) => return error_page(e),
        };
        let input = json!({ "project": project, "review_id": review_id });
        match session.call("review.delete", input) {
            Ok(_) => redirect_ok(&target_href, DRAFT_FRAGMENT),
            Err(e) => failed(&e, false, &target_href, DRAFT_FRAGMENT),
        }
    })
    .await
}

#[cfg(test)]
mod tests {
    use axum::http::Request;
    use rdm_extkit::test_support::seed::{SeedTask, seed_task};
    use tempfile::TempDir;
    use tower::ServiceExt;

    use rdm_ext_reviews::model::ReviewState;

    use super::read_author_cookie;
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
                body: Some("Roadmap body.\n"),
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
                body: Some("Phase body.\n"),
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
                body: Some("Task body.\n"),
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

    fn post_form(uri: &str, body: &str) -> Request<axum::body::Body> {
        Request::post(uri)
            .header("content-type", "application/x-www-form-urlencoded")
            .body(axum::body::Body::from(body.to_string()))
            .unwrap()
    }

    /// A form post from the enhanced client: `Accept: application/json`,
    /// carrying the author cookie the browser would send (the returned
    /// panel fragment is scoped to the visitor's own draft).
    fn post_form_json(uri: &str, body: &str) -> Request<axum::body::Body> {
        Request::post(uri)
            .header("content-type", "application/x-www-form-urlencoded")
            .header("accept", "application/json")
            .header("cookie", "rdm_author=ed")
            .body(axum::body::Body::from(body.to_string()))
            .unwrap()
    }

    async fn json_body(response: axum::response::Response) -> serde_json::Value {
        let body = axum::body::to_bytes(response.into_body(), 262144)
            .await
            .unwrap();
        serde_json::from_slice(&body).unwrap()
    }

    async fn send(state: &AppState, req: Request<axum::body::Body>) -> axum::response::Response {
        build_router(state.clone()).oneshot(req).await.unwrap()
    }

    /// The `Location` header, percent-decoded for message assertions.
    fn decoded_location(response: &axum::response::Response) -> String {
        let raw = response
            .headers()
            .get("location")
            .expect("redirect must carry Location")
            .to_str()
            .unwrap();
        percent_encoding::percent_decode_str(raw)
            .decode_utf8()
            .unwrap()
            .to_string()
    }

    /// All reviews in the demo project, straight from core.
    fn reviews(
        state: &AppState,
    ) -> Vec<(
        String,
        rdm_core::document::Document<rdm_ext_reviews::model::Review>,
    )> {
        rdm_ext_reviews::io::list_reviews(&state.store(), "demo").unwrap()
    }

    /// Starts a draft on `target` by `author` via the form route; returns
    /// its id.
    async fn start_draft(state: &AppState, target: &str, author: &str) -> String {
        let body = format!("target={}&author={author}", target.replace('/', "%2F"));
        let response = send(state, post_form("/projects/demo/reviews/form", &body)).await;
        assert_eq!(response.status(), 303);
        reviews(state)
            .into_iter()
            .find(|(_, doc)| {
                doc.frontmatter.author == author
                    && doc.frontmatter.state == ReviewState::Draft
                    && doc.frontmatter.target.label() == target
            })
            .map(|(id, _)| id)
            .expect("draft created")
    }

    // -- cookies --

    #[test]
    fn read_author_cookie_first_pair_wins() {
        let mut headers = axum::http::HeaderMap::new();
        headers.insert(
            axum::http::header::COOKIE,
            "rdm_author=first; other=x; rdm_author=second"
                .parse()
                .unwrap(),
        );
        assert_eq!(read_author_cookie(&headers).as_deref(), Some("first"));
    }

    #[test]
    fn read_author_cookie_first_pair_wins_across_headers() {
        let mut headers = axum::http::HeaderMap::new();
        headers.append(
            axum::http::header::COOKIE,
            "rdm_author=one".parse().unwrap(),
        );
        headers.append(
            axum::http::header::COOKIE,
            "rdm_author=two".parse().unwrap(),
        );
        assert_eq!(read_author_cookie(&headers).as_deref(), Some("one"));
    }

    #[test]
    fn read_author_cookie_invalid_utf8_is_absent() {
        // %ff%fe percent-decodes to bytes that are not valid UTF-8: no
        // identity, not a mangled one.
        let mut headers = axum::http::HeaderMap::new();
        headers.insert(
            axum::http::header::COOKIE,
            "rdm_author=%ff%fe".parse().unwrap(),
        );
        assert_eq!(read_author_cookie(&headers), None);
    }

    #[test]
    fn read_author_cookie_blank_value_is_absent() {
        for raw in ["rdm_author=", "rdm_author=%20%20", "rdm_author=+"] {
            let mut headers = axum::http::HeaderMap::new();
            headers.insert(axum::http::header::COOKIE, raw.parse().unwrap());
            // `+` is not decoded as a space in cookies, so the last case is
            // a literal plus — present. Only the first two are blank.
            if raw == "rdm_author=+" {
                assert_eq!(read_author_cookie(&headers).as_deref(), Some("+"));
            } else {
                assert_eq!(read_author_cookie(&headers), None, "raw: {raw}");
            }
        }
    }

    #[test]
    fn read_author_cookie_decodes_percent_encoding() {
        let mut headers = axum::http::HeaderMap::new();
        headers.insert(
            axum::http::header::COOKIE,
            "rdm_author=Ed%20Paget%20%F0%9F%8E%89".parse().unwrap(),
        );
        assert_eq!(
            read_author_cookie(&headers).as_deref(),
            Some("Ed Paget \u{1F389}")
        );
    }

    #[test]
    fn read_author_cookie_missing_is_none() {
        let headers = axum::http::HeaderMap::new();
        assert_eq!(read_author_cookie(&headers), None);
    }

    #[tokio::test]
    async fn author_cookie_round_trips_through_set_cookie() {
        let (_dir, state) = setup();
        let response = send(
            &state,
            post_form(
                "/projects/demo/reviews/form",
                "target=task%2Ffix-login&author=Ed%20Paget",
            ),
        )
        .await;
        assert_eq!(response.status(), 303);
        let set_cookie = response
            .headers()
            .get("set-cookie")
            .expect("start must set the author cookie")
            .to_str()
            .unwrap()
            .to_string();
        assert!(
            set_cookie.starts_with("rdm_author=Ed%20Paget;"),
            "{set_cookie}"
        );
        assert!(set_cookie.contains("SameSite=Lax"), "{set_cookie}");
        // The value read back is the original name.
        let mut headers = axum::http::HeaderMap::new();
        let pair = set_cookie.split(';').next().unwrap();
        headers.insert(axum::http::header::COOKIE, pair.parse().unwrap());
        assert_eq!(read_author_cookie(&headers).as_deref(), Some("Ed Paget"));
    }

    // -- start --

    #[tokio::test]
    async fn start_review_form_creates_draft_and_redirects() {
        let (_dir, state) = setup();
        let response = send(
            &state,
            post_form(
                "/projects/demo/reviews/form",
                "target=task%2Ffix-login&author=ed",
            ),
        )
        .await;
        assert_eq!(response.status(), 303);
        assert_eq!(
            decoded_location(&response),
            "/projects/demo/tasks/fix-login#review-draft"
        );
        let all = reviews(&state);
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].1.frontmatter.author, "ed");
        assert_eq!(all[0].1.frontmatter.state, ReviewState::Draft);
    }

    #[tokio::test]
    async fn start_review_form_resumes_existing_draft_same_author() {
        let (_dir, state) = setup();
        start_draft(&state, "task/fix-login", "ed").await;
        start_draft(&state, "task/fix-login", "ed").await;
        assert_eq!(reviews(&state).len(), 1, "same author+target must resume");
    }

    #[tokio::test]
    async fn start_review_form_different_author_creates_separate_draft() {
        let (_dir, state) = setup();
        start_draft(&state, "task/fix-login", "ed").await;
        start_draft(&state, "task/fix-login", "bot").await;
        assert_eq!(reviews(&state).len(), 2);
    }

    #[tokio::test]
    async fn start_review_form_blank_author_redirects_with_error() {
        let (_dir, state) = setup();
        let response = send(
            &state,
            post_form(
                "/projects/demo/reviews/form",
                "target=task%2Ffix-login&author=%20%20",
            ),
        )
        .await;
        assert_eq!(response.status(), 303);
        let location = decoded_location(&response);
        assert!(location.contains("draft_error="), "{location}");
        assert!(location.contains("your name is required"), "{location}");
        assert!(reviews(&state).is_empty(), "no phantom empty-author draft");
        assert!(
            response.headers().get("set-cookie").is_none(),
            "blank identity must not be remembered"
        );
    }

    #[tokio::test]
    async fn start_review_form_invalid_target_returns_html_error() {
        let (_dir, state) = setup();
        let response = send(
            &state,
            post_form("/projects/demo/reviews/form", "target=widget%2Fx&author=ed"),
        )
        .await;
        assert_eq!(response.status(), 400);
        assert!(
            response
                .headers()
                .get("content-type")
                .unwrap()
                .to_str()
                .unwrap()
                .contains("text/html")
        );
    }

    // -- add comment --

    #[tokio::test]
    async fn add_comment_form_whole_document_succeeds() {
        let (_dir, state) = setup();
        let id = start_draft(&state, "task/fix-login", "ed").await;
        let response = send(
            &state,
            post_form(
                &format!("/projects/demo/reviews/{id}/form/comments"),
                "body=General%20note.&doc_stem=",
            ),
        )
        .await;
        assert_eq!(response.status(), 303);
        assert_eq!(
            decoded_location(&response),
            "/projects/demo/tasks/fix-login#review-draft"
        );
        let doc = rdm_ext_reviews::ops::get_review(&state.store(), "demo", &id).unwrap();
        assert_eq!(doc.frontmatter.comments.len(), 1);
        assert_eq!(doc.frontmatter.comments[0].body, "General note.");
        assert!(doc.frontmatter.comments[0].doc.is_none());
    }

    #[tokio::test]
    async fn add_comment_form_doc_scoped_on_roadmap_review_succeeds() {
        let (_dir, state) = setup();
        let id = start_draft(&state, "roadmap/alpha", "ed").await;
        let response = send(
            &state,
            post_form(
                &format!("/projects/demo/reviews/{id}/form/comments"),
                "body=Phase-scoped.&doc_stem=phase-1-one",
            ),
        )
        .await;
        assert_eq!(response.status(), 303);
        let doc = rdm_ext_reviews::ops::get_review(&state.store(), "demo", &id).unwrap();
        let comment = &doc.frontmatter.comments[0];
        assert_eq!(comment.doc.as_ref().unwrap().stem, "phase-1-one");
    }

    #[tokio::test]
    async fn add_comment_form_blank_body_redirects_with_error() {
        let (_dir, state) = setup();
        let id = start_draft(&state, "task/fix-login", "ed").await;
        let response = send(
            &state,
            post_form(
                &format!("/projects/demo/reviews/{id}/form/comments"),
                "body=%20%20",
            ),
        )
        .await;
        assert_eq!(response.status(), 303);
        let location = decoded_location(&response);
        assert!(location.contains("must not be empty"), "{location}");
        let doc = rdm_ext_reviews::ops::get_review(&state.store(), "demo", &id).unwrap();
        assert!(doc.frontmatter.comments.is_empty());
    }

    #[tokio::test]
    async fn add_comment_form_doc_scope_on_task_review_redirects_with_error() {
        let (_dir, state) = setup();
        let id = start_draft(&state, "task/fix-login", "ed").await;
        let response = send(
            &state,
            post_form(
                &format!("/projects/demo/reviews/{id}/form/comments"),
                "body=Bad%20scope.&doc_stem=phase-1-one",
            ),
        )
        .await;
        assert_eq!(response.status(), 303);
        let location = decoded_location(&response);
        assert!(location.contains("roadmap review"), "{location}");
    }

    #[tokio::test]
    async fn add_comment_form_unknown_review_returns_html_404() {
        let (_dir, state) = setup();
        let response = send(
            &state,
            post_form("/projects/demo/reviews/nope/form/comments", "body=x"),
        )
        .await;
        assert_eq!(response.status(), 404);
        assert!(
            response
                .headers()
                .get("content-type")
                .unwrap()
                .to_str()
                .unwrap()
                .contains("text/html")
        );
    }

    // -- edit comment --

    #[tokio::test]
    async fn edit_comment_form_updates_body_and_scope() {
        let (_dir, state) = setup();
        let id = start_draft(&state, "roadmap/alpha", "ed").await;
        send(
            &state,
            post_form(
                &format!("/projects/demo/reviews/{id}/form/comments"),
                "body=Original.&doc_stem=phase-1-one",
            ),
        )
        .await;
        // Reword and clear the scope back to whole-document.
        let response = send(
            &state,
            post_form(
                &format!("/projects/demo/reviews/{id}/form/comments/1/edit"),
                "body=Reworded.&doc_stem=",
            ),
        )
        .await;
        assert_eq!(response.status(), 303);
        let doc = rdm_ext_reviews::ops::get_review(&state.store(), "demo", &id).unwrap();
        assert_eq!(doc.frontmatter.comments[0].body, "Reworded.");
        assert!(doc.frontmatter.comments[0].doc.is_none());

        // And set a scope again.
        let response = send(
            &state,
            post_form(
                &format!("/projects/demo/reviews/{id}/form/comments/1/edit"),
                "body=Reworded.&doc_stem=phase-1-one",
            ),
        )
        .await;
        assert_eq!(response.status(), 303);
        let doc = rdm_ext_reviews::ops::get_review(&state.store(), "demo", &id).unwrap();
        assert_eq!(
            doc.frontmatter.comments[0].doc.as_ref().unwrap().stem,
            "phase-1-one"
        );
    }

    #[tokio::test]
    async fn edit_comment_form_after_submit_redirects_with_error() {
        let (_dir, state) = setup();
        let id = start_draft(&state, "task/fix-login", "ed").await;
        send(
            &state,
            post_form(
                &format!("/projects/demo/reviews/{id}/form/comments"),
                "body=Note.",
            ),
        )
        .await;
        send(
            &state,
            post_form(
                &format!("/projects/demo/reviews/{id}/form/submit"),
                "verdict=comment&summary=",
            ),
        )
        .await;
        let response = send(
            &state,
            post_form(
                &format!("/projects/demo/reviews/{id}/form/comments/1/edit"),
                "body=Too%20late.",
            ),
        )
        .await;
        assert_eq!(response.status(), 303);
        let location = decoded_location(&response);
        assert!(location.contains("not a draft"), "{location}");
    }

    #[tokio::test]
    async fn edit_comment_form_non_numeric_id_returns_html_error() {
        let (_dir, state) = setup();
        let id = start_draft(&state, "task/fix-login", "ed").await;
        let response = send(
            &state,
            post_form(
                &format!("/projects/demo/reviews/{id}/form/comments/first/edit"),
                "body=x",
            ),
        )
        .await;
        assert_eq!(response.status(), 404);
    }

    #[tokio::test]
    async fn edit_comment_form_nonexistent_comment_id_redirects_with_error() {
        let (_dir, state) = setup();
        let id = start_draft(&state, "task/fix-login", "ed").await;
        let response = send(
            &state,
            post_form(
                &format!("/projects/demo/reviews/{id}/form/comments/9/edit"),
                "body=Valid%20text.",
            ),
        )
        .await;
        assert_eq!(response.status(), 303);
        let location = decoded_location(&response);
        assert!(location.contains("comment 9 not found"), "{location}");
    }

    /// Fetches a detail page as the given cookie identity.
    async fn get_html_with_cookie(state: &AppState, uri: &str, cookie: &str) -> String {
        let response = send(
            state,
            Request::get(uri)
                .header("accept", "text/html")
                .header("cookie", cookie)
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(response.status(), 200);
        let body = axum::body::to_bytes(response.into_body(), 262144)
            .await
            .unwrap();
        String::from_utf8(body.to_vec()).unwrap()
    }

    /// A draft comment scoped to a phase that is later deleted must keep
    /// its scope: the edit form renders a synthetic selected option for
    /// the stale stem, and a body-only edit that posts it back leaves
    /// `doc` untouched on disk instead of silently clearing it.
    #[tokio::test]
    async fn edit_comment_form_preserves_stale_phase_scope_after_phase_deleted() {
        let (_dir, state) = setup();
        let id = start_draft(&state, "roadmap/alpha", "ed").await;
        send(
            &state,
            post_form(
                &format!("/projects/demo/reviews/{id}/form/comments"),
                "body=Scoped%20note.&doc_stem=phase-1-one",
            ),
        )
        .await;

        // Delete the phase out from under the comment.
        {
            let mut store = state.store();
            rdm_kernel::store::Store::delete(
                &mut store,
                &rdm_ext_roadmaps::kind::phase_path("demo", "alpha", "phase-1-one"),
            )
            .unwrap();
            rdm_kernel::store::Store::commit(&mut store).unwrap();
        }

        // The edit form renders a synthetic selected option for the stale
        // stem (a select always posts a value; without this the browser
        // would default to "Whole roadmap" and clear the scope).
        let html =
            get_html_with_cookie(&state, "/projects/demo/roadmaps/alpha", "rdm_author=ed").await;
        assert!(
            html.contains(
                r#"<option value="phase-1-one" selected>Phase phase-1-one (deleted)</option>"#
            ),
            "synthetic stale-stem option must render selected: {html}"
        );

        // A body-only edit (the browser reposts the selected stale stem)
        // succeeds and the scope survives on disk.
        let response = send(
            &state,
            post_form(
                &format!("/projects/demo/reviews/{id}/form/comments/1/edit"),
                "body=Reworded%20note.&doc_stem=phase-1-one",
            ),
        )
        .await;
        assert_eq!(response.status(), 303);
        let location = decoded_location(&response);
        assert!(
            !location.contains("draft_error="),
            "unchanged stale scope must not error: {location}"
        );
        let doc = rdm_ext_reviews::ops::get_review(&state.store(), "demo", &id).unwrap();
        assert_eq!(doc.frontmatter.comments[0].body, "Reworded note.");
        assert_eq!(
            doc.frontmatter.comments[0].doc.as_ref().unwrap().stem,
            "phase-1-one",
            "stale scope must survive a body-only edit"
        );
    }

    /// Comment bodies render inside the draft panel's edit textareas:
    /// hostile text must not break out of the textarea or inject script.
    #[tokio::test]
    async fn draft_panel_escapes_textarea_breakout_in_comment_body() {
        let (_dir, state) = setup();
        let id = start_draft(&state, "task/fix-login", "ed").await;
        send(
            &state,
            post_form(
                &format!("/projects/demo/reviews/{id}/form/comments"),
                "body=%3C%2Ftextarea%3E%3Cscript%3Ealert(1)%3C%2Fscript%3E",
            ),
        )
        .await;
        let html =
            get_html_with_cookie(&state, "/projects/demo/tasks/fix-login", "rdm_author=ed").await;
        // Askama escapes with numeric character references.
        assert!(
            html.contains("&#60;/textarea&#62;&#60;script&#62;alert(1)&#60;/script&#62;"),
            "body must render as escaped entities: {html}"
        );
        assert!(
            !html.contains("<script>alert(1)</script>"),
            "no live script injection: {html}"
        );
        assert!(
            !html.contains("</textarea><script>"),
            "no textarea breakout: {html}"
        );
    }

    // -- remove comment --

    #[tokio::test]
    async fn remove_comment_form_removes_and_redirects() {
        let (_dir, state) = setup();
        let id = start_draft(&state, "task/fix-login", "ed").await;
        send(
            &state,
            post_form(
                &format!("/projects/demo/reviews/{id}/form/comments"),
                "body=Keep.",
            ),
        )
        .await;
        send(
            &state,
            post_form(
                &format!("/projects/demo/reviews/{id}/form/comments"),
                "body=Drop.",
            ),
        )
        .await;
        let response = send(
            &state,
            post_form(
                &format!("/projects/demo/reviews/{id}/form/comments/2/remove"),
                "",
            ),
        )
        .await;
        assert_eq!(response.status(), 303);
        let doc = rdm_ext_reviews::ops::get_review(&state.store(), "demo", &id).unwrap();
        assert_eq!(doc.frontmatter.comments.len(), 1);
        // Remaining ids are not renumbered.
        assert_eq!(doc.frontmatter.comments[0].id, 1);
        assert_eq!(doc.frontmatter.comments[0].body, "Keep.");
    }

    #[tokio::test]
    async fn remove_comment_form_unknown_id_redirects_with_error() {
        let (_dir, state) = setup();
        let id = start_draft(&state, "task/fix-login", "ed").await;
        let response = send(
            &state,
            post_form(
                &format!("/projects/demo/reviews/{id}/form/comments/9/remove"),
                "",
            ),
        )
        .await;
        assert_eq!(response.status(), 303);
        let location = decoded_location(&response);
        assert!(location.contains("comment 9 not found"), "{location}");
    }

    // -- submit --

    #[tokio::test]
    async fn submit_review_form_missing_verdict_redirects_with_error() {
        let (_dir, state) = setup();
        let id = start_draft(&state, "task/fix-login", "ed").await;
        send(
            &state,
            post_form(
                &format!("/projects/demo/reviews/{id}/form/comments"),
                "body=Note.",
            ),
        )
        .await;
        let response = send(
            &state,
            post_form(
                &format!("/projects/demo/reviews/{id}/form/submit"),
                "verdict=&summary=Looks%20fine.",
            ),
        )
        .await;
        assert_eq!(response.status(), 303);
        let location = decoded_location(&response);
        assert!(
            location.contains("provide approve, request-changes, or comment"),
            "{location}"
        );
        assert!(!location.contains("review.submit"), "{location}");
        assert!(!location.contains("/verdict"), "{location}");
        assert!(location.ends_with("#review-draft"), "{location}");
        // The refused submit keeps nothing of the form, its summary included.
        let doc = rdm_ext_reviews::ops::get_review(&state.store(), "demo", &id).unwrap();
        assert_eq!(doc.frontmatter.state, ReviewState::Draft);
        assert_eq!(doc.body, "");
    }

    #[tokio::test]
    async fn submit_review_form_succeeds_and_redirects_to_public_anchor() {
        let (_dir, state) = setup();
        let id = start_draft(&state, "task/fix-login", "ed").await;
        send(
            &state,
            post_form(
                &format!("/projects/demo/reviews/{id}/form/comments"),
                "body=Note.",
            ),
        )
        .await;
        let response = send(
            &state,
            post_form(
                &format!("/projects/demo/reviews/{id}/form/submit"),
                "verdict=request-changes&summary=Overall%20summary.",
            ),
        )
        .await;
        assert_eq!(response.status(), 303);
        assert_eq!(
            decoded_location(&response),
            format!("/projects/demo/tasks/fix-login#review-{id}")
        );
        let doc = rdm_ext_reviews::ops::get_review(&state.store(), "demo", &id).unwrap();
        assert_eq!(doc.frontmatter.state, ReviewState::Submitted);
        assert_eq!(
            doc.frontmatter.verdict,
            Some(rdm_ext_reviews::model::Verdict::RequestChanges)
        );
        assert_eq!(doc.body, "Overall summary.\n");
    }

    #[tokio::test]
    async fn submit_review_form_blank_summary_keeps_existing_summary() {
        let (_dir, state) = setup();
        let id = start_draft(&state, "task/fix-login", "ed").await;
        // Seed a summary through core, then submit with a blank textarea.
        {
            let mut store = state.store();
            rdm_ext_reviews::ops::set_summary(
                &mut store,
                "demo",
                &id,
                rdm_core::ops::BodyUpdate::Set("Existing notes.".to_string()),
            )
            .unwrap();
            rdm_kernel::store::Store::commit(&mut store).unwrap();
        }
        let response = send(
            &state,
            post_form(
                &format!("/projects/demo/reviews/{id}/form/submit"),
                "verdict=approve&summary=%20%20",
            ),
        )
        .await;
        assert_eq!(response.status(), 303);
        let doc = rdm_ext_reviews::ops::get_review(&state.store(), "demo", &id).unwrap();
        assert_eq!(doc.frontmatter.state, ReviewState::Submitted);
        assert_eq!(doc.body, "Existing notes.\n");
    }

    #[tokio::test]
    async fn submit_review_form_invalid_verdict_redirects_with_error() {
        let (_dir, state) = setup();
        let id = start_draft(&state, "task/fix-login", "ed").await;
        let response = send(
            &state,
            post_form(
                &format!("/projects/demo/reviews/{id}/form/submit"),
                "verdict=bogus&summary=x",
            ),
        )
        .await;
        assert_eq!(response.status(), 303);
        let location = decoded_location(&response);
        assert!(location.contains("/verdict"), "{location}");
        assert!(location.contains("bogus"), "{location}");
        assert!(location.contains("approve"), "{location}");
    }

    /// The plan file `slug` in the demo project, as on disk.
    fn plan_file(dir: &TempDir, slug: &str) -> std::path::PathBuf {
        dir.path().join(format!("projects/demo/plans/{slug}.md"))
    }

    /// The review file `id` in the demo project, as on disk.
    fn review_file(dir: &TempDir, id: &str) -> std::path::PathBuf {
        dir.path().join(format!("projects/demo/reviews/{id}.md"))
    }

    #[tokio::test]
    async fn submit_review_form_on_a_plan_applies_the_verdict_to_the_plan() {
        let (dir, state) = setup();
        {
            let mut store = state.store();
            rdm_ext_plans::ops::create_plan(
                &mut crate::test_hosted(&mut store, &mut crate::test_host().host()),
                rdm_ext_plans::ops::CreatePlan {
                    project: "demo",
                    slug: "p1",
                    title: "P1",
                    implements: rdm_core::model::ReviewTarget::from(
                        rdm_core::item_ref::ItemRef::Task {
                            slug: "fix-login".to_string(),
                        },
                    ),
                    supersedes: None,
                    body: None,
                },
            )
            .unwrap();
            rdm_kernel::store::Store::commit(&mut store).unwrap();
        }
        let id = start_draft(&state, "plan/p1", "ed").await;
        let response = send(
            &state,
            post_form(
                &format!("/projects/demo/reviews/{id}/form/submit"),
                "verdict=approve&summary=Looks%20right.",
            ),
        )
        .await;
        assert_eq!(response.status(), 303);
        assert_eq!(
            decoded_location(&response),
            format!("/projects/demo/docs/plan/p1#review-{id}")
        );
        let doc = rdm_ext_reviews::ops::get_review(&state.store(), "demo", &id).unwrap();
        assert_eq!(doc.frontmatter.state, ReviewState::Submitted);
        let plan_md = std::fs::read_to_string(plan_file(&dir, "p1")).unwrap();
        assert!(plan_md.contains("status: approved"), "{plan_md}");
    }

    #[tokio::test]
    async fn submit_review_form_whose_plan_cannot_be_read_changes_neither_file() {
        let (dir, state) = setup();
        {
            let mut store = state.store();
            rdm_kernel::store::Store::write(
                &mut store,
                &rdm_ext_plans::kind::plan_path("demo", "p1"),
                "---\nplan: [unclosed\n---\n".to_string(),
            )
            .unwrap();
            rdm_kernel::store::Store::commit(&mut store).unwrap();
        }
        let id = start_draft(&state, "plan/p1", "ed").await;
        let plan_before = std::fs::read(plan_file(&dir, "p1")).unwrap();
        let review_before = std::fs::read(review_file(&dir, &id)).unwrap();
        let response = send(
            &state,
            post_form(
                &format!("/projects/demo/reviews/{id}/form/submit"),
                "verdict=approve&summary=Looks%20right.",
            ),
        )
        .await;
        assert_eq!(response.status(), 303);
        let location = decoded_location(&response);
        assert!(location.ends_with("#review-draft"), "{location}");
        assert_eq!(std::fs::read(plan_file(&dir, "p1")).unwrap(), plan_before);
        assert_eq!(
            std::fs::read(review_file(&dir, &id)).unwrap(),
            review_before
        );
    }

    // -- dismiss --

    #[tokio::test]
    async fn dismiss_review_form_transitions_submitted_to_dismissed() {
        let (_dir, state) = setup();
        let id = start_draft(&state, "task/fix-login", "ed").await;
        send(
            &state,
            post_form(
                &format!("/projects/demo/reviews/{id}/form/submit"),
                "verdict=comment&summary=Notes.",
            ),
        )
        .await;
        let response = send(
            &state,
            post_form(&format!("/projects/demo/reviews/{id}/form/dismiss"), ""),
        )
        .await;
        assert_eq!(response.status(), 303);
        assert_eq!(
            decoded_location(&response),
            format!("/projects/demo/tasks/fix-login#review-{id}")
        );
        let doc = rdm_ext_reviews::ops::get_review(&state.store(), "demo", &id).unwrap();
        assert_eq!(doc.frontmatter.state, ReviewState::Dismissed);
    }

    #[tokio::test]
    async fn dismiss_review_form_on_terminal_review_redirects_with_error() {
        let (_dir, state) = setup();
        let id = start_draft(&state, "task/fix-login", "ed").await;
        // Draft → dismissed is a legal transition (abandoning a draft), so
        // dismiss twice: the second hits the terminal-state guard.
        let uri = format!("/projects/demo/reviews/{id}/form/dismiss");
        let response = send(&state, post_form(&uri, "")).await;
        assert_eq!(response.status(), 303);
        let response = send(&state, post_form(&uri, "")).await;
        assert_eq!(response.status(), 303);
        let location = decoded_location(&response);
        assert!(location.contains("cannot move"), "{location}");
        assert!(location.contains("draft_error="), "{location}");
    }

    // -- delete --

    #[tokio::test]
    async fn delete_review_form_removes_draft_and_redirects() {
        let (_dir, state) = setup();
        let id = start_draft(&state, "task/fix-login", "ed").await;
        let response = send(
            &state,
            post_form(&format!("/projects/demo/reviews/{id}/form/delete"), ""),
        )
        .await;
        assert_eq!(response.status(), 303);
        assert_eq!(
            decoded_location(&response),
            "/projects/demo/tasks/fix-login#review-draft"
        );
        assert!(reviews(&state).is_empty());
    }

    #[tokio::test]
    async fn delete_review_form_on_submitted_redirects_with_error() {
        let (_dir, state) = setup();
        let id = start_draft(&state, "task/fix-login", "ed").await;
        send(
            &state,
            post_form(
                &format!("/projects/demo/reviews/{id}/form/submit"),
                "verdict=approve&summary=Fine.",
            ),
        )
        .await;
        let response = send(
            &state,
            post_form(&format!("/projects/demo/reviews/{id}/form/delete"), ""),
        )
        .await;
        assert_eq!(response.status(), 303);
        let location = decoded_location(&response);
        assert!(location.contains("not a draft"), "{location}");
        // Still there.
        assert!(rdm_ext_reviews::ops::get_review(&state.store(), "demo", &id).is_ok());
    }

    // -- full loop (acceptance criteria sequence, zero JS) --

    #[tokio::test]
    async fn full_form_loop_start_comment_edit_remove_submit() {
        let (_dir, state) = setup();
        // Start on the roadmap page.
        let id = start_draft(&state, "roadmap/alpha", "reviewer").await;
        let comments_uri = format!("/projects/demo/reviews/{id}/form/comments");
        // Add a general (whole-document) comment.
        send(&state, post_form(&comments_uri, "body=General%20remark.")).await;
        // Add a doc-scoped comment targeting the phase.
        send(
            &state,
            post_form(&comments_uri, "body=Phase%20remark.&doc_stem=phase-1-one"),
        )
        .await;
        // Edit the first pending comment.
        send(
            &state,
            post_form(
                &format!("/projects/demo/reviews/{id}/form/comments/1/edit"),
                "body=General%20remark%2C%20reworded.&doc_stem=",
            ),
        )
        .await;
        // Add a third and remove it again.
        send(&state, post_form(&comments_uri, "body=Scratch%20that.")).await;
        send(
            &state,
            post_form(
                &format!("/projects/demo/reviews/{id}/form/comments/3/remove"),
                "",
            ),
        )
        .await;
        // Submit with request-changes and a summary.
        let response = send(
            &state,
            post_form(
                &format!("/projects/demo/reviews/{id}/form/submit"),
                "verdict=request-changes&summary=Needs%20work.",
            ),
        )
        .await;
        assert_eq!(response.status(), 303);

        // The file on disk matches: submitted, request-changes, two
        // comments with the edited body and the doc scope intact.
        let store = state.store();
        let doc = rdm_ext_reviews::ops::get_review(&store, "demo", &id).unwrap();
        assert_eq!(doc.frontmatter.state, ReviewState::Submitted);
        assert_eq!(
            doc.frontmatter.verdict,
            Some(rdm_ext_reviews::model::Verdict::RequestChanges)
        );
        assert_eq!(doc.body, "Needs work.\n");
        assert_eq!(doc.frontmatter.comments.len(), 2);
        assert_eq!(
            doc.frontmatter.comments[0].body,
            "General remark, reworded."
        );
        assert!(doc.frontmatter.comments[0].doc.is_none());
        assert_eq!(
            doc.frontmatter.comments[1].doc.as_ref().unwrap().stem,
            "phase-1-one"
        );

        // `rdm review requests` lists submitted request-changes reviews:
        // pin the same filter the CLI applies.
        let requests = rdm_ext_reviews::ops::filter_reviews(
            rdm_ext_reviews::io::list_reviews(&store, "demo").unwrap(),
            &rdm_ext_reviews::ops::ReviewFilter {
                state: Some(ReviewState::Submitted),
                verdict: Some(rdm_ext_reviews::model::Verdict::RequestChanges),
                ..Default::default()
            },
        );
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].0, id);
    }

    // -- anchored comments (select-to-anchor) --

    use rdm_ext_reviews::model::Anchor;

    /// The one comment of review `id`, straight from core.
    fn only_comment(state: &AppState, id: &str) -> rdm_ext_reviews::model::ReviewComment {
        let doc = rdm_ext_reviews::ops::get_review(&state.store(), "demo", id).unwrap();
        assert_eq!(doc.frontmatter.comments.len(), 1);
        doc.frontmatter.comments[0].clone()
    }

    /// A valid selection over the task body ("Task body.\n"): the
    /// "Task body" span at bytes 0..9.
    const TASK_SEL: &str = "sel_start=0&sel_end=9&rendered_text=Task%20body";

    #[tokio::test]
    async fn anchor_comment_form_stores_text_quote_anchor() {
        let (_dir, state) = setup();
        let id = start_draft(&state, "task/fix-login", "ed").await;
        let response = send(
            &state,
            post_form(
                &format!("/projects/demo/reviews/{id}/form/comments/anchor"),
                &format!("body=Tighten%20this.&doc_stem=&{TASK_SEL}"),
            ),
        )
        .await;
        assert_eq!(response.status(), 303);
        assert_eq!(
            decoded_location(&response),
            "/projects/demo/tasks/fix-login#review-draft"
        );
        let comment = only_comment(&state, &id);
        assert_eq!(comment.body, "Tighten this.");
        assert!(comment.doc.is_none());
        let anchor = comment.anchor.expect("anchor stored");
        assert_eq!(
            anchor,
            Anchor::TextQuote {
                quote: "Task body".to_string(),
                prefix: String::new(),
                suffix: ".\n".to_string(),
            }
        );
        // The stored anchor re-resolves to the exact selected span.
        assert_eq!(
            rdm_ext_reviews::anchor::resolve("Task body.\n", &anchor),
            Some(0..9)
        );
    }

    #[tokio::test]
    async fn anchor_comment_form_unmappable_degrades_to_general_comment() {
        let (_dir, state) = setup();
        let id = start_draft(&state, "task/fix-login", "ed").await;
        let response = send(
            &state,
            post_form(
                &format!("/projects/demo/reviews/{id}/form/comments/anchor"),
                "body=About%20this.&doc_stem=&sel_start=0&sel_end=999&rendered_text=Task%20body",
            ),
        )
        .await;
        assert_eq!(response.status(), 303);
        let location = decoded_location(&response);
        assert!(
            !location.contains("draft_error="),
            "fallback is a success, not an error: {location}"
        );
        let comment = only_comment(&state, &id);
        assert!(comment.anchor.is_none(), "no anchor may be stored");
        assert!(comment.body.contains("> Task body"), "{}", comment.body);
        assert!(
            comment.body.contains("No anchor attached"),
            "{}",
            comment.body
        );
        assert!(comment.body.contains("About this."), "{}", comment.body);
    }

    #[tokio::test]
    async fn anchor_comment_form_missing_offsets_degrade_to_general_comment() {
        let (_dir, state) = setup();
        let id = start_draft(&state, "task/fix-login", "ed").await;
        let response = send(
            &state,
            post_form(
                &format!("/projects/demo/reviews/{id}/form/comments/anchor"),
                "body=No%20offsets.&rendered_text=Task%20body",
            ),
        )
        .await;
        assert_eq!(response.status(), 303);
        let comment = only_comment(&state, &id);
        assert!(comment.anchor.is_none());
        assert!(comment.body.contains("No anchor attached"));
    }

    #[tokio::test]
    async fn anchor_comment_form_mismatched_rendered_text_degrades() {
        // Valid offsets but a rendered_text that does not match the slice:
        // the cross-check refuses the anchor.
        let (_dir, state) = setup();
        let id = start_draft(&state, "task/fix-login", "ed").await;
        let response = send(
            &state,
            post_form(
                &format!("/projects/demo/reviews/{id}/form/comments/anchor"),
                "body=Wrong%20map.&sel_start=0&sel_end=9&rendered_text=different%20text",
            ),
        )
        .await;
        assert_eq!(response.status(), 303);
        let comment = only_comment(&state, &id);
        assert!(comment.anchor.is_none(), "wrong mapping must not anchor");
    }

    #[tokio::test]
    async fn anchor_comment_form_blank_body_errors() {
        let (_dir, state) = setup();
        let id = start_draft(&state, "task/fix-login", "ed").await;
        let response = send(
            &state,
            post_form(
                &format!("/projects/demo/reviews/{id}/form/comments/anchor"),
                &format!("body=%20&{TASK_SEL}"),
            ),
        )
        .await;
        assert_eq!(response.status(), 303);
        let location = decoded_location(&response);
        assert!(location.contains("must not be empty"), "{location}");
        let doc = rdm_ext_reviews::ops::get_review(&state.store(), "demo", &id).unwrap();
        assert!(doc.frontmatter.comments.is_empty());
    }

    #[tokio::test]
    async fn anchor_comment_form_json_returns_panel_html_and_outcome() {
        let (_dir, state) = setup();
        let id = start_draft(&state, "task/fix-login", "ed").await;
        let response = send(
            &state,
            post_form_json(
                &format!("/projects/demo/reviews/{id}/form/comments/anchor"),
                &format!("body=Tighten%20this.&{TASK_SEL}"),
            ),
        )
        .await;
        assert_eq!(response.status(), 200);
        assert_eq!(
            response.headers().get("content-type").unwrap(),
            "application/json"
        );
        let json = json_body(response).await;
        assert_eq!(json["outcome"], "anchored");
        let panel = json["panel_html"].as_str().unwrap();
        assert!(panel.contains(r#"id="review-draft""#), "{panel}");
        // The pending anchored comment lists its quote preview.
        assert!(
            panel.contains(r#"<blockquote class="draft-anchor-quote">Task body</blockquote>"#),
            "{panel}"
        );
    }

    #[tokio::test]
    async fn anchor_comment_form_json_fallback_outcome() {
        let (_dir, state) = setup();
        let id = start_draft(&state, "task/fix-login", "ed").await;
        let response = send(
            &state,
            post_form_json(
                &format!("/projects/demo/reviews/{id}/form/comments/anchor"),
                "body=Nope.&sel_start=3&sel_end=2&rendered_text=x",
            ),
        )
        .await;
        assert_eq!(response.status(), 200);
        let json = json_body(response).await;
        assert_eq!(json["outcome"], "fallback");
    }

    #[tokio::test]
    async fn anchor_comment_form_doc_stem_anchors_against_phase_body() {
        // Selection over a toggled-open phase body on the roadmap page:
        // the offsets index the PHASE source ("Phase body.\n"), and the
        // comment lands on the roadmap draft with the phase doc scope.
        let (_dir, state) = setup();
        let id = start_draft(&state, "roadmap/alpha", "ed").await;
        let response = send(
            &state,
            post_form(
                &format!("/projects/demo/reviews/{id}/form/comments/anchor"),
                "body=Phase%20remark.&doc_stem=phase-1-one&sel_start=0&sel_end=10&rendered_text=Phase%20body",
            ),
        )
        .await;
        assert_eq!(response.status(), 303);
        let comment = only_comment(&state, &id);
        assert_eq!(comment.doc.as_ref().unwrap().stem, "phase-1-one");
        let anchor = comment.anchor.expect("anchor stored");
        assert_eq!(
            rdm_ext_reviews::anchor::resolve("Phase body.\n", &anchor),
            Some(0..10),
            "anchor must re-resolve against the phase body"
        );
    }

    #[tokio::test]
    async fn anchor_comment_form_doc_stem_offsets_against_wrong_body_degrade() {
        // Offsets that slice the ROADMAP body while doc_stem names the
        // phase: the cross-check against the phase body fails and the
        // comment degrades — keeping the phase scope, storing no anchor.
        let (_dir, state) = setup();
        let id = start_draft(&state, "roadmap/alpha", "ed").await;
        let response = send(
            &state,
            post_form(
                &format!("/projects/demo/reviews/{id}/form/comments/anchor"),
                "body=Mismatch.&doc_stem=phase-1-one&sel_start=0&sel_end=12&rendered_text=Roadmap%20body",
            ),
        )
        .await;
        assert_eq!(response.status(), 303);
        let comment = only_comment(&state, &id);
        assert_eq!(comment.doc.as_ref().unwrap().stem, "phase-1-one");
        assert!(comment.anchor.is_none(), "wrong-body anchor must degrade");
        assert!(comment.body.contains("No anchor attached"));
    }

    #[tokio::test]
    async fn anchor_comment_form_unknown_doc_stem_errors_not_fallback() {
        let (_dir, state) = setup();
        let id = start_draft(&state, "roadmap/alpha", "ed").await;
        let response = send(
            &state,
            post_form(
                &format!("/projects/demo/reviews/{id}/form/comments/anchor"),
                "body=Ghost.&doc_stem=ghost&sel_start=0&sel_end=5&rendered_text=x",
            ),
        )
        .await;
        assert_eq!(response.status(), 303);
        let location = decoded_location(&response);
        assert!(location.contains("draft_error="), "{location}");
        let doc = rdm_ext_reviews::ops::get_review(&state.store(), "demo", &id).unwrap();
        assert!(doc.frontmatter.comments.is_empty(), "no comment stored");
    }

    #[tokio::test]
    async fn anchor_comment_form_doc_stem_on_task_review_rejected() {
        let (_dir, state) = setup();
        let id = start_draft(&state, "task/fix-login", "ed").await;
        let response = send(
            &state,
            post_form(
                &format!("/projects/demo/reviews/{id}/form/comments/anchor"),
                &format!("body=Bad%20scope.&doc_stem=phase-1-one&{TASK_SEL}"),
            ),
        )
        .await;
        assert_eq!(response.status(), 303);
        let location = decoded_location(&response);
        assert!(location.contains("roadmap review"), "{location}");
        let doc = rdm_ext_reviews::ops::get_review(&state.store(), "demo", &id).unwrap();
        assert!(doc.frontmatter.comments.is_empty(), "no comment stored");
    }

    #[tokio::test]
    async fn anchor_comment_form_blank_doc_stem_anchors_roadmap_body() {
        let (_dir, state) = setup();
        let id = start_draft(&state, "roadmap/alpha", "ed").await;
        let response = send(
            &state,
            post_form(
                &format!("/projects/demo/reviews/{id}/form/comments/anchor"),
                "body=Roadmap%20note.&doc_stem=&sel_start=0&sel_end=12&rendered_text=Roadmap%20body",
            ),
        )
        .await;
        assert_eq!(response.status(), 303);
        let comment = only_comment(&state, &id);
        assert!(comment.doc.is_none());
        let anchor = comment.anchor.expect("anchor stored");
        assert_eq!(
            rdm_ext_reviews::anchor::resolve("Roadmap body.\n", &anchor),
            Some(0..12)
        );
    }

    // -- JSON panel updates for the phase-7 forms --

    #[tokio::test]
    async fn add_comment_form_json_returns_panel_fragment() {
        let (_dir, state) = setup();
        let id = start_draft(&state, "task/fix-login", "ed").await;
        let response = send(
            &state,
            post_form_json(
                &format!("/projects/demo/reviews/{id}/form/comments"),
                "body=General%20note.",
            ),
        )
        .await;
        assert_eq!(response.status(), 200);
        let json = json_body(response).await;
        let panel = json["panel_html"].as_str().unwrap();
        assert!(panel.contains(r#"id="review-draft""#), "{panel}");
        assert!(panel.contains("General note."), "{panel}");
        assert!(json.get("outcome").is_none(), "no outcome on plain adds");
    }

    #[tokio::test]
    async fn add_comment_form_json_blank_body_returns_400_error() {
        let (_dir, state) = setup();
        let id = start_draft(&state, "task/fix-login", "ed").await;
        let response = send(
            &state,
            post_form_json(
                &format!("/projects/demo/reviews/{id}/form/comments"),
                "body=%20%20",
            ),
        )
        .await;
        assert_eq!(response.status(), 400);
        let json = json_body(response).await;
        assert!(
            json["error"]
                .as_str()
                .unwrap()
                .contains("must not be empty"),
            "{json}"
        );
    }

    #[tokio::test]
    async fn edit_comment_form_json_returns_panel_fragment() {
        let (_dir, state) = setup();
        let id = start_draft(&state, "task/fix-login", "ed").await;
        send(
            &state,
            post_form(
                &format!("/projects/demo/reviews/{id}/form/comments"),
                "body=Original.",
            ),
        )
        .await;
        let response = send(
            &state,
            post_form_json(
                &format!("/projects/demo/reviews/{id}/form/comments/1/edit"),
                "body=Reworded.",
            ),
        )
        .await;
        assert_eq!(response.status(), 200);
        let json = json_body(response).await;
        assert!(json["panel_html"].as_str().unwrap().contains("Reworded."));
    }

    #[tokio::test]
    async fn remove_comment_form_json_returns_panel_fragment() {
        let (_dir, state) = setup();
        let id = start_draft(&state, "task/fix-login", "ed").await;
        send(
            &state,
            post_form(
                &format!("/projects/demo/reviews/{id}/form/comments"),
                "body=Drop%20me.",
            ),
        )
        .await;
        let response = send(
            &state,
            post_form_json(
                &format!("/projects/demo/reviews/{id}/form/comments/1/remove"),
                "",
            ),
        )
        .await;
        assert_eq!(response.status(), 200);
        let json = json_body(response).await;
        let panel = json["panel_html"].as_str().unwrap();
        assert!(!panel.contains("Drop me."), "{panel}");
    }

    /// Regression: a browser form post (whose Accept lists html/xml
    /// wildcards but never application/json) keeps the phase-7 PRG 303 —
    /// the no-JS flow is unchanged by the enhancement.
    #[tokio::test]
    async fn add_comment_form_browser_accept_still_redirects_303() {
        let (_dir, state) = setup();
        let id = start_draft(&state, "task/fix-login", "ed").await;
        let response = send(
            &state,
            Request::post(format!("/projects/demo/reviews/{id}/form/comments"))
                .header("content-type", "application/x-www-form-urlencoded")
                .header(
                    "accept",
                    "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
                )
                .body(axum::body::Body::from("body=Browser%20note.".to_string()))
                .unwrap(),
        )
        .await;
        assert_eq!(response.status(), 303);
        assert_eq!(
            decoded_location(&response),
            "/projects/demo/tasks/fix-login#review-draft"
        );
    }

    /// The draft panel carries the anchor endpoint for the enhanced client
    /// and shows quote previews for pending anchored comments.
    #[tokio::test]
    async fn draft_panel_carries_anchor_action_and_quote_preview() {
        let (_dir, state) = setup();
        let id = start_draft(&state, "task/fix-login", "ed").await;
        send(
            &state,
            post_form(
                &format!("/projects/demo/reviews/{id}/form/comments/anchor"),
                &format!("body=Tighten.&{TASK_SEL}"),
            ),
        )
        .await;
        let html =
            get_html_with_cookie(&state, "/projects/demo/tasks/fix-login", "rdm_author=ed").await;
        assert!(
            html.contains(&format!(
                r#"data-rdm-anchor-action="/projects/demo/reviews/{id}/form/comments/anchor""#
            )),
            "{html}"
        );
        assert!(
            html.contains(r#"<blockquote class="draft-anchor-quote">Task body</blockquote>"#),
            "{html}"
        );
    }
}
