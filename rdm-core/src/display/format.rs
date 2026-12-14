/// Terminal and Markdown formatting helpers every kind's renderer shares,
/// and the link views.
///
/// Pure functions — no I/O. Each view has a single `build_<view>` builder that
/// constructs an [`ast::Document`], parameterized by a [`RenderFlavor`]; the
/// public `format_<view>` / `format_<view>_md` entry points are thin wrappers
/// that pick the flavor and render to a string.
use crate::ast;
use crate::document::Document;
use crate::model::Plan;

/// Which output dialect a builder renders.
///
/// The two flavors differ in metadata style (combined paragraphs vs.
/// `- **bold:**` bullets), section headers (absent vs. `## Section`), table
/// alignment (plain vs. right-aligned `#` column), and the roadmap-list
/// progress wording.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenderFlavor {
    /// Human-readable terminal output.
    Terminal,
    /// Markdown output.
    Markdown,
}

/// Builds a `- **Label:** value` bullet item for a Markdown metadata list.
///
/// Shared with renderers outside `rdm-core` so their metadata lists read
/// exactly like core's.
#[must_use]
pub fn meta_bullet(label: &str, value: &str) -> Vec<ast::Inline> {
    vec![
        ast::Inline::bold(&format!("{label}:")),
        ast::Inline::text(&format!(" {value}")),
    ]
}

/// Builds header cells from plain-text column labels.
///
/// Shared with renderers outside `rdm-core` so their tables read exactly like
/// core's.
#[must_use]
pub fn header_cells(labels: &[&str]) -> Vec<Vec<ast::Inline>> {
    labels.iter().map(|h| vec![ast::Inline::text(h)]).collect()
}

/// Right-align the first (`#`) column in Markdown; plain in the terminal.
///
/// Shared with renderers outside `rdm-core` so their ranked tables align
/// exactly like core's.
///
/// # Examples
///
/// ```
/// use rdm_core::ast::Alignment;
/// use rdm_core::display::{RenderFlavor, first_col_right};
///
/// assert_eq!(first_col_right(RenderFlavor::Markdown), vec![Alignment::Right]);
/// assert!(first_col_right(RenderFlavor::Terminal).is_empty());
/// ```
#[must_use]
pub fn first_col_right(flavor: RenderFlavor) -> Vec<ast::Alignment> {
    match flavor {
        RenderFlavor::Markdown => vec![ast::Alignment::Right],
        RenderFlavor::Terminal => vec![],
    }
}

/// Renders a recorded gate override as the single line both the phase and task
/// detail views show: `<reason> (by <actor>, <date>)`.
///
/// Kept as one function so the two views (and the markdown/terminal flavors of
/// each) can never drift into describing an audited bypass differently.
/// Public because the task detail view lives in the tasks extension
/// (`rdm_ext_tasks::display`).
#[must_use]
pub fn gate_override_label(o: &crate::model::GateOverride) -> String {
    format!("{} (by {}, {})", o.reason, o.actor, o.at)
}

/// Renders a `Plans:` metadata value — `slug (status)`, comma-joined — or
/// `None` when nothing implements the item, so the line is omitted entirely
/// rather than rendered empty.
///
/// Shared by the phase detail view here and the task detail view in the
/// tasks extension (`rdm_ext_tasks::display`).
#[must_use]
pub fn plans_label(plans: &[(String, Document<Plan>)]) -> Option<String> {
    if plans.is_empty() {
        return None;
    }
    Some(
        plans
            .iter()
            .map(|(slug, d)| format!("{slug} ({})", d.frontmatter.status))
            .collect::<Vec<_>>()
            .join(", "),
    )
}

/// Returns whether `tags` holds at least one tag.
///
/// Used to decide whether a list view gains a `Tags` column at all: the column
/// is omitted entirely when no listed item is tagged, so untagged plan repos
/// keep their existing output shape. Shared with the task list view in the
/// tasks extension (`rdm_ext_tasks::display`).
#[must_use]
pub fn has_tags(tags: &Option<Vec<String>>) -> bool {
    tags.as_ref().is_some_and(|t| !t.is_empty())
}

/// Renders a tag list as a comma-space joined cell (`bug, ui`); absent or
/// empty tags render as the empty string. Shared with the task list view in
/// the tasks extension (`rdm_ext_tasks::display`).
#[must_use]
pub fn join_tags(tags: Option<&[String]>) -> String {
    tags.map(|t| t.join(", ")).unwrap_or_default()
}

/// Splits `body` into its lines, as 1-based-in-order byte ranges.
///
/// Numbering matches [`str::lines`]: lines end at `\n` or `\r\n`, the
/// terminator is excluded from each range, and a trailing terminator does
/// not open an extra empty line (so `"a\n"` has one line and `""` has
/// none). Element `i` of the result is line `i + 1`.
///
/// This is the single line model behind line-range anchors: capture and
/// resolution (`rdm_ext_reviews::anchor`) and the numbered body rendering
/// ([`render_numbered_body`], behind every `show --numbered`) all call it,
/// so "line N" means the same text everywhere.
///
/// # Examples
///
/// ```
/// use rdm_core::display::body_lines;
///
/// let body = "first\r\n\nthird\n";
/// let lines: Vec<&str> = body_lines(body).into_iter().map(|r| &body[r]).collect();
/// assert_eq!(lines, body.lines().collect::<Vec<_>>());
/// assert_eq!(lines, ["first", "", "third"]);
/// ```
#[must_use]
pub fn body_lines(body: &str) -> Vec<std::ops::Range<usize>> {
    let mut lines = Vec::new();
    let mut start = 0;
    while start < body.len() {
        let (end, next) = match body[start..].find('\n') {
            Some(rel) => {
                let nl = start + rel;
                // Only a `\r` that precedes a `\n` is part of the terminator.
                let end = if body[start..nl].ends_with('\r') {
                    nl - 1
                } else {
                    nl
                };
                (end, nl + 1)
            }
            None => (body.len(), body.len()),
        };
        lines.push(start..end);
        start = next;
    }
    lines
}

/// Renders a document body with each line prefixed by its 1-based number —
/// the numbering `rdm review comment --line` resolves against.
///
/// Lines come from [`body_lines`], so line `N` here is
/// exactly the text a `--line N` anchor captures as its snippet. The format
/// mirrors `cat -n`: the number right-aligned in a 6-column field, a tab,
/// then the line's text (its terminator dropped); every rendered line ends
/// in `\n`. An empty body renders as the empty string.
///
/// # Examples
///
/// ```
/// use rdm_core::display::render_numbered_body;
///
/// assert_eq!(
///     render_numbered_body("first\n\nthird"),
///     "     1\tfirst\n     2\t\n     3\tthird\n"
/// );
/// ```
#[must_use]
pub fn render_numbered_body(body: &str) -> String {
    let mut out = String::with_capacity(body.len() + body.len() / 8);
    for (i, range) in body_lines(body).into_iter().enumerate() {
        out.push_str(&format!("{:>6}\t{}\n", i + 1, &body[range]));
    }
    out
}

// ---------------------------------------------------------------------------
// Link formatters
// ---------------------------------------------------------------------------

/// One-line human summary of a resolved `rdm:` link, for `rdm link resolve`
/// and `rdm link list`.
#[must_use]
pub fn format_resolved(uri: &str, resolved: &crate::json::ResolvedLinkJson) -> String {
    match resolved.kind {
        "item" => {
            let exists = resolved.exists.unwrap_or(false);
            format!(
                "{uri} -> {} ({})\n",
                resolved.path.as_deref().unwrap_or("?"),
                if exists { "exists" } else { "missing" }
            )
        }
        "code" => {
            let mut line = format!("{uri} -> {}", resolved.path.as_deref().unwrap_or("?"));
            if let Some(rev) = &resolved.rev {
                line.push_str(&format!("@{rev}"));
            }
            if let Some(start) = resolved.line {
                line.push_str(&format!("#L{start}"));
                match resolved.end_line {
                    Some(end) if end != start => line.push_str(&format!("-L{end}")),
                    _ => {}
                }
            }
            if let Some(web_url) = &resolved.web_url {
                line.push_str(&format!(" ({web_url})"));
            }
            line.push('\n');
            line
        }
        "commit" => {
            let mut line = format!("{uri} -> commit {}", resolved.rev.as_deref().unwrap_or("?"));
            if let Some(web_url) = &resolved.web_url {
                line.push_str(&format!(" ({web_url})"));
            }
            line.push('\n');
            line
        }
        _ => format!(
            "{uri} -> unresolved ({})\n",
            resolved.reason.as_deref().unwrap_or("unknown")
        ),
    }
}

/// Formats a document's outgoing links (`rdm link list`) as human-readable
/// text: a summary line, then one indented line per link via
/// [`format_resolved`].
#[must_use]
pub fn format_outgoing_links(
    on: &str,
    entries: &[(String, crate::json::ResolvedLinkJson)],
) -> String {
    if entries.is_empty() {
        return format!("{on}: no outgoing links.\n");
    }
    let mut out = format!("{on}: {} outgoing link(s)\n", entries.len());
    for (uri, resolved) in entries {
        out.push_str("  ");
        out.push_str(&format_resolved(uri, resolved));
    }
    out
}

/// Formats a target's backlinks (`rdm backlinks`) as human-readable text.
#[must_use]
pub fn format_backlinks(target: &str, entries: &[crate::ops::links::BacklinkEntry]) -> String {
    if entries.is_empty() {
        return format!("{target}: no backlinks found.\n");
    }
    let mut out = format!("{target}: {} backlink(s)\n", entries.len());
    for entry in entries {
        out.push_str(&format!(
            "  {}{}\n",
            crate::ops::links::ReferringDoc::label(&entry.document),
            format_provenance(&entry.reference)
        ));
    }
    out
}

/// The provenance suffix of one backlink or code-annotation line: empty
/// for a body link, `  [<field>]` (or `  [<field> via rdm:<ref>]`) for a
/// frontmatter reference, `  [anchor]` for a review comment's own anchor.
fn format_provenance(reference: &crate::ops::links::BacklinkRef) -> String {
    match reference {
        crate::ops::links::BacklinkRef::Body { .. } => String::new(),
        crate::ops::links::BacklinkRef::Field { field, via: None } => format!("  [{field}]"),
        crate::ops::links::BacklinkRef::Field {
            field,
            via: Some(via),
        } => format!("  [{field} via rdm:{}]", via.label()),
        crate::ops::links::BacklinkRef::Anchor => "  [anchor]".to_string(),
    }
}

/// Formats the annotations on a code location (`rdm backlinks rdm:src…`) as
/// human-readable text: a summary line, then one line per annotation —
/// `  <document>[  [<field>|anchor]]  <link>  (<level>[: <reason>][, unverified])`.
///
/// The reason is the comment's stored `anchor_state`, `not-recorded`, or —
/// for a path that is not a file at the review's head — the ineligibility
/// note itself.
#[must_use]
pub fn format_code_annotations(
    target: &str,
    annotations: &[crate::ops::links::CodeAnnotation],
) -> String {
    use crate::kind_links::TargetReason;
    if annotations.is_empty() {
        return format!("{target}: no annotations found.\n");
    }
    let mut out = format!("{target}: {} annotation(s)\n", annotations.len());
    for annotation in annotations {
        let mut detail = match &annotation.reason {
            None => String::new(),
            Some(TargetReason::Stored(state)) => format!(": {}", state.as_str()),
            Some(TargetReason::NotRecorded) => ": not-recorded".to_string(),
            Some(TargetReason::Ineligible(note)) => format!(": {note}"),
        };
        if annotation.unverified {
            detail.push_str(", unverified");
        }
        out.push_str(&format!(
            "  {}{}  {}  ({}{detail})\n",
            crate::ops::links::ReferringDoc::label(&annotation.document),
            format_provenance(&annotation.reference),
            annotation.link,
            annotation.level.as_str()
        ));
    }
    out
}

/// Formats a `link check` report (`rdm link check`) as human-readable text.
///
/// A clean report (nothing dangling, no diagnostics, nothing missing at
/// rev) prints a one-line summary; otherwise every finding is listed —
/// dangling item links, parse diagnostics, and missing-at-rev code links
/// each labeled distinctly — followed by a problem count.
///
/// Commit links whose revision did not resolve in the verifying checkout
/// (`unresolved_commits`) are listed one per line in either case but never
/// counted as problems: they are reported, not failing. A report whose only
/// findings are unresolved commits prints those lines and a
/// "reported only; link check passes" summary instead of the clean line.
/// A change review's structural commit reference names its field after the
/// document label (`review/<id>#comment-2 [applied_commit]`), matching
/// [`format_backlinks`]. Either way, a `path_verification_skipped` note (if set) is appended last.
#[must_use]
pub fn format_link_check_report(report: &crate::json::LinkCheckReportJson) -> String {
    let broken = report.dangling.len() + report.diagnostics.len() + report.missing_at_rev.len();
    let mut out = String::new();

    let unresolved_commit_lines = || {
        report
            .unresolved_commits
            .iter()
            .map(|c| {
                let field = c.field.map(|f| format!(" [{f}]")).unwrap_or_default();
                format!(
                    "unresolved commit link in {}{field}: {} — commit {} not found in this checkout (reported, not failing)\n",
                    crate::ops::links::ReferringDoc::label(&c.document),
                    c.uri,
                    c.rev
                )
            })
            .collect::<String>()
    };

    if broken == 0 && !report.unresolved_commits.is_empty() {
        out.push_str(&unresolved_commit_lines());
        out.push_str(&format!(
            "{} commit link(s) did not resolve (reported only; link check passes).\n",
            report.unresolved_commits.len()
        ));
    } else if broken == 0 {
        match &report.on {
            Some(on) => out.push_str(&format!(
                "{on}: {} link(s) checked, all resolve cleanly.\n",
                report.links_checked
            )),
            None => out.push_str(&format!(
                "project: all links resolve cleanly ({} link(s) checked, {} code link(s)).\n",
                report.links_checked, report.code_links_checked
            )),
        }
    } else {
        for d in &report.dangling {
            out.push_str(&format!(
                "dangling link in {}: {} -> {} does not exist\n",
                crate::ops::links::ReferringDoc::label(&d.document),
                d.uri,
                d.target
            ));
        }
        for diag in &report.diagnostics {
            out.push_str(&format!(
                "parse error in {}: '{}' — {}\n",
                crate::ops::links::ReferringDoc::label(&diag.document),
                diag.uri,
                diag.error
            ));
        }
        for m in &report.missing_at_rev {
            out.push_str(&format!(
                "missing at rev in {}: {}@{} does not exist at that revision\n",
                crate::ops::links::ReferringDoc::label(&m.document),
                m.path,
                m.rev
            ));
        }
        out.push_str(&unresolved_commit_lines());
        out.push_str(&format!("{broken} problem(s) found.\n"));
    }

    if let Some(skip) = &report.path_verification_skipped {
        out.push_str(&format!("note: path verification skipped: {skip}\n"));
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The referring document of builtin kind `kind`, or its part `part`.
    fn referring(
        kind: &str,
        id: impl Into<String>,
        part: Option<u32>,
    ) -> crate::ops::links::ReferringDoc {
        crate::ops::links::ReferringDoc::new(
            crate::builtin_kinds::builtin(),
            &crate::kind::DocRef::new(kind, id),
            part,
        )
        .unwrap()
    }
    #[test]
    fn numbered_body_numbers_every_body_line() {
        let body = "one\n\nthree\r\nfour\n";
        let rendered = render_numbered_body(body);
        let lines: Vec<&str> = rendered.lines().collect();
        assert_eq!(
            lines,
            ["     1\tone", "     2\t", "     3\tthree", "     4\tfour"]
        );
        assert_eq!(render_numbered_body(""), "");
        // Line N of the rendering is line N of the body.
        for (n, line) in body.lines().enumerate() {
            assert_eq!(lines[n].split_once('\t').unwrap().1, line);
        }
    }

    #[test]
    fn link_check_report_lists_diagnostics_distinctly() {
        use crate::json::{LinkCheckReportJson, LinkDiagnosticJson};

        let report = LinkCheckReportJson {
            on: None,
            links_checked: 1,
            code_links_checked: 0,
            dangling: Vec::new(),
            diagnostics: vec![LinkDiagnosticJson {
                document: referring("task", "malformed".to_string(), None),
                range_start: 5,
                range_end: 20,
                uri: "rdm:foo/bar".to_string(),
                error: "unrecognized link kind 'foo' in 'rdm:foo/bar'".to_string(),
            }],
            missing_at_rev: Vec::new(),
            commit_links_checked: 0,
            unresolved_commits: Vec::new(),
            path_verification_skipped: None,
        };

        let out = format_link_check_report(&report);
        assert!(out.contains("task/malformed"), "{out}");
        assert!(out.contains("rdm:foo/bar"), "{out}");
        assert!(
            out.contains("unrecognized link kind"),
            "expected the diagnostic's error text to appear: {out}"
        );
        assert!(out.contains("parse error"), "{out}");
        assert!(out.contains("1 problem(s) found"), "{out}");
        // A pure-diagnostic report never mentions dangling/missing-at-rev
        // labels — the diagnostic is the only broken finding.
        assert!(!out.contains("dangling link in"), "{out}");
        assert!(!out.contains("missing at rev in"), "{out}");
    }

    #[test]
    fn link_check_report_reports_unresolved_commits_without_failing() {
        use crate::json::{LinkCheckReportJson, UnresolvedCommitJson};

        let report = LinkCheckReportJson {
            on: None,
            links_checked: 1,
            code_links_checked: 0,
            commit_links_checked: 1,
            dangling: Vec::new(),
            diagnostics: Vec::new(),
            missing_at_rev: Vec::new(),
            unresolved_commits: vec![UnresolvedCommitJson {
                document: referring("task", "landed".to_string(), None),
                range_start: Some(0),
                range_end: Some(25),
                field: None,
                uri: "rdm:src@a1b2c3d".to_string(),
                rev: "a1b2c3d".to_string(),
            }],
            path_verification_skipped: None,
        };

        let out = format_link_check_report(&report);
        assert!(out.contains("rdm:src@a1b2c3d"), "{out}");
        assert!(out.contains("task/landed"), "{out}");
        assert!(!out.contains("all links resolve cleanly"), "{out}");
        assert!(!out.contains("problem(s) found"), "{out}");
    }

    #[test]
    fn link_check_report_lists_unresolved_commits_alongside_problems_without_counting_them() {
        use crate::json::{DanglingLinkJson, LinkCheckReportJson, UnresolvedCommitJson};

        let report = LinkCheckReportJson {
            on: None,
            links_checked: 2,
            code_links_checked: 0,
            commit_links_checked: 1,
            dangling: vec![DanglingLinkJson {
                document: referring("task", "broken".to_string(), None),
                range_start: 0,
                range_end: 30,
                uri: "rdm:task/does-not-exist".to_string(),
                target: "task/does-not-exist".to_string(),
            }],
            diagnostics: Vec::new(),
            missing_at_rev: Vec::new(),
            unresolved_commits: vec![UnresolvedCommitJson {
                document: referring("task", "landed".to_string(), None),
                range_start: Some(0),
                range_end: Some(25),
                field: None,
                uri: "rdm:src@a1b2c3d".to_string(),
                rev: "a1b2c3d".to_string(),
            }],
            path_verification_skipped: None,
        };

        let out = format_link_check_report(&report);
        assert!(
            out.contains("dangling link in task/broken"),
            "expected the dangling finding: {out}"
        );
        assert!(
            out.contains("unresolved commit link in task/landed: rdm:src@a1b2c3d"),
            "expected the unresolved commit line alongside the problem: {out}"
        );
        // The unresolved commit is reported but never counted as a problem.
        assert!(out.contains("1 problem(s) found"), "{out}");
        assert!(!out.contains("2 problem(s) found"), "{out}");
        assert!(!out.contains("reported only; link check passes"), "{out}");
    }

    #[test]
    fn link_check_report_names_the_field_of_a_structural_commit_ref() {
        use crate::json::{LinkCheckReportJson, UnresolvedCommitJson};

        let sha = "b".repeat(40);
        let report = LinkCheckReportJson {
            on: None,
            links_checked: 1,
            code_links_checked: 0,
            commit_links_checked: 1,
            dangling: Vec::new(),
            diagnostics: Vec::new(),
            missing_at_rev: Vec::new(),
            unresolved_commits: vec![UnresolvedCommitJson {
                document: referring("review", "2026-07-01-1430-a1b2".to_string(), None),
                range_start: None,
                range_end: None,
                field: Some("base"),
                uri: format!("rdm:src@{sha}"),
                rev: sha.clone(),
            }],
            path_verification_skipped: None,
        };

        let out = format_link_check_report(&report);
        assert!(
            out.contains(&format!(
                "unresolved commit link in review/2026-07-01-1430-a1b2 [base]: rdm:src@{sha}"
            )),
            "{out}"
        );
        assert!(!out.contains("problem(s) found"), "{out}");
    }

    #[test]
    fn format_resolved_commit_kind() {
        let resolved = crate::json::resolved_to_json(
            &crate::ops::links::Resolved::Commit {
                rev: "a1b2c3d".to_string(),
                web_url: Some("https://github.com/org/repo/commit/a1b2c3d".to_string()),
            },
            None,
        );
        assert_eq!(
            format_resolved("rdm:src@a1b2c3d", &resolved),
            "rdm:src@a1b2c3d -> commit a1b2c3d (https://github.com/org/repo/commit/a1b2c3d)\n"
        );
    }

    #[test]
    fn code_annotations_format_empty_anchor_and_field_lines() {
        use crate::kind_links::{TargetLevel, TargetReason};
        use crate::link::Link;
        use crate::model::AnchorState;
        use crate::ops::links::{BacklinkRef, CodeAnnotation};

        assert_eq!(
            format_code_annotations("src/src/lib.rs", &[]),
            "src/src/lib.rs: no annotations found.\n"
        );

        let head = "a".repeat(40);
        let review = |comment| referring("review", "r1", comment);
        let out = format_code_annotations(
            "src/src/lib.rs",
            &[
                CodeAnnotation {
                    document: review(None),
                    reference: BacklinkRef::Field {
                        field: "head",
                        via: None,
                    },
                    link: Link::Commit { rev: head.clone() },
                    level: TargetLevel::Commit,
                    reason: None,
                    unverified: false,
                },
                CodeAnnotation {
                    document: review(Some(2)),
                    reference: BacklinkRef::Anchor,
                    link: Link::Code {
                        path: "src/lib.rs".to_string(),
                        rev: Some(head.clone()),
                        lines: None,
                    },
                    level: TargetLevel::File,
                    reason: Some(TargetReason::Stored(AnchorState::OutsideHunk)),
                    unverified: true,
                },
            ],
        );
        assert_eq!(
            out,
            format!(
                "src/src/lib.rs: 2 annotation(s)\n  review/r1  [head]  rdm:src@{head}  (commit)\n  review/r1#comment-2  [anchor]  rdm:src/src/lib.rs@{head}  (file: outside-hunk, unverified)\n"
            )
        );
    }

    #[test]
    fn body_lines_matches_str_lines() {
        for body in [
            "",
            "one",
            "one\n",
            "one\ntwo",
            "one\n\nthree\n",
            "\n",
            "\n\n",
            "crlf\r\nline\r\n",
            "bare\rcr\n",
            "trailing cr\r",
            "Café\nrésumé — naïve\n",
        ] {
            let ours: Vec<&str> = body_lines(body).into_iter().map(|r| &body[r]).collect();
            let std: Vec<&str> = body.lines().collect();
            assert_eq!(ours, std, "{body:?}");
        }
    }
}
