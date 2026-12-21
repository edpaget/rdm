//! Shared assembly of the detail pages' Reviews sections.
//!
//! The roadmap, phase, and task detail handlers all render the same thing:
//! every non-draft review of the page's document as `review.on-document`
//! reads it — each comment with its anchor resolution — plus the inline
//! highlight spans to thread through `render_markdown_with_highlights`.
//! This module is the one implementation of that sequence; the handlers
//! only differ in the [`PageDoc`] they pass (which also drives the
//! cross-document links between roadmap reviews and the phases their
//! `doc`-scoped comments point at).
//!
//! Everything here reads operation outputs: the reviews extension's JSON,
//! read into this module's lenient view structs ([`ReviewData`]).

use chrono::{DateTime, Utc};
use rdm_core::item_ref::ItemRef;
use rdm_core::model::ReviewTarget;
use rdm_host::{ErrorClass, ExtensionError};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::host::Session;
use crate::link_render::{BodyLink, LinkPages};
use crate::markdown::{HighlightSpan, render_markdown_with_links};
use crate::templates::{
    DocLink, DocOption, DraftCommentView, DraftPanelView, DraftReviewView, ReferencedByEntry,
    ReviewCommentView, ReviewView, comment_status_class, comment_status_label, relative_time,
    review_state_class, review_state_label, verdict_class, verdict_label,
};

/// Detail-page path for a review target (the page its reviews render on).
///
/// The one implementation of "target → detail href", shared by the JSON
/// API's `target` link relation and the form handlers' redirect
/// destinations.
#[must_use]
pub fn target_detail_href(project: &str, target: &ReviewTarget) -> String {
    match target {
        ReviewTarget::Item(item) => item_detail_href(project, item),
        // A change names commits in the project's *source* repository, so
        // there is no in-app document to link to at all, not even a
        // generic document page. Point at the project page so a review list
        // containing one still renders.
        ReviewTarget::Change { .. } => format!("/projects/{project}"),
    }
}

/// Detail-page path for a plan item.
#[must_use]
pub fn item_detail_href(project: &str, item: &ItemRef) -> String {
    match item {
        ItemRef::Roadmap { roadmap } => format!("/projects/{project}/roadmaps/{roadmap}"),
        ItemRef::Phase { roadmap, stem } => {
            format!("/projects/{project}/roadmaps/{roadmap}/phases/{stem}")
        }
        ItemRef::Task { slug } => format!("/projects/{project}/tasks/{slug}"),
        // A plan has no page of its own: its generic document page.
        ItemRef::Plan { slug } => docs_href(project, "plan", slug),
    }
}

/// Detail-page path for a linked document: its item's page, or, for a
/// kind with no page of its own (a review or a run), its generic document
/// page.
#[must_use]
pub fn doc_detail_href(project: &str, doc: &rdm_kernel::kind::DocRef) -> String {
    match ItemRef::from_doc_ref(doc) {
        Some(item) => item_detail_href(project, &item),
        None => docs_href(project, doc.kind(), doc.id()),
    }
}

/// The generic document page of document `<kind>/<id>`:
/// `/projects/{project}/docs/{kind}/{id}`.
#[must_use]
pub fn docs_href(project: &str, kind: &str, id: &str) -> String {
    format!("/projects/{project}/docs/{kind}/{id}")
}

/// A review, as the reviews extension's `review.show` prints it: the
/// fields the server's pages and forms read.
#[derive(Debug, Clone, Deserialize)]
pub struct ReviewData {
    /// The review id.
    pub id: String,
    /// Who wrote it.
    pub author: String,
    /// What it reviews.
    pub target: TargetData,
    /// `draft`, `submitted`, `addressed` or `dismissed`.
    pub state: String,
    /// The verdict, once submitted.
    #[serde(default)]
    pub verdict: Option<String>,
    /// When it was started.
    pub created: DateTime<Utc>,
    /// The plan a change review implements, as an `rdm:plan/<slug>` link.
    #[serde(default)]
    pub implements: Option<String>,
    /// Its summary.
    #[serde(default)]
    pub body: String,
    /// Its comments, in order.
    #[serde(default)]
    pub comments: Vec<CommentData>,
}

impl ReviewData {
    /// What the review targets, parsed from its reference.
    #[must_use]
    pub fn review_target(&self) -> Option<ReviewTarget> {
        self.target.reference.parse().ok()
    }
}

/// A review's target, as `review.show` prints it.
#[derive(Debug, Clone, Deserialize)]
pub struct TargetData {
    /// `roadmap`, `phase`, `task`, `plan` or `change`.
    pub kind: String,
    /// The target's reference (`task/<slug>`, `change/<sha>`, …).
    #[serde(rename = "ref")]
    pub reference: String,
}

/// A review comment's document scope (roadmap reviews only).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct CommentScope {
    /// Always `phase`.
    pub kind: String,
    /// The phase's stem.
    pub stem: String,
}

/// A review comment, as `review.show` prints it.
#[derive(Debug, Clone, Deserialize)]
pub struct CommentData {
    /// The comment's id within its review.
    pub id: u32,
    /// Its document scope.
    #[serde(default)]
    pub doc: Option<CommentScope>,
    /// `open`, `addressed` or `wont-fix`.
    pub status: String,
    /// The commit recorded when it was addressed.
    #[serde(default)]
    pub applied_commit: Option<String>,
    /// That commit as an `rdm:src@<sha>` link, when it is a source commit.
    #[serde(default)]
    pub applied_commit_link: Option<String>,
    /// The stored anchor (tagged on `anchor_type`).
    #[serde(default)]
    pub anchor: Option<Value>,
    /// The source path an anchorless change-review comment is about.
    #[serde(default)]
    pub intended_path: Option<String>,
    /// The comment's text.
    pub body: String,
    /// The reply, once resolved.
    #[serde(default)]
    pub reply: Option<String>,
    /// The anchor's resolution (tagged on `state`).
    #[serde(default)]
    pub resolution: Value,
    /// The comment's coarsest true target.
    #[serde(default)]
    pub target: CommentTargetData,
}

/// What a comment's target says about why it is coarser than an intact
/// anchor.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct CommentTargetData {
    /// The stored anchor state, `not-recorded` or `ineligible`.
    #[serde(default)]
    pub reason: Option<String>,
    /// The ineligibility note, with `reason: "ineligible"`.
    #[serde(default)]
    pub reason_note: Option<String>,
}

/// `value` read as `T`, or an internal error naming `op`.
///
/// # Errors
///
/// An internal error when `value` is not a `T`.
pub fn read_output<T: serde::de::DeserializeOwned>(
    op: &str,
    value: Value,
) -> Result<T, ExtensionError> {
    serde_json::from_value(value).map_err(|err| {
        ExtensionError::new(
            "server.unexpected-output",
            format!("operation `{op}` answered output the server cannot read: {err}"),
            ErrorClass::Internal,
        )
    })
}

/// One phase of a roadmap page, as `roadmap.show` lists it.
#[derive(Debug, Clone, Deserialize)]
pub struct PhaseInfo {
    /// The phase's stem.
    pub stem: String,
    /// The phase's number.
    pub number: u32,
    /// The phase's title.
    pub title: String,
}

impl PhaseInfo {
    /// `Phase N: Title`.
    #[must_use]
    pub fn label(&self) -> String {
        format!("Phase {}: {}", self.number, self.title)
    }
}

/// The phases `roadmap` (`roadmap.show`'s output) lists.
#[must_use]
pub fn phases_of(roadmap: &Value) -> Vec<PhaseInfo> {
    roadmap["phases"]
        .as_array()
        .map(|phases| {
            phases
                .iter()
                .filter_map(|phase| serde_json::from_value(phase.clone()).ok())
                .collect()
        })
        .unwrap_or_default()
}

/// The document a detail page renders, deciding which reviews it shows,
/// which comments highlight inline in its body, and which link elsewhere.
#[derive(Debug, Clone)]
pub enum PageDoc {
    /// A roadmap detail page; `phases` labels the cross-links for
    /// `doc`-scoped comments.
    Roadmap {
        /// Roadmap slug.
        roadmap: String,
        /// The roadmap's phases, for cross-link labels.
        phases: Vec<PhaseInfo>,
    },
    /// A phase detail page.
    Phase {
        /// Parent roadmap slug.
        roadmap: String,
        /// Phase file stem.
        stem: String,
    },
    /// A task detail page.
    Task {
        /// Task slug.
        slug: String,
    },
}

impl PageDoc {
    /// The page document as a review target reference.
    #[must_use]
    pub fn reference(&self) -> String {
        match self {
            PageDoc::Roadmap { roadmap, .. } => format!("roadmap/{roadmap}"),
            PageDoc::Phase { roadmap, stem } => format!("phase/{roadmap}/{stem}"),
            PageDoc::Task { slug } => format!("task/{slug}"),
        }
    }

    /// The roadmap's phases on a roadmap page; none elsewhere.
    #[must_use]
    pub fn phases(&self) -> &[PhaseInfo] {
        match self {
            PageDoc::Roadmap { phases, .. } => phases,
            _ => &[],
        }
    }
}

/// The assembled Reviews section for one detail page.
pub struct PageReviews {
    /// Non-draft reviews to render, oldest first.
    pub reviews: Vec<ReviewView>,
    /// Inline highlight spans (byte ranges into the page document's
    /// **current** markdown body) for
    /// [`render_markdown_with_highlights`](crate::markdown::render_markdown_with_highlights).
    /// Empty when highlighting was disabled.
    pub highlights: Vec<HighlightSpan>,
}

impl PageReviews {
    /// Renders the page document's markdown `body` to HTML.
    ///
    /// The two instrumentation modes are exclusive: with `annotate` set
    /// (the viewer has an open draft, so the select-to-anchor gesture is
    /// live) the body renders through
    /// [`render_markdown_annotated_with_links`](crate::markdown::render_markdown_annotated_with_links)
    /// and the collected highlight spans are skipped; otherwise resolved
    /// review anchors highlight inline as before (plain
    /// [`render_markdown_with_links`](crate::markdown::render_markdown_with_links)
    /// when there are none). `links` is the page document's own resolved
    /// `rdm:` links, threaded through in every branch so links render in
    /// every mode.
    #[must_use]
    pub fn render_body(&self, body: &str, annotate: bool, links: &[BodyLink]) -> String {
        if annotate {
            crate::markdown::render_markdown_annotated_with_links(body, links)
        } else if self.highlights.is_empty() {
            crate::markdown::render_markdown_with_links(body, links)
        } else {
            crate::markdown::render_markdown_with_highlights(body, &self.highlights, links)
        }
    }
}

/// What a detail page reads besides its document: its texts' links, its
/// Reviews section, its "Referenced by" section and its draft panel.
pub struct DetailSections {
    /// The resolved links of each page text, in the order given.
    pub links: Vec<Vec<BodyLink>>,
    /// The Reviews section.
    pub reviews: PageReviews,
    /// The documents linking the page's document.
    pub referenced_by: Vec<ReferencedByEntry>,
    /// The draft panel; `None` on a pinned `?at=` view.
    pub draft_panel: Option<DraftPanelView>,
}

/// Reads a detail page's sections: every page text (a text and the commit
/// a code link in it defaults to) and every shown review text resolved in
/// one `link.resolve-text` call, the reviews from `review.on-document`, the
/// backlinks from `link.backlinks`, and — when `current` (no `?at=`) — the
/// viewer's draft panel, whose `doc` dropdowns list `draft_phases`. Inline
/// highlights are collected only when `current`.
///
/// # Errors
///
/// A failing read.
pub fn detail_sections(
    session: &mut Session,
    project: &str,
    page: &PageDoc,
    texts: Vec<(String, Option<String>)>,
    current: bool,
    author: Option<&str>,
    draft_phases: &[PhaseInfo],
) -> Result<DetailSections, ExtensionError> {
    let (reviews, links) = page_reviews(session, project, page, current, texts)?;
    let backlinks = crate::link_render::backlinks(session, project, &page.reference())?;
    let referenced_by = crate::link_render::referenced_by(session, project, &backlinks)?;
    let draft_panel = if current {
        Some(draft_panel(
            session,
            project,
            &page.reference(),
            draft_phases,
            author,
        )?)
    } else {
        None
    };
    Ok(DetailSections {
        links,
        reviews,
        referenced_by,
        draft_panel,
    })
}

/// The HAL link sections of a detail resource: its body's outgoing links
/// (HAL and raw JSON), its code-location annotations links, and its
/// backlinks (HAL and raw JSON).
pub struct HalSections {
    /// `rdm:link`.
    pub outgoing_hal: Vec<crate::hal::HalLink>,
    /// `_embedded.links`.
    pub outgoing_json: Vec<Value>,
    /// `rdm:annotations`.
    pub annotations_hal: Vec<crate::hal::HalLink>,
    /// `rdm:backlink`.
    pub backlink_hal: Vec<crate::hal::HalLink>,
    /// `_embedded.backlinks`.
    pub backlink_json: Vec<Value>,
}

impl HalSections {
    /// `resource` with these sections.
    #[must_use]
    pub fn apply<T: serde::Serialize>(
        self,
        resource: crate::hal::HalResource<T>,
    ) -> crate::hal::HalResource<T> {
        resource
            .with_links("rdm:link", self.outgoing_hal)
            .with_links("rdm:backlink", self.backlink_hal)
            .with_links("rdm:annotations", self.annotations_hal)
            .with_embedded("links", self.outgoing_json)
            .with_embedded("backlinks", self.backlink_json)
    }
}

/// Reads a detail resource's HAL link sections: `body`'s links (code links
/// defaulting to `commit`) and the backlinks of `reference`.
///
/// # Errors
///
/// A failing read.
pub fn hal_sections(
    session: &mut Session,
    project: &str,
    reference: &str,
    body: &str,
    commit: Option<&str>,
) -> Result<HalSections, ExtensionError> {
    let body_links = crate::link_render::resolve_body_links(session, project, commit, body)?;
    let (outgoing_hal, outgoing_json) = crate::link_render::outgoing_link_views(&body_links);
    let annotations_hal = crate::link_render::annotations_links(&body_links);
    let backlink_json = crate::link_render::backlinks(session, project, reference)?;
    let backlink_hal = crate::link_render::backlink_hal(session, project, &backlink_json)?;
    Ok(HalSections {
        outgoing_hal,
        outgoing_json,
        annotations_hal,
        backlink_hal,
        backlink_json,
    })
}

/// The sections a detail page reads for its response format.
pub enum PageSections {
    /// A HAL resource's link sections.
    Hal(HalSections),
    /// An HTML page's sections.
    Html(DetailSections),
}

/// Reads the sections of `page`'s detail response in `format`: the HAL
/// link sections of its `body` ([`hal_sections`]), or the HTML page's
/// ([`detail_sections`]). `commit` is the one a code link in `body`
/// defaults to.
///
/// `body` is the only page text resolved, so the HTML sections'
/// [`DetailSections::links`] has one entry; a page with more texts calls
/// [`detail_sections`] itself.
///
/// Only the HTML sections use the last two arguments. `current` is whether
/// `body` is the document as it is now rather than at a pinned `?at=`
/// revision: only then are inline highlights collected and the draft panel
/// read. `author` is the viewer, whose own open draft that panel shows;
/// with none, it offers to start a review.
///
/// # Errors
///
/// A failing read.
#[allow(clippy::too_many_arguments)]
pub fn page_sections(
    session: &mut Session,
    project: &str,
    format: crate::content_type::ResponseFormat,
    page: &PageDoc,
    body: &str,
    commit: Option<&str>,
    current: bool,
    author: Option<&str>,
) -> Result<PageSections, ExtensionError> {
    Ok(match format {
        crate::content_type::ResponseFormat::HalJson => PageSections::Hal(hal_sections(
            session,
            project,
            &page.reference(),
            body,
            commit,
        )?),
        crate::content_type::ResponseFormat::Html => PageSections::Html(detail_sections(
            session,
            project,
            page,
            vec![(body.to_string(), commit.map(str::to_string))],
            current,
            author,
            page.phases(),
        )?),
    })
}

/// The texts of one shown comment, by their place in the page's batch.
struct CommentTexts {
    body: usize,
    reply: Option<usize>,
    applied: Option<usize>,
}

/// Reads, filters and shapes every review shown on a detail page, resolving
/// `page_texts` and every shown review text in one `link.resolve-text`
/// call; answers the section and `page_texts`' links.
///
/// Drafts are always excluded, and reviews come oldest first, as
/// `review.on-document` gives them. `allow_highlight` disables
/// inline-highlight collection (used when the page renders a historical
/// `?at=` body, whose bytes the current-body resolution ranges do not
/// index) — quote previews still render. A host without the reviews
/// extension shows no reviews.
///
/// # Errors
///
/// A failing read.
pub fn page_reviews(
    session: &mut Session,
    project: &str,
    page: &PageDoc,
    allow_highlight: bool,
    page_texts: Vec<(String, Option<String>)>,
) -> Result<(PageReviews, Vec<Vec<BodyLink>>), ExtensionError> {
    let reviews: Vec<ReviewData> = match session.optional(
        "review.on-document",
        json!({ "project": project, "on": page.reference() }),
    )? {
        Some(output) => read_output("review.on-document", output)?,
        None => Vec::new(),
    };

    let page_count = page_texts.len();
    let mut texts = page_texts;
    let mut push = |text: String| {
        texts.push((text, None));
        texts.len() - 1
    };
    let mut placed: Vec<(usize, Vec<(&CommentData, CommentTexts)>)> = Vec::new();
    for review in &reviews {
        let summary = push(review.body.clone());
        let comments = review
            .comments
            .iter()
            .filter(|comment| comment_shown(page, review, comment))
            .map(|comment| {
                let applied = comment.applied_commit_link.as_ref().map(|link| {
                    let short: String = link
                        .strip_prefix("rdm:src@")
                        .unwrap_or(link)
                        .chars()
                        .take(7)
                        .collect();
                    push(format!("[`{short}`](<{link}>)"))
                });
                let texts = CommentTexts {
                    body: push(comment.body.clone()),
                    reply: comment.reply.clone().map(&mut push),
                    applied,
                };
                (comment, texts)
            })
            .collect();
        placed.push((summary, comments));
    }
    let mut links = crate::link_render::resolve_texts(session, project, &texts, LinkPages::Detail)?;
    links.resize(texts.len(), Vec::new());
    let rendered = |index: usize| render_markdown_with_links(&texts[index].0, &links[index]);

    let mut views = Vec::with_capacity(reviews.len());
    let mut highlights = Vec::new();
    for (review, (summary, comments)) in reviews.iter().zip(placed) {
        let mut comment_views = Vec::new();
        for (comment, at) in comments {
            let anchor_ref = format!("{}-c{}", review.id, comment.id);
            let on_page_body = comment_targets_page_body(page, review, comment);
            let resolution = &comment.resolution;
            let (quote_text, quote_highlightable, outdated) = match &comment.anchor {
                None => (None, false, false),
                Some(anchor) => match resolution["state"].as_str() {
                    Some("resolved") if resolution["body"] == "current" => {
                        let current = &resolution["current"];
                        let highlightable = on_page_body && allow_highlight && !current.is_null();
                        if highlightable {
                            let start = current["range_start"].as_u64().unwrap_or_default();
                            let end = current["range_end"].as_u64().unwrap_or_default();
                            highlights.push(HighlightSpan {
                                range: start as usize..end as usize,
                                anchor_ref: anchor_ref.clone(),
                            });
                        }
                        (quote(resolution), highlightable, false)
                    }
                    // Resolved against the historical body: the range does
                    // not index the current body, so no inline highlight.
                    Some("resolved") => (quote(resolution), false, false),
                    Some("drifted") => (quote(resolution), false, true),
                    // Nothing resolvable: fall back to the quote stored in
                    // the anchor itself (what the reviewer originally
                    // selected).
                    _ => (stored_quote(anchor), false, true),
                },
            };
            let (applied_commit, applied_commit_html) = match at.applied {
                Some(index) => (
                    None,
                    Some(crate::annotation_views::strip_paragraph(&rendered(index))),
                ),
                None => (comment.applied_commit.clone(), None),
            };
            comment_views.push(ReviewCommentView {
                anchor_ref,
                status: comment_status_label(&comment.status),
                status_class: comment_status_class(&comment.status),
                applied_commit,
                applied_commit_html,
                body_html: rendered(at.body),
                reply_html: at.reply.map(rendered),
                cross_link: cross_link(project, page, review, comment),
                degradation: if comment.anchor.is_none() {
                    crate::annotation_views::degradation_of(
                        comment.target.reason.as_deref(),
                        comment.target.reason_note.as_deref(),
                        comment.intended_path.as_deref(),
                    )
                } else {
                    None
                },
                quote_text,
                line_label: comment.anchor.as_ref().and_then(line_label),
                quote_highlightable,
                outdated,
            });
        }
        views.push(ReviewView {
            id: review.id.clone(),
            author: review.author.clone(),
            created_relative: relative_time(review.created),
            state: review_state_label(&review.state),
            state_class: review_state_class(&review.state),
            verdict: review.verdict.as_deref().map(verdict_label),
            verdict_class: review.verdict.as_deref().map(verdict_class),
            summary_html: rendered(summary),
            comments: comment_views,
            dismiss_href: (review.state == "submitted")
                .then(|| format!("/projects/{project}/reviews/{}/form/dismiss", review.id)),
        });
    }
    links.truncate(page_count);
    Ok((
        PageReviews {
            reviews: views,
            highlights,
        },
        links,
    ))
}

/// The quote a resolution carries.
fn quote(resolution: &Value) -> Option<String> {
    resolution["quote"].as_str().map(str::to_string)
}

/// The line range of a line-anchored comment (`line 3`, `lines 3-5`);
/// `None` for any other anchor.
fn line_label(anchor: &Value) -> Option<String> {
    if anchor["anchor_type"] != "line-range" {
        return None;
    }
    let start = anchor["start_line"].as_u64()?;
    let end = anchor["end_line"].as_u64().unwrap_or(start);
    Some(if start == end {
        format!("line {start}")
    } else {
        format!("lines {start}-{end}")
    })
}

/// Assembles the draft-review panel for a detail page: the visitor's open
/// draft on `target` (a review target reference, matched by the
/// `rdm_author` cookie identity), or the data for a "Start review" form
/// when they have none.
///
/// Draft privacy: only a draft whose author equals `author` is surfaced —
/// other visitors' drafts stay invisible, matching the non-draft filter in
/// [`page_reviews`]. With no author identity (`None`), no draft is ever
/// resumed. When several drafts by the same author exist on the document
/// (possible via the API), the oldest (lowest id) wins, deterministically.
///
/// `phases` supplies the `doc`-scope dropdown options and is non-empty only
/// for roadmap detail pages.
///
/// # Errors
///
/// A failing `review.list`.
pub fn draft_panel(
    session: &mut Session,
    project: &str,
    target: &str,
    phases: &[PhaseInfo],
    author: Option<&str>,
) -> Result<DraftPanelView, ExtensionError> {
    let draft = match author {
        None => None,
        Some(author) => own_draft(session, project, target, author)?.map(|review| {
            let comments = review
                .comments
                .iter()
                .map(|c| DraftCommentView {
                    id: c.id,
                    body_md: c.body.clone(),
                    doc_label: draft_doc_label(phases, c.doc.as_ref()),
                    doc_options: doc_options(phases, c.doc.as_ref()),
                    anchor_preview: c.anchor.as_ref().and_then(stored_quote),
                })
                .collect();
            DraftReviewView {
                id: review.id,
                summary_md: review.body,
                comments,
            }
        }),
    };
    Ok(DraftPanelView {
        target_ref: target.to_string(),
        author_value: author.unwrap_or_default().to_string(),
        draft,
        doc_options: doc_options(phases, None),
    })
}

/// `author`'s oldest open draft on `target` (a review target reference),
/// through `review.list`; none when the host has no reviews extension.
///
/// # Errors
///
/// A failing `review.list` (an unknown target among them).
pub fn own_draft(
    session: &mut Session,
    project: &str,
    target: &str,
    author: &str,
) -> Result<Option<ReviewData>, ExtensionError> {
    let Some(output) = session.optional(
        "review.list",
        json!({ "project": project, "on": target, "state": "draft", "author": author }),
    )?
    else {
        return Ok(None);
    };
    let drafts: Vec<ReviewData> = read_output("review.list", output)?;
    Ok(drafts.into_iter().min_by(|a, b| a.id.cmp(&b.id)))
}

/// Builds the `doc`-scope `<select>` options from a roadmap's phases,
/// flagging the option matching `current` as selected. Empty when the page
/// has no phases (phase and task pages — no dropdown renders).
///
/// When `current` names a stem missing from the live phase list (the phase
/// was deleted after the comment was scoped), a synthetic selected option
/// carrying that stale stem is appended, so an untouched edit-form submit
/// round-trips the scope unchanged instead of silently clearing it (a
/// `<select>` always posts a value; without the synthetic entry the browser
/// would fall back to "Whole roadmap").
fn doc_options(phases: &[PhaseInfo], current: Option<&CommentScope>) -> Vec<DocOption> {
    let current_stem = current.map(|d| d.stem.as_str());
    let mut options: Vec<DocOption> = phases
        .iter()
        .map(|phase| DocOption {
            stem: phase.stem.clone(),
            label: phase.label(),
            selected: Some(phase.stem.as_str()) == current_stem,
        })
        .collect();
    if let Some(stem) = current_stem
        && !options.iter().any(|o| o.stem == stem)
    {
        options.push(DocOption {
            stem: stem.to_string(),
            label: format!("Phase {stem} (deleted)"),
            selected: true,
        });
    }
    options
}

/// Display label for a draft comment's scope: "Whole document", or the
/// targeted phase (falling back to the raw stem, marked deleted, when it
/// isn't in `phases`).
fn draft_doc_label(phases: &[PhaseInfo], doc: Option<&CommentScope>) -> String {
    match doc {
        None => "Whole document".to_string(),
        Some(CommentScope { stem, .. }) => phases
            .iter()
            .find(|phase| &phase.stem == stem)
            .map_or_else(|| format!("Phase {stem} (deleted)"), PhaseInfo::label),
    }
}

/// The page a review (`review.show`'s output) renders on: its target, or,
/// for a change review, the phase or task its `implements` plan itself
/// implements ([`implemented_item`]); `None` when a change review's plan
/// resolves to neither.
///
/// # Errors
///
/// A failing `plan.show` other than "not found".
pub fn review_page_target(
    session: &mut Session,
    project: &str,
    review: &Value,
) -> Result<Option<ReviewTarget>, ExtensionError> {
    let Some(target) = review["target"]["ref"]
        .as_str()
        .and_then(|reference| reference.parse::<ReviewTarget>().ok())
    else {
        return Ok(None);
    };
    match target {
        ReviewTarget::Change { .. } => {
            implemented_item(session, project, review["implements"].as_str())
        }
        other => Ok(Some(other)),
    }
}

/// The phase or task the plan `implements` (an `rdm:plan/<slug>` link)
/// itself implements, when it can be resolved.
///
/// A change review names commits in the source repository, so it has no
/// document of its own in the plan repo — but it always records the *plan* it
/// implements, and that plan records the phase or task it was written for. That
/// two-hop walk is what gives a change review a page to render on: the page of
/// the item whose implementation it reviewed.
///
/// `None` when no plan is named, when the plan is gone, or when the plan
/// implements something other than a phase or a task.
///
/// # Errors
///
/// A failing `plan.show` other than "not found".
pub fn implemented_item(
    session: &mut Session,
    project: &str,
    implements: Option<&str>,
) -> Result<Option<ReviewTarget>, ExtensionError> {
    let Some(ItemRef::Plan { slug }) = implements.and_then(ItemRef::from_uri) else {
        return Ok(None);
    };
    let plan = match session.optional(
        "plan.show",
        json!({ "project": project, "slug": slug, "no_body": true }),
    ) {
        Ok(Some(plan)) => plan,
        Ok(None) => return Ok(None),
        Err(err) if err.class == ErrorClass::NotFound => return Ok(None),
        Err(err) => return Err(err),
    };
    Ok(
        match plan["implements"].as_str().and_then(ItemRef::from_uri) {
            Some(item @ (ItemRef::Phase { .. } | ItemRef::Task { .. })) => Some(item.into()),
            _ => None,
        },
    )
}

/// Whether one comment of a shown review is rendered on the page.
///
/// Only one case filters: a roadmap review shown on a *phase* page shows
/// just the comments doc-scoped into that phase.
fn comment_shown(page: &PageDoc, review: &ReviewData, comment: &CommentData) -> bool {
    match page {
        PageDoc::Phase { stem, .. } if review.target.kind == "roadmap" => {
            doc_scoped_to_stem(comment, stem)
        }
        _ => true,
    }
}

/// Whether the comment's anchor resolves against the body the page renders
/// (a prerequisite for inline highlighting).
fn comment_targets_page_body(page: &PageDoc, review: &ReviewData, comment: &CommentData) -> bool {
    match page {
        // On a roadmap page, doc-scoped comments point into phase bodies.
        PageDoc::Roadmap { .. } => comment.doc.is_none(),
        // On a phase page every shown comment targets the phase body:
        // phase-review comments directly, roadmap-review comments via the
        // doc filter in `comment_shown`.
        PageDoc::Phase { .. } => review.target.kind != "roadmap" || comment.doc.is_some(),
        PageDoc::Task { .. } => true,
    }
}

/// True when `comment` is doc-scoped to the phase with the given stem.
fn doc_scoped_to_stem(comment: &CommentData, stem: &str) -> bool {
    comment
        .doc
        .as_ref()
        .is_some_and(|doc| doc.kind == "phase" && doc.stem == stem)
}

/// Cross-document link for a comment rendered away from its own document:
/// roadmap page → the phase a doc-scoped comment targets, and phase page →
/// the roadmap review a doc-scoped comment came from.
fn cross_link(
    project: &str,
    page: &PageDoc,
    review: &ReviewData,
    comment: &CommentData,
) -> Option<DocLink> {
    match page {
        PageDoc::Roadmap { roadmap, phases } => {
            let CommentScope { stem, .. } = comment.doc.as_ref()?;
            let label = phases.iter().find(|phase| &phase.stem == stem).map_or_else(
                || format!("View in phase {stem}"),
                |phase| format!("View in {}", phase.label()),
            );
            Some(DocLink {
                label,
                href: format!(
                    "/projects/{project}/roadmaps/{roadmap}/phases/{stem}#comment-{}-c{}",
                    review.id, comment.id
                ),
            })
        }
        PageDoc::Phase { roadmap, .. } if review.target.kind == "roadmap" => Some(DocLink {
            label: format!("From roadmap review by {}", review.author),
            href: format!(
                "/projects/{project}/roadmaps/{roadmap}#review-{}",
                review.id
            ),
        }),
        PageDoc::Phase { .. } | PageDoc::Task { .. } => None,
    }
}

/// Returns the quote text stored in the anchor itself (tagged on
/// `anchor_type`), for anchors that no longer resolve anywhere.
#[must_use]
pub fn stored_quote(anchor: &Value) -> Option<String> {
    match anchor["anchor_type"].as_str()? {
        "text-quote" => anchor["quote"].as_str().map(str::to_string),
        // The snippet rdm captured at `created_commit` is what the comment
        // was about, whether or not those lines still match today.
        "line-range" => anchor["snippet"].as_str().map(str::to_string),
        // A file-quote's text lives in the source repository, not in any
        // page this server renders, so there is nothing to highlight inline.
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The `plan/<slug>` review-target kind has no page of its own, so
    /// `target_detail_href` points at its generic document page — a
    /// well-formed in-app path. Without it, a review list containing a
    /// plan-targeted review could not render at all.
    #[test]
    fn target_detail_href_handles_plan_target() {
        let href = target_detail_href(
            "rdm",
            &ReviewTarget::Item(ItemRef::Plan {
                slug: "impl-auth-v2".to_string(),
            }),
        );
        assert!(!href.is_empty());
        assert!(
            href.starts_with('/'),
            "expected an app-relative path: {href}"
        );
        assert_eq!(href, "/projects/rdm/docs/plan/impl-auth-v2");
    }

    /// The `change/<head>` review-target kind, like `Plan` above, has no
    /// rdm-server detail route — there is no in-app document at all, since a
    /// change names commits in the project's *source* repository. Mirrors
    /// `target_detail_href_handles_plan_target` for the arm that
    /// conspicuously lacked its own test despite sitting right next to one.
    #[test]
    fn target_detail_href_handles_change_target() {
        let href = target_detail_href(
            "rdm",
            &ReviewTarget::Change {
                head: "a".repeat(40),
                base: Some("b".repeat(40)),
            },
        );
        assert_eq!(href, "/projects/rdm");
    }

    /// A file-quote anchor's text lives in the source repository, not on
    /// any page this server renders — `stored_quote` has nothing to
    /// highlight inline and returns `None`.
    #[test]
    fn stored_quote_returns_none_for_a_file_quote_anchor() {
        let anchor = json!({
            "anchor_type": "file-quote",
            "path": "src/lib.rs",
            "quote": "fn x() {}",
            "occurrence": 1,
            "start_line": 1,
            "end_line": 1,
        });
        assert_eq!(stored_quote(&anchor), None);
    }

    /// The `Some` baseline the `None` file-quote case above is contrasted
    /// against: a text-quote anchor's quote lives in the anchor itself, so
    /// `stored_quote` returns it verbatim.
    #[test]
    fn stored_quote_returns_the_quote_for_a_text_quote_anchor() {
        let anchor = json!({
            "anchor_type": "text-quote",
            "quote": "exact text",
            "prefix": "",
            "suffix": "",
        });
        assert_eq!(stored_quote(&anchor), Some("exact text".to_string()));
    }

    /// A line-anchored comment shows its range; any other anchor none.
    #[test]
    fn line_label_names_a_line_range_anchor() {
        let one = json!({ "anchor_type": "line-range", "start_line": 3, "end_line": 3 });
        let many = json!({ "anchor_type": "line-range", "start_line": 3, "end_line": 5 });
        assert_eq!(line_label(&one).as_deref(), Some("line 3"));
        assert_eq!(line_label(&many).as_deref(), Some("lines 3-5"));
        assert_eq!(line_label(&json!({ "anchor_type": "text-quote" })), None);
    }
}
