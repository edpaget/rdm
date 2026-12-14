/// Serializable JSON output types for CLI and API consumers.
///
/// These structs combine frontmatter fields with contextual identifiers
/// (slug, stem, project, roadmap) and optional body content, producing
/// a stable JSON contract for scripts and agents.
use chrono::{DateTime, NaiveDate, Utc};
use serde::Serialize;

use crate::config::ResolvedValue;
use crate::document::Document;
use crate::item_ref::{ItemKind, ItemRef};
use crate::model::{
    Difficulty, GateOverride, ModelTier, Phase, PhaseStatus, Plan, PlanStatus, Priority, Project,
    Review, ReviewState, ReviewTarget, Roadmap, Task, TaskStatus, Verdict,
};
use crate::ops::links::{BacklinkEntry, ReferringDoc, Resolved};

// ---------------------------------------------------------------------------
// Show types (single item with body)
// ---------------------------------------------------------------------------

/// Full roadmap detail, including nested phase summaries and body.
#[derive(Debug, Clone, Serialize)]
pub struct RoadmapJson {
    /// The item kind — always [`ItemKind::Roadmap`] (`"roadmap"`), the
    /// spelling tree, search and worktree JSON use.
    pub kind: ItemKind,
    /// Project the roadmap belongs to.
    pub project: String,
    /// Roadmap slug identifier.
    pub slug: String,
    /// The item reference (`<roadmap>`) — the grammar `rdm worktree`
    /// accepts.
    #[serde(rename = "ref")]
    pub item_ref: String,
    /// The review-target reference (`roadmap/<roadmap>`) — the form
    /// `rdm review --on` accepts.
    pub review_ref: String,
    /// Human-readable title.
    pub title: String,
    /// Total number of phases.
    pub total_phases: usize,
    /// Number of terminal (`done` or `wont-fix`) phases.
    pub done_phases: usize,
    /// Progress as a human-readable string (e.g. "2/5 done").
    pub progress: String,
    /// Phase summaries in order (without body content — use `phase show` for full details).
    pub phases: Vec<PhaseSummaryJson>,
    /// Roadmap slugs this depends on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dependencies: Option<Vec<String>>,
    /// Priority level, if set.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub priority: Option<Priority>,
    /// Tags for categorization.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
    /// Markdown body content.
    pub body: String,
    /// Git revision the body was read from (only set when this view was
    /// requested at a specific historical SHA).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revision: Option<String>,
}

/// Full phase detail with body.
#[derive(Debug, Clone, Serialize)]
pub struct PhaseJson {
    /// The item kind — always [`ItemKind::Phase`] (`"phase"`).
    pub kind: ItemKind,
    /// File-stem (e.g. `phase-1-design`).
    pub stem: String,
    /// Phase number.
    pub phase: u32,
    /// Human-readable title.
    pub title: String,
    /// Current status.
    pub status: PhaseStatus,
    /// Tags for categorization.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
    /// Completion date, if done.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub completed: Option<NaiveDate>,
    /// Git commit SHA associated with phase completion, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
    /// The commit the phase's worktree was at when the phase's own work
    /// began, recorded by an explicit `--start-commit`. Write-once; see
    /// [`crate::model::Phase::started_head`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub started_head: Option<String>,
    /// Estimated difficulty of the phase, if assessed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub difficulty: Option<Difficulty>,
    /// Model tier that should run the phase, if assigned.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<ModelTier>,
    /// Reason the phase was parked as `blocked` (an escalation note), if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blocked_reason: Option<String>,
    /// An operator's recorded bypass of the `reviewed` transition gate, if
    /// one authorized this phase's current status. Omitted when absent, so a
    /// never-overridden phase serializes exactly as it did before the gate.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gate_override: Option<GateOverride>,
    /// Git revision the body was read from (only set when this view was
    /// requested at a specific historical SHA).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revision: Option<String>,
    /// Parent roadmap slug.
    pub roadmap: String,
    /// The item reference (`<roadmap>/<stem>`) — the grammar `rdm worktree`
    /// accepts.
    #[serde(rename = "ref")]
    pub item_ref: String,
    /// The review-target reference (`phase/<roadmap>/<stem>`) — the form
    /// `rdm review --on` accepts.
    pub review_ref: String,
    /// Stem of the previous phase, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prev_phase: Option<String>,
    /// Stem of the next phase, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_phase: Option<String>,
    /// Implementation plans that implement this phase. Omitted entirely when
    /// empty, so a phase with no plan serializes exactly as it did before
    /// plans existed.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub plans: Vec<PlanRefJson>,
    /// Markdown body content.
    pub body: String,
}

impl PhaseJson {
    /// Attaches the plans implementing this phase.
    ///
    /// A builder rather than a `phase_to_json` parameter so every existing
    /// caller stays untouched and the common no-plan case keeps the exact
    /// bytes it had.
    #[must_use]
    pub fn with_plans(mut self, plans: Vec<PlanRefJson>) -> Self {
        self.plans = plans;
        self
    }
}

/// Full task detail with body.
#[derive(Debug, Clone, Serialize)]
pub struct TaskJson {
    /// The item kind — always [`ItemKind::Task`] (`"task"`).
    pub kind: ItemKind,
    /// Task slug.
    pub slug: String,
    /// The item reference (`task/<slug>`) — the grammar `rdm worktree`
    /// accepts.
    #[serde(rename = "ref")]
    pub item_ref: String,
    /// The review-target reference (`task/<slug>`) — the form
    /// `rdm review --on` accepts.
    pub review_ref: String,
    /// Project the task belongs to.
    pub project: String,
    /// Human-readable title.
    pub title: String,
    /// Current status.
    pub status: TaskStatus,
    /// Priority level.
    pub priority: Priority,
    /// Creation date.
    pub created: NaiveDate,
    /// Tags for categorization.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
    /// Date the task was completed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub completed: Option<NaiveDate>,
    /// Git commit SHA that completed this task.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
    /// The commit the task's worktree was at when the task's own work
    /// began, recorded by an explicit `--start-commit`. Write-once; see
    /// [`crate::model::Task::started_head`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub started_head: Option<String>,
    /// Reason the task was closed (a retire/supersede note), if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub close_reason: Option<String>,
    /// An operator's recorded bypass of the `reviewed` transition gate, if
    /// one authorized this task's current status. Omitted when absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gate_override: Option<GateOverride>,
    /// Implementation plans that implement this task. Omitted entirely when
    /// empty, so a task with no plan serializes exactly as it did before
    /// plans existed.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub plans: Vec<PlanRefJson>,
    /// Markdown body content.
    pub body: String,
    /// Git revision the body was read from (only set when this view was
    /// requested at a specific historical SHA).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revision: Option<String>,
}

impl TaskJson {
    /// Attaches the plans implementing this task.
    ///
    /// A builder rather than a `task_to_json` parameter so every existing
    /// caller stays untouched and the common no-plan case keeps the exact
    /// bytes it had.
    #[must_use]
    pub fn with_plans(mut self, plans: Vec<PlanRefJson>) -> Self {
        self.plans = plans;
        self
    }
}

/// Full implementation-plan detail with body and the reviews on it.
#[derive(Debug, Clone, Serialize)]
pub struct PlanJson {
    /// Plan slug.
    pub slug: String,
    /// Project the plan belongs to.
    pub project: String,
    /// Human-readable title.
    pub title: String,
    /// Current status (derived from reviews).
    pub status: PlanStatus,
    /// The phase or task this plan implements, as the canonical `rdm:` URI.
    pub implements: String,
    /// The earlier plan this one replaces, as the canonical `rdm:` URI.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub supersedes: Option<String>,
    /// Creation date.
    pub created: NaiveDate,
    /// Last-modified date.
    pub updated: NaiveDate,
    /// Markdown body content.
    pub body: String,
    /// Reviews targeting this plan, in id order. Omitted when empty.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub reviews: Vec<PlanReviewRefJson>,
    /// `change/<sha>` reviews whose `implements` names this plan, in id
    /// order. Omitted when empty.
    ///
    /// Deliberately distinct from `reviews`: that list is reviews **on**
    /// this plan document (feedback about the plan), while this one is
    /// reviews of the **code** written against it. Conflating them would
    /// make `rdm plan show`'s verdict summary meaningless.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub change_reviews: Vec<PlanChangeReviewJson>,
    /// Git revision the body was read from (only set when this view was
    /// requested at a specific historical SHA).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revision: Option<String>,
}

impl PlanJson {
    /// Attaches the change reviews implementing this plan.
    ///
    /// A builder rather than a [`plan_to_json`] parameter so every existing
    /// caller stays untouched and a plan with no change reviews keeps the
    /// exact bytes it had.
    #[must_use]
    pub fn with_change_reviews(mut self, change_reviews: Vec<PlanChangeReviewJson>) -> Self {
        self.change_reviews = change_reviews;
        self
    }
}

/// Plan summary for list output (no body, no reviews).
#[derive(Debug, Clone, Serialize)]
pub struct PlanSummaryJson {
    /// Plan slug.
    pub slug: String,
    /// Human-readable title.
    pub title: String,
    /// Current status.
    pub status: PlanStatus,
    /// The phase or task this plan implements, as the canonical `rdm:` URI.
    pub implements: String,
    /// The earlier plan this one replaces, as the canonical `rdm:` URI.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub supersedes: Option<String>,
    /// Creation date.
    pub created: NaiveDate,
    /// Last-modified date.
    pub updated: NaiveDate,
}

/// A back-reference to a plan, embedded in the phase or task it implements.
#[derive(Debug, Clone, Serialize)]
pub struct PlanRefJson {
    /// Plan slug.
    pub slug: String,
    /// Human-readable title.
    pub title: String,
    /// Current status.
    pub status: PlanStatus,
}

/// A back-reference to a review, embedded in the plan it targets.
#[derive(Debug, Clone, Serialize)]
pub struct PlanReviewRefJson {
    /// Review id.
    pub id: String,
    /// Who authored the review.
    pub author: String,
    /// Lifecycle state.
    pub state: ReviewState,
    /// Verdict stamped on submit; absent on drafts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub verdict: Option<Verdict>,
    /// When the review was submitted; absent on drafts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub submitted: Option<DateTime<Utc>>,
}

/// A reference to a `change/<sha>` review implementing a plan, embedded in
/// that plan's detail output.
#[derive(Debug, Clone, Serialize)]
pub struct PlanChangeReviewJson {
    /// Review id.
    pub id: String,
    /// The reviewed change's head SHA.
    pub head: String,
    /// Lifecycle state.
    pub state: ReviewState,
    /// Verdict stamped on submit; absent on drafts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub verdict: Option<Verdict>,
    /// When the review was submitted; absent on drafts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub submitted: Option<DateTime<Utc>>,
}

/// Maps a `(id, Document<Review>)` pair into a [`PlanChangeReviewJson`].
///
/// Returns `None` for a review whose target is not a
/// [`ReviewTarget::Change`] — a caller that fed it a plain document review
/// gets nothing rather than a row with an invented head.
#[must_use]
pub fn plan_change_review_to_json(
    id: &str,
    doc: &Document<Review>,
) -> Option<PlanChangeReviewJson> {
    let ReviewTarget::Change { head, .. } = &doc.frontmatter.target else {
        return None;
    };
    Some(PlanChangeReviewJson {
        id: id.to_string(),
        head: head.clone(),
        state: doc.frontmatter.state,
        verdict: doc.frontmatter.verdict,
        submitted: doc.frontmatter.submitted,
    })
}

// ---------------------------------------------------------------------------
// List types (summaries without body)
// ---------------------------------------------------------------------------

/// Roadmap summary for list output.
#[derive(Debug, Clone, Serialize)]
pub struct RoadmapSummaryJson {
    /// Roadmap slug.
    pub slug: String,
    /// The item reference (`<roadmap>`) — the grammar `rdm worktree`
    /// accepts.
    #[serde(rename = "ref")]
    pub item_ref: String,
    /// The review-target reference (`roadmap/<roadmap>`) — the form
    /// `rdm review --on` accepts.
    pub review_ref: String,
    /// Human-readable title.
    pub title: String,
    /// Total number of phases.
    pub total_phases: usize,
    /// Number of completed phases.
    pub done_phases: usize,
    /// Progress as a human-readable string (e.g. "2/5 done").
    pub progress: String,
    /// Priority level, if set.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub priority: Option<Priority>,
    /// Tags for categorization.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
}

/// Phase summary for list output.
#[derive(Debug, Clone, Serialize)]
pub struct PhaseSummaryJson {
    /// Phase number.
    pub number: u32,
    /// File-stem (e.g. `phase-1-design`).
    pub stem: String,
    /// The item reference (`<roadmap>/<stem>`) — the grammar `rdm worktree`
    /// accepts.
    #[serde(rename = "ref")]
    pub item_ref: String,
    /// The review-target reference (`phase/<roadmap>/<stem>`) — the form
    /// `rdm review --on` accepts.
    pub review_ref: String,
    /// Human-readable title.
    pub title: String,
    /// Current status.
    pub status: PhaseStatus,
    /// Tags for categorization.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
    /// Estimated difficulty of the phase, if assessed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub difficulty: Option<Difficulty>,
    /// Model tier that should run the phase, if assigned.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<ModelTier>,
}

/// Task summary for list output.
#[derive(Debug, Clone, Serialize)]
pub struct TaskSummaryJson {
    /// Task slug.
    pub slug: String,
    /// The item reference (`task/<slug>`) — the grammar `rdm worktree`
    /// accepts.
    #[serde(rename = "ref")]
    pub item_ref: String,
    /// The review-target reference (`task/<slug>`) — the form
    /// `rdm review --on` accepts.
    pub review_ref: String,
    /// Human-readable title.
    pub title: String,
    /// Current status.
    pub status: TaskStatus,
    /// Priority level.
    pub priority: Priority,
    /// Creation date.
    pub created: NaiveDate,
    /// Tags for categorization.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
}

// ---------------------------------------------------------------------------
// Project types
// ---------------------------------------------------------------------------

/// Full project detail with body.
#[derive(Debug, Clone, Serialize)]
pub struct ProjectJson {
    /// Project slug.
    pub name: String,
    /// Human-readable title.
    pub title: String,
    /// Markdown body content.
    pub body: String,
    /// The code repository this project's `rdm:src/` links and `change/<ref>`
    /// reviews resolve against, when one is configured.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<crate::model::Source>,
}

// ---------------------------------------------------------------------------
// Info types
// ---------------------------------------------------------------------------

/// What `rdm` actually resolved for the current environment: the plan repo
/// root, the selected project (if any), the defaults that would govern an
/// unqualified command, and the running binary's version and path. Powers
/// `rdm info --format json`, the single-call discovery contract an editor or
/// plugin integration resolves
/// `{root, project, default_branch, default_format, version, binary}`
/// against.
#[derive(Debug, Clone, Serialize)]
pub struct InfoJson {
    /// The resolved plan repo root path.
    pub root: String,
    /// The resolved project, if one could be determined. Omitted (not
    /// `null`) when no project resolves, so a plugin can detect "no project
    /// selected here" by the key's absence.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    /// The default branch that would govern review- and land-time behavior.
    pub default_branch: String,
    /// The default output format that would govern an unqualified command.
    pub default_format: String,
    /// The running rdm binary's crate version (e.g. `0.22.2`).
    pub version: String,
    /// The running rdm binary's path, as reported by the OS. Omitted (not
    /// `null`) when the OS cannot report it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub binary: Option<String>,
}

// ---------------------------------------------------------------------------
// Conversion helpers
// ---------------------------------------------------------------------------

/// The `(ref, review_ref)` pair of a roadmap, phase, or task target.
fn refs(target: &ReviewTarget) -> (String, String) {
    (
        target
            .item_ref()
            .expect("a roadmap, phase, or task always has an item ref"),
        target.label(),
    )
}

/// A roadmap's phase counts, under core's terminal-phase rule: a phase
/// counts as done when its status [`is_terminal`](PhaseStatus::is_terminal)
/// (`done` or `wont-fix`).
struct PhaseProgress {
    total: usize,
    done: usize,
    label: String,
}

impl PhaseProgress {
    fn of(phases: &[(String, Document<Phase>)]) -> Self {
        let total = phases.len();
        let done = phases
            .iter()
            .filter(|(_, pd)| pd.frontmatter.status.is_terminal())
            .count();
        PhaseProgress {
            total,
            done,
            label: crate::display::roadmap_progress_label(done, total),
        }
    }
}

/// Build a [`RoadmapJson`] from a roadmap document and its loaded phases.
///
/// When `revision` is `Some`, the resulting JSON surfaces the historical
/// SHA in the `revision` field so callers can tell that `body` was read
/// from history rather than HEAD.
pub fn roadmap_to_json(
    doc: &Document<Roadmap>,
    phases: &[(String, Document<Phase>)],
    revision: Option<&str>,
) -> RoadmapJson {
    let rm = &doc.frontmatter;
    let (item_ref, review_ref) = refs(&ReviewTarget::Item(ItemRef::Roadmap {
        roadmap: rm.roadmap.clone(),
    }));
    let progress = PhaseProgress::of(phases);
    RoadmapJson {
        kind: ItemKind::Roadmap,
        project: rm.project.clone(),
        slug: rm.roadmap.clone(),
        item_ref,
        review_ref,
        title: rm.title.clone(),
        total_phases: progress.total,
        done_phases: progress.done,
        progress: progress.label,
        phases: phases
            .iter()
            .map(|(stem, pd)| phase_summary_to_json(&rm.roadmap, stem, pd))
            .collect(),
        dependencies: rm.dependencies.clone(),
        priority: rm.priority,
        tags: rm.tags.clone(),
        body: doc.body.clone(),
        revision: revision.map(String::from),
    }
}

/// Build a [`PhaseJson`] from a phase document, stem, and parent roadmap slug.
///
/// `prev` and `next` are optional stems of adjacent phases. When `revision`
/// is `Some`, the resulting JSON surfaces the historical SHA in the
/// `revision` field.
pub fn phase_to_json(
    stem: &str,
    doc: &Document<Phase>,
    roadmap: &str,
    prev: Option<&str>,
    next: Option<&str>,
    revision: Option<&str>,
) -> PhaseJson {
    let fm = &doc.frontmatter;
    let (item_ref, review_ref) = refs(&ReviewTarget::Item(ItemRef::Phase {
        roadmap: roadmap.to_string(),
        stem: stem.to_string(),
    }));
    PhaseJson {
        kind: ItemKind::Phase,
        stem: stem.to_string(),
        phase: fm.phase,
        title: fm.title.clone(),
        status: fm.status,
        tags: fm.tags.clone(),
        completed: fm.completed,
        commit: fm.commit.clone(),
        started_head: fm.started_head.clone(),
        difficulty: fm.difficulty,
        model: fm.model,
        blocked_reason: fm.blocked_reason.clone(),
        gate_override: fm.gate_override.clone(),
        revision: revision.map(String::from),
        roadmap: roadmap.to_string(),
        item_ref,
        review_ref,
        prev_phase: prev.map(String::from),
        next_phase: next.map(String::from),
        plans: Vec::new(),
        body: doc.body.clone(),
    }
}

/// Build a [`TaskJson`] from a task document and slug.
///
/// When `revision` is `Some`, the resulting JSON surfaces the historical
/// SHA in the `revision` field.
pub fn task_to_json(slug: &str, doc: &Document<Task>, revision: Option<&str>) -> TaskJson {
    let fm = &doc.frontmatter;
    let (item_ref, review_ref) = refs(&ReviewTarget::Item(ItemRef::Task {
        slug: slug.to_string(),
    }));
    TaskJson {
        kind: ItemKind::Task,
        slug: slug.to_string(),
        item_ref,
        review_ref,
        project: fm.project.clone(),
        title: fm.title.clone(),
        status: fm.status,
        priority: fm.priority,
        created: fm.created,
        tags: fm.tags.clone(),
        completed: fm.completed,
        commit: fm.commit.clone(),
        started_head: fm.started_head.clone(),
        close_reason: fm.close_reason.clone(),
        gate_override: fm.gate_override.clone(),
        plans: Vec::new(),
        body: doc.body.clone(),
        revision: revision.map(String::from),
    }
}

/// Build a [`RoadmapSummaryJson`] from a roadmap document and its phases.
pub fn roadmap_summary_to_json(
    doc: &Document<Roadmap>,
    phases: &[(String, Document<Phase>)],
) -> RoadmapSummaryJson {
    let rm = &doc.frontmatter;
    let (item_ref, review_ref) = refs(&ReviewTarget::Item(ItemRef::Roadmap {
        roadmap: rm.roadmap.clone(),
    }));
    let progress = PhaseProgress::of(phases);
    RoadmapSummaryJson {
        slug: rm.roadmap.clone(),
        item_ref,
        review_ref,
        title: rm.title.clone(),
        total_phases: progress.total,
        done_phases: progress.done,
        progress: progress.label,
        priority: rm.priority,
        tags: rm.tags.clone(),
    }
}

/// Build a [`PhaseSummaryJson`] from a phase document, its stem, and its
/// parent roadmap's slug.
pub fn phase_summary_to_json(roadmap: &str, stem: &str, doc: &Document<Phase>) -> PhaseSummaryJson {
    let fm = &doc.frontmatter;
    let (item_ref, review_ref) = refs(&ReviewTarget::Item(ItemRef::Phase {
        roadmap: roadmap.to_string(),
        stem: stem.to_string(),
    }));
    PhaseSummaryJson {
        number: fm.phase,
        stem: stem.to_string(),
        item_ref,
        review_ref,
        title: fm.title.clone(),
        status: fm.status,
        tags: fm.tags.clone(),
        difficulty: fm.difficulty,
        model: fm.model,
    }
}

/// Build a [`TaskSummaryJson`] from a task document and slug.
pub fn task_summary_to_json(slug: &str, doc: &Document<Task>) -> TaskSummaryJson {
    let fm = &doc.frontmatter;
    let (item_ref, review_ref) = refs(&ReviewTarget::Item(ItemRef::Task {
        slug: slug.to_string(),
    }));
    TaskSummaryJson {
        slug: slug.to_string(),
        item_ref,
        review_ref,
        title: fm.title.clone(),
        status: fm.status,
        priority: fm.priority,
        created: fm.created,
        tags: fm.tags.clone(),
    }
}

/// Build a [`PlanJson`] from a plan document, its slug, and the reviews
/// targeting it.
///
/// `reviews` is what the caller already loaded (see
/// `rdm_ext_reviews::ops::filter_reviews`); a pure mapper, like every other
/// `*_to_json` here. When `revision` is `Some`, the resulting JSON surfaces
/// the historical SHA in the `revision` field.
pub fn plan_to_json(
    slug: &str,
    doc: &Document<Plan>,
    reviews: &[(String, Document<Review>)],
    revision: Option<&str>,
) -> PlanJson {
    let fm = &doc.frontmatter;
    PlanJson {
        slug: slug.to_string(),
        project: fm.project.clone(),
        title: fm.title.clone(),
        status: fm.status,
        implements: format!("rdm:{}", fm.implements.label()),
        supersedes: fm.supersedes.as_ref().map(|r| format!("rdm:{}", r.label())),
        created: fm.created,
        updated: fm.updated,
        body: doc.body.clone(),
        reviews: reviews
            .iter()
            .map(|(id, rd)| PlanReviewRefJson {
                id: id.clone(),
                author: rd.frontmatter.author.clone(),
                state: rd.frontmatter.state,
                verdict: rd.frontmatter.verdict,
                submitted: rd.frontmatter.submitted,
            })
            .collect(),
        change_reviews: Vec::new(),
        revision: revision.map(String::from),
    }
}

/// Build the [`PlanJson`] `plan show` prints: [`plan_to_json`] with the
/// reviews on the plan, plus the `change/` reviews of the code written
/// against it (those [`plan_change_review_to_json`] maps).
pub fn plan_detail_to_json(
    slug: &str,
    doc: &Document<Plan>,
    reviews: &[(String, Document<Review>)],
    change_reviews: &[(String, Document<Review>)],
    revision: Option<&str>,
) -> PlanJson {
    plan_to_json(slug, doc, reviews, revision).with_change_reviews(
        change_reviews
            .iter()
            .filter_map(|(id, rd)| plan_change_review_to_json(id, rd))
            .collect(),
    )
}

/// Build a [`PlanSummaryJson`] from a plan document and its slug.
pub fn plan_summary_to_json(slug: &str, doc: &Document<Plan>) -> PlanSummaryJson {
    let fm = &doc.frontmatter;
    PlanSummaryJson {
        slug: slug.to_string(),
        title: fm.title.clone(),
        status: fm.status,
        implements: format!("rdm:{}", fm.implements.label()),
        supersedes: fm.supersedes.as_ref().map(|r| format!("rdm:{}", r.label())),
        created: fm.created,
        updated: fm.updated,
    }
}

/// Build a [`PlanRefJson`] back-reference from a plan document and its slug,
/// for embedding in the phase or task the plan implements.
pub fn plan_ref_to_json(slug: &str, doc: &Document<Plan>) -> PlanRefJson {
    PlanRefJson {
        slug: slug.to_string(),
        title: doc.frontmatter.title.clone(),
        status: doc.frontmatter.status,
    }
}

/// Build a [`ProjectJson`] from a project document.
pub fn project_to_json(doc: &Document<Project>) -> ProjectJson {
    let fm = &doc.frontmatter;
    ProjectJson {
        name: fm.name.clone(),
        title: fm.title.clone(),
        body: doc.body.clone(),
        source: fm.source.clone(),
    }
}

/// The JSON `(reason, reason_note)` pair for a target's
/// [`TargetReason`](crate::kind_links::TargetReason) — the one mapping
/// shared by `rdm_ext_reviews::json::CommentTargetJson` and
/// [`CodeAnnotationJson`], so a review
/// comment's target and a code annotation word a reason identically.
///
/// ```
/// use rdm_core::json::target_reason_json;
/// use rdm_core::kind_links::TargetReason;
///
/// assert_eq!(target_reason_json(None), (None, None));
/// assert_eq!(
///     target_reason_json(Some(&TargetReason::NotRecorded)),
///     (Some("not-recorded".to_string()), None)
/// );
/// ```
#[must_use]
pub fn target_reason_json(
    reason: Option<&crate::kind_links::TargetReason>,
) -> (Option<String>, Option<String>) {
    use crate::kind_links::TargetReason;
    match reason {
        None => (None, None),
        Some(TargetReason::Stored(state)) => (Some(state.as_str().to_string()), None),
        Some(TargetReason::NotRecorded) => (Some(ANCHOR_STATE_NOT_RECORDED.to_string()), None),
        Some(TargetReason::Ineligible(note)) => {
            (Some("ineligible".to_string()), Some(note.clone()))
        }
    }
}

/// The JSON reading of an absent `anchor_state` on an anchorless comment.
///
/// Reserved: it is never an [`AnchorState`](crate::model::AnchorState)
/// value, and `AnchorState::from_str` rejects it.
pub const ANCHOR_STATE_NOT_RECORDED: &str = "not-recorded";

// ---------------------------------------------------------------------------
// Link types
// ---------------------------------------------------------------------------

/// The documented JSON shape for a resolved `rdm:` link: `kind` is always
/// present, every other field is present only when it applies to that kind
/// (`path`/`exists` for `"item"`; `path`/`rev`/`line`/`end_line`/`web_url`
/// for `"code"`; `rev`/`web_url` for `"commit"`) — see [`resolved_to_json`].
#[derive(Debug, Clone, Serialize)]
pub struct ResolvedLinkJson {
    /// `"item"`, `"code"`, `"commit"`, or `"broken"`.
    pub kind: &'static str,
    /// Item kind: the plan-repo-relative path to the target document.
    /// Code kind: the source path, relative to the source repository root.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Code and commit kinds: the resolved revision (for a commit, the SHA
    /// exactly as the link wrote it).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rev: Option<String>,
    /// Code kind only: the start line, if the link named one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
    /// Code kind only: the end line, if the link named a range.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end_line: Option<u32>,
    /// Code and commit kinds: the GitHub-style web URL (`/blob/…` for code,
    /// `/commit/<sha>` for a commit), if the project has a `source`
    /// configured.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub web_url: Option<String>,
    /// Item kind only: whether the target currently exists.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exists: Option<bool>,
    /// Broken kind only: why resolution could not proceed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// Builds the documented flat JSON shape for a [`Resolved`] link.
///
/// `item_path` is supplied by the caller for [`Resolved::Item`] — core's
/// [`Resolved`] type doesn't carry a path (see `resolve_item_link`'s doc
/// comment), so a caller that wants one (`rdm-cli`'s `link resolve`/`link
/// list`) computes it via [`crate::paths::roadmap_path`]/`phase_path`/
/// `task_path`, resolving a numeric phase stem first, and passes it through
/// here. Ignored for `Resolved::Code`/`Resolved::Commit`/`Resolved::Broken`.
#[must_use]
pub fn resolved_to_json(resolved: &Resolved, item_path: Option<&str>) -> ResolvedLinkJson {
    match resolved {
        Resolved::Item { exists, .. } => ResolvedLinkJson {
            kind: "item",
            path: item_path.map(str::to_string),
            rev: None,
            line: None,
            end_line: None,
            web_url: None,
            exists: Some(*exists),
            reason: None,
        },
        Resolved::Code {
            path,
            rev,
            lines,
            web_url,
        } => ResolvedLinkJson {
            kind: "code",
            path: Some(path.clone()),
            rev: rev.clone(),
            line: lines.map(|(start, _)| start),
            end_line: lines.and_then(|(_, end)| end),
            web_url: web_url.clone(),
            exists: None,
            reason: None,
        },
        Resolved::Commit { rev, web_url } => ResolvedLinkJson {
            kind: "commit",
            path: None,
            rev: Some(rev.clone()),
            line: None,
            end_line: None,
            web_url: web_url.clone(),
            exists: None,
            reason: None,
        },
        Resolved::Broken { reason } => ResolvedLinkJson {
            kind: "broken",
            path: None,
            rev: None,
            line: None,
            end_line: None,
            web_url: None,
            exists: None,
            reason: Some(reason.clone()),
        },
    }
}

/// One outgoing link from a document, resolved — the JSON shape `rdm-cli`'s
/// `link list` emits per entry.
#[derive(Debug, Clone, Serialize)]
pub struct OutgoingLinkJson {
    /// The raw `rdm:` URI text, as written in the document.
    pub uri: String,
    /// The resolved link.
    #[serde(flatten)]
    pub resolved: ResolvedLinkJson,
}

/// Builds an [`OutgoingLinkJson`] from a link's raw URI text and its already
/// [`resolved_to_json`]-mapped resolution.
#[must_use]
pub fn outgoing_link_to_json(uri: &str, resolved: ResolvedLinkJson) -> OutgoingLinkJson {
    OutgoingLinkJson {
        uri: uri.to_string(),
        resolved,
    }
}

/// One document referencing a backlink target, in JSON.
///
/// `range_start`/`range_end` are present for a body link and omitted for a
/// frontmatter reference, which carries `field` (and `via`, for a
/// transitive one) instead — see [`crate::ops::links::BacklinkRef`].
#[derive(Debug, Clone, Serialize)]
pub struct BacklinkEntryJson {
    /// The referencing document.
    #[serde(flatten)]
    pub document: ReferringDoc,
    /// Byte offset of the link's start within that document's body.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub range_start: Option<usize>,
    /// Byte offset of the link's end within that document's body.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub range_end: Option<usize>,
    /// The frontmatter field the reference lives in, for a structural
    /// backlink.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field: Option<&'static str>,
    /// The intermediate document a transitive reference was reached
    /// through, as a `rdm:` URI.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub via: Option<String>,
}

/// The JSON provenance keys of one [`crate::ops::links::BacklinkRef`]: a body
/// link's `range_start`/`range_end`, or a frontmatter reference's `field`
/// and (for a transitive one) `via` URI. Shared by every JSON shape that
/// carries a `BacklinkRef`.
struct BacklinkRefJsonParts {
    range_start: Option<usize>,
    range_end: Option<usize>,
    field: Option<&'static str>,
    via: Option<String>,
}

fn backlink_ref_json_parts(reference: &crate::ops::links::BacklinkRef) -> BacklinkRefJsonParts {
    match reference {
        crate::ops::links::BacklinkRef::Body { byte_range } => BacklinkRefJsonParts {
            range_start: Some(byte_range.start),
            range_end: Some(byte_range.end),
            field: None,
            via: None,
        },
        crate::ops::links::BacklinkRef::Field { field, via } => BacklinkRefJsonParts {
            range_start: None,
            range_end: None,
            field: Some(*field),
            via: via.as_ref().map(|r| format!("rdm:{}", r.label())),
        },
        crate::ops::links::BacklinkRef::Anchor => BacklinkRefJsonParts {
            range_start: None,
            range_end: None,
            field: None,
            via: None,
        },
    }
}

/// An inclusive line range in JSON: a single line has `end == start`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct LineRangeJson {
    /// First line (1-based).
    pub start: u32,
    /// Last line (1-based, inclusive).
    pub end: u32,
}

/// One document or review comment annotating a code location, in JSON —
/// an entry of `rdm backlinks rdm:src…`'s array, shaped for a UI consumer:
/// every key's presence is stated rather than inferred.
///
/// Built by [`code_annotation_to_json`] from a
/// [`CodeAnnotation`](crate::ops::links::CodeAnnotation).
#[derive(Debug, Clone, Serialize)]
pub struct CodeAnnotationJson {
    /// The annotating document (`kind` plus its identity; a review comment
    /// carries `id` and `comment`).
    #[serde(flatten)]
    pub document: ReferringDoc,
    /// Where in that document the annotation was found: `body` (an
    /// `rdm:src` link in its markdown), `field` (a change review's
    /// `head`/`base`/`applied_commit`) or `anchor` (a review comment's own
    /// anchor). Always present.
    pub found_in: &'static str,
    /// Byte offset of a body link's start. Body only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub range_start: Option<usize>,
    /// Byte offset of a body link's end. Body only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub range_end: Option<usize>,
    /// The frontmatter field a structural reference lives in. Field only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field: Option<&'static str>,
    /// The intermediate document a transitive reference was reached
    /// through, as an `rdm:` URI. Never set on a code annotation today.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub via: Option<String>,
    /// The annotated location as an `rdm:src` link `rdm link resolve`
    /// accepts. Always present.
    pub link: String,
    /// Repo-relative path. Absent at commit level.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// The revision the annotation is pinned to. Absent for a floating
    /// document link (no `@rev` and no stamped commit).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rev: Option<String>,
    /// The annotated line range. Present exactly when the annotation has
    /// one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lines: Option<LineRangeJson>,
    /// `range`, `file` or `commit`. Always present.
    pub level: &'static str,
    /// Why a review comment's target is coarser than an intact anchor: its
    /// stored `anchor_state`, `not-recorded`, or `ineligible`. Absent when
    /// intact, and for every document link.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// The read-time ineligibility note. Only with `reason: "ineligible"`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason_note: Option<String>,
    /// Whether the comment's rung was chosen fail-open because the source
    /// repository could not say whether its path exists. Always present.
    pub unverified: bool,
}

/// The JSON spelling of a [`BacklinkRef`](crate::ops::links::BacklinkRef)'s kind.
fn found_in(reference: &crate::ops::links::BacklinkRef) -> &'static str {
    match reference {
        crate::ops::links::BacklinkRef::Body { .. } => "body",
        crate::ops::links::BacklinkRef::Field { .. } => "field",
        crate::ops::links::BacklinkRef::Anchor => "anchor",
    }
}

/// Builds a [`CodeAnnotationJson`] from a
/// [`CodeAnnotation`](crate::ops::links::CodeAnnotation).
#[must_use]
pub fn code_annotation_to_json(
    annotation: &crate::ops::links::CodeAnnotation,
) -> CodeAnnotationJson {
    let BacklinkRefJsonParts {
        range_start,
        range_end,
        field,
        via,
    } = backlink_ref_json_parts(&annotation.reference);
    let (path, rev, lines) = match &annotation.link {
        crate::link::Link::Code { path, rev, lines } => (
            Some(path.clone()),
            rev.clone(),
            lines.map(|(start, end)| LineRangeJson {
                start,
                end: end.unwrap_or(start),
            }),
        ),
        crate::link::Link::Commit { rev } => (None, Some(rev.clone()), None),
        crate::link::Link::Doc(_) => (None, None, None),
    };
    let (reason, reason_note) = target_reason_json(annotation.reason.as_ref());
    CodeAnnotationJson {
        document: annotation.document.clone(),
        found_in: found_in(&annotation.reference),
        range_start,
        range_end,
        field,
        via,
        link: annotation.link.to_string(),
        path,
        rev,
        lines,
        level: annotation.level.as_str(),
        reason,
        reason_note,
        unverified: annotation.unverified,
    }
}

/// Builds a [`BacklinkEntryJson`] from a [`BacklinkEntry`].
#[must_use]
pub fn backlink_entry_to_json(entry: &BacklinkEntry) -> BacklinkEntryJson {
    let BacklinkRefJsonParts {
        range_start,
        range_end,
        field,
        via,
    } = backlink_ref_json_parts(&entry.reference);
    BacklinkEntryJson {
        document: entry.document.clone(),
        range_start,
        range_end,
        field,
        via,
    }
}

/// One dangling item link, in JSON.
#[derive(Debug, Clone, Serialize)]
pub struct DanglingLinkJson {
    /// The document the link was found in.
    #[serde(flatten)]
    pub document: ReferringDoc,
    /// Byte offset of the link's start within that document's body.
    pub range_start: usize,
    /// Byte offset of the link's end within that document's body.
    pub range_end: usize,
    /// The raw `rdm:` URI text, as written in the document.
    pub uri: String,
    /// The missing target, in `<kind>/<id>` reference syntax.
    pub target: String,
}

/// One malformed `rdm:` link destination, in JSON.
#[derive(Debug, Clone, Serialize)]
pub struct LinkDiagnosticJson {
    /// The document the malformed link was found in.
    #[serde(flatten)]
    pub document: ReferringDoc,
    /// Byte offset of the link's start within that document's body.
    pub range_start: usize,
    /// Byte offset of the link's end within that document's body.
    pub range_end: usize,
    /// The raw, unparsed `rdm:` destination text.
    pub uri: String,
    /// Why the destination failed to parse.
    pub error: String,
}

/// One code link found missing at its pinned revision, in JSON.
#[derive(Debug, Clone, Serialize)]
pub struct MissingAtRevJson {
    /// The document the link was found in.
    #[serde(flatten)]
    pub document: ReferringDoc,
    /// Byte offset of the link's start within that document's body.
    pub range_start: usize,
    /// Byte offset of the link's end within that document's body.
    pub range_end: usize,
    /// Path to the file, relative to the source repository root.
    pub path: String,
    /// The revision the path was checked at.
    pub rev: String,
}

/// One commit link (`rdm:src@<sha>`) whose revision did not resolve in the
/// verifying checkout, in JSON. Reported, never failing.
///
/// `range_start`/`range_end` are present for a link written in a body; a
/// change review's structural reference (`head`, `base`, `applied_commit`)
/// carries `field` instead — the same split as [`BacklinkEntryJson`].
#[derive(Debug, Clone, Serialize)]
pub struct UnresolvedCommitJson {
    /// The document the link was found in.
    #[serde(flatten)]
    pub document: ReferringDoc,
    /// Byte offset of the link's start within that document's body, for a
    /// body link.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub range_start: Option<usize>,
    /// Byte offset of the link's end within that document's body, for a
    /// body link.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub range_end: Option<usize>,
    /// The review frontmatter field (`head`, `base`, `applied_commit`) the
    /// reference lives in, for a structural reference.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field: Option<&'static str>,
    /// The `rdm:` URI text.
    pub uri: String,
    /// The commit SHA exactly as the link wrote it.
    pub rev: String,
}

/// The full `link check` report, in JSON.
#[derive(Debug, Clone, Serialize)]
pub struct LinkCheckReportJson {
    /// The document reference the check was scoped to, or absent for a
    /// project-wide check.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on: Option<String>,
    /// Count of successfully-parsed links resolved.
    pub links_checked: usize,
    /// Count of code links found (a caller's path-verification worklist
    /// size).
    pub code_links_checked: usize,
    /// Count of commit links (`rdm:src@<sha>`) found (a caller's
    /// commit-verification worklist size).
    pub commit_links_checked: usize,
    /// Item links whose target does not exist.
    pub dangling: Vec<DanglingLinkJson>,
    /// Malformed `rdm:` destinations found while parsing.
    pub diagnostics: Vec<LinkDiagnosticJson>,
    /// Code links found missing at their pinned revision, distinct from
    /// `dangling` (an item-link concern) and `diagnostics` (a parse-error
    /// concern).
    pub missing_at_rev: Vec<MissingAtRevJson>,
    /// Commit links whose revision did not resolve in the verifying checkout.
    /// Always serialized (empty when none). Non-fatal: never counted toward
    /// the check's exit status.
    pub unresolved_commits: Vec<UnresolvedCommitJson>,
    /// Set when checkout-aware path verification did not run (not inside a
    /// checkout, or built without git support).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path_verification_skipped: Option<String>,
}

/// Builds a [`LinkCheckReportJson`] from a
/// [`LinkCheckReport`](crate::ops::links::LinkCheckReport).
///
/// `on` is the `--on` reference the check was scoped to (as passed on the
/// command line), or `None` for a project-wide check.
#[must_use]
pub fn link_check_report_to_json(
    report: &crate::ops::links::LinkCheckReport,
    on: Option<&str>,
) -> LinkCheckReportJson {
    LinkCheckReportJson {
        on: on.map(str::to_string),
        links_checked: report.links_checked,
        code_links_checked: report.code_links.len(),
        commit_links_checked: report.commit_links.len(),
        dangling: report
            .dangling
            .iter()
            .map(|d| DanglingLinkJson {
                document: d.document.clone(),
                range_start: d.byte_range.start,
                range_end: d.byte_range.end,
                uri: d.uri.clone(),
                target: d.target.label(),
            })
            .collect(),
        diagnostics: report
            .diagnostics
            .iter()
            .map(|d| LinkDiagnosticJson {
                document: d.document.clone(),
                range_start: d.diagnostic.range.start,
                range_end: d.diagnostic.range.end,
                uri: d.diagnostic.uri.clone(),
                error: d.diagnostic.error.to_string(),
            })
            .collect(),
        missing_at_rev: report
            .missing_at_rev
            .iter()
            .map(|m| MissingAtRevJson {
                document: m.document.clone(),
                range_start: m.byte_range.start,
                range_end: m.byte_range.end,
                path: m.path.clone(),
                rev: m.rev.clone(),
            })
            .collect(),
        unresolved_commits: report
            .unresolved_commits
            .iter()
            .map(|c| {
                let parts = backlink_ref_json_parts(&c.reference);
                UnresolvedCommitJson {
                    document: c.document.clone(),
                    range_start: parts.range_start,
                    range_end: parts.range_end,
                    field: parts.field,
                    uri: c.uri.clone(),
                    rev: c.rev.clone(),
                }
            })
            .collect(),
        path_verification_skipped: report.path_verification_skipped.clone(),
    }
}

// ---------------------------------------------------------------------------
// Working-tree types (`rdm status` / `rdm commit` / `rdm discard`)
// ---------------------------------------------------------------------------

/// The kind of an uncommitted change to one path, relative to HEAD.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum FileChangeKindJson {
    /// A new file not present in HEAD.
    Added,
    /// An existing file whose content differs from HEAD.
    Modified,
    /// A file present in HEAD but missing from the working directory.
    Deleted,
}

/// One uncommitted path and how it differs from HEAD.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FileChangeJson {
    /// Repo-relative path of the file.
    pub path: String,
    /// How the file differs from HEAD.
    pub change: FileChangeKindJson,
}

/// The uncommitted working tree, partitioned by who authored each path.
///
/// Shared by `rdm status`, `rdm commit` and `rdm discard`, so all three
/// describe the same tree the same way. In the whole-tree (`--all`) view
/// every path is in `user` and the other two lists are empty.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct ChangesJson {
    /// Paths this session's changeset authored.
    pub user: Vec<FileChangeJson>,
    /// Dirty paths another live or orphaned changeset claims.
    pub others: Vec<FileChangeJson>,
    /// Dirty paths no changeset claims at all.
    pub unattributed: Vec<FileChangeJson>,
}

/// A merge in progress in the plan repo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct MergeStateJson {
    /// Number of paths still carrying unresolved conflicts.
    pub unmerged: usize,
}

/// How the local branch compares with its remote tracking branch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SyncStatusJson {
    /// The remote name (e.g. `"origin"`).
    pub remote: String,
    /// The local branch name (e.g. `"main"`).
    pub branch: String,
    /// Commits the local branch has that the remote tracking branch lacks.
    pub ahead: usize,
    /// Commits the remote tracking branch has that the local branch lacks.
    pub behind: usize,
}

/// `rdm status --format json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StatusJson {
    /// The uncommitted working tree.
    pub changes: ChangesJson,
    /// The merge in progress, or `null` when there is none.
    pub merge: Option<MergeStateJson>,
    /// The sync state against `remote.default`, or `null` when no default
    /// remote is configured, there is no tracking ref, or it could not be
    /// determined.
    pub sync: Option<SyncStatusJson>,
}

/// `rdm commit --format json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CommitJson {
    /// The new commit's full SHA, or `null` when nothing was committed.
    pub commit: Option<String>,
    /// The changeset that was committed, or `null` for a whole-tree
    /// (`--all`) commit.
    pub changeset: Option<String>,
    /// Journaled paths skipped because their file no longer exists; they stay
    /// in the changeset's journal.
    pub skipped: Vec<String>,
    /// The harness-continuity advisory, when this commit is a symptom of a
    /// fragmented session.
    pub advisory: Option<String>,
    /// The working tree as it was before the commit.
    pub changes: ChangesJson,
}

/// `rdm discard --force --format json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DiscardJson {
    /// Whether an in-progress merge was aborted first.
    pub merge_aborted: bool,
    /// Paths restored to HEAD (or removed, for a path that was added).
    pub restored: Vec<String>,
    /// Paths left in place because another session changed them since this
    /// changeset last wrote them.
    pub skipped: Vec<String>,
    /// The working tree as it was before the discard.
    pub changes: ChangesJson,
}

// ---------------------------------------------------------------------------
// Worktree types
// ---------------------------------------------------------------------------

/// The structured identity of a roadmap, phase, or task: the target's own
/// fields (`kind`, then `roadmap`/`stem`/`slug`) plus its `ref` and
/// `review_ref` strings.
///
/// # Examples
///
/// ```
/// use rdm_core::item_ref::ItemRef;
/// use rdm_core::json::ItemRefJson;
/// use rdm_core::model::ReviewTarget;
///
/// let json = ItemRefJson::new(ReviewTarget::Item(ItemRef::Phase {
///     roadmap: "alpha".into(),
///     stem: "phase-1-setup".into(),
/// }))
/// .unwrap();
/// let value = serde_json::to_value(&json).unwrap();
/// assert_eq!(value["kind"], "phase");
/// assert_eq!(value["roadmap"], "alpha");
/// assert_eq!(value["stem"], "phase-1-setup");
/// assert_eq!(value["ref"], "alpha/phase-1-setup");
/// assert_eq!(value["review_ref"], "phase/alpha/phase-1-setup");
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ItemRefJson {
    /// The item, flattened into this object as `kind` plus its fields.
    #[serde(flatten)]
    pub target: ReviewTarget,
    /// The item reference (`<roadmap>`, `<roadmap>/<stem>`, or
    /// `task/<slug>`) — the grammar `rdm worktree` accepts.
    #[serde(rename = "ref")]
    pub item_ref: String,
    /// The review-target reference — the form `rdm review --on` accepts.
    pub review_ref: String,
}

impl ItemRefJson {
    /// Builds the block for a roadmap, phase, or task target; `None` for a
    /// plan or change target, which is not an item.
    #[must_use]
    pub fn new(target: ReviewTarget) -> Option<Self> {
        match target {
            ReviewTarget::Item(ItemRef::Plan { .. }) | ReviewTarget::Change { .. } => None,
            _ => {
                let (item_ref, review_ref) = refs(&target);
                Some(ItemRefJson {
                    target,
                    item_ref,
                    review_ref,
                })
            }
        }
    }
}

/// The current state of a worktree's item, as `rdm worktree current`
/// reports it: a phase's or task's `status`, or a roadmap's phase counts
/// under the same rule `roadmap show` uses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum ItemStateJson {
    /// A phase's status.
    Phase {
        /// Current status.
        status: PhaseStatus,
    },
    /// A task's status.
    Task {
        /// Current status.
        status: TaskStatus,
    },
    /// A roadmap's progress.
    Roadmap {
        /// Total number of phases.
        total_phases: usize,
        /// Number of terminal (`done` or `wont-fix`) phases.
        done_phases: usize,
        /// Progress as a human-readable string (e.g. "2/5 done").
        progress: String,
    },
}

/// Loads the state of the roadmap, phase, or task `target` names in
/// `project`; `Ok(None)` for a plan or change target.
///
/// # Errors
///
/// Returns the load error when the item does not exist or cannot be read.
pub fn item_state_json(
    store: &impl crate::store::Store,
    project: &str,
    target: &ReviewTarget,
) -> crate::error::Result<Option<ItemStateJson>> {
    Ok(match target {
        ReviewTarget::Item(ItemRef::Phase { roadmap, stem }) => Some(ItemStateJson::Phase {
            status: crate::io::load_phase(store, project, roadmap, stem)?
                .frontmatter
                .status,
        }),
        ReviewTarget::Item(ItemRef::Task { slug }) => Some(ItemStateJson::Task {
            status: crate::io::load_task(store, project, slug)?
                .frontmatter
                .status,
        }),
        ReviewTarget::Item(ItemRef::Roadmap { roadmap }) => {
            let phases = crate::ops::phase::list_phases(store, project, roadmap)?;
            let progress = PhaseProgress::of(&phases);
            Some(ItemStateJson::Roadmap {
                total_phases: progress.total,
                done_phases: progress.done,
                progress: progress.label,
            })
        }
        ReviewTarget::Item(ItemRef::Plan { .. }) | ReviewTarget::Change { .. } => None,
    })
}

/// One rdm worktree, as `rdm worktree add`/`list`/`current`/`remove`
/// report it.
///
/// Every object carries `item`, `branch` and `path`, plus the item's
/// structured identity ([`ItemRefJson`]) whenever the stored `item` string
/// parses. Each command then sets its own flag: `created` (`add`), `dirty`
/// (`list`), `rdm_managed` and the optional item `state` (`current`), or
/// `branch_deleted` (`remove`). Unset fields are omitted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WorktreeJson {
    /// The item string stored for the worktree (equals `ref` when it parses).
    pub item: String,
    /// The branch checked out in the worktree.
    pub branch: String,
    /// The worktree's absolute path.
    pub path: String,
    /// The item's structured identity, absent when `item` does not parse.
    #[serde(flatten)]
    pub item_ref: Option<ItemRefJson>,
    /// `add`: whether the worktree was created (`false` when it existed).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created: Option<bool>,
    /// `list`: whether the worktree has uncommitted changes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dirty: Option<bool>,
    /// `current`: whether an rdm marker identified the worktree (vs. the
    /// branch name alone).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rdm_managed: Option<bool>,
    /// `remove`: whether `--delete-branch` deleted the branch.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub branch_deleted: Option<bool>,
    /// `current`: the item's status or roadmap progress, when it could be
    /// loaded.
    #[serde(flatten)]
    pub state: Option<ItemStateJson>,
}

impl WorktreeJson {
    /// Builds the common fields; `target` is the parsed `item` string, if it
    /// parsed. Every command-specific field starts unset.
    #[must_use]
    pub fn new(
        item: &str,
        branch: &str,
        path: &std::path::Path,
        target: Option<ReviewTarget>,
    ) -> Self {
        WorktreeJson {
            item: item.to_string(),
            branch: branch.to_string(),
            path: path.display().to_string(),
            item_ref: target.and_then(ItemRefJson::new),
            created: None,
            dirty: None,
            rdm_managed: None,
            branch_deleted: None,
            state: None,
        }
    }
}

// ---------------------------------------------------------------------------
// Link migration
// ---------------------------------------------------------------------------

/// What `rdm migrate links` changed, or would change under `--dry-run`.
#[derive(Debug, Clone, Serialize)]
pub struct MigrateLinksJson {
    /// Whether this is a dry run, which stages nothing.
    pub dry_run: bool,
    /// Every document respelled, in report order.
    pub documents: Vec<MigratedDocumentJson>,
    /// The `min_rdm_version` `rdm.toml` is raised to, or `null` when it is
    /// not raised.
    pub min_rdm_version: Option<String>,
    /// Every bare reference left as written, to be respelled by hand; empty
    /// when there is none.
    pub skipped: Vec<SkippedReferenceJson>,
}

/// One bare reference `rdm migrate links` leaves as written.
#[derive(Debug, Clone, Serialize)]
pub struct SkippedReferenceJson {
    /// The document's path in the plan repo.
    pub path: String,
    /// The project it belongs to.
    pub project: String,
    /// `roadmap`, `plan` or `review`.
    pub kind: &'static str,
    /// The roadmap slug, plan slug or review id.
    pub id: String,
    /// The reference field the entry is in.
    pub field: &'static str,
    /// The entry's bare value, as read.
    pub value: String,
    /// Why it is left: `anchored`, `alias` or `multi-line-block`.
    pub reason: &'static str,
}

/// One document `rdm migrate links` respells.
#[derive(Debug, Clone, Serialize)]
pub struct MigratedDocumentJson {
    /// The document's path in the plan repo.
    pub path: String,
    /// The project it belongs to.
    pub project: String,
    /// `roadmap`, `plan` or `review`.
    pub kind: &'static str,
    /// The roadmap slug, plan slug or review id.
    pub id: String,
    /// The reference fields respelled in it.
    pub fields: Vec<String>,
}

impl MigrateLinksJson {
    /// The JSON report of `migration`; `dry_run` says whether it was staged.
    pub fn new(migration: &crate::ops::migrate::LinkMigration, dry_run: bool) -> Self {
        MigrateLinksJson {
            dry_run,
            documents: migration
                .documents
                .iter()
                .map(|doc| MigratedDocumentJson {
                    path: doc.path.as_str().to_string(),
                    project: doc.project.clone(),
                    kind: doc.kind,
                    id: doc.id.clone(),
                    fields: doc.fields.iter().map(|f| f.to_string()).collect(),
                })
                .collect(),
            min_rdm_version: migration.min_rdm_version.as_ref().map(|v| v.to_string()),
            skipped: migration
                .skipped
                .iter()
                .map(|skip| SkippedReferenceJson {
                    path: skip.path.as_str().to_string(),
                    project: skip.project.clone(),
                    kind: skip.kind,
                    id: skip.id.clone(),
                    field: skip.field,
                    value: skip.value.clone(),
                    reason: skip.reason.as_str(),
                })
                .collect(),
        }
    }
}

// ---------------------------------------------------------------------------
// Configuration: `rdm config get`/`list`, `rdm verify resolve`
// ---------------------------------------------------------------------------

/// One resolved configuration key (`config.get`): its value and where it
/// came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ConfigValueJson {
    /// The configuration key.
    pub key: String,
    /// The resolved value, in the string form `rdm config get` prints.
    pub value: String,
    /// Where the value came from, as `rdm config get` names it
    /// (`repo config`, `environment variable`, …).
    pub source: String,
}

/// Build a [`ConfigValueJson`] from a resolved key.
pub fn config_value_to_json(key: &str, resolved: &ResolvedValue<String>) -> ConfigValueJson {
    ConfigValueJson {
        key: key.to_string(),
        value: resolved.value.clone(),
        source: resolved.source.to_string(),
    }
}

/// One row of `rdm config list` (`config.list`): a set key carries `value`
/// and `source`, an unset key neither, and a key whose resolution failed
/// (an invalid environment override) carries `error` instead.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ConfigEntryJson {
    /// The configuration key.
    pub key: String,
    /// The resolved value, when the key is set.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    /// Where the value came from, when the key is set.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// Why the key could not be resolved.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Build a [`ConfigEntryJson`] from one key's resolution, as
/// [`crate::config::resolve_keys`] returns it.
pub fn config_entry_to_json(
    key: &str,
    resolved: &crate::error::Result<Option<ResolvedValue<String>>>,
) -> ConfigEntryJson {
    let (value, source, error) = match resolved {
        Ok(Some(resolved)) => (
            Some(resolved.value.clone()),
            Some(resolved.source.to_string()),
            None,
        ),
        Ok(None) => (None, None, None),
        Err(e) => (None, None, Some(e.to_string())),
    };
    ConfigEntryJson {
        key: key.to_string(),
        value,
        source,
        error,
    }
}

/// `rdm verify resolve --format json`: whether a verification command is
/// configured for the project, and the command.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct VerifyResolveJson {
    /// The configured command; `null` when none is.
    pub command: Option<String>,
    /// Whether a command is configured — the field callers key off.
    pub resolved: bool,
}

/// Build a [`VerifyResolveJson`] from [`crate::config::resolve_verify`]'s
/// answer.
pub fn verify_resolve_to_json(resolved: Option<&ResolvedValue<String>>) -> VerifyResolveJson {
    let command = resolved.map(|r| r.value.clone());
    VerifyResolveJson {
        resolved: command.is_some(),
        command,
    }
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
    use crate::model::{PhaseStatus, Priority, TaskStatus};
    use chrono::NaiveDate;

    fn make_phase_doc(num: u32, title: &str, status: PhaseStatus) -> Document<Phase> {
        Document {
            frontmatter: Phase {
                phase: num,
                title: title.to_string(),
                status,
                tags: None,
                completed: if status == PhaseStatus::Done {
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

    fn make_roadmap_doc(project: &str, slug: &str, title: &str) -> Document<Roadmap> {
        Document {
            frontmatter: Roadmap {
                project: project.to_string(),
                roadmap: slug.to_string(),
                title: title.to_string(),
                phases: Vec::new(),
                dependencies: None,
                priority: None,
                tags: None,
            },
            body: String::new(),
            unknown: crate::document::UnknownKeys::default(),
        }
    }

    fn make_task_doc(slug: &str, project: &str) -> Document<Task> {
        Document {
            frontmatter: Task {
                project: project.to_string(),
                title: format!("Task {slug}"),
                status: TaskStatus::Open,
                priority: Priority::Medium,
                created: NaiveDate::from_ymd_opt(2026, 3, 15).unwrap(),
                tags: None,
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

    #[test]
    fn roadmap_to_json_includes_phases() {
        let doc = make_roadmap_doc("acme", "alpha", "Alpha");
        let phases = vec![
            (
                "phase-1-setup".to_string(),
                make_phase_doc(1, "Setup", PhaseStatus::Done),
            ),
            (
                "phase-2-impl".to_string(),
                make_phase_doc(2, "Impl", PhaseStatus::InProgress),
            ),
        ];
        let json = roadmap_to_json(&doc, &phases, None);
        assert_eq!(json.slug, "alpha");
        assert_eq!(json.phases.len(), 2);
        assert_eq!(json.phases[0].stem, "phase-1-setup");
        assert_eq!(json.phases[1].status, PhaseStatus::InProgress);
    }

    #[test]
    fn roadmap_summary_progress_labels() {
        let doc = make_roadmap_doc("acme", "a", "A");
        // No phases
        let s = roadmap_summary_to_json(&doc, &[]);
        assert_eq!(s.progress, "no phases");

        // All done
        let phases = vec![("p1".to_string(), make_phase_doc(1, "P1", PhaseStatus::Done))];
        let s = roadmap_summary_to_json(&doc, &phases);
        assert_eq!(s.progress, "complete");

        // Partial
        let phases = vec![
            ("p1".to_string(), make_phase_doc(1, "P1", PhaseStatus::Done)),
            (
                "p2".to_string(),
                make_phase_doc(2, "P2", PhaseStatus::InProgress),
            ),
        ];
        let s = roadmap_summary_to_json(&doc, &phases);
        assert_eq!(s.progress, "1/2 done");
    }

    #[test]
    fn roadmap_summary_to_json_counts_wont_fix_as_done() {
        let doc = make_roadmap_doc("acme", "a", "A");
        let phases = vec![
            ("p1".to_string(), make_phase_doc(1, "P1", PhaseStatus::Done)),
            (
                "p2".to_string(),
                make_phase_doc(2, "P2", PhaseStatus::WontFix),
            ),
        ];
        let s = roadmap_summary_to_json(&doc, &phases);
        assert_eq!(s.done_phases, 2);
        assert_eq!(s.progress, "complete");
    }

    #[test]
    fn task_to_json_fields() {
        let doc = make_task_doc("fix-bug", "acme");
        let json = task_to_json("fix-bug", &doc, None);
        assert_eq!(json.slug, "fix-bug");
        assert_eq!(json.project, "acme");
        assert_eq!(json.status, TaskStatus::Open);
    }

    #[test]
    fn task_to_json_carries_close_reason() {
        let mut doc = make_task_doc("dup", "acme");
        doc.frontmatter.status = TaskStatus::WontFix;
        doc.frontmatter.close_reason = Some("superseded by task/survivor".to_string());
        let json = task_to_json("dup", &doc, None);
        assert_eq!(
            json.close_reason.as_deref(),
            Some("superseded by task/survivor")
        );
        let serialized = serde_json::to_string(&json).unwrap();
        assert!(serialized.contains("\"close_reason\":\"superseded by task/survivor\""));
    }

    #[test]
    fn close_reason_skipped_when_none() {
        let doc = make_task_doc("t", "p");
        let json = task_to_json("t", &doc, None);
        assert!(json.close_reason.is_none());
        let serialized = serde_json::to_string(&json).unwrap();
        assert!(!serialized.contains("close_reason"));
    }

    #[test]
    fn task_to_json_carries_started_head() {
        let mut doc = make_task_doc("t", "p");
        doc.frontmatter.started_head = Some("deadbeef".to_string());
        let json = task_to_json("t", &doc, None);
        assert_eq!(json.started_head.as_deref(), Some("deadbeef"));
        let serialized = serde_json::to_string(&json).unwrap();
        assert!(serialized.contains("\"started_head\":\"deadbeef\""));
    }

    #[test]
    fn started_head_skipped_when_none() {
        let doc = make_task_doc("t", "p");
        let json = task_to_json("t", &doc, None);
        assert!(json.started_head.is_none());
        let serialized = serde_json::to_string(&json).unwrap();
        assert!(!serialized.contains("started_head"));
    }

    #[test]
    fn phase_to_json_carries_started_head() {
        let mut doc = make_phase_doc(1, "Setup", PhaseStatus::InProgress);
        doc.frontmatter.started_head = Some("cafef00d".to_string());
        let json = phase_to_json("phase-1-setup", &doc, "acme", None, None, None);
        assert_eq!(json.started_head.as_deref(), Some("cafef00d"));
        let serialized = serde_json::to_string(&json).unwrap();
        assert!(serialized.contains("\"started_head\":\"cafef00d\""));
    }

    #[test]
    fn phase_summary_fields() {
        let doc = make_phase_doc(3, "Review", PhaseStatus::NotStarted);
        let s = phase_summary_to_json("rm", "phase-3-review", &doc);
        assert_eq!(s.number, 3);
        assert_eq!(s.stem, "phase-3-review");
        assert_eq!(s.status, PhaseStatus::NotStarted);
    }

    #[test]
    fn optional_fields_skipped_when_none() {
        let doc = make_task_doc("t", "p");
        let json = task_to_json("t", &doc, None);
        let serialized = serde_json::to_string(&json).unwrap();
        assert!(!serialized.contains("tags"));

        let phase_doc = make_phase_doc(1, "X", PhaseStatus::NotStarted);
        let pj = phase_to_json("phase-1-x", &phase_doc, "rm", None, None, None);
        let serialized = serde_json::to_string(&pj).unwrap();
        assert!(!serialized.contains("completed"));
        assert!(!serialized.contains("tags"));

        let psj = phase_summary_to_json("rm", "phase-1-x", &phase_doc);
        let serialized = serde_json::to_string(&psj).unwrap();
        assert!(!serialized.contains("tags"));

        let rm_doc = make_roadmap_doc("acme", "alpha", "Alpha");
        let rj = roadmap_to_json(&rm_doc, &[], None);
        let serialized = serde_json::to_string(&rj).unwrap();
        assert!(!serialized.contains("tags"));

        let rsj = roadmap_summary_to_json(&rm_doc, &[]);
        let serialized = serde_json::to_string(&rsj).unwrap();
        assert!(!serialized.contains("tags"));
    }

    #[test]
    fn roadmap_and_phase_tags_round_trip_through_json() {
        let mut rm_doc = make_roadmap_doc("acme", "alpha", "Alpha");
        rm_doc.frontmatter.tags = Some(vec!["api".to_string(), "cli".to_string()]);
        let rj = roadmap_to_json(&rm_doc, &[], None);
        assert_eq!(rj.tags, Some(vec!["api".to_string(), "cli".to_string()]));
        let rsj = roadmap_summary_to_json(&rm_doc, &[]);
        assert_eq!(rsj.tags, Some(vec!["api".to_string(), "cli".to_string()]));

        let mut p_doc = make_phase_doc(1, "X", PhaseStatus::NotStarted);
        p_doc.frontmatter.tags = Some(vec!["infra".to_string()]);
        let pj = phase_to_json("phase-1-x", &p_doc, "rm", None, None, None);
        assert_eq!(pj.tags, Some(vec!["infra".to_string()]));
        let psj = phase_summary_to_json("rm", "phase-1-x", &p_doc);
        assert_eq!(psj.tags, Some(vec!["infra".to_string()]));
    }

    #[test]
    fn project_to_json_fields() {
        let doc = Document {
            frontmatter: Project {
                name: "acme".to_string(),
                title: "Acme Corp".to_string(),
                source: None,
            },
            body: "Project description.".to_string(),
            unknown: crate::document::UnknownKeys::default(),
        };
        let json = project_to_json(&doc);
        assert_eq!(json.name, "acme");
        assert_eq!(json.title, "Acme Corp");
        assert_eq!(json.body, "Project description.");
    }

    #[test]
    fn item_json_carries_ref_and_review_ref_per_kind() {
        let rm_doc = make_roadmap_doc("acme", "alpha", "Alpha");
        let phase_doc = make_phase_doc(1, "Setup", PhaseStatus::InProgress);
        let phases = vec![("phase-1-setup".to_string(), phase_doc.clone())];
        let rj = roadmap_to_json(&rm_doc, &phases, None);
        assert_eq!(rj.item_ref, "alpha");
        assert_eq!(rj.review_ref, "roadmap/alpha");
        assert_eq!(rj.phases[0].item_ref, "alpha/phase-1-setup");
        assert_eq!(rj.phases[0].review_ref, "phase/alpha/phase-1-setup");
        let rsj = roadmap_summary_to_json(&rm_doc, &phases);
        assert_eq!(
            (rsj.item_ref.as_str(), rsj.review_ref.as_str()),
            ("alpha", "roadmap/alpha")
        );

        let pj = phase_to_json("phase-1-setup", &phase_doc, "alpha", None, None, None);
        assert_eq!(pj.item_ref, "alpha/phase-1-setup");
        assert_eq!(pj.review_ref, "phase/alpha/phase-1-setup");

        let task_doc = make_task_doc("fix-bug", "acme");
        let tj = task_to_json("fix-bug", &task_doc, None);
        assert_eq!(
            (tj.item_ref.as_str(), tj.review_ref.as_str()),
            ("task/fix-bug", "task/fix-bug")
        );
        let tsj = task_summary_to_json("fix-bug", &task_doc);
        assert_eq!(tsj.item_ref, "task/fix-bug");

        let value = serde_json::to_value(&rj).unwrap();
        assert_eq!(value["ref"], "alpha");
        assert_eq!(value["phases"][0]["ref"], "alpha/phase-1-setup");
    }

    #[test]
    fn roadmap_to_json_progress_counts_wont_fix_as_done() {
        let doc = make_roadmap_doc("acme", "a", "A");
        let phases = vec![
            ("p1".to_string(), make_phase_doc(1, "P1", PhaseStatus::Done)),
            (
                "p2".to_string(),
                make_phase_doc(2, "P2", PhaseStatus::WontFix),
            ),
            (
                "p3".to_string(),
                make_phase_doc(3, "P3", PhaseStatus::InProgress),
            ),
        ];
        let json = roadmap_to_json(&doc, &phases, None);
        assert_eq!(json.total_phases, 3);
        assert_eq!(json.done_phases, 2);
        assert_eq!(json.progress, "2/3 done");
    }

    #[test]
    fn roadmap_json_phases_are_summaries_without_body() {
        let doc = make_roadmap_doc("acme", "alpha", "Alpha");
        let mut phase_doc = make_phase_doc(1, "Setup", PhaseStatus::InProgress);
        phase_doc.body = "Detailed phase body content.".to_string();
        let phases = vec![("phase-1-setup".to_string(), phase_doc)];
        let json = roadmap_to_json(&doc, &phases, None);
        let serialized = serde_json::to_string(&json).unwrap();
        // Phase summaries should not contain body content
        assert!(!serialized.contains("Detailed phase body content"));
        // But the roadmap's own body should be present
        assert_eq!(json.phases[0].title, "Setup");
        assert_eq!(json.phases[0].number, 1);
    }

    #[test]
    fn info_json_omits_project_when_none() {
        let info = InfoJson {
            root: "/tmp/plan-repo".to_string(),
            project: None,
            default_branch: "main".to_string(),
            default_format: "human".to_string(),
            version: "1.2.3".to_string(),
            binary: None,
        };
        let v = serde_json::to_value(&info).unwrap();
        assert!(
            v.get("project").is_none(),
            "the 'project' key must be absent entirely when unresolved, not present as null: {v}"
        );
        assert_eq!(v["root"], "/tmp/plan-repo");
        assert_eq!(v["default_branch"], "main");
        assert_eq!(v["default_format"], "human");
        assert_eq!(v["version"], "1.2.3", "version is always present: {v}");
        assert!(
            v.get("binary").is_none(),
            "the 'binary' key must be absent entirely when unknown, not present as null: {v}"
        );
    }

    #[test]
    fn info_json_includes_project_when_some() {
        let info = InfoJson {
            root: "/tmp/plan-repo".to_string(),
            project: Some("rdm".to_string()),
            default_branch: "main".to_string(),
            default_format: "json".to_string(),
            version: "1.2.3".to_string(),
            binary: Some("/usr/local/bin/rdm".to_string()),
        };
        let v = serde_json::to_value(&info).unwrap();
        assert_eq!(v["project"], "rdm");
        assert_eq!(v["version"], "1.2.3");
        assert_eq!(v["binary"], "/usr/local/bin/rdm");
    }

    #[test]
    fn link_check_report_to_json_maps_diagnostics_distinctly_from_dangling() {
        use crate::link::LinkParseError;
        use crate::ops::links::{CheckDiagnostic, LinkCheckReport};

        let report = LinkCheckReport {
            links_checked: 0,
            dangling: Vec::new(),
            code_links: Vec::new(),
            diagnostics: vec![CheckDiagnostic {
                document: referring("task", "malformed".to_string(), None),
                diagnostic: crate::link::LinkDiagnostic {
                    range: 5..20,
                    uri: "rdm:foo/bar".to_string(),
                    error: LinkParseError::UnknownKind {
                        uri: "rdm:foo/bar".to_string(),
                        kind: "foo".to_string(),
                        known: vec!["task".to_string()],
                    },
                },
            }],
            missing_at_rev: Vec::new(),
            commit_links: Vec::new(),
            unresolved_commits: Vec::new(),
            path_verification_skipped: None,
        };

        let json = link_check_report_to_json(&report, None);
        assert_eq!(json.diagnostics.len(), 1);
        assert!(json.dangling.is_empty());
        assert!(json.missing_at_rev.is_empty());
        let diag = &json.diagnostics[0];
        assert_eq!(diag.uri, "rdm:foo/bar");
        assert_eq!(diag.range_start, 5);
        assert_eq!(diag.range_end, 20);
        assert!(
            !diag.error.is_empty(),
            "diagnostic error message must not be empty"
        );

        let v = serde_json::to_value(&json).unwrap();
        assert_eq!(v["diagnostics"][0]["uri"], "rdm:foo/bar");
        assert_eq!(v["dangling"], serde_json::json!([]));
        assert_eq!(v["missing_at_rev"], serde_json::json!([]));
        assert_eq!(v["unresolved_commits"], serde_json::json!([]));
    }

    #[test]
    fn link_check_report_to_json_carries_unresolved_commits() {
        use crate::ops::links::{CommitLinkFinding, LinkCheckReport};

        let finding = CommitLinkFinding {
            document: referring("task", "landed".to_string(), None),
            reference: crate::ops::links::BacklinkRef::Body { byte_range: 3..30 },
            uri: "rdm:src@a1b2c3d".to_string(),
            rev: "a1b2c3d".to_string(),
        };
        let report = LinkCheckReport {
            links_checked: 1,
            commit_links: vec![finding.clone()],
            unresolved_commits: vec![finding],
            ..LinkCheckReport::default()
        };

        let v = serde_json::to_value(link_check_report_to_json(&report, None)).unwrap();
        assert_eq!(v["commit_links_checked"], 1);
        let entry = &v["unresolved_commits"][0];
        assert_eq!(entry["uri"], "rdm:src@a1b2c3d");
        assert_eq!(entry["rev"], "a1b2c3d");
        assert_eq!(entry["kind"], "task");
        assert_eq!(entry["slug"], "landed");
        assert_eq!(entry["range_start"], 3);
        assert_eq!(entry["range_end"], 30);
        assert!(entry.get("field").is_none(), "{entry}");
    }

    #[test]
    fn link_check_report_to_json_carries_a_structural_commit_ref_by_field() {
        use crate::ops::links::{CommitLinkFinding, LinkCheckReport};

        let finding = CommitLinkFinding {
            document: referring("review", "2026-07-01-1430-a1b2".to_string(), None),
            reference: crate::ops::links::BacklinkRef::Field {
                field: "base",
                via: None,
            },
            uri: format!("rdm:src@{}", "b".repeat(40)),
            rev: "b".repeat(40),
        };
        let report = LinkCheckReport {
            links_checked: 1,
            commit_links: vec![finding.clone()],
            unresolved_commits: vec![finding],
            ..LinkCheckReport::default()
        };

        let v = serde_json::to_value(link_check_report_to_json(&report, None)).unwrap();
        let entry = &v["unresolved_commits"][0];
        assert_eq!(entry["kind"], "review");
        assert_eq!(entry["id"], "2026-07-01-1430-a1b2");
        assert_eq!(entry["field"], "base");
        assert!(entry.get("range_start").is_none(), "{entry}");
        assert!(entry.get("range_end").is_none(), "{entry}");
    }

    #[test]
    fn resolved_to_json_maps_commit_kind() {
        let v = serde_json::to_value(resolved_to_json(
            &Resolved::Commit {
                rev: "a1b2c3d".to_string(),
                web_url: Some("https://github.com/org/repo/commit/a1b2c3d".to_string()),
            },
            None,
        ))
        .unwrap();
        assert_eq!(
            v,
            serde_json::json!({
                "kind": "commit",
                "rev": "a1b2c3d",
                "web_url": "https://github.com/org/repo/commit/a1b2c3d",
            })
        );
    }

    /// A review-comment anchor annotation on `src/lib.rs` at an all-`a`
    /// head, with the given lines, level and reason.
    fn anchor_annotation(
        lines: Option<(u32, Option<u32>)>,
        level: crate::kind_links::TargetLevel,
        reason: Option<crate::kind_links::TargetReason>,
    ) -> crate::ops::links::CodeAnnotation {
        crate::ops::links::CodeAnnotation {
            document: referring("review", "r1".to_string(), Some(2)),
            reference: crate::ops::links::BacklinkRef::Anchor,
            link: crate::link::Link::Code {
                path: "src/lib.rs".to_string(),
                rev: Some("a".repeat(40)),
                lines,
            },
            level,
            reason,
            unverified: false,
        }
    }

    #[test]
    fn code_annotation_to_json_describes_every_level_and_reason() {
        use crate::kind_links::{TargetLevel, TargetReason};
        let head = "a".repeat(40);

        let range = serde_json::to_value(code_annotation_to_json(&anchor_annotation(
            Some((2, Some(3))),
            TargetLevel::Range,
            None,
        )))
        .unwrap();
        assert_eq!(
            range,
            serde_json::json!({
                "kind": "review",
                "id": "r1",
                "comment": 2,
                "found_in": "anchor",
                "link": format!("rdm:src/src/lib.rs@{head}#L2-L3"),
                "path": "src/lib.rs",
                "rev": head,
                "lines": { "start": 2, "end": 3 },
                "level": "range",
                "unverified": false,
            })
        );

        let single = serde_json::to_value(code_annotation_to_json(&anchor_annotation(
            Some((7, None)),
            TargetLevel::Range,
            None,
        )))
        .unwrap();
        assert_eq!(single["lines"], serde_json::json!({ "start": 7, "end": 7 }));

        let file = serde_json::to_value(code_annotation_to_json(&anchor_annotation(
            None,
            TargetLevel::File,
            Some(TargetReason::Stored(crate::model::AnchorState::OutsideHunk)),
        )))
        .unwrap();
        assert_eq!(file["level"], "file");
        assert_eq!(file["reason"], "outside-hunk");
        assert!(file.get("lines").is_none(), "{file}");
        assert!(file.get("reason_note").is_none(), "{file}");

        let not_recorded = serde_json::to_value(code_annotation_to_json(&anchor_annotation(
            None,
            TargetLevel::File,
            Some(TargetReason::NotRecorded),
        )))
        .unwrap();
        assert_eq!(not_recorded["reason"], "not-recorded");

        let mut ineligible = anchor_annotation(
            None,
            TargetLevel::Commit,
            Some(TargetReason::Ineligible(
                "'src' is a directory, not a file".to_string(),
            )),
        );
        ineligible.link = crate::link::Link::Commit { rev: head.clone() };
        let ineligible = serde_json::to_value(code_annotation_to_json(&ineligible)).unwrap();
        assert_eq!(ineligible["level"], "commit");
        assert_eq!(ineligible["reason"], "ineligible");
        assert_eq!(
            ineligible["reason_note"],
            "'src' is a directory, not a file"
        );
        assert_eq!(ineligible["rev"], head.as_str());
        assert!(ineligible.get("path").is_none(), "{ineligible}");
    }

    #[test]
    fn code_annotation_to_json_marks_a_body_entry_with_its_range() {
        let body = crate::ops::links::CodeAnnotation {
            document: referring("task", "t".to_string(), None),
            reference: crate::ops::links::BacklinkRef::Body { byte_range: 4..30 },
            link: crate::link::Link::Code {
                path: "src/lib.rs".to_string(),
                rev: None,
                lines: Some((1, None)),
            },
            level: crate::kind_links::TargetLevel::Range,
            reason: None,
            unverified: false,
        };
        let v = serde_json::to_value(code_annotation_to_json(&body)).unwrap();
        assert_eq!(
            v,
            serde_json::json!({
                "kind": "task",
                "slug": "t",
                "found_in": "body",
                "range_start": 4,
                "range_end": 30,
                "link": "rdm:src/src/lib.rs#L1",
                "path": "src/lib.rs",
                "lines": { "start": 1, "end": 1 },
                "level": "range",
                "unverified": false,
            })
        );
    }

    #[test]
    fn item_ref_json_serializes_roadmap_phase_and_task() {
        let v = serde_json::to_value(
            ItemRefJson::new(ReviewTarget::Item(ItemRef::Roadmap {
                roadmap: "alpha".into(),
            }))
            .unwrap(),
        )
        .unwrap();
        assert_eq!(
            v,
            serde_json::json!({
                "kind": "roadmap",
                "roadmap": "alpha",
                "ref": "alpha",
                "review_ref": "roadmap/alpha",
            })
        );
        let v = serde_json::to_value(
            ItemRefJson::new(ReviewTarget::Item(ItemRef::Phase {
                roadmap: "alpha".into(),
                stem: "phase-1-setup".into(),
            }))
            .unwrap(),
        )
        .unwrap();
        assert_eq!(
            v,
            serde_json::json!({
                "kind": "phase",
                "roadmap": "alpha",
                "stem": "phase-1-setup",
                "ref": "alpha/phase-1-setup",
                "review_ref": "phase/alpha/phase-1-setup",
            })
        );
        let v = serde_json::to_value(
            ItemRefJson::new(ReviewTarget::Item(ItemRef::Task { slug: "fix".into() })).unwrap(),
        )
        .unwrap();
        assert_eq!(
            v,
            serde_json::json!({
                "kind": "task",
                "slug": "fix",
                "ref": "task/fix",
                "review_ref": "task/fix",
            })
        );
    }

    #[test]
    fn item_ref_json_is_none_for_plan_and_change() {
        assert!(ItemRefJson::new(ReviewTarget::Item(ItemRef::Plan { slug: "p".into() })).is_none());
        assert!(
            ItemRefJson::new(ReviewTarget::Change {
                head: "a".repeat(40),
                base: None,
            })
            .is_none()
        );
    }

    #[test]
    fn worktree_json_omits_unset_fields_and_unparsed_item() {
        let json = WorktreeJson::new("", "b", std::path::Path::new("/w"), None);
        assert_eq!(
            serde_json::to_value(&json).unwrap(),
            serde_json::json!({ "item": "", "branch": "b", "path": "/w" })
        );
        let json = WorktreeJson {
            dirty: Some(true),
            ..WorktreeJson::new(
                "task/fix",
                "task/fix",
                std::path::Path::new("/w"),
                Some(ReviewTarget::Item(ItemRef::Task { slug: "fix".into() })),
            )
        };
        assert_eq!(
            serde_json::to_value(&json).unwrap(),
            serde_json::json!({
                "item": "task/fix",
                "branch": "task/fix",
                "path": "/w",
                "kind": "task",
                "slug": "fix",
                "ref": "task/fix",
                "review_ref": "task/fix",
                "dirty": true,
            })
        );
    }

    fn state_store() -> crate::store::MemoryStore {
        use crate::store::Store;
        let mut store = crate::store::MemoryStore::new();
        store
            .write(&crate::paths::config_path(), String::new())
            .unwrap();
        crate::io::write_roadmap(
            &mut store,
            "acme",
            "alpha",
            &make_roadmap_doc("acme", "alpha", "Alpha"),
        )
        .unwrap();
        for (stem, status) in [
            ("phase-1-a", PhaseStatus::Done),
            ("phase-2-b", PhaseStatus::WontFix),
            ("phase-3-c", PhaseStatus::InProgress),
        ] {
            crate::io::write_phase(
                &mut store,
                "acme",
                "alpha",
                stem,
                &make_phase_doc(1, "P", status),
            )
            .unwrap();
        }
        crate::io::write_task(&mut store, "acme", "fix", &make_task_doc("fix", "acme")).unwrap();
        store
    }

    #[test]
    fn item_state_json_reports_status_and_roadmap_progress() {
        let store = state_store();
        assert_eq!(
            item_state_json(
                &store,
                "acme",
                &ReviewTarget::Item(ItemRef::Phase {
                    roadmap: "alpha".into(),
                    stem: "phase-3-c".into(),
                })
            )
            .unwrap(),
            Some(ItemStateJson::Phase {
                status: PhaseStatus::InProgress
            })
        );
        assert_eq!(
            item_state_json(
                &store,
                "acme",
                &ReviewTarget::Item(ItemRef::Task { slug: "fix".into() })
            )
            .unwrap(),
            Some(ItemStateJson::Task {
                status: TaskStatus::Open
            })
        );
        let roadmap = item_state_json(
            &store,
            "acme",
            &ReviewTarget::Item(ItemRef::Roadmap {
                roadmap: "alpha".into(),
            }),
        )
        .unwrap()
        .unwrap();
        let ItemStateJson::Roadmap {
            total_phases,
            done_phases,
            ..
        } = roadmap
        else {
            panic!("expected roadmap progress, got {roadmap:?}");
        };
        // `wont-fix` counts as done, the same rule `roadmap show` uses.
        assert_eq!((total_phases, done_phases), (3, 2));
        assert!(
            item_state_json(
                &store,
                "acme",
                &ReviewTarget::Item(ItemRef::Task {
                    slug: "nope".into()
                })
            )
            .is_err()
        );
        assert_eq!(
            item_state_json(
                &store,
                "acme",
                &ReviewTarget::Item(ItemRef::Plan { slug: "p".into() })
            )
            .unwrap(),
            None
        );
    }
}

// ---------------------------------------------------------------------------
// History (`rdm phase history` / `rdm task history`)
// ---------------------------------------------------------------------------

/// Whether a history entry's stored text parsed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum HistoryEntryState {
    /// The revision parsed; `frontmatter` and `body` are present.
    Parsed,
    /// The revision did not parse; `error` says why.
    Unparseable,
    /// The revision deleted (or moved away) the document.
    Removed,
}

/// One revision of a phase's or task's history.
#[derive(Debug, Clone, Serialize)]
pub struct HistoryEntryJson<T> {
    /// The revision id (a commit SHA).
    pub sha: String,
    /// When the revision was committed.
    pub committed_at: DateTime<Utc>,
    /// The revision's one-line summary.
    pub summary: String,
    /// Whether the stored text parsed.
    pub state: HistoryEntryState,
    /// The frontmatter at that revision, when it parsed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frontmatter: Option<T>,
    /// The body at that revision, when it parsed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    /// Why the revision did not parse, when it did not.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Renders one [`crate::ops::history::HistoryEntry`] for JSON output; the
/// core error becomes its display text only here, at the output boundary.
#[must_use]
pub fn history_entry_to_json<T: Clone>(
    entry: &crate::ops::history::HistoryEntry<T>,
) -> HistoryEntryJson<T> {
    use crate::ops::history::HistoryEntry;
    let rev = entry.revision();
    let (state, frontmatter, body, error) = match entry {
        HistoryEntry::Parsed { document, .. } => (
            HistoryEntryState::Parsed,
            Some(document.frontmatter.clone()),
            Some(document.body.clone()),
            None,
        ),
        HistoryEntry::Unparseable { error, .. } => (
            HistoryEntryState::Unparseable,
            None,
            None,
            Some(error.to_string()),
        ),
        HistoryEntry::Removed { .. } => (HistoryEntryState::Removed, None, None, None),
    };
    HistoryEntryJson {
        sha: rev.sha.clone(),
        committed_at: rev.committed_at,
        summary: rev.summary.clone(),
        state,
        frontmatter,
        body,
        error,
    }
}
