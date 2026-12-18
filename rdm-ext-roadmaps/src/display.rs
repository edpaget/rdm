//! Roadmap and phase rendering: `rdm list` and `rdm phase show|list` in the
//! terminal and Markdown flavors, built on [`rdm_core::display`]'s document
//! builder and the metadata helpers it shares with the other kinds' views;
//! and [`view`], the views of the roadmap and phase operations' output,
//! through which every `rdm roadmap` and `rdm phase` command prints its text
//! and markdown.

use crate::model::{Phase, Roadmap};
use rdm_core::ast;
use rdm_core::display::{
    RenderFlavor, first_col_right, gate_override_label, has_tags, header_cells, join_tags,
    meta_bullet, plans_label,
};
use rdm_core::document::Document;
use rdm_core::json::PlanRefJson;

use crate::json::roadmap_progress_label;

/// A roadmap document paired with its phases (stem + phase document).
pub type RoadmapWithPhases = (Document<Roadmap>, Vec<(String, Document<Phase>)>);

/// Builds a single phase detail document.
///
/// Shared between flavors: the optional-field presence checks and body append.
/// The metadata style branches on `flavor`. When `revision` is `Some`, a
/// revision line is rendered near the top to signal a historical view.
fn build_phase_detail(
    stem: &str,
    doc: &Document<Phase>,
    revision: Option<&str>,
    plans: &[PlanRefJson],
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
    plans: &[PlanRefJson],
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
    plans: &[PlanRefJson],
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

/// The views of the roadmap and phase operations' output (`Extension::view`): each
/// decodes the operation's JSON output and describes it in the shared
/// rendering vocabulary, which the adapter renders as text or markdown.
pub mod view {
    use chrono::{DateTime, Utc};
    use rdm_core::display::{gate_override_label, has_tags, join_tags, plans_label};
    use rdm_core::json::PlanRefJson;
    use rdm_core::model::GateOverride;
    use rdm_host::{NextStep, View};
    use serde::Deserialize;
    use serde_json::{Value, json};

    use crate::model::PhaseStatus;

    /// One phase of a roadmap, as the roadmap's output lists it.
    #[derive(Deserialize)]
    struct PhaseRow {
        number: u32,
        stem: String,
        title: String,
        status: PhaseStatus,
    }

    /// What `roadmap.show` returns — and every operation that returns the
    /// roadmap it wrote — as far as a view reads it.
    #[derive(Deserialize)]
    struct Shown {
        project: String,
        slug: String,
        title: String,
        #[serde(default)]
        done_phases: usize,
        #[serde(default)]
        phases: Vec<PhaseRow>,
        #[serde(default)]
        dependencies: Option<Vec<String>>,
        #[serde(default)]
        priority: Option<String>,
        #[serde(default)]
        tags: Option<Vec<String>>,
        #[serde(default)]
        body: String,
        #[serde(default)]
        revision: Option<String>,
    }

    /// One row of `roadmap.list`.
    #[derive(Deserialize)]
    struct Summary {
        slug: String,
        title: String,
        progress: String,
        #[serde(default)]
        priority: Option<String>,
        #[serde(default)]
        tags: Option<Vec<String>>,
    }

    /// One row of `roadmap.deps`.
    #[derive(Deserialize)]
    struct Dependent {
        slug: String,
        depends_on: Vec<String>,
    }

    fn roadmap(output: &Value) -> Result<Shown, serde_json::Error> {
        serde_json::from_value(output.clone())
    }

    /// `view` with a hint to show roadmap `slug` of `project`.
    fn show_hint(view: View, project: &str, slug: &str) -> View {
        view.hint(
            format!("show it with `rdm roadmap show {slug}`"),
            Some(NextStep {
                op: "roadmap.show".to_string(),
                input: json!({ "project": project, "slug": slug }),
            }),
        )
    }

    /// `roadmap.show`: the title, the metadata fields present, the phase
    /// table, the body when there is one, and how to show the first phase
    /// still to finish (else the first).
    ///
    /// # Errors
    ///
    /// The decode error, when `output` is not a roadmap.
    pub fn show(output: &Value) -> Result<View, serde_json::Error> {
        let roadmap = roadmap(output)?;
        let mut fields = vec![
            ("Project", roadmap.project.clone()),
            ("Slug", roadmap.slug.clone()),
        ];
        if let Some(revision) = roadmap.revision {
            fields.push(("Revision", revision));
        }
        if let Some(priority) = roadmap.priority {
            fields.push(("Priority", priority));
        }
        if has_tags(&roadmap.tags) {
            fields.push(("Tags", join_tags(roadmap.tags.as_deref())));
        }
        if let Some(dependencies) = roadmap.dependencies.filter(|deps| !deps.is_empty()) {
            fields.push(("Dependencies", dependencies.join(", ")));
        }
        if !roadmap.phases.is_empty() {
            fields.push((
                "Progress",
                format!(
                    "{}/{} phases done",
                    roadmap.done_phases,
                    roadmap.phases.len()
                ),
            ));
        }
        let rows = roadmap
            .phases
            .iter()
            .map(|phase| {
                vec![
                    phase.number.to_string(),
                    phase.title.clone(),
                    phase.status.to_string(),
                ]
            })
            .collect();
        let mut view = View::new().heading(1, roadmap.title).fields(fields).table(
            ["#", "Phase", "Status"]
                .into_iter()
                .map(str::to_string)
                .collect(),
            rows,
            Some("No phases yet.".to_string()),
        );
        if !roadmap.body.is_empty() {
            view = view.body(roadmap.body);
        }
        let next = roadmap
            .phases
            .iter()
            .find(|phase| !phase.status.is_terminal())
            .or_else(|| roadmap.phases.first());
        if let Some(phase) = next {
            view = view.hint(
                format!(
                    "rdm phase show {} --roadmap {} --project {}",
                    phase.stem, roadmap.slug, roadmap.project
                ),
                Some(NextStep {
                    op: "phase.show".to_string(),
                    input: json!({
                        "project": roadmap.project,
                        "roadmap": roadmap.slug,
                        "stem": phase.stem,
                    }),
                }),
            );
        }
        Ok(view)
    }

    /// `roadmap.list`: a table of slug, title and progress, with a priority
    /// column only when a listed roadmap has a priority and a tags column
    /// only when one is tagged.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` is not a roadmap list.
    pub fn list(output: &Value) -> Result<View, serde_json::Error> {
        let roadmaps: Vec<Summary> = serde_json::from_value(output.clone())?;
        let prioritized = roadmaps.iter().any(|roadmap| roadmap.priority.is_some());
        let tagged = roadmaps.iter().any(|roadmap| has_tags(&roadmap.tags));
        let mut columns = vec!["Roadmap", "Title", "Progress"];
        if prioritized {
            columns.push("Priority");
        }
        if tagged {
            columns.push("Tags");
        }
        let rows = roadmaps
            .into_iter()
            .map(|roadmap| {
                let mut row = vec![roadmap.slug, roadmap.title, roadmap.progress];
                if prioritized {
                    row.push(roadmap.priority.unwrap_or_default());
                }
                if tagged {
                    row.push(join_tags(roadmap.tags.as_deref()));
                }
                row
            })
            .collect();
        Ok(View::new().table(
            columns.into_iter().map(str::to_string).collect(),
            rows,
            Some("No roadmaps found.".to_string()),
        ))
    }

    /// `roadmap.deps`: one row per roadmap that depends on others.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` is not a dependency graph.
    pub fn deps(output: &Value) -> Result<View, serde_json::Error> {
        let graph: Vec<Dependent> = serde_json::from_value(output.clone())?;
        Ok(View::new().table(
            vec!["Roadmap".to_string(), "Depends on".to_string()],
            graph
                .into_iter()
                .map(|dependent| vec![dependent.slug, dependent.depends_on.join(", ")])
                .collect(),
            Some("No dependencies found.".to_string()),
        ))
    }

    /// `roadmap.create`: what was created, and how to show it.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` is not a roadmap.
    pub fn create(output: &Value) -> Result<View, serde_json::Error> {
        let roadmap = roadmap(output)?;
        let view = View::new().paragraph(format!(
            "Created roadmap '{}' in project '{}'.",
            roadmap.slug, roadmap.project
        ));
        Ok(show_hint(view, &roadmap.project, &roadmap.slug))
    }

    /// `roadmap.update`: which roadmap was updated.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` is not a roadmap.
    pub fn update(output: &Value) -> Result<View, serde_json::Error> {
        let roadmap = roadmap(output)?;
        Ok(View::new().paragraph(format!("Updated roadmap '{}'.", roadmap.slug)))
    }

    /// `roadmap.depend` and `roadmap.undepend`: what the roadmap depends on
    /// after the write.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` is not a roadmap.
    pub fn dependencies(output: &Value) -> Result<View, serde_json::Error> {
        let roadmap = roadmap(output)?;
        let on = roadmap.dependencies.unwrap_or_default();
        Ok(View::new().paragraph(if on.is_empty() {
            format!("Roadmap '{}' now depends on no roadmap.", roadmap.slug)
        } else {
            format!(
                "Roadmap '{}' now depends on: {}.",
                roadmap.slug,
                on.join(", ")
            )
        }))
    }

    /// `roadmap.split`: the new roadmap and how many phases it took, and
    /// how to show it.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` is not a roadmap.
    pub fn split(output: &Value) -> Result<View, serde_json::Error> {
        let roadmap = roadmap(output)?;
        let view = View::new().paragraph(format!(
            "Split {} phase(s) into new roadmap '{}'.",
            roadmap.phases.len(),
            roadmap.slug
        ));
        Ok(show_hint(view, &roadmap.project, &roadmap.slug))
    }

    /// `roadmap.delete`, `roadmap.archive` and `roadmap.unarchive`: `done`
    /// (`Deleted`, say) and the roadmap the operation names under `key` —
    /// `{deleted|archived|unarchived: "roadmap/<slug>"}`.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` names no document under `key`.
    pub fn moved(output: &Value, key: &str, done: &str) -> Result<View, serde_json::Error> {
        let named: String = serde_json::from_value(output[key].clone())?;
        let slug = named.strip_prefix("roadmap/").unwrap_or(&named);
        Ok(View::new().paragraph(format!("{done} roadmap '{slug}'.")))
    }

    /// What `phase.show` returns — and every operation that returns the
    /// phase it wrote — as far as a view reads it.
    #[derive(Deserialize)]
    struct ShownPhase {
        project: String,
        roadmap: String,
        stem: String,
        phase: u32,
        title: String,
        status: String,
        #[serde(default)]
        revision: Option<String>,
        #[serde(default)]
        difficulty: Option<String>,
        #[serde(default)]
        model: Option<String>,
        #[serde(default)]
        blocked_reason: Option<String>,
        #[serde(default)]
        gate_override: Option<GateOverride>,
        #[serde(default)]
        completed: Option<String>,
        #[serde(default)]
        commit: Option<String>,
        #[serde(default)]
        tags: Option<Vec<String>>,
        #[serde(default)]
        plans: Vec<PlanRefJson>,
        #[serde(default)]
        prev_phase: Option<String>,
        #[serde(default)]
        next_phase: Option<String>,
        #[serde(default)]
        body: String,
    }

    /// One row of `phase.list` and `phase.renumber`.
    #[derive(Deserialize)]
    struct PhaseSummary {
        number: u32,
        stem: String,
        title: String,
        status: String,
        #[serde(default)]
        difficulty: Option<String>,
        #[serde(default)]
        model: Option<String>,
    }

    /// One entry of `phase.history`.
    #[derive(Deserialize)]
    struct Revision {
        sha: String,
        committed_at: DateTime<Utc>,
        summary: String,
        state: String,
        #[serde(default)]
        frontmatter: Option<Value>,
    }

    fn shown_phase(output: &Value) -> Result<ShownPhase, serde_json::Error> {
        serde_json::from_value(output.clone())
    }

    /// The next step showing phase `stem` of `roadmap` in `project`.
    fn phase_step(project: &str, roadmap: &str, stem: &str) -> Option<NextStep> {
        Some(NextStep {
            op: "phase.show".to_string(),
            input: json!({ "project": project, "roadmap": roadmap, "stem": stem }),
        })
    }

    /// How to show phase `stem` of `roadmap` in `project`, for an adapter
    /// that cannot spell the next step.
    fn phase_command(project: &str, roadmap: &str, stem: &str) -> String {
        format!("rdm phase show {stem} --roadmap {roadmap} --project {project}")
    }

    /// `view` with a hint to show `phase`.
    fn phase_hint(view: View, phase: &ShownPhase) -> View {
        view.hint(
            format!(
                "show it with `rdm phase show {} --roadmap {}`",
                phase.stem, phase.roadmap
            ),
            phase_step(&phase.project, &phase.roadmap, &phase.stem),
        )
    }

    /// `phase.show`: the number and title, the metadata fields present, the
    /// body when there is one, and how to show the previous and the next
    /// phase, for each that exists.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` is not a phase.
    pub fn phase_show(output: &Value) -> Result<View, serde_json::Error> {
        let phase = shown_phase(output)?;
        let mut fields = vec![("Stem", phase.stem.clone())];
        if let Some(revision) = phase.revision {
            fields.push(("Revision", revision));
        }
        fields.push(("Status", phase.status));
        if let Some(difficulty) = phase.difficulty {
            fields.push(("Difficulty", difficulty));
        }
        if let Some(model) = phase.model {
            fields.push(("Model", model));
        }
        if let Some(reason) = phase.blocked_reason {
            fields.push(("Blocked reason", reason));
        }
        if let Some(gate_override) = &phase.gate_override {
            fields.push(("Gate override", gate_override_label(gate_override)));
        }
        if let Some(completed) = phase.completed {
            fields.push(("Completed", completed));
        }
        if let Some(commit) = phase.commit {
            fields.push(("Commit", commit));
        }
        if let Some(tags) = phase.tags {
            fields.push(("Tags", tags.join(", ")));
        }
        if let Some(plans) = plans_label(&phase.plans) {
            fields.push(("Plans", plans));
        }
        let mut view = View::new()
            .heading(1, format!("Phase {}: {}", phase.phase, phase.title))
            .fields(fields);
        if !phase.body.is_empty() {
            view = view.body(phase.body);
        }
        let (project, roadmap) = (&phase.project, &phase.roadmap);
        if let Some(prev) = &phase.prev_phase {
            view = view.hint_labelled(
                "Prev",
                phase_command(project, roadmap, prev),
                phase_step(project, roadmap, prev),
            );
        }
        if let Some(next) = &phase.next_phase {
            view = view.hint(
                phase_command(project, roadmap, next),
                phase_step(project, roadmap, next),
            );
        }
        Ok(view)
    }

    /// `phase.list` and `phase.renumber`: a table of number, title, status,
    /// estimate and stem, `-` for an estimate not set.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` is not a phase list.
    pub fn phase_list(output: &Value) -> Result<View, serde_json::Error> {
        let phases: Vec<PhaseSummary> = serde_json::from_value(output.clone())?;
        let unset = || "-".to_string();
        let rows = phases
            .into_iter()
            .map(|phase| {
                vec![
                    phase.number.to_string(),
                    phase.title,
                    phase.status,
                    phase.difficulty.unwrap_or_else(unset),
                    phase.model.unwrap_or_else(unset),
                    phase.stem,
                ]
            })
            .collect();
        Ok(View::new().table(
            ["#", "Phase", "Status", "Difficulty", "Model", "Stem"]
                .into_iter()
                .map(str::to_string)
                .collect(),
            rows,
            Some("No phases yet.".to_string()),
        ))
    }

    /// `phase.history`: one row per committed revision, oldest first — its
    /// short SHA, commit time, status and difficulty (`-` when unset) or
    /// `(removed)` / `(unparseable)`, and commit summary.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` is not a history.
    pub fn phase_history(output: &Value) -> Result<View, serde_json::Error> {
        let revisions: Vec<Revision> = serde_json::from_value(output.clone())?;
        let rows = revisions
            .into_iter()
            .map(|revision| {
                let field = |key: &str| {
                    revision
                        .frontmatter
                        .as_ref()
                        .and_then(|frontmatter| frontmatter.get(key))
                        .and_then(Value::as_str)
                        .map(str::to_string)
                };
                let (status, difficulty) = match (revision.state.as_str(), field("status")) {
                    ("removed", _) => ("(removed)".to_string(), String::new()),
                    (_, None) => ("(unparseable)".to_string(), String::new()),
                    (_, Some(status)) => (
                        status,
                        field("difficulty").unwrap_or_else(|| "-".to_string()),
                    ),
                };
                vec![
                    revision.sha.chars().take(8).collect(),
                    revision.committed_at.format("%Y-%m-%d %H:%M").to_string(),
                    status,
                    difficulty,
                    revision.summary,
                ]
            })
            .collect();
        Ok(View::new().table(
            ["Revision", "Committed", "Status", "Difficulty", "Summary"]
                .into_iter()
                .map(str::to_string)
                .collect(),
            rows,
            None,
        ))
    }

    /// `phase.create`: what was created, and how to show it.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` is not a phase.
    pub fn phase_create(output: &Value) -> Result<View, serde_json::Error> {
        let phase = shown_phase(output)?;
        let view = View::new().paragraph(format!(
            "Created phase '{}' in roadmap '{}'.",
            phase.stem, phase.roadmap
        ));
        Ok(phase_hint(view, &phase))
    }

    /// `phase.update`: the phase's status after the write.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` is not `{phase}`.
    pub fn phase_update(output: &Value) -> Result<View, serde_json::Error> {
        let phase = shown_phase(&output["phase"])?;
        Ok(View::new().paragraph(format!("Updated '{}' → {}", phase.stem, phase.status)))
    }

    /// `phase.remove`: the phase the operation names —
    /// `{removed: "phase/<roadmap>/<stem>"}`.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` names no document under `removed`.
    pub fn phase_remove(output: &Value) -> Result<View, serde_json::Error> {
        let named: String = serde_json::from_value(output["removed"].clone())?;
        let reference = named.strip_prefix("phase/").unwrap_or(&named);
        let (roadmap, stem) = reference.split_once('/').unwrap_or(("", reference));
        Ok(View::new().paragraph(format!("Removed phase '{stem}' from roadmap '{roadmap}'.")))
    }

    /// `phase.split`: the new phase and the number it took, and how to show
    /// it.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` is not a phase.
    pub fn phase_split(output: &Value) -> Result<View, serde_json::Error> {
        let phase = shown_phase(output)?;
        let view = View::new().paragraph(format!(
            "Created phase '{}' at {} in roadmap '{}'.",
            phase.stem, phase.phase, phase.roadmap
        ));
        Ok(phase_hint(view, &phase))
    }

    #[cfg(test)]
    mod tests {
        use rdm_host::{Block, NoSpell};

        use super::*;

        fn phase(number: u32, stem: &str, status: &str) -> Value {
            json!({
                "number": number, "stem": stem, "ref": format!("r/{stem}"),
                "review_ref": format!("phase/r/{stem}"), "title": format!("Phase {stem}"),
                "status": status
            })
        }

        /// A roadmap's output, `extra` merged in.
        fn roadmap(extra: Value) -> Value {
            let mut out = json!({
                "kind": "roadmap", "project": "p", "slug": "r", "ref": "r",
                "review_ref": "roadmap/r", "title": "The roadmap", "total_phases": 0,
                "done_phases": 0, "progress": "no phases", "phases": [], "body": ""
            });
            for (key, value) in extra.as_object().unwrap() {
                out[key] = value.clone();
            }
            out
        }

        #[test]
        fn show_lists_the_fields_present_and_the_phases() {
            let bare = show(&roadmap(json!({}))).unwrap();
            assert_eq!(
                bare.text(&NoSpell),
                "# The roadmap\n\nProject: p\nSlug: r\n\nNo phases yet.\n"
            );
            let full = show(&roadmap(json!({
                "revision": "abc123", "priority": "high", "tags": ["a", "b"],
                "dependencies": ["base"], "done_phases": 1, "body": "The body.\n",
                "phases": [phase(1, "one", "done"), phase(2, "two", "in-progress")]
            })))
            .unwrap();
            assert_eq!(
                full.text(&NoSpell),
                "# The roadmap\n\n\
                 Project: p\nSlug: r\nRevision: abc123\nPriority: high\nTags: a, b\n\
                 Dependencies: base\nProgress: 1/2 phases done\n\n\
                 #  Phase      Status\n\
                 1  Phase one  done\n\
                 2  Phase two  in-progress\n\n\
                 The body.\n\n\
                 Hint: rdm phase show two --roadmap r --project p\n"
            );
            // Empty tags and dependencies are not fields.
            let empty = show(&roadmap(json!({ "tags": [], "dependencies": [] }))).unwrap();
            assert!(!empty.text(&NoSpell).contains("Tags"));
            assert!(!empty.text(&NoSpell).contains("Dependencies"));
        }

        #[test]
        fn show_points_at_the_first_phase_still_to_finish_else_the_first() {
            let next = |phases: Vec<Value>| {
                let view = show(&roadmap(json!({ "phases": phases }))).unwrap();
                match view.blocks.last() {
                    Some(Block::Hint {
                        next: Some(step), ..
                    }) => {
                        assert_eq!(step.op, "phase.show");
                        step.input["stem"].as_str().unwrap().to_string()
                    }
                    other => panic!("no hint: {other:?}"),
                }
            };
            assert_eq!(
                next(vec![
                    phase(1, "a", "done"),
                    phase(2, "b", "wont-fix"),
                    phase(3, "c", "not-started")
                ]),
                "c"
            );
            assert_eq!(
                next(vec![phase(1, "a", "done"), phase(2, "b", "done")]),
                "a"
            );
            let view = show(&roadmap(json!({ "phases": [phase(1, "a", "done")] }))).unwrap();
            assert_eq!(
                view.blocks.last(),
                Some(&Block::Hint {
                    text: "rdm phase show a --roadmap r --project p".to_string(),
                    next: Some(NextStep {
                        op: "phase.show".to_string(),
                        input: json!({ "project": "p", "roadmap": "r", "stem": "a" }),
                    }),
                    label: None,
                })
            );
        }

        #[test]
        fn list_shows_priority_and_tags_columns_only_when_present() {
            let summary = |slug: &str, extra: Value| {
                let mut out = json!({
                    "slug": slug, "ref": slug, "review_ref": format!("roadmap/{slug}"),
                    "title": format!("Title {slug}"), "total_phases": 2, "done_phases": 1,
                    "progress": "1/2 done"
                });
                for (key, value) in extra.as_object().unwrap() {
                    out[key] = value.clone();
                }
                out
            };
            let plain = list(&json!([summary("a", json!({}))])).unwrap();
            assert_eq!(
                plain.text(&NoSpell),
                "Roadmap  Title    Progress\na        Title a  1/2 done\n"
            );
            let marked = list(&json!([
                summary("a", json!({ "priority": "high" })),
                summary("b", json!({ "tags": ["x", "y"] })),
                summary("c", json!({ "tags": [] }))
            ]))
            .unwrap();
            assert_eq!(
                marked.text(&NoSpell),
                "Roadmap  Title    Progress  Priority  Tags\n\
                 a        Title a  1/2 done  high\n\
                 b        Title b  1/2 done            x, y\n\
                 c        Title c  1/2 done\n"
            );
            assert_eq!(
                list(&json!([])).unwrap().text(&NoSpell),
                "No roadmaps found.\n"
            );
        }

        #[test]
        fn deps_is_a_table_of_each_dependent_roadmap() {
            assert_eq!(
                deps(&json!([{ "slug": "c", "depends_on": ["a", "b"] }]))
                    .unwrap()
                    .text(&NoSpell),
                "Roadmap  Depends on\nc        a, b\n"
            );
            assert_eq!(
                deps(&json!([])).unwrap().text(&NoSpell),
                "No dependencies found.\n"
            );
        }

        #[test]
        fn each_write_says_what_it_wrote() {
            let created = create(&roadmap(json!({}))).unwrap();
            assert_eq!(
                created.blocks.last(),
                Some(&Block::Hint {
                    text: "show it with `rdm roadmap show r`".to_string(),
                    next: Some(NextStep {
                        op: "roadmap.show".to_string(),
                        input: json!({ "project": "p", "slug": "r" }),
                    }),
                    label: None,
                })
            );
            assert_eq!(
                created.text(&NoSpell),
                "Created roadmap 'r' in project 'p'.\n\nHint: show it with `rdm roadmap show r`\n"
            );
            assert_eq!(
                update(&roadmap(json!({}))).unwrap().text(&NoSpell),
                "Updated roadmap 'r'.\n"
            );
            assert_eq!(
                dependencies(&roadmap(json!({ "dependencies": ["a", "b"] })))
                    .unwrap()
                    .text(&NoSpell),
                "Roadmap 'r' now depends on: a, b.\n"
            );
            assert_eq!(
                dependencies(&roadmap(json!({}))).unwrap().text(&NoSpell),
                "Roadmap 'r' now depends on no roadmap.\n"
            );
            let split = split(&roadmap(json!({
                "phases": [phase(1, "a", "done"), phase(2, "b", "not-started")]
            })))
            .unwrap();
            assert_eq!(
                split.text(&NoSpell),
                "Split 2 phase(s) into new roadmap 'r'.\n\nHint: show it with `rdm roadmap show r`\n"
            );
            for (key, done) in [
                ("deleted", "Deleted"),
                ("archived", "Archived"),
                ("unarchived", "Restored"),
            ] {
                assert_eq!(
                    moved(&json!({ key: "roadmap/r" }), key, done)
                        .unwrap()
                        .text(&NoSpell),
                    format!("{done} roadmap 'r'.\n")
                );
            }
            assert!(moved(&json!({}), "deleted", "Deleted").is_err());
            assert!(show(&json!({ "slug": 1 })).is_err());
        }

        /// A phase's output, `extra` merged in.
        fn shown(extra: Value) -> Value {
            let mut out = json!({
                "kind": "phase", "project": "p", "stem": "two", "phase": 2,
                "title": "Second", "status": "in-progress", "roadmap": "r",
                "ref": "r/two", "review_ref": "phase/r/two", "body": ""
            });
            for (key, value) in extra.as_object().unwrap() {
                out[key] = value.clone();
            }
            out
        }

        /// The labels and next steps of `view`'s hints, in order.
        fn hints(view: &View) -> Vec<(Option<String>, NextStep)> {
            view.blocks
                .iter()
                .filter_map(|block| match block {
                    Block::Hint {
                        next: Some(step),
                        label,
                        ..
                    } => Some((label.clone(), step.clone())),
                    _ => None,
                })
                .collect()
        }

        fn show_step(stem: &str) -> NextStep {
            NextStep {
                op: "phase.show".to_string(),
                input: json!({ "project": "p", "roadmap": "r", "stem": stem }),
            }
        }

        #[test]
        fn phase_show_lists_the_fields_present_and_the_body_when_there_is_one() {
            let bare = phase_show(&shown(json!({}))).unwrap();
            assert_eq!(
                bare.text(&NoSpell),
                "# Phase 2: Second\n\nStem: two\nStatus: in-progress\n"
            );
            assert!(hints(&bare).is_empty());
            let full = phase_show(&shown(json!({
                "revision": "abc123", "difficulty": "hard", "model": "large",
                "blocked_reason": "waiting", "completed": "2026-01-02", "commit": "cafe",
                "tags": ["a", "b"],
                "gate_override": { "reason": "by hand", "actor": "ed", "at": "2026-01-03" },
                "plans": [{ "slug": "pl", "title": "Plan", "status": "approved" }],
                "body": "The body.\n"
            })))
            .unwrap();
            assert_eq!(
                full.text(&NoSpell),
                "# Phase 2: Second\n\n\
                 Stem: two\nRevision: abc123\nStatus: in-progress\nDifficulty: hard\n\
                 Model: large\nBlocked reason: waiting\n\
                 Gate override: by hand (by ed, 2026-01-03)\nCompleted: 2026-01-02\n\
                 Commit: cafe\nTags: a, b\nPlans: pl (approved)\n\n\
                 The body.\n"
            );
            assert!(phase_show(&json!({ "stem": 1 })).is_err());
        }

        #[test]
        fn phase_show_points_at_each_neighbour_that_exists() {
            let both = phase_show(&shown(
                json!({ "prev_phase": "one", "next_phase": "three" }),
            ))
            .unwrap();
            assert_eq!(
                hints(&both),
                [
                    (Some("Prev".to_string()), show_step("one")),
                    (None, show_step("three"))
                ]
            );
            assert_eq!(
                both.text(&NoSpell),
                "# Phase 2: Second\n\nStem: two\nStatus: in-progress\n\n\
                 Hint: rdm phase show one --roadmap r --project p\n\n\
                 Hint: rdm phase show three --roadmap r --project p\n"
            );
            let first = phase_show(&shown(json!({ "next_phase": "three" }))).unwrap();
            assert_eq!(hints(&first), [(None, show_step("three"))]);
            let last = phase_show(&shown(json!({ "prev_phase": "one" }))).unwrap();
            assert_eq!(hints(&last), [(Some("Prev".to_string()), show_step("one"))]);
        }

        #[test]
        fn phase_list_is_a_table_with_a_dash_for_an_unset_estimate() {
            let listed = phase_list(&json!([
                {
                    "number": 1, "stem": "one", "ref": "r/one", "review_ref": "phase/r/one",
                    "title": "First", "status": "done", "difficulty": "easy", "model": "small"
                },
                {
                    "number": 2, "stem": "two", "ref": "r/two", "review_ref": "phase/r/two",
                    "title": "Second", "status": "not-started"
                }
            ]))
            .unwrap();
            assert_eq!(
                listed.text(&NoSpell),
                "#  Phase   Status       Difficulty  Model  Stem\n\
                 1  First   done         easy        small  one\n\
                 2  Second  not-started  -           -      two\n"
            );
            assert_eq!(
                phase_list(&json!([])).unwrap().text(&NoSpell),
                "No phases yet.\n"
            );
        }

        #[test]
        fn phase_history_shows_each_revision_and_a_removed_or_unparseable_one_as_such() {
            let history = phase_history(&json!([
                {
                    "sha": "0123456789", "committed_at": "2026-01-01T00:00:00Z",
                    "summary": "create", "state": "present",
                    "frontmatter": { "status": "not-started" }
                },
                {
                    "sha": "1123456789", "committed_at": "2026-01-02T00:00:00Z",
                    "summary": "estimate", "state": "present",
                    "frontmatter": { "status": "in-progress", "difficulty": "hard" }
                },
                {
                    "sha": "abcdef0123", "committed_at": "2026-01-03T00:00:00Z",
                    "summary": "break", "state": "unparseable", "error": "bad"
                },
                {
                    "sha": "fedcba9876", "committed_at": "2026-01-04T00:00:00Z",
                    "summary": "drop", "state": "removed"
                }
            ]))
            .unwrap();
            assert_eq!(
                history.text(&NoSpell),
                "Revision  Committed         Status         Difficulty  Summary\n\
                 01234567  2026-01-01 00:00  not-started    -           create\n\
                 11234567  2026-01-02 00:00  in-progress    hard        estimate\n\
                 abcdef01  2026-01-03 00:00  (unparseable)              break\n\
                 fedcba98  2026-01-04 00:00  (removed)                  drop\n"
            );
        }

        #[test]
        fn each_phase_write_says_what_it_wrote() {
            let created = phase_create(&shown(json!({}))).unwrap();
            assert_eq!(hints(&created), [(None, show_step("two"))]);
            assert_eq!(
                created.text(&NoSpell),
                "Created phase 'two' in roadmap 'r'.\n\n\
                 Hint: show it with `rdm phase show two --roadmap r`\n"
            );
            let split = phase_split(&shown(json!({}))).unwrap();
            assert_eq!(hints(&split), [(None, show_step("two"))]);
            assert_eq!(
                split.text(&NoSpell),
                "Created phase 'two' at 2 in roadmap 'r'.\n\n\
                 Hint: show it with `rdm phase show two --roadmap r`\n"
            );
            assert_eq!(
                phase_update(&json!({ "phase": shown(json!({})) }))
                    .unwrap()
                    .text(&NoSpell),
                "Updated 'two' → in-progress\n"
            );
            assert_eq!(
                phase_remove(&json!({ "removed": "phase/r/two" }))
                    .unwrap()
                    .text(&NoSpell),
                "Removed phase 'two' from roadmap 'r'.\n"
            );
            assert!(phase_update(&shown(json!({}))).is_err());
            assert!(phase_remove(&json!({})).is_err());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::PhaseStatus;
    use chrono::NaiveDate;
    use rdm_core::model::Priority;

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
    fn phase_detail_omits_cli_nav() {
        // Prev/Next nav vocabulary now lives in the CLI command layer, not core.
        let doc = make_phase_doc(2, "Service", PhaseStatus::InProgress);
        assert!(!format_phase_detail("phase-2-service", &doc, None).contains("Prev:"));
        assert!(!format_phase_detail("phase-2-service", &doc, None).contains("Next:"));
        assert!(!format_phase_detail_md("phase-2-service", &doc, None).contains("Prev:"));
    }

    fn plan_ref(slug: &str, title: &str, status: &str) -> PlanRefJson {
        PlanRefJson {
            slug: slug.to_string(),
            title: title.to_string(),
            status: status.to_string(),
        }
    }

    #[test]
    fn phase_detail_md_with_plans_adds_a_plans_bullet_only_when_populated() {
        let doc = make_phase_doc(1, "Design", PhaseStatus::InProgress);
        let empty = format_phase_detail_md_with_plans("phase-1-design", &doc, None, &[]);
        assert!(!empty.contains("**Plans:**"), "{empty}");
        // With no plans the output must match the plain markdown formatter.
        assert_eq!(empty, format_phase_detail_md("phase-1-design", &doc, None));

        let plans = vec![plan_ref("design-auth", "Design auth", "approved")];
        let populated = format_phase_detail_md_with_plans("phase-1-design", &doc, None, &plans);
        assert!(
            populated.contains("- **Plans:** design-auth (approved)"),
            "{populated}"
        );
    }
}
