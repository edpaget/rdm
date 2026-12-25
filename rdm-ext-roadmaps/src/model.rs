//! The roadmap and phase frontmatter: the [`Roadmap`] and [`Phase`]
//! documents, the [`PhaseStatus`] a phase moves through and the
//! [`PHASE_STATUSES`] the phase kind declares.

use std::fmt;
use std::str::FromStr;

use jiff::civil::Date;
use rdm_core::document::DeclaredKeys;
use rdm_core::item_ref::ItemRef;
use rdm_core::model::{Difficulty, GateOverride, ModelTier, ParseError, Priority, StatusNote};
use rdm_kernel::frontmatter::Nested;
use rdm_kernel::kind::{Lifecycle, StatusValue};
use serde::{Deserialize, Serialize};

/// The phase kind's status values, each on the shared [`Lifecycle`]: the
/// kind declares them in its spec, and [`PhaseStatus::lifecycle`] reads them.
pub const PHASE_STATUSES: &[StatusValue] = &[
    StatusValue {
        value: "not-started",
        stage: Lifecycle::Pending,
    },
    StatusValue {
        value: "in-progress",
        stage: Lifecycle::InProgress,
    },
    StatusValue {
        value: "needs-review",
        stage: Lifecycle::NeedsReview,
    },
    StatusValue {
        value: "reviewed",
        stage: Lifecycle::Reviewed,
    },
    StatusValue {
        value: "done",
        stage: Lifecycle::Done,
    },
    StatusValue {
        value: "blocked",
        stage: Lifecycle::Blocked,
    },
    StatusValue {
        value: "wont-fix",
        stage: Lifecycle::WontFix,
    },
];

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

    /// The status's stage on the shared [`Lifecycle`], as [`PHASE_STATUSES`] declares it.
    #[must_use]
    pub fn lifecycle(&self) -> Lifecycle {
        let value = self.to_string();
        PHASE_STATUSES
            .iter()
            .find(|status| status.value == value)
            .map(|status| status.stage)
            .expect("PHASE_STATUSES declares every phase status")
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
    #[serde(
        default,
        deserialize_with = "rdm_core::model::calendar_date::option::deserialize",
        skip_serializing_if = "Option::is_none"
    )]
    pub completed: Option<Date>,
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
    /// the roadmaps extension's `update_phase` `started_head` argument (the
    /// CLI's `phase update --start-commit <sha>`) — no status transition
    /// sets this field as a side effect. A second write against a phase that
    /// already has a recorded value is rejected (the roadmaps extension's
    /// `StartHeadAlreadyRecorded`) rather than
    /// silently overwriting or skipping it; the existing value is left
    /// untouched. In practice, the `rdm-dispatch-phase` skill records this
    /// from its already-pinned checkout head immediately before the phase's
    /// first implementer dispatch.
    /// Unlike [`Phase::review_sha`] (re-stamped on every `needs-review`
    /// transition), this field records where the phase's own work *began*,
    /// so `rdm review source` (`rdm_ext_worktrees::source`) can default a phase's
    /// review `base` to it rather than to the merge-base with the default
    /// branch — scoping the review to this phase's own commits in a shared
    /// roadmap worktree. See
    /// `docs/specs/review/review-source.md#choosing-the-base`.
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
        rdm_kernel::frontmatter::struct_fields::<Self>()
    }

    fn nested() -> &'static [Nested] {
        &[GateOverride::NESTED]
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
    match ItemRef::from_uri(&entry) {
        Some(ItemRef::Phase { roadmap: r, stem }) if r == roadmap => stem,
        _ => entry,
    }
}

/// The bare slug a `dependencies` entry names; an entry that is not a
/// roadmap link is returned unchanged.
fn dependency_entry_from_disk(entry: String) -> String {
    if !entry.starts_with("rdm:") {
        return entry;
    }
    match ItemRef::from_uri(&entry) {
        Some(ItemRef::Roadmap { roadmap }) => roadmap,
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
        rdm_kernel::frontmatter::struct_fields::<Self>()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn each_status_reads_its_declared_stage_and_keeps_its_spelling() {
        let phases = [
            (PhaseStatus::NotStarted, Lifecycle::Pending),
            (PhaseStatus::InProgress, Lifecycle::InProgress),
            (PhaseStatus::NeedsReview, Lifecycle::NeedsReview),
            (PhaseStatus::Reviewed, Lifecycle::Reviewed),
            (PhaseStatus::Done, Lifecycle::Done),
            (PhaseStatus::Blocked, Lifecycle::Blocked),
            (PhaseStatus::WontFix, Lifecycle::WontFix),
        ];
        for ((status, stage), declared) in phases.iter().zip(PHASE_STATUSES) {
            assert_eq!(status.lifecycle(), *stage);
            assert_eq!(declared.value, status.to_string());
            assert_eq!(status.is_terminal(), stage.is_terminal());
        }
        assert_eq!(PHASE_STATUSES.len(), phases.len());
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
    fn phase_status_is_terminal() {
        assert!(PhaseStatus::Done.is_terminal());
        assert!(PhaseStatus::WontFix.is_terminal());
        assert!(!PhaseStatus::NotStarted.is_terminal());
        assert!(!PhaseStatus::InProgress.is_terminal());
        assert!(!PhaseStatus::Blocked.is_terminal());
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
            let yaml = rdm_kernel::frontmatter::to_string(&variant).unwrap();
            assert_eq!(yaml.trim(), expected_yaml);
            let parsed: PhaseStatus = rdm_kernel::frontmatter::from_frontmatter(&yaml).unwrap();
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
        let phase: Phase = rdm_kernel::frontmatter::from_frontmatter(yaml).unwrap();
        assert_eq!(phase.phase, 1);
        assert_eq!(phase.title, "Core valuation layer");
        assert_eq!(phase.status, PhaseStatus::Done);
        assert_eq!(phase.completed, Some(date(2026, 3, 13)));
        assert_eq!(phase.commit, Some("abc123def456".to_string()));
    }

    #[test]
    fn phase_number_in_quotes_is_the_number() {
        let yaml = "phase: \"2\"\ntitle: \"2\"\nstatus: not-started\n";
        let phase: Phase = rdm_kernel::frontmatter::from_frontmatter(yaml).unwrap();
        assert_eq!(phase.phase, 2);
        assert_eq!(phase.title, "2");
    }

    #[test]
    fn phase_deserialize_missing_completed() {
        let yaml = r#"
phase: 2
title: Keeper service threading
status: not-started
"#;
        let phase: Phase = rdm_kernel::frontmatter::from_frontmatter(yaml).unwrap();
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
        let phase: Phase = rdm_kernel::frontmatter::from_frontmatter(yaml).unwrap();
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
        let yaml = rdm_kernel::frontmatter::to_string(&phase).unwrap();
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
        let yaml = rdm_kernel::frontmatter::to_string(&phase).unwrap();
        assert!(yaml.contains("difficulty: hard"));
        assert!(yaml.contains("model: large"));
        let parsed: Phase = rdm_kernel::frontmatter::from_frontmatter(&yaml).unwrap();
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
        let yaml = rdm_kernel::frontmatter::to_string(&phase).unwrap();
        assert!(yaml.contains("blocked_reason: ambiguous acceptance criterion"));
        let parsed: Phase = rdm_kernel::frontmatter::from_frontmatter(&yaml).unwrap();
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
        let phase: Phase = rdm_kernel::frontmatter::from_frontmatter(yaml).unwrap();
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
        let yaml = rdm_kernel::frontmatter::to_string(&phase).unwrap();
        assert!(yaml.contains("started_head: deadbeefcafe"));
        let parsed: Phase = rdm_kernel::frontmatter::from_frontmatter(&yaml).unwrap();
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
        let phase: Phase = rdm_kernel::frontmatter::from_frontmatter(yaml).unwrap();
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
        let phase: Phase = rdm_kernel::frontmatter::from_frontmatter(yaml).unwrap();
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
        let roadmap: Roadmap = rdm_kernel::frontmatter::from_frontmatter(yaml).unwrap();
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
        let roadmap: Roadmap = rdm_kernel::frontmatter::from_frontmatter(yaml).unwrap();
        assert_eq!(roadmap.tags, None);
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
        let roadmap: Roadmap = rdm_kernel::frontmatter::from_frontmatter(yaml).unwrap();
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
        let roadmap: Roadmap = rdm_kernel::frontmatter::from_frontmatter(yaml).unwrap();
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
        let roadmap: Roadmap = rdm_kernel::frontmatter::from_frontmatter(yaml).unwrap();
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
        let roadmap: Roadmap = rdm_kernel::frontmatter::from_frontmatter(yaml).unwrap();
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
        let yaml = rdm_kernel::frontmatter::to_string(&roadmap).unwrap();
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
        let yaml = rdm_kernel::frontmatter::to_string(&roadmap).unwrap();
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
        let yaml = rdm_kernel::frontmatter::to_string(&roadmap).unwrap();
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
            let roadmap: Roadmap = rdm_kernel::frontmatter::from_frontmatter(&yaml).unwrap();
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
        let roadmap: Roadmap = rdm_kernel::frontmatter::from_frontmatter(&yaml).unwrap();
        assert_eq!(roadmap.phases, strings(&phases));
        assert_eq!(roadmap.dependencies, Some(strings(&deps)));
        assert_eq!(rdm_kernel::frontmatter::to_string(&roadmap).unwrap(), yaml);
    }

    #[test]
    fn a_bare_roadmap_reads_the_same_after_it_is_written_as_links() {
        let yaml = roadmap_yaml(&["phase-1-a", "phase-2-b"], &["beta"]);
        let bare: Roadmap = rdm_kernel::frontmatter::from_frontmatter(&yaml).unwrap();
        let written = rdm_kernel::frontmatter::to_string(&bare).unwrap();
        assert_ne!(written, yaml);
        let again: Roadmap = rdm_kernel::frontmatter::from_frontmatter(&written).unwrap();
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
        let written = rdm_kernel::frontmatter::to_string(&roadmap).unwrap();
        let again: Roadmap = rdm_kernel::frontmatter::from_frontmatter(&written).unwrap();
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

    // --- AC4: the recorded status-model decision, mechanically enforced -----
    //
    // `docs/decisions/no-planned-status.md` records the decision that rdm adds NO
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
             decision in docs/decisions/no-planned-status.md before updating this list"
        );
        for (s, name) in all.iter().zip(names.iter()) {
            assert_eq!(s.to_string(), *name);
        }
    }
}
