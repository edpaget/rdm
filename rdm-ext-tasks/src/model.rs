//! The task kind's typed view: the frontmatter of a task file
//! ([`Task`]) and its status ([`TaskStatus`]), with the status values the
//! task kind declares ([`TASK_STATUSES`]).

use std::fmt;
use std::str::FromStr;

use jiff::civil::Date;
use rdm_core::document::DeclaredKeys;
use rdm_core::model::{GateOverride, ParseError, Priority, StatusNote};
use rdm_kernel::frontmatter::Nested;
use rdm_kernel::kind::{Lifecycle, StatusValue};
use serde::{Deserialize, Serialize};

/// The task kind's status values, each on the shared [`Lifecycle`]: the
/// kind declares them in its spec, and [`TaskStatus::lifecycle`] reads them.
pub const TASK_STATUSES: &[StatusValue] = &[
    StatusValue {
        value: "open",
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
    /// the roadmaps extension's `PhaseStatus::is_terminal`.
    #[must_use]
    pub fn is_terminal(&self) -> bool {
        matches!(self, TaskStatus::Done | TaskStatus::WontFix)
    }

    /// The status's stage on the shared [`Lifecycle`], as [`TASK_STATUSES`] declares it.
    #[must_use]
    pub fn lifecycle(&self) -> Lifecycle {
        let value = self.to_string();
        TASK_STATUSES
            .iter()
            .find(|status| status.value == value)
            .map(|status| status.stage)
            .expect("TASK_STATUSES declares every task status")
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
    #[serde(deserialize_with = "rdm_core::model::calendar_date::deserialize")]
    pub created: Date,
    /// Optional tags for categorization.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
    /// The deviations this task stands for, so that each is filed once.
    /// Opaque text, compared exactly.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fingerprints: Option<Vec<String>>,
    /// Date the task was completed.
    #[serde(
        default,
        deserialize_with = "rdm_core::model::calendar_date::option::deserialize",
        skip_serializing_if = "Option::is_none"
    )]
    pub completed: Option<Date>,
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
    /// began. Write-once, mirroring the roadmaps extension's `Phase::started_head` exactly: set
    /// only by an explicit commit SHA passed to
    /// the tasks extension's `update_task` as its `started_head` argument
    /// (the CLI's `task update --start-commit <sha>`), never by a status
    /// transition, and a second write against a task that already has a
    /// recorded value is rejected (the tasks extension's
    /// `StartHeadAlreadyRecorded`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_head: Option<String>,
    /// Reason the task was closed (a retire/supersede note), if any.
    ///
    /// Recorded when a task is retired — for example marked
    /// [`TaskStatus::WontFix`] via `task update --reason`, or closed as a merge
    /// source with a `superseded by task/<survivor>` pointer. Mirrors
    /// the roadmaps extension's `Phase::blocked_reason`: it is preserved across status changes until
    /// explicitly cleared, so reopening a task never loses why it was retired.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub close_reason: Option<String>,
    /// An operator's recorded bypass of the `reviewed` transition gate, if
    /// one authorized this task's current `reviewed` status. Mirrors
    /// the roadmaps extension's `Phase::gate_override`, including the skip-when-absent serialization.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gate_override: Option<GateOverride>,
}

impl DeclaredKeys for Task {
    fn declared_keys() -> &'static [&'static str] {
        rdm_kernel::frontmatter::struct_fields::<Self>()
    }

    fn nested() -> &'static [Nested] {
        &[GateOverride::NESTED]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;
    use rdm_kernel::frontmatter::{from_frontmatter as from_str, to_string};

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
            let yaml = to_string(&variant).unwrap();
            assert_eq!(yaml.trim(), expected_yaml);
            let parsed: TaskStatus = from_str(&yaml).unwrap();
            assert_eq!(parsed, variant);
        }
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
        let task: Task = from_str(yaml).unwrap();
        assert_eq!(task.project, "fbm");
        assert_eq!(task.status, TaskStatus::Open);
        assert_eq!(task.priority, Priority::High);
        assert_eq!(task.created, date(2026, 3, 14));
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
        let task: Task = from_str(yaml).unwrap();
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
        let task: Task = from_str(yaml).unwrap();
        assert_eq!(task.started_head, None);
    }

    #[test]
    fn task_round_trips_started_head() {
        let task = Task {
            project: "fbm".to_string(),
            title: "In-progress task".to_string(),
            status: TaskStatus::InProgress,
            priority: Priority::Low,
            created: date(2026, 1, 1),
            tags: None,
            fingerprints: None,
            completed: None,
            commit: None,
            review_sha: None,
            review_branch: None,
            started_head: Some("deadbeefcafe".to_string()),
            close_reason: None,
            gate_override: None,
        };
        let yaml = to_string(&task).unwrap();
        assert!(yaml.contains("started_head: deadbeefcafe"));
        let parsed: Task = from_str(&yaml).unwrap();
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
            created: date(2026, 1, 1),
            tags: None,
            fingerprints: None,
            completed: None,
            commit: None,
            review_sha: None,
            review_branch: None,
            started_head: None,
            close_reason: Some("superseded by task/survivor".to_string()),
            gate_override: None,
        };
        let yaml = to_string(&task).unwrap();
        assert!(yaml.contains("close_reason: superseded by task/survivor"));
        let parsed: Task = from_str(&yaml).unwrap();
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
        let yaml = to_string(&task).unwrap();
        assert!(!yaml.contains("close_reason"));
        let parsed: Task = from_str(&yaml).unwrap();
        assert_eq!(parsed.close_reason, None);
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
             decision in docs/decisions/no-planned-status.md before updating this list"
        );
        for (s, name) in all.iter().zip(names.iter()) {
            assert_eq!(s.to_string(), *name);
        }
    }

    #[test]
    fn each_status_reads_its_declared_stage_and_keeps_its_spelling() {
        let tasks = [
            (TaskStatus::Open, Lifecycle::Pending),
            (TaskStatus::InProgress, Lifecycle::InProgress),
            (TaskStatus::NeedsReview, Lifecycle::NeedsReview),
            (TaskStatus::Reviewed, Lifecycle::Reviewed),
            (TaskStatus::Done, Lifecycle::Done),
            (TaskStatus::Blocked, Lifecycle::Blocked),
            (TaskStatus::WontFix, Lifecycle::WontFix),
        ];
        for ((status, stage), declared) in tasks.iter().zip(TASK_STATUSES) {
            assert_eq!(status.lifecycle(), *stage);
            assert_eq!(declared.value, status.to_string());
            assert_eq!(status.is_terminal(), stage.is_terminal());
        }
        assert_eq!(TASK_STATUSES.len(), tasks.len());
    }
}
