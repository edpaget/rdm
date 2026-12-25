//! Task JSON: what `rdm task show`/`rdm task list --format json` print
//! ([`TaskJson`], [`TaskSummaryJson`]), what `rdm task create --fingerprint`
//! prints ([`FilingJson`]) and the record `task.get` and
//! `task.records` return to other extensions ([`TaskRecordJson`]).
//!
//! The plan back-reference a task embeds, [`PlanRefJson`], stays in
//! `rdm_core::json`, because phase output embeds it too.

use crate::filing::{Carrier, Filing};
use crate::model::{Task, TaskStatus};
use jiff::civil::Date;
use rdm_core::document::Document;
use rdm_core::item_ref::{ItemKind, ItemRef};
use rdm_core::json::{PlanRefJson, refs};
use rdm_core::model::{GateOverride, Priority, ReviewTarget};
use rdm_kernel::kind::Lifecycle;
use serde::Serialize;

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
    pub created: Date,
    /// Tags for categorization.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
    /// The deviations the task stands for.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fingerprints: Option<Vec<String>>,
    /// Date the task was completed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub completed: Option<Date>,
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
    pub created: Date,
    /// Tags for categorization.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
    /// The deviations the task stands for.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fingerprints: Option<Vec<String>>,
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
        fingerprints: fm.fingerprints.clone(),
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
        fingerprints: fm.fingerprints.clone(),
    }
}

/// What `task create --fingerprint` prints: whether a task was created, under
/// `outcome` (`created` or `exists`), and which tasks carry the fingerprints.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "outcome", rename_all = "kebab-case")]
pub enum FilingJson {
    /// A task was created: its own keys, as `task show` prints them.
    Created {
        /// The new task.
        #[serde(flatten)]
        task: Box<TaskJson>,
        /// The `done` tasks that carry one of the fingerprints.
        earlier: Vec<CarrierJson>,
    },
    /// No task was created, because at least one fingerprint is known.
    Exists {
        /// The project that was searched.
        project: String,
        /// The tasks that carry one of the fingerprints and are not `done`.
        tasks: Vec<CarrierJson>,
        /// The given fingerprints that one of them carries.
        known: Vec<String>,
        /// The other given fingerprints.
        unknown: Vec<String>,
    },
}

/// A task that carries some of the given fingerprints.
#[derive(Debug, Clone, Serialize)]
pub struct CarrierJson {
    /// Task slug.
    pub slug: String,
    /// The item reference (`task/<slug>`).
    #[serde(rename = "ref")]
    pub item_ref: String,
    /// Human-readable title.
    pub title: String,
    /// Current status.
    pub status: TaskStatus,
    /// The given fingerprints it carries.
    pub fingerprints: Vec<String>,
}

impl From<&Carrier> for CarrierJson {
    fn from(carrier: &Carrier) -> CarrierJson {
        let item = ItemRef::Task {
            slug: carrier.slug.clone(),
        };
        CarrierJson {
            slug: carrier.slug.clone(),
            item_ref: refs(&ReviewTarget::Item(item)).0,
            title: carrier.title.clone(),
            status: carrier.status,
            fingerprints: carrier.fingerprints.clone(),
        }
    }
}

/// What filing task `slug` in `project` did.
#[must_use]
pub fn filing_to_json(project: &str, slug: &str, filing: &Filing) -> FilingJson {
    let tasks = |carriers: &[Carrier]| carriers.iter().map(CarrierJson::from).collect();
    match filing {
        Filing::Created { doc, earlier } => FilingJson::Created {
            task: Box::new(task_to_json(slug, doc, None)),
            earlier: tasks(earlier),
        },
        Filing::Exists {
            carriers,
            known,
            unknown,
        } => FilingJson::Exists {
            project: project.to_string(),
            tasks: tasks(carriers),
            known: known.clone(),
            unknown: unknown.clone(),
        },
    }
}

/// One task as another extension reads it (`task.get`, `task.records`):
/// what `task show --format json` prints of the task itself — without the
/// plans implementing it — plus the review stamp, when one is set.
#[derive(Debug, Clone, Serialize)]
pub struct TaskRecordJson {
    /// The task as `task show --format json` prints it, with no plans.
    #[serde(flatten)]
    pub task: TaskJson,
    /// The source HEAD stamped when the task entered `needs-review`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub review_sha: Option<String>,
    /// The branch stamped when the task entered `needs-review`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub review_branch: Option<String>,
    /// The stage the task's status stands for, as the task kind declares it.
    pub lifecycle: Lifecycle,
}

/// The record of task `slug`.
#[must_use]
pub fn task_record_to_json(slug: &str, doc: &Document<Task>) -> TaskRecordJson {
    TaskRecordJson {
        task: task_to_json(slug, doc, None),
        review_sha: doc.frontmatter.review_sha.clone(),
        review_branch: doc.frontmatter.review_branch.clone(),
        lifecycle: doc.frontmatter.status.lifecycle(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    fn make_task_doc(slug: &str, project: &str) -> Document<Task> {
        Document {
            frontmatter: Task {
                project: project.to_string(),
                title: format!("Task {slug}"),
                status: TaskStatus::Open,
                priority: Priority::Medium,
                created: date(2026, 3, 15),
                tags: None,
                fingerprints: None,
                completed: None,
                commit: None,
                review_sha: None,
                review_branch: None,
                started_head: None,
                close_reason: None,
                gate_override: None,
            },
            body: String::new(),
            unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
        }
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
    fn optional_fields_skipped_when_none() {
        let doc = make_task_doc("t", "p");
        let json = task_to_json("t", &doc, None);
        let serialized = serde_json::to_string(&json).unwrap();
        assert!(!serialized.contains("tags"));
    }

    #[test]
    fn fingerprints_are_in_the_detail_and_the_summary_when_a_task_has_them() {
        let mut doc = make_task_doc("t", "p");
        let values = |doc: &Document<Task>| {
            [
                serde_json::to_value(task_to_json("t", doc, None)).unwrap(),
                serde_json::to_value(task_summary_to_json("t", doc)).unwrap(),
                serde_json::to_value(task_record_to_json("t", doc)).unwrap(),
            ]
        };
        for value in values(&doc) {
            assert!(value.get("fingerprints").is_none(), "{value}");
        }
        doc.frontmatter.fingerprints = Some(vec!["R-1:src/a.rs:f".to_string()]);
        for value in values(&doc) {
            assert_eq!(value["fingerprints"][0], "R-1:src/a.rs:f", "{value}");
        }
    }

    #[test]
    fn item_json_carries_ref_and_review_ref() {
        let task_doc = make_task_doc("fix-bug", "acme");
        let tj = task_to_json("fix-bug", &task_doc, None);
        assert_eq!(
            (tj.item_ref.as_str(), tj.review_ref.as_str()),
            ("task/fix-bug", "task/fix-bug")
        );
        let tsj = task_summary_to_json("fix-bug", &task_doc);
        assert_eq!(tsj.item_ref, "task/fix-bug");
    }
}
