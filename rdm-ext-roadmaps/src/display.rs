//! Roadmap rendering: [`view`], the views of the roadmap and phase
//! operations' output, through which every `rdm roadmap` and `rdm phase`
//! command, `rdm list`, `rdm next`, `rdm tree` and `rdm promote` print
//! their text and markdown, built on the metadata helpers
//! [`rdm_core::display`] shares with the other kinds' views.

use crate::model::{Phase, Roadmap};
use rdm_core::document::Document;

/// A roadmap document paired with its phases (stem + phase document).
pub type RoadmapWithPhases = (Document<Roadmap>, Vec<(String, Document<Phase>)>);

/// The views of the roadmap and phase operations' output (`Extension::view`): each
/// decodes the operation's JSON output and describes it in the shared
/// rendering vocabulary, which the adapter renders as text or markdown.
pub mod view {
    use rdm_core::display::{gate_override_label, has_tags, join_tags, plans_label};
    use rdm_core::json::PlanRefJson;
    use rdm_core::model::GateOverride;
    use rdm_extkit::with_contributed_fields;
    use rdm_host::{NextStep, TreeItem, View};
    use rdm_kernel::Timestamp;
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

    /// One row of `roadmap.list` or `roadmap.overview` (which names each
    /// row's project).
    #[derive(Deserialize)]
    struct Summary {
        #[serde(default)]
        project: Option<String>,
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
        let mut view = View::new()
            .heading(1, roadmap.title)
            .fields(with_contributed_fields(fields, output))
            .table(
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
        Ok(summary_table(
            serde_json::from_value(output.clone())?,
            false,
        ))
    }

    /// `roadmap.overview`: `roadmap.list`'s table, led by a project column
    /// when the rows name more than one project.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` is not a roadmap list.
    pub fn overview(output: &Value) -> Result<View, serde_json::Error> {
        let roadmaps: Vec<Summary> = serde_json::from_value(output.clone())?;
        let projects: std::collections::BTreeSet<&Option<String>> =
            roadmaps.iter().map(|roadmap| &roadmap.project).collect();
        let several = projects.len() > 1;
        Ok(summary_table(roadmaps, several))
    }

    /// The table of `roadmaps`, led by their project when `with_project`.
    fn summary_table(roadmaps: Vec<Summary>, with_project: bool) -> View {
        let prioritized = roadmaps.iter().any(|roadmap| roadmap.priority.is_some());
        let tagged = roadmaps.iter().any(|roadmap| has_tags(&roadmap.tags));
        let mut columns = vec!["Roadmap", "Title", "Progress"];
        if with_project {
            columns.insert(0, "Project");
        }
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
                if with_project {
                    row.insert(0, roadmap.project.unwrap_or_default());
                }
                if prioritized {
                    row.push(roadmap.priority.unwrap_or_default());
                }
                if tagged {
                    row.push(join_tags(roadmap.tags.as_deref()));
                }
                row
            })
            .collect();
        View::new().table(
            columns.into_iter().map(str::to_string).collect(),
            rows,
            Some("No roadmaps found.".to_string()),
        )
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
        committed_at: Timestamp,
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
            .fields(with_contributed_fields(fields, output));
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
                    revision
                        .committed_at
                        .as_jiff()
                        .strftime("%Y-%m-%d %H:%M")
                        .to_string(),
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

    /// A parked phase that `phase.next` passed over, as far as its view reads
    /// it: a reason can have many lines, so it is left to `review blocked`.
    #[derive(Deserialize)]
    struct Parked {
        number: u32,
        stem: String,
    }

    /// The parked phases as one line, `1 one, 3 three`.
    fn parked_line(parked: &[Parked]) -> String {
        let named: Vec<String> = parked
            .iter()
            .map(|phase| format!("{} {}", phase.number, phase.stem))
            .collect();
        named.join(", ")
    }

    /// What `phase.next` returns, by its `result`.
    #[derive(Deserialize)]
    #[serde(tag = "result", rename_all = "kebab-case")]
    enum Next {
        Phase {
            number: u32,
            stem: String,
            status: String,
            #[serde(default)]
            difficulty: Option<String>,
            #[serde(default)]
            model: Option<String>,
            #[serde(default)]
            parked: Vec<Parked>,
        },
        BlockedOnDependencies {
            unmet: Vec<String>,
        },
        Nothing {
            #[serde(default)]
            parked: Vec<Parked>,
        },
    }

    /// `phase.next`: the phase to work on next, with its estimate when it
    /// has one; else what blocks the roadmap, or that nothing is left. The
    /// parked phases it passed over are named after either.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` is no `phase.next` result.
    pub fn next(output: &Value) -> Result<View, serde_json::Error> {
        Ok(match serde_json::from_value(output.clone())? {
            Next::Phase {
                number,
                stem,
                status,
                difficulty,
                model,
                parked,
            } => {
                let mut fields = vec![("Phase", format!("{number} {stem}")), ("Status", status)];
                if let Some(difficulty) = difficulty {
                    fields.push(("Difficulty", difficulty));
                }
                if let Some(model) = model {
                    fields.push(("Model", model));
                }
                if !parked.is_empty() {
                    fields.push(("Parked before it", parked_line(&parked)));
                }
                View::new().fields(fields)
            }
            Next::BlockedOnDependencies { unmet } => {
                View::new().paragraph(format!("Blocked on dependencies: {}", unmet.join(", ")))
            }
            Next::Nothing { parked } => {
                let view = View::new().paragraph("Nothing actionable.");
                if parked.is_empty() {
                    view
                } else {
                    view.fields([("Parked", parked_line(&parked))])
                }
            }
        })
    }

    /// The task `roadmap.promote` folded into an existing roadmap, as far
    /// as its view reads it.
    #[derive(Deserialize)]
    struct FoldedTask {
        slug: String,
        status: String,
    }

    /// What `roadmap.promote` returns: the phase a task was folded into
    /// with the task, or the roadmap it became.
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Promoted {
        Consolidated {
            phase: Box<ShownPhase>,
            task: FoldedTask,
        },
        Roadmap(Shown),
    }

    /// `roadmap.promote`: which task became which roadmap, or which phase
    /// of which roadmap, and how to show it.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` is no `roadmap.promote` result.
    pub fn promote(output: &Value) -> Result<View, serde_json::Error> {
        Ok(match serde_json::from_value(output.clone())? {
            Promoted::Consolidated { phase, task } => {
                let view = View::new().paragraph(format!(
                    "Consolidated task '{}' → roadmap '{}' as phase '{}' (task status: {})",
                    task.slug, phase.roadmap, phase.stem, task.status
                ));
                phase_hint(view, &phase)
            }
            Promoted::Roadmap(roadmap) => {
                // The new roadmap's one phase is the task, under its slug.
                let text = match roadmap.phases.first() {
                    Some(phase) => format!(
                        "Promoted task '{}' → roadmap '{}'",
                        phase.stem, roadmap.slug
                    ),
                    None => format!("Promoted the task → roadmap '{}'", roadmap.slug),
                };
                show_hint(View::new().paragraph(text), &roadmap.project, &roadmap.slug)
            }
        })
    }

    /// A node of `tree.show`'s output.
    #[derive(Deserialize)]
    struct Node {
        name: String,
        #[serde(default)]
        status: Option<String>,
        #[serde(default)]
        children: Vec<Node>,
    }

    /// `node` as a tree item, its status the note.
    fn tree_item(node: Node) -> TreeItem {
        let item =
            TreeItem::new(node.name).children(node.children.into_iter().map(tree_item).collect());
        match node.status {
            Some(status) => item.note(status),
            None => item,
        }
    }

    /// `tree.show`: the project as a heading over its roadmaps (each with
    /// its phases) and tasks, each phase and task noted with its status.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` is no tree.
    pub fn tree(output: &Value) -> Result<View, serde_json::Error> {
        let root: Node = serde_json::from_value(output.clone())?;
        Ok(View::new()
            .heading(1, root.name)
            .tree(root.children.into_iter().map(tree_item).collect()))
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
        fn show_has_a_row_for_a_contributed_field() {
            let shown = show(&roadmap(json!({ "contributed": json!([{ "extension": "acme-dag", "field": "acme_weight", "value": 3, "problems": [{ "pointer": "", "problem": "too light" }] }]) }))).unwrap().text(&NoSpell);
            assert!(
                shown.contains("\nacme_weight (acme-dag): 3 (invalid: too light)\n"),
                "{shown}"
            );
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
        fn phase_show_has_a_row_for_a_contributed_field() {
            let shown = phase_show(&shown(json!({ "contributed": json!([{ "extension": "acme-dag", "field": "acme_weight", "value": 3, "problems": [{ "pointer": "", "problem": "too light" }] }]) }))).unwrap().text(&NoSpell);
            assert!(
                shown.contains("\nacme_weight (acme-dag): 3 (invalid: too light)\n"),
                "{shown}"
            );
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

        #[test]
        fn overview_names_the_project_only_when_several_are_listed() {
            let entry = |project: &str, slug: &str| {
                json!({
                    "project": project, "slug": slug, "ref": slug,
                    "review_ref": format!("roadmap/{slug}"), "title": format!("Title {slug}"),
                    "total_phases": 2, "done_phases": 1, "progress": "1/2 done"
                })
            };
            assert_eq!(
                overview(&json!([entry("p", "a"), entry("p", "b")]))
                    .unwrap()
                    .text(&NoSpell),
                "Roadmap  Title    Progress\na        Title a  1/2 done\nb        Title b  1/2 done\n"
            );
            assert_eq!(
                overview(&json!([entry("p", "a"), entry("q", "b")]))
                    .unwrap()
                    .text(&NoSpell),
                "Project  Roadmap  Title    Progress\n\
                 p        a        Title a  1/2 done\n\
                 q        b        Title b  1/2 done\n"
            );
            assert_eq!(
                overview(&json!([])).unwrap().text(&NoSpell),
                "No roadmaps found.\n"
            );
        }

        #[test]
        fn next_shows_the_phase_or_what_stops_the_roadmap() {
            let phase = next(&json!({
                "result": "phase", "roadmap": "r", "number": 2, "stem": "two",
                "status": "not-started"
            }))
            .unwrap();
            assert_eq!(phase.text(&NoSpell), "Phase: 2 two\nStatus: not-started\n");
            let estimated = next(&json!({
                "result": "phase", "roadmap": "r", "number": 2, "stem": "two",
                "status": "in-progress", "difficulty": "hard", "model": "large"
            }))
            .unwrap();
            assert_eq!(
                estimated.text(&NoSpell),
                "Phase: 2 two\nStatus: in-progress\nDifficulty: hard\nModel: large\n"
            );
            assert_eq!(
                next(&json!({ "result": "blocked-on-dependencies", "unmet": ["a", "b"] }))
                    .unwrap()
                    .text(&NoSpell),
                "Blocked on dependencies: a, b\n"
            );
            assert_eq!(
                next(&json!({ "result": "nothing" }))
                    .unwrap()
                    .text(&NoSpell),
                "Nothing actionable.\n"
            );
            let parked = json!([
                { "number": 1, "stem": "one", "blocked_reason": "[code] two\nlines" },
                { "number": 3, "stem": "three" }
            ]);
            let after_parked = next(&json!({
                "result": "phase", "roadmap": "r", "number": 4, "stem": "four",
                "status": "not-started", "model": "large", "parked": parked
            }))
            .unwrap();
            assert_eq!(
                after_parked.text(&NoSpell),
                "Phase: 4 four\nStatus: not-started\nModel: large\n\
                 Parked before it: 1 one, 3 three\n"
            );
            assert_eq!(
                next(&json!({ "result": "nothing", "parked": parked }))
                    .unwrap()
                    .text(&NoSpell),
                "Nothing actionable.\n\nParked: 1 one, 3 three\n"
            );
            assert!(next(&json!({ "result": "bogus" })).is_err());
        }

        #[test]
        fn promote_says_what_the_task_became_and_how_to_show_it() {
            let promoted = promote(&roadmap(json!({
                "phases": [phase(1, "fix-it", "not-started")]
            })))
            .unwrap();
            assert_eq!(
                hints(&promoted),
                [(
                    None,
                    NextStep {
                        op: "roadmap.show".to_string(),
                        input: json!({ "project": "p", "slug": "r" }),
                    }
                )]
            );
            assert_eq!(
                promoted.text(&NoSpell),
                "Promoted task 'fix-it' → roadmap 'r'\n\nHint: show it with `rdm roadmap show r`\n"
            );
            let folded = promote(&json!({
                "phase": shown(json!({})),
                "task": { "slug": "fix-it", "status": "done" }
            }))
            .unwrap();
            assert_eq!(hints(&folded), [(None, show_step("two"))]);
            assert_eq!(
                folded.text(&NoSpell),
                "Consolidated task 'fix-it' → roadmap 'r' as phase 'two' (task status: done)\n\n\
                 Hint: show it with `rdm phase show two --roadmap r`\n"
            );
        }

        #[test]
        fn tree_draws_roadmaps_with_their_phases_then_tasks() {
            let node = |name: &str, kind: &str, status: Option<&str>, children: Vec<Value>| {
                let mut out = json!({ "name": name, "kind": kind, "children": children });
                if let Some(status) = status {
                    out["status"] = json!(status);
                }
                out
            };
            let tree = tree(&node(
                "p",
                "project",
                None,
                vec![
                    node(
                        "alpha",
                        "roadmap",
                        None,
                        vec![
                            node("one", "phase", Some("done"), vec![]),
                            node("two", "phase", Some("in-progress"), vec![]),
                        ],
                    ),
                    node("fix-bug", "task", Some("open"), vec![]),
                ],
            ))
            .unwrap();
            assert_eq!(
                tree.text(&NoSpell),
                "# p\n\n\
                 ├── alpha\n\
                 │   ├── one [done]\n\
                 │   └── two [in-progress]\n\
                 └── fix-bug [open]\n"
            );
            assert_eq!(
                tree.markdown(&NoSpell),
                "# p\n\n\
                 - **alpha**\n  - **one** `done`\n  - **two** `in-progress`\n\
                 - **fix-bug** `open`\n"
            );
            let empty = super::tree(&node("p", "project", None, vec![])).unwrap();
            assert_eq!(empty.text(&NoSpell), "# p\n");
        }
    }
}
