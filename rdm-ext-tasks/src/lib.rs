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
//! The crate depends on `rdm-host`, `rdm-core` and the shared
//! `rdm-extkit`, and on no other
//! extension crate. The `rdm` binary compiles it in behind its default
//! `ext-tasks` cargo feature.

use rdm_core::item_ref::ItemRef;
use rdm_core::json;
use rdm_core::model::{Priority, TaskStatusFilter};
use rdm_core::ops::task::{CreateTask, TaskFilter};
use rdm_extkit::Kit;
use rdm_extkit::schema::{project, string, strings};
use rdm_host::{AdapterHints, Extension, ExtensionError, Host, HostStore, Manifest, OperationSpec};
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

const KIT: Kit = Kit::new(TasksExtension::NAME);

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
    rdm_extkit::hints(if slug { &["slug"] } else { &[] }, body.then_some("body"))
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
        OperationSpec {
            name: "task.merge".to_string(),
            summary: "Fold duplicate tasks into a survivor".to_string(),
            input: json!({
                "type": "object",
                "required": ["project", "survivor", "from"],
                "additionalProperties": false,
                "properties": {
                    "project": project(),
                    "survivor": { "type": "string", "minLength": 1 },
                    "from": { "type": "array", "items": { "type": "string" }, "minItems": 1 }
                }
            }),
            output: json!({ "type": "object", "required": ["survivor", "closed"] }),
            mutates: true,
            hints: rdm_extkit::hints(&["survivor"], None),
        },
        OperationSpec {
            name: "task.promote".to_string(),
            summary: "Promote a task to a new roadmap, or fold it into one as a phase".to_string(),
            input: json!({
                "type": "object",
                "required": ["project", "task_slug"],
                "additionalProperties": false,
                "properties": {
                    "project": project(),
                    "task_slug": { "type": "string", "minLength": 1 },
                    "roadmap_slug": { "type": "string", "minLength": 1 },
                    "into": { "type": "string", "minLength": 1 },
                    "body": string()
                }
            }),
            output: json!({ "type": "object" }),
            mutates: true,
            hints: rdm_extkit::hints(&["task_slug"], Some("body")),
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
struct MergeInput {
    project: String,
    survivor: String,
    from: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PromoteInput {
    project: String,
    task_slug: String,
    roadmap_slug: Option<String>,
    into: Option<String>,
    body: Option<String>,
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

impl Extension for TasksExtension {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        KIT.manifest(env!("CARGO_PKG_VERSION"), operations())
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
                } = KIT.input(raw)?;
                let filter = TaskFilter {
                    status: KIT.parse::<TaskStatusFilter>(status)?,
                    priority: KIT.parse::<Priority>(priority)?,
                    tags,
                    active,
                };
                let tasks =
                    rdm_core::ops::task::list_tasks(&store, &project).map_err(|e| KIT.core(e))?;
                let filtered = rdm_core::ops::task::filter_tasks(tasks, &filter);
                KIT.output(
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
                } = KIT.input(raw)?;
                let mut doc = match at.as_deref() {
                    Some(sha) => rdm_core::io::load_task_at(&store, &project, &slug, sha),
                    None => rdm_core::io::load_task(&store, &project, &slug),
                }
                .map_err(|e| KIT.core(e))?;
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
                .map_err(|e| KIT.core(e))?;
                KIT.output(
                    json::task_to_json(&slug, &doc, at.as_deref()).with_plans(
                        plans
                            .iter()
                            .map(|(s, d)| json::plan_ref_to_json(s, d))
                            .collect(),
                    ),
                )
            }
            "task.history" => {
                let HistoryInput { project, slug } = KIT.input(raw)?;
                let history = rdm_core::ops::history::task_history(&store, &project, &slug)
                    .map_err(|e| KIT.core(e))?;
                if history.is_empty() {
                    // No committed revision: the task is staged-only (an
                    // honest empty history) or does not exist at all.
                    rdm_core::io::load_task(&store, &project, &slug).map_err(|e| KIT.core(e))?;
                }
                KIT.output(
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
                } = KIT.input(raw)?;
                let priority = KIT.parse::<Priority>(priority)?.unwrap_or(Priority::Medium);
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
                .map_err(|e| KIT.core(e))?;
                KIT.output(json::task_to_json(&slug, &doc, None))
            }
            "task.merge" => {
                let MergeInput {
                    project,
                    survivor,
                    from,
                } = KIT.input(raw)?;
                let (doc, closed) =
                    rdm_core::ops::task::merge_tasks(&mut store, &project, &survivor, &from)
                        .map_err(|e| KIT.core(e))?;
                Ok(json!({
                    "survivor": KIT.output(json::task_to_json(&survivor, &doc, None))?,
                    "closed": closed.len(),
                }))
            }
            "task.promote" => {
                let PromoteInput {
                    project,
                    task_slug,
                    roadmap_slug,
                    into,
                    body,
                } = KIT.input(raw)?;
                match (roadmap_slug, into) {
                    (Some(new_roadmap), None) => {
                        if body.is_some() {
                            return Err(KIT.invalid_input(
                                "body only applies to into; omit it with roadmap_slug",
                            ));
                        }
                        let doc = rdm_core::ops::task::promote_task(
                            &mut store,
                            &project,
                            &task_slug,
                            &new_roadmap,
                        )
                        .map_err(|e| KIT.core(e))?;
                        KIT.output(json::roadmap_to_json(&doc, &[], None))
                    }
                    (None, Some(existing)) => {
                        let (phase, task) = rdm_core::ops::task::consolidate_task_into_roadmap(
                            &mut store,
                            &project,
                            &task_slug,
                            &existing,
                            body.as_deref(),
                        )
                        .map_err(|e| KIT.core(e))?;
                        let stem = rdm_core::model::phase_stem(phase.frontmatter.phase, &task_slug);
                        Ok(json!({
                            "phase": KIT.output(json::phase_to_json(
                                &stem, &phase, &existing, None, None, None
                            ))?,
                            "task": KIT.output(json::task_to_json(&task_slug, &task, None))?,
                        }))
                    }
                    _ => Err(KIT.invalid_input(
                        "pass exactly one of roadmap_slug (a new roadmap) or into (an existing \
                         one)",
                    )),
                }
            }
            other => Err(KIT.unknown_operation(other)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_manifest_registers() {
        let kinds = rdm_core::builtin_kinds::builtin();
        let host = rdm_host::ExtensionHost::builder(kinds)
            .extension(Box::new(TasksExtension::new()))
            .build();
        assert!(host.refusals().is_empty(), "{:?}", host.refusals());
        for op in [
            "task.list",
            "task.show",
            "task.history",
            "task.create",
            "task.merge",
            "task.promote",
        ] {
            assert_eq!(host.operation(op).map(|(ext, _)| ext), Some("tasks"));
        }
    }
}
