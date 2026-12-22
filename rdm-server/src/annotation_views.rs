//! Shapes the code-location annotations `link.annotations` answers into
//! what the annotations page renders, and owns the one presentation of a
//! review comment's degradation ([`degradation`]) that the page and every
//! detail page's Reviews section share.
//!
//! Pure shaping: nothing here reads the source repository. The annotations
//! come from the links extension; this module only reads the annotating
//! documents (`doc.get`, `review.show`) to label them, and renders each
//! annotation's pinned location exactly as a body link to it renders.

use std::collections::HashMap;

use rdm_core::kind_links::TargetReason;
use rdm_core::model::AnchorState;
use rdm_host::ExtensionError;
use rdm_html::markdown::BodyLink;
use rdm_kernel::link::Link;
use serde_json::{Value, json};

use crate::host::Session;
use crate::templates::ReferencedByEntry;

/// How a comment's degraded (or deliberately absent) anchor is shown: a
/// label and the CSS class that styles it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DegradationView {
    /// Human-readable label, e.g. "Whole document" or "Anchor lost:
    /// outside-hunk — meant src/lib.rs".
    pub label: String,
    /// CSS class: `anchor-whole-document` (neutral), `anchor-degraded`
    /// (warning) or `anchor-not-recorded` (muted).
    pub class: &'static str,
}

/// The one presentation of a review comment's [`TargetReason`], shared by
/// the annotations page and the Reviews section.
///
/// | reason | label | class |
/// |---|---|---|
/// | `Stored(whole-document)` | "Whole document", or "Whole file {path}" with an intended path | `anchor-whole-document` |
/// | `Stored(other)` | "Anchor lost: {state}", plus " — meant {path}" with an intended path | `anchor-degraded` |
/// | `Ineligible(note)` | "Anchor ineligible: {note}" | `anchor-degraded` |
/// | `NotRecorded` | "Anchor not recorded" | `anchor-not-recorded` |
/// | `None` (intact) | no badge | — |
///
/// A deliberate whole-document comment and a lost anchor therefore never
/// look alike.
///
/// # Examples
///
/// ```
/// use rdm_core::kind_links::TargetReason;
/// use rdm_core::model::AnchorState;
/// use rdm_server::annotation_views::degradation;
///
/// let lost = degradation(Some(&TargetReason::Stored(AnchorState::OutsideHunk)), None).unwrap();
/// assert_eq!(lost.class, "anchor-degraded");
/// let whole = degradation(Some(&TargetReason::Stored(AnchorState::WholeDocument)), None).unwrap();
/// assert_eq!(whole.label, "Whole document");
/// assert!(degradation(None, None).is_none());
/// ```
#[must_use]
pub fn degradation(
    reason: Option<&TargetReason>,
    intended_path: Option<&str>,
) -> Option<DegradationView> {
    let view = match reason? {
        TargetReason::Stored(state) if !state.is_degradation() => DegradationView {
            label: match intended_path {
                Some(path) => format!("Whole file {path}"),
                None => "Whole document".to_string(),
            },
            class: "anchor-whole-document",
        },
        TargetReason::Stored(state) => DegradationView {
            label: match intended_path {
                Some(path) => format!("Anchor lost: {} — meant {path}", state.as_str()),
                None => format!("Anchor lost: {}", state.as_str()),
            },
            class: "anchor-degraded",
        },
        TargetReason::Ineligible(note) => DegradationView {
            label: format!("Anchor ineligible: {note}"),
            class: "anchor-degraded",
        },
        TargetReason::NotRecorded => DegradationView {
            label: "Anchor not recorded".to_string(),
            class: "anchor-not-recorded",
        },
    };
    Some(view)
}

/// [`degradation`] of a comment target's JSON `reason` (a stored anchor
/// state, `not-recorded` or `ineligible`) and `reason_note`.
///
/// # Examples
///
/// ```
/// use rdm_server::annotation_views::degradation_of;
///
/// let lost = degradation_of(Some("outside-hunk"), None, Some("src/lib.rs")).unwrap();
/// assert_eq!(lost.label, "Anchor lost: outside-hunk — meant src/lib.rs");
/// let ineligible = degradation_of(Some("ineligible"), Some("a directory"), None).unwrap();
/// assert_eq!(ineligible.label, "Anchor ineligible: a directory");
/// assert!(degradation_of(None, None, None).is_none());
/// ```
#[must_use]
pub fn degradation_of(
    reason: Option<&str>,
    reason_note: Option<&str>,
    intended_path: Option<&str>,
) -> Option<DegradationView> {
    let reason = match reason? {
        "not-recorded" => TargetReason::NotRecorded,
        "ineligible" => TargetReason::Ineligible(reason_note.unwrap_or_default().to_string()),
        state => TargetReason::Stored(
            serde_json::from_value::<AnchorState>(Value::String(state.to_string()))
                .unwrap_or_else(|_| AnchorState::Unknown(state.to_string())),
        ),
    };
    degradation(Some(&reason), intended_path)
}

/// One annotation prepared for the annotations page.
#[derive(Debug, Clone)]
pub struct AnnotationView {
    /// The annotated location, rendered as a body link to it renders: a
    /// live `rdm-link-code` permalink to the forge, or the non-navigable
    /// span, wrapped in an element whose `title` is the full `rdm:` link.
    pub permalink_html: String,
    /// The annotating document, or `None` when it no longer reads.
    pub annotator: Option<ReferencedByEntry>,
    /// Where in that document: "linked in body", "[head]", "comment 2", …
    pub provenance: String,
    /// `range`, `file` or `commit`.
    pub level: String,
    /// The comment's degradation badge, when its target is not an intact
    /// anchor.
    pub degradation: Option<DegradationView>,
    /// `true` when the links extension chose the comment's rung fail-open.
    pub unverified: bool,
}

/// Shapes `annotations` (`link.annotations`' entries) into one
/// [`AnnotationView`] each, in their order.
///
/// # Errors
///
/// A failing read of an annotating document.
pub fn annotation_page(
    session: &mut Session,
    project: &str,
    annotations: &[Value],
) -> Result<Vec<AnnotationView>, ExtensionError> {
    let kinds = session.kinds();
    let mut reviews: HashMap<String, Option<Value>> = HashMap::new();
    let mut out = Vec::with_capacity(annotations.len());
    for annotation in annotations {
        let permalink = annotation["link"]
            .as_str()
            .and_then(|uri| rdm_kernel::link::parse_in(kinds, uri).ok())
            .map(|link| permalink_html(project, &link, annotation["web_url"].as_str()))
            .unwrap_or_default();
        let annotator = match annotation["document"].as_str() {
            Some(label) => crate::link_render::doc_ref_view(session, project, label)?,
            None => None,
        };
        let intended_path = intended_path(session, project, annotation, &mut reviews)?;
        out.push(AnnotationView {
            permalink_html: permalink,
            annotator,
            provenance: provenance(annotation),
            level: annotation["level"].as_str().unwrap_or_default().to_string(),
            degradation: degradation_of(
                annotation["reason"].as_str(),
                annotation["reason_note"].as_str(),
                intended_path.as_deref(),
            ),
            unverified: annotation["unverified"] == Value::Bool(true),
        });
    }
    Ok(out)
}

/// Renders code or commit link `link`, whose resolved permalink is
/// `web_url`, exactly as a body link to it renders — permalink or span,
/// plus its annotations anchor — inside a wrapper titled with the link.
#[must_use]
pub fn permalink_html(project: &str, link: &Link, web_url: Option<&str>) -> String {
    let inline = inline_link_html(
        project,
        &escape_markdown(&short_display(link)),
        link,
        web_url,
    );
    let mut title = String::new();
    for c in link.to_string().chars() {
        match c {
            '&' => title.push_str("&amp;"),
            '"' => title.push_str("&quot;"),
            '<' => title.push_str("&lt;"),
            '>' => title.push_str("&gt;"),
            c => title.push(c),
        }
    }
    format!("<span class=\"annotation-permalink\" title=\"{title}\">{inline}</span>")
}

/// Renders a one-link markdown snippet `[{text_markdown}](<{link}>)` and
/// returns its inline HTML (no paragraph wrapper): exactly what a body link
/// to code or commit link `link`, resolved to permalink `web_url`, renders
/// as.
#[must_use]
pub fn inline_link_html(
    project: &str,
    text_markdown: &str,
    link: &Link,
    web_url: Option<&str>,
) -> String {
    let markdown = format!("[{text_markdown}](<{link}>)");
    let links = [BodyLink {
        range: 0..markdown.len(),
        uri: link.to_string(),
        resolved: Value::Null,
        action: rdm_html::links::code_action(
            project,
            link,
            web_url,
            &crate::link_render::detail_pages(),
        ),
    }];
    strip_paragraph(&rdm_html::markdown::render_markdown_with_links(
        &markdown, &links,
    ))
}

/// `html` without the paragraph wrapping a one-line render.
#[must_use]
pub fn strip_paragraph(html: &str) -> String {
    html.trim_end()
        .strip_prefix("<p>")
        .and_then(|h| h.strip_suffix("</p>"))
        .unwrap_or(html)
        .to_string()
}

/// The short display text of an annotated location:
/// `{path}@{rev7}#L{a}[-L{b}]`, `{path}@{rev7}`, `{path}`, or
/// `commit {rev7}`.
fn short_display(link: &Link) -> String {
    let short = |rev: &str| rev.chars().take(7).collect::<String>();
    match link {
        Link::Code { path, rev, lines } => {
            let mut out = path.clone();
            if let Some(rev) = rev {
                out.push('@');
                out.push_str(&short(rev));
            }
            if let Some((start, end)) = lines {
                out.push_str(&format!("#L{start}"));
                if let Some(end) = end {
                    out.push_str(&format!("-L{end}"));
                }
            }
            out
        }
        Link::Commit { rev } => format!("commit {}", short(rev)),
        Link::Doc(_) | Link::Part { .. } => link.doc_label().unwrap_or_default(),
    }
}

/// Backslash-escapes every ASCII punctuation character, so link text is
/// taken literally by the markdown parser.
fn escape_markdown(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if c.is_ascii_punctuation() {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// Where in its document an annotation (`link.annotations`' entry) was
/// found.
fn provenance(annotation: &Value) -> String {
    match annotation["found_in"].as_str() {
        Some("body") => "linked in body".to_string(),
        Some("field") => format!("[{}]", annotation["field"].as_str().unwrap_or_default()),
        _ => match review_comment(annotation) {
            Some((_, n)) => format!("comment {n}"),
            None => "anchor".to_string(),
        },
    }
}

/// The review and comment number of the review comment `annotation`
/// (`link.annotations`' entry) was found in, when it was found in one.
fn review_comment(annotation: &Value) -> Option<(String, u32)> {
    let (doc, part) = crate::link_render::referring(annotation["document"].as_str()?)?;
    (doc.kind() == "review").then(|| Some((doc.id().to_string(), part?)))?
}

/// The stored `intended_path` of the review comment `annotation` names,
/// when it is one and it has one, read through `review.show` (each review
/// once, in `reviews`).
fn intended_path(
    session: &mut Session,
    project: &str,
    annotation: &Value,
    reviews: &mut HashMap<String, Option<Value>>,
) -> Result<Option<String>, ExtensionError> {
    let Some((id, n)) = review_comment(annotation) else {
        return Ok(None);
    };
    let id = id.as_str();
    if !reviews.contains_key(id) {
        let review = match session.call(
            "review.show",
            json!({ "project": project, "review_id": id, "no_body": true }),
        ) {
            Ok(outcome) => Some(outcome.output),
            Err(err) if err.class == rdm_host::ErrorClass::NotFound => None,
            Err(err) => return Err(err),
        };
        reviews.insert(id.to_string(), review);
    }
    Ok(reviews[id].as_ref().and_then(|review| {
        review["comments"]
            .as_array()?
            .iter()
            .find(|comment| comment["id"].as_u64() == Some(u64::from(n)))?["intended_path"]
            .as_str()
            .map(str::to_string)
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rdm_core::item_ref::ItemRef;
    use rdm_core::model::{AnchorState, ReviewTarget};
    use rdm_ext_plans::model::{Plan, PlanStatus};
    use rdm_ext_reviews::model::{
        Anchor, Review, ReviewComment, ReviewCommentStatus, ReviewState, Verdict,
    };
    use rdm_extkit::test_support::seed::{SeedTask, seed_task};
    use rdm_store_fs::FsStore;

    const HEAD: &str = "1111111111111111111111111111111111111111";

    #[test]
    fn degradation_distinguishes_every_reason() {
        use AnchorState as S;
        type Case<'a> = (
            Option<TargetReason>,
            Option<&'a str>,
            Option<(&'a str, &'a str)>,
        );
        let cases: Vec<Case> = vec![
            (None, None, None),
            (
                Some(TargetReason::Stored(S::WholeDocument)),
                None,
                Some(("Whole document", "anchor-whole-document")),
            ),
            (
                Some(TargetReason::Stored(S::WholeDocument)),
                Some("src/lib.rs"),
                Some(("Whole file src/lib.rs", "anchor-whole-document")),
            ),
            (
                Some(TargetReason::Stored(S::OutsideHunk)),
                None,
                Some(("Anchor lost: outside-hunk", "anchor-degraded")),
            ),
            (
                Some(TargetReason::Stored(S::PathMissing)),
                Some("src/gone.rs"),
                Some((
                    "Anchor lost: path-missing — meant src/gone.rs",
                    "anchor-degraded",
                )),
            ),
            (
                Some(TargetReason::Stored(S::Unknown("future-state".to_string()))),
                None,
                Some(("Anchor lost: future-state", "anchor-degraded")),
            ),
            (
                Some(TargetReason::Ineligible("src is a directory".to_string())),
                None,
                Some(("Anchor ineligible: src is a directory", "anchor-degraded")),
            ),
            (
                Some(TargetReason::NotRecorded),
                None,
                Some(("Anchor not recorded", "anchor-not-recorded")),
            ),
        ];
        for (reason, path, expected) in cases {
            let got = degradation(reason.as_ref(), path);
            assert_eq!(
                got.as_ref().map(|v| (v.label.as_str(), v.class)),
                expected,
                "{reason:?} / {path:?}"
            );
        }
    }

    fn comment(id: u32, anchor: Option<Anchor>, state: Option<AnchorState>) -> ReviewComment {
        ReviewComment {
            id,
            doc: None,
            status: ReviewCommentStatus::Open,
            applied_commit: None,
            applied_commit_repo: None,
            anchor,
            anchor_state: state,
            intended_path: None,
            document: None,
            body: "finding".to_string(),
            reply: None,
        }
    }

    /// The permalink AC at the view layer: with a forge `source.repo`, every
    /// entry the contract returns renders a live href to that forge at its
    /// pinned revision — with a `#L` fragment for a range, none for a file.
    #[test]
    fn every_annotation_links_out_to_the_forge_at_its_pinned_revision() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = FsStore::new(dir.path());
        rdm_core::ops::init::init(&mut store).unwrap();
        rdm_core::ops::project::create_project(&mut store, "demo", "Demo").unwrap();
        let project = rdm_core::document::Document {
            frontmatter: rdm_core::model::Project {
                name: "demo".to_string(),
                title: "Demo".to_string(),
                source: Some(rdm_core::model::Source {
                    repo: "https://github.com/acme/demo".to_string(),
                    default_branch: None,
                }),
            },
            body: String::new(),
            unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
        };
        rdm_kernel::store::Store::write(
            &mut store,
            &rdm_kernel::store::RelPath::new("projects/demo/project.md").unwrap(),
            project.render().unwrap(),
        )
        .unwrap();
        seed_task(
            &mut store,
            SeedTask {
                project: "demo",
                slug: "linker",
                title: "Linker",
                priority: rdm_core::model::Priority::Medium,
                body: Some(&format!("See [l](rdm:src/src/lib.rs@{HEAD}#L2).")),
                ..Default::default()
            },
        )
        .unwrap();
        let today = chrono::Utc::now().date_naive();
        rdm_ext_plans::io::write_plan(
            &mut store,
            "demo",
            "p",
            &rdm_core::document::Document {
                frontmatter: Plan {
                    project: "demo".to_string(),
                    plan: "p".to_string(),
                    title: "P".to_string(),
                    implements: ItemRef::Task {
                        slug: "linker".to_string(),
                    },
                    supersedes: None,
                    status: PlanStatus::Approved,
                    created: today,
                    updated: today,
                },
                body: String::new(),
                unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
            },
        )
        .unwrap();
        let mut file_comment = comment(2, None, Some(AnchorState::OutsideHunk));
        file_comment.intended_path = Some("src/lib.rs".to_string());
        rdm_ext_reviews::io::write_review(
            &mut store,
            "demo",
            "r1",
            &rdm_core::document::Document {
                frontmatter: Review {
                    id: "r1".to_string(),
                    author: "reviewer".to_string(),
                    target: ReviewTarget::Change {
                        head: HEAD.to_string(),
                        base: None,
                    },
                    state: ReviewState::Submitted,
                    verdict: Some(Verdict::Comment),
                    created: chrono::Utc::now(),
                    submitted: Some(chrono::Utc::now()),
                    created_commit: None,
                    implements: Some(ItemRef::Plan {
                        slug: "p".to_string(),
                    }),
                    change_branch: None,
                    follows: None,
                    comments: vec![
                        comment(
                            1,
                            Some(Anchor::FileQuote {
                                path: "src/lib.rs".to_string(),
                                quote: "fn two() {}".to_string(),
                                occurrence: 1,
                                start_line: 2,
                                end_line: 2,
                            }),
                            None,
                        ),
                        file_comment,
                    ],
                },
                body: String::new(),
                unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
            },
        )
        .unwrap();
        rdm_kernel::store::Store::commit(&mut store).unwrap();

        // What `link.annotations` answers for `rdm:src/src/lib.rs` over a
        // source whose HEAD is `HEAD`: the task's body link, comment 1's
        // file-quote anchor, and comment 2's file-level fallback.
        let blob = format!("https://github.com/acme/demo/blob/{HEAD}/src/lib.rs");
        let annotations = vec![
            serde_json::json!({
                "kind": "task", "task": "linker", "document": "task/linker",
                "found_in": "body", "link": format!("rdm:src/src/lib.rs@{HEAD}#L2"),
                "level": "range", "web_url": format!("{blob}#L2"),
            }),
            serde_json::json!({
                "kind": "review", "id": "r1", "comment": 1, "document": "review/r1#comment-1",
                "found_in": "anchor", "link": format!("rdm:src/src/lib.rs@{HEAD}#L2"),
                "level": "range", "web_url": format!("{blob}#L2"),
            }),
            serde_json::json!({
                "kind": "review", "id": "r1", "comment": 2, "document": "review/r1#comment-2",
                "found_in": "anchor", "link": format!("rdm:src/src/lib.rs@{HEAD}"),
                "level": "file", "reason": "outside-hunk", "web_url": blob,
            }),
        ];

        let views = annotation_page(
            &mut crate::test_session_at(dir.path()),
            "demo",
            &annotations,
        )
        .unwrap();
        for (annotation, view) in annotations.iter().zip(&views) {
            let link = annotation["link"].as_str().unwrap();
            let expected_href =
                match &rdm_kernel::link::parse_in(crate::test_kinds(), link).unwrap() {
                    Link::Code {
                        lines: Some((a, None)),
                        ..
                    } => format!("{blob}#L{a}"),
                    Link::Code {
                        lines: Some((a, Some(b))),
                        ..
                    } => format!("{blob}#L{a}-L{b}"),
                    _ => blob.clone(),
                };
            assert!(
                view.permalink_html.contains(&format!(
                    r#"class="rdm-link-code" target="_blank" rel="noopener" href="{expected_href}""#
                )),
                "{}: {}",
                link,
                view.permalink_html
            );
            assert!(
                view.permalink_html.contains(&format!(r#"title="{link}""#)),
                "{}",
                view.permalink_html
            );
        }
        // The file-level entry is comment 2, degraded with its reason.
        let file = views.iter().find(|v| v.level == "file").unwrap();
        assert_eq!(file.provenance, "comment 2");
        assert_eq!(
            file.degradation.as_ref().map(|d| d.class),
            Some("anchor-degraded")
        );
        // The review's annotator links to the implemented task's page.
        assert_eq!(
            file.annotator.as_ref().unwrap().href,
            "/projects/demo/tasks/linker#comment-r1-c2"
        );
        let body = views
            .iter()
            .find(|v| v.provenance == "linked in body")
            .unwrap();
        assert_eq!(body.annotator.as_ref().unwrap().kind_label, "Task");
        assert!(body.degradation.is_none());
    }
}
