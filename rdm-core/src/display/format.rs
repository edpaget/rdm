/// Terminal and Markdown formatting functions for roadmaps, phases, tasks, and
/// search results.
///
/// Pure functions — no I/O. Each view has a single `build_<view>` builder that
/// constructs an [`ast::Document`], parameterized by a [`RenderFlavor`]; the
/// public `format_<view>` / `format_<view>_md` entry points are thin wrappers
/// that pick the flavor and render to a string.
use crate::anchor::{Resolution, ResolvedComment};
use crate::ast;
use crate::display::truncate_snippet;
use crate::document::Document;
use crate::model::{Anchor, Phase, Plan, Review, Roadmap, Run, RunRound, RunUnit, Task};
use crate::search::SearchResult;

/// A roadmap document paired with its phases (stem + phase document).
pub type RoadmapWithPhases = (Document<Roadmap>, Vec<(String, Document<Phase>)>);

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
fn first_col_right(flavor: RenderFlavor) -> Vec<ast::Alignment> {
    match flavor {
        RenderFlavor::Markdown => vec![ast::Alignment::Right],
        RenderFlavor::Terminal => vec![],
    }
}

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

/// Renders a recorded gate override as the single line both the phase and task
/// detail views show: `<reason> (by <actor>, <date>)`.
///
/// Kept as one function so the two views (and the markdown/terminal flavors of
/// each) can never drift into describing an audited bypass differently.
fn gate_override_label(o: &crate::model::GateOverride) -> String {
    format!("{} (by {}, {})", o.reason, o.actor, o.at)
}

/// Renders a `Plans:` metadata value — `slug (status)`, comma-joined — or
/// `None` when nothing implements the item, so the line is omitted entirely
/// rather than rendered empty.
fn plans_label(plans: &[(String, Document<Plan>)]) -> Option<String> {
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

/// Returns whether `tags` holds at least one tag.
///
/// Used to decide whether a list view gains a `Tags` column at all: the column
/// is omitted entirely when no listed item is tagged, so untagged plan repos
/// keep their existing output shape.
fn has_tags(tags: &Option<Vec<String>>) -> bool {
    tags.as_ref().is_some_and(|t| !t.is_empty())
}

/// Renders a tag list as a comma-space joined cell (`bug, ui`); absent or
/// empty tags render as the empty string.
fn join_tags(tags: Option<&[String]>) -> String {
    tags.map(|t| t.join(", ")).unwrap_or_default()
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
/// [`roadmap_progress_label`](crate::display::roadmap_progress_label).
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
                    let progress = crate::display::roadmap_progress_label(done, phases.len());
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

/// Builds a single task detail document.
fn build_task_detail(
    slug: &str,
    doc: &Document<Task>,
    revision: Option<&str>,
    plans: &[(String, Document<Plan>)],
    flavor: RenderFlavor,
) -> ast::Document {
    let fm = &doc.frontmatter;
    let mut d = ast::Document::new();
    d.heading(1, &fm.title);
    d.push(ast::Block::BlankLine);

    match flavor {
        RenderFlavor::Markdown => {
            let mut items = vec![meta_bullet("Slug", slug)];
            if let Some(sha) = revision {
                items.push(meta_bullet("Revision", sha));
            }
            items.push(meta_bullet("Status", &fm.status.to_string()));
            items.push(meta_bullet("Priority", &fm.priority.to_string()));
            items.push(meta_bullet("Created", &fm.created.to_string()));
            if let Some(completed) = &fm.completed {
                items.push(meta_bullet("Completed", &completed.to_string()));
            }
            if let Some(commit) = &fm.commit {
                items.push(meta_bullet("Commit", commit));
            }
            if let Some(reason) = &fm.close_reason {
                items.push(meta_bullet("Close reason", reason));
            }
            if let Some(o) = &fm.gate_override {
                items.push(meta_bullet("Gate override", &gate_override_label(o)));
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
            d.paragraph(&format!("Slug: {slug}"));
            if let Some(sha) = revision {
                d.paragraph(&format!("Revision: {sha}"));
            }
            d.paragraph(&format!("Status: {}", fm.status));
            d.paragraph(&format!("Priority: {}", fm.priority));
            d.paragraph(&format!("Created: {}", fm.created));
            if let Some(completed) = &fm.completed {
                d.paragraph(&format!("Completed: {completed}"));
            }
            if let Some(commit) = &fm.commit {
                d.paragraph(&format!("Commit: {commit}"));
            }
            if let Some(reason) = &fm.close_reason {
                d.paragraph(&format!("Close reason: {reason}"));
            }
            if let Some(o) = &fm.gate_override {
                d.paragraph(&format!("Gate override: {}", gate_override_label(o)));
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

/// Formats a single task detail view.
///
/// When `revision` is `Some`, a `Revision: <sha>` line is rendered near
/// the top of the output to signal a historical view.
pub fn format_task_detail(slug: &str, doc: &Document<Task>, revision: Option<&str>) -> String {
    build_task_detail(slug, doc, revision, &[], RenderFlavor::Terminal).to_string()
}

/// [`format_task_detail`] with the implementation plans that implement this
/// task rendered as a `Plans:` metadata line.
///
/// The plan list always reflects **current** state, even under a historical
/// `revision` — only the body is read at a past SHA.
#[must_use]
pub fn format_task_detail_with_plans(
    slug: &str,
    doc: &Document<Task>,
    revision: Option<&str>,
    plans: &[(String, Document<Plan>)],
) -> String {
    build_task_detail(slug, doc, revision, plans, RenderFlavor::Terminal).to_string()
}

/// Formats a single task detail as Markdown with heading, bullet metadata, and body.
///
/// When `revision` is `Some`, a `- **Revision:** <sha>` bullet is rendered
/// near the top of the output to signal a historical view.
#[must_use]
pub fn format_task_detail_md(slug: &str, doc: &Document<Task>, revision: Option<&str>) -> String {
    build_task_detail(slug, doc, revision, &[], RenderFlavor::Markdown).to_string()
}

/// [`format_task_detail_md`] with a `- **Plans:**` bullet. See
/// [`format_task_detail_with_plans`] for the current-state caveat.
#[must_use]
pub fn format_task_detail_md_with_plans(
    slug: &str,
    doc: &Document<Task>,
    revision: Option<&str>,
    plans: &[(String, Document<Plan>)],
) -> String {
    build_task_detail(slug, doc, revision, plans, RenderFlavor::Markdown).to_string()
}

/// Builds a task list document (table of slug, title, status, priority).
///
/// Both flavors share this one table. A trailing `Tags` column is appended
/// after `Priority` only when at least one listed task carries a non-empty tag
/// list; cells are comma-space joined (`bug, ui`) and untagged rows render an
/// empty cell. The existing column order is never disturbed.
fn build_task_list(tasks: &[(String, Document<Task>)], flavor: RenderFlavor) -> ast::Document {
    let mut d = ast::Document::new();
    if tasks.is_empty() {
        d.paragraph("No tasks found.");
        return d;
    }
    if flavor == RenderFlavor::Markdown {
        d.heading(2, "Tasks");
        d.push(ast::Block::BlankLine);
    }
    let show_tags = tasks.iter().any(|(_, td)| has_tags(&td.frontmatter.tags));
    let rows = tasks
        .iter()
        .map(|(slug, td)| {
            let fm = &td.frontmatter;
            let mut row = vec![
                vec![ast::Inline::Text(slug.clone())],
                vec![ast::Inline::Text(fm.title.clone())],
                vec![ast::Inline::Text(fm.status.to_string())],
                vec![ast::Inline::Text(fm.priority.to_string())],
            ];
            if show_tags {
                row.push(vec![ast::Inline::Text(join_tags(fm.tags.as_deref()))]);
            }
            row
        })
        .collect();
    let mut headers = vec!["Slug", "Title", "Status", "Priority"];
    if show_tags {
        headers.push("Tags");
    }
    d.push(ast::Block::Table {
        headers: header_cells(&headers),
        rows,
        aligns: vec![],
    });
    d
}

/// Formats a list of tasks as a table with slug, title, status, and priority columns.
pub fn format_task_list(tasks: &[(String, Document<Task>)]) -> String {
    build_task_list(tasks, RenderFlavor::Terminal).to_string()
}

/// Formats a list of tasks as a Markdown table.
#[must_use]
pub fn format_task_list_md(tasks: &[(String, Document<Task>)]) -> String {
    build_task_list(tasks, RenderFlavor::Markdown).to_string()
}

/// Builds a single plan detail document.
///
/// `reviews` is the list of reviews targeting the plan, rendered as a
/// `Reviews:` metadata line (omitted when empty), plus a separate `Change
/// reviews:` line for the code reviews implementing this plan — the two
/// lists answer different questions and are never merged.
fn build_plan_detail(
    slug: &str,
    doc: &Document<Plan>,
    revision: Option<&str>,
    reviews: &[(String, Document<Review>)],
    change_reviews: &[(String, Document<Review>)],
    flavor: RenderFlavor,
) -> ast::Document {
    let fm = &doc.frontmatter;
    let mut d = ast::Document::new();
    d.heading(1, &fm.title);
    d.push(ast::Block::BlankLine);

    let implements = format!("rdm:{}", fm.implements.label());
    let supersedes = fm.supersedes.as_ref().map(|r| format!("rdm:{}", r.label()));
    let change_reviews_label = reviews_label(change_reviews);
    let reviews_label = reviews_label(reviews);

    match flavor {
        RenderFlavor::Markdown => {
            let mut items = vec![meta_bullet("Slug", slug)];
            if let Some(sha) = revision {
                items.push(meta_bullet("Revision", sha));
            }
            items.push(meta_bullet("Status", &fm.status.to_string()));
            items.push(meta_bullet("Implements", &implements));
            if let Some(sup) = &supersedes {
                items.push(meta_bullet("Supersedes", sup));
            }
            items.push(meta_bullet("Created", &fm.created.to_string()));
            items.push(meta_bullet("Updated", &fm.updated.to_string()));
            if let Some(label) = &reviews_label {
                items.push(meta_bullet("Reviews", label));
            }
            if let Some(label) = &change_reviews_label {
                items.push(meta_bullet("Change reviews", label));
            }
            d.push(ast::Block::UnorderedList { items });
        }
        RenderFlavor::Terminal => {
            d.paragraph(&format!("Slug: {slug}"));
            if let Some(sha) = revision {
                d.paragraph(&format!("Revision: {sha}"));
            }
            d.paragraph(&format!("Status: {}", fm.status));
            d.paragraph(&format!("Implements: {implements}"));
            if let Some(sup) = &supersedes {
                d.paragraph(&format!("Supersedes: {sup}"));
            }
            d.paragraph(&format!("Created: {}", fm.created));
            d.paragraph(&format!("Updated: {}", fm.updated));
            if let Some(label) = &reviews_label {
                d.paragraph(&format!("Reviews: {label}"));
            }
            if let Some(label) = &change_reviews_label {
                d.paragraph(&format!("Change reviews: {label}"));
            }
        }
    }

    if !doc.body.is_empty() {
        d.push(ast::Block::BlankLine);
        d.raw(&doc.body);
    }

    d
}

/// Renders a `Reviews:`/`Change reviews:` metadata value — `id
/// (state[/verdict])`, comma-joined — or `None` when the list is empty.
fn reviews_label(reviews: &[(String, Document<Review>)]) -> Option<String> {
    if reviews.is_empty() {
        return None;
    }
    Some(
        reviews
            .iter()
            .map(|(id, rd)| match rd.frontmatter.verdict {
                Some(v) => format!("{id} ({}/{v})", rd.frontmatter.state),
                None => format!("{id} ({})", rd.frontmatter.state),
            })
            .collect::<Vec<_>>()
            .join(", "),
    )
}

/// Formats a single plan detail view.
#[must_use]
pub fn format_plan_detail(
    slug: &str,
    doc: &Document<Plan>,
    revision: Option<&str>,
    reviews: &[(String, Document<Review>)],
    change_reviews: &[(String, Document<Review>)],
) -> String {
    build_plan_detail(
        slug,
        doc,
        revision,
        reviews,
        change_reviews,
        RenderFlavor::Terminal,
    )
    .to_string()
}

/// Formats a single plan detail as Markdown with heading, bullet metadata,
/// and body.
#[must_use]
pub fn format_plan_detail_md(
    slug: &str,
    doc: &Document<Plan>,
    revision: Option<&str>,
    reviews: &[(String, Document<Review>)],
    change_reviews: &[(String, Document<Review>)],
) -> String {
    build_plan_detail(
        slug,
        doc,
        revision,
        reviews,
        change_reviews,
        RenderFlavor::Markdown,
    )
    .to_string()
}

/// Builds a plan list document (table of slug, title, status, implements).
fn build_plan_list(plans: &[(String, Document<Plan>)], flavor: RenderFlavor) -> ast::Document {
    let mut d = ast::Document::new();
    if plans.is_empty() {
        d.paragraph("No plans found.");
        return d;
    }
    if flavor == RenderFlavor::Markdown {
        d.heading(2, "Plans");
        d.push(ast::Block::BlankLine);
    }
    let rows = plans
        .iter()
        .map(|(slug, pd)| {
            let fm = &pd.frontmatter;
            vec![
                vec![ast::Inline::Text(slug.clone())],
                vec![ast::Inline::Text(fm.title.clone())],
                vec![ast::Inline::Text(fm.status.to_string())],
                vec![ast::Inline::Text(format!("rdm:{}", fm.implements.label()))],
            ]
        })
        .collect();
    d.push(ast::Block::Table {
        headers: header_cells(&["Slug", "Title", "Status", "Implements"]),
        rows,
        aligns: vec![],
    });
    d
}

/// Formats a list of plans as a table with slug, title, status, and
/// implements columns.
#[must_use]
pub fn format_plan_list(plans: &[(String, Document<Plan>)]) -> String {
    build_plan_list(plans, RenderFlavor::Terminal).to_string()
}

/// Formats a list of plans as a Markdown table under a `## Plans` heading.
#[must_use]
pub fn format_plan_list_md(plans: &[(String, Document<Plan>)]) -> String {
    build_plan_list(plans, RenderFlavor::Markdown).to_string()
}

/// Renders a run timestamp as RFC 3339 with millisecond precision.
fn run_time(at: chrono::DateTime<chrono::Utc>) -> String {
    at.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

/// One unit entry as a single line: `<unit> (attempt N): <start> → <end> — <outcome>`,
/// or `… → — incomplete` for a unit that never ended.
fn run_unit_line(u: &RunUnit) -> String {
    match (u.ended, u.outcome.as_deref()) {
        (Some(ended), outcome) => format!(
            "{} (attempt {}): {} → {} — {}",
            u.unit,
            u.attempt,
            run_time(u.started),
            run_time(ended),
            outcome.unwrap_or("(no outcome)")
        ),
        (None, _) => format!(
            "{} (attempt {}): {} → — incomplete",
            u.unit,
            u.attempt,
            run_time(u.started)
        ),
    }
}

/// One round entry as a single line:
/// `round <n> <step>: <model> @ <effort>`, suffixed with
/// ` (provider: <p>)` when the entry names a provider.
fn run_round_line(r: &RunRound) -> String {
    let mut line = format!("round {} {}: {} @ {}", r.round, r.step, r.model, r.effort);
    if let Some(provider) = &r.provider {
        line.push_str(&format!(" (provider: {provider})"));
    }
    line
}

/// Builds a run detail document: header fields, then one line per unit,
/// each followed by its round entries (indented in the terminal; in
/// Markdown, follow-on bullets prefixed with the unit's label).
fn build_run_detail(doc: &Document<Run>, flavor: RenderFlavor) -> ast::Document {
    let fm = &doc.frontmatter;
    let mut d = ast::Document::new();
    let status = if fm.is_complete() {
        fm.status.to_string()
    } else {
        format!("{} — incomplete (never closed)", fm.status)
    };
    let session = fm
        .session_uuid
        .clone()
        .unwrap_or_else(|| "none (cannot be joined to spend)".to_string());
    let mut fields: Vec<(&str, String)> = vec![
        ("Run", fm.id.clone()),
        ("Driver", fm.driver.to_string()),
        ("Target", fm.target.label()),
        ("Session", session),
    ];
    if let Some(args) = &fm.args {
        fields.push(("Args", args.clone()));
    }
    fields.push(("Status", status));
    fields.push(("Started", run_time(fm.started)));
    if let Some(ended) = fm.ended {
        fields.push(("Ended", run_time(ended)));
    }
    if let Some(reason) = &fm.stop_reason {
        fields.push(("Stop reason", reason.clone()));
    }
    let units: Vec<String> = fm.units.iter().map(run_unit_line).collect();
    let rounds: Vec<Vec<String>> = fm
        .units
        .iter()
        .map(|u| u.rounds.iter().map(run_round_line).collect())
        .collect();
    match flavor {
        RenderFlavor::Markdown => {
            d.heading(2, &format!("Run {}", fm.id));
            d.push(ast::Block::BlankLine);
            d.push(ast::Block::UnorderedList {
                items: fields
                    .iter()
                    .skip(1)
                    .map(|(label, value)| meta_bullet(label, value))
                    .collect(),
            });
            d.push(ast::Block::BlankLine);
            d.heading(3, "Units");
            d.push(ast::Block::BlankLine);
            if units.is_empty() {
                d.paragraph("No units.");
            } else {
                let mut items = Vec::new();
                for ((line, unit), unit_rounds) in units.iter().zip(&fm.units).zip(&rounds) {
                    items.push(vec![ast::Inline::text(line)]);
                    for round in unit_rounds {
                        items.push(vec![ast::Inline::text(&format!(
                            "{} (attempt {}) {round}",
                            unit.unit, unit.attempt
                        ))]);
                    }
                }
                d.push(ast::Block::UnorderedList { items });
            }
        }
        RenderFlavor::Terminal => {
            let mut out = String::new();
            for (label, value) in &fields {
                out.push_str(&format!("{label}: {value}\n"));
            }
            if units.is_empty() {
                out.push_str("Units: none\n");
            } else {
                out.push_str("Units:\n");
                for (u, unit_rounds) in units.iter().zip(&rounds) {
                    out.push_str(&format!("  {u}\n"));
                    for round in unit_rounds {
                        out.push_str(&format!("    {round}\n"));
                    }
                }
            }
            d.raw(&out);
        }
    }
    d
}

/// Formats a run record for the terminal: header fields (an `open` run is
/// labelled incomplete), then one line per unit with its attempt, window and
/// outcome.
#[must_use]
pub fn format_run_detail(doc: &Document<Run>) -> String {
    build_run_detail(doc, RenderFlavor::Terminal).to_string()
}

/// Formats a run record as Markdown: bullet metadata and a unit list.
#[must_use]
pub fn format_run_detail_md(doc: &Document<Run>) -> String {
    build_run_detail(doc, RenderFlavor::Markdown).to_string()
}

/// Builds a run list document (table of id, driver, target, status,
/// started, unit count).
fn build_run_list(runs: &[(String, Document<Run>)], flavor: RenderFlavor) -> ast::Document {
    let mut d = ast::Document::new();
    if runs.is_empty() {
        d.paragraph("No runs found.");
        return d;
    }
    if flavor == RenderFlavor::Markdown {
        d.heading(2, "Runs");
        d.push(ast::Block::BlankLine);
    }
    let rows = runs
        .iter()
        .map(|(id, rd)| {
            let fm = &rd.frontmatter;
            vec![
                vec![ast::Inline::Text(id.clone())],
                vec![ast::Inline::Text(fm.driver.to_string())],
                vec![ast::Inline::Text(fm.target.label())],
                vec![ast::Inline::Text(fm.status_label())],
                vec![ast::Inline::Text(run_time(fm.started))],
                vec![ast::Inline::Text(fm.units.len().to_string())],
            ]
        })
        .collect();
    d.push(ast::Block::Table {
        headers: header_cells(&["ID", "Driver", "Target", "Status", "Started", "Units"]),
        rows,
        aligns: vec![],
    });
    d
}

/// Formats a list of runs as a table; an `open` run's status reads
/// `open (incomplete)`.
#[must_use]
pub fn format_run_list(runs: &[(String, Document<Run>)]) -> String {
    build_run_list(runs, RenderFlavor::Terminal).to_string()
}

/// Formats a list of runs as a Markdown table under a `## Runs` heading.
#[must_use]
pub fn format_run_list_md(runs: &[(String, Document<Run>)]) -> String {
    build_run_list(runs, RenderFlavor::Markdown).to_string()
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

/// Builds a search results document.
///
/// The terminal flavor renders an empty document for no results (the CLI prints
/// nothing); the Markdown flavor renders a `No results found.` line.
fn build_search_results(results: &[SearchResult], flavor: RenderFlavor) -> ast::Document {
    let mut d = ast::Document::new();
    if results.is_empty() {
        if flavor == RenderFlavor::Markdown {
            d.paragraph("No results found.");
        }
        return d;
    }
    if flavor == RenderFlavor::Markdown {
        d.heading(2, "Search Results");
        d.push(ast::Block::BlankLine);
    }
    let rows = results
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let snippet = truncate_snippet(&r.snippet, 40);
            vec![
                vec![ast::Inline::Text((i + 1).to_string())],
                vec![ast::Inline::Text(r.kind.to_string())],
                vec![ast::Inline::Text(r.title.clone())],
                vec![ast::Inline::Text(r.identifier.clone())],
                vec![ast::Inline::Text(snippet)],
            ]
        })
        .collect();
    d.push(ast::Block::Table {
        headers: header_cells(&["#", "Type", "Title", "Identifier", "Snippet"]),
        rows,
        aligns: first_col_right(flavor),
    });
    d
}

/// Formats search results as a ranked text table.
#[must_use]
pub fn format_search_results(results: &[SearchResult]) -> String {
    build_search_results(results, RenderFlavor::Terminal).to_string()
}

/// Formats search results as a Markdown table.
#[must_use]
pub fn format_search_results_md(results: &[SearchResult]) -> String {
    build_search_results(results, RenderFlavor::Markdown).to_string()
}

/// The human label for a line-range anchor's range — `line 3` or
/// `lines 3-5` — or `None` for any other anchor kind.
///
/// Shared by the CLI's review renderers and rdm-server's Reviews section so
/// a line-anchored comment reads the same everywhere.
///
/// # Examples
///
/// ```
/// use rdm_core::display::anchor_line_label;
/// use rdm_core::model::Anchor;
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

/// Renders a document body with each line prefixed by its 1-based number —
/// the numbering `rdm review comment --line` resolves against.
///
/// Lines come from [`crate::anchor::body_lines`], so line `N` here is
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
    for (i, range) in crate::anchor::body_lines(body).into_iter().enumerate() {
        out.push_str(&format!("{:>6}\t{}\n", i + 1, &body[range]));
    }
    out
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
            if let crate::model::ReviewTarget::Change {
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
            if let crate::model::ReviewTarget::Change {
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
                && let crate::model::ReviewTarget::Change { head, .. } = &fm.target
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

// ---------------------------------------------------------------------------
// Link formatters
// ---------------------------------------------------------------------------

/// Renders a [`ReferringDoc`](crate::ops::links::ReferringDoc) in the same `<kind>/<id>`
/// syntax [`ReviewTarget::label`](crate::model::ReviewTarget::label) uses
/// for the four variants it shares with [`ItemRef`](crate::item_ref::ItemRef),
/// plus a review-specific rendering distinguishing a whole-review summary
/// from one of its comments.
fn format_doc_ref(doc_ref: &crate::ops::links::ReferringDoc) -> String {
    use crate::ops::links::ReferringDoc;
    match doc_ref {
        ReferringDoc::Roadmap { roadmap } => format!("roadmap/{roadmap}"),
        ReferringDoc::Phase { roadmap, stem } => format!("phase/{roadmap}/{stem}"),
        ReferringDoc::Task { slug } => format!("task/{slug}"),
        ReferringDoc::Plan { slug } => format!("plan/{slug}"),
        ReferringDoc::Review { id, comment: None } => format!("review/{id}"),
        ReferringDoc::Review {
            id,
            comment: Some(n),
        } => format!("review/{id}#comment-{n}"),
    }
}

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
            format_doc_ref(&entry.document),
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
    use crate::comment_target::TargetReason;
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
            format_doc_ref(&annotation.document),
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
                    format_doc_ref(&c.document),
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
                format_doc_ref(&d.document),
                d.uri,
                d.target
            ));
        }
        for diag in &report.diagnostics {
            out.push_str(&format!(
                "parse error in {}: '{}' — {}\n",
                format_doc_ref(&diag.document),
                diag.uri,
                diag.error
            ));
        }
        for m in &report.missing_at_rev {
            out.push_str(&format!(
                "missing at rev in {}: {}@{} does not exist at that revision\n",
                format_doc_ref(&m.document),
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
    use crate::item_ref::ItemRef;
    use crate::model::{PhaseStatus, PlanStatus, Priority, TaskStatus};
    use chrono::{DateTime, NaiveDate};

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
            unknown: crate::document::UnknownKeys::default(),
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
            unknown: crate::document::UnknownKeys::default(),
        }
    }

    fn make_task_doc(
        title: &str,
        status: TaskStatus,
        priority: Priority,
        tags: Option<Vec<String>>,
    ) -> Document<Task> {
        Document {
            frontmatter: Task {
                project: "fbm".to_string(),
                title: title.to_string(),
                status,
                priority,
                created: NaiveDate::from_ymd_opt(2026, 3, 15).unwrap(),
                tags,
                completed: None,
                commit: None,
                review_sha: None,
                review_branch: None,
                started_head: None,
                close_reason: None,
                gate_override: None,
            },
            body: String::new(),
            unknown: crate::document::UnknownKeys::default(),
        }
    }

    fn make_roadmap_doc_tagged(slug: &str, tags: Option<Vec<String>>) -> Document<Roadmap> {
        let mut doc = make_roadmap_doc("fbm", slug, slug);
        doc.frontmatter.tags = tags;
        doc
    }

    #[test]
    fn task_list_omits_tags_column_when_no_tags() {
        let tasks = vec![(
            "plain".to_string(),
            make_task_doc("Plain", TaskStatus::Open, Priority::Medium, None),
        )];
        let out = format_task_list(&tasks);
        assert!(!out.contains("Tags"), "unexpected Tags column in:\n{out}");
        let md = format_task_list_md(&tasks);
        assert!(!md.contains("Tags"), "unexpected Tags column in:\n{md}");
    }

    #[test]
    fn task_list_shows_tags_column_when_any_row_tagged() {
        let tasks = vec![
            (
                "tagged".to_string(),
                make_task_doc(
                    "Tagged",
                    TaskStatus::Open,
                    Priority::Medium,
                    Some(vec!["bug".to_string(), "ui".to_string()]),
                ),
            ),
            (
                "plain".to_string(),
                make_task_doc("Plain", TaskStatus::Open, Priority::Medium, None),
            ),
        ];
        for out in [format_task_list(&tasks), format_task_list_md(&tasks)] {
            assert!(out.contains("Tags"), "missing Tags column in:\n{out}");
            assert!(out.contains("bug, ui"), "missing joined tags in:\n{out}");
        }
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
        doc.frontmatter.difficulty = Some(crate::model::Difficulty::Hard);
        doc.frontmatter.model = Some(crate::model::ModelTier::Large);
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
        core.frontmatter.difficulty = Some(crate::model::Difficulty::Easy);
        core.frontmatter.model = Some(crate::model::ModelTier::Small);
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
                    unknown: crate::document::UnknownKeys::default(),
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
                    unknown: crate::document::UnknownKeys::default(),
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

    #[test]
    fn task_detail_basic() {
        let doc = make_task_doc("Fix the bug", TaskStatus::Open, Priority::High, None);
        let output = format_task_detail("fix-bug", &doc, None);
        assert!(output.contains("# Fix the bug"));
        assert!(output.contains("Slug: fix-bug"));
        assert!(output.contains("Status: open"));
        assert!(output.contains("Priority: high"));
        assert!(output.contains("Created: 2026-03-15"));
        assert!(!output.contains("Tags:"));
    }

    #[test]
    fn task_detail_with_tags() {
        let doc = make_task_doc(
            "Fix",
            TaskStatus::Open,
            Priority::Low,
            Some(vec!["bug".to_string(), "urgent".to_string()]),
        );
        let output = format_task_detail("fix", &doc, None);
        assert!(output.contains("Tags: bug, urgent"));
    }

    #[test]
    fn task_detail_with_body() {
        let mut doc = make_task_doc("Fix", TaskStatus::Open, Priority::Low, None);
        doc.body = "Some details.\n".to_string();
        let output = format_task_detail("fix", &doc, None);
        assert!(output.contains("Some details."));
    }

    #[test]
    fn task_list_with_entries() {
        let tasks = vec![
            (
                "fix-bug".to_string(),
                make_task_doc("Fix Bug", TaskStatus::Open, Priority::High, None),
            ),
            (
                "add-feature".to_string(),
                make_task_doc(
                    "Add Feature",
                    TaskStatus::InProgress,
                    Priority::Medium,
                    None,
                ),
            ),
        ];
        let output = format_task_list(&tasks);
        assert!(output.contains("| Slug | Title | Status | Priority |"));
        assert!(output.contains("| fix-bug | Fix Bug | open | high |"));
        assert!(output.contains("| add-feature | Add Feature | in-progress | medium |"));
    }

    #[test]
    fn task_list_empty() {
        let output = format_task_list(&[]);
        assert_eq!(output, "No tasks found.\n");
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
                    unknown: crate::document::UnknownKeys::default(),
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
                    unknown: crate::document::UnknownKeys::default(),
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
    fn task_detail_md_basic() {
        let doc = make_task_doc("Fix the bug", TaskStatus::Open, Priority::High, None);
        let output = format_task_detail_md("fix-bug", &doc, None);
        assert!(output.contains("# Fix the bug"));
        assert!(output.contains("- **Slug:** fix-bug"));
        assert!(output.contains("- **Status:** open"));
        assert!(output.contains("- **Priority:** high"));
        assert!(output.contains("- **Created:** 2026-03-15"));
        assert!(!output.contains("- **Tags:**"));
    }

    #[test]
    fn task_detail_md_with_tags() {
        let doc = make_task_doc(
            "Fix",
            TaskStatus::Open,
            Priority::Low,
            Some(vec!["bug".to_string(), "urgent".to_string()]),
        );
        let output = format_task_detail_md("fix", &doc, None);
        assert!(output.contains("- **Tags:** bug, urgent"));
    }

    #[test]
    fn task_detail_md_with_body() {
        let mut doc = make_task_doc("Fix", TaskStatus::Open, Priority::Low, None);
        doc.body = "Some details.\n".to_string();
        let output = format_task_detail_md("fix", &doc, None);
        assert!(output.contains("Some details."));
    }

    #[test]
    fn task_list_md_with_entries() {
        let tasks = vec![
            (
                "fix-bug".to_string(),
                make_task_doc("Fix Bug", TaskStatus::Open, Priority::High, None),
            ),
            (
                "add-feature".to_string(),
                make_task_doc(
                    "Add Feature",
                    TaskStatus::InProgress,
                    Priority::Medium,
                    None,
                ),
            ),
        ];
        let output = format_task_list_md(&tasks);
        assert!(output.contains("## Tasks"));
        assert!(output.contains("| Slug | Title | Status | Priority |"));
        assert!(output.contains("|---"));
        assert!(output.contains("| fix-bug | Fix Bug | open | high |"));
        assert!(output.contains("| add-feature | Add Feature | in-progress | medium |"));
    }

    #[test]
    fn task_list_md_empty() {
        let output = format_task_list_md(&[]);
        assert_eq!(output, "No tasks found.\n");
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

    #[test]
    fn search_results_md_with_results() {
        let results = vec![SearchResult {
            kind: crate::search::ItemKind::Task,
            identifier: "fix-bug".to_string(),
            project: "acme".to_string(),
            title: "Fix Bug".to_string(),
            snippet: "Fix the login bug".to_string(),
            score: 100,
            tags: None,
            status: None,
            item: None,
        }];
        let output = format_search_results_md(&results);
        assert!(output.contains("## Search Results"));
        assert!(output.contains("|---:"));
        assert!(output.contains("| 1 |"));
        assert!(output.contains("Fix Bug"));
        assert!(output.contains("fix-bug"));
    }

    #[test]
    fn search_results_md_empty() {
        let output = format_search_results_md(&[]);
        assert_eq!(output, "No results found.\n");
    }

    // -- review detail / list rendering --

    use crate::model::{
        Anchor, CommentDoc, CommentDocKind, Review, ReviewComment, ReviewCommentStatus,
        ReviewState, ReviewTarget, Verdict,
    };
    use chrono::{TimeZone, Utc};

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
            unknown: crate::document::UnknownKeys::default(),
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
            unknown: crate::document::UnknownKeys::default(),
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
        about_document.anchor_state = Some(crate::model::AnchorState::WholeDocument);
        about_document.document = Some(ItemRef::Phase {
            roadmap: "alpha".to_string(),
            stem: "phase-2-ops".to_string(),
        });
        let mut degraded = about_document.clone();
        degraded.id = 3;
        degraded.anchor_state = Some(crate::model::AnchorState::PathMissing);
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

    #[test]
    fn link_check_report_lists_diagnostics_distinctly() {
        use crate::json::{LinkCheckReportJson, LinkDiagnosticJson};
        use crate::ops::links::ReferringDoc;

        let report = LinkCheckReportJson {
            on: None,
            links_checked: 1,
            code_links_checked: 0,
            dangling: Vec::new(),
            diagnostics: vec![LinkDiagnosticJson {
                document: ReferringDoc::Task {
                    slug: "malformed".to_string(),
                },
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
        use crate::ops::links::ReferringDoc;

        let report = LinkCheckReportJson {
            on: None,
            links_checked: 1,
            code_links_checked: 0,
            commit_links_checked: 1,
            dangling: Vec::new(),
            diagnostics: Vec::new(),
            missing_at_rev: Vec::new(),
            unresolved_commits: vec![UnresolvedCommitJson {
                document: ReferringDoc::Task {
                    slug: "landed".to_string(),
                },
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
        use crate::ops::links::ReferringDoc;

        let report = LinkCheckReportJson {
            on: None,
            links_checked: 2,
            code_links_checked: 0,
            commit_links_checked: 1,
            dangling: vec![DanglingLinkJson {
                document: ReferringDoc::Task {
                    slug: "broken".to_string(),
                },
                range_start: 0,
                range_end: 30,
                uri: "rdm:task/does-not-exist".to_string(),
                target: "task/does-not-exist".to_string(),
            }],
            diagnostics: Vec::new(),
            missing_at_rev: Vec::new(),
            unresolved_commits: vec![UnresolvedCommitJson {
                document: ReferringDoc::Task {
                    slug: "landed".to_string(),
                },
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
        use crate::ops::links::ReferringDoc;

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
                document: ReferringDoc::Review {
                    id: "2026-07-01-1430-a1b2".to_string(),
                    comment: None,
                },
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
            unknown: crate::document::UnknownKeys::default(),
        }
    }

    fn make_plan_review_doc(id: &str, plan_slug: &str) -> Document<Review> {
        Document {
            frontmatter: Review {
                id: id.to_string(),
                author: "reviewer".to_string(),
                target: ReviewTarget::Item(ItemRef::Plan {
                    slug: plan_slug.to_string(),
                }),
                state: ReviewState::Submitted,
                verdict: Some(Verdict::Approve),
                created: DateTime::from_timestamp(1_770_000_000, 0).unwrap(),
                submitted: Some(DateTime::from_timestamp(1_770_000_100, 0).unwrap()),
                created_commit: None,
                comments: Vec::new(),
                implements: None,
                change_branch: None,
                follows: None,
            },
            body: String::new(),
            unknown: crate::document::UnknownKeys::default(),
        }
    }

    #[test]
    fn plan_detail_md_renders_metadata_bullets_and_body() {
        let doc = make_plan_doc(
            "design-auth",
            "Design auth",
            PlanStatus::Approved,
            ItemRef::Phase {
                roadmap: "auth".to_string(),
                stem: "phase-1-design".to_string(),
            },
            Some(ItemRef::Plan {
                slug: "design-auth-v0".to_string(),
            }),
        );
        let md = format_plan_detail_md("design-auth", &doc, None, &[], &[]);
        assert!(md.starts_with("# Design auth"), "{md}");
        assert!(md.contains("- **Slug:** design-auth"), "{md}");
        assert!(md.contains("- **Status:** approved"), "{md}");
        assert!(
            md.contains("- **Implements:** rdm:phase/auth/phase-1-design"),
            "{md}"
        );
        assert!(
            md.contains("- **Supersedes:** rdm:plan/design-auth-v0"),
            "{md}"
        );
        assert!(md.contains("- **Created:** 2026-03-15"), "{md}");
        assert!(md.contains("- **Updated:** 2026-03-16"), "{md}");
        // No reviews passed, so the bullet is omitted entirely.
        assert!(!md.contains("**Reviews:**"), "{md}");
        assert!(md.contains("Plan body."), "{md}");
    }

    #[test]
    fn plan_detail_md_omits_supersedes_and_renders_reviews() {
        let doc = make_plan_doc(
            "design-auth",
            "Design auth",
            PlanStatus::Draft,
            ItemRef::Task {
                slug: "fix-login".to_string(),
            },
            None,
        );
        let reviews = vec![(
            "2026-07-01-1430-a1b2".to_string(),
            make_plan_review_doc("2026-07-01-1430-a1b2", "design-auth"),
        )];
        let md = format_plan_detail_md("design-auth", &doc, None, &reviews, &[]);
        assert!(!md.contains("**Supersedes:**"), "{md}");
        assert!(md.contains("- **Implements:** rdm:task/fix-login"), "{md}");
        assert!(
            md.contains("- **Reviews:** 2026-07-01-1430-a1b2 (submitted/approve)"),
            "{md}"
        );
    }

    #[test]
    fn plan_detail_md_renders_change_reviews_and_implements() {
        let doc = make_plan_doc(
            "design-auth",
            "Design auth",
            PlanStatus::Approved,
            ItemRef::Phase {
                roadmap: "auth".to_string(),
                stem: "phase-1-design".to_string(),
            },
            None,
        );
        let change_reviews = vec![(
            "2026-09-01-0900-c0de".to_string(),
            make_plan_review_doc("2026-09-01-0900-c0de", "design-auth"),
        )];
        let md = format_plan_detail_md("design-auth", &doc, None, &[], &change_reviews);
        // Implements still renders correctly alongside a populated
        // change_reviews list — the two bullets coexist, they are not
        // mutually exclusive.
        assert!(
            md.contains("- **Implements:** rdm:phase/auth/phase-1-design"),
            "{md}"
        );
        assert!(
            md.contains("- **Change reviews:** 2026-09-01-0900-c0de (submitted/approve)"),
            "{md}"
        );
    }

    #[test]
    fn plan_detail_renders_revision_when_given() {
        let doc = make_plan_doc(
            "design-auth",
            "Design auth",
            PlanStatus::Draft,
            ItemRef::Task {
                slug: "fix-login".to_string(),
            },
            None,
        );
        let term = format_plan_detail("design-auth", &doc, Some("abc123"), &[], &[]);
        assert!(term.contains("Revision: abc123"), "{term}");
        let md = format_plan_detail_md("design-auth", &doc, Some("abc123"), &[], &[]);
        assert!(md.contains("**Revision:** abc123"), "{md}");
        let none = format_plan_detail("design-auth", &doc, None, &[], &[]);
        assert!(!none.contains("Revision:"), "{none}");
    }

    #[test]
    fn plan_detail_renders_change_reviews_terminal() {
        let doc = make_plan_doc(
            "design-auth",
            "Design auth",
            PlanStatus::Draft,
            ItemRef::Task {
                slug: "fix-login".to_string(),
            },
            None,
        );
        // Empty change_reviews: the line is omitted entirely.
        let empty = format_plan_detail("design-auth", &doc, None, &[], &[]);
        assert!(!empty.contains("Change reviews:"), "{empty}");

        // Non-empty change_reviews: the line renders alongside Implements.
        let change_reviews = vec![(
            "2026-09-01-0900-c0de".to_string(),
            make_plan_review_doc("2026-09-01-0900-c0de", "design-auth"),
        )];
        let non_empty = format_plan_detail("design-auth", &doc, None, &[], &change_reviews);
        assert!(
            non_empty.contains("Implements: rdm:task/fix-login"),
            "{non_empty}"
        );
        assert!(
            non_empty.contains("Change reviews: 2026-09-01-0900-c0de (submitted/approve)"),
            "{non_empty}"
        );
    }

    #[test]
    fn plan_list_md_renders_a_table_under_a_heading() {
        let plans = vec![
            (
                "design-auth".to_string(),
                make_plan_doc(
                    "design-auth",
                    "Design auth",
                    PlanStatus::Approved,
                    ItemRef::Task {
                        slug: "fix-login".to_string(),
                    },
                    None,
                ),
            ),
            (
                "design-search".to_string(),
                make_plan_doc(
                    "design-search",
                    "Design search",
                    PlanStatus::Draft,
                    ItemRef::Phase {
                        roadmap: "search".to_string(),
                        stem: "phase-2-index".to_string(),
                    },
                    None,
                ),
            ),
        ];
        let md = format_plan_list_md(&plans);
        assert!(md.contains("## Plans"), "{md}");
        // Column order must stay slug, title, status, implements.
        let header = md
            .lines()
            .find(|l| l.contains("Slug"))
            .unwrap_or_else(|| panic!("no header row in:\n{md}"));
        let cols: Vec<&str> = header.trim_matches('|').split('|').map(str::trim).collect();
        assert_eq!(cols, vec!["Slug", "Title", "Status", "Implements"], "{md}");
        assert!(md.contains("rdm:task/fix-login"), "{md}");
        assert!(md.contains("rdm:phase/search/phase-2-index"), "{md}");
        assert!(md.contains("approved"), "{md}");
        assert!(md.contains("draft"), "{md}");
    }

    #[test]
    fn plan_list_md_reports_the_empty_case() {
        let md = format_plan_list_md(&[]);
        assert!(md.contains("No plans found."), "{md}");
        assert!(!md.contains("## Plans"), "{md}");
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

    #[test]
    fn task_detail_md_with_plans_adds_a_plans_bullet_only_when_populated() {
        let doc = make_task_doc("Fix login", TaskStatus::Open, Priority::Medium, None);
        let empty = format_task_detail_md_with_plans("fix-login", &doc, None, &[]);
        assert!(!empty.contains("**Plans:**"), "{empty}");
        assert_eq!(empty, format_task_detail_md("fix-login", &doc, None));

        let plans = vec![
            (
                "design-auth".to_string(),
                make_plan_doc(
                    "design-auth",
                    "Design auth",
                    PlanStatus::Draft,
                    ItemRef::Task {
                        slug: "fix-login".to_string(),
                    },
                    None,
                ),
            ),
            (
                "design-auth-v2".to_string(),
                make_plan_doc(
                    "design-auth-v2",
                    "Design auth v2",
                    PlanStatus::Superseded,
                    ItemRef::Task {
                        slug: "fix-login".to_string(),
                    },
                    None,
                ),
            ),
        ];
        let populated = format_task_detail_md_with_plans("fix-login", &doc, None, &plans);
        assert!(
            populated.contains("- **Plans:** design-auth (draft), design-auth-v2 (superseded)"),
            "{populated}"
        );
    }

    fn sample_run_doc(status: crate::model::RunStatus) -> Document<Run> {
        use crate::model::{RunDriver, RunTarget};
        let at = |s: &str| {
            DateTime::parse_from_rfc3339(s)
                .unwrap()
                .with_timezone(&chrono::Utc)
        };
        Document {
            frontmatter: Run {
                id: "2026-09-24-1530-a1b2".to_string(),
                project: "rdm".to_string(),
                driver: RunDriver::Autopilot,
                target: RunTarget::Roadmap("alpha".to_string()),
                session_uuid: None,
                args: None,
                status,
                started: at("2026-09-24T15:30:12.345Z"),
                ended: None,
                stop_reason: None,
                units: vec![
                    RunUnit {
                        unit: "phase-1-one".to_string(),
                        attempt: 1,
                        started: at("2026-09-24T15:31:00Z"),
                        ended: Some(at("2026-09-24T15:40:00Z")),
                        outcome: Some("reviewed".to_string()),
                        rounds: vec![],
                    },
                    RunUnit {
                        unit: "phase-1-one".to_string(),
                        attempt: 2,
                        started: at("2026-09-24T15:41:00Z"),
                        ended: None,
                        outcome: None,
                        rounds: vec![],
                    },
                ],
            },
            body: String::new(),
            unknown: crate::document::UnknownKeys::default(),
        }
    }

    #[test]
    fn run_detail_labels_an_open_run_and_its_open_unit_incomplete() {
        let out = format_run_detail(&sample_run_doc(crate::model::RunStatus::Open));
        assert!(
            out.contains("Status: open — incomplete (never closed)"),
            "{out}"
        );
        assert!(
            out.contains("Session: none (cannot be joined to spend)"),
            "{out}"
        );
        assert!(
            out.contains(
                "phase-1-one (attempt 1): 2026-09-24T15:31:00.000Z → 2026-09-24T15:40:00.000Z — reviewed"
            ),
            "{out}"
        );
        assert!(
            out.contains("phase-1-one (attempt 2): 2026-09-24T15:41:00.000Z → — incomplete"),
            "{out}"
        );
        let closed = format_run_detail(&sample_run_doc(crate::model::RunStatus::Closed));
        assert!(closed.contains("Status: closed\n"), "{closed}");
    }

    #[test]
    fn run_detail_renders_round_entries_beneath_their_unit_in_both_flavors() {
        use crate::model::{Effort, RunRound, RunStatus};
        let plain = sample_run_doc(RunStatus::Open);
        let plain_terminal = format_run_detail(&plain);
        let plain_md = format_run_detail_md(&plain);
        assert_eq!(
            plain_terminal,
            "Run: 2026-09-24-1530-a1b2\n\
             Driver: autopilot\n\
             Target: roadmap/alpha\n\
             Session: none (cannot be joined to spend)\n\
             Status: open — incomplete (never closed)\n\
             Started: 2026-09-24T15:30:12.345Z\n\
             Units:\n  \
             phase-1-one (attempt 1): 2026-09-24T15:31:00.000Z → 2026-09-24T15:40:00.000Z — reviewed\n  \
             phase-1-one (attempt 2): 2026-09-24T15:41:00.000Z → — incomplete\n"
        );
        assert!(
            plain_md.ends_with(
                "### Units\n\n\
                 - phase-1-one (attempt 1): 2026-09-24T15:31:00.000Z → 2026-09-24T15:40:00.000Z — reviewed\n\
                 - phase-1-one (attempt 2): 2026-09-24T15:41:00.000Z → — incomplete\n"
            ),
            "{plain_md}"
        );

        let mut doc = plain;
        doc.frontmatter.units[1].rounds = vec![
            RunRound {
                step: "implement".to_string(),
                model: "opus".to_string(),
                effort: Effort::Medium,
                round: 0,
                provider: None,
            },
            RunRound {
                step: "implement-rework".to_string(),
                model: "fable".to_string(),
                effort: Effort::High,
                round: 1,
                provider: Some("anthropic".to_string()),
            },
        ];
        let terminal = format_run_detail(&doc);
        assert!(
            terminal.ends_with(
                "  phase-1-one (attempt 2): 2026-09-24T15:41:00.000Z → — incomplete\n    \
                 round 0 implement: opus @ medium\n    \
                 round 1 implement-rework: fable @ high (provider: anthropic)\n"
            ),
            "{terminal}"
        );
        let md = format_run_detail_md(&doc);
        assert!(
            md.ends_with(
                "- phase-1-one (attempt 2): 2026-09-24T15:41:00.000Z → — incomplete\n\
                 - phase-1-one (attempt 2) round 0 implement: opus @ medium\n\
                 - phase-1-one (attempt 2) round 1 implement-rework: fable @ high (provider: anthropic)\n"
            ),
            "{md}"
        );
    }

    #[test]
    fn run_list_marks_open_runs_incomplete() {
        let runs = vec![(
            "2026-09-24-1530-a1b2".to_string(),
            sample_run_doc(crate::model::RunStatus::Open),
        )];
        let out = format_run_list(&runs);
        assert!(out.contains("open (incomplete)"), "{out}");
        assert!(out.contains("roadmap/alpha"), "{out}");
        assert!(format_run_list_md(&runs).contains("## Runs"));
        assert!(format_run_list(&[]).contains("No runs found."));
    }

    #[test]
    fn code_annotations_format_empty_anchor_and_field_lines() {
        use crate::comment_target::{TargetLevel, TargetReason};
        use crate::link::Link;
        use crate::model::AnchorState;
        use crate::ops::links::{BacklinkRef, CodeAnnotation, ReferringDoc};

        assert_eq!(
            format_code_annotations("src/src/lib.rs", &[]),
            "src/src/lib.rs: no annotations found.\n"
        );

        let head = "a".repeat(40);
        let review = |comment| ReferringDoc::Review {
            id: "r1".to_string(),
            comment,
        };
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
}
