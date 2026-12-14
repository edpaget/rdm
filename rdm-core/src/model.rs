/// Data model types for roadmaps, phases, and tasks.
use std::fmt;
use std::str::FromStr;

use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};

use crate::document::DeclaredKeys;
use crate::item_ref::ItemRef;

/// Error returned when a string cannot be parsed into one of the model enums.
///
/// Unlike a bare `String`, this implements [`std::error::Error`], so it
/// composes with `?` and `anyhow` without a `.map_err(|e| anyhow!(e))` wrapper.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    kind: &'static str,
    value: String,
    expected: std::borrow::Cow<'static, str>,
}

impl ParseError {
    /// Creates a parse error for `kind` (e.g. `"priority"`) from the rejected
    /// `value`, listing the `expected` accepted values.
    ///
    /// `expected` is usually a literal, but may be built at run time from a
    /// single source of truth (see [`AnchorState::KNOWN`]). Public so a
    /// parser outside `rdm-core` words its refusals exactly like core's.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_core::model::ParseError;
    ///
    /// let err = ParseError::new("colour", "teal", "red or blue");
    /// assert_eq!(err.to_string(), "invalid colour: 'teal' (expected red or blue)");
    /// ```
    #[must_use]
    pub fn new(
        kind: &'static str,
        value: &str,
        expected: impl Into<std::borrow::Cow<'static, str>>,
    ) -> Self {
        Self {
            kind,
            value: value.to_string(),
            expected: expected.into(),
        }
    }
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "invalid {}: '{}' (expected {})",
            self.kind, self.value, self.expected
        )
    }
}

impl std::error::Error for ParseError {}

/// A note a status transition records alongside the status itself.
///
/// The one declaration of which status records which note: each status
/// type's `note()` maps its statuses here, and `rdm describe` projects that
/// mapping (as `value_flags`) so a client learns the flag from rdm instead
/// of hard-coding a status name.
///
/// # Examples
///
/// ```
/// use rdm_core::model::{PhaseStatus, StatusNote};
///
/// assert_eq!(PhaseStatus::Blocked.note(), Some(StatusNote::Reason));
/// assert_eq!(StatusNote::Reason.flag(), "reason");
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusNote {
    /// A free-form reason (why the item was parked or closed).
    Reason,
    /// The commit that applied a change (a review comment's fix).
    AppliedCommit,
}

impl StatusNote {
    /// The CLI long flag (without the leading `--`) that records this note.
    #[must_use]
    pub fn flag(self) -> &'static str {
        match self {
            StatusNote::Reason => "reason",
            StatusNote::AppliedCommit => "applied-commit",
        }
    }
}

/// Status of a roadmap phase.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PhaseStatus {
    /// Work has not yet begun.
    NotStarted,
    /// Work is actively underway.
    InProgress,
    /// Implementation is finalized and awaiting review.
    NeedsReview,
    /// Review has passed; awaiting merge to main.
    Reviewed,
    /// Phase is complete.
    Done,
    /// Phase is blocked by an external dependency.
    Blocked,
    /// Phase was closed without completing.
    WontFix,
}

impl PhaseStatus {
    /// Returns `true` for terminal states (`Done` or `WontFix`).
    ///
    /// Terminal states stamp a `completed` date on the phase and count
    /// toward roadmap completion equally.
    #[must_use]
    pub fn is_terminal(&self) -> bool {
        matches!(self, PhaseStatus::Done | PhaseStatus::WontFix)
    }

    /// The note this status records, if any: `Blocked` records a
    /// [`StatusNote::Reason`] (`phase update --reason`, the escalation note).
    #[must_use]
    pub fn note(&self) -> Option<StatusNote> {
        match self {
            PhaseStatus::Blocked => Some(StatusNote::Reason),
            PhaseStatus::NotStarted
            | PhaseStatus::InProgress
            | PhaseStatus::NeedsReview
            | PhaseStatus::Reviewed
            | PhaseStatus::Done
            | PhaseStatus::WontFix => None,
        }
    }

    /// Returns `true` for the "active work" group: `InProgress`,
    /// `NeedsReview`, or `Reviewed`.
    ///
    /// These are the phases someone has started and not yet landed — the
    /// set `rdm tree --active` and `rdm phase list --active` show. Mirrored
    /// by [`TaskStatus::is_active`].
    #[must_use]
    pub fn is_active(&self) -> bool {
        matches!(
            self,
            PhaseStatus::InProgress | PhaseStatus::NeedsReview | PhaseStatus::Reviewed
        )
    }
}

impl fmt::Display for PhaseStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PhaseStatus::NotStarted => write!(f, "not-started"),
            PhaseStatus::InProgress => write!(f, "in-progress"),
            PhaseStatus::NeedsReview => write!(f, "needs-review"),
            PhaseStatus::Reviewed => write!(f, "reviewed"),
            PhaseStatus::Done => write!(f, "done"),
            PhaseStatus::Blocked => write!(f, "blocked"),
            PhaseStatus::WontFix => write!(f, "wont-fix"),
        }
    }
}

impl FromStr for PhaseStatus {
    type Err = ParseError;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        match s {
            "not-started" => Ok(PhaseStatus::NotStarted),
            "in-progress" => Ok(PhaseStatus::InProgress),
            "needs-review" => Ok(PhaseStatus::NeedsReview),
            "reviewed" => Ok(PhaseStatus::Reviewed),
            "done" => Ok(PhaseStatus::Done),
            "blocked" => Ok(PhaseStatus::Blocked),
            "wont-fix" => Ok(PhaseStatus::WontFix),
            other => Err(ParseError::new(
                "phase status",
                other,
                "not-started, in-progress, needs-review, reviewed, done, blocked, or wont-fix",
            )),
        }
    }
}

/// Status of a standalone task.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TaskStatus {
    /// Task is open and not yet started.
    Open,
    /// Task is actively being worked on.
    InProgress,
    /// Implementation is finalized and awaiting review.
    NeedsReview,
    /// Review has passed; awaiting merge to main.
    Reviewed,
    /// Task is complete.
    Done,
    /// Task is blocked by an external dependency or an undecided question.
    Blocked,
    /// Task was closed without completing.
    WontFix,
}

impl TaskStatus {
    /// Returns `true` for terminal states (`Done` or `WontFix`).
    ///
    /// Terminal states stamp a `completed` date on the task. Mirrors
    /// [`PhaseStatus::is_terminal`].
    #[must_use]
    pub fn is_terminal(&self) -> bool {
        matches!(self, TaskStatus::Done | TaskStatus::WontFix)
    }

    /// The note this status records, if any: `Blocked` and `WontFix` record
    /// a [`StatusNote::Reason`] (`task update --reason`: why it is blocked,
    /// or why it was marked wont-fix).
    #[must_use]
    pub fn note(&self) -> Option<StatusNote> {
        match self {
            TaskStatus::Blocked | TaskStatus::WontFix => Some(StatusNote::Reason),
            TaskStatus::Open
            | TaskStatus::InProgress
            | TaskStatus::NeedsReview
            | TaskStatus::Reviewed
            | TaskStatus::Done => None,
        }
    }

    /// Returns `true` for the "active work" group: `InProgress`,
    /// `NeedsReview`, or `Reviewed`.
    ///
    /// These are the tasks someone has started and not yet landed — the set
    /// `rdm tree --active` and `rdm task list --active` show. Mirrors
    /// [`PhaseStatus::is_active`].
    #[must_use]
    pub fn is_active(&self) -> bool {
        matches!(
            self,
            TaskStatus::InProgress | TaskStatus::NeedsReview | TaskStatus::Reviewed
        )
    }
}

impl fmt::Display for TaskStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TaskStatus::Open => write!(f, "open"),
            TaskStatus::InProgress => write!(f, "in-progress"),
            TaskStatus::NeedsReview => write!(f, "needs-review"),
            TaskStatus::Reviewed => write!(f, "reviewed"),
            TaskStatus::Done => write!(f, "done"),
            TaskStatus::Blocked => write!(f, "blocked"),
            TaskStatus::WontFix => write!(f, "wont-fix"),
        }
    }
}

impl FromStr for TaskStatus {
    type Err = ParseError;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        match s {
            "open" => Ok(TaskStatus::Open),
            "in-progress" => Ok(TaskStatus::InProgress),
            "needs-review" => Ok(TaskStatus::NeedsReview),
            "reviewed" => Ok(TaskStatus::Reviewed),
            "done" => Ok(TaskStatus::Done),
            "blocked" => Ok(TaskStatus::Blocked),
            "wont-fix" => Ok(TaskStatus::WontFix),
            other => Err(ParseError::new(
                "task status",
                other,
                "open, in-progress, needs-review, reviewed, done, blocked, or wont-fix",
            )),
        }
    }
}

/// Priority level for a task or roadmap.
///
/// Variants are ordered from lowest to highest: `Low < Medium < High < Critical`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Priority {
    /// Low priority.
    Low,
    /// Medium priority.
    Medium,
    /// High priority.
    High,
    /// Critical priority.
    Critical,
}

/// Estimated difficulty of a roadmap phase.
///
/// Variants are ordered from lowest to highest:
/// `Trivial < Easy < Moderate < Hard`. Phase 3's estimator maps a difficulty
/// to a [`ModelTier`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Difficulty {
    /// Trivial work (e.g. a one-line change).
    Trivial,
    /// Easy work.
    Easy,
    /// Moderate work.
    Moderate,
    /// Hard work.
    Hard,
}

impl fmt::Display for Difficulty {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Difficulty::Trivial => write!(f, "trivial"),
            Difficulty::Easy => write!(f, "easy"),
            Difficulty::Moderate => write!(f, "moderate"),
            Difficulty::Hard => write!(f, "hard"),
        }
    }
}

impl FromStr for Difficulty {
    type Err = ParseError;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        match s {
            "trivial" => Ok(Difficulty::Trivial),
            "easy" => Ok(Difficulty::Easy),
            "moderate" => Ok(Difficulty::Moderate),
            "hard" => Ok(Difficulty::Hard),
            other => Err(ParseError::new(
                "difficulty",
                other,
                "trivial, easy, moderate, or hard",
            )),
        }
    }
}

impl Difficulty {
    /// Maps this difficulty to the model tier that should run the phase: the
    /// phase estimate's default tier.
    ///
    /// This is the single source of truth for the difficulty→tier default:
    /// `Trivial`/`Easy` → [`ModelTier::Small`], `Moderate` →
    /// [`ModelTier::Medium`], `Hard` → [`ModelTier::Large`]. It backs the
    /// auto-derive in
    /// [`set_phase_estimate`](crate::ops::phase::set_phase_estimate), which
    /// fills the model tier when a difficulty is set without an explicit model.
    #[must_use]
    pub fn model_tier(self) -> ModelTier {
        match self {
            Difficulty::Trivial | Difficulty::Easy => ModelTier::Small,
            Difficulty::Moderate => ModelTier::Medium,
            Difficulty::Hard => ModelTier::Large,
        }
    }
}

/// Model tier that should run a roadmap phase.
///
/// Variants are ordered from smallest to largest:
/// `Small < Medium < Large < Frontier`. It is the field vocabulary of a
/// phase's `model`; the models extension's policy resolves each tier, per
/// host, to a model id plus a reasoning [`Effort`]. `Frontier` is never
/// produced by a built-in default or by [`Difficulty::model_tier`]; it is
/// reached only when an operator writes it explicitly (a `--tier` hint, a
/// phase `model`, `[models.steps]`, or `review_floor`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ModelTier {
    /// Small (cheapest, least capable) tier.
    Small,
    /// Medium tier.
    Medium,
    /// Large tier.
    Large,
    /// Frontier (most capable, most expensive) tier; opt-in only.
    Frontier,
}

impl fmt::Display for ModelTier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ModelTier::Small => write!(f, "small"),
            ModelTier::Medium => write!(f, "medium"),
            ModelTier::Large => write!(f, "large"),
            ModelTier::Frontier => write!(f, "frontier"),
        }
    }
}

impl FromStr for ModelTier {
    type Err = ParseError;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        match s {
            "small" => Ok(ModelTier::Small),
            "medium" => Ok(ModelTier::Medium),
            "large" => Ok(ModelTier::Large),
            "frontier" => Ok(ModelTier::Frontier),
            other => Err(ParseError::new(
                "model tier",
                other,
                "small, medium, large, or frontier",
            )),
        }
    }
}

/// Reasoning effort a model runs at.
///
/// The union of the effort levels both supported hosts' CLIs accept
/// (`claude --effort`, `codex -c model_reasoning_effort`), and the field
/// vocabulary of a run round's `effort`. Not every host accepts every level;
/// which host accepts which is the models extension's policy.
/// Variants are ordered from least to most effort.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Effort {
    /// Low effort.
    Low,
    /// Medium effort.
    Medium,
    /// High effort.
    High,
    /// Extra-high effort.
    Xhigh,
    /// Maximum effort.
    Max,
}

impl fmt::Display for Effort {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Effort::Low => write!(f, "low"),
            Effort::Medium => write!(f, "medium"),
            Effort::High => write!(f, "high"),
            Effort::Xhigh => write!(f, "xhigh"),
            Effort::Max => write!(f, "max"),
        }
    }
}

impl FromStr for Effort {
    type Err = ParseError;

    /// Parses a lowercase reasoning-effort name.
    ///
    /// # Errors
    ///
    /// Returns [`ParseError`] if `s` is not one of `low`, `medium`, `high`,
    /// `xhigh`, or `max`.
    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        match s {
            "low" => Ok(Effort::Low),
            "medium" => Ok(Effort::Medium),
            "high" => Ok(Effort::High),
            "xhigh" => Ok(Effort::Xhigh),
            "max" => Ok(Effort::Max),
            other => Err(ParseError::new(
                "reasoning effort",
                other,
                "low, medium, high, xhigh, or max",
            )),
        }
    }
}

/// Filter value for task list status filtering.
///
/// Wraps the special `"all"` keyword alongside real [`TaskStatus`] values,
/// giving clap proper validation without a raw `String`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskStatusFilter {
    /// Show tasks of all statuses.
    All,
    /// Show tasks matching this specific status.
    Status(TaskStatus),
}

impl fmt::Display for Priority {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Priority::Low => write!(f, "low"),
            Priority::Medium => write!(f, "medium"),
            Priority::High => write!(f, "high"),
            Priority::Critical => write!(f, "critical"),
        }
    }
}

impl FromStr for Priority {
    type Err = ParseError;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        match s {
            "low" => Ok(Priority::Low),
            "medium" => Ok(Priority::Medium),
            "high" => Ok(Priority::High),
            "critical" => Ok(Priority::Critical),
            other => Err(ParseError::new(
                "priority",
                other,
                "low, medium, high, or critical",
            )),
        }
    }
}

impl fmt::Display for TaskStatusFilter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TaskStatusFilter::All => write!(f, "all"),
            TaskStatusFilter::Status(s) => write!(f, "{s}"),
        }
    }
}

impl FromStr for TaskStatusFilter {
    type Err = ParseError;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        match s {
            "all" => Ok(TaskStatusFilter::All),
            other => other.parse::<TaskStatus>().map(TaskStatusFilter::Status),
        }
    }
}

/// Sort order for roadmap listings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoadmapSort {
    /// Sort alphabetically by slug (default).
    Alphabetical,
    /// Sort by priority descending (Critical → High → Medium → Low → None).
    Priority,
}

impl fmt::Display for RoadmapSort {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RoadmapSort::Alphabetical => write!(f, "alphabetical"),
            RoadmapSort::Priority => write!(f, "priority"),
        }
    }
}

impl FromStr for RoadmapSort {
    type Err = ParseError;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        match s {
            "alphabetical" => Ok(RoadmapSort::Alphabetical),
            "priority" => Ok(RoadmapSort::Priority),
            other => Err(ParseError::new("sort", other, "alphabetical or priority")),
        }
    }
}

/// Frontmatter for a project directory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    /// Project slug identifier (used in directory names and references).
    pub name: String,
    /// Human-readable title.
    pub title: String,
    /// A code repository this project's `rdm:src/` links resolve against.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<Source>,
}

impl DeclaredKeys for Project {
    fn declared_keys() -> &'static [&'static str] {
        crate::frontmatter::struct_fields::<Self>()
    }
}

/// A code repository a project's `rdm:src/` links resolve against.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Source {
    /// Repository location (e.g. a clone URL or filesystem path).
    pub repo: String,
    /// Branch `rdm:src/` links resolve against when no `@<rev>` is given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_branch: Option<String>,
}

/// An operator's recorded bypass of the `reviewed` transition gate.
///
/// Stamped on a phase or task by `--override-gate "<reason>"`, which waives
/// the gate's *record* preconditions — an approved implementation plan and an
/// approving `change/` review — but never its worktree-cleanliness
/// precondition. It exists so a bypass is an audited act rather than an
/// invisible one: the reason, who did it, and when are all part of the item.
///
/// It is cleared whenever the item leaves `reviewed` (see
/// [`GateOverrideUpdate`](crate::ops::update::GateOverrideUpdate)), so a stale
/// override can never authorize a later `reviewed` write.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GateOverride {
    /// Why the gate was bypassed, verbatim as the operator typed it.
    pub reason: String,
    /// Who bypassed it, resolved the same way a review's author is.
    pub actor: String,
    /// The date the bypass was recorded.
    pub at: NaiveDate,
}

/// Frontmatter for a roadmap phase file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Phase {
    /// Phase number (1-based ordering).
    pub phase: u32,
    /// Human-readable title.
    pub title: String,
    /// Current status.
    pub status: PhaseStatus,
    /// Optional tags for categorization.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
    /// Date the phase was completed, if applicable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub completed: Option<NaiveDate>,
    /// Git commit SHA associated with phase completion, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
    /// Source-repo HEAD SHA stamped when the item entered `needs-review`.
    /// Used to scope review prompts to the branch/worktree that produced it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review_sha: Option<String>,
    /// Branch name of the checkout that produced the review, stamped when the
    /// item entered `needs-review`. Lets `review pending` scope by identity (the
    /// firing checkout's branch) rather than by SHA reachability alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review_branch: Option<String>,
    /// The commit the phase's shared roadmap worktree was at when the
    /// phase's own work began.
    ///
    /// Write-once, and set only by an explicit commit SHA passed to
    /// [`crate::ops::phase::update_phase`]'s `started_head` argument (the
    /// CLI's `phase update --start-commit <sha>`) — no status transition
    /// sets this field as a side effect. A second write against a phase that
    /// already has a recorded value is rejected with
    /// [`crate::error::Error::StartHeadAlreadyRecorded`] rather than
    /// silently overwriting or skipping it; the existing value is left
    /// untouched. In practice, the `rdm-dispatch-phase` skill records this
    /// from its already-pinned checkout head immediately before the phase's
    /// first implementer dispatch.
    /// Unlike [`Phase::review_sha`] (re-stamped on every `needs-review`
    /// transition), this field records where the phase's own work *began*,
    /// so `rdm review source` (`rdm_ext_worktrees::source`) can default a phase's
    /// review `base` to it rather than to the merge-base with the default
    /// branch — scoping the review to this phase's own commits in a shared
    /// roadmap worktree. See `docs/change-reviews.md` § "The target".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_head: Option<String>,
    /// Estimated difficulty of the phase, if assessed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub difficulty: Option<Difficulty>,
    /// Model tier that should run the phase, if assigned.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<ModelTier>,
    /// Reason the phase was parked as `blocked` (an escalation note), if any.
    ///
    /// Recorded when a phase is set to [`PhaseStatus::Blocked`] so the blocker —
    /// an ambiguous acceptance criterion, an architectural decision with no clear
    /// default, an exhausted retry budget, or a hard external dependency — is
    /// queryable and survives a later resume. Preserved across status changes
    /// until explicitly cleared, so resuming a phase never loses why it stalled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blocked_reason: Option<String>,
    /// An operator's recorded bypass of the `reviewed` transition gate, if
    /// one authorized this phase's current `reviewed` status.
    ///
    /// Skipped when absent, so every phase file written before the gate
    /// existed still loads and a never-overridden phase serializes exactly as
    /// it always did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gate_override: Option<GateOverride>,
}

impl DeclaredKeys for Phase {
    fn declared_keys() -> &'static [&'static str] {
        crate::frontmatter::struct_fields::<Self>()
    }
}

impl Phase {
    /// Build the file-stem for this phase (e.g. `phase-1-design`).
    pub fn stem(&self, slug: &str) -> String {
        phase_stem(self.phase, slug)
    }
}

/// Build a phase file-stem from a number and slug (e.g. `phase-1-design`).
pub fn phase_stem(number: u32, slug: &str) -> String {
    format!("phase-{number}-{slug}")
}

/// Frontmatter for a standalone task file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Task {
    /// Project this task belongs to.
    pub project: String,
    /// Human-readable title.
    pub title: String,
    /// Current status.
    pub status: TaskStatus,
    /// Priority level.
    pub priority: Priority,
    /// Date the task was created.
    pub created: NaiveDate,
    /// Optional tags for categorization.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
    /// Date the task was completed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub completed: Option<NaiveDate>,
    /// Git commit SHA that completed this task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
    /// Source-repo HEAD SHA stamped when the item entered `needs-review`.
    /// Used to scope review prompts to the branch/worktree that produced it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review_sha: Option<String>,
    /// Branch name of the checkout that produced the review, stamped when the
    /// item entered `needs-review`. Lets `review pending` scope by identity (the
    /// firing checkout's branch) rather than by SHA reachability alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review_branch: Option<String>,
    /// The commit the task's worktree was at when the task's own work
    /// began. Write-once, mirroring [`Phase::started_head`] exactly: set
    /// only by an explicit commit SHA passed to
    /// [`crate::ops::task::update_task`]'s `started_head` argument (the
    /// CLI's `task update --start-commit <sha>`), never by a status
    /// transition, and a second write against a task that already has a
    /// recorded value is rejected with
    /// [`crate::error::Error::StartHeadAlreadyRecorded`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_head: Option<String>,
    /// Reason the task was closed (a retire/supersede note), if any.
    ///
    /// Recorded when a task is retired — for example marked
    /// [`TaskStatus::WontFix`] via `task update --reason`, or closed as a merge
    /// source with a `superseded by task/<survivor>` pointer. Mirrors
    /// [`Phase::blocked_reason`]: it is preserved across status changes until
    /// explicitly cleared, so reopening a task never loses why it was retired.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub close_reason: Option<String>,
    /// An operator's recorded bypass of the `reviewed` transition gate, if
    /// one authorized this task's current `reviewed` status. Mirrors
    /// [`Phase::gate_override`], including the skip-when-absent serialization.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gate_override: Option<GateOverride>,
}

impl DeclaredKeys for Task {
    fn declared_keys() -> &'static [&'static str] {
        crate::frontmatter::struct_fields::<Self>()
    }
}

/// Lifecycle status of an implementation [`Plan`] document.
///
/// A plan starts `draft`. It is never set directly by a status flag: it is
/// **derived from reviews** — submitting a review on `plan/<slug>` with
/// verdict `approve` marks it `approved`, `request-changes` marks it
/// `changes-requested`, and creating a later plan whose `supersedes` names
/// it marks it `superseded`. `superseded` is terminal and is never
/// downgraded by a later verdict.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PlanStatus {
    /// Written but not yet reviewed.
    Draft,
    /// A review on this plan was submitted with verdict `approve`.
    Approved,
    /// A review on this plan was submitted with verdict `request-changes`.
    ChangesRequested,
    /// A later plan named this one in its `supersedes` field. Terminal.
    Superseded,
}

impl PlanStatus {
    /// Returns `true` for terminal states (`Superseded` only).
    ///
    /// A superseded plan is closed for good: a later review verdict never
    /// downgrades it back to `approved`/`changes-requested`. Mirrors
    /// [`TaskStatus::is_terminal`] and [`PhaseStatus::is_terminal`].
    #[must_use]
    pub fn is_terminal(&self) -> bool {
        matches!(self, PlanStatus::Superseded)
    }
}

impl fmt::Display for PlanStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PlanStatus::Draft => write!(f, "draft"),
            PlanStatus::Approved => write!(f, "approved"),
            PlanStatus::ChangesRequested => write!(f, "changes-requested"),
            PlanStatus::Superseded => write!(f, "superseded"),
        }
    }
}

impl FromStr for PlanStatus {
    type Err = ParseError;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        match s {
            "draft" => Ok(PlanStatus::Draft),
            "approved" => Ok(PlanStatus::Approved),
            "changes-requested" => Ok(PlanStatus::ChangesRequested),
            "superseded" => Ok(PlanStatus::Superseded),
            other => Err(ParseError::new(
                "plan status",
                other,
                "draft, approved, changes-requested, or superseded",
            )),
        }
    }
}

/// Serde shim serializing an [`ItemRef`] as the canonical `rdm:`-prefixed
/// URI string (`rdm:phase/auth/phase-1-design`) rather than as a tagged
/// mapping.
///
/// Deserialization routes through [`crate::link::parse`], so a plan's
/// `implements`/`supersedes` frontmatter shares exactly one grammar with
/// `rdm:` body links, narrowed to the four plan-item kinds. A bare
/// `phase/auth/phase-1-design` (no `rdm:` prefix) is also accepted, for
/// hand-edited files; serialization always emits the `rdm:` form.
pub(crate) mod plan_ref {
    use crate::item_ref::ItemRef;
    use crate::link::Link;
    use serde::{Deserialize, Deserializer, Serializer};

    /// Parses either the canonical `rdm:<kind>/…` form or a bare
    /// `<kind>/…` item reference.
    pub(crate) fn parse_ref<E: serde::de::Error>(raw: &str) -> Result<ItemRef, E> {
        let uri = if raw.starts_with("rdm:") {
            raw.to_string()
        } else {
            format!("rdm:{raw}")
        };
        let refused = |what: &str| {
            E::custom(format!(
                "'{raw}' is a {what} reference; expected an item reference like rdm:phase/<roadmap>/<stem>, rdm:task/<slug>, or rdm:plan/<slug>"
            ))
        };
        match crate::link::parse(&uri) {
            Ok(Link::Doc(doc)) => ItemRef::from_doc_ref(&doc).ok_or_else(|| refused(doc.kind())),
            Ok(Link::Code { .. } | Link::Commit { .. }) => Err(refused("source-code")),
            Err(e) => Err(E::custom(e.to_string())),
        }
    }

    /// Serializes a reference as `rdm:<kind>/…`.
    pub(crate) fn serialize<S: Serializer>(
        value: &ItemRef,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&format!("rdm:{}", value.label()))
    }

    /// Deserializes a reference from either accepted string form.
    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<ItemRef, D::Error> {
        let raw = String::deserialize(deserializer)?;
        parse_ref(&raw)
    }

    /// The `Option` flavor, for the optional `supersedes` field.
    pub(crate) mod option {
        use crate::item_ref::ItemRef;
        use serde::{Deserialize, Deserializer, Serializer};

        /// Serializes `Some(ref)` as `rdm:<kind>/…`; `None` is skipped by
        /// the field's `skip_serializing_if`.
        pub(crate) fn serialize<S: Serializer>(
            value: &Option<ItemRef>,
            serializer: S,
        ) -> Result<S::Ok, S::Error> {
            match value {
                Some(v) => serializer.serialize_str(&format!("rdm:{}", v.label())),
                None => serializer.serialize_none(),
            }
        }

        /// Deserializes an optional reference from either accepted string form.
        pub(crate) fn deserialize<'de, D: Deserializer<'de>>(
            deserializer: D,
        ) -> Result<Option<ItemRef>, D::Error> {
            let raw: Option<String> = Option::deserialize(deserializer)?;
            match raw {
                Some(raw) => super::parse_ref(&raw).map(Some),
                None => Ok(None),
            }
        }
    }
}

/// Frontmatter for an implementation-plan file.
///
/// A plan is a first-class document describing how one phase or task will
/// be implemented, so it can be reviewed with anchored comments, superseded
/// by a later attempt, and linked from the item it implements. It lives at
/// `projects/<project>/plans/<slug>.md`.
///
/// `implements` is required and names exactly one phase or task;
/// `supersedes`, when present, names the earlier plan this one replaces.
/// Both round-trip through the shared `rdm:` item-reference grammar (see
/// [`plan_ref`]). Neither is validated at parse time — a plan whose target
/// was renamed or deleted still loads, mirroring [`ReviewTarget`]'s
/// dangling-target policy. Existence is checked when a plan is *created*,
/// by the operations layer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plan {
    /// Project this plan belongs to.
    pub project: String,
    /// Plan slug identifier (matches the file stem).
    pub plan: String,
    /// Human-readable title.
    pub title: String,
    /// The phase or task this plan implements. Exactly one target.
    #[serde(with = "crate::model::plan_ref")]
    pub implements: ItemRef,
    /// The earlier plan this one replaces, if any.
    #[serde(
        default,
        with = "crate::model::plan_ref::option",
        skip_serializing_if = "Option::is_none"
    )]
    pub supersedes: Option<ItemRef>,
    /// Current status, derived from reviews rather than set directly.
    pub status: PlanStatus,
    /// Date the plan was created.
    pub created: NaiveDate,
    /// Date the plan was last modified.
    pub updated: NaiveDate,
}

impl DeclaredKeys for Plan {
    fn declared_keys() -> &'static [&'static str] {
        crate::frontmatter::struct_fields::<Self>()
    }
}

/// Frontmatter for a roadmap file.
///
/// On disk, each `phases` entry is written as an `rdm:phase/<roadmap>/<stem>`
/// link and each `dependencies` entry as an `rdm:roadmap/<slug>` link. Bare
/// stems and slugs are still read, in any mix with links. In memory both
/// lists always hold bare stems and slugs; an `rdm:` entry that does not
/// name a phase of this roadmap (or, in `dependencies`, a roadmap) is kept
/// verbatim, exactly as written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "RoadmapRepr", into = "RoadmapRepr")]
pub struct Roadmap {
    /// Project this roadmap belongs to.
    pub project: String,
    /// Roadmap slug identifier.
    pub roadmap: String,
    /// Human-readable title.
    pub title: String,
    /// Ordered list of phase file stems.
    pub phases: Vec<String>,
    /// Roadmap slugs that must complete before this one.
    pub dependencies: Option<Vec<String>>,
    /// Optional priority level for the roadmap.
    pub priority: Option<Priority>,
    /// Optional tags for categorization.
    pub tags: Option<Vec<String>>,
}

/// [`Roadmap`] as its frontmatter is spelled on disk: `phases` and
/// `dependencies` entries as written, link or bare.
#[derive(Serialize, Deserialize)]
struct RoadmapRepr {
    project: String,
    roadmap: String,
    title: String,
    phases: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    dependencies: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    priority: Option<Priority>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tags: Option<Vec<String>>,
}

/// The bare stem a `phases` entry of roadmap `roadmap` names; an entry that
/// is not a link to one of this roadmap's phases is returned unchanged.
fn phase_entry_from_disk(roadmap: &str, entry: String) -> String {
    if !entry.starts_with("rdm:") {
        return entry;
    }
    match crate::link::parse(&entry) {
        Ok(crate::link::Link::Doc(doc)) => match ItemRef::from_doc_ref(&doc) {
            Some(ItemRef::Phase { roadmap: r, stem }) if r == roadmap => stem,
            _ => entry,
        },
        _ => entry,
    }
}

/// The bare slug a `dependencies` entry names; an entry that is not a
/// roadmap link is returned unchanged.
fn dependency_entry_from_disk(entry: String) -> String {
    if !entry.starts_with("rdm:") {
        return entry;
    }
    match crate::link::parse(&entry) {
        Ok(crate::link::Link::Doc(doc)) => match ItemRef::from_doc_ref(&doc) {
            Some(ItemRef::Roadmap { roadmap }) => roadmap,
            _ => entry,
        },
        _ => entry,
    }
}

/// The on-disk spelling of an in-memory entry: `link` when reading it back
/// yields `entry` again, otherwise `entry` itself (an `rdm:` entry kept
/// verbatim, or one no link can spell).
fn entry_to_disk(entry: String, link: String, read_back: impl Fn(String) -> String) -> String {
    if entry.starts_with("rdm:") || read_back(link.clone()) != entry {
        entry
    } else {
        link
    }
}

/// The on-disk spelling of in-memory `phases` entry `entry` of roadmap
/// `roadmap`: an `rdm:phase/<roadmap>/<stem>` link when one spells it,
/// otherwise `entry` unchanged.
pub(crate) fn phase_entry_on_disk(roadmap: &str, entry: &str) -> String {
    let link = format!("rdm:phase/{roadmap}/{entry}");
    entry_to_disk(entry.to_string(), link, |l| {
        phase_entry_from_disk(roadmap, l)
    })
}

/// The on-disk spelling of in-memory `dependencies` entry `entry`: an
/// `rdm:roadmap/<slug>` link when one spells it, otherwise `entry`
/// unchanged.
pub(crate) fn dependency_entry_on_disk(entry: &str) -> String {
    let link = format!("rdm:roadmap/{entry}");
    entry_to_disk(entry.to_string(), link, dependency_entry_from_disk)
}

impl From<RoadmapRepr> for Roadmap {
    fn from(repr: RoadmapRepr) -> Self {
        let roadmap = repr.roadmap;
        let phases = repr
            .phases
            .into_iter()
            .map(|entry| phase_entry_from_disk(&roadmap, entry))
            .collect();
        let dependencies = repr
            .dependencies
            .map(|deps| deps.into_iter().map(dependency_entry_from_disk).collect());
        Roadmap {
            project: repr.project,
            roadmap,
            title: repr.title,
            phases,
            dependencies,
            priority: repr.priority,
            tags: repr.tags,
        }
    }
}

impl From<Roadmap> for RoadmapRepr {
    fn from(doc: Roadmap) -> Self {
        let roadmap = doc.roadmap;
        let phases = doc
            .phases
            .into_iter()
            .map(|entry| phase_entry_on_disk(&roadmap, &entry))
            .collect();
        let dependencies = doc.dependencies.map(|deps| {
            deps.iter()
                .map(|entry| dependency_entry_on_disk(entry))
                .collect()
        });
        RoadmapRepr {
            project: doc.project,
            roadmap,
            title: doc.title,
            phases,
            dependencies,
            priority: doc.priority,
            tags: doc.tags,
        }
    }
}

impl DeclaredKeys for Roadmap {
    fn declared_keys() -> &'static [&'static str] {
        crate::frontmatter::struct_fields::<Self>()
    }
}

/// Lifecycle state of a review.
///
/// A review starts as a `draft`, becomes `submitted` when the reviewer
/// finalizes it (stamping a [`Verdict`]), and ends as `addressed` (every
/// comment resolved) or `dismissed` (closed without being acted on).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ReviewState {
    /// The review is being written and has not been submitted.
    Draft,
    /// The review has been submitted with a verdict.
    Submitted,
    /// Every comment has been resolved and the review is closed.
    Addressed,
    /// The review was closed without being acted on.
    Dismissed,
}

impl ReviewState {
    /// Returns `true` for terminal states (`Addressed` or `Dismissed`).
    ///
    /// Terminal reviews accept no further state transitions. Mirrors
    /// [`PhaseStatus::is_terminal`] and [`TaskStatus::is_terminal`].
    #[must_use]
    pub fn is_terminal(&self) -> bool {
        matches!(self, ReviewState::Addressed | ReviewState::Dismissed)
    }
}

impl fmt::Display for ReviewState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ReviewState::Draft => write!(f, "draft"),
            ReviewState::Submitted => write!(f, "submitted"),
            ReviewState::Addressed => write!(f, "addressed"),
            ReviewState::Dismissed => write!(f, "dismissed"),
        }
    }
}

impl FromStr for ReviewState {
    type Err = ParseError;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        match s {
            "draft" => Ok(ReviewState::Draft),
            "submitted" => Ok(ReviewState::Submitted),
            "addressed" => Ok(ReviewState::Addressed),
            "dismissed" => Ok(ReviewState::Dismissed),
            other => Err(ParseError::new(
                "review state",
                other,
                "draft, submitted, addressed, or dismissed",
            )),
        }
    }
}

/// Overall verdict a reviewer attaches when submitting a review.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Verdict {
    /// The target is approved as-is.
    Approve,
    /// Changes are requested before the target can be accepted.
    RequestChanges,
    /// Neutral feedback with no approval or rejection.
    Comment,
}

impl fmt::Display for Verdict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Verdict::Approve => write!(f, "approve"),
            Verdict::RequestChanges => write!(f, "request-changes"),
            Verdict::Comment => write!(f, "comment"),
        }
    }
}

impl FromStr for Verdict {
    type Err = ParseError;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        match s {
            "approve" => Ok(Verdict::Approve),
            "request-changes" => Ok(Verdict::RequestChanges),
            "comment" => Ok(Verdict::Comment),
            other => Err(ParseError::new(
                "verdict",
                other,
                "approve, request-changes, or comment",
            )),
        }
    }
}

/// Resolution status of a single review comment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ReviewCommentStatus {
    /// The comment has not been acted on yet.
    Open,
    /// The comment has been addressed (see
    /// [`ReviewComment::applied_commit`]).
    Addressed,
    /// The comment was closed without a change.
    WontFix,
}

impl ReviewCommentStatus {
    /// Returns `true` for terminal states (`Addressed` or `WontFix`) — i.e.
    /// comments that no longer need attention. Mirrors
    /// [`PhaseStatus::is_terminal`] and [`TaskStatus::is_terminal`].
    #[must_use]
    pub fn is_terminal(&self) -> bool {
        matches!(
            self,
            ReviewCommentStatus::Addressed | ReviewCommentStatus::WontFix
        )
    }

    /// The note this status records, if any: `Addressed` records a
    /// [`StatusNote::AppliedCommit`] (`review update --applied-commit`).
    #[must_use]
    pub fn note(&self) -> Option<StatusNote> {
        match self {
            ReviewCommentStatus::Addressed => Some(StatusNote::AppliedCommit),
            ReviewCommentStatus::Open | ReviewCommentStatus::WontFix => None,
        }
    }
}

impl fmt::Display for ReviewCommentStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ReviewCommentStatus::Open => write!(f, "open"),
            ReviewCommentStatus::Addressed => write!(f, "addressed"),
            ReviewCommentStatus::WontFix => write!(f, "wont-fix"),
        }
    }
}

impl FromStr for ReviewCommentStatus {
    type Err = ParseError;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        match s {
            "open" => Ok(ReviewCommentStatus::Open),
            "addressed" => Ok(ReviewCommentStatus::Addressed),
            "wont-fix" => Ok(ReviewCommentStatus::WontFix),
            other => Err(ParseError::new(
                "review comment status",
                other,
                "open, addressed, or wont-fix",
            )),
        }
    }
}

/// The repository a review comment's applied commit was resolved in.
///
/// A fix lands wherever the thing being fixed lives, which is not always the
/// repository the review targets: a code-review finding about an acceptance
/// criterion is fixed by a plan-repo commit, and a plan-review finding is
/// often fixed by a source commit. Recording the repository lets every
/// reader tell a source commit (linkable as `rdm:src@<sha>`) from a plan-repo
/// one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CommitRepo {
    /// The project's source repository.
    Source,
    /// The plan repository.
    Plan,
}

impl fmt::Display for CommitRepo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CommitRepo::Source => write!(f, "source"),
            CommitRepo::Plan => write!(f, "plan"),
        }
    }
}

impl FromStr for CommitRepo {
    type Err = ParseError;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        match s {
            "source" => Ok(CommitRepo::Source),
            "plan" => Ok(CommitRepo::Plan),
            other => Err(ParseError::new("commit repo", other, "source or plan")),
        }
    }
}

/// What a review targets: a plan item, or a change in the project's source
/// repository.
///
/// Stored as a tagged mapping keyed on `kind` (`roadmap` | `phase` | `task`
/// | `plan` | `change`). Target existence is deliberately **not** validated
/// at parse time — a review whose target has been renamed or deleted (a
/// dangling target) still loads, so renames never corrupt the review store.
/// Existence is checked when a review is *created*, by the operations
/// layer.
///
/// A plan item is held as the typed [`ItemRef`]; [`ReviewTarget::doc_ref`]
/// gives the generic [`DocRef`](crate::kind::DocRef) for it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "TargetRepr", into = "TargetRepr")]
pub enum ReviewTarget {
    /// A roadmap, phase, task or implementation plan.
    Item(ItemRef),
    /// A set of commits in the project's **source** repository — the code
    /// change itself, rather than any plan-repo document.
    ///
    /// Persisted `head` and `base` are full, lowercase 40-character commit
    /// identities. Raw serde and `FromStr` remain structural and may contain
    /// unresolved input; they do not confer trusted persisted identity.
    /// Creation resolves user revisions through the source adapter, and
    /// core loading/writing validates identity syntax without source access.
    /// `base` is the other end of the
    /// reviewed range — normally the merge-base with the project's default
    /// branch — and is recorded as provenance only: it is **not** part of
    /// the target's identity (see [`ReviewTarget::same_item`]) and does not
    /// appear in the `change/<head>` reference grammar.
    Change {
        /// Full 40-character commit SHA of the reviewed tip.
        head: String,
        /// The base the change is diffed against, when known.
        base: Option<String>,
    },
}

/// [`ReviewTarget`] as it is stored: one flat tagged mapping per kind.
#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
enum TargetRepr {
    Roadmap {
        roadmap: String,
    },
    Phase {
        roadmap: String,
        stem: String,
    },
    Task {
        slug: String,
    },
    Plan {
        slug: String,
    },
    Change {
        head: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        base: Option<String>,
    },
}

impl From<TargetRepr> for ReviewTarget {
    fn from(repr: TargetRepr) -> Self {
        match repr {
            TargetRepr::Roadmap { roadmap } => ItemRef::Roadmap { roadmap }.into(),
            TargetRepr::Phase { roadmap, stem } => ItemRef::Phase { roadmap, stem }.into(),
            TargetRepr::Task { slug } => ItemRef::Task { slug }.into(),
            TargetRepr::Plan { slug } => ItemRef::Plan { slug }.into(),
            TargetRepr::Change { head, base } => ReviewTarget::Change { head, base },
        }
    }
}

impl From<ReviewTarget> for TargetRepr {
    fn from(target: ReviewTarget) -> Self {
        match target {
            ReviewTarget::Item(ItemRef::Roadmap { roadmap }) => TargetRepr::Roadmap { roadmap },
            ReviewTarget::Item(ItemRef::Phase { roadmap, stem }) => {
                TargetRepr::Phase { roadmap, stem }
            }
            ReviewTarget::Item(ItemRef::Task { slug }) => TargetRepr::Task { slug },
            ReviewTarget::Item(ItemRef::Plan { slug }) => TargetRepr::Plan { slug },
            ReviewTarget::Change { head, base } => TargetRepr::Change { head, base },
        }
    }
}

impl From<ItemRef> for ReviewTarget {
    fn from(item: ItemRef) -> Self {
        ReviewTarget::Item(item)
    }
}

/// Returns `true` when `s` is exactly 40 lowercase ASCII hexadecimal
/// characters — the shape of a fully-resolved git commit SHA as rdm
/// persists it.
///
/// This is a pure shape check with no repository access: it does not prove
/// the SHA names an existing commit, only that it has the right form to be
/// one.
#[must_use]
pub fn is_full_commit_sha(s: &str) -> bool {
    s.len() == 40
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

impl ReviewTarget {
    /// Validates the syntax of resolved identities before persistence or source use.
    ///
    /// Change head and each present base must be exactly 40 lowercase ASCII
    /// hexadecimal characters. Missing base and non-change targets are accepted.
    /// This does not prove object existence or commit type; source adapters
    /// verify those when queried. Raw deserialization and reference parsing
    /// deliberately do not perform this validation.
    ///
    /// # Errors
    ///
    /// Returns [`crate::error::Error::InvalidStoredChangeRevision`] naming "head" or "base".
    pub fn validate_stored_identity(&self) -> crate::error::Result<()> {
        if let Self::Change { head, base } = self {
            Self::validate_change_identity(head, base.as_deref())?;
        }
        Ok(())
    }

    /// Validates resolved change identity syntax without repository access.
    ///
    /// # Errors
    ///
    /// Returns [`crate::error::Error::InvalidStoredChangeRevision`] if head or a present
    /// base is not exactly 40 lowercase ASCII hexadecimal characters.
    pub fn validate_change_identity(head: &str, base: Option<&str>) -> crate::error::Result<()> {
        for (field, value) in std::iter::once(("head", head)).chain(base.map(|b| ("base", b))) {
            if !is_full_commit_sha(value) {
                return Err(crate::error::Error::InvalidStoredChangeRevision {
                    field,
                    value: value.to_string(),
                });
            }
        }
        Ok(())
    }

    /// The repository this target's kind implies a commit about it lives in:
    /// [`CommitRepo::Source`] for a `change/` review, [`CommitRepo::Plan`]
    /// for every other kind.
    ///
    /// This is the single statement of that rule. It decides which
    /// repository an applied commit is looked for in first, and which one a
    /// comment recorded without [`ReviewComment::applied_commit_repo`] is
    /// read as naming.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_core::item_ref::ItemRef;
    /// use rdm_core::model::{CommitRepo, ReviewTarget};
    ///
    /// let task: ReviewTarget = ItemRef::Task { slug: "fix-login".into() }.into();
    /// assert_eq!(task.implied_commit_repo(), CommitRepo::Plan);
    /// ```
    #[must_use]
    pub fn implied_commit_repo(&self) -> CommitRepo {
        match self {
            ReviewTarget::Change { .. } => CommitRepo::Source,
            ReviewTarget::Item(_) => CommitRepo::Plan,
        }
    }

    /// Renders the target in the CLI's `<kind>/<id>` reference syntax:
    /// `roadmap/<slug>`, `phase/<roadmap-slug>/<stem>`, `task/<slug>`,
    /// `plan/<slug>`, or `change/<head>`.
    ///
    /// The `change` form is deliberately head-only: `base` is provenance,
    /// not identity, so it is never rendered even when `self` carries one.
    ///
    /// This is the same syntax `rdm review start --on` and `rdm review list
    /// --on` accept, so labels round-trip as command arguments.
    #[must_use]
    pub fn label(&self) -> String {
        match self {
            ReviewTarget::Item(item) => item.label(),
            // Deliberately head-only: `base` is provenance, not identity.
            ReviewTarget::Change { head, .. } => format!("change/{head}"),
        }
    }

    /// Renders a roadmap, phase, or task target in the item-reference
    /// grammar: a bare `<roadmap>`, `<roadmap>/<stem>`, or `task/<slug>`.
    ///
    /// This is the grammar `rdm worktree` accepts and the `ref` field of
    /// item JSON, as distinct from [`Self::label`]'s
    /// kind-prefixed review grammar. Plans and changes are not items and
    /// return `None`.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_core::item_ref::ItemRef;
    /// use rdm_core::model::ReviewTarget;
    ///
    /// let phase = ReviewTarget::Item(ItemRef::Phase {
    ///     roadmap: "alpha".into(),
    ///     stem: "phase-1-setup".into(),
    /// });
    /// assert_eq!(phase.item_ref().as_deref(), Some("alpha/phase-1-setup"));
    /// assert_eq!(phase.label(), "phase/alpha/phase-1-setup");
    /// ```
    #[must_use]
    pub fn item_ref(&self) -> Option<String> {
        match self {
            ReviewTarget::Item(item) => item.item_ref(),
            ReviewTarget::Change { .. } => None,
        }
    }

    /// Whether `self` and `other` name the same reviewable item.
    ///
    /// Structural equality for every kind except
    /// [`ReviewTarget::Change`], where only `head` is compared: a target
    /// parsed from the `change/<head>` reference grammar carries no `base`,
    /// while the stored target normally does, so derived [`PartialEq`]
    /// would make `rdm review list --on change/<sha>` match nothing.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_core::model::ReviewTarget;
    ///
    /// let stored = ReviewTarget::Change {
    ///     head: "a".repeat(40),
    ///     base: Some("b".repeat(40)),
    /// };
    /// let typed: ReviewTarget = format!("change/{}", "a".repeat(40)).parse().unwrap();
    /// assert!(stored.same_item(&typed));
    /// assert_ne!(stored, typed);
    /// ```
    #[must_use]
    pub fn same_item(&self, other: &ReviewTarget) -> bool {
        match (self, other) {
            (ReviewTarget::Change { head: a, .. }, ReviewTarget::Change { head: b, .. }) => a == b,
            (a, b) => a == b,
        }
    }

    /// Returns the target's kind discriminant, for kind-only filtering (see
    /// `rdm_ext_reviews::ops::ReviewFilter`).
    #[must_use]
    pub fn kind(&self) -> ReviewTargetKind {
        match self {
            ReviewTarget::Item(item) => item.kind(),
            ReviewTarget::Change { .. } => ReviewTargetKind::Change,
        }
    }

    /// The plan item the target names, or `None` for a change.
    #[must_use]
    pub fn item(&self) -> Option<&ItemRef> {
        match self {
            ReviewTarget::Item(item) => Some(item),
            ReviewTarget::Change { .. } => None,
        }
    }

    /// The generic reference to the plan item the target names, or `None`
    /// for a change.
    #[must_use]
    pub fn doc_ref(&self) -> Option<crate::kind::DocRef> {
        self.item().map(ItemRef::doc_ref)
    }

    /// The plan item the target names, for a caller that needs a plan-repo
    /// document.
    ///
    /// # Errors
    ///
    /// Returns [`crate::error::Error::ChangeTargetHasNoDocument`] for a
    /// change: it names source-repository commits, not a document in the
    /// plan repo.
    pub fn document(&self) -> crate::error::Result<&ItemRef> {
        self.item()
            .ok_or_else(|| crate::error::Error::ChangeTargetHasNoDocument(self.label()))
    }
}

impl FromStr for ReviewTarget {
    type Err = ParseError;

    /// Parses the shared item-reference syntax: `roadmap/<slug>`,
    /// `phase/<roadmap-slug>/<stem-or-number>`, `task/<slug>`,
    /// `plan/<slug>`, or `change/<sha>`.
    ///
    /// This is purely syntactic — it does not touch the store, so a
    /// numeric phase identifier (`phase/x/2`) is kept verbatim in `stem`,
    /// unresolved against any real phase. Resolving that against store
    /// content (via
    /// [`resolve_phase_stem`](crate::ops::phase::resolve_phase_stem)) is
    /// the caller's job.
    ///
    /// # Errors
    ///
    /// Returns [`ParseError`] when `s` matches none of the accepted forms.
    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        let invalid = || {
            ParseError::new(
                "item reference",
                s,
                "roadmap/<slug>, phase/<roadmap-slug>/<stem-or-number>, task/<slug>, plan/<slug>, or change/<sha>",
            )
        };
        let (kind, rest) = s.split_once('/').ok_or_else(invalid)?;
        if kind == crate::builtin_kinds::CHANGE {
            // Purely syntactic, like a numeric phase stem: `<rev>` is kept
            // verbatim and the resulting target carries no `base`. The CLI
            // rev-parses the revision against the source repo and fills the
            // merge-base in before anything is stored.
            if rest.is_empty() || rest.contains('/') {
                return Err(invalid());
            }
            return Ok(ReviewTarget::Change {
                head: rest.to_string(),
                base: None,
            });
        }
        crate::builtin_kinds::builtin()
            .doc_ref(kind, rest)
            .and_then(|doc| ItemRef::from_doc_ref(&doc))
            .map(ReviewTarget::Item)
            .ok_or_else(invalid)
    }
}

impl fmt::Display for ReviewTarget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.label())
    }
}

/// The kind discriminant of a [`ReviewTarget`], without its identifying
/// fields — what a caller filters on when it cares about "reviews of tasks"
/// rather than one specific task.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReviewTargetKind {
    /// A whole roadmap.
    Roadmap,
    /// A single phase within a roadmap.
    Phase,
    /// A standalone task.
    Task,
    /// An implementation plan.
    Plan,
    /// A set of commits in the project's source repository.
    Change,
}

impl fmt::Display for ReviewTargetKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ReviewTargetKind::Roadmap => write!(f, "roadmap"),
            ReviewTargetKind::Phase => write!(f, "phase"),
            ReviewTargetKind::Task => write!(f, "task"),
            ReviewTargetKind::Plan => write!(f, "plan"),
            ReviewTargetKind::Change => write!(f, "change"),
        }
    }
}

impl FromStr for ReviewTargetKind {
    type Err = ParseError;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        match s {
            "roadmap" => Ok(ReviewTargetKind::Roadmap),
            "phase" => Ok(ReviewTargetKind::Phase),
            "task" => Ok(ReviewTargetKind::Task),
            "plan" => Ok(ReviewTargetKind::Plan),
            "change" => Ok(ReviewTargetKind::Change),
            other => Err(ParseError::new(
                "review target kind",
                other,
                "roadmap, phase, task, plan, or change",
            )),
        }
    }
}

/// Kind of document a [`CommentDoc`] points at.
///
/// Only `phase` is meaningful today: a roadmap review may scope a comment
/// to one of the roadmap's phases. Modeled as an enum so future kinds are
/// non-breaking additions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CommentDocKind {
    /// A roadmap phase.
    Phase,
}

/// Document scope for a comment within a multi-document review.
///
/// A roadmap review may point an individual comment at one of the
/// roadmap's phases rather than at the roadmap body itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommentDoc {
    /// The kind of document the comment points at.
    pub kind: CommentDocKind,
    /// File stem of the document (e.g. `phase-1-design`).
    pub stem: String,
}

/// Location a review comment is anchored to within the target's body.
///
/// Serialized as a tagged union keyed on `anchor_type`: `text-quote` for a
/// quoted span of a plan-repo document body, `line-range` for a range of
/// that body's lines, `file-quote` for a file in the project's source
/// repository (a `change/<sha>` review). Any other `anchor_type` written by a newer rdm
/// round-trips as [`Anchor::Unknown`] with every field and value, so an older binary never
/// corrupts reviews it does not fully understand; so does a `line-range`
/// mapping whose fields are missing or malformed. Future variants
/// (`heading-path`, `ast-node`) are non-breaking structural additions.
#[derive(Debug, Clone, PartialEq)]
pub enum Anchor {
    /// A quoted span of the target's body, disambiguated by surrounding
    /// context (the [W3C text-quote selector](https://www.w3.org/TR/annotation-model/#text-quote-selector)
    /// approach).
    TextQuote {
        /// The exact quoted text the comment refers to.
        quote: String,
        /// Up to ~32 characters immediately before the quote, to
        /// disambiguate duplicate occurrences.
        prefix: String,
        /// Up to ~32 characters immediately after the quote.
        suffix: String,
    },
    /// A range of 1-based lines of a plan-repo document's body (frontmatter
    /// excluded) as it existed at the review's `created_commit`, for any
    /// review target except [`ReviewTarget::Change`].
    ///
    /// Serialized as `anchor_type: line-range`.
    ///
    /// Line numbering is exactly [`crate::display::body_lines`]'s, the same
    /// numbering `show --numbered` prints. `snippet` is the text of lines
    /// `start_line..=end_line` (interior newlines kept, the final line
    /// terminator dropped), captured by rdm at write time — a caller never
    /// supplies it. The range is never remapped through later edits: it
    /// resolves only where the same-numbered lines still equal `snippet`
    /// (see `rdm_ext_reviews::anchor::resolve`).
    ///
    /// Well-formed means all three fields are present and typed,
    /// `start_line >= 1` and `end_line >= start_line`; any other
    /// `line-range` mapping loads as [`Anchor::Unknown`] and keeps every
    /// field and value.
    LineRange {
        /// 1-based first line of the range.
        start_line: u32,
        /// 1-based last line of the range (inclusive).
        end_line: u32,
        /// The text of the range at `created_commit`.
        snippet: String,
    },
    /// A quoted span of a **source-repository** file, for a review whose
    /// target is a [`ReviewTarget::Change`].
    ///
    /// Serialized as `anchor_type: file-quote`.
    ///
    /// Deliberately carries **no** `prefix`/`suffix` context, unlike
    /// [`Anchor::TextQuote`]: a review file lives in the plan repo, and the
    /// invariant that it embeds no source-repository content beyond the
    /// quote the reviewer chose is only literally true if nothing else from
    /// the file is copied in. Duplicate occurrences are therefore
    /// disambiguated with `occurrence` (1-based, exactly the vocabulary
    /// `rdm_ext_reviews::anchor::derive_text_quote` already uses) plus the recorded
    /// `start_line`/`end_line`, rather than with surrounding text.
    ///
    /// The line range is the range the quote occupied in `path` at the
    /// review target's `head`, recorded so
    /// `rdm_ext_reviews::change::permalink_for` can emit an
    /// `rdm:src/<path>@<head>#L<start>-L<end>` permalink with no source
    /// checkout present.
    FileQuote {
        /// Repo-relative path of the file within the source repository.
        path: String,
        /// The exact quoted text the comment refers to.
        quote: String,
        /// 1-based occurrence of `quote` within the file at `head`.
        occurrence: u32,
        /// 1-based first line the quote spans at `head`.
        start_line: u32,
        /// 1-based last line the quote spans at `head` (inclusive).
        end_line: u32,
    },
    /// An anchor whose `anchor_type` this build does not recognize.
    ///
    /// The whole original mapping (including the `anchor_type` key) is kept
    /// in `raw` and re-emitted on serialization, so every field and value
    /// survives re-writing the review file. Key order is not preserved:
    /// the keys are written back sorted.
    Unknown {
        /// The unrecognized `anchor_type` discriminator.
        anchor_type: String,
        /// The complete original mapping: every field with its value.
        raw: serde_json::Value,
    },
}

impl Serialize for Anchor {
    fn serialize<S>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        match self {
            Anchor::TextQuote {
                quote,
                prefix,
                suffix,
            } => {
                #[derive(Serialize)]
                struct TextQuoteFields<'a> {
                    anchor_type: &'static str,
                    quote: &'a str,
                    prefix: &'a str,
                    suffix: &'a str,
                }
                TextQuoteFields {
                    anchor_type: "text-quote",
                    quote,
                    prefix,
                    suffix,
                }
                .serialize(serializer)
            }
            Anchor::LineRange {
                start_line,
                end_line,
                snippet,
            } => {
                #[derive(Serialize)]
                struct LineRangeFields<'a> {
                    anchor_type: &'static str,
                    start_line: u32,
                    end_line: u32,
                    snippet: &'a str,
                }
                LineRangeFields {
                    anchor_type: "line-range",
                    start_line: *start_line,
                    end_line: *end_line,
                    snippet,
                }
                .serialize(serializer)
            }
            Anchor::FileQuote {
                path,
                quote,
                occurrence,
                start_line,
                end_line,
            } => {
                #[derive(Serialize)]
                struct FileQuoteFields<'a> {
                    anchor_type: &'static str,
                    path: &'a str,
                    quote: &'a str,
                    occurrence: u32,
                    start_line: u32,
                    end_line: u32,
                }
                FileQuoteFields {
                    anchor_type: "file-quote",
                    path,
                    quote,
                    occurrence: *occurrence,
                    start_line: *start_line,
                    end_line: *end_line,
                }
                .serialize(serializer)
            }
            // Re-emit the original mapping (it already carries its own
            // `anchor_type` key).
            Anchor::Unknown { raw, .. } => raw.serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for Anchor {
    fn deserialize<D>(deserializer: D) -> std::result::Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        use serde::de::Error as _;

        // Buffer the whole mapping first so an unrecognized variant keeps
        // every field and value.
        let value = serde_json::Value::deserialize(deserializer)?;
        let anchor_type = match value.get("anchor_type") {
            None => return Err(D::Error::missing_field("anchor_type")),
            Some(v) => v
                .as_str()
                .ok_or_else(|| D::Error::custom("anchor_type must be a string"))?
                .to_string(),
        };
        match anchor_type.as_str() {
            "text-quote" => {
                #[derive(Deserialize)]
                struct TextQuoteFields {
                    quote: String,
                    prefix: String,
                    suffix: String,
                }
                let fields: TextQuoteFields =
                    serde_json::from_value(value).map_err(D::Error::custom)?;
                Ok(Anchor::TextQuote {
                    quote: fields.quote,
                    prefix: fields.prefix,
                    suffix: fields.suffix,
                })
            }
            "line-range" => {
                // Unlike `text-quote`, a malformed `line-range` mapping is
                // preserved as `Unknown` rather than rejected, so a review
                // written with a different line-range shape loses no field.
                #[derive(Deserialize)]
                struct LineRangeFields {
                    start_line: u32,
                    end_line: u32,
                    snippet: String,
                }
                match serde_json::from_value::<LineRangeFields>(value.clone()) {
                    Ok(f) if f.start_line >= 1 && f.end_line >= f.start_line => {
                        Ok(Anchor::LineRange {
                            start_line: f.start_line,
                            end_line: f.end_line,
                            snippet: f.snippet,
                        })
                    }
                    _ => Ok(Anchor::Unknown {
                        anchor_type,
                        raw: value,
                    }),
                }
            }
            "file-quote" => {
                #[derive(Deserialize)]
                struct FileQuoteFields {
                    path: String,
                    quote: String,
                    occurrence: u32,
                    start_line: u32,
                    end_line: u32,
                }
                let fields: FileQuoteFields =
                    serde_json::from_value(value).map_err(D::Error::custom)?;
                Ok(Anchor::FileQuote {
                    path: fields.path,
                    quote: fields.quote,
                    occurrence: fields.occurrence,
                    start_line: fields.start_line,
                    end_line: fields.end_line,
                })
            }
            _ => Ok(Anchor::Unknown {
                anchor_type,
                raw: value,
            }),
        }
    }
}

/// Why a review comment carries no [`Anchor`] — or that it deliberately
/// never asked for one.
///
/// This is the single source of truth for the anchor-state vocabulary: the
/// review file's `anchor_state` key, `rdm review comment --anchor-state`, the
/// REST add-comment endpoint and the persist ladder in
/// `.claude/workflows/lib/review.mjs` all speak exactly these strings.
///
/// [`Self::WholeDocument`] is the one non-degraded value — a comment written
/// without a quote on purpose. Every other known value is a reason an
/// anchor that *was* wanted could not be kept: the run-time refusals core
/// reports when it derives an anchor (see
/// `rdm_ext_reviews::ops::anchor_refusal_reason`) plus the build-time drops a
/// writer decides before asking (`path-missing`, `outside-hunk`,
/// `start-fallback`).
///
/// Serialized as a flat kebab-case string. A value written by a newer rdm
/// loads as [`Self::Unknown`] and re-serializes verbatim, as
/// [`Anchor::Unknown`] keeps its mapping, so an older binary never corrupts
/// a newer review.
/// [`FromStr`] deliberately rejects anything outside [`Self::KNOWN`], so
/// [`Self::Unknown`] is reachable only by deserialization.
///
/// The absence of a stored state is **not** a variant: on an anchorless
/// comment it means "not recorded" (every review written before the field
/// existed), and it is never read as [`Self::WholeDocument`].
///
/// # Examples
///
/// ```
/// use rdm_core::model::AnchorState;
///
/// let state: AnchorState = "outside-hunk".parse().unwrap();
/// assert_eq!(state, AnchorState::OutsideHunk);
/// assert!(state.is_degradation());
/// assert!(!AnchorState::WholeDocument.is_degradation());
/// assert!("not-recorded".parse::<AnchorState>().is_err());
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum AnchorState {
    /// Written without a quote on purpose: the comment is about the whole
    /// document (or, with an intended path, the whole file).
    WholeDocument,
    /// The quote was not found in the document or file.
    QuoteNotFound,
    /// The quote occurs more than once and no occurrence was chosen.
    Ambiguous,
    /// The requested occurrence exceeds the number of matches.
    OccurrenceOutOfRange,
    /// The quote lies outside every hunk the reviewed change touches (or the
    /// writer had no hunk to anchor into).
    OutsideHunk,
    /// The path does not exist at the reviewed head, is not repo-relative, or
    /// the writer had no usable path at all.
    PathMissing,
    /// The path names a directory or a submodule, not a file.
    PathNotAFile,
    /// The path contains a character the `rdm:src/` permalink grammar
    /// reserves (`@` or `#`).
    PathNotLinkable,
    /// The source repository does not contain the reviewed head.
    HeadNotInSource,
    /// The writer fell back to the start of the finding's span.
    StartFallback,
    /// The requested line range runs past the end of the document at the
    /// review's `created_commit`.
    LineOutOfRange,
    /// A value this build does not recognize, preserved verbatim.
    Unknown(String),
}

impl AnchorState {
    /// Every value this build recognizes, in documentation order.
    ///
    /// [`FromStr`]'s error lists exactly these, so the accepted-values text
    /// can never drift from the enum.
    pub const KNOWN: &'static [AnchorState] = &[
        AnchorState::WholeDocument,
        AnchorState::QuoteNotFound,
        AnchorState::Ambiguous,
        AnchorState::OccurrenceOutOfRange,
        AnchorState::OutsideHunk,
        AnchorState::PathMissing,
        AnchorState::PathNotAFile,
        AnchorState::PathNotLinkable,
        AnchorState::HeadNotInSource,
        AnchorState::StartFallback,
        AnchorState::LineOutOfRange,
    ];

    /// The serialized form: kebab-case for a known value, verbatim for
    /// [`Self::Unknown`].
    #[must_use]
    pub fn as_str(&self) -> &str {
        match self {
            AnchorState::WholeDocument => "whole-document",
            AnchorState::QuoteNotFound => "quote-not-found",
            AnchorState::Ambiguous => "ambiguous",
            AnchorState::OccurrenceOutOfRange => "occurrence-out-of-range",
            AnchorState::OutsideHunk => "outside-hunk",
            AnchorState::PathMissing => "path-missing",
            AnchorState::PathNotAFile => "path-not-a-file",
            AnchorState::PathNotLinkable => "path-not-linkable",
            AnchorState::HeadNotInSource => "head-not-in-source",
            AnchorState::StartFallback => "start-fallback",
            AnchorState::LineOutOfRange => "line-out-of-range",
            AnchorState::Unknown(raw) => raw,
        }
    }

    /// Whether this state records a lost anchor — every value except
    /// [`Self::WholeDocument`], including an [`Self::Unknown`] one.
    #[must_use]
    pub fn is_degradation(&self) -> bool {
        !matches!(self, AnchorState::WholeDocument)
    }

    /// The known variant spelled `s`, if any.
    fn known(s: &str) -> Option<AnchorState> {
        Self::KNOWN.iter().find(|k| k.as_str() == s).cloned()
    }
}

impl fmt::Display for AnchorState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for AnchorState {
    type Err = ParseError;

    /// Parses a known anchor state.
    ///
    /// # Errors
    ///
    /// Returns [`ParseError`] listing every [`AnchorState::KNOWN`] value when
    /// `s` is not one of them — including the reserved `not-recorded`
    /// reading of an absent state.
    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        Self::known(s).ok_or_else(|| {
            let names: Vec<&str> = Self::KNOWN.iter().map(AnchorState::as_str).collect();
            let expected = match names.split_last() {
                Some((last, rest)) if !rest.is_empty() => {
                    format!("{}, or {last}", rest.join(", "))
                }
                _ => names.join(", "),
            };
            ParseError::new("anchor state", s, expected)
        })
    }
}

impl Serialize for AnchorState {
    fn serialize<S>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for AnchorState {
    fn deserialize<D>(deserializer: D) -> std::result::Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let raw = String::deserialize(deserializer)?;
        Ok(Self::known(&raw).unwrap_or(AnchorState::Unknown(raw)))
    }
}

/// A single inline comment within a [`Review`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReviewComment {
    /// Ordinal identifier, unique within the review.
    pub id: u32,
    /// Optional document scope: a roadmap review may point this comment at
    /// one of the roadmap's phases. `None` targets the review's own target
    /// document.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doc: Option<CommentDoc>,
    /// Resolution status of the comment.
    pub status: ReviewCommentStatus,
    /// Commit SHA recorded when `status` moved to
    /// [`ReviewCommentStatus::Addressed`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub applied_commit: Option<String>,
    /// The repository [`Self::applied_commit`] was resolved in.
    ///
    /// `None` means "not recorded" — a comment with no applied commit, or a
    /// record written before this field existed. Read it through
    /// [`Self::effective_applied_commit_repo`], which supplies the repository
    /// the review's target kind implies for such a record.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub applied_commit_repo: Option<CommitRepo>,
    /// Where in the target body the comment points. `None` means the
    /// comment has no anchor; [`Self::anchor_state`] says whether that was
    /// deliberate or why the anchor was lost.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<Anchor>,
    /// Why an anchorless comment has no anchor:
    /// [`AnchorState::WholeDocument`] when it was written without a quote on
    /// purpose, otherwise the reason the wanted anchor was lost.
    ///
    /// Always `None` on an anchored comment — the anchor itself is
    /// authoritative. `None` on an anchorless comment means "not recorded"
    /// (a review written before this field existed) and is never read as
    /// whole-document.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor_state: Option<AnchorState>,
    /// The normalized repo-relative source path an anchorless `change/`
    /// review comment was about, when it named one. `None` on an anchored
    /// comment and on every other review kind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub intended_path: Option<String>,
    /// The plan-repo document an anchorless `change/` review comment is
    /// about — the reviewed item's own document or its implementation plan,
    /// for a finding about that document rather than a source file. Stored
    /// as an `rdm:<kind>/<id>` reference. `None` on an anchored comment and
    /// on every other review kind.
    #[serde(
        default,
        with = "crate::model::plan_ref::option",
        skip_serializing_if = "Option::is_none"
    )]
    pub document: Option<ItemRef>,
    /// The comment text (Markdown).
    pub body: String,
    /// Agent note set when the comment is addressed or needs clarification.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply: Option<String>,
}

impl ReviewComment {
    /// The repository this comment's applied commit lives in, or `None` when
    /// the comment has no applied commit.
    ///
    /// A recorded [`Self::applied_commit_repo`] is returned as is. A record
    /// without one (written before the field existed) reads as the repository
    /// the review's target kind implies
    /// ([`ReviewTarget::implied_commit_repo`]).
    #[must_use]
    pub fn effective_applied_commit_repo(&self, target: &ReviewTarget) -> Option<CommitRepo> {
        self.applied_commit.as_ref()?;
        Some(
            self.applied_commit_repo
                .unwrap_or_else(|| target.implied_commit_repo()),
        )
    }
}

/// Frontmatter for a review file (`reviews/<id>.md`).
///
/// The file body below the frontmatter is the overall review summary; all
/// metadata — including the full comment list — lives in the frontmatter.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Review {
    /// Timestamp-based identifier, unique within the project (e.g.
    /// `2026-07-01-1430-a1b2`); also the file stem.
    pub id: String,
    /// Who authored the review — a free-form string (email, agent name,
    /// etc.).
    pub author: String,
    /// The plan item under review.
    pub target: ReviewTarget,
    /// Lifecycle state of the review.
    pub state: ReviewState,
    /// Verdict stamped on submit; absent while the review is a draft.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verdict: Option<Verdict>,
    /// When the review was started.
    pub created: DateTime<Utc>,
    /// When the review was submitted; absent on drafts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub submitted: Option<DateTime<Utc>>,
    /// Plan-repo HEAD when the review started — the version of the target
    /// the reviewer saw. Optional so files from older formats still load.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_commit: Option<String>,
    /// The implementation plan this review's change implements, as a
    /// `rdm:plan/<slug>` reference.
    ///
    /// Only meaningful on a [`ReviewTarget::Change`] review — it is what
    /// links the reviewed code back to the plan it was written against, and
    /// what `rdm plan show` and `rdm backlinks` traverse. Absent on every
    /// other kind (and on change reviews started before the link existed),
    /// so every pre-existing review file still loads.
    #[serde(
        default,
        with = "crate::model::plan_ref::option",
        skip_serializing_if = "Option::is_none"
    )]
    pub implements: Option<ItemRef>,
    /// Source-repository branch the reviewed change was on when the review
    /// started, when the checkout had one (`None` on a detached HEAD, or on
    /// any non-`change` review).
    ///
    /// Used only to pick the "tip" drift is measured against: a later
    /// commit on this branch is what turns a resolved anchor into a drifted
    /// one. A deleted or renamed branch degrades to the repo's current HEAD.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub change_branch: Option<String>,
    /// Id of the change review this one follows, making this review a
    /// **follow-up**.
    ///
    /// Only meaningful on a [`ReviewTarget::Change`] review. A follow-up
    /// covers the commits from the followed review's head to its own head
    /// (`followed.head..head`), and its `target.base` is the followed
    /// review's head. Written only at creation
    /// (`rdm_ext_reviews::ops::create_review`) and never changed afterwards.
    /// Absent on a review that follows nothing, so every pre-existing review
    /// file still loads and re-serializes unchanged.
    ///
    /// The `reviewed` gate accepts an approving follow-up only through its
    /// chain — see `rdm_ext_gates::check_reviewed_gate`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follows: Option<String>,
    /// The inline comments attached to this review.
    pub comments: Vec<ReviewComment>,
}

impl DeclaredKeys for Review {
    fn declared_keys() -> &'static [&'static str] {
        crate::frontmatter::struct_fields::<Self>()
    }
}

impl Review {
    /// The number of comments whose anchor was lost: comments with no anchor
    /// whose stored [`ReviewComment::anchor_state`] is a degradation
    /// ([`AnchorState::is_degradation`], so a value this build does not
    /// recognize counts).
    ///
    /// An anchored comment, a deliberate [`AnchorState::WholeDocument`]
    /// comment and an anchorless comment with no recorded state (a review
    /// written before the field existed) do not count.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_core::document::Document;
    /// use rdm_core::model::Review;
    ///
    /// let review = Document::<Review>::parse(
    ///     "---
    /// id: r1
    /// author: a
    /// target:
    ///   kind: task
    ///   slug: t
    /// state: draft
    /// created: 2026-07-01T00:00:00Z
    /// comments:
    /// - id: 1
    ///   status: open
    ///   anchor_state: quote-not-found
    ///   body: lost its anchor
    /// - id: 2
    ///   status: open
    ///   anchor_state: whole-document
    ///   body: whole-document on purpose
    /// ---
    /// ",
    /// )
    /// .unwrap()
    /// .frontmatter;
    /// assert_eq!(review.degraded_anchor_count(), 1);
    /// ```
    #[must_use]
    pub fn degraded_anchor_count(&self) -> usize {
        self.comments
            .iter()
            .filter(|c| {
                c.anchor.is_none()
                    && c.anchor_state
                        .as_ref()
                        .is_some_and(AnchorState::is_degradation)
            })
            .count()
    }

    /// Counts this review's open comments: those whose status is not
    /// terminal ([`ReviewCommentStatus::is_terminal`]), i.e. neither
    /// `addressed` nor `wont-fix`.
    ///
    /// This is the single definition of "open" shared by the
    /// `open_comments` list filter
    /// (`rdm_ext_reviews::ops::ReviewFilter`), the check that
    /// refuses to close a review as `addressed`, and the open-review counts,
    /// so they cannot disagree.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_core::document::Document;
    /// use rdm_core::model::Review;
    ///
    /// let review = Document::<Review>::parse(
    ///     "---
    /// id: r1
    /// author: a
    /// target:
    ///   kind: task
    ///   slug: t
    /// state: submitted
    /// created: 2026-07-01T00:00:00Z
    /// comments:
    /// - id: 1
    ///   status: open
    ///   body: still open
    /// - id: 2
    ///   status: wont-fix
    ///   body: declined
    /// ---
    /// ",
    /// )
    /// .unwrap()
    /// .frontmatter;
    /// assert_eq!(review.open_comment_count(), 1);
    /// ```
    #[must_use]
    pub fn open_comment_count(&self) -> usize {
        self.comments
            .iter()
            .filter(|c| !c.status.is_terminal())
            .count()
    }
}

/// One source-repository commit a review references structurally — a
/// `change/<sha>` review target's `head` or `base`, or, on a review of any
/// kind, a comment's `applied_commit` that lives in the source repository —
/// as found by [`Review::commit_refs`].
///
/// The stored value is kept verbatim: the on-disk review format does not
/// change, and the `rdm:src@<sha>` commit link is derived from it on read
/// (see [`ReviewCommitRef::link`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewCommitRef {
    /// The ordinal id of the comment carrying the reference, or `None` for
    /// the target's `head`/`base`.
    pub comment: Option<u32>,
    /// The frontmatter field the value lives in: `"head"`, `"base"`, or
    /// `"applied_commit"`.
    pub field: &'static str,
    /// The stored value, verbatim.
    pub rev: String,
}

impl ReviewCommitRef {
    /// The `rdm:src@<rev>` commit link this reference derives —
    /// [`Link::Commit`](crate::link::Link::Commit) over [`Self::rev`].
    #[must_use]
    pub fn link(&self) -> crate::link::Link {
        crate::link::Link::Commit {
            rev: self.rev.clone(),
        }
    }
}

impl Review {
    /// Every source-repository commit this review references structurally,
    /// in a fixed order: a `change/<sha>` target's `head`, then its `base`
    /// when present, then each comment's source-repository `applied_commit`
    /// in comment order.
    ///
    /// This is the single derivation behind `review show --format json`'s
    /// `head_link`/`base_link`/`applied_commit_link` keys, `link check`'s
    /// review coverage, and `rdm backlinks rdm:src@<sha>` — the stored format
    /// keeps raw SHAs and every consumer derives the link from them here.
    /// It is the review kind's structural-reference declaration, written as
    /// code because the repository rule below is one a field path cannot
    /// state.
    ///
    /// Rules:
    ///
    /// - `head` and `base` exist only on a [`ReviewTarget::Change`] review.
    /// - A comment's `applied_commit` is yielded when its repository
    ///   ([`ReviewComment::effective_applied_commit_repo`]) is
    ///   [`CommitRepo::Source`], on a review of any kind, and never when it is
    ///   [`CommitRepo::Plan`] — a plan-repo commit is not a source-repository
    ///   commit link. A record with no stored repository reads as the one its
    ///   target kind implies: source on a change review, plan on every other.
    /// - A value becomes a reference only if `rdm:src@<value>` parses as a
    ///   commit link ([`crate::link::parse`]), so the grammar lives only in
    ///   [`crate::link`]. `head` and `base` always pass (they are validated as
    ///   full SHAs at load). A legacy `applied_commit` that is not commit-shaped
    ///   (e.g. `HEAD`, written before the value was validated) is skipped
    ///   silently — it was never written as a link. An abbreviated hex value is
    ///   kept.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_core::document::Document;
    /// use rdm_core::model::Review;
    ///
    /// let head = "a".repeat(40);
    /// let review = Document::<Review>::parse(&format!(
    ///     "---
    /// id: r1
    /// author: a
    /// target:
    ///   kind: change
    ///   head: {head}
    /// state: draft
    /// created: 2026-07-01T00:00:00Z
    /// comments: []
    /// ---
    /// "
    /// ))
    /// .unwrap()
    /// .frontmatter;
    /// let refs = review.commit_refs();
    /// assert_eq!(refs.len(), 1);
    /// assert_eq!(refs[0].field, "head");
    /// assert_eq!(refs[0].link().to_string(), format!("rdm:src@{head}"));
    /// ```
    #[must_use]
    pub fn commit_refs(&self) -> Vec<ReviewCommitRef> {
        let (head, base) = match &self.target {
            ReviewTarget::Change { head, base } => (Some(head.as_str()), base.as_deref()),
            ReviewTarget::Item(_) => (None, None),
        };
        let candidates = head
            .map(|h| (None, "head", h))
            .into_iter()
            .chain(base.map(|b| (None, "base", b)))
            .chain(self.comments.iter().filter_map(|c| {
                (c.effective_applied_commit_repo(&self.target) == Some(CommitRepo::Source))
                    .then_some(c.applied_commit.as_deref())
                    .flatten()
                    .map(|sha| (Some(c.id), "applied_commit", sha))
            }));
        candidates
            .filter(|(_, _, rev)| {
                matches!(
                    crate::link::parse(&format!("rdm:src@{rev}")),
                    Ok(crate::link::Link::Commit { .. })
                )
            })
            .map(|(comment, field, rev)| ReviewCommitRef {
                comment,
                field,
                rev: rev.to_string(),
            })
            .collect()
    }
}

/// Parses a review target reference into a [`ReviewTarget`]: the shared
/// item-reference grammar `rdm review`, `rdm link`, `rdm backlinks` and
/// plans' `implements`/`supersedes` all read.
///
/// Accepted forms:
///
/// - `roadmap/<slug>`
/// - `phase/<roadmap-slug>/<stem-or-number>` — the phase may be named by its
///   file stem or its number, resolved the same way phase identifiers are
///   everywhere else (via
///   [`resolve_phase_stem`](crate::ops::phase::resolve_phase_stem))
/// - `task/<slug>`
/// - `plan/<slug>`
/// - `change/<head-sha>`
///
/// Existence of the target itself is *not* checked here — that stays with
/// the operation that uses it (`rdm_ext_reviews::ops::create_review`, say)
/// — but resolving a phase *number* requires listing the roadmap's phases,
/// so an unknown roadmap or number surfaces from that lookup.
///
/// # Errors
///
/// Returns [`Error::InvalidReviewTargetRef`](crate::error::Error::InvalidReviewTargetRef)
/// when `reference` matches none of the accepted forms, or whatever
/// [`resolve_phase_stem`](crate::ops::phase::resolve_phase_stem) returns for
/// an unresolvable phase number.
pub fn parse_review_target_ref(
    store: &impl crate::store::Store,
    project: &str,
    reference: &str,
) -> crate::error::Result<ReviewTarget> {
    let target: ReviewTarget = reference
        .parse()
        .map_err(|_| crate::error::Error::InvalidReviewTargetRef(reference.to_string()))?;
    match target {
        ReviewTarget::Item(ItemRef::Phase { roadmap, stem }) => {
            let stem = crate::ops::phase::resolve_phase_stem(store, project, &roadmap, &stem)?;
            Ok(ReviewTarget::Item(ItemRef::Phase { roadmap, stem }))
        }
        other => Ok(other),
    }
}

/// Which lane driver opened a [`Run`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RunDriver {
    /// The `rdm-autopilot` drive loop, advancing a roadmap phase by phase.
    Autopilot,
    /// A single `rdm-dispatch-phase` dispatch of one phase or task.
    DispatchPhase,
}

impl fmt::Display for RunDriver {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RunDriver::Autopilot => write!(f, "autopilot"),
            RunDriver::DispatchPhase => write!(f, "dispatch-phase"),
        }
    }
}

impl FromStr for RunDriver {
    type Err = ParseError;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        match s {
            "autopilot" => Ok(RunDriver::Autopilot),
            "dispatch-phase" => Ok(RunDriver::DispatchPhase),
            other => Err(ParseError::new(
                "run driver",
                other,
                "autopilot or dispatch-phase",
            )),
        }
    }
}

/// Lifecycle status of a [`Run`].
///
/// A run is `open` from the moment it is recorded and moves to `closed`
/// (the driver finished and said why) or `abandoned` (the driver was
/// interrupted). A run left `open` — its session died before closing it —
/// still loads and is reported as incomplete.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RunStatus {
    /// Recorded and not yet closed.
    Open,
    /// Closed by its driver with a stop reason. Terminal.
    Closed,
    /// Marked interrupted by its driver or an operator. Terminal.
    Abandoned,
}

impl RunStatus {
    /// Returns `true` for terminal states (`Closed` or `Abandoned`).
    ///
    /// A terminal run accepts no further unit or close writes. Mirrors
    /// [`ReviewState::is_terminal`].
    #[must_use]
    pub fn is_terminal(&self) -> bool {
        matches!(self, RunStatus::Closed | RunStatus::Abandoned)
    }
}

impl fmt::Display for RunStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RunStatus::Open => write!(f, "open"),
            RunStatus::Closed => write!(f, "closed"),
            RunStatus::Abandoned => write!(f, "abandoned"),
        }
    }
}

impl FromStr for RunStatus {
    type Err = ParseError;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        match s {
            "open" => Ok(RunStatus::Open),
            "closed" => Ok(RunStatus::Closed),
            "abandoned" => Ok(RunStatus::Abandoned),
            other => Err(ParseError::new(
                "run status",
                other,
                "open, closed, or abandoned",
            )),
        }
    }
}

/// The plan item a [`Run`] drives: exactly one roadmap or one task.
///
/// Flattened into the run's frontmatter as a single `roadmap: <slug>` or
/// `task: <slug>` key. Existence is checked when a run is *recorded*, never
/// when it is loaded, so a run whose roadmap was later deleted or archived
/// still loads — the same dangling-target policy as [`ReviewTarget`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RunTarget {
    /// A roadmap, driven phase by phase.
    Roadmap(String),
    /// A standalone task.
    Task(String),
}

impl RunTarget {
    /// The roadmap slug, when this target is a roadmap.
    #[must_use]
    pub fn roadmap(&self) -> Option<&str> {
        match self {
            RunTarget::Roadmap(slug) => Some(slug),
            RunTarget::Task(_) => None,
        }
    }

    /// The task slug, when this target is a task.
    #[must_use]
    pub fn task(&self) -> Option<&str> {
        match self {
            RunTarget::Task(slug) => Some(slug),
            RunTarget::Roadmap(_) => None,
        }
    }

    /// The target in the CLI's item vocabulary: `roadmap/<slug>` or
    /// `task/<slug>`.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_core::model::RunTarget;
    ///
    /// assert_eq!(RunTarget::Roadmap("auth".into()).label(), "roadmap/auth");
    /// assert_eq!(RunTarget::Task("fix-bug".into()).label(), "task/fix-bug");
    /// ```
    #[must_use]
    pub fn label(&self) -> String {
        match self {
            RunTarget::Roadmap(slug) => format!("roadmap/{slug}"),
            RunTarget::Task(slug) => format!("task/{slug}"),
        }
    }
}

impl fmt::Display for RunTarget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.label())
    }
}

/// One dispatched unit of work within a [`Run`]: a phase (by stem) on a
/// roadmap run, or the task itself on a task run.
///
/// A rework re-dispatch of the same unit is a *new* entry with the next
/// `attempt` ordinal, never a mutation of the earlier one. An entry with no
/// `ended` timestamp is incomplete (see [`RunUnit::is_complete`]). While
/// open, a unit can collect [`RunRound`] entries recording the profile each
/// of its rounds ran on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunUnit {
    /// Phase stem, or the task slug for a task run.
    pub unit: String,
    /// 1-based ordinal of this entry among the run's entries for `unit`.
    pub attempt: u32,
    /// When the unit's dispatch started.
    pub started: DateTime<Utc>,
    /// When the unit's dispatch ended; absent until `unit-end`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended: Option<DateTime<Utc>>,
    /// The lane's outcome for the unit (free-form, e.g. `reviewed`,
    /// `rework`, `escalated`); absent until `unit-end`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<String>,
    /// The profile each round of this unit ran on, in the order recorded.
    /// Omitted from the file when empty, so a unit with no round entries —
    /// including one recorded before round entries existed — serializes as
    /// it always has.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rounds: Vec<RunRound>,
}

/// The profile one round of a [`RunUnit`] ran on: which dispatch step, on
/// which model and effort, in which round.
///
/// Plain data: core validates the shape when an entry is recorded but
/// attaches no meaning to the values — it never checks round ordering or
/// compares rounds, so comparing them is the reader's job.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunRound {
    /// The dispatch step the round resolved, in the vocabulary
    /// `rdm model resolve` accepts (e.g. `implement`, `implement-rework`).
    /// Stored as a string so a later change to the step vocabulary never
    /// stops an existing run file from loading.
    pub step: String,
    /// The model id rdm **requested** for the round, as core resolved it —
    /// never the transcript's `message.model`, which is whatever the
    /// gateway answered with.
    pub model: String,
    /// The reasoning effort the round requested.
    pub effort: Effort,
    /// The round number: 0 is the unit's initial resolution of a step,
    /// higher numbers are its revise/rework rounds.
    pub round: u32,
    /// The provider the round was routed to, when the lane recorded one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
}

impl RunUnit {
    /// Returns `true` once the unit has an end timestamp.
    ///
    /// The single definition of a finished unit, shared by CLI rendering and
    /// the spend join.
    #[must_use]
    pub fn is_complete(&self) -> bool {
        self.ended.is_some()
    }
}

/// Frontmatter for a run record (`runs/<id>.md`).
///
/// A run records **what ran, where, when**: which driver drove which
/// roadmap or task, in which Claude Code session, and — per dispatched unit
/// — over which time window with what outcome, plus optional round entries
/// ([`RunRound`]) naming the profile each of the unit's rounds ran on. It carries no prose: the
/// body is always empty. Timestamps keep sub-second precision, because
/// spend is attributed to units by time window.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Run {
    /// Timestamp-based identifier, unique within the project (e.g.
    /// `2026-09-24-1530-a1b2`); also the file stem.
    pub id: String,
    /// Project this run belongs to.
    pub project: String,
    /// Which lane driver opened the run.
    pub driver: RunDriver,
    /// The roadmap or task the run drives (a `roadmap:` or `task:` key).
    #[serde(flatten)]
    pub target: RunTarget,
    /// The raw Claude Code session uuid the run executed in, when known.
    /// Absent when neither `--session-uuid` nor `CLAUDE_CODE_SESSION_ID`
    /// supplied one — such a run cannot be joined to spend.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_uuid: Option<String>,
    /// Free-form invocation arguments of the driver, when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub args: Option<String>,
    /// Lifecycle status.
    pub status: RunStatus,
    /// When the run was recorded.
    pub started: DateTime<Utc>,
    /// When the run was closed or abandoned; absent while open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended: Option<DateTime<Utc>>,
    /// Why the run stopped; absent while open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop_reason: Option<String>,
    /// Dispatched units, in the order they started.
    #[serde(default)]
    pub units: Vec<RunUnit>,
}

/// The top-level keys a [`Run`] reads. Serde reads a struct with a
/// flattened field as a map and states no field list, so they are named
/// here: [`RunTarget`] contributes `roadmap` and `task`.
const RUN_KEYS: &[&str] = &[
    "id",
    "project",
    "driver",
    "roadmap",
    "task",
    "session_uuid",
    "args",
    "status",
    "started",
    "ended",
    "stop_reason",
    "units",
];

impl DeclaredKeys for Run {
    fn declared_keys() -> &'static [&'static str] {
        RUN_KEYS
    }
}

impl Run {
    /// Returns `true` once the run has been closed or abandoned.
    ///
    /// A run still `open` is incomplete — either in flight or left behind by
    /// an interrupted session. The single definition shared by run
    /// rendering and the spend join.
    #[must_use]
    pub fn is_complete(&self) -> bool {
        self.status.is_terminal()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn change_target_round_trips_through_yaml() {
        let target = ReviewTarget::Change {
            head: "a".repeat(40),
            base: Some("b".repeat(40)),
        };
        let yaml = crate::frontmatter::to_string(&target).unwrap();
        assert!(yaml.contains("kind: change"), "{yaml}");
        assert!(
            yaml.contains(&format!("head: {}", "a".repeat(40))),
            "{yaml}"
        );
        let parsed: ReviewTarget = crate::frontmatter::from_str(&yaml).unwrap();
        assert_eq!(parsed, target);

        // A base-less target simply omits the key.
        let bare = ReviewTarget::Change {
            head: "c".repeat(40),
            base: None,
        };
        let yaml = crate::frontmatter::to_string(&bare).unwrap();
        assert!(!yaml.contains("base"), "{yaml}");
        assert_eq!(
            crate::frontmatter::from_str::<ReviewTarget>(&yaml).unwrap(),
            bare
        );
    }

    #[test]
    fn change_target_label_and_from_str_round_trip_on_the_head() {
        let target: ReviewTarget = "change/abc123".parse().unwrap();
        assert_eq!(
            target,
            ReviewTarget::Change {
                head: "abc123".to_string(),
                base: None,
            }
        );
        assert_eq!(target.label(), "change/abc123");
        assert_eq!(target.kind(), ReviewTargetKind::Change);
        assert_eq!(target.to_string().parse::<ReviewTarget>().unwrap(), target);
    }

    #[test]
    fn change_target_label_omits_the_base() {
        let target = ReviewTarget::Change {
            head: "abc123".to_string(),
            base: Some("def456".to_string()),
        };
        assert_eq!(target.label(), "change/abc123");
    }

    #[test]
    fn change_from_str_rejects_an_empty_or_nested_rev() {
        for bad in ["change/", "change/a/b"] {
            assert!(
                bad.parse::<ReviewTarget>().is_err(),
                "expected {bad:?} to be rejected"
            );
        }
    }

    #[test]
    fn same_item_compares_change_targets_on_head_only() {
        let stored = ReviewTarget::Change {
            head: "abc".to_string(),
            base: Some("def".to_string()),
        };
        let typed = ReviewTarget::Change {
            head: "abc".to_string(),
            base: None,
        };
        // Derived equality would say no — which is exactly the trap.
        assert_ne!(stored, typed);
        assert!(stored.same_item(&typed));
        assert!(typed.same_item(&stored));

        let other = ReviewTarget::Change {
            head: "zzz".to_string(),
            base: Some("def".to_string()),
        };
        assert!(!stored.same_item(&other));
    }

    #[test]
    fn same_item_is_plain_equality_for_every_other_kind() {
        let a = ReviewTarget::Item(ItemRef::Task {
            slug: "x".to_string(),
        });
        let b = ReviewTarget::Item(ItemRef::Task {
            slug: "x".to_string(),
        });
        let c = ReviewTarget::Item(ItemRef::Task {
            slug: "y".to_string(),
        });
        assert!(a.same_item(&b));
        assert!(!a.same_item(&c));
        assert!(!a.same_item(&ReviewTarget::Item(ItemRef::Roadmap {
            roadmap: "x".to_string()
        })));
    }

    #[test]
    fn review_target_kind_change_round_trips() {
        assert_eq!(ReviewTargetKind::Change.to_string(), "change");
        assert_eq!(
            "change".parse::<ReviewTargetKind>().unwrap(),
            ReviewTargetKind::Change
        );
    }

    #[test]
    fn file_quote_anchor_round_trips_through_yaml() {
        let anchor = Anchor::FileQuote {
            path: "src/lib.rs".to_string(),
            quote: "fn main() {}".to_string(),
            occurrence: 2,
            start_line: 7,
            end_line: 9,
        };
        let yaml = crate::frontmatter::to_string(&anchor).unwrap();
        assert!(yaml.contains("anchor_type: file-quote"), "{yaml}");
        // AC6: no surrounding context is ever persisted.
        assert!(!yaml.contains("prefix"), "{yaml}");
        assert!(!yaml.contains("suffix"), "{yaml}");
        assert_eq!(
            crate::frontmatter::from_str::<Anchor>(&yaml).unwrap(),
            anchor
        );
    }

    #[test]
    fn a_review_without_implements_or_change_branch_still_loads() {
        // Exactly the shape every pre-existing review file has.
        let yaml = "id: r1
author: a
target:
  kind: task
  slug: t
state: draft
created: 2026-07-01T00:00:00Z
comments: []
";
        let review: Review = crate::frontmatter::from_str(yaml).unwrap();
        assert!(review.implements.is_none());
        assert!(review.change_branch.is_none());
        // …and round-trips back without gaining the keys.
        let out = crate::frontmatter::to_string(&review).unwrap();
        assert!(!out.contains("implements"), "{out}");
        assert!(!out.contains("change_branch"), "{out}");
    }

    #[test]
    fn a_review_without_follows_loads_and_reserializes_without_the_key() {
        let yaml = "id: r1
author: a
target:
  kind: change
  head: aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
state: draft
created: 2026-07-01T00:00:00Z
comments: []
";
        let review: Review = crate::frontmatter::from_str(yaml).unwrap();
        assert!(review.follows.is_none());
        let out = crate::frontmatter::to_string(&review).unwrap();
        assert!(!out.contains("follows"), "{out}");
    }

    #[test]
    fn a_follow_up_review_round_trips_its_follows_id() {
        let yaml = "id: r2
author: a
target:
  kind: change
  head: bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb
  base: aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
state: draft
created: 2026-07-01T00:00:00Z
follows: r1
comments: []
";
        let review: Review = crate::frontmatter::from_str(yaml).unwrap();
        assert_eq!(review.follows.as_deref(), Some("r1"));
        let out = crate::frontmatter::to_string(&review).unwrap();
        assert!(out.contains("follows: r1"), "{out}");
        assert_eq!(
            crate::frontmatter::from_str::<Review>(&out).unwrap(),
            review
        );
    }

    #[test]
    fn comment_anchor_state_and_intended_path_round_trip_through_yaml() {
        let comment = ReviewComment {
            id: 3,
            doc: None,
            status: ReviewCommentStatus::Open,
            applied_commit: None,
            applied_commit_repo: None,
            anchor: None,
            anchor_state: Some(AnchorState::OutsideHunk),
            intended_path: Some("src/lib.rs".to_string()),
            document: None,
            body: "b".to_string(),
            reply: None,
        };
        let yaml = crate::frontmatter::to_string(&comment).unwrap();
        assert!(yaml.contains("anchor_state: outside-hunk"), "{yaml}");
        assert!(yaml.contains("intended_path: src/lib.rs"), "{yaml}");
        assert_eq!(
            crate::frontmatter::from_str::<ReviewComment>(&yaml).unwrap(),
            comment
        );
    }

    #[test]
    fn a_pre_anchor_state_comment_loads_with_both_fields_absent() {
        let yaml = "id: 1\nstatus: open\nbody: legacy\n";
        let comment: ReviewComment = crate::frontmatter::from_str(yaml).unwrap();
        assert_eq!(comment.anchor_state, None);
        assert_eq!(comment.intended_path, None);
        // …and re-serializes without gaining either key.
        let out = crate::frontmatter::to_string(&comment).unwrap();
        assert!(!out.contains("anchor_state"), "{out}");
        assert!(!out.contains("intended_path"), "{out}");
    }

    #[test]
    fn a_comment_document_round_trips_as_an_rdm_reference() {
        let yaml = "id: 1\nstatus: open\nanchor_state: whole-document\ndocument: rdm:phase/auth/phase-2-login\nbody: b\n";
        let comment: ReviewComment = crate::frontmatter::from_str(yaml).unwrap();
        assert_eq!(
            comment.document,
            Some(ItemRef::Phase {
                roadmap: "auth".to_string(),
                stem: "phase-2-login".to_string(),
            })
        );
        let out = crate::frontmatter::to_string(&comment).unwrap();
        assert!(
            out.contains("document: rdm:phase/auth/phase-2-login"),
            "{out}"
        );
        assert_eq!(
            crate::frontmatter::from_str::<ReviewComment>(&out).unwrap(),
            comment
        );
    }

    #[test]
    fn a_comment_without_a_document_loads_as_none_and_does_not_gain_the_key() {
        let yaml = "id: 1\nstatus: open\nbody: legacy\n";
        let comment: ReviewComment = crate::frontmatter::from_str(yaml).unwrap();
        assert_eq!(comment.document, None);
        let out = crate::frontmatter::to_string(&comment).unwrap();
        assert!(!out.contains("document"), "{out}");
    }

    #[test]
    fn degraded_anchor_count_counts_only_anchorless_degraded_comments() {
        let yaml = "id: r1
author: a
target:
  kind: change
  head: aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
state: draft
created: 2026-07-01T00:00:00Z
comments:
- id: 1
  status: open
  anchor_state: outside-hunk
  intended_path: src/lib.rs
  body: degraded
- id: 2
  status: open
  anchor_state: path-missing
  body: degraded
- id: 3
  status: open
  anchor_state: some-future-reason
  body: an unknown reason is still a lost anchor
- id: 4
  status: open
  anchor_state: whole-document
  body: on purpose
- id: 5
  status: open
  body: not recorded
- id: 6
  status: open
  anchor:
    anchor_type: file-quote
    path: src/lib.rs
    quote: fn main
    occurrence: 1
    start_line: 1
    end_line: 1
  body: anchored
";
        let review: Review = crate::frontmatter::from_str(yaml).unwrap();
        assert_eq!(review.comments.len(), 6);
        assert_eq!(review.degraded_anchor_count(), 3);
    }

    #[test]
    fn degraded_anchor_count_is_zero_for_a_review_without_comments() {
        let yaml = "id: r1
author: a
target:
  kind: task
  slug: t
state: draft
created: 2026-07-01T00:00:00Z
comments: []
";
        let review: Review = crate::frontmatter::from_str(yaml).unwrap();
        assert_eq!(review.degraded_anchor_count(), 0);
    }

    #[test]
    fn an_unknown_stored_anchor_state_round_trips_verbatim() {
        let yaml = "id: 1\nstatus: open\nanchor_state: some-future-reason\nbody: b\n";
        let comment: ReviewComment = crate::frontmatter::from_str(yaml).unwrap();
        assert_eq!(
            comment.anchor_state,
            Some(AnchorState::Unknown("some-future-reason".to_string()))
        );
        let out = crate::frontmatter::to_string(&comment).unwrap();
        assert!(out.contains("anchor_state: some-future-reason"), "{out}");
        assert!(
            comment.anchor_state.unwrap().is_degradation(),
            "an unknown reason is still a lost anchor"
        );
    }

    #[test]
    fn every_known_anchor_state_parses_from_its_own_spelling() {
        for state in AnchorState::KNOWN {
            assert_eq!(&state.as_str().parse::<AnchorState>().unwrap(), state);
            assert_eq!(state.to_string(), state.as_str());
        }
    }

    #[test]
    fn anchor_state_from_str_rejects_unknown_values_listing_every_known_one() {
        for rejected in ["bogus", "not-recorded", "path-not-applicable", "other"] {
            let err = rejected.parse::<AnchorState>().unwrap_err().to_string();
            assert!(err.contains(rejected), "{err}");
            for state in AnchorState::KNOWN {
                assert!(
                    err.contains(state.as_str()),
                    "{err} omits {}",
                    state.as_str()
                );
            }
        }
    }

    #[test]
    fn phase_status_display_from_str_round_trip() {
        let variants = [
            (PhaseStatus::NotStarted, "not-started"),
            (PhaseStatus::InProgress, "in-progress"),
            (PhaseStatus::NeedsReview, "needs-review"),
            (PhaseStatus::Reviewed, "reviewed"),
            (PhaseStatus::Done, "done"),
            (PhaseStatus::Blocked, "blocked"),
            (PhaseStatus::WontFix, "wont-fix"),
        ];
        for (variant, expected) in variants {
            assert_eq!(variant.to_string(), expected);
            let parsed: PhaseStatus = expected.parse().unwrap();
            assert_eq!(parsed, variant);
        }
    }

    #[test]
    fn phase_status_from_str_invalid() {
        assert!("invalid".parse::<PhaseStatus>().is_err());
    }

    #[test]
    fn phase_status_is_active_is_the_started_unlanded_group() {
        let active = [
            PhaseStatus::InProgress,
            PhaseStatus::NeedsReview,
            PhaseStatus::Reviewed,
        ];
        for s in [
            PhaseStatus::NotStarted,
            PhaseStatus::InProgress,
            PhaseStatus::NeedsReview,
            PhaseStatus::Reviewed,
            PhaseStatus::Done,
            PhaseStatus::Blocked,
            PhaseStatus::WontFix,
        ] {
            assert_eq!(s.is_active(), active.contains(&s), "{s}");
        }
    }

    #[test]
    fn task_status_is_active_is_the_started_unlanded_group() {
        let active = [
            TaskStatus::InProgress,
            TaskStatus::NeedsReview,
            TaskStatus::Reviewed,
        ];
        for s in [
            TaskStatus::Open,
            TaskStatus::InProgress,
            TaskStatus::NeedsReview,
            TaskStatus::Reviewed,
            TaskStatus::Done,
            TaskStatus::Blocked,
            TaskStatus::WontFix,
        ] {
            assert_eq!(s.is_active(), active.contains(&s), "{s}");
        }
    }

    #[test]
    fn review_target_item_ref_per_kind() {
        let rm = ReviewTarget::Item(ItemRef::Roadmap {
            roadmap: "alpha".into(),
        });
        let ph = ReviewTarget::Item(ItemRef::Phase {
            roadmap: "alpha".into(),
            stem: "phase-2-impl".into(),
        });
        let task = ReviewTarget::Item(ItemRef::Task {
            slug: "fix-bug".into(),
        });
        let plan = ReviewTarget::Item(ItemRef::Plan { slug: "p".into() });
        let change = ReviewTarget::Change {
            head: "a".repeat(40),
            base: None,
        };
        assert_eq!(rm.item_ref().as_deref(), Some("alpha"));
        assert_eq!(ph.item_ref().as_deref(), Some("alpha/phase-2-impl"));
        assert_eq!(task.item_ref().as_deref(), Some("task/fix-bug"));
        assert_eq!(plan.item_ref(), None);
        assert_eq!(change.item_ref(), None);
    }

    #[test]
    fn phase_status_is_terminal() {
        assert!(PhaseStatus::Done.is_terminal());
        assert!(PhaseStatus::WontFix.is_terminal());
        assert!(!PhaseStatus::NotStarted.is_terminal());
        assert!(!PhaseStatus::InProgress.is_terminal());
        assert!(!PhaseStatus::Blocked.is_terminal());
    }

    #[test]
    fn task_status_is_terminal() {
        assert!(TaskStatus::Done.is_terminal());
        assert!(TaskStatus::WontFix.is_terminal());
        assert!(!TaskStatus::Open.is_terminal());
        assert!(!TaskStatus::InProgress.is_terminal());
        assert!(!TaskStatus::NeedsReview.is_terminal());
        assert!(!TaskStatus::Reviewed.is_terminal());
        assert!(!TaskStatus::Blocked.is_terminal());
    }

    #[test]
    fn task_status_display_from_str_round_trip() {
        let variants = [
            (TaskStatus::Open, "open"),
            (TaskStatus::InProgress, "in-progress"),
            (TaskStatus::NeedsReview, "needs-review"),
            (TaskStatus::Reviewed, "reviewed"),
            (TaskStatus::Done, "done"),
            (TaskStatus::Blocked, "blocked"),
            (TaskStatus::WontFix, "wont-fix"),
        ];
        for (variant, expected) in variants {
            assert_eq!(variant.to_string(), expected);
            let parsed: TaskStatus = expected.parse().unwrap();
            assert_eq!(parsed, variant);
        }
    }

    #[test]
    fn task_status_from_str_invalid() {
        assert!("invalid".parse::<TaskStatus>().is_err());
    }

    #[test]
    fn priority_display_from_str_round_trip() {
        let variants = [
            (Priority::Low, "low"),
            (Priority::Medium, "medium"),
            (Priority::High, "high"),
            (Priority::Critical, "critical"),
        ];
        for (variant, expected) in variants {
            assert_eq!(variant.to_string(), expected);
            let parsed: Priority = expected.parse().unwrap();
            assert_eq!(parsed, variant);
        }
    }

    #[test]
    fn priority_from_str_invalid() {
        assert!("invalid".parse::<Priority>().is_err());
    }

    #[test]
    fn difficulty_display_from_str_round_trip() {
        let variants = [
            (Difficulty::Trivial, "trivial"),
            (Difficulty::Easy, "easy"),
            (Difficulty::Moderate, "moderate"),
            (Difficulty::Hard, "hard"),
        ];
        for (variant, expected) in variants {
            assert_eq!(variant.to_string(), expected);
            let parsed: Difficulty = expected.parse().unwrap();
            assert_eq!(parsed, variant);
        }
    }

    #[test]
    fn difficulty_from_str_invalid_is_matchable_parse_error() {
        let err = "impossible".parse::<Difficulty>().unwrap_err();
        assert_eq!(
            err.to_string(),
            "invalid difficulty: 'impossible' (expected trivial, easy, moderate, or hard)"
        );
    }

    #[test]
    fn difficulty_ordering() {
        assert!(Difficulty::Hard > Difficulty::Moderate);
        assert!(Difficulty::Moderate > Difficulty::Easy);
        assert!(Difficulty::Easy > Difficulty::Trivial);
    }

    #[test]
    fn model_tier_display_from_str_round_trip() {
        let variants = [
            (ModelTier::Small, "small"),
            (ModelTier::Medium, "medium"),
            (ModelTier::Large, "large"),
            (ModelTier::Frontier, "frontier"),
        ];
        for (variant, expected) in variants {
            assert_eq!(variant.to_string(), expected);
            let parsed: ModelTier = expected.parse().unwrap();
            assert_eq!(parsed, variant);
        }
    }

    #[test]
    fn model_tier_from_str_invalid_is_matchable_parse_error() {
        let err = "xl".parse::<ModelTier>().unwrap_err();
        assert_eq!(
            err.to_string(),
            "invalid model tier: 'xl' (expected small, medium, large, or frontier)"
        );
    }

    #[test]
    fn model_tier_ordering() {
        assert!(ModelTier::Large > ModelTier::Medium);
        assert!(ModelTier::Medium > ModelTier::Small);
        assert!(ModelTier::Frontier > ModelTier::Large);
    }

    #[test]
    fn no_difficulty_maps_to_frontier() {
        let expected = [
            (Difficulty::Trivial, ModelTier::Small),
            (Difficulty::Easy, ModelTier::Small),
            (Difficulty::Moderate, ModelTier::Medium),
            (Difficulty::Hard, ModelTier::Large),
        ];
        for (difficulty, tier) in expected {
            assert_eq!(difficulty.model_tier(), tier);
            assert_ne!(difficulty.model_tier(), ModelTier::Frontier);
        }
    }

    #[test]
    fn frontier_tier_yaml_round_trip() {
        let yaml = crate::frontmatter::to_string(&ModelTier::Frontier).unwrap();
        assert_eq!(yaml.trim(), "frontier");
        let parsed: ModelTier = crate::frontmatter::from_str("frontier").unwrap();
        assert_eq!(parsed, ModelTier::Frontier);
    }

    #[test]
    fn effort_display_from_str_round_trip() {
        let variants = [
            (Effort::Low, "low"),
            (Effort::Medium, "medium"),
            (Effort::High, "high"),
            (Effort::Xhigh, "xhigh"),
            (Effort::Max, "max"),
        ];
        for (variant, expected) in variants {
            assert_eq!(variant.to_string(), expected);
            let parsed: Effort = expected.parse().unwrap();
            assert_eq!(parsed, variant);
            let json = serde_json::to_string(&variant).unwrap();
            assert_eq!(json, format!("\"{expected}\""));
        }
    }

    #[test]
    fn effort_from_str_invalid_names_valid_values() {
        let err = "ultra".parse::<Effort>().unwrap_err();
        assert_eq!(
            err.to_string(),
            "invalid reasoning effort: 'ultra' (expected low, medium, high, xhigh, or max)"
        );
    }

    #[test]
    fn difficulty_maps_to_model_tier() {
        assert_eq!(Difficulty::Trivial.model_tier(), ModelTier::Small);
        assert_eq!(Difficulty::Easy.model_tier(), ModelTier::Small);
        assert_eq!(Difficulty::Moderate.model_tier(), ModelTier::Medium);
        assert_eq!(Difficulty::Hard.model_tier(), ModelTier::Large);
    }

    #[test]
    fn difficulty_model_tier_yaml_round_trip() {
        let yaml = crate::frontmatter::to_string(&Difficulty::Hard).unwrap();
        assert_eq!(yaml.trim(), "hard");
        let yaml = crate::frontmatter::to_string(&ModelTier::Large).unwrap();
        assert_eq!(yaml.trim(), "large");
    }

    #[test]
    fn task_status_filter_all() {
        let f: TaskStatusFilter = "all".parse().unwrap();
        assert_eq!(f, TaskStatusFilter::All);
        assert_eq!(f.to_string(), "all");
    }

    #[test]
    fn task_status_filter_specific() {
        let f: TaskStatusFilter = "done".parse().unwrap();
        assert_eq!(f, TaskStatusFilter::Status(TaskStatus::Done));
        assert_eq!(f.to_string(), "done");
    }

    #[test]
    fn task_status_filter_invalid() {
        assert!("invalid".parse::<TaskStatusFilter>().is_err());
    }

    #[test]
    fn phase_status_round_trip() {
        let variants = [
            (PhaseStatus::NotStarted, "not-started"),
            (PhaseStatus::InProgress, "in-progress"),
            (PhaseStatus::NeedsReview, "needs-review"),
            (PhaseStatus::Reviewed, "reviewed"),
            (PhaseStatus::Done, "done"),
            (PhaseStatus::Blocked, "blocked"),
            (PhaseStatus::WontFix, "wont-fix"),
        ];
        for (variant, expected_yaml) in variants {
            let yaml = crate::frontmatter::to_string(&variant).unwrap();
            assert_eq!(yaml.trim(), expected_yaml);
            let parsed: PhaseStatus = crate::frontmatter::from_str(&yaml).unwrap();
            assert_eq!(parsed, variant);
        }
    }

    #[test]
    fn task_status_round_trip() {
        let variants = [
            (TaskStatus::Open, "open"),
            (TaskStatus::InProgress, "in-progress"),
            (TaskStatus::NeedsReview, "needs-review"),
            (TaskStatus::Reviewed, "reviewed"),
            (TaskStatus::Done, "done"),
            (TaskStatus::Blocked, "blocked"),
            (TaskStatus::WontFix, "wont-fix"),
        ];
        for (variant, expected_yaml) in variants {
            let yaml = crate::frontmatter::to_string(&variant).unwrap();
            assert_eq!(yaml.trim(), expected_yaml);
            let parsed: TaskStatus = crate::frontmatter::from_str(&yaml).unwrap();
            assert_eq!(parsed, variant);
        }
    }

    #[test]
    fn priority_round_trip() {
        let variants = [
            (Priority::Low, "low"),
            (Priority::Medium, "medium"),
            (Priority::High, "high"),
            (Priority::Critical, "critical"),
        ];
        for (variant, expected_yaml) in variants {
            let yaml = crate::frontmatter::to_string(&variant).unwrap();
            assert_eq!(yaml.trim(), expected_yaml);
            let parsed: Priority = crate::frontmatter::from_str(&yaml).unwrap();
            assert_eq!(parsed, variant);
        }
    }

    #[test]
    fn phase_deserialize_all_fields() {
        let yaml = r#"
phase: 1
title: Core valuation layer
status: done
completed: 2026-03-13
commit: abc123def456
"#;
        let phase: Phase = crate::frontmatter::from_str(yaml).unwrap();
        assert_eq!(phase.phase, 1);
        assert_eq!(phase.title, "Core valuation layer");
        assert_eq!(phase.status, PhaseStatus::Done);
        assert_eq!(
            phase.completed,
            Some(NaiveDate::from_ymd_opt(2026, 3, 13).unwrap())
        );
        assert_eq!(phase.commit, Some("abc123def456".to_string()));
    }

    #[test]
    fn phase_deserialize_missing_completed() {
        let yaml = r#"
phase: 2
title: Keeper service threading
status: not-started
"#;
        let phase: Phase = crate::frontmatter::from_str(yaml).unwrap();
        assert_eq!(phase.phase, 2);
        assert_eq!(phase.status, PhaseStatus::NotStarted);
        assert_eq!(phase.completed, None);
        assert_eq!(phase.commit, None);
    }

    #[test]
    fn phase_deserialize_missing_difficulty_and_model_is_none() {
        let yaml = r#"
phase: 2
title: Keeper service threading
status: not-started
"#;
        let phase: Phase = crate::frontmatter::from_str(yaml).unwrap();
        assert_eq!(phase.difficulty, None);
        assert_eq!(phase.model, None);
    }

    #[test]
    fn phase_serialize_omits_none_difficulty_and_model() {
        let phase = Phase {
            phase: 1,
            title: "Core".to_string(),
            status: PhaseStatus::NotStarted,
            tags: None,
            completed: None,
            commit: None,
            review_sha: None,
            review_branch: None,
            started_head: None,
            difficulty: None,
            model: None,
            blocked_reason: None,
            gate_override: None,
        };
        let yaml = crate::frontmatter::to_string(&phase).unwrap();
        assert!(!yaml.contains("difficulty"));
        assert!(!yaml.contains("model"));
        assert!(!yaml.contains("blocked_reason"));
    }

    #[test]
    fn phase_round_trips_difficulty_and_model() {
        let phase = Phase {
            phase: 1,
            title: "Core".to_string(),
            status: PhaseStatus::NotStarted,
            tags: None,
            completed: None,
            commit: None,
            review_sha: None,
            review_branch: None,
            started_head: None,
            difficulty: Some(Difficulty::Hard),
            model: Some(ModelTier::Large),
            blocked_reason: None,
            gate_override: None,
        };
        let yaml = crate::frontmatter::to_string(&phase).unwrap();
        assert!(yaml.contains("difficulty: hard"));
        assert!(yaml.contains("model: large"));
        let parsed: Phase = crate::frontmatter::from_str(&yaml).unwrap();
        assert_eq!(parsed.difficulty, Some(Difficulty::Hard));
        assert_eq!(parsed.model, Some(ModelTier::Large));
    }

    #[test]
    fn phase_round_trips_blocked_reason() {
        let phase = Phase {
            phase: 1,
            title: "Core".to_string(),
            status: PhaseStatus::Blocked,
            tags: None,
            completed: None,
            commit: None,
            review_sha: None,
            review_branch: None,
            started_head: None,
            difficulty: None,
            model: None,
            blocked_reason: Some("ambiguous acceptance criterion".to_string()),
            gate_override: None,
        };
        let yaml = crate::frontmatter::to_string(&phase).unwrap();
        assert!(yaml.contains("blocked_reason: ambiguous acceptance criterion"));
        let parsed: Phase = crate::frontmatter::from_str(&yaml).unwrap();
        assert_eq!(
            parsed.blocked_reason.as_deref(),
            Some("ambiguous acceptance criterion")
        );
    }

    #[test]
    fn phase_deserialize_missing_started_head_is_none() {
        let yaml = r#"
phase: 2
title: Keeper service threading
status: not-started
"#;
        let phase: Phase = crate::frontmatter::from_str(yaml).unwrap();
        assert_eq!(phase.started_head, None);
    }

    #[test]
    fn phase_round_trips_started_head() {
        let phase = Phase {
            phase: 1,
            title: "Core".to_string(),
            status: PhaseStatus::InProgress,
            tags: None,
            completed: None,
            commit: None,
            review_sha: None,
            review_branch: None,
            started_head: Some("deadbeefcafe".to_string()),
            difficulty: None,
            model: None,
            blocked_reason: None,
            gate_override: None,
        };
        let yaml = crate::frontmatter::to_string(&phase).unwrap();
        assert!(yaml.contains("started_head: deadbeefcafe"));
        let parsed: Phase = crate::frontmatter::from_str(&yaml).unwrap();
        assert_eq!(parsed.started_head.as_deref(), Some("deadbeefcafe"));
    }

    #[test]
    fn phase_deserialize_with_tags() {
        let yaml = r#"
phase: 1
title: Core valuation layer
status: not-started
tags: [infra, search]
"#;
        let phase: Phase = crate::frontmatter::from_str(yaml).unwrap();
        assert_eq!(
            phase.tags,
            Some(vec!["infra".to_string(), "search".to_string()])
        );
    }

    #[test]
    fn phase_deserialize_without_tags() {
        let yaml = r#"
phase: 2
title: Keeper service threading
status: not-started
"#;
        let phase: Phase = crate::frontmatter::from_str(yaml).unwrap();
        assert_eq!(phase.tags, None);
    }

    #[test]
    fn roadmap_deserialize_with_tags() {
        let yaml = r#"
project: fbm
roadmap: tagged
title: Tagged Roadmap
phases:
  - phase-1-only
tags: [api, cli]
"#;
        let roadmap: Roadmap = crate::frontmatter::from_str(yaml).unwrap();
        assert_eq!(
            roadmap.tags,
            Some(vec!["api".to_string(), "cli".to_string()])
        );
    }

    #[test]
    fn roadmap_deserialize_without_tags() {
        let yaml = r#"
project: fbm
roadmap: solo
title: Solo Roadmap
phases:
  - phase-1-only
"#;
        let roadmap: Roadmap = crate::frontmatter::from_str(yaml).unwrap();
        assert_eq!(roadmap.tags, None);
    }

    #[test]
    fn task_deserialize_with_tags() {
        let yaml = r#"
project: fbm
title: Fix barrel column NULL for 2024
status: open
priority: high
created: 2026-03-14
tags: [data, statcast]
"#;
        let task: Task = crate::frontmatter::from_str(yaml).unwrap();
        assert_eq!(task.project, "fbm");
        assert_eq!(task.status, TaskStatus::Open);
        assert_eq!(task.priority, Priority::High);
        assert_eq!(task.created, NaiveDate::from_ymd_opt(2026, 3, 14).unwrap());
        assert_eq!(
            task.tags,
            Some(vec!["data".to_string(), "statcast".to_string()])
        );
    }

    #[test]
    fn task_deserialize_without_tags() {
        let yaml = r#"
project: fbm
title: Simple task
status: in-progress
priority: low
created: 2026-01-01
"#;
        let task: Task = crate::frontmatter::from_str(yaml).unwrap();
        assert_eq!(task.tags, None);
    }

    #[test]
    fn task_deserialize_missing_started_head_is_none() {
        let yaml = r#"
project: fbm
title: Simple task
status: in-progress
priority: low
created: 2026-01-01
"#;
        let task: Task = crate::frontmatter::from_str(yaml).unwrap();
        assert_eq!(task.started_head, None);
    }

    #[test]
    fn task_round_trips_started_head() {
        let task = Task {
            project: "fbm".to_string(),
            title: "In-progress task".to_string(),
            status: TaskStatus::InProgress,
            priority: Priority::Low,
            created: NaiveDate::from_ymd_opt(2026, 1, 1).unwrap(),
            tags: None,
            completed: None,
            commit: None,
            review_sha: None,
            review_branch: None,
            started_head: Some("deadbeefcafe".to_string()),
            close_reason: None,
            gate_override: None,
        };
        let yaml = crate::frontmatter::to_string(&task).unwrap();
        assert!(yaml.contains("started_head: deadbeefcafe"));
        let parsed: Task = crate::frontmatter::from_str(&yaml).unwrap();
        assert_eq!(parsed.started_head.as_deref(), Some("deadbeefcafe"));
    }

    #[test]
    fn task_round_trips_close_reason() {
        // Some(reason) round-trips through YAML.
        let task = Task {
            project: "fbm".to_string(),
            title: "Retired task".to_string(),
            status: TaskStatus::WontFix,
            priority: Priority::Low,
            created: NaiveDate::from_ymd_opt(2026, 1, 1).unwrap(),
            tags: None,
            completed: None,
            commit: None,
            review_sha: None,
            review_branch: None,
            started_head: None,
            close_reason: Some("superseded by task/survivor".to_string()),
            gate_override: None,
        };
        let yaml = crate::frontmatter::to_string(&task).unwrap();
        assert!(yaml.contains("close_reason: superseded by task/survivor"));
        let parsed: Task = crate::frontmatter::from_str(&yaml).unwrap();
        assert_eq!(
            parsed.close_reason.as_deref(),
            Some("superseded by task/survivor")
        );

        // None is omitted from the serialized form.
        let task = Task {
            close_reason: None,
            gate_override: None,
            ..task
        };
        let yaml = crate::frontmatter::to_string(&task).unwrap();
        assert!(!yaml.contains("close_reason"));
        let parsed: Task = crate::frontmatter::from_str(&yaml).unwrap();
        assert_eq!(parsed.close_reason, None);
    }

    #[test]
    fn roadmap_deserialize_with_dependencies() {
        let yaml = r#"
project: fbm
roadmap: two-way-players
title: Two-Way Player Identity
phases:
  - phase-1-core-valuation
  - phase-2-keeper-service
dependencies:
  - keeper-surplus-value
"#;
        let roadmap: Roadmap = crate::frontmatter::from_str(yaml).unwrap();
        assert_eq!(roadmap.project, "fbm");
        assert_eq!(roadmap.roadmap, "two-way-players");
        assert_eq!(roadmap.phases.len(), 2);
        assert_eq!(
            roadmap.dependencies,
            Some(vec!["keeper-surplus-value".to_string()])
        );
    }

    #[test]
    fn roadmap_deserialize_without_dependencies() {
        let yaml = r#"
project: fbm
roadmap: solo
title: Solo Roadmap
phases:
  - phase-1-only
"#;
        let roadmap: Roadmap = crate::frontmatter::from_str(yaml).unwrap();
        assert_eq!(roadmap.dependencies, None);
    }

    #[test]
    fn roadmap_deserialize_with_priority() {
        let yaml = r#"
project: fbm
roadmap: urgent-fix
title: Urgent Fix
phases:
  - phase-1-patch
priority: high
"#;
        let roadmap: Roadmap = crate::frontmatter::from_str(yaml).unwrap();
        assert_eq!(roadmap.priority, Some(Priority::High));
    }

    #[test]
    fn roadmap_deserialize_without_priority() {
        let yaml = r#"
project: fbm
roadmap: solo
title: Solo Roadmap
phases:
  - phase-1-only
"#;
        let roadmap: Roadmap = crate::frontmatter::from_str(yaml).unwrap();
        assert_eq!(roadmap.priority, None);
    }

    #[test]
    fn roadmap_serialize_with_priority() {
        let roadmap = Roadmap {
            project: "fbm".to_string(),
            roadmap: "urgent".to_string(),
            title: "Urgent".to_string(),
            phases: vec!["phase-1".to_string()],
            dependencies: None,
            priority: Some(Priority::Critical),
            tags: None,
        };
        let yaml = crate::frontmatter::to_string(&roadmap).unwrap();
        assert!(yaml.contains("priority: critical"));
    }

    #[test]
    fn roadmap_serialize_without_priority() {
        let roadmap = Roadmap {
            project: "fbm".to_string(),
            roadmap: "chill".to_string(),
            title: "Chill".to_string(),
            phases: vec!["phase-1".to_string()],
            dependencies: None,
            priority: None,
            tags: None,
        };
        let yaml = crate::frontmatter::to_string(&roadmap).unwrap();
        assert!(!yaml.contains("priority"));
    }

    fn roadmap_yaml(phases: &[&str], deps: &[&str]) -> String {
        let list = |items: &[&str]| items.iter().map(|i| format!("- {i}\n")).collect::<String>();
        format!(
            "project: fbm\nroadmap: alpha\ntitle: Alpha\nphases:\n{}dependencies:\n{}",
            list(phases),
            list(deps)
        )
    }

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn roadmap_writes_phases_and_dependencies_as_links() {
        let roadmap = Roadmap {
            project: "fbm".to_string(),
            roadmap: "alpha".to_string(),
            title: "Alpha".to_string(),
            phases: strings(&["phase-1-a", "phase-2-b"]),
            dependencies: Some(strings(&["beta"])),
            priority: None,
            tags: None,
        };
        let yaml = crate::frontmatter::to_string(&roadmap).unwrap();
        assert_eq!(
            yaml,
            roadmap_yaml(
                &["rdm:phase/alpha/phase-1-a", "rdm:phase/alpha/phase-2-b"],
                &["rdm:roadmap/beta"]
            )
        );
    }

    #[test]
    fn roadmap_reads_bare_link_and_mixed_entries_as_the_same_stems_in_order() {
        let expected_phases = strings(&["phase-1-a", "phase-2-b", "phase-3-c"]);
        let expected_deps = Some(strings(&["beta", "gamma"]));
        for (phases, deps) in [
            (
                vec!["phase-1-a", "phase-2-b", "phase-3-c"],
                vec!["beta", "gamma"],
            ),
            (
                vec![
                    "rdm:phase/alpha/phase-1-a",
                    "rdm:phase/alpha/phase-2-b",
                    "rdm:phase/alpha/phase-3-c",
                ],
                vec!["rdm:roadmap/beta", "rdm:roadmap/gamma"],
            ),
            (
                vec![
                    "rdm:phase/alpha/phase-1-a",
                    "phase-2-b",
                    "rdm:phase/alpha/phase-3-c",
                ],
                vec!["beta", "rdm:roadmap/gamma"],
            ),
        ] {
            let yaml = roadmap_yaml(&phases, &deps);
            let roadmap: Roadmap = crate::frontmatter::from_str(&yaml).unwrap();
            assert_eq!(roadmap.phases, expected_phases, "{yaml}");
            assert_eq!(roadmap.dependencies, expected_deps, "{yaml}");
        }
    }

    #[test]
    fn roadmap_keeps_other_rdm_entries_verbatim_through_a_round_trip() {
        let phases = [
            "rdm:phase/other/phase-1-x",
            "rdm:fbm/phase/alpha/phase-1-a",
            "rdm:phase/alpha",
            "rdm:task/some-task",
        ];
        let deps = ["rdm:phase/beta/phase-1-a", "rdm:x", "rdm:roadmap/a/b"];
        let yaml = roadmap_yaml(&phases, &deps);
        let roadmap: Roadmap = crate::frontmatter::from_str(&yaml).unwrap();
        assert_eq!(roadmap.phases, strings(&phases));
        assert_eq!(roadmap.dependencies, Some(strings(&deps)));
        assert_eq!(crate::frontmatter::to_string(&roadmap).unwrap(), yaml);
    }

    #[test]
    fn a_bare_roadmap_reads_the_same_after_it_is_written_as_links() {
        let yaml = roadmap_yaml(&["phase-1-a", "phase-2-b"], &["beta"]);
        let bare: Roadmap = crate::frontmatter::from_str(&yaml).unwrap();
        let written = crate::frontmatter::to_string(&bare).unwrap();
        assert_ne!(written, yaml);
        let again: Roadmap = crate::frontmatter::from_str(&written).unwrap();
        assert_eq!(again, bare);
    }

    #[test]
    fn an_entry_no_link_can_spell_is_written_bare() {
        let roadmap = Roadmap {
            project: "fbm".to_string(),
            roadmap: "alpha".to_string(),
            title: "Alpha".to_string(),
            phases: strings(&["", "a/b"]),
            dependencies: Some(strings(&["x/y"])),
            priority: None,
            tags: None,
        };
        let written = crate::frontmatter::to_string(&roadmap).unwrap();
        let again: Roadmap = crate::frontmatter::from_str(&written).unwrap();
        assert_eq!(again, roadmap);
    }

    #[test]
    fn roadmap_declares_the_same_frontmatter_keys() {
        assert_eq!(
            Roadmap::declared_keys(),
            &[
                "project",
                "roadmap",
                "title",
                "phases",
                "dependencies",
                "priority",
                "tags"
            ]
        );
    }

    #[test]
    fn project_round_trip() {
        let yaml = r#"
name: fbm
title: Fantasy Baseball Manager
"#;
        let project: Project = crate::frontmatter::from_str(yaml).unwrap();
        assert_eq!(project.name, "fbm");
        assert_eq!(project.title, "Fantasy Baseball Manager");

        let serialized = crate::frontmatter::to_string(&project).unwrap();
        let parsed: Project = crate::frontmatter::from_str(&serialized).unwrap();
        assert_eq!(parsed, project);
    }

    #[test]
    fn priority_ordering() {
        assert!(Priority::Critical > Priority::High);
        assert!(Priority::High > Priority::Medium);
        assert!(Priority::Medium > Priority::Low);
        assert!(Priority::Low < Priority::Medium);
    }

    #[test]
    fn naive_date_serializes_as_yyyy_mm_dd() {
        let date = NaiveDate::from_ymd_opt(2026, 3, 14).unwrap();
        let yaml = crate::frontmatter::to_string(&date).unwrap();
        assert_eq!(yaml.trim(), "2026-03-14");
    }

    // -- Review model tests --

    #[test]
    fn review_state_display_from_str_round_trip() {
        let variants = [
            (ReviewState::Draft, "draft"),
            (ReviewState::Submitted, "submitted"),
            (ReviewState::Addressed, "addressed"),
            (ReviewState::Dismissed, "dismissed"),
        ];
        for (variant, expected) in variants {
            assert_eq!(variant.to_string(), expected);
            let parsed: ReviewState = expected.parse().unwrap();
            assert_eq!(parsed, variant);
        }
    }

    #[test]
    fn review_state_is_terminal() {
        assert!(ReviewState::Addressed.is_terminal());
        assert!(ReviewState::Dismissed.is_terminal());
        assert!(!ReviewState::Draft.is_terminal());
        assert!(!ReviewState::Submitted.is_terminal());
    }

    #[test]
    fn review_comment_status_is_terminal() {
        assert!(ReviewCommentStatus::Addressed.is_terminal());
        assert!(ReviewCommentStatus::WontFix.is_terminal());
        assert!(!ReviewCommentStatus::Open.is_terminal());
    }

    #[test]
    fn review_state_from_str_invalid() {
        let err = "pending".parse::<ReviewState>().unwrap_err();
        assert_eq!(
            err.to_string(),
            "invalid review state: 'pending' (expected draft, submitted, addressed, or dismissed)"
        );
    }

    #[test]
    fn review_state_yaml_round_trip() {
        let variants = [
            (ReviewState::Draft, "draft"),
            (ReviewState::Submitted, "submitted"),
            (ReviewState::Addressed, "addressed"),
            (ReviewState::Dismissed, "dismissed"),
        ];
        for (variant, expected_yaml) in variants {
            let yaml = crate::frontmatter::to_string(&variant).unwrap();
            assert_eq!(yaml.trim(), expected_yaml);
            let parsed: ReviewState = crate::frontmatter::from_str(&yaml).unwrap();
            assert_eq!(parsed, variant);
        }
    }

    #[test]
    fn verdict_display_from_str_round_trip() {
        let variants = [
            (Verdict::Approve, "approve"),
            (Verdict::RequestChanges, "request-changes"),
            (Verdict::Comment, "comment"),
        ];
        for (variant, expected) in variants {
            assert_eq!(variant.to_string(), expected);
            let parsed: Verdict = expected.parse().unwrap();
            assert_eq!(parsed, variant);
        }
    }

    #[test]
    fn verdict_from_str_invalid() {
        let err = "reject".parse::<Verdict>().unwrap_err();
        assert_eq!(
            err.to_string(),
            "invalid verdict: 'reject' (expected approve, request-changes, or comment)"
        );
    }

    #[test]
    fn verdict_yaml_round_trip() {
        let variants = [
            (Verdict::Approve, "approve"),
            (Verdict::RequestChanges, "request-changes"),
            (Verdict::Comment, "comment"),
        ];
        for (variant, expected_yaml) in variants {
            let yaml = crate::frontmatter::to_string(&variant).unwrap();
            assert_eq!(yaml.trim(), expected_yaml);
            let parsed: Verdict = crate::frontmatter::from_str(&yaml).unwrap();
            assert_eq!(parsed, variant);
        }
    }

    #[test]
    fn review_comment_status_display_from_str_round_trip() {
        let variants = [
            (ReviewCommentStatus::Open, "open"),
            (ReviewCommentStatus::Addressed, "addressed"),
            (ReviewCommentStatus::WontFix, "wont-fix"),
        ];
        for (variant, expected) in variants {
            assert_eq!(variant.to_string(), expected);
            let parsed: ReviewCommentStatus = expected.parse().unwrap();
            assert_eq!(parsed, variant);
        }
    }

    #[test]
    fn review_comment_status_from_str_invalid() {
        let err = "resolved".parse::<ReviewCommentStatus>().unwrap_err();
        assert_eq!(
            err.to_string(),
            "invalid review comment status: 'resolved' (expected open, addressed, or wont-fix)"
        );
    }

    #[test]
    fn review_comment_status_yaml_round_trip() {
        let variants = [
            (ReviewCommentStatus::Open, "open"),
            (ReviewCommentStatus::Addressed, "addressed"),
            (ReviewCommentStatus::WontFix, "wont-fix"),
        ];
        for (variant, expected_yaml) in variants {
            let yaml = crate::frontmatter::to_string(&variant).unwrap();
            assert_eq!(yaml.trim(), expected_yaml);
            let parsed: ReviewCommentStatus = crate::frontmatter::from_str(&yaml).unwrap();
            assert_eq!(parsed, variant);
        }
    }

    #[test]
    fn comment_doc_round_trip() {
        let yaml = "kind: phase\nstem: phase-1-design\n";
        let doc: CommentDoc = crate::frontmatter::from_str(yaml).unwrap();
        assert_eq!(doc.kind, CommentDocKind::Phase);
        assert_eq!(doc.stem, "phase-1-design");
        let serialized = crate::frontmatter::to_string(&doc).unwrap();
        let parsed: CommentDoc = crate::frontmatter::from_str(&serialized).unwrap();
        assert_eq!(parsed, doc);
    }

    #[test]
    fn review_target_roadmap_round_trip() {
        let target = ReviewTarget::Item(ItemRef::Roadmap {
            roadmap: "auth".to_string(),
        });
        let yaml = crate::frontmatter::to_string(&target).unwrap();
        assert!(yaml.contains("kind: roadmap"));
        assert!(yaml.contains("roadmap: auth"));
        let parsed: ReviewTarget = crate::frontmatter::from_str(&yaml).unwrap();
        assert_eq!(parsed, target);
    }

    #[test]
    fn review_target_phase_round_trip() {
        let target = ReviewTarget::Item(ItemRef::Phase {
            roadmap: "auth".to_string(),
            stem: "phase-1-design".to_string(),
        });
        let yaml = crate::frontmatter::to_string(&target).unwrap();
        assert!(yaml.contains("kind: phase"));
        assert!(yaml.contains("roadmap: auth"));
        assert!(yaml.contains("stem: phase-1-design"));
        let parsed: ReviewTarget = crate::frontmatter::from_str(&yaml).unwrap();
        assert_eq!(parsed, target);
    }

    #[test]
    fn review_target_task_round_trip() {
        let target = ReviewTarget::Item(ItemRef::Task {
            slug: "fix-login".to_string(),
        });
        let yaml = crate::frontmatter::to_string(&target).unwrap();
        assert!(yaml.contains("kind: task"));
        assert!(yaml.contains("slug: fix-login"));
        let parsed: ReviewTarget = crate::frontmatter::from_str(&yaml).unwrap();
        assert_eq!(parsed, target);
    }

    #[test]
    fn review_target_from_str_roadmap() {
        let target: ReviewTarget = "roadmap/auth".parse().unwrap();
        assert_eq!(
            target,
            ReviewTarget::Item(ItemRef::Roadmap {
                roadmap: "auth".to_string()
            })
        );
    }

    #[test]
    fn review_target_from_str_phase_keeps_raw_stem() {
        let target: ReviewTarget = "phase/auth/phase-1-design".parse().unwrap();
        assert_eq!(
            target,
            ReviewTarget::Item(ItemRef::Phase {
                roadmap: "auth".to_string(),
                stem: "phase-1-design".to_string(),
            })
        );
        // A numeric identifier is kept verbatim — resolution is the caller's job.
        let numeric: ReviewTarget = "phase/auth/2".parse().unwrap();
        assert_eq!(
            numeric,
            ReviewTarget::Item(ItemRef::Phase {
                roadmap: "auth".to_string(),
                stem: "2".to_string(),
            })
        );
    }

    #[test]
    fn review_target_from_str_task() {
        let target: ReviewTarget = "task/fix-login".parse().unwrap();
        assert_eq!(
            target,
            ReviewTarget::Item(ItemRef::Task {
                slug: "fix-login".to_string()
            })
        );
    }

    #[test]
    fn review_target_from_str_rejects_malformed() {
        for bad in ["", "bogus/x", "roadmap/", "phase/only-roadmap", "task/a/b"] {
            let err = bad.parse::<ReviewTarget>().unwrap_err();
            assert!(err.to_string().contains("item reference"));
        }
    }

    #[test]
    fn review_target_display_round_trips_item_refs() {
        for label in [
            "roadmap/auth",
            "phase/auth/phase-1-design",
            "task/fix-login",
        ] {
            let target: ReviewTarget = label.parse().unwrap();
            assert_eq!(target.to_string(), label);
            let round_tripped: ReviewTarget = target.to_string().parse().unwrap();
            assert_eq!(round_tripped, target);
        }
    }

    #[test]
    fn project_round_trips_with_source() {
        let doc = crate::document::Document {
            frontmatter: Project {
                name: "acme".to_string(),
                title: "Acme Corp".to_string(),
                source: Some(Source {
                    repo: "https://github.com/acme/repo".to_string(),
                    default_branch: Some("main".to_string()),
                }),
            },
            body: "Body text.\n".to_string(),
            unknown: crate::document::UnknownKeys::default(),
        };
        let rendered = doc.render().unwrap();
        let parsed = crate::document::Document::<Project>::parse(&rendered).unwrap();
        assert_eq!(parsed, doc);
    }

    #[test]
    fn project_round_trips_without_source() {
        let doc = crate::document::Document {
            frontmatter: Project {
                name: "acme".to_string(),
                title: "Acme Corp".to_string(),
                source: None,
            },
            body: "Body text.\n".to_string(),
            unknown: crate::document::UnknownKeys::default(),
        };
        let rendered = doc.render().unwrap();
        assert!(
            !rendered.contains("source:"),
            "expected no source: key, got:\n{rendered}"
        );
        let parsed = crate::document::Document::<Project>::parse(&rendered).unwrap();
        assert_eq!(parsed, doc);
    }

    #[test]
    fn anchor_text_quote_round_trip() {
        let anchor = Anchor::TextQuote {
            quote: "## Acceptance Criteria".to_string(),
            prefix: "right?\n\n".to_string(),
            suffix: "\n\n- [ ] Criterion".to_string(),
        };
        let yaml = crate::frontmatter::to_string(&anchor).unwrap();
        assert!(yaml.contains("anchor_type: text-quote"));
        assert!(yaml.contains("quote:"));
        assert!(yaml.contains("prefix:"));
        assert!(yaml.contains("suffix:"));
        let parsed: Anchor = crate::frontmatter::from_str(&yaml).unwrap();
        assert_eq!(parsed, anchor);
    }

    #[test]
    fn anchor_unknown_type_preserves_raw_yaml() {
        let yaml = "anchor_type: heading-path\nstart: 3\nend: 7\nextra: keep-me\n";
        let parsed: Anchor = crate::frontmatter::from_str(yaml).unwrap();
        match &parsed {
            Anchor::Unknown { anchor_type, raw } => {
                assert_eq!(anchor_type, "heading-path");
                assert_eq!(
                    raw.get("anchor_type").and_then(serde_json::Value::as_str),
                    Some("heading-path")
                );
                assert_eq!(
                    raw.get("start").and_then(serde_json::Value::as_i64),
                    Some(3)
                );
                assert_eq!(raw.get("end").and_then(serde_json::Value::as_i64), Some(7));
                assert_eq!(
                    raw.get("extra").and_then(serde_json::Value::as_str),
                    Some("keep-me")
                );
            }
            other => panic!("expected Anchor::Unknown, got {other:?}"),
        }
        // Serializing an Unknown anchor re-emits the original mapping verbatim.
        let reserialized = crate::frontmatter::to_string(&parsed).unwrap();
        let reparsed: Anchor = crate::frontmatter::from_str(&reserialized).unwrap();
        assert_eq!(reparsed, parsed);
    }

    #[test]
    fn anchor_line_range_round_trip() {
        let anchor = Anchor::LineRange {
            start_line: 3,
            end_line: 4,
            snippet: "third line\nfourth line".to_string(),
        };
        let yaml = crate::frontmatter::to_string(&anchor).unwrap();
        assert!(yaml.contains("anchor_type: line-range"), "{yaml}");
        assert!(yaml.contains("start_line: 3"), "{yaml}");
        assert!(yaml.contains("end_line: 4"), "{yaml}");
        assert_eq!(
            crate::frontmatter::from_str::<Anchor>(&yaml).unwrap(),
            anchor
        );
    }

    #[test]
    fn malformed_line_range_mappings_load_as_unknown_and_round_trip_verbatim() {
        for yaml in [
            // Missing snippet.
            "anchor_type: line-range\nstart_line: 3\nend_line: 4\n",
            // A different (legacy fixture) field shape.
            "anchor_type: line-range\nstart: 3\nend: 7\nextra: keep-me\n",
            // Zero is not a 1-based line.
            "anchor_type: line-range\nstart_line: 0\nend_line: 2\nsnippet: x\n",
            // An inverted range.
            "anchor_type: line-range\nstart_line: 5\nend_line: 3\nsnippet: x\n",
            // A mistyped field.
            "anchor_type: line-range\nstart_line: three\nend_line: 4\nsnippet: x\n",
        ] {
            let parsed: Anchor = crate::frontmatter::from_str(yaml).unwrap();
            match &parsed {
                Anchor::Unknown { anchor_type, raw } => {
                    assert_eq!(anchor_type, "line-range", "{yaml}");
                    let original: serde_json::Value = crate::frontmatter::from_str(yaml).unwrap();
                    assert_eq!(raw, &original, "{yaml}");
                }
                other => panic!("expected Anchor::Unknown for {yaml:?}, got {other:?}"),
            }
            let reserialized = crate::frontmatter::to_string(&parsed).unwrap();
            let original: serde_json::Value = crate::frontmatter::from_str(yaml).unwrap();
            let round: serde_json::Value = crate::frontmatter::from_str(&reserialized).unwrap();
            assert_eq!(round, original, "{yaml}");
        }
    }

    #[test]
    fn line_out_of_range_anchor_state_parses_round_trips_and_degrades() {
        let state: AnchorState = "line-out-of-range".parse().unwrap();
        assert_eq!(state, AnchorState::LineOutOfRange);
        assert!(state.is_degradation());
        let yaml = "id: 1\nstatus: open\nanchor_state: line-out-of-range\nbody: b\n";
        let comment: ReviewComment = crate::frontmatter::from_str(yaml).unwrap();
        assert_eq!(comment.anchor_state, Some(AnchorState::LineOutOfRange));
        let out = crate::frontmatter::to_string(&comment).unwrap();
        assert!(out.contains("anchor_state: line-out-of-range"), "{out}");
    }

    #[test]
    fn anchor_missing_anchor_type_is_error() {
        let yaml = "quote: some text\nprefix: a\nsuffix: b\n";
        let err = crate::frontmatter::from_str::<Anchor>(yaml).unwrap_err();
        assert!(
            err.to_string().contains("anchor_type"),
            "error should mention the missing field, got: {err}"
        );
    }

    #[test]
    fn anchor_non_string_anchor_type_is_type_error_not_missing() {
        let yaml = "anchor_type: 5\nquote: some text\nprefix: a\nsuffix: b\n";
        let err = crate::frontmatter::from_str::<Anchor>(yaml).unwrap_err();
        let msg = err.to_string();
        assert!(
            msg.contains("anchor_type must be a string"),
            "error should say the field has the wrong type, got: {msg}"
        );
        assert!(
            !msg.contains("missing field"),
            "a present-but-mistyped field must not be reported as missing, got: {msg}"
        );
    }

    // --- AC4: the recorded status-model decision, mechanically enforced -----
    //
    // `docs/plan-review-gate-policy.md` records the decision that rdm adds NO
    // `planned` status between `in-progress` and `reviewed` — the plan
    // document's own `PlanStatus` already carries that signal, and a seventh
    // phase status would be a second source of truth for one fact. These two
    // tests are what make that decision cost something to reverse: adopting a
    // new status cannot land silently, it must come with a deliberate edit
    // here and therefore a deliberate revisit of the recorded decision.

    #[test]
    fn phase_status_variants_are_exactly_the_seven_recorded() {
        let all = [
            PhaseStatus::NotStarted,
            PhaseStatus::InProgress,
            PhaseStatus::NeedsReview,
            PhaseStatus::Reviewed,
            PhaseStatus::Done,
            PhaseStatus::Blocked,
            PhaseStatus::WontFix,
        ];
        // Exhaustive match: a new variant fails to compile here first.
        let names: Vec<&str> = all
            .iter()
            .map(|s| match s {
                PhaseStatus::NotStarted => "not-started",
                PhaseStatus::InProgress => "in-progress",
                PhaseStatus::NeedsReview => "needs-review",
                PhaseStatus::Reviewed => "reviewed",
                PhaseStatus::Done => "done",
                PhaseStatus::Blocked => "blocked",
                PhaseStatus::WontFix => "wont-fix",
            })
            .collect();
        assert_eq!(
            names,
            vec![
                "not-started",
                "in-progress",
                "needs-review",
                "reviewed",
                "done",
                "blocked",
                "wont-fix"
            ],
            "the phase status set changed — revisit the recorded `planned`-status \
             decision in docs/plan-review-gate-policy.md before updating this list"
        );
        for (s, name) in all.iter().zip(names.iter()) {
            assert_eq!(s.to_string(), *name);
        }
    }

    #[test]
    fn task_status_variants_are_exactly_the_seven_recorded() {
        let all = [
            TaskStatus::Open,
            TaskStatus::InProgress,
            TaskStatus::NeedsReview,
            TaskStatus::Reviewed,
            TaskStatus::Done,
            TaskStatus::Blocked,
            TaskStatus::WontFix,
        ];
        let names: Vec<&str> = all
            .iter()
            .map(|s| match s {
                TaskStatus::Open => "open",
                TaskStatus::InProgress => "in-progress",
                TaskStatus::NeedsReview => "needs-review",
                TaskStatus::Reviewed => "reviewed",
                TaskStatus::Done => "done",
                TaskStatus::Blocked => "blocked",
                TaskStatus::WontFix => "wont-fix",
            })
            .collect();
        assert_eq!(
            names,
            vec![
                "open",
                "in-progress",
                "needs-review",
                "reviewed",
                "done",
                "blocked",
                "wont-fix"
            ],
            "the task status set changed — revisit the recorded `planned`-status \
             decision in docs/plan-review-gate-policy.md before updating this list"
        );
        for (s, name) in all.iter().zip(names.iter()) {
            assert_eq!(s.to_string(), *name);
        }
    }

    #[test]
    fn run_driver_and_status_display_from_str_round_trip() {
        for d in [RunDriver::Autopilot, RunDriver::DispatchPhase] {
            assert_eq!(d.to_string().parse::<RunDriver>().unwrap(), d);
            let yaml = crate::frontmatter::to_string(&d).unwrap();
            assert_eq!(yaml.trim(), d.to_string());
        }
        for s in [RunStatus::Open, RunStatus::Closed, RunStatus::Abandoned] {
            assert_eq!(s.to_string().parse::<RunStatus>().unwrap(), s);
            let yaml = crate::frontmatter::to_string(&s).unwrap();
            assert_eq!(yaml.trim(), s.to_string());
        }
        assert!("paused".parse::<RunStatus>().is_err());
        assert!("manual".parse::<RunDriver>().is_err());
        assert!(!RunStatus::Open.is_terminal());
        assert!(RunStatus::Closed.is_terminal());
        assert!(RunStatus::Abandoned.is_terminal());
    }

    fn sample_run(target: RunTarget) -> Run {
        Run {
            id: "2026-09-24-1530-a1b2".to_string(),
            project: "rdm".to_string(),
            driver: RunDriver::Autopilot,
            target,
            session_uuid: None,
            args: None,
            status: RunStatus::Open,
            started: DateTime::parse_from_rfc3339("2026-09-24T15:30:12.345Z")
                .unwrap()
                .with_timezone(&Utc),
            ended: None,
            stop_reason: None,
            units: vec![],
        }
    }

    #[test]
    fn run_target_serializes_as_a_single_roadmap_or_task_key() {
        let run = sample_run(RunTarget::Roadmap("auth".to_string()));
        let yaml = crate::frontmatter::to_string(&run).unwrap();
        assert!(yaml.contains("roadmap: auth"), "{yaml}");
        assert!(!yaml.contains("task:"), "{yaml}");
        assert_eq!(crate::frontmatter::from_str::<Run>(&yaml).unwrap(), run);

        let run = sample_run(RunTarget::Task("fix-bug".to_string()));
        let yaml = crate::frontmatter::to_string(&run).unwrap();
        assert!(yaml.contains("task: fix-bug"), "{yaml}");
        assert!(!yaml.contains("roadmap:"), "{yaml}");
        assert_eq!(crate::frontmatter::from_str::<Run>(&yaml).unwrap(), run);
    }

    #[test]
    fn run_timestamps_keep_sub_second_precision() {
        let run = sample_run(RunTarget::Roadmap("auth".to_string()));
        let yaml = crate::frontmatter::to_string(&run).unwrap();
        let back: Run = crate::frontmatter::from_str(&yaml).unwrap();
        assert_eq!(back.started.timestamp_subsec_millis(), 345);
    }

    #[test]
    fn run_and_unit_completeness() {
        let mut run = sample_run(RunTarget::Roadmap("auth".to_string()));
        assert!(!run.is_complete());
        run.status = RunStatus::Abandoned;
        assert!(run.is_complete());
        let mut unit = RunUnit {
            unit: "phase-1-design".to_string(),
            attempt: 1,
            started: run.started,
            ended: None,
            outcome: None,
            rounds: vec![],
        };
        assert!(!unit.is_complete());
        unit.ended = Some(run.started);
        assert!(unit.is_complete());
    }

    #[test]
    fn run_unit_without_rounds_key_deserializes_with_no_rounds() {
        let yaml = "unit: phase-1-design\nattempt: 1\nstarted: 2026-09-24T15:31:00Z\nended: 2026-09-24T15:40:00Z\noutcome: reviewed\n";
        let unit: RunUnit = crate::frontmatter::from_str(yaml).unwrap();
        assert!(unit.rounds.is_empty());
        assert_eq!(unit.outcome.as_deref(), Some("reviewed"));
    }

    #[test]
    fn run_unit_with_no_rounds_omits_the_key_when_serialized() {
        let yaml = "unit: phase-1-design\nattempt: 1\nstarted: 2026-09-24T15:31:00Z\n";
        let unit: RunUnit = crate::frontmatter::from_str(yaml).unwrap();
        let out = crate::frontmatter::to_string(&unit).unwrap();
        let value: serde_json::Value = crate::frontmatter::from_str(&out).unwrap();
        assert!(value.get("rounds").is_none(), "{out}");
        let back: RunUnit = crate::frontmatter::from_str(&out).unwrap();
        assert_eq!(back, unit);
    }

    #[test]
    fn run_round_round_trips_with_and_without_provider() {
        let started = DateTime::parse_from_rfc3339("2026-09-24T15:31:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let unit = RunUnit {
            unit: "phase-1-design".to_string(),
            attempt: 1,
            started,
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
        };
        let out = crate::frontmatter::to_string(&unit).unwrap();
        let back: RunUnit = crate::frontmatter::from_str(&out).unwrap();
        assert_eq!(back, unit);
        let value: serde_json::Value = crate::frontmatter::from_str(&out).unwrap();
        let rounds = value.get("rounds").and_then(|r| r.as_array()).unwrap();
        assert!(rounds[0].get("provider").is_none(), "{out}");
        assert_eq!(
            rounds[1].get("provider").and_then(|p| p.as_str()),
            Some("anthropic")
        );
    }
}
