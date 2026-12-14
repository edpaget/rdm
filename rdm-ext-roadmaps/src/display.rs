//! Roadmap and phase rendering: `rdm roadmap show|list`, `rdm phase
//! show|list` and `rdm roadmap deps` in the terminal and Markdown flavors,
//! built on [`rdm_core::display`]'s document builder and the metadata
//! helpers it shares with the other kinds' views.

use rdm_core::ast;
use rdm_core::display::{
    RenderFlavor, first_col_right, gate_override_label, has_tags, header_cells, join_tags,
    meta_bullet, plans_label,
};
use rdm_core::document::Document;
use rdm_core::model::{Phase, Plan, Roadmap};

use crate::json::roadmap_progress_label;

/// A roadmap document paired with its phases (stem + phase document).
pub type RoadmapWithPhases = (Document<Roadmap>, Vec<(String, Document<Phase>)>);

/// Builds a roadmap summary document with a phase table and optional body.
///
/// Shared between flavors: the optional-field presence checks, done-count,
/// table rows, and body append. The metadata style, progress style, and table
/// alignment branch on `flavor`. When `revision` is `Some`, a revision line is
/// rendered near the top to signal a historical view.
fn build_roadmap_summary(
    doc: &Document<Roadmap>,
    phases: &[(String, Document<Phase>)],
    revision: Option<&str>,
    flavor: RenderFlavor,
) -> ast::Document {
    let roadmap = &doc.frontmatter;
    let done_count = phases
        .iter()
        .filter(|(_, pd)| pd.frontmatter.status.is_terminal())
        .count();
    let total = phases.len();

    let mut d = ast::Document::new();
    d.heading(1, &roadmap.title);
    d.push(ast::Block::BlankLine);

    match flavor {
        RenderFlavor::Markdown => {
            let mut items = vec![
                meta_bullet("Project", &roadmap.project),
                meta_bullet("Slug", &roadmap.roadmap),
            ];
            if let Some(sha) = revision {
                items.push(meta_bullet("Revision", sha));
            }
            if let Some(priority) = roadmap.priority {
                items.push(meta_bullet("Priority", &priority.to_string()));
            }
            if let Some(tags) = &roadmap.tags {
                items.push(meta_bullet("Tags", &tags.join(", ")));
            }
            if !phases.is_empty() {
                items.push(meta_bullet(
                    "Progress",
                    &format!("{done_count}/{total} phases done"),
                ));
            }
            d.push(ast::Block::UnorderedList { items });
        }
        RenderFlavor::Terminal => {
            d.paragraph(&format!(
                "Project: {}  Slug: {}",
                roadmap.project, roadmap.roadmap
            ));
            if let Some(sha) = revision {
                d.paragraph(&format!("Revision: {sha}"));
            }
            if let Some(priority) = roadmap.priority {
                d.paragraph(&format!("Priority: {priority}"));
            }
            if let Some(tags) = &roadmap.tags {
                d.paragraph(&format!("Tags: {}", tags.join(", ")));
            }
            if !phases.is_empty() {
                d.paragraph(&format!("Progress: {done_count}/{total} phases done"));
            }
        }
    }

    if phases.is_empty() {
        d.push(ast::Block::BlankLine);
        d.paragraph("No phases yet.");
    } else {
        d.push(ast::Block::BlankLine);
        let rows = phases
            .iter()
            .map(|(_, pd)| {
                let fm = &pd.frontmatter;
                vec![
                    vec![ast::Inline::Text(fm.phase.to_string())],
                    vec![ast::Inline::Text(fm.title.clone())],
                    vec![ast::Inline::Text(fm.status.to_string())],
                ]
            })
            .collect();
        d.push(ast::Block::Table {
            headers: header_cells(&["#", "Phase", "Status"]),
            rows,
            aligns: first_col_right(flavor),
        });
    }

    if !doc.body.is_empty() {
        d.push(ast::Block::BlankLine);
        d.raw(&doc.body);
    }

    d
}

/// Formats a roadmap summary with a status table of its phases and optional body.
///
/// Displays the roadmap title, project/slug metadata, phase progress table,
/// and any body content from the document. If the document body is non-empty,
/// it is appended after the phase table (or "No phases yet." message).
///
/// When `revision` is `Some`, a `Revision: <sha>` line is rendered near the
/// top to signal a historical view.
pub fn format_roadmap_summary(
    doc: &Document<Roadmap>,
    phases: &[(String, Document<Phase>)],
    revision: Option<&str>,
) -> String {
    build_roadmap_summary(doc, phases, revision, RenderFlavor::Terminal).to_string()
}

/// Formats a roadmap summary as Markdown with heading, bullet metadata, phase table, and body.
///
/// When `revision` is `Some`, a `- **Revision:** <sha>` bullet is rendered
/// near the top of the output to signal a historical view.
#[must_use]
pub fn format_roadmap_summary_md(
    doc: &Document<Roadmap>,
    phases: &[(String, Document<Phase>)],
    revision: Option<&str>,
) -> String {
    build_roadmap_summary(doc, phases, revision, RenderFlavor::Markdown).to_string()
}

/// Builds a single phase detail document.
///
/// Shared between flavors: the optional-field presence checks and body append.
/// The metadata style branches on `flavor`. When `revision` is `Some`, a
/// revision line is rendered near the top to signal a historical view.
fn build_phase_detail(
    stem: &str,
    doc: &Document<Phase>,
    revision: Option<&str>,
    plans: &[(String, Document<Plan>)],
    flavor: RenderFlavor,
) -> ast::Document {
    let fm = &doc.frontmatter;
    let mut d = ast::Document::new();
    d.heading(1, &format!("Phase {}: {}", fm.phase, fm.title));
    d.push(ast::Block::BlankLine);

    match flavor {
        RenderFlavor::Markdown => {
            let mut items = vec![meta_bullet("Stem", stem)];
            if let Some(sha) = revision {
                items.push(meta_bullet("Revision", sha));
            }
            items.push(meta_bullet("Status", &fm.status.to_string()));
            if let Some(difficulty) = fm.difficulty {
                items.push(meta_bullet("Difficulty", &difficulty.to_string()));
            }
            if let Some(model) = fm.model {
                items.push(meta_bullet("Model", &model.to_string()));
            }
            if let Some(reason) = &fm.blocked_reason {
                items.push(meta_bullet("Blocked reason", reason));
            }
            if let Some(o) = &fm.gate_override {
                items.push(meta_bullet("Gate override", &gate_override_label(o)));
            }
            if let Some(date) = fm.completed {
                items.push(meta_bullet("Completed", &date.to_string()));
            }
            if let Some(ref sha) = fm.commit {
                items.push(meta_bullet("Commit", sha));
            }
            if let Some(tags) = &fm.tags {
                items.push(meta_bullet("Tags", &tags.join(", ")));
            }
            if let Some(label) = plans_label(plans) {
                items.push(meta_bullet("Plans", &label));
            }
            d.push(ast::Block::UnorderedList { items });
        }
        RenderFlavor::Terminal => {
            d.paragraph(&format!("Stem: {stem}"));
            if let Some(sha) = revision {
                d.paragraph(&format!("Revision: {sha}"));
            }
            d.paragraph(&format!("Status: {}", fm.status));
            if let Some(difficulty) = fm.difficulty {
                d.paragraph(&format!("Difficulty: {difficulty}"));
            }
            if let Some(model) = fm.model {
                d.paragraph(&format!("Model: {model}"));
            }
            if let Some(reason) = &fm.blocked_reason {
                d.paragraph(&format!("Blocked reason: {reason}"));
            }
            if let Some(o) = &fm.gate_override {
                d.paragraph(&format!("Gate override: {}", gate_override_label(o)));
            }
            if let Some(date) = fm.completed {
                d.paragraph(&format!("Completed: {date}"));
            }
            if let Some(ref sha) = fm.commit {
                d.paragraph(&format!("Commit: {sha}"));
            }
            if let Some(tags) = &fm.tags {
                d.paragraph(&format!("Tags: {}", tags.join(", ")));
            }
            if let Some(label) = plans_label(plans) {
                d.paragraph(&format!("Plans: {label}"));
            }
        }
    }

    if !doc.body.is_empty() {
        d.push(ast::Block::BlankLine);
        d.raw(&doc.body);
    }

    d
}

/// Formats a single phase detail view.
///
/// When `revision` is `Some`, a `Revision: <sha>` line is rendered near
/// the top of the output to signal a historical view.
pub fn format_phase_detail(stem: &str, doc: &Document<Phase>, revision: Option<&str>) -> String {
    build_phase_detail(stem, doc, revision, &[], RenderFlavor::Terminal).to_string()
}

/// [`format_phase_detail`] with the implementation plans that implement this
/// phase rendered as a `Plans:` metadata line.
///
/// The plan list always reflects **current** state, even under a historical
/// `revision` — only the body is read at a past SHA, matching the existing
/// `Revision:` semantics.
#[must_use]
pub fn format_phase_detail_with_plans(
    stem: &str,
    doc: &Document<Phase>,
    revision: Option<&str>,
    plans: &[(String, Document<Plan>)],
) -> String {
    build_phase_detail(stem, doc, revision, plans, RenderFlavor::Terminal).to_string()
}

/// Formats a single phase detail as Markdown with heading, bullet metadata, and body.
///
/// When `revision` is `Some`, a `- **Revision:** <sha>` bullet is rendered
/// near the top of the output to signal a historical view.
#[must_use]
pub fn format_phase_detail_md(stem: &str, doc: &Document<Phase>, revision: Option<&str>) -> String {
    build_phase_detail(stem, doc, revision, &[], RenderFlavor::Markdown).to_string()
}

/// [`format_phase_detail_md`] with a `- **Plans:**` bullet. See
/// [`format_phase_detail_with_plans`] for the current-state caveat.
#[must_use]
pub fn format_phase_detail_md_with_plans(
    stem: &str,
    doc: &Document<Phase>,
    revision: Option<&str>,
    plans: &[(String, Document<Plan>)],
) -> String {
    build_phase_detail(stem, doc, revision, plans, RenderFlavor::Markdown).to_string()
}

/// Builds a phase list document (table of number, title, status, stem).
fn build_phase_list(phases: &[(String, Document<Phase>)], flavor: RenderFlavor) -> ast::Document {
    let mut d = ast::Document::new();
    if phases.is_empty() {
        d.paragraph("No phases yet.");
        return d;
    }
    if flavor == RenderFlavor::Markdown {
        d.heading(2, "Phases");
        d.push(ast::Block::BlankLine);
    }
    let rows = phases
        .iter()
        .map(|(stem, pd)| {
            let fm = &pd.frontmatter;
            let difficulty = fm
                .difficulty
                .map(|d| d.to_string())
                .unwrap_or_else(|| "-".to_string());
            let model = fm
                .model
                .map(|m| m.to_string())
                .unwrap_or_else(|| "-".to_string());
            vec![
                vec![ast::Inline::Text(fm.phase.to_string())],
                vec![ast::Inline::Text(fm.title.clone())],
                vec![ast::Inline::Text(fm.status.to_string())],
                vec![ast::Inline::Text(difficulty)],
                vec![ast::Inline::Text(model)],
                vec![ast::Inline::Text(stem.clone())],
            ]
        })
        .collect();
    d.push(ast::Block::Table {
        headers: header_cells(&["#", "Phase", "Status", "Difficulty", "Model", "Stem"]),
        rows,
        aligns: first_col_right(flavor),
    });
    d
}

/// Formats a list of phases as a table with number, title, status, and stem.
pub fn format_phase_list(phases: &[(String, Document<Phase>)]) -> String {
    build_phase_list(phases, RenderFlavor::Terminal).to_string()
}

/// Formats a list of phases as a Markdown table.
#[must_use]
pub fn format_phase_list_md(phases: &[(String, Document<Phase>)]) -> String {
    build_phase_list(phases, RenderFlavor::Markdown).to_string()
}

/// Renders a trailing ` [tags: bug, ui]` suffix for paragraph-shaped views,
/// or the empty string when the item carries no tags.
fn tags_suffix(tags: Option<&[String]>) -> String {
    match tags {
        Some(t) if !t.is_empty() => format!(" [tags: {}]", t.join(", ")),
        _ => String::new(),
    }
}

/// Builds a roadmap list document.
///
/// The terminal flavor renders one progress paragraph per roadmap (keeping its
/// distinct parenthesized `(N/M done)` / `(no phases)` wording); the Markdown
/// flavor renders a table whose progress column uses
/// [`roadmap_progress_label`](roadmap_progress_label).
///
/// Tags are surfaced per flavor, because the two flavors have different
/// shapes:
///
/// - **Markdown**: a trailing `Tags` column after `Priority`, present only
///   when at least one listed roadmap carries a non-empty tag list. Cells are
///   comma-space joined (`bug, ui`); untagged rows render an empty cell.
/// - **Terminal**: there is no table, so tags render as a per-roadmap
///   ` [tags: bug, ui]` suffix appended after the priority suffix, and only on
///   roadmaps that actually carry tags. An untagged roadmap in a mixed list
///   simply has no suffix.
fn build_roadmap_list(entries: &[RoadmapWithPhases], flavor: RenderFlavor) -> ast::Document {
    let mut d = ast::Document::new();
    if entries.is_empty() {
        d.paragraph("No roadmaps found.");
        return d;
    }
    match flavor {
        RenderFlavor::Terminal => {
            for (roadmap_doc, phases) in entries {
                let rm = &roadmap_doc.frontmatter;
                let done = phases
                    .iter()
                    .filter(|(_, pd)| pd.frontmatter.status.is_terminal())
                    .count();
                let total = phases.len();
                let priority_tag = rm.priority.map(|p| format!(" [{p}]")).unwrap_or_default();
                let tags_suffix = tags_suffix(rm.tags.as_deref());
                if total > 0 {
                    d.paragraph(&format!(
                        "{} — {} ({}/{} done){priority_tag}{tags_suffix}",
                        rm.roadmap, rm.title, done, total
                    ));
                } else {
                    d.paragraph(&format!(
                        "{} — {} (no phases){priority_tag}{tags_suffix}",
                        rm.roadmap, rm.title
                    ));
                }
            }
        }
        RenderFlavor::Markdown => {
            d.heading(2, "Roadmaps");
            d.push(ast::Block::BlankLine);
            let show_tags = entries.iter().any(|(rm, _)| has_tags(&rm.frontmatter.tags));
            let rows = entries
                .iter()
                .map(|(roadmap_doc, phases)| {
                    let rm = &roadmap_doc.frontmatter;
                    let done = phases
                        .iter()
                        .filter(|(_, pd)| pd.frontmatter.status.is_terminal())
                        .count();
                    let progress = roadmap_progress_label(done, phases.len());
                    let priority = rm.priority.map(|p| p.to_string()).unwrap_or_default();
                    let mut row = vec![
                        vec![ast::Inline::Text(rm.roadmap.clone())],
                        vec![ast::Inline::Text(rm.title.clone())],
                        vec![ast::Inline::Text(progress)],
                        vec![ast::Inline::Text(priority)],
                    ];
                    if show_tags {
                        row.push(vec![ast::Inline::Text(join_tags(rm.tags.as_deref()))]);
                    }
                    row
                })
                .collect();
            let mut headers = vec!["Slug", "Title", "Progress", "Priority"];
            if show_tags {
                headers.push("Tags");
            }
            d.push(ast::Block::Table {
                headers: header_cells(&headers),
                rows,
                aligns: vec![],
            });
        }
    }
    d
}

/// Formats a list of roadmaps with progress summaries.
pub fn format_roadmap_list(entries: &[RoadmapWithPhases]) -> String {
    build_roadmap_list(entries, RenderFlavor::Terminal).to_string()
}

/// Formats a list of roadmaps as a Markdown table.
#[must_use]
pub fn format_roadmap_list_md(entries: &[RoadmapWithPhases]) -> String {
    build_roadmap_list(entries, RenderFlavor::Markdown).to_string()
}

/// Formats a dependency graph as a human-readable list.
///
/// Each entry shows a roadmap and what it depends on.
/// If the graph is empty, returns a message indicating no dependencies.
#[must_use]
pub fn format_dependency_graph(graph: &[(String, Vec<String>)]) -> String {
    let mut d = ast::Document::new();
    if graph.is_empty() {
        d.paragraph("No dependencies found.");
    } else {
        for (slug, deps) in graph {
            d.paragraph(&format!("{slug} → {}", deps.join(", ")));
        }
    }
    d.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;
    use rdm_core::item_ref::ItemRef;
    use rdm_core::model::{PhaseStatus, PlanStatus, Priority};

    fn make_phase_doc(num: u32, title: &str, status: PhaseStatus) -> Document<Phase> {
        Document {
            frontmatter: Phase {
                phase: num,
                title: title.to_string(),
                status,
                tags: None,
                completed: if status.is_terminal() {
                    Some(NaiveDate::from_ymd_opt(2026, 3, 14).unwrap())
                } else {
                    None
                },
                commit: None,
                review_sha: None,
                review_branch: None,
                started_head: None,
                difficulty: None,
                model: None,
                blocked_reason: None,
                gate_override: None,
            },
            body: String::new(),
            unknown: rdm_core::document::UnknownKeys::default(),
        }
    }

    fn make_roadmap(project: &str, slug: &str, title: &str) -> Roadmap {
        Roadmap {
            project: project.to_string(),
            roadmap: slug.to_string(),
            title: title.to_string(),
            phases: Vec::new(),
            dependencies: None,
            priority: None,
            tags: None,
        }
    }

    fn make_roadmap_doc(project: &str, slug: &str, title: &str) -> Document<Roadmap> {
        Document {
            frontmatter: make_roadmap(project, slug, title),
            body: String::new(),
            unknown: rdm_core::document::UnknownKeys::default(),
        }
    }

    fn make_roadmap_doc_tagged(slug: &str, tags: Option<Vec<String>>) -> Document<Roadmap> {
        let mut doc = make_roadmap_doc("fbm", slug, slug);
        doc.frontmatter.tags = tags;
        doc
    }

    #[test]
    fn roadmap_list_md_shows_tags_column_when_any_row_tagged() {
        let entries = vec![
            (
                make_roadmap_doc_tagged(
                    "tagged-rm",
                    Some(vec!["bug".to_string(), "ui".to_string()]),
                ),
                vec![],
            ),
            (make_roadmap_doc_tagged("plain-rm", None), vec![]),
        ];
        let out = format_roadmap_list_md(&entries);
        assert!(out.contains("Tags"), "missing Tags column in:\n{out}");
        assert!(out.contains("bug, ui"), "missing joined tags in:\n{out}");
    }

    #[test]
    fn roadmap_list_md_omits_tags_column_when_no_tags() {
        let entries = vec![(make_roadmap_doc_tagged("plain-rm", None), vec![])];
        let out = format_roadmap_list_md(&entries);
        assert!(!out.contains("Tags"), "unexpected Tags column in:\n{out}");
    }

    #[test]
    fn roadmap_list_terminal_appends_tags_suffix() {
        let entries = vec![
            (
                make_roadmap_doc_tagged(
                    "tagged-rm",
                    Some(vec!["bug".to_string(), "ui".to_string()]),
                ),
                vec![(
                    "phase-1-core".to_string(),
                    make_phase_doc(1, "Core", PhaseStatus::Done),
                )],
            ),
            (make_roadmap_doc_tagged("plain-rm", None), vec![]),
        ];
        let out = format_roadmap_list(&entries);
        assert!(
            out.contains("(1/1 done) [tags: bug, ui]"),
            "missing tags suffix in:\n{out}"
        );
        assert!(
            !out.contains("Tags"),
            "terminal roadmap list must not gain a Tags column:\n{out}"
        );
        assert!(
            out.contains("plain-rm — plain-rm (no phases)\n"),
            "untagged roadmap should carry no suffix:\n{out}"
        );
    }

    #[test]
    fn roadmap_list_terminal_no_suffix_when_untagged() {
        let entries = vec![(make_roadmap_doc_tagged("plain-rm", None), vec![])];
        let out = format_roadmap_list(&entries);
        assert!(!out.contains("[tags:"), "unexpected tags suffix in:\n{out}");
    }

    #[test]
    fn roadmap_list_terminal_tags_suffix_follows_priority() {
        let mut doc = make_roadmap_doc_tagged("tagged-rm", Some(vec!["bug".to_string()]));
        doc.frontmatter.priority = Some(Priority::High);
        let entries = vec![(doc, vec![])];
        let out = format_roadmap_list(&entries);
        assert!(
            out.contains("(no phases) [high] [tags: bug]"),
            "tags suffix must follow the priority suffix in:\n{out}"
        );
    }

    #[test]
    fn roadmap_summary_with_phases() {
        let doc = make_roadmap_doc("fbm", "two-way", "Two-Way Players");
        let phases = vec![
            (
                "phase-1-core".to_string(),
                make_phase_doc(1, "Core", PhaseStatus::Done),
            ),
            (
                "phase-2-service".to_string(),
                make_phase_doc(2, "Service", PhaseStatus::InProgress),
            ),
        ];
        let output = format_roadmap_summary(&doc, &phases, None);
        assert!(output.contains("# Two-Way Players"));
        assert!(output.contains("1/2 phases done"));
        assert!(output.contains("| 1 | Core | done |"));
        assert!(output.contains("| 2 | Service | in-progress |"));
    }

    #[test]
    fn roadmap_summary_counts_wont_fix_as_done() {
        let doc = make_roadmap_doc("fbm", "two-way", "Two-Way Players");
        let phases = vec![
            (
                "phase-1-core".to_string(),
                make_phase_doc(1, "Core", PhaseStatus::Done),
            ),
            (
                "phase-2-service".to_string(),
                make_phase_doc(2, "Service", PhaseStatus::WontFix),
            ),
        ];
        let output = format_roadmap_summary(&doc, &phases, None);
        assert!(output.contains("2/2 phases done"));
    }

    #[test]
    fn roadmap_summary_no_phases() {
        let doc = make_roadmap_doc("fbm", "two-way", "Two-Way Players");
        let output = format_roadmap_summary(&doc, &[], None);
        assert!(output.contains("No phases yet."));
    }

    #[test]
    fn roadmap_summary_with_body() {
        let mut doc = make_roadmap_doc("fbm", "two-way", "Two-Way Players");
        doc.body = "## Overview\n\nThis roadmap covers two-way player valuation.\n".to_string();
        let phases = vec![(
            "phase-1-core".to_string(),
            make_phase_doc(1, "Core", PhaseStatus::InProgress),
        )];
        let output = format_roadmap_summary(&doc, &phases, None);
        assert!(output.contains("| 1 | Core | in-progress |"));
        assert!(output.contains("## Overview"));
        assert!(output.contains("This roadmap covers two-way player valuation."));
    }

    #[test]
    fn roadmap_summary_no_phases_with_body() {
        let mut doc = make_roadmap_doc("fbm", "two-way", "Two-Way Players");
        doc.body = "Some body text.\n".to_string();
        let output = format_roadmap_summary(&doc, &[], None);
        assert!(output.contains("No phases yet."));
        assert!(output.contains("Some body text."));
    }

    #[test]
    fn roadmap_summary_empty_body() {
        let doc = make_roadmap_doc("fbm", "two-way", "Two-Way Players");
        let output = format_roadmap_summary(&doc, &[], None);
        // Should end with "No phases yet.\n" — no trailing blank line from body
        assert!(output.ends_with("No phases yet.\n"));
    }

    #[test]
    fn roadmap_summary_with_tags() {
        let mut doc = make_roadmap_doc("fbm", "tagged", "Tagged");
        doc.frontmatter.tags = Some(vec!["api".to_string(), "cli".to_string()]);
        let output = format_roadmap_summary(&doc, &[], None);
        assert!(output.contains("Tags: api, cli"));
    }

    #[test]
    fn roadmap_summary_without_tags_omits_line() {
        let doc = make_roadmap_doc("fbm", "untagged", "Untagged");
        let output = format_roadmap_summary(&doc, &[], None);
        assert!(!output.contains("Tags:"));
    }

    #[test]
    fn phase_detail_with_completed() {
        let doc = make_phase_doc(1, "Core", PhaseStatus::Done);
        let output = format_phase_detail("phase-1-core", &doc, None);
        assert!(output.contains("# Phase 1: Core"));
        assert!(output.contains("Status: done"));
        assert!(output.contains("Completed: 2026-03-14"));
        assert!(output.contains("Stem: phase-1-core"));
    }

    #[test]
    fn phase_detail_without_completed() {
        let doc = make_phase_doc(2, "Service", PhaseStatus::NotStarted);
        let output = format_phase_detail("phase-2-service", &doc, None);
        assert!(output.contains("Status: not-started"));
        assert!(!output.contains("Completed:"));
    }

    #[test]
    fn phase_detail_with_tags() {
        let mut doc = make_phase_doc(1, "Core", PhaseStatus::NotStarted);
        doc.frontmatter.tags = Some(vec!["infra".to_string(), "search".to_string()]);
        let output = format_phase_detail("phase-1-core", &doc, None);
        assert!(output.contains("Tags: infra, search"));
    }

    #[test]
    fn phase_detail_without_tags_omits_line() {
        let doc = make_phase_doc(1, "Core", PhaseStatus::NotStarted);
        let output = format_phase_detail("phase-1-core", &doc, None);
        assert!(!output.contains("Tags:"));
    }

    #[test]
    fn phase_detail_with_difficulty_and_model() {
        let mut doc = make_phase_doc(1, "Core", PhaseStatus::NotStarted);
        doc.frontmatter.difficulty = Some(rdm_core::model::Difficulty::Hard);
        doc.frontmatter.model = Some(rdm_core::model::ModelTier::Large);
        let output = format_phase_detail("phase-1-core", &doc, None);
        assert!(output.contains("Difficulty: hard"));
        assert!(output.contains("Model: large"));

        let md = format_phase_detail_md("phase-1-core", &doc, None);
        assert!(md.contains("- **Difficulty:** hard"));
        assert!(md.contains("- **Model:** large"));
    }

    #[test]
    fn phase_detail_without_difficulty_model_omits_lines() {
        let doc = make_phase_doc(1, "Core", PhaseStatus::NotStarted);
        let output = format_phase_detail("phase-1-core", &doc, None);
        assert!(!output.contains("Difficulty:"));
        assert!(!output.contains("Model:"));
    }

    #[test]
    fn phase_list_shows_difficulty_and_model() {
        let mut core = make_phase_doc(1, "Core", PhaseStatus::NotStarted);
        core.frontmatter.difficulty = Some(rdm_core::model::Difficulty::Easy);
        core.frontmatter.model = Some(rdm_core::model::ModelTier::Small);
        let phases = vec![("phase-1-core".to_string(), core)];
        let output = format_phase_list(&phases);
        assert!(output.contains("| # | Phase | Status | Difficulty | Model | Stem |"));
        assert!(output.contains("| 1 | Core | not-started | easy | small | phase-1-core |"));
    }

    #[test]
    fn phase_list_with_entries() {
        let phases = vec![
            (
                "phase-1-core".to_string(),
                make_phase_doc(1, "Core", PhaseStatus::Done),
            ),
            (
                "phase-2-service".to_string(),
                make_phase_doc(2, "Service", PhaseStatus::InProgress),
            ),
        ];
        let output = format_phase_list(&phases);
        assert!(output.contains("| # | Phase | Status | Difficulty | Model | Stem |"));
        assert!(output.contains("| 1 | Core | done | - | - | phase-1-core |"));
        assert!(output.contains("| 2 | Service | in-progress | - | - | phase-2-service |"));
    }

    #[test]
    fn phase_list_empty() {
        let output = format_phase_list(&[]);
        assert_eq!(output, "No phases yet.\n");
    }

    #[test]
    fn roadmap_list_with_entries() {
        let entries = vec![
            (
                Document {
                    frontmatter: make_roadmap("fbm", "alpha", "Alpha"),
                    body: String::new(),
                    unknown: rdm_core::document::UnknownKeys::default(),
                },
                vec![
                    ("p1".to_string(), make_phase_doc(1, "P1", PhaseStatus::Done)),
                    (
                        "p2".to_string(),
                        make_phase_doc(2, "P2", PhaseStatus::InProgress),
                    ),
                ],
            ),
            (
                Document {
                    frontmatter: make_roadmap("fbm", "beta", "Beta"),
                    body: String::new(),
                    unknown: rdm_core::document::UnknownKeys::default(),
                },
                Vec::new(),
            ),
        ];
        let output = format_roadmap_list(&entries);
        assert!(output.contains("alpha — Alpha (1/2 done)"));
        assert!(output.contains("beta — Beta (no phases)"));
    }

    #[test]
    fn roadmap_list_empty() {
        let output = format_roadmap_list(&[]);
        assert!(output.contains("No roadmaps found."));
    }

    // -- Markdown format tests --

    #[test]
    fn roadmap_summary_md_with_phases() {
        let doc = make_roadmap_doc("fbm", "two-way", "Two-Way Players");
        let phases = vec![
            (
                "phase-1-core".to_string(),
                make_phase_doc(1, "Core", PhaseStatus::Done),
            ),
            (
                "phase-2-service".to_string(),
                make_phase_doc(2, "Service", PhaseStatus::InProgress),
            ),
        ];
        let output = format_roadmap_summary_md(&doc, &phases, None);
        assert!(output.contains("# Two-Way Players"));
        assert!(output.contains("- **Project:** fbm"));
        assert!(output.contains("- **Slug:** two-way"));
        assert!(output.contains("- **Progress:** 1/2 phases done"));
        assert!(output.contains("|---:"));
        assert!(output.contains("| 1 | Core | done |"));
        assert!(output.contains("| 2 | Service | in-progress |"));
    }

    #[test]
    fn roadmap_summary_md_no_phases() {
        let doc = make_roadmap_doc("fbm", "two-way", "Two-Way Players");
        let output = format_roadmap_summary_md(&doc, &[], None);
        assert!(output.contains("No phases yet."));
        assert!(!output.contains("- **Progress:**"));
    }

    #[test]
    fn roadmap_summary_md_with_body() {
        let mut doc = make_roadmap_doc("fbm", "two-way", "Two-Way Players");
        doc.body = "## Overview\n\nDetails here.\n".to_string();
        let phases = vec![(
            "phase-1-core".to_string(),
            make_phase_doc(1, "Core", PhaseStatus::InProgress),
        )];
        let output = format_roadmap_summary_md(&doc, &phases, None);
        assert!(output.contains("## Overview"));
        assert!(output.contains("Details here."));
    }

    #[test]
    fn roadmap_summary_md_with_tags() {
        let mut doc = make_roadmap_doc("fbm", "tagged", "Tagged");
        doc.frontmatter.tags = Some(vec!["api".to_string(), "cli".to_string()]);
        let output = format_roadmap_summary_md(&doc, &[], None);
        assert!(output.contains("- **Tags:** api, cli"));
    }

    #[test]
    fn roadmap_summary_md_without_tags_omits_line() {
        let doc = make_roadmap_doc("fbm", "untagged", "Untagged");
        let output = format_roadmap_summary_md(&doc, &[], None);
        assert!(!output.contains("**Tags:**"));
    }

    #[test]
    fn roadmap_list_md_with_entries() {
        let entries = vec![
            (
                Document {
                    frontmatter: make_roadmap("fbm", "alpha", "Alpha"),
                    body: String::new(),
                    unknown: rdm_core::document::UnknownKeys::default(),
                },
                vec![
                    ("p1".to_string(), make_phase_doc(1, "P1", PhaseStatus::Done)),
                    (
                        "p2".to_string(),
                        make_phase_doc(2, "P2", PhaseStatus::InProgress),
                    ),
                ],
            ),
            (
                Document {
                    frontmatter: make_roadmap("fbm", "beta", "Beta"),
                    body: String::new(),
                    unknown: rdm_core::document::UnknownKeys::default(),
                },
                Vec::new(),
            ),
        ];
        let output = format_roadmap_list_md(&entries);
        assert!(output.contains("## Roadmaps"));
        assert!(output.contains("| Slug |"));
        assert!(output.contains("|---"));
        assert!(output.contains("| alpha | Alpha | 1/2 done |"));
        assert!(output.contains("| beta | Beta | no phases |"));
    }

    #[test]
    fn roadmap_list_md_empty() {
        let output = format_roadmap_list_md(&[]);
        assert_eq!(output, "No roadmaps found.\n");
    }

    #[test]
    fn phase_detail_md_with_completed() {
        let doc = make_phase_doc(1, "Core", PhaseStatus::Done);
        let output = format_phase_detail_md("phase-1-core", &doc, None);
        assert!(output.contains("# Phase 1: Core"));
        assert!(output.contains("- **Stem:** phase-1-core"));
        assert!(output.contains("- **Status:** done"));
        assert!(output.contains("- **Completed:** 2026-03-14"));
    }

    #[test]
    fn phase_detail_md_without_completed() {
        let doc = make_phase_doc(2, "Service", PhaseStatus::NotStarted);
        let output = format_phase_detail_md("phase-2-service", &doc, None);
        assert!(output.contains("- **Status:** not-started"));
        assert!(!output.contains("- **Completed:**"));
    }

    #[test]
    fn phase_detail_md_with_body() {
        let mut doc = make_phase_doc(1, "Core", PhaseStatus::InProgress);
        doc.body = "Implementation details.\n".to_string();
        let output = format_phase_detail_md("phase-1-core", &doc, None);
        assert!(output.contains("Implementation details."));
    }

    #[test]
    fn phase_detail_md_with_tags() {
        let mut doc = make_phase_doc(1, "Core", PhaseStatus::NotStarted);
        doc.frontmatter.tags = Some(vec!["infra".to_string(), "search".to_string()]);
        let output = format_phase_detail_md("phase-1-core", &doc, None);
        assert!(output.contains("- **Tags:** infra, search"));
    }

    #[test]
    fn phase_detail_md_without_tags_omits_line() {
        let doc = make_phase_doc(1, "Core", PhaseStatus::NotStarted);
        let output = format_phase_detail_md("phase-1-core", &doc, None);
        assert!(!output.contains("**Tags:**"));
    }

    #[test]
    fn phase_list_md_with_entries() {
        let phases = vec![
            (
                "phase-1-core".to_string(),
                make_phase_doc(1, "Core", PhaseStatus::Done),
            ),
            (
                "phase-2-service".to_string(),
                make_phase_doc(2, "Service", PhaseStatus::InProgress),
            ),
        ];
        let output = format_phase_list_md(&phases);
        assert!(output.contains("## Phases"));
        assert!(output.contains("|---:"));
        assert!(output.contains("| 1 | Core | done | - | - | phase-1-core |"));
        assert!(output.contains("| 2 | Service | in-progress | - | - | phase-2-service |"));
    }

    #[test]
    fn phase_list_md_empty() {
        let output = format_phase_list_md(&[]);
        assert_eq!(output, "No phases yet.\n");
    }

    #[test]
    fn roadmap_summary_omits_cli_hint() {
        // CLI hint vocabulary now lives in the CLI command layer, not core.
        let doc = make_roadmap_doc("fbm", "two-way", "Two-Way Players");
        let phases = vec![(
            "phase-1-core".to_string(),
            make_phase_doc(1, "Core", PhaseStatus::InProgress),
        )];
        assert!(!format_roadmap_summary(&doc, &phases, None).contains("Hint:"));
        assert!(!format_roadmap_summary_md(&doc, &phases, None).contains("Hint:"));
    }

    #[test]
    fn phase_detail_omits_cli_nav() {
        // Prev/Next nav vocabulary now lives in the CLI command layer, not core.
        let doc = make_phase_doc(2, "Service", PhaseStatus::InProgress);
        assert!(!format_phase_detail("phase-2-service", &doc, None).contains("Prev:"));
        assert!(!format_phase_detail("phase-2-service", &doc, None).contains("Next:"));
        assert!(!format_phase_detail_md("phase-2-service", &doc, None).contains("Prev:"));
    }

    fn make_plan_doc(
        slug: &str,
        title: &str,
        status: PlanStatus,
        implements: ItemRef,
        supersedes: Option<ItemRef>,
    ) -> Document<Plan> {
        Document {
            frontmatter: Plan {
                project: "fbm".to_string(),
                plan: slug.to_string(),
                title: title.to_string(),
                implements,
                supersedes,
                status,
                created: NaiveDate::from_ymd_opt(2026, 3, 15).unwrap(),
                updated: NaiveDate::from_ymd_opt(2026, 3, 16).unwrap(),
            },
            body: "Plan body.".to_string(),
            unknown: rdm_core::document::UnknownKeys::default(),
        }
    }

    #[test]
    fn phase_detail_md_with_plans_adds_a_plans_bullet_only_when_populated() {
        let doc = make_phase_doc(1, "Design", PhaseStatus::InProgress);
        let empty = format_phase_detail_md_with_plans("phase-1-design", &doc, None, &[]);
        assert!(!empty.contains("**Plans:**"), "{empty}");
        // With no plans the output must match the plain markdown formatter.
        assert_eq!(empty, format_phase_detail_md("phase-1-design", &doc, None));

        let plans = vec![(
            "design-auth".to_string(),
            make_plan_doc(
                "design-auth",
                "Design auth",
                PlanStatus::Approved,
                ItemRef::Phase {
                    roadmap: "auth".to_string(),
                    stem: "phase-1-design".to_string(),
                },
                None,
            ),
        )];
        let populated = format_phase_detail_md_with_plans("phase-1-design", &doc, None, &plans);
        assert!(
            populated.contains("- **Plans:** design-auth (approved)"),
            "{populated}"
        );
    }
}
