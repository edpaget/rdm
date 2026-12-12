#![warn(missing_docs)]
//! rdm-ext-tasks: rdm's built-in `tasks` extension.
//!
//! It offers the task commands that print JSON as host operations —
//! `task.list`, `task.show`, `task.history` and `task.create` — by
//! wrapping the existing `rdm_core` functions without moving them. Each
//! operation runs those functions over a [`HostStore`], so every read and
//! write goes through the host, and returns the same `rdm_core::json`
//! value the matching `rdm task … --format json` command prints.
//!
//! The crate depends on `rdm-host` and `rdm-core`, and on no other
//! extension crate. The `rdm` binary compiles it in behind its default
//! `ext-tasks` cargo feature.

use std::collections::BTreeMap;
use std::str::FromStr;

use rdm_core::error::Error as CoreError;
use rdm_core::item_ref::ItemRef;
use rdm_core::json;
use rdm_core::model::{Priority, TaskStatusFilter};
use rdm_core::ops::task::{CreateTask, TaskFilter};
use rdm_host::semver::{Version, VersionReq};
use rdm_host::{
    AdapterHints, ErrorClass, Extension, ExtensionError, Host, HostStore, Manifest, OperationSpec,
};
use serde::Deserialize;
use serde_json::{Value, json};

/// The built-in `tasks` extension.
#[derive(Debug, Default)]
pub struct TasksExtension;

impl TasksExtension {
    /// The extension's name.
    pub const NAME: &'static str = "tasks";

    /// The extension.
    #[must_use]
    pub fn new() -> TasksExtension {
        TasksExtension
    }
}

const STATUSES: &[&str] = &[
    "open",
    "in-progress",
    "needs-review",
    "reviewed",
    "done",
    "blocked",
    "wont-fix",
];

const PRIORITIES: &[&str] = &["low", "medium", "high", "critical"];

fn string() -> Value {
    json!({ "type": "string" })
}

fn strings() -> Value {
    json!({ "type": "array", "items": { "type": "string" } })
}

fn project() -> Value {
    json!({ "type": "string", "minLength": 1 })
}

/// The keys every task summary (`task list --format json`) carries.
fn summary_schema() -> Value {
    json!({
        "type": "object",
        "required": ["slug", "ref", "review_ref", "title", "status", "priority", "created"],
        "properties": {
            "slug": string(),
            "ref": string(),
            "review_ref": string(),
            "title": string(),
            "status": { "enum": STATUSES },
            "priority": { "enum": PRIORITIES },
            "created": string(),
            "tags": strings()
        }
    })
}

/// The keys every task (`task show --format json`) carries.
fn task_schema() -> Value {
    json!({
        "type": "object",
        "required": [
            "kind", "slug", "ref", "review_ref", "project", "title", "status", "priority",
            "created", "body"
        ],
        "properties": {
            "kind": { "const": "task" },
            "slug": string(),
            "ref": string(),
            "review_ref": string(),
            "project": string(),
            "title": string(),
            "status": { "enum": STATUSES },
            "priority": { "enum": PRIORITIES },
            "created": string(),
            "tags": strings(),
            "body": string(),
            "revision": string(),
            "plans": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["slug", "title", "status"],
                    "properties": { "slug": string(), "title": string(), "status": string() }
                }
            }
        }
    })
}

/// The keys every history entry (`task history --format json`) carries.
fn history_schema() -> Value {
    json!({
        "type": "array",
        "items": {
            "type": "object",
            "required": ["sha", "committed_at", "summary", "state"],
            "properties": {
                "sha": string(),
                "committed_at": string(),
                "summary": string(),
                "state": { "enum": ["parsed", "unparseable", "removed"] },
                "frontmatter": { "type": "object" },
                "body": string(),
                "error": string()
            }
        }
    })
}

/// Hints mirroring the derived CLI: `project` defaults from `RDM_PROJECT`,
/// `slug`, when the operation takes one, is positional, and `body`, when
/// it takes one, is the document body.
fn hints(slug: bool, body: bool) -> AdapterHints {
    AdapterHints {
        positional: if slug {
            vec!["slug".to_string()]
        } else {
            Vec::new()
        },
        env: BTreeMap::from([("project".to_string(), "RDM_PROJECT".to_string())]),
        body: body.then(|| "body".to_string()),
    }
}

fn operations() -> Vec<OperationSpec> {
    vec![
        OperationSpec {
            name: "task.list".to_string(),
            summary: "List tasks, by default the non-terminal ones".to_string(),
            input: json!({
                "type": "object",
                "required": ["project"],
                "additionalProperties": false,
                "properties": {
                    "project": project(),
                    "status": {
                        "enum": [
                            "open", "in-progress", "needs-review", "reviewed", "done",
                            "blocked", "wont-fix", "all"
                        ]
                    },
                    "active": { "type": "boolean" },
                    "priority": { "enum": PRIORITIES },
                    "tags": strings()
                }
            }),
            output: json!({ "type": "array", "items": summary_schema() }),
            mutates: false,
            hints: hints(false, false),
        },
        OperationSpec {
            name: "task.show".to_string(),
            summary: "Show a task, with the plans implementing it".to_string(),
            input: json!({
                "type": "object",
                "required": ["project", "slug"],
                "additionalProperties": false,
                "properties": {
                    "project": project(),
                    "slug": { "type": "string", "minLength": 1 },
                    "no_body": { "type": "boolean" },
                    "at": { "type": "string", "minLength": 1 }
                }
            }),
            output: task_schema(),
            mutates: false,
            hints: hints(true, false),
        },
        OperationSpec {
            name: "task.history".to_string(),
            summary: "List every committed revision of a task, oldest first".to_string(),
            input: json!({
                "type": "object",
                "required": ["project", "slug"],
                "additionalProperties": false,
                "properties": {
                    "project": project(),
                    "slug": { "type": "string", "minLength": 1 }
                }
            }),
            output: history_schema(),
            mutates: false,
            hints: hints(true, false),
        },
        OperationSpec {
            name: "task.create".to_string(),
            summary: "Create a task".to_string(),
            input: json!({
                "type": "object",
                "required": ["project", "slug"],
                "additionalProperties": false,
                "properties": {
                    "project": project(),
                    "slug": { "type": "string", "minLength": 1 },
                    "title": string(),
                    "priority": { "enum": PRIORITIES, "default": "medium" },
                    "tags": strings(),
                    "body": string()
                }
            }),
            output: task_schema(),
            mutates: true,
            hints: hints(true, true),
        },
    ]
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ListInput {
    project: String,
    status: Option<String>,
    #[serde(default)]
    active: bool,
    priority: Option<String>,
    #[serde(default)]
    tags: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ShowInput {
    project: String,
    slug: String,
    #[serde(default)]
    no_body: bool,
    at: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HistoryInput {
    project: String,
    slug: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateInput {
    project: String,
    slug: String,
    title: Option<String>,
    priority: Option<String>,
    tags: Option<Vec<String>>,
    body: Option<String>,
}

fn invalid_input(message: impl Into<String>) -> ExtensionError {
    ExtensionError::new("tasks.invalid-input", message, ErrorClass::InvalidInput)
}

fn input<T: for<'de> Deserialize<'de>>(raw: Value) -> Result<T, ExtensionError> {
    serde_json::from_value(raw).map_err(|err| invalid_input(err.to_string()))
}

fn parse<T: FromStr>(value: Option<String>) -> Result<Option<T>, ExtensionError>
where
    T::Err: std::fmt::Display,
{
    value
        .map(|value| {
            value
                .parse::<T>()
                .map_err(|err| invalid_input(err.to_string()))
        })
        .transpose()
}

fn output(value: impl serde::Serialize) -> Result<Value, ExtensionError> {
    serde_json::to_value(value).map_err(|err| {
        ExtensionError::new("tasks.serialize", err.to_string(), ErrorClass::Internal)
    })
}

/// `CamelCase` as `kebab-case`.
fn kebab(name: &str) -> String {
    let mut out = String::with_capacity(name.len() + 4);
    for (i, c) in name.chars().enumerate() {
        if c.is_ascii_uppercase() {
            if i > 0 {
                out.push('-');
            }
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

/// A core error as this extension reports it: its message is the core
/// error's, its code `tasks.<variant>` in kebab-case, and its class
/// `not-found` for a missing task or project, `conflict` for a duplicate
/// slug, `internal` otherwise.
fn core_error(err: CoreError) -> ExtensionError {
    let debug = format!("{err:?}");
    let variant: String = debug
        .chars()
        .take_while(char::is_ascii_alphanumeric)
        .collect();
    let class = match err {
        CoreError::TaskNotFound(_) | CoreError::ProjectNotFound(_) => ErrorClass::NotFound,
        CoreError::DuplicateSlug(_) => ErrorClass::Conflict,
        CoreError::WriteRefused { .. } => ErrorClass::Refused,
        _ => ErrorClass::Internal,
    };
    ExtensionError::new(format!("tasks.{}", kebab(&variant)), err.to_string(), class)
}

impl Extension for TasksExtension {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        let internal =
            |err: String| ExtensionError::new("tasks.manifest", err, ErrorClass::Internal);
        Ok(Manifest {
            name: TasksExtension::NAME.to_string(),
            version: Version::parse(env!("CARGO_PKG_VERSION"))
                .map_err(|err| internal(err.to_string()))?,
            api: VersionReq::parse("^0.1").map_err(|err| internal(err.to_string()))?,
            requires: BTreeMap::new(),
            operations: operations(),
            subscriptions: Vec::new(),
        })
    }

    fn call(&mut self, op: &str, raw: Value, host: &mut dyn Host) -> Result<Value, ExtensionError> {
        let mut store = HostStore::new(host);
        match op {
            "task.list" => {
                let ListInput {
                    project,
                    status,
                    active,
                    priority,
                    tags,
                } = input(raw)?;
                let filter = TaskFilter {
                    status: parse::<TaskStatusFilter>(status)?,
                    priority: parse::<Priority>(priority)?,
                    tags,
                    active,
                };
                let tasks =
                    rdm_core::ops::task::list_tasks(&store, &project).map_err(core_error)?;
                let filtered = rdm_core::ops::task::filter_tasks(tasks, &filter);
                output(
                    filtered
                        .iter()
                        .map(|(slug, doc)| json::task_summary_to_json(slug, doc))
                        .collect::<Vec<_>>(),
                )
            }
            "task.show" => {
                let ShowInput {
                    project,
                    slug,
                    no_body,
                    at,
                } = input(raw)?;
                let mut doc = match at.as_deref() {
                    Some(sha) => rdm_core::io::load_task_at(&store, &project, &slug, sha),
                    None => rdm_core::io::load_task(&store, &project, &slug),
                }
                .map_err(core_error)?;
                if no_body {
                    doc.body = String::new();
                }
                // Under `at` only the body is historical; the plans always
                // reflect the current state, as the command's do.
                let plans = rdm_core::ops::plan::plans_implementing(
                    &store,
                    &project,
                    &ItemRef::Task { slug: slug.clone() },
                )
                .map_err(core_error)?;
                output(
                    json::task_to_json(&slug, &doc, at.as_deref()).with_plans(
                        plans
                            .iter()
                            .map(|(s, d)| json::plan_ref_to_json(s, d))
                            .collect(),
                    ),
                )
            }
            "task.history" => {
                let HistoryInput { project, slug } = input(raw)?;
                let history = rdm_core::ops::history::task_history(&store, &project, &slug)
                    .map_err(core_error)?;
                if history.is_empty() {
                    // No committed revision: the task is staged-only (an
                    // honest empty history) or does not exist at all.
                    rdm_core::io::load_task(&store, &project, &slug).map_err(core_error)?;
                }
                output(
                    history
                        .iter()
                        .map(json::history_entry_to_json)
                        .collect::<Vec<_>>(),
                )
            }
            "task.create" => {
                let CreateInput {
                    project,
                    slug,
                    title,
                    priority,
                    tags,
                    body,
                } = input(raw)?;
                let priority = parse::<Priority>(priority)?.unwrap_or(Priority::Medium);
                let title = title.as_deref().unwrap_or(&slug);
                let doc = rdm_core::ops::task::create_task(
                    &mut store,
                    CreateTask {
                        project: &project,
                        slug: &slug,
                        title,
                        priority,
                        tags,
                        body: body.as_deref(),
                    },
                )
                .map_err(core_error)?;
                output(json::task_to_json(&slug, &doc, None))
            }
            other => Err(ExtensionError::new(
                "tasks.unknown-operation",
                format!("the tasks extension has no operation `{other}`"),
                ErrorClass::NotFound,
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_core_error_keeps_its_message_and_gets_a_kebab_code() {
        let err = core_error(CoreError::TaskNotFound("x".to_string()));
        assert_eq!(err.code, "tasks.task-not-found");
        assert_eq!(err.class, ErrorClass::NotFound);
        assert_eq!(
            err.message,
            CoreError::TaskNotFound("x".to_string()).to_string()
        );
        let dup = core_error(CoreError::DuplicateSlug("x".to_string()));
        assert_eq!(dup.code, "tasks.duplicate-slug");
        assert_eq!(dup.class, ErrorClass::Conflict);
    }

    #[test]
    fn the_manifest_registers() {
        let kinds = rdm_core::builtin_kinds::builtin();
        let host = rdm_host::ExtensionHost::builder(kinds)
            .extension(Box::new(TasksExtension::new()))
            .build();
        assert!(host.refusals().is_empty(), "{:?}", host.refusals());
        for op in ["task.list", "task.show", "task.history", "task.create"] {
            assert_eq!(host.operation(op).map(|(ext, _)| ext), Some("tasks"));
        }
    }
}
