/// Serializable JSON output types for CLI and API consumers.
///
/// These structs combine frontmatter fields with contextual identifiers
/// (slug, stem, project, roadmap) and optional body content, producing
/// a stable JSON contract for scripts and agents.
use chrono::{DateTime, NaiveDate, Utc};
use serde::Serialize;

use crate::anchor::{Resolution, ResolvedComment};
use crate::config::ResolvedValue;
use crate::document::Document;
use crate::item_ref::ItemRef;
use crate::model::{
    Anchor, AnchorState, CommentDoc, CommitRepo, Difficulty, GateOverride, ModelTier, Phase,
    PhaseStatus, Plan, PlanStatus, Priority, Project, Review, ReviewComment, ReviewCommentStatus,
    ReviewState, ReviewTarget, Roadmap, Run, RunDriver, RunStatus, Task, TaskStatus, Verdict,
};
use crate::model_policy::Profile;
use crate::ops::links::{BacklinkEntry, ReferringDoc, Resolved};
use crate::search::{ItemKind, SearchResult};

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
// Search types
// ---------------------------------------------------------------------------

/// A single search result in JSON format.
#[derive(Debug, Clone, Serialize)]
pub struct SearchResultJson {
    /// The kind of item matched.
    pub kind: ItemKind,
    /// Identifier for the item.
    pub identifier: String,
    /// The project this item belongs to.
    pub project: String,
    /// The item's title.
    pub title: String,
    /// A short text snippet showing the match context.
    pub snippet: String,
    /// Match score (higher is better).
    pub score: u32,
    /// Tags carried by the matched item, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
    /// The item's status, for a phase or task hit.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    /// The roadmap slug, for a roadmap or phase hit.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub roadmap: Option<String>,
    /// The phase stem, for a phase hit.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stem: Option<String>,
    /// The task slug, for a task hit.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slug: Option<String>,
    /// The item reference (`<roadmap>`, `<roadmap>/<stem>`, or
    /// `task/<slug>`), for a roadmap, phase, or task hit.
    #[serde(rename = "ref", skip_serializing_if = "Option::is_none")]
    pub item_ref: Option<String>,
    /// The review-target reference `rdm review --on` accepts, for a
    /// roadmap, phase, or task hit.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub review_ref: Option<String>,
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
/// [`crate::ops::reviews::filter_reviews`]); a pure mapper, like every other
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

/// One unit entry of a run, in JSON.
#[derive(Debug, Clone, Serialize)]
pub struct RunUnitJson {
    /// Phase stem, or the task slug for a task run.
    pub unit: String,
    /// 1-based attempt ordinal for this unit within the run.
    pub attempt: u32,
    /// When the unit started (RFC 3339).
    pub started: DateTime<Utc>,
    /// When the unit ended (RFC 3339); absent until it ends.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ended: Option<DateTime<Utc>>,
    /// The lane's outcome for the unit; absent until it ends.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outcome: Option<String>,
    /// Whether the unit has ended ([`crate::model::RunUnit::is_complete`]).
    pub complete: bool,
    /// The unit's round entries, in the order recorded. Always present —
    /// an empty array for a unit with none.
    pub rounds: Vec<RunRoundJson>,
}

/// One round entry of a run unit, in JSON: the profile the round ran on.
#[derive(Debug, Clone, Serialize)]
pub struct RunRoundJson {
    /// The dispatch step the round resolved (e.g. `implement`).
    pub step: String,
    /// The model id rdm requested for the round.
    pub model: String,
    /// The reasoning effort the round requested.
    pub effort: crate::model::Effort,
    /// The round number: 0 for the unit's initial resolution of a step.
    pub round: u32,
    /// The provider the round was routed to; absent when not recorded.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
}

/// A run record, in JSON: every frontmatter field plus derived
/// completeness, so consumers need not re-derive it.
#[derive(Debug, Clone, Serialize)]
pub struct RunJson {
    /// Run id (also the file stem under `runs/`).
    pub id: String,
    /// Project the run belongs to.
    pub project: String,
    /// Which lane driver opened the run.
    pub driver: RunDriver,
    /// The roadmap the run drives, when it drives one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub roadmap: Option<String>,
    /// The task the run drives, when it drives one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
    /// Raw Claude Code session uuid; absent when none was captured.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_uuid: Option<String>,
    /// Free-form invocation arguments.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub args: Option<String>,
    /// Lifecycle status.
    pub status: RunStatus,
    /// When the run was recorded (RFC 3339).
    pub started: DateTime<Utc>,
    /// When the run was closed or abandoned (RFC 3339); absent while open.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ended: Option<DateTime<Utc>>,
    /// Why the run stopped; absent while open.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stop_reason: Option<String>,
    /// Whether the run has been closed or abandoned
    /// ([`crate::model::Run::is_complete`]).
    pub complete: bool,
    /// Dispatched units, in start order.
    pub units: Vec<RunUnitJson>,
}

/// Build a [`RunJson`] from a run document.
pub fn run_to_json(doc: &Document<Run>) -> RunJson {
    let fm = &doc.frontmatter;
    RunJson {
        id: fm.id.clone(),
        project: fm.project.clone(),
        driver: fm.driver,
        roadmap: fm.target.roadmap().map(str::to_string),
        task: fm.target.task().map(str::to_string),
        session_uuid: fm.session_uuid.clone(),
        args: fm.args.clone(),
        status: fm.status,
        started: fm.started,
        ended: fm.ended,
        stop_reason: fm.stop_reason.clone(),
        complete: fm.is_complete(),
        units: fm
            .units
            .iter()
            .map(|u| RunUnitJson {
                unit: u.unit.clone(),
                attempt: u.attempt,
                started: u.started,
                ended: u.ended,
                outcome: u.outcome.clone(),
                complete: u.is_complete(),
                rounds: u
                    .rounds
                    .iter()
                    .map(|r| RunRoundJson {
                        step: r.step.clone(),
                        model: r.model.clone(),
                        effort: r.effort,
                        round: r.round,
                        provider: r.provider.clone(),
                    })
                    .collect(),
            })
            .collect(),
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

/// Build a [`SearchResultJson`] from a [`SearchResult`].
///
/// The structured `roadmap`/`stem`/`slug` fields and the `ref`/`review_ref`
/// pair come from [`SearchResult::item`]; a review hit carries none of them.
pub fn search_result_to_json(result: &SearchResult) -> SearchResultJson {
    let (roadmap, stem, slug) = match &result.item {
        Some(ItemRef::Roadmap { roadmap }) => (Some(roadmap.clone()), None, None),
        Some(ItemRef::Phase { roadmap, stem }) => (Some(roadmap.clone()), Some(stem.clone()), None),
        Some(ItemRef::Task { slug }) => (None, None, Some(slug.clone())),
        _ => (None, None, None),
    };
    SearchResultJson {
        kind: result.kind,
        identifier: result.identifier.clone(),
        project: result.project.clone(),
        title: result.title.clone(),
        snippet: result.snippet.clone(),
        score: result.score,
        tags: result.tags.clone(),
        status: result.status.clone(),
        roadmap,
        stem,
        slug,
        item_ref: result.item.as_ref().and_then(ItemRef::item_ref),
        review_ref: result.item.as_ref().map(ItemRef::label),
    }
}

// ---------------------------------------------------------------------------
// Review types
// ---------------------------------------------------------------------------

/// Which body a resolved anchor range indexes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ResolvedBodyJson {
    /// The target's body as it existed at the review's `created_commit` —
    /// re-read it with `--at <created_commit>` (or
    /// [`VersionedStore::fetch_body_at`](crate::store::VersionedStore::fetch_body_at)).
    Original,
    /// The target's current body.
    Current,
}

/// Where a comment's anchor sits in the target's *current* body.
///
/// Byte offsets into the current body (the one `show --format json`
/// returns as `body`), in the same units as [`ResolutionJson`]'s
/// `range_start`/`range_end`. Serialized as the `current` field of every
/// resolution; a client slices the current body with it instead of
/// re-resolving the anchor itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct CurrentPlacementJson {
    /// Byte offset of the span start within the current body.
    pub range_start: usize,
    /// Byte offset of the span end within the current body.
    pub range_end: usize,
}

impl From<std::ops::Range<usize>> for CurrentPlacementJson {
    fn from(range: std::ops::Range<usize>) -> Self {
        Self {
            range_start: range.start,
            range_end: range.end,
        }
    }
}

/// A comment anchor's resolution outcome, for JSON output.
///
/// Every variant carries `current` — the anchor's placement in the
/// target's current body ([`CurrentPlacementJson`]), always serialized so a
/// client does one null check regardless of `state`. It is `null` when the
/// anchor does not resolve in the current body: the target was deleted or
/// renamed, the span and its context are gone, the comment is
/// whole-document, the anchor is unresolved, a line-range anchor's lines
/// changed (line anchors are never remapped), or the comment belongs to a
/// `change/<sha>` review (its anchors index source-repo content, not a
/// document body).
///
/// Tagged on `state`:
///
/// - `resolved` — the anchor located its span; `quote` is the text at the
///   span and `body` says which version of the document
///   (`original`/`current`) the byte range indexes.
/// - `drifted` — the anchor resolved in the body the reviewer saw, but the
///   current body no longer matches. `quote` is the text the reviewer saw;
///   `body` is always `original` (the range indexes the `created_commit`
///   body, never the current one).
/// - `unresolved` — the span could not be located in any available body (or
///   the comment has no anchor).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "kebab-case")]
pub enum ResolutionJson {
    /// The anchor resolved and still matches.
    Resolved {
        /// The text at the resolved range.
        quote: String,
        /// Byte offset of the span start within the indexed body.
        range_start: usize,
        /// Byte offset of the span end within the indexed body.
        range_end: usize,
        /// Which body the range indexes.
        body: ResolvedBodyJson,
        /// The anchor's placement in the current body, or `null` (see
        /// [`ResolutionJson`]).
        current: Option<CurrentPlacementJson>,
    },
    /// The anchor resolved in the reviewer's body but the current body has
    /// drifted from it.
    Drifted {
        /// The text the reviewer saw (from the `created_commit` body).
        quote: String,
        /// Byte offset of the span start within the *original* body.
        range_start: usize,
        /// Byte offset of the span end within the *original* body.
        range_end: usize,
        /// Which body the range indexes — always
        /// [`ResolvedBodyJson::Original`] for drifted anchors.
        body: ResolvedBodyJson,
        /// The anchor's placement in the current body, or `null` (see
        /// [`ResolutionJson`]).
        current: Option<CurrentPlacementJson>,
    },
    /// The anchor (or a whole-document comment) has no locatable span.
    Unresolved {
        /// Always `null` for an unresolved anchor; present so every
        /// resolution carries the field.
        current: Option<CurrentPlacementJson>,
    },
}

/// A single review comment with its anchor and resolution state.
#[derive(Debug, Clone, Serialize)]
pub struct ReviewCommentJson {
    /// Ordinal identifier, unique within the review.
    pub id: u32,
    /// Document scope (roadmap reviews only), if the comment points at one
    /// of the roadmap's phases.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub doc: Option<CommentDoc>,
    /// Resolution status of the comment.
    pub status: ReviewCommentStatus,
    /// Whether `status` is terminal (`addressed` or `wont-fix`), from
    /// [`ReviewCommentStatus::is_terminal`] — so a client never hard-codes
    /// which statuses close a comment.
    pub closed: bool,
    /// Commit SHA recorded when the comment was addressed, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub applied_commit: Option<String>,
    /// The repository `applied_commit` lives in (`source` or `plan`),
    /// present whenever `applied_commit` is. A record written before the
    /// repository was stored reports the one its review's target kind
    /// implies (see
    /// [`ReviewComment::effective_applied_commit_repo`](crate::model::ReviewComment::effective_applied_commit_repo)).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub applied_commit_repo: Option<CommitRepo>,
    /// `applied_commit` as an `rdm:src@<sha>` commit link, derived on read
    /// (see [`crate::ops::reviews::review_commit_refs`]), when
    /// `applied_commit_repo` is `source` — on a review of any kind. Absent
    /// when it is `plan` (there is no link form for a plan-repo commit) and
    /// for a legacy `applied_commit` that is not commit-shaped.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub applied_commit_link: Option<String>,
    /// The stored anchor (tagged on `anchor_type`), if the comment is
    /// anchored.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub anchor: Option<Anchor>,
    /// Why an anchorless comment has no anchor: the stored
    /// [`AnchorState`](crate::model::AnchorState) value (`whole-document`
    /// for a deliberate whole-document comment, otherwise the degradation
    /// reason), or the literal `"not-recorded"` when the review predates the
    /// field. Always present on an anchorless comment; absent on an anchored
    /// one, whose anchor is authoritative.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub anchor_state: Option<String>,
    /// The repo-relative source path an anchorless `change/` review comment
    /// was about, as stored. Absent when none was recorded.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub intended_path: Option<String>,
    /// The plan-repo document an anchorless `change/` review comment is
    /// about, as the canonical `rdm:<kind>/<id>` URI. Absent when none was
    /// recorded; when present, [`Self::target`] links the same document at
    /// the `plan-item` level.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub document: Option<String>,
    /// The comment text (Markdown).
    pub body: String,
    /// Agent reply note, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reply: Option<String>,
    /// Where the anchor currently resolves (see [`ResolutionJson`]).
    pub resolution: ResolutionJson,
    /// For a `change/<sha>` review's anchored comment: the head-pinned
    /// `rdm:src/<path>@<head>#L<start>[-L<end>]` permalink, exactly as
    /// [`crate::link::parse`] accepts it. Absent on every other comment, and
    /// on a comment whose anchor is not (or no longer) eligible to anchor at
    /// all (see [`Self::unresolved_reason`]). For every comment's link,
    /// including whole-document and degraded ones, see [`Self::target`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_link: Option<String>,
    /// Why a `change/<sha>` review's anchor cannot resolve, when the reason
    /// is more specific than "drifted" or "not found" — currently, a stored
    /// [`Anchor::FileQuote`](crate::model::Anchor::FileQuote) whose path
    /// names a directory or a submodule rather than a file at the review's
    /// head. Absent whenever there is nothing more specific to say (Unlike
    /// [`ReviewJson::source_verification_skipped`], this is per-comment: it
    /// explains why *this* anchor itself is invalid, not why verification
    /// could not run at all).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unresolved_reason: Option<String>,
    /// The comment's coarsest true target — present on **every** comment of
    /// every review kind, so a deliberate whole-document comment and a lost
    /// anchor differ by [`CommentTargetJson::reason`], never by a null.
    pub target: CommentTargetJson,
}

/// A review comment's coarsest true target, in JSON — the per-comment link
/// every review comment carries (see [`crate::comment_target`]).
///
/// Its fields use `rdm backlinks`' vocabulary ([`CodeAnnotationJson`]), so
/// one reader handles both.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CommentTargetJson {
    /// The target as an `rdm:` link: `rdm:src/<path>@<head>#L…` (range),
    /// `rdm:src/<path>@<head>` (file), `rdm:src@<head>` (commit), or the
    /// plan item's `rdm:<kind>/…` URI. Always present.
    pub link: String,
    /// `range`, `file`, `commit` or `plan-item`. Always present.
    /// `plan-item` is the level of every comment of a plan-document review,
    /// and of a `change/` review comment about a plan-repo document (its
    /// stored `document`).
    pub level: &'static str,
    /// Why the target is coarser than an intact anchor: the stored
    /// `anchor_state` (e.g. `whole-document`, `outside-hunk`,
    /// `path-missing`), `not-recorded`, or `ineligible`. Absent when intact.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// The read-time ineligibility note. Only with `reason: "ineligible"`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason_note: Option<String>,
    /// Whether the rung was chosen fail-open because the source repository
    /// could not say whether its path exists at the head. Always present.
    pub unverified: bool,
}

/// The JSON `(reason, reason_note)` pair for a target's
/// [`TargetReason`](crate::comment_target::TargetReason) — the one mapping
/// shared by [`CommentTargetJson`] and [`CodeAnnotationJson`].
fn target_reason_json(
    reason: Option<&crate::comment_target::TargetReason>,
) -> (Option<String>, Option<String>) {
    use crate::comment_target::TargetReason;
    match reason {
        None => (None, None),
        Some(TargetReason::Stored(state)) => (Some(state.as_str().to_string()), None),
        Some(TargetReason::NotRecorded) => (Some(ANCHOR_STATE_NOT_RECORDED.to_string()), None),
        Some(TargetReason::Ineligible(note)) => {
            (Some("ineligible".to_string()), Some(note.clone()))
        }
    }
}

/// Builds a [`CommentTargetJson`] from a
/// [`CommentTarget`](crate::comment_target::CommentTarget).
///
/// ```
/// use rdm_core::comment_target::{CommentTarget, TargetLevel, TargetReason};
/// use rdm_core::json::comment_target_to_json;
/// use rdm_core::link::Link;
/// use rdm_core::model::AnchorState;
///
/// let target = CommentTarget {
///     link: Link::Commit { rev: "a".repeat(40) },
///     level: TargetLevel::Commit,
///     reason: Some(TargetReason::Stored(AnchorState::WholeDocument)),
///     unverified: false,
/// };
/// let json = comment_target_to_json(&target);
/// assert_eq!(json.level, "commit");
/// assert_eq!(json.reason.as_deref(), Some("whole-document"));
/// ```
#[must_use]
pub fn comment_target_to_json(target: &crate::comment_target::CommentTarget) -> CommentTargetJson {
    let (reason, reason_note) = target_reason_json(target.reason.as_ref());
    CommentTargetJson {
        link: target.link.to_string(),
        level: target.level.as_str(),
        reason,
        reason_note,
        unverified: target.unverified,
    }
}

/// A review target in JSON: the stored target's fields (tagged on `kind`)
/// plus its canonical reference string and, for an item target, the item
/// reference.
///
/// `ref` is [`ReviewTarget::label`] — the `--on` grammar (`roadmap/<slug>`,
/// `phase/<roadmap>/<stem>`, `task/<slug>`, `plan/<slug>`,
/// `change/<head>`) — so a client passes it straight back to `rdm review
/// start --on` / `review list --on` without rebuilding it.
///
/// ```
/// use rdm_core::item_ref::ItemRef;
/// use rdm_core::json::ReviewTargetJson;
/// use rdm_core::model::ReviewTarget;
///
/// let json = ReviewTargetJson::from(ReviewTarget::Item(ItemRef::Task { slug: "fix".into() }));
/// let value = serde_json::to_value(&json).unwrap();
/// assert_eq!(value["kind"], "task");
/// assert_eq!(value["slug"], "fix");
/// assert_eq!(value["ref"], "task/fix");
/// assert_eq!(value["item_ref"], "task/fix");
///
/// let plan = ReviewTargetJson::from(ReviewTarget::Item(ItemRef::Plan { slug: "p".into() }));
/// let value = serde_json::to_value(&plan).unwrap();
/// assert!(value.get("item_ref").is_none());
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReviewTargetJson {
    /// The stored target, flattened into this object.
    #[serde(flatten)]
    pub target: ReviewTarget,
    /// The target's canonical reference string ([`ReviewTarget::label`]).
    #[serde(rename = "ref")]
    pub reference: String,
    /// The target's item reference ([`ReviewTarget::item_ref`]) — the
    /// grammar item JSON's own `ref` carries (`<roadmap>`,
    /// `<roadmap>/<stem>`, `task/<slug>`). Omitted for plan and change
    /// targets, which are not items.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item_ref: Option<String>,
}

impl From<ReviewTarget> for ReviewTargetJson {
    fn from(target: ReviewTarget) -> Self {
        let reference = target.label();
        let item_ref = target.item_ref();
        Self {
            target,
            reference,
            item_ref,
        }
    }
}

/// Full review detail: metadata, summary body, and every comment with its
/// anchor and resolution — everything an agent needs in one call.
#[derive(Debug, Clone, Serialize)]
pub struct ReviewJson {
    /// Review id (also the file stem under `reviews/`).
    pub id: String,
    /// Who authored the review.
    pub author: String,
    /// The plan item under review (tagged on `kind`), with its canonical
    /// `ref` string.
    pub target: ReviewTargetJson,
    /// For a `change/<sha>` review: the target's `head` as an
    /// `rdm:src@<sha>` commit link, exactly as [`crate::link::parse`]
    /// accepts it. Derived on read from the stored SHA (see
    /// [`crate::ops::reviews::review_commit_refs`]); absent on every other
    /// review kind.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub head_link: Option<String>,
    /// For a `change/<sha>` review with a recorded `base`: that base as an
    /// `rdm:src@<sha>` commit link. Absent otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base_link: Option<String>,
    /// Lifecycle state.
    pub state: ReviewState,
    /// Verdict stamped on submit; absent on drafts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub verdict: Option<Verdict>,
    /// When the review was started.
    pub created: DateTime<Utc>,
    /// When the review was submitted; absent on drafts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub submitted: Option<DateTime<Utc>>,
    /// Plan-repo HEAD when the review started, if recorded.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created_commit: Option<String>,
    /// The implementation plan a reviewed change implements, as the
    /// canonical `rdm:plan/<slug>` URI. Absent on every other review kind.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub implements: Option<String>,
    /// Source-repository branch the reviewed change was on, if recorded.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub change_branch: Option<String>,
    /// Id of the change review this one follows, when it is a follow-up. A
    /// follow-up covers the commits from that review's head — reported here
    /// as `target.base` and `base_link` — to its own head. Absent on a
    /// review that follows nothing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub follows: Option<String>,
    /// Why source-repository anchor verification was skipped, when it was
    /// (no checkout reachable, no resolvable HEAD, a build without git).
    /// Absent when resolution really ran — the same degrade-with-a-reason
    /// contract as `link check`'s `path_verification_skipped`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_verification_skipped: Option<String>,
    /// How many comments lost their anchor
    /// ([`Review::degraded_anchor_count`]): anchorless comments whose stored
    /// `anchor_state` is anything but `whole-document`. Always present, `0`
    /// when none did.
    pub anchors_degraded: usize,
    /// The overall review summary (Markdown body).
    pub body: String,
    /// The inline comments with their resolution states.
    pub comments: Vec<ReviewCommentJson>,
}

impl ReviewJson {
    /// Attaches the "source verification skipped" note.
    ///
    /// A builder rather than a [`review_to_json`] parameter so every
    /// existing caller stays untouched and a review with nothing skipped
    /// keeps the exact bytes it had — the same pattern
    /// [`TaskJson::with_plans`] uses.
    #[must_use]
    pub fn with_source_note(mut self, note: Option<String>) -> Self {
        self.source_verification_skipped = note;
        self
    }
}

/// Maps one [`ResolvedComment`] into its JSON shape.
fn resolution_to_json(resolved: &ResolvedComment) -> ResolutionJson {
    let current = resolved
        .resolution
        .current_range()
        .map(CurrentPlacementJson::from);
    match (&resolved.resolution, &resolved.quote) {
        (Resolution::Original { range, drifted, .. }, Some(quote)) => {
            if *drifted {
                ResolutionJson::Drifted {
                    quote: quote.clone(),
                    range_start: range.start,
                    range_end: range.end,
                    body: ResolvedBodyJson::Original,
                    current,
                }
            } else {
                ResolutionJson::Resolved {
                    quote: quote.clone(),
                    range_start: range.start,
                    range_end: range.end,
                    body: ResolvedBodyJson::Original,
                    current,
                }
            }
        }
        (Resolution::Current { range }, Some(quote)) => ResolutionJson::Resolved {
            quote: quote.clone(),
            range_start: range.start,
            range_end: range.end,
            body: ResolvedBodyJson::Current,
            current,
        },
        _ => ResolutionJson::Unresolved { current: None },
    }
}

/// The JSON reading of an absent `anchor_state` on an anchorless comment.
///
/// Reserved: it is never an [`AnchorState`](crate::model::AnchorState)
/// value, and `AnchorState::from_str` rejects it.
const ANCHOR_STATE_NOT_RECORDED: &str = "not-recorded";

/// A comment's `anchor_state` as review JSON reports it: `None` for an
/// anchored comment, otherwise the stored value or
/// [`ANCHOR_STATE_NOT_RECORDED`].
fn comment_anchor_state(comment: &ReviewComment) -> Option<String> {
    if comment.anchor.is_some() {
        return None;
    }
    Some(comment.anchor_state.as_ref().map_or_else(
        || ANCHOR_STATE_NOT_RECORDED.to_string(),
        |s| s.as_str().to_string(),
    ))
}

/// The one machine-readable line `rdm review comment --on-anchor-failure
/// whole-document` prints on stdout: which comment was added and whether it
/// kept its anchor.
///
/// Built only from stored values, so the refusal text (which may echo a
/// caller-supplied quote) never appears in it.
#[derive(Debug, Clone, Serialize)]
pub struct CommentAddedJson {
    /// Id of the review the comment was added to.
    pub review_id: String,
    /// Id of the comment just added.
    pub comment_id: u32,
    /// Whether the comment was stored with an anchor.
    pub anchored: bool,
    /// The stored anchor state of an anchorless comment; absent when
    /// anchored.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub anchor_state: Option<AnchorState>,
    /// The stored intended path, when one was recorded.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub intended_path: Option<String>,
}

/// Builds the [`CommentAddedJson`] line for comment `comment_id` of `doc`.
///
/// A comment id not present in `doc` reports `anchored: false` with no
/// state — callers pass the id they just added.
#[must_use]
pub fn comment_added_to_json(
    review_id: &str,
    doc: &Document<Review>,
    comment_id: u32,
) -> CommentAddedJson {
    let comment = doc.frontmatter.comments.iter().find(|c| c.id == comment_id);
    CommentAddedJson {
        review_id: review_id.to_string(),
        comment_id,
        anchored: comment.is_some_and(|c| c.anchor.is_some()),
        anchor_state: comment.and_then(|c| c.anchor_state.clone()),
        intended_path: comment.and_then(|c| c.intended_path.clone()),
    }
}

/// Build a [`ReviewJson`] from a review document and its comments'
/// pre-computed resolutions.
///
/// A pure mapper, like every other `*_to_json` here: the caller performs the
/// single resolution pass (one
/// [`resolve_comment`](crate::anchor::resolve_comment) per comment, in
/// comment order) and feeds the same `resolutions` slice to the JSON, human,
/// and markdown renderers. `resolutions` is parallel to
/// `doc.frontmatter.comments`; a comment without a corresponding entry
/// renders as unresolved.
///
/// `comment_notes` is likewise parallel to `doc.frontmatter.comments`: a
/// per-comment ineligibility explanation (from
/// [`crate::change::change_anchor_ineligibility`]), non-empty only for a
/// `change/<sha>` review. A shorter or empty slice — every non-change caller
/// passes `&[]` — degrades every comment to `None`. A comment with a note
/// emits no `source_link`: an anchor that cannot even name a valid object
/// has no line to permalink to.
///
/// `targets` is parallel to `doc.frontmatter.comments` too — each comment's
/// coarsest true target, from
/// [`crate::ops::reviews::resolve_review`] — and becomes every comment's
/// `target`. A comment with no entry (a shorter slice) gets its no-source
/// target (unverified where existence would have been checked), so a
/// mis-sized slice still yields a link and the mapper stays I/O-free.
///
/// A `change/<sha>` review also carries `head_link` and `base_link`, and a
/// comment of any review whose applied commit lives in the source repository
/// carries `applied_commit_link` — all taken from one
/// [`crate::ops::reviews::review_commit_refs`] call, so the rules for which
/// stored values become links live in one place.
pub fn review_to_json(
    id: &str,
    doc: &Document<Review>,
    resolutions: &[ResolvedComment],
    comment_notes: &[Option<String>],
    targets: &[crate::comment_target::CommentTarget],
) -> ReviewJson {
    let fm = &doc.frontmatter;
    // Only computed when a comment lacks a supplied target.
    let fallback_targets = if targets.len() < fm.comments.len() {
        crate::comment_target::comment_targets(None::<&crate::source::MemorySourceRepo>, fm)
    } else {
        Vec::new()
    };
    let unresolved = ResolvedComment {
        resolution: Resolution::Unresolved,
        quote: None,
    };
    // Permalinks are head-pinned, so they only exist for a change target.
    let change_head = match &fm.target {
        ReviewTarget::Change { head, .. } => Some(head.as_str()),
        _ => None,
    };
    let commit_refs = crate::ops::reviews::review_commit_refs(fm);
    let commit_link = |comment: Option<u32>, field: &str| {
        commit_refs
            .iter()
            .find(|r| r.comment == comment && r.field == field)
            .map(|r| r.link().to_string())
    };
    ReviewJson {
        id: id.to_string(),
        author: fm.author.clone(),
        target: fm.target.clone().into(),
        head_link: commit_link(None, "head"),
        base_link: commit_link(None, "base"),
        state: fm.state,
        verdict: fm.verdict,
        created: fm.created,
        submitted: fm.submitted,
        created_commit: fm.created_commit.clone(),
        implements: fm.implements.as_ref().map(|r| format!("rdm:{}", r.label())),
        change_branch: fm.change_branch.clone(),
        follows: fm.follows.clone(),
        source_verification_skipped: None,
        anchors_degraded: fm.degraded_anchor_count(),
        body: doc.body.clone(),
        comments: fm
            .comments
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let note = comment_notes.get(i).cloned().flatten();
                ReviewCommentJson {
                    id: c.id,
                    doc: c.doc.clone(),
                    status: c.status,
                    closed: c.status.is_terminal(),
                    applied_commit: c.applied_commit.clone(),
                    applied_commit_repo: c.effective_applied_commit_repo(&fm.target),
                    applied_commit_link: commit_link(Some(c.id), "applied_commit"),
                    anchor: c.anchor.clone(),
                    anchor_state: comment_anchor_state(c),
                    intended_path: c.intended_path.clone(),
                    document: c.document.as_ref().map(|d| format!("rdm:{}", d.label())),
                    body: c.body.clone(),
                    reply: c.reply.clone(),
                    resolution: resolution_to_json(resolutions.get(i).unwrap_or(&unresolved)),
                    source_link: if note.is_some() {
                        None
                    } else {
                        change_head.and_then(|head| {
                            c.anchor
                                .as_ref()
                                .and_then(|a| crate::change::permalink_for(head, a))
                                .map(|link| link.to_string())
                        })
                    },
                    unresolved_reason: note,
                    target: comment_target_to_json(
                        targets.get(i).unwrap_or_else(|| &fallback_targets[i]),
                    ),
                }
            })
            .collect(),
    }
}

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
                    kind: doc.kind.as_str(),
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
                    kind: skip.kind.as_str(),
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

// ---------------------------------------------------------------------------
// Model policy: `rdm model show`/`resolve`
// ---------------------------------------------------------------------------

/// `rdm model resolve --format json`: one dispatch step resolved to a
/// profile on a host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ResolvedModelJson {
    /// The dispatch step.
    pub step: String,
    /// The host.
    pub host: String,
    /// The active preset's name; always serialized, `null` when none.
    pub preset: Option<String>,
    /// The tier the step resolved to (an unset step still reports the tier
    /// it would run at).
    pub tier: String,
    /// `null` only for an unset review-find-cross.
    pub model: Option<String>,
    /// `null` only for an unset review-find-cross.
    pub effort: Option<String>,
    /// The model's provider label (`[models.providers]`, else the model id);
    /// `null` only for an unset review-find-cross.
    pub provider: Option<String>,
    /// The agent definition a Claude dispatch on this profile goes through
    /// ([`crate::agent_config::dispatch_agent_name`]): `rdm-effort-<effort>`
    /// for an alias model, else the generated `rdm-m-*` definition. Present
    /// only on the claude host for a resolved step, so the codex JSON is
    /// unchanged.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// The escalation count; present (including 0) only for the escalating
    /// steps, so the other steps' JSON is unchanged.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub escalations: Option<u32>,
}

/// `rdm model show --format json`: the full resolved policy for a host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ModelPolicyJson {
    /// The host.
    pub host: String,
    /// The active preset's name; always serialized, `null` when none.
    pub preset: Option<String>,
    /// Every selectable preset name, built-in and configured, sorted.
    pub presets: Vec<String>,
    /// The small tier's model.
    pub small: String,
    /// The medium tier's model.
    pub medium: String,
    /// The large tier's model.
    pub large: String,
    /// The frontier tier's model.
    pub frontier: String,
    /// The review steps' tier floor.
    pub review_floor: String,
    /// The plan step's tier floor.
    pub plan_floor: String,
    /// The configured escalation cap, before any per-host clamp.
    pub escalation_cap: String,
    /// Each tier's profile (the tier layer only).
    pub profiles: ModelProfilesJson,
    /// Each dispatch step, fully resolved.
    pub steps: Vec<ModelStepJson>,
}

/// Each tier's profile in a [`ModelPolicyJson`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ModelProfilesJson {
    /// The small tier's profile.
    pub small: Profile,
    /// The medium tier's profile.
    pub medium: Profile,
    /// The large tier's profile.
    pub large: Profile,
    /// The frontier tier's profile.
    pub frontier: Profile,
}

/// One dispatch step in a [`ModelPolicyJson`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ModelStepJson {
    /// The dispatch step.
    pub step: String,
    /// The tier the step resolves to.
    pub tier: String,
    /// `null` only for an unset review-find-cross.
    pub model: Option<String>,
    /// `null` only for an unset review-find-cross.
    pub effort: Option<String>,
    /// The model's provider label; `null` only for an unset
    /// review-find-cross.
    pub provider: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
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
    fn search_result_to_json_fields() {
        let result = SearchResult {
            kind: ItemKind::Task,
            identifier: "fix-bug".to_string(),
            project: "acme".to_string(),
            title: "Fix Bug".to_string(),
            snippet: "...fix the bug...".to_string(),
            score: 42,
            tags: Some(vec!["bug".to_string()]),
            status: Some("open".to_string()),
            item: Some(ItemRef::Task {
                slug: "fix-bug".to_string(),
            }),
        };
        let json = search_result_to_json(&result);
        assert_eq!(json.kind, ItemKind::Task);
        assert_eq!(json.identifier, "fix-bug");
        assert_eq!(json.project, "acme");
        assert_eq!(json.title, "Fix Bug");
        assert_eq!(json.snippet, "...fix the bug...");
        assert_eq!(json.tags, Some(vec!["bug".to_string()]));
        assert_eq!(json.status.as_deref(), Some("open"));
        assert_eq!(json.slug.as_deref(), Some("fix-bug"));
        assert_eq!(json.roadmap, None);
        assert_eq!(json.stem, None);
        assert_eq!(json.item_ref.as_deref(), Some("task/fix-bug"));
        assert_eq!(json.review_ref.as_deref(), Some("task/fix-bug"));
    }

    #[test]
    fn search_result_to_json_structures_a_phase_hit_and_leaves_a_review_bare() {
        let phase = SearchResult {
            kind: ItemKind::Phase,
            identifier: "alpha/phase-1-setup".to_string(),
            project: "acme".to_string(),
            title: "Setup".to_string(),
            snippet: "Setup".to_string(),
            score: 1,
            tags: None,
            status: Some("in-progress".to_string()),
            item: Some(ItemRef::Phase {
                roadmap: "alpha".to_string(),
                stem: "phase-1-setup".to_string(),
            }),
        };
        let json = search_result_to_json(&phase);
        assert_eq!(json.roadmap.as_deref(), Some("alpha"));
        assert_eq!(json.stem.as_deref(), Some("phase-1-setup"));
        assert_eq!(json.slug, None);
        assert_eq!(json.item_ref.as_deref(), Some("alpha/phase-1-setup"));
        assert_eq!(
            json.review_ref.as_deref(),
            Some("phase/alpha/phase-1-setup")
        );

        let review = SearchResult {
            kind: ItemKind::Review,
            identifier: "r1".to_string(),
            item: None,
            status: None,
            ..phase
        };
        let value = serde_json::to_value(search_result_to_json(&review)).unwrap();
        for key in ["status", "roadmap", "stem", "slug", "ref", "review_ref"] {
            assert!(value.get(key).is_none(), "review hit carries {key}");
        }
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

    // -- review JSON --

    use crate::model::{ReviewComment, ReviewState};
    use chrono::TimeZone;

    fn make_review_doc() -> Document<Review> {
        Document {
            frontmatter: Review {
                id: "2026-07-01-1430-a1b2".to_string(),
                author: "ed".to_string(),
                target: ReviewTarget::Item(ItemRef::Task {
                    slug: "fix-login".to_string(),
                }),
                state: ReviewState::Submitted,
                verdict: Some(Verdict::RequestChanges),
                created: Utc.with_ymd_and_hms(2026, 7, 1, 14, 30, 0).unwrap(),
                submitted: Some(Utc.with_ymd_and_hms(2026, 7, 1, 14, 55, 0).unwrap()),
                created_commit: Some("abc123".to_string()),
                comments: vec![ReviewComment {
                    anchor_state: None,
                    intended_path: None,
                    document: None,
                    id: 1,
                    doc: None,
                    status: ReviewCommentStatus::Open,
                    applied_commit: None,
                    applied_commit_repo: None,
                    anchor: Some(Anchor::TextQuote {
                        quote: "the span".to_string(),
                        prefix: "before ".to_string(),
                        suffix: " after".to_string(),
                    }),
                    body: "Tighten this.".to_string(),
                    reply: None,
                }],
                implements: None,
                change_branch: None,
                follows: None,
            },
            body: "Overall summary.".to_string(),
            unknown: crate::document::UnknownKeys::default(),
        }
    }

    #[test]
    fn review_json_includes_metadata_anchor_and_resolution() {
        let doc = make_review_doc();
        let resolutions = vec![ResolvedComment {
            resolution: Resolution::Original {
                range: 7..15,
                drifted: false,
                current: Some(3..11),
            },
            quote: Some("the span".to_string()),
        }];
        let json = review_to_json("2026-07-01-1430-a1b2", &doc, &resolutions, &[], &[]);
        let v: serde_json::Value = serde_json::to_value(&json).unwrap();
        assert_eq!(v["id"], "2026-07-01-1430-a1b2");
        assert_eq!(v["target"]["kind"], "task");
        assert_eq!(v["target"]["slug"], "fix-login");
        assert_eq!(v["target"]["ref"], "task/fix-login");
        assert_eq!(v["state"], "submitted");
        assert_eq!(v["verdict"], "request-changes");
        assert_eq!(v["created_commit"], "abc123");
        assert_eq!(v["body"], "Overall summary.");
        let c = &v["comments"][0];
        assert_eq!(c["id"], 1);
        assert_eq!(c["status"], "open");
        assert_eq!(c["anchor"]["anchor_type"], "text-quote");
        assert_eq!(c["anchor"]["quote"], "the span");
        assert_eq!(c["anchor"]["prefix"], "before ");
        assert_eq!(c["resolution"]["state"], "resolved");
        assert_eq!(c["resolution"]["quote"], "the span");
        assert_eq!(c["resolution"]["range_start"], 7);
        assert_eq!(c["resolution"]["range_end"], 15);
        assert_eq!(c["resolution"]["body"], "original");
        assert_eq!(c["resolution"]["current"]["range_start"], 3);
        assert_eq!(c["resolution"]["current"]["range_end"], 11);
    }

    #[test]
    fn review_json_reports_follows_only_on_a_follow_up() {
        let mut doc = make_review_doc();
        let plain = serde_json::to_value(review_to_json("id", &doc, &[], &[], &[])).unwrap();
        assert!(
            plain.get("follows").is_none(),
            "a review that follows nothing carries no `follows` key: {plain}"
        );

        doc.frontmatter.target = ReviewTarget::Change {
            head: "b".repeat(40),
            base: Some("a".repeat(40)),
        };
        doc.frontmatter.follows = Some("2026-06-30-0900-c3d4".to_string());
        let follow_up = serde_json::to_value(review_to_json("id", &doc, &[], &[], &[])).unwrap();
        assert_eq!(follow_up["follows"], "2026-06-30-0900-c3d4");
        // The base it covers from is the ordinary target base.
        assert_eq!(follow_up["target"]["base"], "a".repeat(40));
    }

    #[test]
    fn review_json_drifted_resolution_marks_original_body() {
        let doc = make_review_doc();
        let resolutions = vec![ResolvedComment {
            resolution: Resolution::Original {
                range: 7..15,
                drifted: true,
                current: None,
            },
            quote: Some("the span".to_string()),
        }];
        let json = review_to_json("id", &doc, &resolutions, &[], &[]);
        let v: serde_json::Value = serde_json::to_value(&json).unwrap();
        let r = &v["comments"][0]["resolution"];
        assert_eq!(r["state"], "drifted");
        assert_eq!(r["quote"], "the span");
        // Drifted ranges always index the created_commit body — spelled out.
        assert_eq!(r["body"], "original");
        assert!(r["current"].is_null());
    }

    #[test]
    fn review_json_current_resolution_marks_current_body() {
        let doc = make_review_doc();
        let resolutions = vec![ResolvedComment {
            resolution: Resolution::Current { range: 3..11 },
            quote: Some("the span".to_string()),
        }];
        let json = review_to_json("id", &doc, &resolutions, &[], &[]);
        let v: serde_json::Value = serde_json::to_value(&json).unwrap();
        let r = &v["comments"][0]["resolution"];
        assert_eq!(r["state"], "resolved");
        assert_eq!(r["body"], "current");
        // A current-body resolution's range is its current placement.
        assert_eq!(r["current"]["range_start"], 3);
        assert_eq!(r["current"]["range_end"], 11);
    }

    #[test]
    fn review_json_missing_resolution_defaults_to_unresolved() {
        let doc = make_review_doc();
        let json = review_to_json("id", &doc, &[], &[], &[]);
        let v: serde_json::Value = serde_json::to_value(&json).unwrap();
        let r = &v["comments"][0]["resolution"];
        assert_eq!(r["state"], "unresolved");
        assert!(r.get("quote").is_none());
        // Always present, null for an unresolved anchor.
        assert!(r.get("current").is_some_and(serde_json::Value::is_null));
    }

    #[test]
    fn review_json_draft_omits_absent_optionals() {
        let mut doc = make_review_doc();
        doc.frontmatter.state = ReviewState::Draft;
        doc.frontmatter.verdict = None;
        doc.frontmatter.submitted = None;
        doc.frontmatter.created_commit = None;
        doc.frontmatter.comments.clear();
        let json = review_to_json("id", &doc, &[], &[], &[]);
        let v: serde_json::Value = serde_json::to_value(&json).unwrap();
        assert!(v.get("verdict").is_none());
        assert!(v.get("submitted").is_none());
        assert!(v.get("created_commit").is_none());
        assert_eq!(v["state"], "draft");
    }

    #[test]
    fn review_json_reports_a_comment_document_and_its_plan_item_target() {
        let mut doc = make_review_doc();
        doc.frontmatter.target = ReviewTarget::Change {
            head: "a".repeat(40),
            base: Some("b".repeat(40)),
        };
        let comment = &mut doc.frontmatter.comments[0];
        comment.anchor = None;
        comment.anchor_state = Some(crate::model::AnchorState::WholeDocument);
        comment.document = Some(ItemRef::Phase {
            roadmap: "auth".to_string(),
            stem: "phase-2-login".to_string(),
        });
        let json = review_to_json("id", &doc, &[], &[], &[]);
        let v: serde_json::Value = serde_json::to_value(&json).unwrap();
        let c = &v["comments"][0];
        assert_eq!(c["document"], "rdm:phase/auth/phase-2-login");
        assert_eq!(c["target"]["level"], "plan-item");
        assert_eq!(c["target"]["link"], "rdm:phase/auth/phase-2-login");
        assert_eq!(c["target"]["reason"], "whole-document");
        assert_eq!(c["target"]["unverified"], false);
        assert_eq!(c["anchor_state"], "whole-document");
        assert_eq!(v["anchors_degraded"], 0);
    }

    #[test]
    fn review_json_omits_document_when_none_is_stored() {
        let doc = make_review_doc();
        let json = review_to_json("id", &doc, &[], &[], &[]);
        let v: serde_json::Value = serde_json::to_value(&json).unwrap();
        assert!(v["comments"][0].get("document").is_none(), "{v}");
    }

    #[test]
    fn review_json_counts_degraded_anchors_at_the_review_level() {
        let mut doc = make_review_doc();
        // Always present, zero for a review whose anchors are intact.
        let json = review_to_json("id", &doc, &[], &[], &[]);
        let v: serde_json::Value = serde_json::to_value(&json).unwrap();
        assert_eq!(v["anchors_degraded"], 0);

        let mut degraded = doc.frontmatter.comments[0].clone();
        degraded.id = 2;
        degraded.anchor = None;
        degraded.anchor_state = Some(crate::model::AnchorState::QuoteNotFound);
        let mut whole = degraded.clone();
        whole.id = 3;
        whole.anchor_state = Some(crate::model::AnchorState::WholeDocument);
        doc.frontmatter.comments.push(degraded);
        doc.frontmatter.comments.push(whole);
        let json = review_to_json("id", &doc, &[], &[], &[]);
        let v: serde_json::Value = serde_json::to_value(&json).unwrap();
        assert_eq!(v["anchors_degraded"], 1);
    }

    /// A comment whose `comment_notes` entry is `Some` (a stored anchor
    /// naming a directory or submodule, per
    /// [`crate::change::change_anchor_ineligibility`]) must surface that
    /// reason and emit no `source_link` — even though a permalink could
    /// otherwise be built from the anchor's path and recorded line range.
    #[test]
    fn review_json_suppresses_the_permalink_and_names_the_reason_when_a_note_is_present() {
        let mut doc = make_review_doc();
        doc.frontmatter.target = ReviewTarget::Change {
            head: "a".repeat(40),
            base: Some("b".repeat(40)),
        };
        doc.frontmatter.comments[0].anchor = Some(Anchor::FileQuote {
            path: "sub".to_string(),
            quote: "a.txt".to_string(),
            occurrence: 1,
            start_line: 1,
            end_line: 1,
        });
        let resolutions = vec![ResolvedComment {
            resolution: Resolution::Unresolved,
            quote: None,
        }];
        let notes = vec![Some("'sub' is a directory, not a file".to_string())];
        let json = review_to_json("id", &doc, &resolutions, &notes, &[]);
        let v: serde_json::Value = serde_json::to_value(&json).unwrap();
        let c = &v["comments"][0];
        assert_eq!(c["unresolved_reason"], "'sub' is a directory, not a file");
        assert!(c.get("source_link").is_none(), "{c}");
    }

    /// The pre-existing behavior this suite must not regress: with no note
    /// (the common case — including a source repo that could not be reached
    /// at all, which is a *verification* skip, not an anchor defect), the
    /// permalink still renders from the anchor alone, independent of
    /// resolution state.
    #[test]
    fn review_json_still_emits_the_permalink_with_no_note_even_when_unresolved() {
        let mut doc = make_review_doc();
        doc.frontmatter.target = ReviewTarget::Change {
            head: "a".repeat(40),
            base: Some("b".repeat(40)),
        };
        doc.frontmatter.comments[0].anchor = Some(Anchor::FileQuote {
            path: "src/lib.rs".to_string(),
            quote: "fn touched".to_string(),
            occurrence: 1,
            start_line: 2,
            end_line: 2,
        });
        let resolutions = vec![ResolvedComment {
            resolution: Resolution::Unresolved,
            quote: None,
        }];
        let json = review_to_json("id", &doc, &resolutions, &[], &[]);
        let v: serde_json::Value = serde_json::to_value(&json).unwrap();
        let c = &v["comments"][0];
        assert!(c.get("unresolved_reason").is_none(), "{c}");
        assert_eq!(
            c["source_link"],
            format!("rdm:src/src/lib.rs@{}#L2", "a".repeat(40))
        );
    }

    #[test]
    fn review_json_emits_commit_links_for_a_change_review() {
        let mut doc = make_review_doc();
        doc.frontmatter.target = ReviewTarget::Change {
            head: "a".repeat(40),
            base: Some("b".repeat(40)),
        };
        doc.frontmatter.comments[0].status = ReviewCommentStatus::Addressed;
        doc.frontmatter.comments[0].applied_commit = Some("c".repeat(40));
        let v = serde_json::to_value(review_to_json("id", &doc, &[], &[], &[])).unwrap();
        assert_eq!(v["head_link"], format!("rdm:src@{}", "a".repeat(40)));
        assert_eq!(v["base_link"], format!("rdm:src@{}", "b".repeat(40)));
        // `ref` is head-only: `base` is provenance, not identity.
        assert_eq!(v["target"]["ref"], format!("change/{}", "a".repeat(40)));
        assert_eq!(v["target"]["base"], "b".repeat(40));
        let c = &v["comments"][0];
        assert_eq!(c["applied_commit"], "c".repeat(40));
        // No stored repository: a change review's record reads as `source`.
        assert_eq!(c["applied_commit_repo"], "source");
        assert_eq!(
            c["applied_commit_link"],
            format!("rdm:src@{}", "c".repeat(40))
        );
    }

    #[test]
    fn review_json_reports_a_plan_applied_commit_on_a_change_review_without_a_link() {
        let mut doc = make_review_doc();
        doc.frontmatter.target = ReviewTarget::Change {
            head: "a".repeat(40),
            base: None,
        };
        doc.frontmatter.comments[0].status = ReviewCommentStatus::Addressed;
        doc.frontmatter.comments[0].applied_commit = Some("c".repeat(40));
        doc.frontmatter.comments[0].applied_commit_repo = Some(CommitRepo::Plan);
        let v = serde_json::to_value(review_to_json("id", &doc, &[], &[], &[])).unwrap();
        let c = &v["comments"][0];
        assert_eq!(c["applied_commit"], "c".repeat(40));
        assert_eq!(c["applied_commit_repo"], "plan");
        assert!(c.get("applied_commit_link").is_none(), "{c}");
    }

    #[test]
    fn review_json_links_a_source_applied_commit_on_a_plan_document_review() {
        let mut doc = make_review_doc();
        doc.frontmatter.comments[0].status = ReviewCommentStatus::Addressed;
        doc.frontmatter.comments[0].applied_commit = Some("c".repeat(40));
        doc.frontmatter.comments[0].applied_commit_repo = Some(CommitRepo::Source);
        let v = serde_json::to_value(review_to_json("id", &doc, &[], &[], &[])).unwrap();
        let c = &v["comments"][0];
        assert_eq!(c["applied_commit_repo"], "source");
        assert_eq!(
            c["applied_commit_link"],
            format!("rdm:src@{}", "c".repeat(40))
        );
    }

    #[test]
    fn review_json_omits_the_repo_of_a_comment_with_no_applied_commit() {
        let doc = make_review_doc();
        let v = serde_json::to_value(review_to_json("id", &doc, &[], &[], &[])).unwrap();
        assert!(v["comments"][0].get("applied_commit_repo").is_none());
    }

    #[test]
    fn review_json_target_ref_for_a_phase() {
        let mut doc = make_review_doc();
        doc.frontmatter.target = ReviewTarget::Item(ItemRef::Phase {
            roadmap: "alpha".to_string(),
            stem: "phase-1-setup".to_string(),
        });
        let v = serde_json::to_value(review_to_json("id", &doc, &[], &[], &[])).unwrap();
        assert_eq!(v["target"]["kind"], "phase");
        assert_eq!(v["target"]["roadmap"], "alpha");
        assert_eq!(v["target"]["stem"], "phase-1-setup");
        assert_eq!(v["target"]["ref"], "phase/alpha/phase-1-setup");
    }

    #[test]
    fn review_json_comment_closed_follows_terminal_status() {
        let mut doc = make_review_doc();
        let template = doc.frontmatter.comments[0].clone();
        doc.frontmatter.comments = [
            ReviewCommentStatus::Open,
            ReviewCommentStatus::Addressed,
            ReviewCommentStatus::WontFix,
        ]
        .into_iter()
        .zip(1..)
        .map(|(status, id)| ReviewComment {
            id,
            status,
            ..template.clone()
        })
        .collect();
        let v = serde_json::to_value(review_to_json("id", &doc, &[], &[], &[])).unwrap();
        let closed: Vec<(&str, bool)> = v["comments"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| {
                (
                    c["status"].as_str().unwrap(),
                    c["closed"].as_bool().unwrap(),
                )
            })
            .collect();
        assert_eq!(
            closed,
            vec![("open", false), ("addressed", true), ("wont-fix", true)]
        );
    }

    #[test]
    fn review_json_emits_no_commit_links_for_a_plan_document_review() {
        let mut doc = make_review_doc();
        doc.frontmatter.comments[0].status = ReviewCommentStatus::Addressed;
        doc.frontmatter.comments[0].applied_commit = Some("c".repeat(40));
        let v = serde_json::to_value(review_to_json("id", &doc, &[], &[], &[])).unwrap();
        assert!(v.get("head_link").is_none(), "{v}");
        assert!(v.get("base_link").is_none(), "{v}");
        let c = &v["comments"][0];
        assert_eq!(c["applied_commit"], "c".repeat(40));
        // No stored repository: a plan-document record reads as `plan`.
        assert_eq!(c["applied_commit_repo"], "plan");
        assert!(c.get("applied_commit_link").is_none(), "{c}");
    }

    /// A change review with one whole-document comment and one `FileQuote`
    /// comment on `src/lib.rs`.
    fn change_review_doc() -> Document<Review> {
        let mut doc = make_review_doc();
        doc.frontmatter.target = ReviewTarget::Change {
            head: "a".repeat(40),
            base: Some("b".repeat(40)),
        };
        let mut whole = doc.frontmatter.comments[0].clone();
        whole.anchor = None;
        whole.anchor_state = Some(crate::model::AnchorState::WholeDocument);
        let mut quoted = whole.clone();
        quoted.id = 2;
        quoted.anchor_state = None;
        quoted.anchor = Some(Anchor::FileQuote {
            path: "src/lib.rs".to_string(),
            quote: "fn touched".to_string(),
            occurrence: 1,
            start_line: 2,
            end_line: 2,
        });
        doc.frontmatter.comments = vec![whole, quoted];
        doc
    }

    #[test]
    fn review_json_maps_each_supplied_target_onto_its_comment() {
        use crate::comment_target::{CommentTarget, TargetLevel, TargetReason};
        let doc = change_review_doc();
        let head = "a".repeat(40);
        let targets = vec![
            CommentTarget {
                link: crate::link::Link::Commit { rev: head.clone() },
                level: TargetLevel::Commit,
                reason: Some(TargetReason::Stored(
                    crate::model::AnchorState::WholeDocument,
                )),
                unverified: false,
            },
            CommentTarget {
                link: crate::link::Link::Code {
                    path: "src/lib.rs".to_string(),
                    rev: Some(head.clone()),
                    lines: Some((2, None)),
                },
                level: TargetLevel::Range,
                reason: None,
                unverified: true,
            },
        ];
        let v = serde_json::to_value(review_to_json("id", &doc, &[], &[], &targets)).unwrap();
        let whole = &v["comments"][0];
        assert_eq!(
            whole["target"],
            serde_json::json!({
                "link": format!("rdm:src@{head}"),
                "level": "commit",
                "reason": "whole-document",
                "unverified": false,
            })
        );
        assert!(whole.get("source_link").is_none(), "{whole}");
        let quoted = &v["comments"][1];
        assert_eq!(
            quoted["target"],
            serde_json::json!({
                "link": format!("rdm:src/src/lib.rs@{head}#L2"),
                "level": "range",
                "unverified": true,
            })
        );
        assert_eq!(
            quoted["source_link"],
            format!("rdm:src/src/lib.rs@{head}#L2")
        );
    }

    #[test]
    fn review_json_spells_an_ineligible_target_with_its_note() {
        use crate::comment_target::{CommentTarget, TargetLevel, TargetReason};
        let doc = make_review_doc();
        let targets = vec![CommentTarget {
            link: crate::link::Link::Commit {
                rev: "a".repeat(40),
            },
            level: TargetLevel::Commit,
            reason: Some(TargetReason::Ineligible(
                "'sub' is a directory, not a file".to_string(),
            )),
            unverified: false,
        }];
        let v = serde_json::to_value(review_to_json("id", &doc, &[], &[], &targets)).unwrap();
        let t = &v["comments"][0]["target"];
        assert_eq!(t["reason"], "ineligible");
        assert_eq!(t["reason_note"], "'sub' is a directory, not a file");
    }

    #[test]
    fn review_json_gives_every_comment_a_target_even_with_no_targets_supplied() {
        let doc = change_review_doc();
        let expected: Vec<CommentTargetJson> = crate::comment_target::comment_targets(
            None::<&crate::source::MemorySourceRepo>,
            &doc.frontmatter,
        )
        .iter()
        .map(comment_target_to_json)
        .collect();
        let json = review_to_json("id", &doc, &[], &[], &[]);
        let got: Vec<CommentTargetJson> = json.comments.iter().map(|c| c.target.clone()).collect();
        assert_eq!(got, expected);
        assert_eq!(got[0].level, "commit");
        assert_eq!(got[0].reason.as_deref(), Some("whole-document"));
        assert_eq!(got[1].level, "range");
        assert!(got[1].unverified);
        assert_eq!(
            json.comments[1].source_link.as_deref(),
            Some(got[1].link.as_str())
        );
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
                document: ReferringDoc::Task {
                    slug: "malformed".to_string(),
                },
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
            document: ReferringDoc::Task {
                slug: "landed".to_string(),
            },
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
            document: ReferringDoc::Review {
                id: "2026-07-01-1430-a1b2".to_string(),
                comment: None,
            },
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
        level: crate::comment_target::TargetLevel,
        reason: Option<crate::comment_target::TargetReason>,
    ) -> crate::ops::links::CodeAnnotation {
        crate::ops::links::CodeAnnotation {
            document: ReferringDoc::Review {
                id: "r1".to_string(),
                comment: Some(2),
            },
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
        use crate::comment_target::{TargetLevel, TargetReason};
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
            document: ReferringDoc::Task {
                slug: "t".to_string(),
            },
            reference: crate::ops::links::BacklinkRef::Body { byte_range: 4..30 },
            link: crate::link::Link::Code {
                path: "src/lib.rs".to_string(),
                rev: None,
                lines: Some((1, None)),
            },
            level: crate::comment_target::TargetLevel::Range,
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
    fn run_to_json_carries_target_keys_and_derived_completeness() {
        use crate::model::{Effort, RunRound, RunTarget, RunUnit};
        let at = |s: &str| {
            chrono::DateTime::parse_from_rfc3339(s)
                .unwrap()
                .with_timezone(&Utc)
        };
        let doc = Document {
            frontmatter: Run {
                id: "2026-09-24-1530-a1b2".to_string(),
                project: "rdm".to_string(),
                driver: RunDriver::Autopilot,
                target: RunTarget::Roadmap("alpha".to_string()),
                session_uuid: None,
                args: None,
                status: RunStatus::Open,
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
                        unit: "phase-2-two".to_string(),
                        attempt: 1,
                        started: at("2026-09-24T15:41:00Z"),
                        ended: None,
                        outcome: None,
                        rounds: vec![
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
                        ],
                    },
                ],
            },
            body: String::new(),
            unknown: crate::document::UnknownKeys::default(),
        };
        let v = serde_json::to_value(run_to_json(&doc)).unwrap();
        assert_eq!(v["units"][0]["rounds"], serde_json::json!([]));
        assert_eq!(
            v["units"][1]["rounds"],
            serde_json::json!([
                {"step": "implement", "model": "opus", "effort": "medium", "round": 0},
                {"step": "implement-rework", "model": "fable", "effort": "high", "round": 1, "provider": "anthropic"},
            ])
        );
        assert_eq!(v["roadmap"], "alpha");
        assert!(v.get("task").is_none());
        assert!(v.get("session_uuid").is_none());
        assert_eq!(v["status"], "open");
        assert_eq!(v["driver"], "autopilot");
        assert_eq!(v["complete"], false);
        assert_eq!(v["started"], "2026-09-24T15:30:12.345Z");
        assert_eq!(v["units"][0]["complete"], true);
        assert_eq!(v["units"][0]["outcome"], "reviewed");
        assert_eq!(v["units"][1]["complete"], false);
        assert!(v["units"][1].get("ended").is_none());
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

/// The JSON `review show` and `review list` print for one review: the
/// review with the resolutions, notes and targets of
/// [`crate::ops::reviews::read_review`], and its source note.
#[must_use]
pub fn review_reading_to_json(
    review_id: &str,
    doc: &Document<Review>,
    reading: crate::ops::reviews::ReviewResolution,
) -> ReviewJson {
    review_to_json(
        review_id,
        doc,
        &reading.resolutions,
        &reading.comment_notes,
        &reading.targets,
    )
    .with_source_note(reading.source_note)
}

/// The JSON `rdm cost report --format json` prints: the core
/// [`RoadmapCostReport`](crate::cost_report::RoadmapCostReport), flattened,
/// plus the project its run records were read from.
#[derive(Debug, Serialize)]
pub struct CostReportJson<'a> {
    /// The project the run records were read from.
    pub project: &'a str,
    /// The report.
    #[serde(flatten)]
    pub report: &'a crate::cost_report::RoadmapCostReport,
}

/// Build a [`CostReportJson`] from the project and its report.
#[must_use]
pub fn cost_report_to_json<'a>(
    project: &'a str,
    report: &'a crate::cost_report::RoadmapCostReport,
) -> CostReportJson<'a> {
    CostReportJson { project, report }
}
