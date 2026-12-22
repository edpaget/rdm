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
    use super::read_author_cookie;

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
}
