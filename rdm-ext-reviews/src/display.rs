//! Review rendering: `rdm review show` and `rdm review list` in the
//! terminal and Markdown flavors, built on [`rdm_core::display`]'s
//! document builder.

use crate::anchor::{Resolution, ResolvedComment};
use crate::model::{Anchor, Review};
use rdm_core::ast;
use rdm_core::display::{RenderFlavor, header_cells, meta_bullet};
use rdm_core::document::Document;

/// The human label for a line-range anchor's range — `line 3` or
/// `lines 3-5` — or `None` for any other anchor kind.
///
/// Shared by the CLI's review renderers and rdm-server's Reviews section so
/// a line-anchored comment reads the same everywhere.
///
/// # Examples
///
/// ```
/// use rdm_ext_reviews::display::anchor_line_label;
/// use rdm_ext_reviews::model::Anchor;
///
/// let anchor = Anchor::LineRange {
///     start_line: 3,
///     end_line: 5,
///     snippet: "c\nd\ne".to_string(),
/// };
/// assert_eq!(anchor_line_label(&anchor).as_deref(), Some("lines 3-5"));
/// ```
#[must_use]
pub fn anchor_line_label(anchor: &Anchor) -> Option<String> {
    let Anchor::LineRange {
        start_line,
        end_line,
        ..
    } = anchor
    else {
        return None;
    };
    Some(if start_line == end_line {
        format!("line {start_line}")
    } else {
        format!("lines {start_line}-{end_line}")
    })
}

/// One-word resolution label for a comment's anchor state.
fn resolution_label(resolved: &ResolvedComment) -> &'static str {
    match &resolved.resolution {
        Resolution::Original { drifted: false, .. } | Resolution::Current { .. } => "resolved",
        Resolution::Original { drifted: true, .. } => "drifted",
        Resolution::Unresolved => "unresolved",
    }
}

/// Builds a review detail document: metadata, summary body, and each comment
/// with its anchor quote, resolution state, status, and reply.
///
/// `resolutions` is parallel to `doc.frontmatter.comments` (the caller's
/// single resolution pass, shared with the JSON renderer); a comment without
/// an entry renders as unresolved. `comment_notes` is likewise parallel and
/// carries a per-comment ineligibility explanation (see
/// [`crate::change::change_anchor_ineligibility`]) for a `change/<sha>`
/// review; every non-change caller passes `&[]`.
fn build_review_detail(
    id: &str,
    doc: &Document<Review>,
    resolutions: &[ResolvedComment],
    comment_notes: &[Option<String>],
    source_note: Option<&str>,
    flavor: RenderFlavor,
) -> ast::Document {
    let fm = &doc.frontmatter;
    let mut d = ast::Document::new();
    d.heading(1, &format!("Review {id}"));
    d.push(ast::Block::BlankLine);

    let verdict = fm.verdict.map(|v| v.to_string());
    // Shown only when an anchor was actually lost.
    let anchors_degraded = fm.degraded_anchor_count();
    match flavor {
        RenderFlavor::Markdown => {
            let mut items = vec![
                meta_bullet("Target", &fm.target.label()),
                meta_bullet("State", &fm.state.to_string()),
                meta_bullet("Author", &fm.author),
                meta_bullet("Created", &fm.created.to_string()),
            ];
            if let Some(v) = &verdict {
                items.push(meta_bullet("Verdict", v));
            }
            if let Some(submitted) = &fm.submitted {
                items.push(meta_bullet("Submitted", &submitted.to_string()));
            }
            if let Some(sha) = &fm.created_commit {
                items.push(meta_bullet("Created commit", sha));
            }
            if let rdm_core::model::ReviewTarget::Change {
                base: Some(base), ..
            } = &fm.target
            {
                items.push(meta_bullet("Base", base));
            }
            if let Some(follows) = &fm.follows {
                items.push(meta_bullet("Follows", follows));
            }
            if let Some(branch) = &fm.change_branch {
                items.push(meta_bullet("Branch", branch));
            }
            if let Some(implements) = &fm.implements {
                items.push(meta_bullet(
                    "Implements",
                    &format!("rdm:{}", implements.label()),
                ));
            }
            if anchors_degraded > 0 {
                items.push(meta_bullet(
                    "Anchors degraded",
                    &anchors_degraded.to_string(),
                ));
            }
            d.push(ast::Block::UnorderedList { items });
        }
        RenderFlavor::Terminal => {
            d.paragraph(&format!("Target: {}", fm.target.label()));
            d.paragraph(&format!("State: {}", fm.state));
            d.paragraph(&format!("Author: {}", fm.author));
            d.paragraph(&format!("Created: {}", fm.created));
            if let Some(v) = &verdict {
                d.paragraph(&format!("Verdict: {v}"));
            }
            if let Some(submitted) = &fm.submitted {
                d.paragraph(&format!("Submitted: {submitted}"));
            }
            if let Some(sha) = &fm.created_commit {
                d.paragraph(&format!("Created commit: {sha}"));
            }
            if let rdm_core::model::ReviewTarget::Change {
                base: Some(base), ..
            } = &fm.target
            {
                d.paragraph(&format!("Base: {base}"));
            }
            if let Some(follows) = &fm.follows {
                d.paragraph(&format!("Follows: {follows}"));
            }
            if let Some(branch) = &fm.change_branch {
                d.paragraph(&format!("Branch: {branch}"));
            }
            if let Some(implements) = &fm.implements {
                d.paragraph(&format!("Implements: rdm:{}", implements.label()));
            }
            if anchors_degraded > 0 {
                d.paragraph(&format!("Anchors degraded: {anchors_degraded}"));
            }
        }
    }

    if let Some(note) = source_note {
        d.paragraph(&format!("Note: {note}"));
    }

    if !doc.body.is_empty() {
        d.push(ast::Block::BlankLine);
        d.raw(&doc.body);
    }

    if !fm.comments.is_empty() {
        d.push(ast::Block::BlankLine);
        match flavor {
            RenderFlavor::Markdown => d.heading(2, "Comments"),
            RenderFlavor::Terminal => d.paragraph("Comments:"),
        }
        let unresolved = ResolvedComment {
            resolution: Resolution::Unresolved,
            quote: None,
        };
        for (i, comment) in fm.comments.iter().enumerate() {
            let resolved = resolutions.get(i).unwrap_or(&unresolved);
            let note = comment_notes.get(i).and_then(Option::as_deref);
            d.push(ast::Block::BlankLine);
            let mut head = format!(
                "Comment {} — {} ({})",
                comment.id,
                comment.status,
                resolution_label(resolved)
            );
            if let Some(doc_scope) = &comment.doc {
                head.push_str(&format!(" [doc: phase/{}]", doc_scope.stem));
            }
            if let Some(document) = &comment.document {
                head.push_str(&format!(" [document: {}]", document.label()));
            }
            if let Some(label) = comment.anchor.as_ref().and_then(anchor_line_label) {
                head.push_str(&format!(" [{label}]"));
            }
            match flavor {
                RenderFlavor::Markdown => d.heading(3, &head),
                RenderFlavor::Terminal => d.paragraph(&head),
            }
            // An unresolved line-range anchor still shows the snippet rdm
            // captured, so a reader always sees what the comment was about.
            let quote = resolved.quote.as_ref().or(match &comment.anchor {
                Some(Anchor::LineRange { snippet, .. }) => Some(snippet),
                _ => None,
            });
            if let Some(quote) = quote {
                match flavor {
                    RenderFlavor::Markdown => {
                        d.raw(&format!("> {}", quote.replace('\n', "\n> ")));
                    }
                    RenderFlavor::Terminal => {
                        d.paragraph(&format!("  > {}", quote.replace('\n', "\n  > ")));
                    }
                }
            }
            if !comment.body.is_empty() {
                d.paragraph(&comment.body);
            }
            if let Some(note) = note {
                d.paragraph(&format!("Note: {note}"));
            }
            // No permalink for a comment whose anchor is not (or no longer)
            // eligible at all — a note says why. With no note, the
            // permalink still renders from the anchor alone, independent of
            // resolution state (it needs no reachable checkout).
            if note.is_none()
                && let rdm_core::model::ReviewTarget::Change { head, .. } = &fm.target
                && let Some(link) = comment
                    .anchor
                    .as_ref()
                    .and_then(|a| crate::change::permalink_for(head, a))
            {
                d.paragraph(&format!("Source: {link}"));
            }
            if let Some(sha) = &comment.applied_commit
                && let Some(repo) = comment.effective_applied_commit_repo(&fm.target)
            {
                d.paragraph(&format!("Applied commit: {sha} ({repo} repo)"));
            }
            if let Some(reply) = &comment.reply {
                d.paragraph(&format!("Reply: {reply}"));
            }
        }
    }

    d
}

/// Formats a single review detail view for the terminal.
#[must_use]
pub fn format_review_detail(
    id: &str,
    doc: &Document<Review>,
    resolutions: &[ResolvedComment],
    comment_notes: &[Option<String>],
    source_note: Option<&str>,
) -> String {
    build_review_detail(
        id,
        doc,
        resolutions,
        comment_notes,
        source_note,
        RenderFlavor::Terminal,
    )
    .to_string()
}

/// Formats a single review detail view as Markdown.
#[must_use]
pub fn format_review_detail_md(
    id: &str,
    doc: &Document<Review>,
    resolutions: &[ResolvedComment],
    comment_notes: &[Option<String>],
    source_note: Option<&str>,
) -> String {
    build_review_detail(
        id,
        doc,
        resolutions,
        comment_notes,
        source_note,
        RenderFlavor::Markdown,
    )
    .to_string()
}

/// Builds a review list document (table of id, target, state, verdict,
/// author, and open/total comment counts).
fn build_review_list(
    reviews: &[(String, Document<Review>)],
    flavor: RenderFlavor,
) -> ast::Document {
    let mut d = ast::Document::new();
    if reviews.is_empty() {
        d.paragraph("No reviews found.");
        return d;
    }
    if flavor == RenderFlavor::Markdown {
        d.heading(2, "Reviews");
        d.push(ast::Block::BlankLine);
    }
    let rows = reviews
        .iter()
        .map(|(id, rd)| {
            let fm = &rd.frontmatter;
            let open = fm
                .comments
                .iter()
                .filter(|c| !c.status.is_terminal())
                .count();
            vec![
                vec![ast::Inline::Text(id.clone())],
                vec![ast::Inline::Text(fm.target.label())],
                vec![ast::Inline::Text(fm.state.to_string())],
                vec![ast::Inline::Text(
                    fm.verdict.map(|v| v.to_string()).unwrap_or_default(),
                )],
                vec![ast::Inline::Text(fm.author.clone())],
                vec![ast::Inline::Text(format!(
                    "{open}/{} open",
                    fm.comments.len()
                ))],
            ]
        })
        .collect();
    d.push(ast::Block::Table {
        headers: header_cells(&["Id", "Target", "State", "Verdict", "Author", "Comments"]),
        rows,
        aligns: vec![],
    });
    d
}

/// Formats a list of reviews as a table for the terminal.
#[must_use]
pub fn format_review_list(reviews: &[(String, Document<Review>)]) -> String {
    build_review_list(reviews, RenderFlavor::Terminal).to_string()
}

/// Formats a list of reviews as a Markdown table.
#[must_use]
pub fn format_review_list_md(reviews: &[(String, Document<Review>)]) -> String {
    build_review_list(reviews, RenderFlavor::Markdown).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use rdm_core::item_ref::ItemRef;

    use crate::model::{
        Anchor, CommentDoc, CommentDocKind, Review, ReviewComment, ReviewCommentStatus,
        ReviewState, Verdict,
    };
    use chrono::{TimeZone, Utc};
    use rdm_core::model::ReviewTarget;

    /// A submitted review with two comments: #1 is doc-scoped, addressed
    /// with an applied commit and reply; #2 is open with a multiline quote.
    fn make_review_doc() -> Document<Review> {
        Document {
            frontmatter: Review {
                id: "2026-07-01-1430-a1b2".to_string(),
                author: "ed".to_string(),
                target: ReviewTarget::Item(ItemRef::Roadmap {
                    roadmap: "alpha".to_string(),
                }),
                state: ReviewState::Submitted,
                verdict: Some(Verdict::RequestChanges),
                created: Utc.with_ymd_and_hms(2026, 7, 1, 14, 30, 0).unwrap(),
                submitted: Some(Utc.with_ymd_and_hms(2026, 7, 1, 14, 55, 0).unwrap()),
                created_commit: Some("abc123".to_string()),
                comments: vec![
                    ReviewComment {
                        anchor_state: None,
                        intended_path: None,
                        document: None,
                        id: 1,
                        doc: Some(CommentDoc {
                            kind: CommentDocKind::Phase,
                            stem: "phase-2-ops".to_string(),
                        }),
                        status: ReviewCommentStatus::Addressed,
                        applied_commit: Some("f00dfeed".to_string()),
                        applied_commit_repo: None,
                        anchor: Some(Anchor::TextQuote {
                            quote: "the span".to_string(),
                            prefix: "before ".to_string(),
                            suffix: " after".to_string(),
                        }),
                        body: "Tighten this.".to_string(),
                        reply: Some("Done in f00dfeed.".to_string()),
                    },
                    ReviewComment {
                        anchor_state: None,
                        intended_path: None,
                        document: None,
                        id: 2,
                        doc: None,
                        status: ReviewCommentStatus::Open,
                        applied_commit: None,
                        applied_commit_repo: None,
                        anchor: Some(Anchor::TextQuote {
                            quote: "line one\nline two".to_string(),
                            prefix: String::new(),
                            suffix: String::new(),
                        }),
                        body: "Spans two lines.".to_string(),
                        reply: None,
                    },
                ],
                implements: None,
                change_branch: None,
                follows: None,
            },
            body: "Overall summary.".to_string(),
            unknown: rdm_core::document::UnknownKeys::default(),
        }
    }

    /// Resolutions parallel to [`make_review_doc`]'s comments: #1 resolved
    /// in the original body, #2 drifted.
    fn make_resolutions() -> Vec<ResolvedComment> {
        vec![
            ResolvedComment {
                resolution: Resolution::Original {
                    range: 7..15,
                    drifted: false,
                    current: None,
                },
                quote: Some("the span".to_string()),
            },
            ResolvedComment {
                resolution: Resolution::Original {
                    range: 20..37,
                    drifted: true,
                    current: None,
                },
                quote: Some("line one\nline two".to_string()),
            },
        ]
    }

    #[test]
    fn review_detail_terminal_renders_labels_scope_and_resolution() {
        let doc = make_review_doc();
        let output =
            format_review_detail("2026-07-01-1430-a1b2", &doc, &make_resolutions(), &[], None);
        assert!(output.contains("Target: roadmap/alpha"), "{output}");
        assert!(output.contains("State: submitted"), "{output}");
        assert!(output.contains("Verdict: request-changes"), "{output}");
        assert!(output.contains("Created commit: abc123"), "{output}");
        assert!(output.contains("Overall summary."), "{output}");
        // Comment 1: resolved, doc-scoped, addressed with commit + reply.
        assert!(
            output.contains("Comment 1 — addressed (resolved) [doc: phase/phase-2-ops]"),
            "{output}"
        );
        assert!(output.contains("  > the span"), "{output}");
        assert!(
            output.contains("Applied commit: f00dfeed (plan repo)"),
            "{output}"
        );
        assert!(output.contains("Reply: Done in f00dfeed."), "{output}");
        // Comment 2: drifted, with continuation-indented multiline quote.
        assert!(output.contains("Comment 2 — open (drifted)"), "{output}");
        assert!(output.contains("  > line one\n  > line two"), "{output}");
    }

    fn line_anchored_review_doc() -> Document<Review> {
        let mut doc = make_review_doc();
        doc.frontmatter.comments.truncate(1);
        let c = &mut doc.frontmatter.comments[0];
        c.doc = None;
        c.anchor = Some(Anchor::LineRange {
            start_line: 3,
            end_line: 4,
            snippet: "third line\nfourth line".to_string(),
        });
        doc
    }

    #[test]
    fn review_detail_shows_a_line_range_label_and_its_quote() {
        let doc = line_anchored_review_doc();
        let resolved = [ResolvedComment {
            resolution: Resolution::Original {
                range: 0..22,
                drifted: true,
                current: None,
            },
            quote: Some("third line\nfourth line".to_string()),
        }];
        let output = format_review_detail("id", &doc, &resolved, &[], None);
        assert!(
            output.contains("Comment 1 — addressed (drifted) [lines 3-4]"),
            "{output}"
        );
        assert!(
            output.contains("  > third line\n  > fourth line"),
            "{output}"
        );
        let md = format_review_detail_md("id", &doc, &resolved, &[], None);
        assert!(md.contains("[lines 3-4]"), "{md}");
        assert!(md.contains("> third line\n> fourth line"), "{md}");
    }

    #[test]
    fn review_detail_shows_the_stored_snippet_for_an_unresolved_line_range() {
        let doc = line_anchored_review_doc();
        let output = format_review_detail("id", &doc, &[], &[], None);
        assert!(
            output.contains("Comment 1 — addressed (unresolved) [lines 3-4]"),
            "{output}"
        );
        assert!(
            output.contains("  > third line\n  > fourth line"),
            "{output}"
        );
    }

    #[test]
    fn review_detail_unresolved_label_when_resolution_missing() {
        let doc = make_review_doc();
        // No resolutions supplied at all: every comment renders unresolved.
        let output = format_review_detail("id", &doc, &[], &[], None);
        assert!(
            output.contains("Comment 1 — addressed (unresolved)"),
            "{output}"
        );
        assert!(output.contains("Comment 2 — open (unresolved)"), "{output}");
    }

    #[test]
    fn review_detail_md_renders_bullets_headings_and_blockquote() {
        let doc = make_review_doc();
        let output =
            format_review_detail_md("2026-07-01-1430-a1b2", &doc, &make_resolutions(), &[], None);
        assert!(output.contains("# Review 2026-07-01-1430-a1b2"), "{output}");
        assert!(output.contains("**Target:** roadmap/alpha"), "{output}");
        assert!(output.contains("**Verdict:** request-changes"), "{output}");
        assert!(
            output.contains("### Comment 1 — addressed (resolved) [doc: phase/phase-2-ops]"),
            "{output}"
        );
        // Multiline quotes keep the blockquote marker on every line.
        assert!(output.contains("> line one\n> line two"), "{output}");
        assert!(
            output.contains("Applied commit: f00dfeed (plan repo)"),
            "{output}"
        );
        assert!(output.contains("Reply: Done in f00dfeed."), "{output}");
    }

    /// A submitted review whose target is a [`ReviewTarget::Change`]: it
    /// carries a `base`, a `change_branch` and an `implements` plan, plus a
    /// single file-quote-anchored comment. This is the shape that drives the
    /// `Base:`/`Branch:`/`Implements:` metadata lines and the per-comment
    /// `Source:` permalink, none of which any other fixture here exercises.
    fn make_change_review_doc() -> Document<Review> {
        Document {
            frontmatter: Review {
                id: "2026-09-01-0900-c0de".to_string(),
                author: "ed".to_string(),
                target: ReviewTarget::Change {
                    head: "a".repeat(40),
                    base: Some("b".repeat(40)),
                },
                state: ReviewState::Submitted,
                verdict: Some(Verdict::Comment),
                created: Utc.with_ymd_and_hms(2026, 9, 1, 9, 0, 0).unwrap(),
                submitted: Some(Utc.with_ymd_and_hms(2026, 9, 1, 9, 30, 0).unwrap()),
                created_commit: None,
                comments: vec![ReviewComment {
                    anchor_state: None,
                    intended_path: None,
                    document: None,
                    id: 1,
                    doc: None,
                    status: ReviewCommentStatus::Open,
                    applied_commit: None,
                    applied_commit_repo: None,
                    anchor: Some(Anchor::FileQuote {
                        path: "src/lib.rs".to_string(),
                        quote: "fn two_renamed() {}".to_string(),
                        occurrence: 1,
                        start_line: 2,
                        end_line: 3,
                    }),
                    body: "Name reads oddly.".to_string(),
                    reply: None,
                }],
                implements: Some(ItemRef::Plan {
                    slug: "rename-fns".to_string(),
                }),
                change_branch: Some("topic".to_string()),
                follows: None,
            },
            body: "Change summary.".to_string(),
            unknown: rdm_core::document::UnknownKeys::default(),
        }
    }

    fn make_change_resolutions() -> Vec<ResolvedComment> {
        vec![ResolvedComment {
            resolution: Resolution::Original {
                range: 0..19,
                drifted: false,
                current: None,
            },
            quote: Some("fn two_renamed() {}".to_string()),
        }]
    }

    #[test]
    fn review_detail_terminal_renders_change_metadata_and_source_permalink() {
        let doc = make_change_review_doc();
        let output = format_review_detail(
            "2026-09-01-0900-c0de",
            &doc,
            &make_change_resolutions(),
            &[],
            None,
        );
        let head = "a".repeat(40);
        assert!(
            output.contains(&format!("Base: {}", "b".repeat(40))),
            "{output}"
        );
        assert!(output.contains("Branch: topic"), "{output}");
        assert!(
            output.contains("Implements: rdm:plan/rename-fns"),
            "{output}"
        );
        // The permalink pins the quoted span to the reviewed head, with the
        // inclusive line range the anchor recorded.
        assert!(
            output.contains(&format!("Source: rdm:src/src/lib.rs@{head}#L2-L3")),
            "{output}"
        );
    }

    #[test]
    fn review_detail_renders_follows_after_base_only_on_a_follow_up() {
        let mut doc = make_change_review_doc();
        for output in [
            format_review_detail("id", &doc, &make_change_resolutions(), &[], None),
            format_review_detail_md("id", &doc, &make_change_resolutions(), &[], None),
        ] {
            assert!(!output.contains("Follows"), "{output}");
        }

        doc.frontmatter.follows = Some("2026-08-31-1700-f00d".to_string());
        let terminal = format_review_detail("id", &doc, &make_change_resolutions(), &[], None);
        assert!(
            terminal.contains(&format!(
                "Base: {}\nFollows: 2026-08-31-1700-f00d\nBranch: topic",
                "b".repeat(40)
            )),
            "{terminal}"
        );
        let markdown = format_review_detail_md("id", &doc, &make_change_resolutions(), &[], None);
        let base = markdown.find("**Base:**").expect("base bullet");
        let follows = markdown
            .find("**Follows:** 2026-08-31-1700-f00d")
            .expect("follows bullet");
        let branch = markdown.find("**Branch:**").expect("branch bullet");
        assert!(base < follows && follows < branch, "{markdown}");
    }

    /// [`make_change_review_doc`] plus a comment about the reviewed phase's
    /// document (#2) and one whose anchor was lost (#3).
    fn make_document_review_doc() -> Document<Review> {
        let mut doc = make_change_review_doc();
        let mut about_document = doc.frontmatter.comments[0].clone();
        about_document.id = 2;
        about_document.anchor = None;
        about_document.anchor_state = Some(rdm_core::model::AnchorState::WholeDocument);
        about_document.document = Some(ItemRef::Phase {
            roadmap: "alpha".to_string(),
            stem: "phase-2-ops".to_string(),
        });
        let mut degraded = about_document.clone();
        degraded.id = 3;
        degraded.anchor_state = Some(rdm_core::model::AnchorState::PathMissing);
        degraded.document = None;
        doc.frontmatter.comments.push(about_document);
        doc.frontmatter.comments.push(degraded);
        doc
    }

    #[test]
    fn review_detail_terminal_renders_the_document_tag_and_degraded_count() {
        let doc = make_document_review_doc();
        let output = format_review_detail("id", &doc, &[], &[], None);
        assert!(output.contains("Anchors degraded: 1"), "{output}");
        assert!(
            output.contains("Comment 2 — open (unresolved) [document: phase/alpha/phase-2-ops]"),
            "{output}"
        );
    }

    #[test]
    fn review_detail_md_renders_the_document_tag_and_degraded_count() {
        let doc = make_document_review_doc();
        let output = format_review_detail_md("id", &doc, &[], &[], None);
        assert!(output.contains("**Anchors degraded:** 1"), "{output}");
        assert!(
            output.contains("[document: phase/alpha/phase-2-ops]"),
            "{output}"
        );
    }

    #[test]
    fn review_detail_omits_the_degraded_count_when_no_anchor_was_lost() {
        let doc = make_change_review_doc();
        for output in [
            format_review_detail("id", &doc, &make_change_resolutions(), &[], None),
            format_review_detail_md("id", &doc, &make_change_resolutions(), &[], None),
        ] {
            assert!(!output.contains("Anchors degraded"), "{output}");
            assert!(!output.contains("[document:"), "{output}");
        }
    }

    #[test]
    fn review_detail_md_renders_change_metadata_and_source_permalink() {
        let doc = make_change_review_doc();
        let output = format_review_detail_md(
            "2026-09-01-0900-c0de",
            &doc,
            &make_change_resolutions(),
            &[],
            None,
        );
        let head = "a".repeat(40);
        assert!(
            output.contains(&format!("**Base:** {}", "b".repeat(40))),
            "{output}"
        );
        assert!(output.contains("**Branch:** topic"), "{output}");
        assert!(
            output.contains("**Implements:** rdm:plan/rename-fns"),
            "{output}"
        );
        assert!(
            output.contains(&format!("Source: rdm:src/src/lib.rs@{head}#L2-L3")),
            "{output}"
        );
    }

    /// A comment with an ineligibility note (a stored anchor naming a
    /// directory or submodule) prints the note and no `Source:` permalink,
    /// in both renderers.
    #[test]
    fn review_detail_prints_a_note_and_suppresses_the_permalink_when_present() {
        let doc = make_change_review_doc();
        let notes = vec![Some("'src/lib.rs' is a directory, not a file".to_string())];
        for output in [
            format_review_detail(
                "2026-09-01-0900-c0de",
                &doc,
                &make_change_resolutions(),
                &notes,
                None,
            ),
            format_review_detail_md(
                "2026-09-01-0900-c0de",
                &doc,
                &make_change_resolutions(),
                &notes,
                None,
            ),
        ] {
            assert!(
                output.contains("Note: 'src/lib.rs' is a directory, not a file"),
                "{output}"
            );
            assert!(!output.contains("Source:"), "{output}");
        }
    }

    #[test]
    fn review_list_renders_row_fields_and_open_counts() {
        let reviews = vec![("2026-07-01-1430-a1b2".to_string(), make_review_doc())];
        for output in [
            format_review_list(&reviews),
            format_review_list_md(&reviews),
        ] {
            assert!(output.contains("Id"), "{output}");
            assert!(output.contains("Target"), "{output}");
            assert!(output.contains("2026-07-01-1430-a1b2"), "{output}");
            assert!(output.contains("roadmap/alpha"), "{output}");
            assert!(output.contains("submitted"), "{output}");
            assert!(output.contains("request-changes"), "{output}");
            assert!(output.contains("ed"), "{output}");
            // One of the two comments is still open.
            assert!(output.contains("1/2 open"), "{output}");
        }
        assert!(format_review_list_md(&reviews).contains("## Reviews"));
    }

    #[test]
    fn review_list_empty_message() {
        assert_eq!(format_review_list(&[]), "No reviews found.\n");
        assert_eq!(format_review_list_md(&[]), "No reviews found.\n");
    }
}
