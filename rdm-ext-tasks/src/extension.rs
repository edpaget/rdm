//! The `tasks` extension: the task commands as host operations over
//! [`crate::ops`].

use crate::filing::{Filing, file_task};
use crate::json;
use crate::model::TaskStatus;
use crate::ops::{CreateTask, TaskFilter, TaskStatusFilter};
use rdm_core::item_ref::ItemRef;
use rdm_core::json as core_json;
use rdm_core::model::Priority;
use rdm_extkit::Kit;
use rdm_extkit::schema::{
    described, project, string, strings, with_contributed, with_last_changed,
};
use rdm_host::semver::VersionReq;
use rdm_host::{
    AdapterFlag, AdapterHints, BodyInput, CommandHint, Extension, ExtensionError, FlagHint, Host,
    HostStore, Manifest, OperationSpec, View, ViewRequest,
};
use rdm_kernel::kind::DocRef;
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
            "tags": strings(),
            "fingerprints": strings()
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
            "fingerprints": strings(),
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

/// What `task.create` returns: the task, or the report of filing one by its
/// fingerprints ([`json::FilingJson`]).
///
/// The supported keywords cannot say that a schema has alternatives, so it
/// names the keys of every form and requires none.
fn created_schema() -> Value {
    let tasks = || {
        json!({
            "type": "array",
            "items": {
                "type": "object",
                "required": ["slug", "ref", "title", "status", "fingerprints"],
                "properties": {
                    "slug": string(),
                    "ref": string(),
                    "title": string(),
                    "status": { "enum": STATUSES },
                    "fingerprints": strings()
                }
            }
        })
    };
    let mut schema = with_contributed(task_schema());
    schema
        .as_object_mut()
        .expect("the task schema is an object literal")
        .remove("required");
    schema["description"] = json!(
        "Without fingerprints, the task as task.show returns it. With them, `outcome` says \
         whether a task was created. `created`: the task, and `earlier`. `exists`: nothing was \
         written, and `project`, `tasks`, `known` and `unknown` are the only other keys"
    );
    let properties = &mut schema["properties"];
    properties["outcome"] = json!({ "enum": ["created", "exists"] });
    properties["earlier"] = described(tasks(), "The `done` tasks that carry a given fingerprint");
    properties["tasks"] = described(
        tasks(),
        "The tasks that carry a given fingerprint and are not `done`, each with those it carries",
    );
    properties["known"] = described(strings(), "The given fingerprints one of `tasks` carries");
    properties["unknown"] = described(strings(), "The other given fingerprints");
    schema
}

/// A task's record (`task.get`, `task.records`): [`task_schema`] with the
/// review stamp.
fn record_schema() -> Value {
    let mut schema = task_schema();
    schema["properties"]["review_sha"] = string();
    schema["properties"]["review_branch"] = string();
    schema["properties"]["started_head"] = string();
    schema["properties"]["lifecycle"] = json!({ "enum": ["pending", "in-progress", "needs-review", "reviewed", "done", "blocked", "wont-fix"] });
    schema["required"]
        .as_array_mut()
        .expect("the task schema lists its required keys")
        .push(json!("lifecycle"));
    schema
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

/// Hints for an operation that is no command: `project` defaults from
/// `RDM_PROJECT`, and `slug`, when the operation takes one, is positional.
fn hints(slug: bool) -> AdapterHints {
    rdm_extkit::hints(if slug { &["slug"] } else { &[] }, None)
}

/// The hints of an `rdm task <verb>` command: placed as `task <verb>`, its
/// `project` resolved as every command resolves one, and `positional` in
/// order.
fn command(positional: &[&str]) -> AdapterHints {
    AdapterHints::default()
        .positional(positional)
        .project("project")
        .command(CommandHint::default())
}

/// The `project` property of a task command.
fn project_property(description: &str) -> Value {
    described(project(), description)
}

/// The `slug` property of a task command.
fn slug_property() -> Value {
    described(json!({ "type": "string", "minLength": 1 }), "Task slug")
}

/// The help of `--no-edit` on a command whose body is never edited.
const NO_EDIT_HELP: &str = "Suppress interactive editor for body content";

/// The help of a body flag: the text is verbatim and wins over stdin.
const BODY_HELP: &str = "Body content for the task. Accepts any text verbatim (backticks, \
em-dashes, other Unicode/punctuation included) and always takes precedence over stdin — stdin \
is never read once this is set";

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
                    "project": project_property("Project to list tasks for"),
                    "status": {
                        "enum": [
                            "open", "in-progress", "needs-review", "reviewed", "done",
                            "blocked", "wont-fix", "all"
                        ],
                        "description": "Filter by status (open, in-progress, needs-review, \
                            reviewed, done, blocked, wont-fix, or all)"
                    },
                    "active": described(
                        json!({ "type": "boolean" }),
                        "Show only active work: in-progress, needs-review, and reviewed tasks"
                    ),
                    "priority": { "enum": PRIORITIES, "description": "Filter by priority" },
                    "tags": described(
                        strings(),
                        "Filter by tag. Repeat to require multiple tags (AND)"
                    )
                }
            }),
            output: json!({ "type": "array", "items": with_last_changed(summary_schema()) }),
            mutates: false,
            hints: command(&[])
                .flag(
                    "tags",
                    FlagHint::default().long("tag").comma_separated(false),
                )
                .conflict("active", "status"),
            renders: Vec::new(),
            view: true,
        },
        OperationSpec {
            name: "task.show".to_string(),
            summary: "Show a task, with the plans implementing it".to_string(),
            input: json!({
                "type": "object",
                "required": ["project", "slug"],
                "additionalProperties": false,
                "properties": {
                    "project": project_property("Project the task belongs to"),
                    "slug": slug_property(),
                    "no_body": described(
                        json!({ "type": "boolean" }),
                        "Suppress body content in output"
                    ),
                    "at": described(
                        json!({ "type": "string", "minLength": 1 }),
                        "Read the body as it was at a specific git revision"
                    )
                }
            }),
            output: with_last_changed(with_contributed(task_schema())),
            mutates: false,
            hints: command(&["slug"])
                .adapter_flag(AdapterFlag::numbered(
                    "numbered",
                    "body",
                    Some(
                        "Print only the body, each line prefixed with its 1-based number (`cat \
                         -n` style: the number right-aligned in 6 columns, a tab, then the \
                         line) — the numbering `review comment --line` anchors to. Composes \
                         with `--at`; refused with `--format json`/`table`",
                    ),
                ))
                .conflict("numbered", "no_body"),
            renders: Vec::new(),
            view: true,
        },
        OperationSpec {
            name: "task.get".to_string(),
            summary:
                "Read one task alone, with its review stamp, without the plans implementing it"
                    .to_string(),
            input: json!({
                "type": "object",
                "required": ["project", "slug"],
                "additionalProperties": false,
                "properties": {
                    "project": project(),
                    "slug": { "type": "string", "minLength": 1 }
                }
            }),
            output: record_schema(),
            mutates: false,
            hints: hints(true),
            renders: Vec::new(),
            view: false,
        },
        OperationSpec {
            name: "task.records".to_string(),
            summary: "Read every task of a project with its body and stamps, sorted by slug"
                .to_string(),
            input: json!({
                "type": "object",
                "required": ["project"],
                "additionalProperties": false,
                "properties": { "project": project() }
            }),
            output: json!({ "type": "array", "items": record_schema() }),
            mutates: false,
            hints: hints(false),
            renders: Vec::new(),
            view: false,
        },
        OperationSpec {
            name: "task.stamp-review".to_string(),
            summary: "Set a task needs-review, stamped with a source SHA and branch".to_string(),
            input: json!({
                "type": "object",
                "required": ["project", "slug", "sha"],
                "additionalProperties": false,
                "properties": {
                    "project": project(),
                    "slug": { "type": "string", "minLength": 1 },
                    "sha": { "type": "string", "minLength": 1 },
                    "branch": string()
                }
            }),
            output: record_schema(),
            mutates: true,
            hints: hints(true),
            renders: Vec::new(),
            view: false,
        },
        OperationSpec {
            name: "task.fold-into".to_string(),
            summary: "Mark a task done as consolidated into a phase, pointing there".to_string(),
            input: json!({
                "type": "object",
                "required": ["project", "slug", "roadmap", "stem"],
                "additionalProperties": false,
                "properties": {
                    "project": project(),
                    "slug": { "type": "string", "minLength": 1 },
                    "roadmap": { "type": "string", "minLength": 1 },
                    "stem": { "type": "string", "minLength": 1 }
                }
            }),
            output: record_schema(),
            mutates: true,
            hints: hints(true),
            renders: Vec::new(),
            view: false,
        },
        OperationSpec {
            name: "task.history".to_string(),
            summary: "List every committed revision of a task, oldest first".to_string(),
            input: json!({
                "type": "object",
                "required": ["project", "slug"],
                "additionalProperties": false,
                "properties": {
                    "project": project_property("Project the task belongs to"),
                    "slug": slug_property()
                }
            }),
            output: history_schema(),
            mutates: false,
            hints: command(&["slug"]).command(CommandHint::default().about(
                "Each revision with its status at that revision (`--format json`: the full \
                 frontmatter and body of each).",
            )),
            renders: Vec::new(),
            view: true,
        },
        OperationSpec {
            name: "task.create".to_string(),
            summary: "Create a task".to_string(),
            input: json!({
                "type": "object",
                "required": ["project", "slug"],
                "additionalProperties": false,
                "properties": {
                    "project": project_property("Project to create the task in"),
                    "slug": slug_property(),
                    "title": described(string(), "Human-readable title"),
                    "priority": {
                        "enum": PRIORITIES,
                        "default": "medium",
                        "description": "Priority level"
                    },
                    "tags": described(strings(), "Comma-separated tags"),
                    "fingerprints": described(
                        strings(),
                        "Text that identifies a deviation the task stands for, so that it is \
                         filed once. Repeatable; a comma is part of the text. No task is created \
                         when one that is not `done` carries any of them already: the command \
                         then reports that task"
                    ),
                    "body": described(string(), BODY_HELP)
                }
            }),
            output: created_schema(),
            mutates: true,
            hints: command(&["slug"])
                .body("body", BodyInput::Editor)
                .flag(
                    "fingerprints",
                    FlagHint::default()
                        .long("fingerprint")
                        .comma_separated(false)
                        .value_name("KEY"),
                )
                .adapter_flag(AdapterFlag::ignored(
                    "no-plan-review",
                    Some(
                        "Deprecated: no longer has any effect — creation never stamps a tag, \
                         so there is nothing to skip",
                    ),
                ))
                .command(CommandHint::default().group_about("Manage tasks")),
            renders: Vec::new(),
            view: true,
        },
        OperationSpec {
            name: "task.merge".to_string(),
            summary: "Fold duplicate tasks into a survivor".to_string(),
            input: json!({
                "type": "object",
                "required": ["project", "survivor", "from"],
                "additionalProperties": false,
                "properties": {
                    "project": project_property("Project the tasks belong to"),
                    "survivor": described(
                        json!({ "type": "string", "minLength": 1 }),
                        "Survivor task slug (the task that absorbs the sources)"
                    ),
                    "from": {
                        "type": "array",
                        "items": { "type": "string" },
                        "minItems": 1,
                        "description": "Source task slug(s) to fold into the survivor \
                            (repeatable, comma-separated)"
                    }
                }
            }),
            output: json!({ "type": "object", "required": ["survivor", "closed"] }),
            mutates: true,
            hints: command(&["survivor"])
                .flag("from", FlagHint::default().multiple_values())
                .adapter_flag(AdapterFlag::ignored("no-edit", Some(NO_EDIT_HELP)))
                .command(CommandHint::default().about(
                    "Unions the sources' tags into the survivor, appends each source body to \
                     the survivor under a `## Merged from task <slug>` heading, and closes \
                     every source `wont-fix` with a `superseded by task/<survivor>` pointer. \
                     The fingerprints of a source that was not closed move to the survivor. \
                     Idempotent: re-running the same merge is a no-op.",
                )),
            renders: Vec::new(),
            view: true,
        },
        OperationSpec {
            name: "task.update".to_string(),
            summary: "Update a task: status (gated at reviewed), fields, body, reason, stamps"
                .to_string(),
            input: json!({
                "type": "object",
                "required": ["project", "slug"],
                "additionalProperties": false,
                "properties": {
                    "project": project_property("Project the task belongs to"),
                    "slug": slug_property(),
                    "title": described(
                        string(),
                        "New title (renames the task in place; the slug is unchanged)"
                    ),
                    "status": { "enum": STATUSES, "description": "New status" },
                    "priority": { "enum": PRIORITIES, "description": "New priority" },
                    "tags": described(strings(), "New comma-separated tags (replaces existing)"),
                    "add_tag": described(
                        strings(),
                        "Add tag(s) to the current list; others are kept. Repeatable and \
                         comma-separated"
                    ),
                    "remove_tag": described(
                        strings(),
                        "Remove tag(s) from the current list; others are kept, and removing \
                         the last tag leaves none. Repeatable and comma-separated"
                    ),
                    "body": described(string(), BODY_HELP),
                    "clear_body": described(
                        json!({ "type": "boolean" }),
                        "Clear an existing body (replace it with an empty string)"
                    ),
                    "commit": described(string(), "Git commit SHA to associate with this task"),
                    "reason": described(
                        string(),
                        "Reason to record when parking this task blocked or closing/retiring \
                         it (e.g. why it is blocked, or why it was marked wont-fix). Preserved \
                         across later status changes"
                    ),
                    "clear_reason": described(
                        json!({ "type": "boolean" }),
                        "Remove the recorded close reason from this task"
                    ),
                    "start_commit": described(
                        string(),
                        "Records this task's write-once `started_head` — the full commit SHA \
                         the task's worktree was at when the task's own work began — so `rdm \
                         review source`'s default base reviews exactly this task's commits. \
                         Independent of `--status`; refuses to overwrite a recorded value"
                    ),
                    "source": described(
                        string(),
                        "Existing registered source checkout (task bindings also require --base)"
                    ),
                    "base": described(string(), "Explicit committed review base"),
                    "expected_head": described(
                        string(),
                        "Full expected source HEAD; refuse a moved checkout"
                    ),
                    "expected_branch": described(string(), "Expected source branch"),
                    "no_code": described(
                        json!({ "type": "boolean" }),
                        "Declare an intentional review with no committed code diff"
                    )
                }
            }),
            output: json!({ "type": "object", "required": ["task"] }),
            mutates: true,
            hints: command(&["slug"])
                .body("body", BodyInput::Flag)
                .flag("start_commit", FlagHint::default().value_name("SHA"))
                .conflict("tags", "add_tag")
                .conflict("tags", "remove_tag")
                .conflict("body", "clear_body")
                .conflict("reason", "clear_reason")
                .adapter_flag(AdapterFlag::context(
                    "override-gate",
                    "gate.override",
                    Some("REASON"),
                    Some(
                        "Operator bypass of the `reviewed` gate's record checks, with the reason \
                     recorded on the task. Waives the approved-plan and approving-change-review \
                     preconditions only — a dirty worktree still refuses. Requires `--status \
                     reviewed`",
                    ),
                ))
                .adapter_flag(AdapterFlag::ignored("no-edit", Some(NO_EDIT_HELP))),
            renders: Vec::new(),
            view: true,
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
struct TaskInput {
    project: String,
    slug: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProjectInput {
    project: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StampInput {
    project: String,
    slug: String,
    sha: String,
    branch: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UpdateInput {
    project: String,
    slug: String,
    title: Option<String>,
    status: Option<String>,
    priority: Option<String>,
    tags: Option<Vec<String>>,
    #[serde(default)]
    add_tag: Vec<String>,
    #[serde(default)]
    remove_tag: Vec<String>,
    body: Option<String>,
    #[serde(default)]
    clear_body: bool,
    commit: Option<String>,
    reason: Option<String>,
    #[serde(default)]
    clear_reason: bool,
    start_commit: Option<String>,
    source: Option<String>,
    base: Option<String>,
    expected_head: Option<String>,
    expected_branch: Option<String>,
    #[serde(default)]
    no_code: bool,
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
struct FoldInput {
    project: String,
    slug: String,
    roadmap: String,
    stem: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateInput {
    project: String,
    slug: String,
    title: Option<String>,
    priority: Option<String>,
    tags: Option<Vec<String>>,
    #[serde(default)]
    fingerprints: Vec<String>,
    body: Option<String>,
}

/// `task.update`: what `rdm task update` writes, with the stamp, source
/// binding, start commit and gate read from the workspace and the
/// `gate.override` context entry.
fn update(raw: Value, store: &mut HostStore<'_>) -> Result<Value, ExtensionError> {
    use rdm_core::ops::status_write::{SourceBinding, StatusWriteRequest};
    use rdm_core::ops::{BodyUpdate, ReasonUpdate, TagsUpdate, TitleUpdate};
    use rdm_extkit::status;

    let UpdateInput {
        project,
        slug,
        title,
        status: status_raw,
        priority,
        tags,
        add_tag,
        remove_tag,
        body,
        clear_body,
        commit,
        reason,
        clear_reason,
        start_commit,
        source,
        base,
        expected_head,
        expected_branch,
        no_code,
    } = KIT.input(raw)?;
    if tags.is_some() && (!add_tag.is_empty() || !remove_tag.is_empty()) {
        return Err(KIT.invalid_input(
            "tags replaces the whole list; it cannot be combined with add_tag or remove_tag",
        ));
    }
    let status_value = KIT.parse::<TaskStatus>(status_raw)?;
    let reviewed = status_value == Some(TaskStatus::Reviewed);
    status::refuse_override_unless_reviewed(KIT, store.host_ref(), reviewed)?;
    let title = TitleUpdate::from_args(title);
    let body = BodyUpdate::from_args(body, clear_body).map_err(|e| KIT.core(e))?;
    let tags = TagsUpdate::from_parts(tags, add_tag, remove_tag).map_err(|e| KIT.core(e))?;
    let reason_update = ReasonUpdate::from_args(reason, clear_reason).map_err(|e| KIT.core(e))?;
    let has_reason = !matches!(reason_update, ReasonUpdate::Keep);
    let priority = KIT.parse::<Priority>(priority)?;
    let default_branch = status::default_branch(KIT, store, &project)?;
    let request = StatusWriteRequest {
        item: ItemRef::Task { slug: slug.clone() },
        status_given: status_value.is_some(),
        needs_review: status_value == Some(TaskStatus::NeedsReview),
        source: SourceBinding {
            path: source,
            base,
            expected_head,
            expected_branch,
            no_code,
        },
        default_branch: &default_branch,
        siblings: rdm_core::ops::status_write::Siblings::None,
    };
    rdm_core::ops::status_write::check_source_binding(&request)
        .map_err(|err| status::write_refusal(KIT, err))?;
    let item = ItemRef::Task { slug: slug.clone() };
    // A task that cannot be read records nothing here; the write below
    // reports why.
    let recorded_started_head = crate::ops::recorded_started_head(store, &project, &slug);
    let gate_enabled = status::gate_enabled(KIT, store, &project);
    let status::PreparedWrite {
        prepared,
        gate_enabled,
        observed,
    } = status::prepare_write(
        KIT,
        store,
        &project,
        &request,
        recorded_started_head,
        start_commit,
        reviewed,
        gate_enabled,
    )
    .map_err(|err| err.into_extension_error(KIT))?;
    let review_sha = prepared.review_sha;
    let review_branch = prepared.review_branch;
    let started_head = prepared.started_head;
    let warning = prepared.warning;
    // The gate decides before the single write, from the same staged state.
    let gate_override = if reviewed {
        status::reviewed_gate(KIT, store, &project, &item, gate_enabled, observed)?
    } else {
        rdm_core::ops::GateOverrideUpdate::ClearOnLeavingReviewed
    };
    let mut doc = crate::ops::update_task_with_gate_override(
        store,
        &project,
        &slug,
        status_value,
        priority,
        tags,
        body,
        commit,
        review_sha,
        review_branch,
        started_head,
        title,
        gate_override,
    )
    .map_err(crate::Error::into_extension_error)?;
    if has_reason {
        doc = crate::ops::set_task_close_reason(store, &project, &slug, reason_update)
            .map_err(crate::Error::into_extension_error)?;
    }
    // The host prints a warning as `warning: <message>`: the message is the
    // sentence alone.
    if let Some(warning) = warning {
        let message = warning.strip_prefix("warning: ").unwrap_or(&warning);
        store
            .host()
            .warn(KIT.warning("needs-review-unbound", message));
    }
    let updated = KIT.output(json::task_to_json(&slug, &doc, None))?;
    Ok(json!({ "task": shown_task(store, &project, &slug, updated)? }))
}

/// `output`, task `slug` as an operation returns it, with its contributed
/// fields.
fn shown_task(
    store: &HostStore<'_>,
    project: &str,
    slug: &str,
    output: Value,
) -> Result<Value, ExtensionError> {
    let doc = DocRef::new("task", slug);
    KIT.with_contributed(store.host_ref(), project, &doc, output)
}

impl Extension for TasksExtension {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        let mut manifest = KIT.manifest(env!("CARGO_PKG_VERSION"), operations())?;
        // Asking for documents' last changes is new in 0.1.12.
        manifest.api = VersionReq::parse("^0.1.12")
            .map_err(|err| KIT.internal("manifest", err.to_string()))?;
        Ok(manifest)
    }

    fn kinds(&self) -> Vec<rdm_kernel::kind::KindSpec> {
        vec![crate::kind::TASK_KIND]
    }

    fn view(&mut self, request: &ViewRequest<'_>) -> Result<View, ExtensionError> {
        use crate::display::view;
        let build = match request.op {
            "task.show" => view::show,
            "task.list" => view::list,
            "task.history" => view::history,
            "task.create" => view::create,
            "task.update" => view::update,
            "task.merge" => view::merge,
            other => return Err(KIT.unknown_operation(other)),
        };
        build(request.output).map_err(|err| {
            KIT.internal(
                "unreadable-output",
                format!(
                    "`{}` returned output its view cannot read: {err}",
                    request.op
                ),
            )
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
                } = KIT.input(raw)?;
                if active && status.is_some() {
                    return Err(KIT.invalid_input("active cannot be combined with status"));
                }
                let filter = TaskFilter {
                    status: KIT.parse::<TaskStatusFilter>(status)?,
                    priority: KIT.parse::<Priority>(priority)?,
                    tags,
                    active,
                };
                let tasks = crate::io::list_tasks(&store, &project)
                    .map_err(crate::Error::into_extension_error)?;
                let filtered = crate::ops::filter_tasks(tasks, &filter);
                let docs: Vec<DocRef> = filtered
                    .iter()
                    .map(|(slug, _)| DocRef::new("task", slug))
                    .collect();
                let changes = KIT.last_changed(store.host(), &project, &docs);
                filtered
                    .iter()
                    .zip(changes)
                    .map(|((slug, doc), change)| {
                        let mut task = KIT.output(json::task_summary_to_json(slug, doc))?;
                        change.insert_into(&mut task);
                        Ok(task)
                    })
                    .collect()
            }
            "task.show" => {
                let ShowInput {
                    project,
                    slug,
                    no_body,
                    at,
                } = KIT.input(raw)?;
                let mut doc = match at.as_deref() {
                    Some(sha) => crate::io::load_task_at(&store, &project, &slug, sha),
                    None => crate::io::load_task(&store, &project, &slug),
                }
                .map_err(crate::Error::into_extension_error)?;
                if no_body {
                    doc.body = String::new();
                }
                // Under `at` only the body is historical; the plans always
                // reflect the current state, as the command's do.
                let plans = crate::ops::task_plans(&mut store, &project, &slug)
                    .map_err(crate::Error::into_extension_error)?;
                let mut shown =
                    KIT.output(json::task_to_json(&slug, &doc, at.as_deref()).with_plans(plans))?;
                let docs = [DocRef::new("task", &slug)];
                for change in KIT.last_changed(store.host(), &project, &docs) {
                    change.insert_into(&mut shown);
                }
                shown_task(&store, &project, &slug, shown)
            }
            "task.get" => {
                let TaskInput { project, slug } = KIT.input(raw)?;
                let doc = crate::io::load_task(&store, &project, &slug)
                    .map_err(crate::Error::into_extension_error)?;
                KIT.output(json::task_record_to_json(&slug, &doc))
            }
            "task.records" => {
                let ProjectInput { project } = KIT.input(raw)?;
                let tasks = crate::io::list_tasks(&store, &project)
                    .map_err(crate::Error::into_extension_error)?;
                KIT.output(
                    tasks
                        .iter()
                        .map(|(slug, doc)| json::task_record_to_json(slug, doc))
                        .collect::<Vec<_>>(),
                )
            }
            "task.stamp-review" => {
                use rdm_core::ops::{BodyUpdate, TagsUpdate, TitleUpdate};
                let StampInput {
                    project,
                    slug,
                    sha,
                    branch,
                } = KIT.input(raw)?;
                let doc = crate::ops::update_task(
                    &mut store,
                    &project,
                    &slug,
                    Some(TaskStatus::NeedsReview),
                    None,
                    TagsUpdate::Keep,
                    BodyUpdate::Keep,
                    None,
                    Some(sha),
                    branch,
                    None,
                    TitleUpdate::Keep,
                )
                .map_err(crate::Error::into_extension_error)?;
                KIT.output(json::task_record_to_json(&slug, &doc))
            }
            "task.fold-into" => {
                let FoldInput {
                    project,
                    slug,
                    roadmap,
                    stem,
                } = KIT.input(raw)?;
                let doc = crate::ops::fold_task_into(&mut store, &project, &slug, &roadmap, &stem)
                    .map_err(crate::Error::into_extension_error)?;
                KIT.output(json::task_record_to_json(&slug, &doc))
            }
            "task.history" => {
                let TaskInput { project, slug } = KIT.input(raw)?;
                let doc = ItemRef::Task { slug: slug.clone() }.doc_ref();
                let history = rdm_core::ops::history::history::<crate::model::Task>(
                    store.host_ref().kinds(),
                    &store,
                    &project,
                    &doc,
                )
                .map_err(|e| KIT.core(e))?;
                if history.is_empty() {
                    // No committed revision: the task is staged-only (an
                    // honest empty history) or does not exist at all.
                    crate::io::load_task(&store, &project, &slug)
                        .map_err(crate::Error::into_extension_error)?;
                }
                KIT.output(
                    history
                        .iter()
                        .map(core_json::history_entry_to_json)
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
                    fingerprints,
                    body,
                } = KIT.input(raw)?;
                let priority = KIT.parse::<Priority>(priority)?.unwrap_or(Priority::Medium);
                let title = title.as_deref().unwrap_or(&slug);
                let request = CreateTask {
                    project: &project,
                    slug: &slug,
                    title,
                    priority,
                    tags,
                    body: body.as_deref(),
                };
                if !fingerprints.is_empty() {
                    let filing = file_task(&mut store, request, fingerprints)
                        .map_err(crate::Error::into_extension_error)?;
                    let output = KIT.output(json::filing_to_json(&project, &slug, &filing))?;
                    return match filing {
                        Filing::Created { .. } => shown_task(&store, &project, &slug, output),
                        Filing::Exists { .. } => Ok(output),
                    };
                }
                let doc = crate::ops::create_task(&mut store, request)
                    .map_err(crate::Error::into_extension_error)?;
                let created = KIT.output(json::task_to_json(&slug, &doc, None))?;
                shown_task(&store, &project, &slug, created)
            }
            "task.update" => update(raw, &mut store),
            "task.merge" => {
                let MergeInput {
                    project,
                    survivor,
                    from,
                } = KIT.input(raw)?;
                let (doc, closed) = crate::ops::merge_tasks(&mut store, &project, &survivor, &from)
                    .map_err(crate::Error::into_extension_error)?;
                let merged = KIT.output(json::task_to_json(&survivor, &doc, None))?;
                Ok(json!({
                    "survivor": shown_task(&store, &project, &survivor, merged)?,
                    "closed": closed.len(),
                }))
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
        let kinds = rdm_core::vocabulary::base_registry();
        let host = rdm_host::ExtensionHost::builder(kinds)
            .extension(Box::new(TasksExtension::new()))
            .build();
        assert!(host.refusals().is_empty(), "{:?}", host.refusals());
        for op in [
            "task.list",
            "task.show",
            "task.get",
            "task.records",
            "task.stamp-review",
            "task.history",
            "task.create",
            "task.merge",
            "task.fold-into",
            "task.update",
        ] {
            assert_eq!(host.operation(op).map(|(ext, _)| ext), Some("tasks"));
        }
        // The six commands shape as `rdm task <verb>`, each described
        // through the shared vocabulary; the operations other extensions
        // call are no command.
        let reserved = ["root", "format", "no-index", "help", "body"];
        for op in [
            "task.list",
            "task.show",
            "task.history",
            "task.create",
            "task.merge",
            "task.update",
        ] {
            let (_, spec) = host.operation(op).unwrap();
            let shape = rdm_host::adapter::CommandShape::new(spec, &reserved)
                .unwrap_or_else(|err| panic!("{op}: {err}"));
            assert_eq!(shape.path, ["task", op.strip_prefix("task.").unwrap()]);
            assert_eq!(shape.project.as_deref(), Some("project"), "{op}");
            assert!(spec.view, "{op}");
        }
        for op in [
            "task.get",
            "task.records",
            "task.stamp-review",
            "task.fold-into",
        ] {
            let (_, spec) = host.operation(op).unwrap();
            assert!(spec.hints.command.is_none(), "{op}");
        }
    }
}
