//! The `task` kind's declaration: what [`TasksExtension`](crate::TasksExtension)
//! registers on its host, and where a task file lives.

use std::sync::LazyLock;

use rdm_core::document::DeclaredKeys;
use rdm_core::model::StatusNote;
use rdm_core::vocabulary::ACTIVE;
use rdm_core::vocabulary::TASK;
use rdm_kernel::describe::{EntityInfo, FieldInfo};
use rdm_kernel::error::ViewError;
use rdm_kernel::kind::{KindHooks, KindRegistry, KindSpec, Layout, Roles};
use rdm_kernel::store::RelPath;

use crate::model::{TASK_STATUSES, Task, TaskStatus};

/// The task kind: one layout, `projects/{project}/tasks/{task}.md`, a title,
/// a status on the shared lifecycle ([`TASK_STATUSES`]) and a commit role.
/// Its view check reads a document as a [`Task`].
///
/// It declares no `missing` hook: a missing task reached by reference is a
/// missing document (`document not found: task/<slug>`). The task readers in
/// [`io`](crate::io) still raise [`Error::TaskNotFound`](crate::Error::TaskNotFound).
///
/// # Examples
///
/// ```
/// use rdm_kernel::kind::KindRegistry;
///
/// let mut kinds = KindRegistry::new();
/// kinds.register(rdm_ext_tasks::kind::TASK_KIND).unwrap();
/// let at = kinds.classify("projects/p/tasks/fix-login.md").unwrap();
/// assert_eq!(at.label(), "task/fix-login");
/// ```
pub const TASK_KIND: KindSpec = KindSpec {
    name: TASK,
    id: "{task}",
    layouts: &[Layout {
        name: ACTIVE,
        template: "projects/{project}/tasks/{task}.md",
    }],
    aliases: &[],
    roles: Roles {
        title: Some("title"),
        status: Some("status"),
        searchable: true,
        ref_keys: &["slug"],
        commit: Some("commit"),
        statuses: TASK_STATUSES,
    },
    references: &[],
    view_check: Some(task_check),
    hooks: KindHooks {
        describe: Some(task_entity),
        declared_keys: Some(<Task as DeclaredKeys>::declared_keys),
        ..KindHooks::NONE
    },
    parts: None,
};

/// The task's entry in `rdm describe`: the task kind's
/// [`describe`](rdm_kernel::kind::KindHooks::describe) hook.
#[must_use]
pub fn task_entity() -> EntityInfo {
    EntityInfo {
        name: "task",
        description: "A standalone work item tracked by status and priority.",
        fields: vec![
            FieldInfo {
                name: "project",
                type_name: "string",
                required: true,
                enum_values: &[],
                description: "Project this task belongs to.",
                ..FieldInfo::default()
            },
            FieldInfo {
                name: "title",
                type_name: "string",
                required: true,
                enum_values: &[],
                description: "Human-readable title.",
                ..FieldInfo::default()
            },
            FieldInfo {
                name: "status",
                type_name: "enum",
                required: true,
                enum_values: &[
                    "open",
                    "in-progress",
                    "needs-review",
                    "reviewed",
                    "done",
                    "blocked",
                    "wont-fix",
                ],
                description: "Current status.",
                ..FieldInfo::default()
            }
            .with_status_metadata(|s: &TaskStatus| {
                (s.is_terminal(), s.note().map(StatusNote::flag))
            }),
            FieldInfo {
                name: "priority",
                type_name: "enum",
                required: true,
                enum_values: &["low", "medium", "high", "critical"],
                description: "Priority level.",
                ..FieldInfo::default()
            },
            FieldInfo {
                name: "created",
                type_name: "date (YYYY-MM-DD)",
                required: true,
                enum_values: &[],
                description: "Date the task was created.",
                ..FieldInfo::default()
            },
            FieldInfo {
                name: "tags",
                type_name: "list of strings",
                required: false,
                enum_values: &[],
                description: "Optional tags for categorization.",
                ..FieldInfo::default()
            },
            FieldInfo {
                name: "fingerprints",
                type_name: "list of strings",
                required: false,
                enum_values: &[],
                description: "The deviations this task stands for, so that each is filed once.",
                ..FieldInfo::default()
            },
            FieldInfo {
                name: "completed",
                type_name: "date (YYYY-MM-DD)",
                required: false,
                enum_values: &[],
                description: "Date the task was completed.",
                ..FieldInfo::default()
            },
            FieldInfo {
                name: "commit",
                type_name: "string",
                required: false,
                enum_values: &[],
                description: "Git commit SHA that completed this task.",
                ..FieldInfo::default()
            },
            FieldInfo {
                name: "close_reason",
                type_name: "string",
                required: false,
                enum_values: &[],
                description: "Reason the task was closed (a retire/supersede note), if any.",
                ..FieldInfo::default()
            },
            FieldInfo {
                name: "gate_override",
                type_name: "object",
                required: false,
                enum_values: &[],
                description: "An operator's recorded bypass of the reviewed transition gate (reason, actor, date), if one authorized this task's current status.",
                ..FieldInfo::default()
            },
        ],
    }
}

/// Parses `text`, stored at `path`, as a task. A refusal carries the error
/// loading the task would raise.
fn task_check(path: &RelPath, text: &str) -> Result<(), ViewError> {
    rdm_core::io::parse_stored::<Task>(path, text)
        .map(drop)
        .map_err(ViewError::new)
}

/// A registry of the task kind alone: where this crate's own functions find
/// task files, whatever else the host registers.
///
/// # Panics
///
/// Only if [`TASK_KIND`] is malformed, which every test of this crate rules
/// out.
pub(crate) fn registry() -> &'static KindRegistry {
    static REGISTRY: LazyLock<KindRegistry> = LazyLock::new(|| {
        let mut registry = KindRegistry::new();
        registry
            .register(TASK_KIND)
            .expect("the task kind's spec is well formed");
        registry
    });
    &REGISTRY
}

/// Where task `slug` of `project` lives: `projects/{project}/tasks/{slug}.md`.
///
/// # Panics
///
/// Panics if `project` or `slug` is not a single path segment.
///
/// # Examples
///
/// ```
/// assert_eq!(
///     rdm_ext_tasks::kind::task_path("p", "fix-login").as_str(),
///     "projects/p/tasks/fix-login.md"
/// );
/// ```
#[must_use]
pub fn task_path(project: &str, slug: &str) -> RelPath {
    registry()
        .path(TASK, ACTIVE, &[("project", project), ("task", slug)])
        .expect("a task path is a valid path")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    /// The field `name` of `entity`.
    fn field(entity: &EntityInfo, name: &str) -> FieldInfo {
        entity
            .fields
            .iter()
            .find(|f| f.name == name)
            .unwrap_or_else(|| panic!("{} describes {name}", entity.name))
            .clone()
    }

    /// Asserts that the field names [`task_entity`] describes match the keys
    /// serde produces when serializing `sample`.
    fn assert_fields_match(sample: &Task) {
        let value = serde_json::to_value(sample).expect("sample should serialize");
        let serde_keys: HashSet<&str> = value
            .as_object()
            .expect("sample should serialize to a mapping")
            .keys()
            .map(String::as_str)
            .collect();
        let describe_keys: HashSet<&str> = task_entity()
            .fields
            .iter()
            .map(|f| f.name)
            .filter(|name| !name.contains('.'))
            .collect();
        assert_eq!(serde_keys, describe_keys);
    }

    /// Asserts `field`'s enum values are exactly `variants` (as strings), its
    /// `terminal_values` exactly the terminal ones, and its `value_flags`
    /// exactly the ones with a note.
    fn assert_status_metadata(
        field: &FieldInfo,
        variants: &[TaskStatus],
        meta: impl Fn(&TaskStatus) -> (bool, Option<StatusNote>),
    ) {
        let names: Vec<String> = variants.iter().map(ToString::to_string).collect();
        assert_eq!(field.enum_values, names.as_slice(), "{}", field.name);
        let terminal: Vec<String> = variants
            .iter()
            .filter(|s| meta(s).0)
            .map(ToString::to_string)
            .collect();
        assert_eq!(field.terminal_values, terminal, "{}", field.name);
        let flags: Vec<(String, &str)> = variants
            .iter()
            .filter_map(|s| meta(s).1.map(|n| (s.to_string(), n.flag())))
            .collect();
        let got: Vec<(String, &str)> = field
            .value_flags
            .iter()
            .map(|vf| (vf.value.to_string(), vf.flag))
            .collect();
        assert_eq!(got, flags, "{}", field.name);
    }

    #[test]
    fn drift_task() {
        let sample = Task {
            project: "test".to_string(),
            title: "Test Task".to_string(),
            status: TaskStatus::Open,
            priority: rdm_core::model::Priority::High,
            created: jiff::civil::date(2026, 1, 1),
            tags: Some(vec!["tag1".to_string()]),
            fingerprints: Some(vec!["RULE-1:src/a.rs:f".to_string()]),
            completed: Some(jiff::civil::date(2026, 1, 2)),
            commit: Some("abc123".to_string()),
            review_sha: None,
            review_branch: None,
            started_head: None,
            close_reason: Some("superseded by task/other".to_string()),
            gate_override: Some(rdm_core::model::GateOverride {
                reason: "operator: hotfix".to_string(),
                actor: "alice".to_string(),
                at: jiff::civil::date(2026, 9, 13),
            }),
        };
        assert_fields_match(&sample);
    }

    #[test]
    fn task_status_metadata_matches_the_status_type() {
        use crate::model::TaskStatus as S;
        let _ = |s: S| match s {
            S::Open
            | S::InProgress
            | S::NeedsReview
            | S::Reviewed
            | S::Done
            | S::Blocked
            | S::WontFix => {}
        };
        let all = [
            S::Open,
            S::InProgress,
            S::NeedsReview,
            S::Reviewed,
            S::Done,
            S::Blocked,
            S::WontFix,
        ];
        let f = field(&task_entity(), "status");
        assert_status_metadata(&f, &all, |s| (s.is_terminal(), s.note()));
    }

    #[test]
    fn the_task_entry_describes_its_status_and_priority() {
        let entity = task_entity();
        assert_eq!(entity.name, "task");
        let status = field(&entity, "status");
        assert_eq!(
            status.enum_values,
            [
                "open",
                "in-progress",
                "needs-review",
                "reviewed",
                "done",
                "blocked",
                "wont-fix"
            ]
        );
        assert_eq!(status.terminal_values, ["done", "wont-fix"]);
        let flags: Vec<(&str, &str)> = status
            .value_flags
            .iter()
            .map(|vf| (vf.value, vf.flag))
            .collect();
        assert_eq!(flags, [("blocked", "reason"), ("wont-fix", "reason")]);
        field(&entity, "priority");
    }
}
