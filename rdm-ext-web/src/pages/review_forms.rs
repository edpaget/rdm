//! Plain-HTML-form endpoints for authoring reviews from the detail pages.
//!
//! These routes exist because native `<form>` elements only speak
//! `GET`/`POST` with urlencoded bodies, while the review REST API
//! ([`super::reviews`]) is JSON-only and needs `PATCH`/`DELETE` for half
//! its operations. Each handler here is a thin urlencoded shim over the
//! reviews extension's operations — no business rule is re-implemented at
//! this layer.
//!
//! Every action follows Post/Redirect/Get: on success it `303`s back to
//! the reviewed document's detail page (with a `#review-draft` or
//! `#review-<id>` fragment); on a validation or lifecycle error it `303`s
//! back with the actionable error message in a `?draft_error=` query
//! parameter, which the detail page renders as an inline banner. The
//! progressively-enhanced client asks for `application/json` instead: the
//! re-rendered panel, or a `400` `{"error": …}`.
//!
//! A refusal by a rule — a `pre-write` or `validate` subscriber's, or a
//! gate's — is the server's `409`, as an HTML page or problem details, and
//! so is every failure of a request that cannot name a page to return to
//! (an unknown review id, a malformed target reference from a tampered
//! hidden field).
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
use rdm_core::model::ReviewTarget;
use rdm_host::{ErrorClass, ExtensionError, SetCookie, http};
use serde::Deserialize;
use serde_json::{Value, json};

use super::reviews::submit_verdict;
use crate::KIT;
use crate::reads::Reads;
use crate::request::{AUTHOR_COOKIE, Request};
use crate::respond::{self, Answer};
use crate::review_views::{ReviewData, draft_panel, own_draft, phases_of, target_href};
use crate::templates::DraftPanelFragment;

/// Fragment for draft-panel actions: the panel's DOM id on detail pages.
const DRAFT_FRAGMENT: &str = "review-draft";

/// How long the author's cookie is kept, in seconds: a year.
const AUTHOR_MAX_AGE: u32 = 31_536_000;

/// Back to the page an action was made on.
struct Back<'a> {
    request: &'a Request,
    /// The page of the reviewed document.
    page: String,
    /// The fragment of the panel or card acted on.
    fragment: String,
}

impl Back<'_> {
    /// `303 See Other` to the page.
    fn done(&self) -> Answer {
        Ok(respond::redirect(&format!(
            "{}#{}",
            self.page, self.fragment
        )))
    }

    /// The answer to an action refused with `message`: `303 See Other` to
    /// the page with the message in `?draft_error=`, or a `400`
    /// `{"error"}` for the enhanced client.
    fn refused(&self, message: &str) -> Answer {
        if self.request.wants_json() {
            return Ok(respond::json(400, &json!({ "error": message })));
        }
        Ok(respond::redirect(&format!(
            "{}?draft_error={}#{}",
            self.page,
            http::encode(message),
            self.fragment
        )))
    }

    /// The answer to an action that failed with `err`: a refusal by a rule
    /// is the error itself, which the server renders; every other failure
    /// (input the operation refused, something named that does not exist, a
    /// conflict) is [`refused`](Self::refused) with its message.
    fn failed(&self, err: ExtensionError) -> Answer {
        match err.class {
            ErrorClass::Refused => Err(err.into()),
            _ => self.refused(&err.message),
        }
    }
}

/// Renders the draft panel for `target` (a review target reference) as a
/// standalone HTML fragment (the same `_draft_panel.html` the detail pages
/// embed).
///
/// # Errors
///
/// A failing `roadmap.show` or `review.list`, or a panel that does not
/// render.
fn render_panel_fragment(
    reads: &mut Reads<'_>,
    project: &str,
    target: &str,
    author: Option<&str>,
) -> Result<String, ExtensionError> {
    let phases = match target.strip_prefix("roadmap/") {
        Some(roadmap) => phases_of(&reads.call(
            "roadmap.show",
            json!({ "project": project, "slug": roadmap, "no_body": true }),
        )?),
        None => Vec::new(),
    };
    let panel = draft_panel(reads, project, target, &phases, author)?;
    DraftPanelFragment {
        project: project.to_string(),
        panel,
    }
    .render()
    .map_err(|err| KIT.internal("render", err.to_string()))
}

/// The answer to a change of the draft `review`: back to the page, or, for
/// the enhanced client, `{"panel_html": …}` carrying the re-rendered draft
/// panel (plus an optional `outcome` marker for the anchor route:
/// `"anchored"` or `"fallback"`).
fn changed(
    reads: &mut Reads<'_>,
    project: &str,
    review: &ReviewData,
    back: &Back<'_>,
    outcome: Option<&str>,
) -> Answer {
    if !back.request.wants_json() {
        return back.done();
    }
    let author = back.request.author();
    let target = &review.target.reference;
    let panel = render_panel_fragment(reads, project, target, author.as_deref())?;
    let mut body = json!({ "panel_html": panel });
    if let Some(outcome) = outcome {
        body["outcome"] = json!(outcome);
    }
    Ok(respond::json(200, &body))
}

/// The review `review_id` (`review.show`) and the way back from an action
/// on it: the draft panel of the page of the document it targets.
///
/// # Errors
///
/// The read's failure (an unknown review among them): there is no page to
/// return to.
fn review_and_back<'a>(
    reads: &mut Reads<'_>,
    request: &'a Request,
    project: &str,
    review_id: &str,
) -> Result<(ReviewData, Back<'a>), ExtensionError> {
    let review: ReviewData = reads.read(
        "review.show",
        json!({ "project": project, "review_id": review_id }),
    )?;
    let page = review.review_target().map_or_else(
        || format!("/projects/{project}"),
        |target| target_href(reads.pages(), project, &target),
    );
    let back = Back {
        request,
        page,
        fragment: DRAFT_FRAGMENT.to_string(),
    };
    Ok((review, back))
}

/// The operation `doc` reference of the flat `doc_stem` form field: blank
/// or absent means whole-document, anything else names a phase stem.
fn doc_reference(doc_stem: &str) -> Option<String> {
    let stem = doc_stem.trim();
    (!stem.is_empty()).then(|| format!("phase/{stem}"))
}

/// Form body for `POST /projects/:project/reviews/form`.
#[derive(Deserialize)]
pub(crate) struct StartReviewForm {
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
pub(crate) fn start_review_form(reads: &mut Reads<'_>, request: &Request) -> Answer {
    let project = request.param("project");
    let req: StartReviewForm = request.form()?;
    // A bad target reference means a tampered or stale hidden field: there
    // is no trustworthy page to go back to.
    let target = req
        .target
        .parse::<ReviewTarget>()
        .map_err(|err| KIT.invalid_input(err.to_string()))?;
    let back = Back {
        request,
        page: target_href(reads.pages(), &project, &target),
        fragment: DRAFT_FRAGMENT.to_string(),
    };
    let author = req.author.trim();
    if author.is_empty() {
        return back.refused("your name is required to start a review — enter it and try again");
    }
    let on = req.target.trim();
    let started = own_draft(reads, &project, on, author).and_then(|existing| match existing {
        // Resume semantics: one open draft per (document, author).
        Some(_) => Ok(()),
        None => reads
            .call(
                "review.start",
                json!({ "project": project, "on": on, "author": author }),
            )
            .map(|_| ()),
    });
    match started {
        Ok(()) => Ok(back.done()?.cookie(SetCookie {
            name: AUTHOR_COOKIE.to_string(),
            value: author.to_string(),
            max_age: Some(AUTHOR_MAX_AGE),
        })),
        Err(err) => back.failed(err),
    }
}

/// Form body for `POST /projects/:project/reviews/:review_id/form/comments`.
#[derive(Deserialize)]
pub(crate) struct AddCommentForm {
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
pub(crate) fn add_comment_form(reads: &mut Reads<'_>, request: &Request) -> Answer {
    let project = request.param("project");
    let review_id = request.param("review_id");
    let req: AddCommentForm = request.form()?;
    let (review, back) = review_and_back(reads, request, &project, &review_id)?;
    let mut input = json!({ "project": project, "review_id": review_id, "body": req.body });
    if let Some(doc) = doc_reference(&req.doc_stem) {
        input["doc"] = Value::from(doc);
    }
    match reads.call("review.add-comment", input) {
        Ok(_) => changed(reads, &project, &review, &back, None),
        Err(err) => back.failed(err),
    }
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
pub(crate) struct AnchorCommentForm {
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
pub(crate) fn anchor_comment_form(reads: &mut Reads<'_>, request: &Request) -> Answer {
    let project = request.param("project");
    let review_id = request.param("review_id");
    let req: AnchorCommentForm = request.form()?;
    let (review, back) = review_and_back(reads, request, &project, &review_id)?;
    if req.body.trim().is_empty() {
        return back.refused("comment body must not be empty");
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
            match reads.call("review.anchor-selection", input) {
                Ok(mut selected) => selected["anchor"].take(),
                Err(err) => return back.failed(err),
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
    match reads.call("review.add-comment", input) {
        Ok(_) => changed(reads, &project, &review, &back, Some(outcome_label)),
        Err(err) => back.failed(err),
    }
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
pub(crate) struct EditCommentForm {
    /// Replacement comment text (Markdown). Must not be blank.
    #[serde(default)]
    body: String,
    /// Replacement phase scope; blank clears back to whole-document.
    #[serde(default)]
    doc_stem: String,
}

/// The comment `comment_id` of a form's URL names.
///
/// # Errors
///
/// Not found, when it is not a number: a tampered URL, not a user mistake
/// worth a friendly banner.
fn comment_number(review_id: &str, comment_id: &str) -> Result<u32, ExtensionError> {
    comment_id.parse().map_err(|_| {
        ExtensionError::new(
            "web.comment-not-found",
            format!("review '{review_id}' has no comment '{comment_id}'"),
            ErrorClass::NotFound,
        )
    })
}

/// `POST /projects/:project/reviews/:review_id/form/comments/:comment_id/edit`
/// — replace a pending comment's text and scope (`review.edit-comment`).
pub(crate) fn edit_comment_form(reads: &mut Reads<'_>, request: &Request) -> Answer {
    let project = request.param("project");
    let review_id = request.param("review_id");
    let comment_id = request.param("comment_id");
    let req: EditCommentForm = request.form()?;
    let comment = comment_number(&review_id, &comment_id)?;
    let (review, back) = review_and_back(reads, request, &project, &review_id)?;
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
    match reads.call("review.edit-comment", input) {
        Ok(_) => changed(reads, &project, &review, &back, None),
        Err(err) => back.failed(err),
    }
}

/// `POST /projects/:project/reviews/:review_id/form/comments/:comment_id/remove`
/// — remove a pending comment from the draft (`review.remove-comment`).
pub(crate) fn remove_comment_form(reads: &mut Reads<'_>, request: &Request) -> Answer {
    let project = request.param("project");
    let review_id = request.param("review_id");
    let comment_id = request.param("comment_id");
    let comment = comment_number(&review_id, &comment_id)?;
    let (review, back) = review_and_back(reads, request, &project, &review_id)?;
    let input = json!({ "project": project, "review_id": review_id, "comment": comment });
    match reads.call("review.remove-comment", input) {
        Ok(_) => changed(reads, &project, &review, &back, None),
        Err(err) => back.failed(err),
    }
}

/// Form body for `POST /projects/:project/reviews/:review_id/form/submit`.
#[derive(Deserialize)]
pub(crate) struct SubmitReviewForm {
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
pub(crate) fn submit_review_form(reads: &mut Reads<'_>, request: &Request) -> Answer {
    let project = request.param("project");
    let review_id = request.param("review_id");
    let req: SubmitReviewForm = request.form()?;
    let (_, back) = review_and_back(reads, request, &project, &review_id)?;
    let verdict = match submit_verdict(&review_id, Some(&req.verdict)) {
        Ok(verdict) => verdict,
        Err(err) => return back.failed(err),
    };
    let mut input = json!({ "project": project, "review_id": review_id, "verdict": verdict });
    if !req.summary.trim().is_empty() {
        input["body"] = Value::from(req.summary.clone());
    }
    match reads.call("review.submit", input) {
        Ok(_) => Back {
            fragment: format!("review-{review_id}"),
            ..back
        }
        .done(),
        Err(err) => back.failed(err),
    }
}

/// `POST /projects/:project/reviews/:review_id/form/dismiss` — dismiss a
/// submitted review from its public card (`review.update`).
pub(crate) fn dismiss_review_form(reads: &mut Reads<'_>, request: &Request) -> Answer {
    let project = request.param("project");
    let review_id = request.param("review_id");
    let (_, back) = review_and_back(reads, request, &project, &review_id)?;
    let back = Back {
        fragment: format!("review-{review_id}"),
        ..back
    };
    let input = json!({ "project": project, "review_id": review_id, "state": "dismissed" });
    match reads.call("review.update", input) {
        Ok(_) => back.done(),
        Err(err) => back.failed(err),
    }
}

/// `POST /projects/:project/reviews/:review_id/form/delete` — delete the
/// visitor's draft (`review.delete`; submitted reviews are part of the
/// record, the operation refuses them and the error surfaces inline).
pub(crate) fn delete_review_form(reads: &mut Reads<'_>, request: &Request) -> Answer {
    let project = request.param("project");
    let review_id = request.param("review_id");
    let (_, back) = review_and_back(reads, request, &project, &review_id)?;
    let input = json!({ "project": project, "review_id": review_id });
    match reads.call("review.delete", input) {
        Ok(_) => back.done(),
        Err(err) => back.failed(err),
    }
}
