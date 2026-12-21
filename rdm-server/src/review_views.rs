//! Shared assembly of the detail pages' Reviews sections.
//!
//! The roadmap, phase, and task detail handlers all render the same thing:
//! every non-draft review of the page's document, each comment resolved via
//! `rdm_ext_reviews::anchor::resolve_comments`, plus the inline highlight spans to
//! thread through `render_markdown_with_highlights`. This module is the one
//! implementation of that sequence; the handlers only differ in the
//! [`PageDoc`](crate::review_views::PageDoc) they pass (which also drives the cross-document links between
//! roadmap reviews and the phases their `doc`-scoped comments point at).

use crate::markdown::{HighlightSpan, render_markdown_with_links};
use crate::templates::{
    DocLink, DocOption, DraftCommentView, DraftPanelView, DraftReviewView, ReviewCommentView,
    ReviewView, comment_status_class, comment_status_label, relative_time, review_state_class,
    review_state_label, verdict_class, verdict_label,
};
use rdm_core::document::Document;
use rdm_core::item_ref::ItemRef;
use rdm_core::model::ReviewTarget;
use rdm_ext_reviews::anchor::Resolution;
use rdm_ext_reviews::model::{
    Anchor, CommentDoc, CommentDocKind, Review, ReviewComment, ReviewState,
};
use rdm_ext_roadmaps::model::Phase;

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

/// The document a detail page renders, deciding which reviews it shows,
/// which comments highlight inline in its body, and which link elsewhere.
pub enum PageDoc<'a> {
    /// A roadmap detail page. `phases` (the roadmap's phase list, as
    /// already loaded by the handler) labels the cross-links for
    /// `doc`-scoped comments.
    Roadmap {
        /// Roadmap slug.
        roadmap: &'a str,
        /// The roadmap's phases, for cross-link labels.
        phases: &'a [(String, Document<Phase>)],
    },
    /// A phase detail page.
    Phase {
        /// Parent roadmap slug.
        roadmap: &'a str,
        /// Phase file stem.
        stem: &'a str,
    },
    /// A task detail page.
    Task {
        /// Task slug.
        slug: &'a str,
    },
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
    /// `rdm:` links (see `crate::link_render::resolve_body_links`), threaded
    /// through in every branch so links render in every mode.
    #[must_use]
    pub fn render_body(
        &self,
        body: &str,
        annotate: bool,
        links: &[crate::link_render::BodyLink],
    ) -> String {
        if annotate {
            crate::markdown::render_markdown_annotated_with_links(body, links)
        } else if self.highlights.is_empty() {
            crate::markdown::render_markdown_with_links(body, links)
        } else {
            crate::markdown::render_markdown_with_highlights(body, &self.highlights, links)
        }
    }
}

/// Loads, filters, resolves, and shapes every review shown on a detail page.
///
/// Drafts are always excluded. Reviews are ordered oldest-first by their
/// `created` timestamp. `allow_highlight` disables inline-highlight
/// collection (used when the page renders a historical `?at=` body, whose
/// bytes the current-body resolution ranges do not index) — quote previews
/// still render.
///
/// Each comment body, comment reply, and review summary body is resolved
/// for `rdm:` links (via [`crate::link_render::resolve_body_links`]) and
/// rendered through [`render_markdown_with_links`], the same treatment
/// applied to roadmap/phase/task bodies — so an `rdm:` link written inside
/// a review gets the item/code/broken markup rather than a raw, dead href.
///
/// # Errors
///
/// Propagates `rdm_ext_reviews::io::list_reviews` failures (project not
/// found, unreadable reviews directory, malformed review file) and
/// `crate::link_render::resolve_body_links` failures for any comment,
/// reply, or summary body.
pub fn page_reviews(
    kinds: &'static rdm_kernel::kind::KindRegistry,
    store: &impl rdm_kernel::store::VersionedStore,
    project: &str,
    page: &PageDoc<'_>,
    allow_highlight: bool,
) -> Result<PageReviews, crate::error::ServeError> {
    let all = rdm_ext_reviews::io::list_reviews(store, project)?;
    let mut selected: Vec<(String, Document<Review>)> = all
        .into_iter()
        .filter(|(_, doc)| {
            doc.frontmatter.state != ReviewState::Draft
                && review_applies(store, project, page, &doc.frontmatter)
        })
        .collect();
    selected.sort_by_key(|(_, doc)| doc.frontmatter.created);

    let mut reviews = Vec::with_capacity(selected.len());
    let mut highlights = Vec::new();
    for (id, doc) in &selected {
        let review = &doc.frontmatter;
        // The same one per-review read the JSON endpoints use
        // (`rdm_ext_reviews::ops::resolve_review`): a change review's
        // anchors resolve against the source repository, and each comment's
        // coarsest true target — the degradation reason an anchorless comment
        // shows — is core's, never re-derived here.
        let reading = crate::source_repo::resolve_review_for_project(kinds, store, project, review);
        let commit_refs = review.commit_refs();
        let mut comments = Vec::new();
        for ((comment, resolved), target) in review
            .comments
            .iter()
            .zip(&reading.resolutions)
            .zip(&reading.targets)
        {
            if !comment_shown(page, review, comment) {
                continue;
            }
            let anchor_ref = format!("{id}-c{}", comment.id);
            let on_page_body = comment_targets_page_body(page, review, comment);

            let (quote_text, quote_highlightable, outdated) = match &comment.anchor {
                None => (None, false, false),
                Some(anchor) => match &resolved.resolution {
                    Resolution::Current { range } => {
                        let highlightable = on_page_body && allow_highlight;
                        if highlightable {
                            highlights.push(HighlightSpan {
                                range: range.clone(),
                                anchor_ref: anchor_ref.clone(),
                            });
                        }
                        (resolved.quote.clone(), highlightable, false)
                    }
                    // Resolved against the historical body: the range does
                    // not index the current body, so no inline highlight;
                    // drift decides the badge.
                    Resolution::Original { drifted, .. } => {
                        (resolved.quote.clone(), false, *drifted)
                    }
                    // Nothing resolvable: fall back to the quote stored in
                    // the anchor itself (what the reviewer originally
                    // selected).
                    Resolution::Unresolved => (stored_quote(anchor), false, true),
                },
            };

            // Reviews carry no stamped commit (unlike phase/task bodies),
            // so a code link in a comment/reply/summary always falls back
            // to the project's default branch — same precedent as roadmap
            // bodies in the HTML handlers.
            let body_links =
                crate::link_render::resolve_body_links(kinds, store, project, None, &comment.body)?;
            let body_html = render_markdown_with_links(&comment.body, &body_links);
            let reply_html = match comment.reply.as_deref() {
                Some(reply) => {
                    let reply_links =
                        crate::link_render::resolve_body_links(kinds, store, project, None, reply)?;
                    Some(render_markdown_with_links(reply, &reply_links))
                }
                None => None,
            };

            let (applied_commit, applied_commit_html) =
                applied_commit_view(kinds, store, project, &commit_refs, comment)?;

            comments.push(ReviewCommentView {
                anchor_ref,
                status: comment_status_label(&comment.status).to_string(),
                status_class: comment_status_class(&comment.status).to_string(),
                applied_commit,
                applied_commit_html,
                body_html,
                reply_html,
                cross_link: cross_link(project, page, id, review, comment),
                degradation: if comment.anchor.is_none() {
                    crate::annotation_views::degradation(
                        target.reason.as_ref(),
                        comment.intended_path.as_deref(),
                    )
                } else {
                    None
                },
                quote_text,
                line_label: comment
                    .anchor
                    .as_ref()
                    .and_then(rdm_ext_reviews::display::anchor_line_label),
                quote_highlightable,
                outdated,
            });
        }
        let summary_links =
            crate::link_render::resolve_body_links(kinds, store, project, None, &doc.body)?;
        reviews.push(ReviewView {
            id: id.clone(),
            author: review.author.clone(),
            created_relative: relative_time(review.created),
            state: review_state_label(&review.state).to_string(),
            state_class: review_state_class(&review.state).to_string(),
            verdict: review
                .verdict
                .as_ref()
                .map(|v| verdict_label(v).to_string()),
            verdict_class: review
                .verdict
                .as_ref()
                .map(|v| verdict_class(v).to_string()),
            summary_html: render_markdown_with_links(&doc.body, &summary_links),
            comments,
            dismiss_href: (review.state == ReviewState::Submitted)
                .then(|| format!("/projects/{project}/reviews/{id}/form/dismiss")),
        });
    }
    Ok(PageReviews {
        reviews,
        highlights,
    })
}

/// A comment's `applied_commit` as `(inert value, link HTML)` — exactly one
/// is `Some` when the comment has one.
///
/// A value core derives a source-commit reference for (`commit_refs`, from
/// [`Review::commit_refs`](rdm_ext_reviews::model::Review::commit_refs)) renders as the same link a
/// body `rdm:src@<sha>` gets, its first seven characters as link text —
/// that is a commit recorded in the source repository, on a review of any
/// kind. Any other value stays inert and verbatim: a commit recorded in the
/// plan repo (there is no link form for one), and a legacy value that is not
/// commit-shaped (e.g. `HEAD`), which was never a link.
fn applied_commit_view(
    kinds: &'static rdm_kernel::kind::KindRegistry,
    store: &impl rdm_kernel::store::Store,
    project: &str,
    commit_refs: &[rdm_ext_reviews::model::ReviewCommitRef],
    comment: &ReviewComment,
) -> rdm_ext_links::Result<(Option<String>, Option<String>)> {
    let Some(applied) = &comment.applied_commit else {
        return Ok((None, None));
    };
    let Some(commit_ref) = commit_refs
        .iter()
        .find(|r| r.comment == Some(comment.id) && r.field == "applied_commit")
    else {
        return Ok((Some(applied.clone()), None));
    };
    let short: String = commit_ref.rev.chars().take(7).collect();
    let html = crate::annotation_views::inline_link_html(
        kinds,
        store,
        project,
        &format!("`{short}`"),
        &commit_ref.link(),
    )?;
    Ok((None, Some(html)))
}

/// Assembles the draft-review panel for a detail page: the visitor's open
/// draft on `target` (matched by the `rdm_author` cookie identity), or the
/// data for a "Start review" form when they have none.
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
/// Propagates `rdm_ext_reviews::io::list_reviews` failures (project not
/// found, unreadable reviews directory, malformed review file).
pub fn draft_panel(
    store: &impl rdm_kernel::store::Store,
    project: &str,
    target: &ReviewTarget,
    phases: &[(String, Document<Phase>)],
    author: Option<&str>,
) -> rdm_ext_reviews::Result<DraftPanelView> {
    let draft = match author {
        None => None,
        Some(author) => {
            let all = rdm_ext_reviews::io::list_reviews(store, project)?;
            let matches = rdm_ext_reviews::ops::filter_reviews(
                all,
                &rdm_ext_reviews::ops::ReviewFilter {
                    target: Some(target.clone()),
                    state: Some(ReviewState::Draft),
                    verdict: None,
                    author: Some(author.to_string()),
                    ..Default::default()
                },
            );
            // `list_reviews` is id-sorted, so the first match is stable.
            matches.into_iter().next().map(|(id, doc)| {
                let comments = doc
                    .frontmatter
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
                    id,
                    summary_md: doc.body.clone(),
                    comments,
                }
            })
        }
    };
    Ok(DraftPanelView {
        target_ref: target.label(),
        author_value: author.unwrap_or_default().to_string(),
        draft,
        doc_options: doc_options(phases, None),
    })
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
fn doc_options(
    phases: &[(String, Document<Phase>)],
    current: Option<&CommentDoc>,
) -> Vec<DocOption> {
    let current_stem = current.map(|d| d.stem.as_str());
    let mut options: Vec<DocOption> = phases
        .iter()
        .map(|(stem, doc)| DocOption {
            stem: stem.clone(),
            label: format!("Phase {}: {}", doc.frontmatter.phase, doc.frontmatter.title),
            selected: Some(stem.as_str()) == current_stem,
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
fn draft_doc_label(phases: &[(String, Document<Phase>)], doc: Option<&CommentDoc>) -> String {
    match doc {
        None => "Whole document".to_string(),
        Some(CommentDoc {
            kind: CommentDocKind::Phase,
            stem,
        }) => phases
            .iter()
            .find(|(s, _)| s == stem)
            .map(|(_, d)| format!("Phase {}: {}", d.frontmatter.phase, d.frontmatter.title))
            .unwrap_or_else(|| format!("Phase {stem} (deleted)")),
    }
}

/// The phase or task a change review's `implements: rdm:plan/<slug>` plan
/// itself implements, when it can be resolved.
///
/// A change review names commits in the source repository, so it has no
/// document of its own in the plan repo — but it always records the *plan* it
/// implements, and that plan records the phase or task it was written for. That
/// two-hop walk is what gives a change review a page to render on: the page of
/// the item whose implementation it reviewed.
///
/// `None` when the review records no plan, when the plan is gone, or when the
/// plan implements something other than a phase or a task.
pub(crate) fn implemented_item(
    store: &impl rdm_kernel::store::Store,
    project: &str,
    review: &Review,
) -> Option<ReviewTarget> {
    let ItemRef::Plan { slug } = review.implements.as_ref()? else {
        return None;
    };
    let plan = rdm_ext_plans::io::load_plan(store, project, slug).ok()?;
    match plan.frontmatter.implements {
        item @ (ItemRef::Phase { .. } | ItemRef::Task { .. }) => Some(item.into()),
        _ => None,
    }
}

/// Whether a review belongs on the given page at all.
///
/// The `Change` arms are the one place this needs the store: a change review
/// reaches the page of the item its `implements` plan implements (see
/// [`implemented_item`]). Without them no HTML page would render a change
/// review at all, and its resolution states would be unobservable outside the
/// JSON API.
fn review_applies(
    store: &impl rdm_kernel::store::VersionedStore,
    project: &str,
    page: &PageDoc<'_>,
    review: &Review,
) -> bool {
    match (page, &review.target) {
        (PageDoc::Roadmap { roadmap, .. }, ReviewTarget::Item(ItemRef::Roadmap { roadmap: r })) => {
            r == roadmap
        }
        (
            PageDoc::Phase { roadmap, stem },
            ReviewTarget::Item(ItemRef::Phase {
                roadmap: r,
                stem: s,
            }),
        ) => r == roadmap && s == stem,
        // A roadmap review reaches a phase page when at least one of its
        // comments is doc-scoped into that phase.
        (PageDoc::Phase { roadmap, stem }, ReviewTarget::Item(ItemRef::Roadmap { roadmap: r })) => {
            r == roadmap && review.comments.iter().any(|c| doc_scoped_to_stem(c, stem))
        }
        (PageDoc::Task { slug }, ReviewTarget::Item(ItemRef::Task { slug: s })) => s == slug,
        // A change review reaches the page of the item its plan implements.
        (PageDoc::Phase { roadmap, stem }, ReviewTarget::Change { .. }) => matches!(
            implemented_item(store, project, review),
            Some(ReviewTarget::Item(ItemRef::Phase { roadmap: r, stem: t })) if r == *roadmap && t == *stem
        ),
        (PageDoc::Task { slug }, ReviewTarget::Change { .. }) => matches!(
            implemented_item(store, project, review),
            Some(ReviewTarget::Item(ItemRef::Task { slug: s })) if s == *slug
        ),
        _ => false,
    }
}

/// Whether one comment of an applicable review is rendered on the page.
///
/// Only one case filters: a roadmap review shown on a *phase* page shows
/// just the comments doc-scoped into that phase.
fn comment_shown(page: &PageDoc<'_>, review: &Review, comment: &ReviewComment) -> bool {
    match (page, &review.target) {
        (PageDoc::Phase { stem, .. }, ReviewTarget::Item(ItemRef::Roadmap { .. })) => {
            doc_scoped_to_stem(comment, stem)
        }
        _ => true,
    }
}

/// Whether the comment's anchor resolves against the body the page renders
/// (a prerequisite for inline highlighting).
fn comment_targets_page_body(page: &PageDoc<'_>, review: &Review, comment: &ReviewComment) -> bool {
    match page {
        // On a roadmap page, doc-scoped comments point into phase bodies.
        PageDoc::Roadmap { .. } => comment.doc.is_none(),
        // On a phase page every shown comment targets the phase body:
        // phase-review comments directly, roadmap-review comments via the
        // doc filter in `comment_shown`.
        PageDoc::Phase { .. } => match &review.target {
            ReviewTarget::Item(ItemRef::Roadmap { .. }) => comment.doc.is_some(),
            _ => true,
        },
        PageDoc::Task { .. } => true,
    }
}

/// True when `comment` is doc-scoped to the phase with the given stem.
fn doc_scoped_to_stem(comment: &ReviewComment, stem: &str) -> bool {
    matches!(
        &comment.doc,
        Some(CommentDoc {
            kind: CommentDocKind::Phase,
            stem: s,
        }) if s == stem
    )
}

/// Cross-document link for a comment rendered away from its own document:
/// roadmap page → the phase a doc-scoped comment targets, and phase page →
/// the roadmap review a doc-scoped comment came from.
fn cross_link(
    project: &str,
    page: &PageDoc<'_>,
    review_id: &str,
    review: &Review,
    comment: &ReviewComment,
) -> Option<DocLink> {
    match page {
        PageDoc::Roadmap { roadmap, phases } => {
            let CommentDoc {
                kind: CommentDocKind::Phase,
                stem,
            } = comment.doc.as_ref()?;
            let label = phases
                .iter()
                .find(|(s, _)| s == stem)
                .map(|(_, doc)| {
                    format!(
                        "View in Phase {}: {}",
                        doc.frontmatter.phase, doc.frontmatter.title
                    )
                })
                .unwrap_or_else(|| format!("View in phase {stem}"));
            Some(DocLink {
                label,
                href: format!(
                    "/projects/{project}/roadmaps/{roadmap}/phases/{stem}#comment-{review_id}-c{}",
                    comment.id
                ),
            })
        }
        PageDoc::Phase { roadmap, .. } => match &review.target {
            ReviewTarget::Item(ItemRef::Roadmap { .. }) => Some(DocLink {
                label: format!("From roadmap review by {}", review.author),
                href: format!("/projects/{project}/roadmaps/{roadmap}#review-{review_id}"),
            }),
            _ => None,
        },
        PageDoc::Task { .. } => None,
    }
}

/// Returns the quote text stored in the anchor itself, for anchors that no
/// longer resolve anywhere.
fn stored_quote(anchor: &Anchor) -> Option<String> {
    match anchor {
        Anchor::TextQuote { quote, .. } => Some(quote.clone()),
        // The snippet rdm captured at `created_commit` is what the comment
        // was about, whether or not those lines still match today.
        Anchor::LineRange { snippet, .. } => Some(snippet.clone()),
        // A file-quote's text lives in the source repository, not in any
        // page this server renders, so there is nothing to highlight inline.
        Anchor::FileQuote { .. } | Anchor::Unknown { .. } => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change_review(applied_commit: &str) -> Review {
        Review {
            id: "2026-09-26-0900-abcd".to_string(),
            author: "reviewer".to_string(),
            target: ReviewTarget::Change {
                head: "a".repeat(40),
                base: None,
            },
            state: ReviewState::Submitted,
            verdict: None,
            created: chrono::Utc::now(),
            submitted: None,
            created_commit: None,
            implements: None,
            change_branch: None,
            follows: None,
            comments: vec![ReviewComment {
                id: 1,
                doc: None,
                status: rdm_ext_reviews::model::ReviewCommentStatus::Addressed,
                applied_commit: Some(applied_commit.to_string()),
                applied_commit_repo: None,
                anchor: None,
                anchor_state: None,
                intended_path: None,
                document: None,
                body: "Finding.".to_string(),
                reply: None,
            }],
        }
    }

    fn demo_store() -> (tempfile::TempDir, rdm_store_fs::FsStore) {
        let dir = tempfile::tempdir().unwrap();
        let mut store = rdm_store_fs::FsStore::new(dir.path());
        rdm_core::ops::init::init(&mut store).unwrap();
        rdm_core::ops::project::create_project(&mut store, "demo", "Demo").unwrap();
        rdm_kernel::store::Store::commit(&mut store).unwrap();
        (dir, store)
    }

    /// A legacy change-review `applied_commit` that is not commit-shaped
    /// (`HEAD`, core's own example) stays inert and verbatim — never a
    /// broken `rdm:src@HEAD` link, never a character-filtered `EAD`.
    #[test]
    fn legacy_non_commit_applied_commit_stays_inert_and_verbatim() {
        let (_dir, store) = demo_store();
        let review = change_review("HEAD");
        let refs = review.commit_refs();
        let (inert, html) = applied_commit_view(
            crate::test_kinds(),
            &store,
            "demo",
            &refs,
            &review.comments[0],
        )
        .unwrap();
        assert_eq!(inert.as_deref(), Some("HEAD"));
        assert_eq!(html, None);
    }

    /// A commit-shaped `applied_commit` renders as the commit link (here,
    /// with no source configured, the non-navigable span plus its
    /// annotations entry point).
    #[test]
    fn commit_shaped_applied_commit_renders_the_commit_link() {
        let (_dir, store) = demo_store();
        let sha = "0123456789abcdef0123456789abcdef01234567";
        let review = change_review(sha);
        let refs = review.commit_refs();
        let (inert, html) = applied_commit_view(
            crate::test_kinds(),
            &store,
            "demo",
            &refs,
            &review.comments[0],
        )
        .unwrap();
        assert_eq!(inert, None);
        let html = html.expect("a commit link");
        assert!(
            html.contains(&format!("?target=rdm%3Asrc%40{sha}")),
            "{html}"
        );
        assert!(!html.contains("rdm-link-broken"), "{html}");
    }

    /// The link follows the repository the commit was recorded in, not the
    /// review's kind: a source commit on a plan-document review links, and a
    /// plan-repo commit on a change review stays inert.
    #[test]
    fn applied_commit_link_follows_the_recorded_repository() {
        use rdm_ext_reviews::model::CommitRepo;

        let (_dir, store) = demo_store();
        let sha = "0123456789abcdef0123456789abcdef01234567";

        let mut task_review = change_review(sha);
        task_review.target = ReviewTarget::Item(ItemRef::Task {
            slug: "fix-login".to_string(),
        });
        task_review.comments[0].applied_commit_repo = Some(CommitRepo::Source);
        let refs = task_review.commit_refs();
        let (inert, html) = applied_commit_view(
            crate::test_kinds(),
            &store,
            "demo",
            &refs,
            &task_review.comments[0],
        )
        .unwrap();
        assert_eq!(inert, None);
        let html = html.expect("a commit link");
        assert!(
            html.contains(&format!("?target=rdm%3Asrc%40{sha}")),
            "{html}"
        );

        let mut review = change_review(sha);
        review.comments[0].applied_commit_repo = Some(CommitRepo::Plan);
        let refs = review.commit_refs();
        let (inert, html) = applied_commit_view(
            crate::test_kinds(),
            &store,
            "demo",
            &refs,
            &review.comments[0],
        )
        .unwrap();
        assert_eq!(inert.as_deref(), Some(sha));
        assert_eq!(html, None);
    }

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
        let anchor = Anchor::FileQuote {
            path: "src/lib.rs".to_string(),
            quote: "fn x() {}".to_string(),
            occurrence: 1,
            start_line: 1,
            end_line: 1,
        };
        assert_eq!(stored_quote(&anchor), None);
    }

    /// The `Some` baseline the `None` file-quote case above is contrasted
    /// against: a text-quote anchor's quote lives in the anchor itself, so
    /// `stored_quote` returns it verbatim.
    #[test]
    fn stored_quote_returns_the_quote_for_a_text_quote_anchor() {
        let anchor = Anchor::TextQuote {
            quote: "exact text".to_string(),
            prefix: String::new(),
            suffix: String::new(),
        };
        assert_eq!(stored_quote(&anchor), Some("exact text".to_string()));
    }
}
