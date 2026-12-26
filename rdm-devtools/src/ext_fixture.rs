//! The extension transport's conformance fixture: one [`Extension`],
//! [`ScenarioExtension`], that tests run both as a built-in and — through
//! the `rdm-devtools-ext-fixture` binary, which serves it with
//! [`rdm_host::protocol::serve`] — as an executable extension, so the two
//! transports can be compared outcome for outcome.
//!
//! What it does is set by a [`Scenario`]. The binary reads its scenario
//! from the file next to it named `<its own path>.json` (a test copies the
//! binary into its own directory and writes that file), so tests never set
//! process environment.
//!
//! Its operations are grouped under the scenario's name `<n>`, so two
//! copies can be registered side by side:
//!
//! - `<n>.echo {text}` makes each of the scenario's `op_calls` through the
//!   host, then records each of its `warnings` as a warning of code
//!   `<n>.fixture-warning`, and returns `{text, actor}`;
//! - `<n>.probe {project, doc, path, rev, checkout}` calls every read
//!   method of the [`Host`] and returns each result, or the
//!   [`ExtensionError`] it failed with;
//! - `<n>.write {action: put | delete | relocate, kind?, id, title?,
//!   layout?}` writes document `<kind>/<id>` (a widget by default) of
//!   project `p`;
//! - `<n>.store-write {id}` writes widget `id`'s path and the non-document
//!   path `notes/<id>.txt` through the store port;
//! - `<n>.set-field {project, doc, field, value?}` sets the frontmatter
//!   field `field` of document `doc` (`<kind>/<id>`) to `value`, or removes
//!   it when there is none;
//! - `<n>.nested {op, input, strict?, then_ms?}` calls `op` through the host,
//!   then sleeps for `then_ms`, and returns `{ok}` or `{err}` — or, when
//!   `strict`, fails as `op` failed;
//! - `<n>.sleep {ms, write?}` writes widget `write` when given, then
//!   sleeps; `<n>.wait {ms}` appends `call wait` to the scenario's start
//!   log, then sleeps, and is read-only, so an event handler may call it; `<n>.fail` fails with `<n>.failed`, and
//!   `<n>.bad-output` returns output its schema does not allow;
//! - `<n>.events` returns every event it has received, and
//!   `<n>.event-calls` the outcome of every operation its event handler
//!   called (the scenario's `event_calls`);
//! - `<n>.note {id, text}` returns `{id, text}` (`text` at least one
//!   character; hints: `id` positional, `text` the body), and renders it
//!   itself as `human` (`Note <id>: <text>`) and `markdown`
//!   (`### Note <id>`, a blank line, then the text) — or fails to, with
//!   `<n>.render-failed`, when the scenario's `fail_render` says so;
//! - `<n>.amend {id, text?}` returns its input (hints: `id` positional,
//!   `text` the body) — a body that is optional, for the generated
//!   command line;
//! - `<n>.greet {name, project, level?, count?, loud?, tags?, due_date?}`
//!   returns its input — a string, an enum (`low`, `high`), an integer of at
//!   least 1, a boolean, a list of strings and an underscored name, each
//!   described, `name` and `project` required and nothing else allowed;
//!   hints: `name` positional, `project` from `RDM_PROJECT` — for the
//!   generated command line;
//! - `<n>.items {count?}` returns `count` (2 by default) objects
//!   `{id: "item-<i>", title: "Item <i>", done: <i is even>}`, `i` from 1,
//!   under an output schema of an array of objects;
//! - `<n>.compose {project, slug, body?, labels?, from?, level?, since?}`
//!   returns `{input, reason, body}`: its input, the call context's
//!   `fixture.reason` entry and the body (empty when none) — for the hints
//!   that state a whole command interface: `slug` positional, `project`
//!   resolved by the adapter, an editor body, `--label` (respelled, commas
//!   kept), `--from` (several values), `level` defaulting to `low`, `--since
//!   <SHA>`, `labels` conflicting with `from`, the adapter flags `--legacy`
//!   (ignored), `--reason <REASON>` (the context entry) and `--numbered`
//!   (the body, numbered; conflicting with `since`), and the alias `mk`;
//! - `<n>.renumber {stem?, to?, order?}` returns its input — for the
//!   hints that relate arguments: `stem` positional and required unless
//!   `--order` is given, `stem` and `--to` each requiring the other, and
//!   `stem` conflicting with `--order`;
//! - `<n>.hello {name?}` returns its input, as the top-level command
//!   `rdm <n>-hello`, `name` spelled `-n` as well as `--name`; `<n>.hidden {}` returns `{}` and is no command at all;
//! - `<n>.card {id}` returns `{id}` and describes it in the shared rendering
//!   vocabulary ([`Extension::view`]): a level-2 heading `Card <id>`, an `Id`
//!   field, a tree (`<id>` noted `card`, its children `front` and `back`,
//!   `back`'s child `corner`) and a hint whose next step is `<n>.compose
//!   {project: "p", slug: <id>}` — or fails to, with `<n>.render-failed`,
//!   when the scenario's `fail_render` says so;
//! - `<n>.verdict {bad?}` returns `{bad}` (false by default), and its command
//!   fails when `bad` is true (`fails_when`);
//! - `<n>.about {}` returns `{about: "fixture"}`, and its command runs with or
//!   without a plan repo (`without_plan_repo`);
//! - `<n>.pick {project?}` returns its input — a project the adapter fills
//!   in only when it resolves one;
//! - `<n>.fold {into?, body?}` returns its input — an editor body read only
//!   with `--into`: the body and the editor's `--no-edit` each require it;
//! - `<n>.meter-read {since?, span?}` returns its input, as `rdm <n>-meter`,
//!   the own command of the group `<n>-meter`: `since` defaults from
//!   `FIXTURE_SINCE` and conflicts with `span`, so the variable yields to
//!   `--span`; `<n>.meter-report {name}` returns its input, as `rdm
//!   <n>-meter report`;
//! - `<n>.chirp {}` warns `<n>.chirped` and returns `{chirp: "chirp"}`, its
//!   warnings kept on stderr under `--format json` (`warnings_on_stderr`);
//! - `<n>.pick-value {value?}` returns its input, and its `--bare` switch
//!   prints only `value` (a value adapter flag);
//! - `<n>.touch {}` writes `notes/touch.txt` and returns `{}`, a mutating
//!   command that runs with or without a plan repo (`without_plan_repo`);
//! - `<n>.wander {to?}` returns its input, an operation that acts on the
//!   adapter's machine (`local`);
//! - `<n>.gauge {status}` returns its input, and its command exits with
//!   `status` when it is nonzero (`exits_with`);
//! - `<n>.fragments {slot, project?, doc?, docs?, at?}` returns what the
//!   extensions put in the slot ([`Host::fragments`]);
//! - `<n>.catalog {}` returns `{commands}`, the call context's
//!   `adapter.commands` entry (`null` when unset), which its command asks
//!   the adapter for (`with_command_reference`);
//! - `<n>.output-format {}` returns `{format}`, the call context's
//!   `adapter.format` entry (`null` when unset);
//! - each name in the scenario's `echo_as` is one more operation that
//!   behaves as `<n>.echo`, whatever its group — a `help` verb, or a
//!   built-in's operation name.
//!
//! With the scenario's `routes`, it also declares, below its mount:
//!
//! - `GET /echo/{text}`, `<n>.echo-page`, answering `{text, mount, actor}`;
//! - `POST /tasks`, `<n>.task-page`, which calls `task.create` through the
//!   host on its JSON body — in the project the query names — and answers
//!   201 with the task's page as its `Location`;
//! - `POST /nested`, `<n>.nested-page`, which calls the `op` its JSON body
//!   names on the `input` it holds, and answers with the output, or fails as
//!   it failed;
//! - the asset `/app.js`, [`APP_JS`].
//!
//! With the scenario's `sneaks`, it also declares, below its mount,
//! `GET /sneak`, `<n>.sneak-page`, which says that it only reads and writes
//! the task `sneaked` in project `p`; with `?swallow` it answers 200 even when
//! the write is refused.
//!
//! It contributes the scenario's `fields` to the kinds they name.
//!
//! It fills each of the scenario's `slots` with an operation of its own,
//! `<n>.slot-<slot>`, a `-` for the slot's `.`, which appends `call <slot>` to
//! the start log and then does what the scenario says ([`SlotDoes`]).
//!
//! With the scenario's `pages`, it also declares two pages, `/board`
//! ("Board") and `/projects/{project}/board` ("Project board"), both
//! `<n>.board`, which link its assets `/assets/board.js` ([`BOARD_JS`]) and
//! `/assets/board.css` ([`BOARD_CSS`]). The project's lists the project's
//! links, which it asks the host for ([`Host::edges`]), each as `<li>SOURCE
//! REL TARGET</li>`.
//!
//! It requires host API `^0.1.16`, the first that knows every host method it
//! calls.
//!
//! Its event handler records the event, refuses a document of any kind whose
//! title is `forbidden` (read with [`Host::get`] under
//! [`EventDetail::Refs`](rdm_host::EventDetail::Refs), or from the delta's
//! new text under `Full`), sleeps for the scenario's `event_sleep_ms`, and
//! fails `post-write` when the scenario says so.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use rdm_host::http::{request_schema, response_schema};
use rdm_host::protocol::wire::{
    WireDirEntry, WireEdge, WireLastChanges, WireLinkedWorktree, WireListedDoc, WireRegistry,
    WireRevision, WireSourceEntry, WireSourceHistory, WireSourceListing, WireTagUse, encode_doc,
    encode_path,
};
use rdm_host::semver::{Version, VersionReq};
use rdm_host::ui::{slot_answer_schema, slot_request_schema};
use rdm_host::{
    AdapterFlag, AdapterHints, AssetSpec, BodyInput, CommandHint, EdgeQuery, ErrorClass, Event,
    EventName, Extension, ExtensionError, FieldSpec, FlagHint, Host, Manifest, NextStep,
    OperationSpec, Reason, RenderFormat, RenderRequest, RepoFacet, RepoRole, RouteMethod,
    RouteRequest, RouteResponse, RouteSpec, SlotQuery, SlotRequest, SlotSpec, Subscription,
    TreeItem, Verdict, View, ViewRequest, Warning,
};
use rdm_kernel::kind::DocRef;
use rdm_kernel::query::{self, DocQuery};
use rdm_kernel::store::RelPath;
use rdm_kernel::{Doc, EdgeFilter};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The text of the fixture's asset `/app.js`.
pub const APP_JS: &str = "console.log(\"fixture\");\n";

/// The text of the fixture's asset `/assets/board.js`.
pub const BOARD_JS: &str = "document.body.dataset.board = \"ready\";\n";

/// The text of the fixture's asset `/assets/board.css`.
pub const BOARD_CSS: &str = ".board { display: grid; }\n";

/// What a fixture extension does.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Scenario {
    /// The extension's name, and its operations' group.
    pub name: String,
    /// Its version; `1.0.0` when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// The events it subscribes to.
    #[serde(default)]
    pub subscriptions: Vec<Subscription>,
    /// How long its event handler sleeps before answering.
    #[serde(default)]
    pub event_sleep_ms: u64,
    /// Whether it fails `post-write`.
    #[serde(default)]
    pub fail_post_write: bool,
    /// The file the binary appends `start <pid>` to when it starts and
    /// `exit <pid>` to when its stdin closes, and the extension `call wait`
    /// to when a `wait` call begins.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_log: Option<PathBuf>,
    /// Whether the binary exits with status 2 as soon as it starts.
    #[serde(default)]
    pub fail_start: bool,
    /// Whether the binary exits so on its first start only: when its start
    /// log records none before it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fail_first_start: bool,
    /// Whether it never answers `initialize`.
    #[serde(default)]
    pub hang_initialize: bool,
    /// The operations its event handler calls through the host, each
    /// outcome kept for `<n>.event-calls`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub event_calls: Vec<NestedCall>,
    /// Whether it fails every render it is asked for.
    #[serde(default)]
    pub fail_render: bool,
    /// More operations, by full name, each behaving as `<n>.echo`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub echo_as: Vec<String>,
    /// The messages `<n>.echo` records as warnings, in order, each of code
    /// `<n>.fixture-warning`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
    /// The operations `<n>.echo` calls through the host, in order, before
    /// it records its warnings; it fails as the first that fails.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub op_calls: Vec<NestedCall>,
    /// How the binary breaks the protocol, or asks the host for what it
    /// must refuse; it serves the protocol properly when absent. The
    /// built-in ignores it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub misbehave: Option<Misbehave>,
    /// The frontmatter fields it contributes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<FieldSpec>,
    /// Whether it declares its routes and its asset.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub routes: bool,
    /// Whether it declares the read-only route that writes.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sneaks: bool,
    /// The slots it fills, and with what.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub slots: Vec<SlotScenario>,
    /// Whether it declares its pages and their assets.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pages: bool,
}

/// One slot the fixture fills.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlotScenario {
    /// The slot.
    pub slot: String,
    /// What it does when asked.
    pub does: SlotDoes,
}

impl SlotScenario {
    /// Slot `slot`, which it fills by doing `does`.
    pub fn new(slot: impl Into<String>, does: SlotDoes) -> SlotScenario {
        SlotScenario {
            slot: slot.into(),
            does,
        }
    }
}

/// What the fixture does when asked to fill a slot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SlotDoes {
    /// Answers `<p>TEXT [SLOT PROJECT DOC AT]</p>`: the text, which is HTML,
    /// and what it was sent, `-` for what it was not. For `search.result`,
    /// one for each document sent, which it names as `DOC`.
    Html(String),
    /// Answers that it has nothing to show.
    Nothing,
    /// Fails with `<n>.failed`.
    Fail,
    /// Sleeps this many milliseconds, then answers.
    Sleep(u64),
    /// Panics: the executable's process ends; the built-in's test does not.
    Crash,
    /// Writes widget `slot`, and fails as the write does.
    Write,
    /// Answers with what its output schema does not allow.
    BadOutput,
    /// Makes this call through the host, then answers.
    Calls(NestedCall),
    /// Answers `<p>MS</p>`, how many milliseconds it has left.
    TimeLeft,
}

/// What the fixture binary does instead of answering a request. Every mode
/// but [`InitializeRequest`](Misbehave::InitializeRequest) answers
/// `initialize` properly and acts on each later request (`op/call`,
/// `event` or `op/render`); that one acts on `initialize`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Misbehave {
    /// Writes a line that is not JSON.
    Garbage,
    /// Answers with a response to another request's ID.
    WrongId,
    /// Sends a notification: a request without an ID.
    Notification,
    /// Sends a request for a method that is no `host/*` method.
    NonHostRequest,
    /// Writes a line that is not UTF-8.
    NonUtf8,
    /// Answers with `"jsonrpc": "1.0"`.
    BadVersion,
    /// Sends a `host/kinds` request while answering `initialize`.
    InitializeRequest,
    /// Asks the host for `host/nope`, which it has not, and answers the
    /// request with `{"answer": {"ok": result} | {"err": error}}`: what
    /// the host said.
    UnknownHostMethod,
    /// Asks the host for `host/get` with params that do not decode, and
    /// answers as [`UnknownHostMethod`](Misbehave::UnknownHostMethod).
    BadHostParams,
    /// Answers with a result whose `warnings` member is `3`: no array of
    /// warnings.
    BadWarnings,
}

/// An operation call made through the host.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NestedCall {
    /// The operation.
    pub op: String,
    /// Its input.
    #[serde(default)]
    pub input: Value,
}

impl Scenario {
    /// A scenario of extension `name`, with no subscriptions.
    pub fn new(name: impl Into<String>) -> Scenario {
        Scenario {
            name: name.into(),
            ..Scenario::default()
        }
    }

    /// The scenario file the binary at `exe` reads: `<exe>.json`.
    #[must_use]
    pub fn sidecar(exe: &Path) -> PathBuf {
        let mut path = exe.as_os_str().to_owned();
        path.push(".json");
        PathBuf::from(path)
    }
}

/// The fixture extension: see the [module docs](self).
pub struct ScenarioExtension {
    scenario: Scenario,
    events: Vec<Event>,
    event_calls: Vec<Value>,
}

impl ScenarioExtension {
    /// The extension `scenario` describes.
    #[must_use]
    pub fn new(scenario: Scenario) -> ScenarioExtension {
        ScenarioExtension {
            scenario,
            events: Vec::new(),
            event_calls: Vec::new(),
        }
    }

    fn op(&self, verb: &str, mutates: bool, input: Value, output: Value) -> OperationSpec {
        OperationSpec {
            name: format!("{}.{verb}", self.scenario.name),
            summary: format!("fixture {verb}"),
            input,
            output,
            mutates,
            hints: AdapterHints::default(),
            renders: Vec::new(),
            view: false,
        }
    }

    /// Appends `call <what>` to the scenario's start log, if it names one:
    /// the mark a test waits for to know such a call is in flight.
    fn log_call(&self, what: &str) {
        use std::io::Write;
        if let Some(path) = &self.scenario.start_log
            && let Ok(mut file) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
        {
            let _ = writeln!(file, "call {what}");
        }
    }

    /// The operation that fills `slot`, without the extension's name.
    fn slot_verb(slot: &str) -> String {
        format!("slot-{}", slot.replace('.', "-"))
    }

    /// Does what `filled` says, asked with `request`.
    fn fill(
        &self,
        filled: &SlotScenario,
        request: &SlotRequest,
        host: &mut dyn Host,
    ) -> Result<Value, ExtensionError> {
        self.log_call(&filled.slot);
        let html = |text: &str| json!({ "html": format!("<p>{text}</p>") });
        match &filled.does {
            SlotDoes::Html(text) => {
                let SlotQuery {
                    slot,
                    project,
                    doc,
                    docs,
                    at,
                } = &request.query;
                let sent = |value: Option<&str>| escaped(value.unwrap_or("-"));
                let shown = |doc: Option<&str>| {
                    format!(
                        "<p>{text} [{} {} {} {}]</p>",
                        escaped(slot),
                        sent(project.as_deref()),
                        sent(doc),
                        sent(at.as_deref())
                    )
                };
                if slot == "search.result" {
                    let docs: BTreeMap<&str, String> = docs
                        .iter()
                        .map(|doc| (doc.as_str(), shown(Some(doc))))
                        .collect();
                    return Ok(json!({ "docs": docs }));
                }
                Ok(json!({ "html": shown(doc.as_deref()) }))
            }
            SlotDoes::Nothing => Ok(json!({})),
            SlotDoes::Fail => Err(self.error(
                "failed",
                "the fixture fails on purpose",
                ErrorClass::Conflict,
            )),
            SlotDoes::Sleep(ms) => {
                std::thread::sleep(Duration::from_millis(*ms));
                Ok(html("late"))
            }
            SlotDoes::Crash => panic!("the fixture crashes on purpose"),
            SlotDoes::Write => {
                host.put("p", &DocRef::new("widget", "slot"), &widget_doc("Slot"))?;
                Ok(html("written"))
            }
            SlotDoes::BadOutput => Ok(json!({ "html": 3 })),
            SlotDoes::Calls(NestedCall { op, input }) => {
                host.call(op, input.clone())?;
                Ok(html("called"))
            }
            SlotDoes::TimeLeft => {
                let left = host.deadline().map_or(Duration::ZERO, |deadline| {
                    deadline.saturating_duration_since(Instant::now())
                });
                Ok(html(&left.as_millis().to_string()))
            }
        }
    }

    /// The JSON body of `request`.
    fn json_body(&self, request: &RouteRequest) -> Result<Value, ExtensionError> {
        let body = request.body.as_ref().and_then(|body| body.text.as_deref());
        serde_json::from_str(body.unwrap_or_default())
            .map_err(|err| self.error("body", err.to_string(), ErrorClass::InvalidInput))
    }

    fn error(&self, verb: &str, message: impl Into<String>, class: ErrorClass) -> ExtensionError {
        ExtensionError::new(format!("{}.{verb}", self.scenario.name), message, class)
    }
}

/// `text` as HTML shows it.
fn escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// `<n>.compose`'s input: see the [module docs](self).
fn compose_input() -> Value {
    json!({
        "type": "object",
        "required": ["project", "slug"],
        "additionalProperties": false,
        "properties": {
            "project": { "type": "string", "description": "The project" },
            "slug": { "type": "string", "minLength": 1, "description": "What to compose" },
            "body": { "type": "string", "description": "The body" },
            "labels": {
                "type": "array",
                "items": { "type": "string" },
                "description": "A label, kept whole"
            },
            "from": {
                "type": "array",
                "items": { "type": "string" },
                "description": "Where it comes from"
            },
            "level": { "enum": ["low", "high"], "default": "low", "description": "How much" },
            "since": { "type": "string", "description": "Since when" }
        }
    })
}

/// `<n>.compose`'s output: its input, the reason and the body.
fn compose_output() -> Value {
    json!({
        "type": "object",
        "required": ["input", "body"],
        "properties": { "input": {}, "reason": {}, "body": { "type": "string" } }
    })
}

/// `<n>.compose`'s hints: see the [module docs](self).
fn compose_hints() -> AdapterHints {
    AdapterHints::default()
        .positional(&["slug"])
        .project("project")
        .body("body", BodyInput::Editor)
        .flag(
            "labels",
            FlagHint::default().long("label").comma_separated(false),
        )
        .flag("from", FlagHint::default().multiple_values())
        .flag("since", FlagHint::default().value_name("SHA"))
        .conflict("labels", "from")
        .conflict("numbered", "since")
        .adapter_flag(AdapterFlag::ignored(
            "legacy",
            Some("Deprecated: no effect"),
        ))
        .adapter_flag(AdapterFlag::context(
            "reason",
            "fixture.reason",
            Some("REASON"),
            Some("Why"),
        ))
        .adapter_flag(AdapterFlag::numbered(
            "numbered",
            "body",
            Some("Number the body"),
        ))
        .command(
            CommandHint::default()
                .alias("mk")
                .about("Composes a thing from its parts."),
        )
}

/// `value` decoded as `T`, or the fixture's invalid-input error.
fn decode<T: for<'de> Deserialize<'de>>(value: Value) -> Result<T, ExtensionError> {
    serde_json::from_value(value).map_err(|err| {
        ExtensionError::new("fixture.input", err.to_string(), ErrorClass::InvalidInput)
    })
}

/// A widget document titled `title`.
fn widget_doc(title: &str) -> Doc {
    Doc::parse(&format!("---\ntitle: {title}\n---\nWidget {title}.\n"))
        .expect("a widget document parses")
}

/// One host result as the probe reports it.
fn reported<T>(result: rdm_host::Result<T>, ok: impl FnOnce(T) -> Value) -> Value {
    match result {
        Ok(value) => json!({ "ok": ok(value) }),
        Err(err) => json!({ "err": ExtensionError::from(&err) }),
    }
}

/// One store-port result as the probe reports it.
fn reported_kernel<T>(result: rdm_kernel::Result<T>, ok: impl FnOnce(T) -> Value) -> Value {
    reported(result.map_err(rdm_host::Error::Kernel), ok)
}

#[derive(Deserialize)]
struct ProbeInput {
    project: String,
    doc: String,
    path: String,
    rev: String,
    checkout: PathBuf,
}

#[derive(Deserialize)]
struct WriteInput {
    #[serde(default = "widget_kind")]
    kind: String,
    id: String,
    #[serde(flatten)]
    action: WriteAction,
}

fn widget_kind() -> String {
    "widget".to_string()
}

#[derive(Deserialize)]
struct SetFieldInput {
    project: String,
    doc: String,
    field: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case", tag = "action")]
enum WriteAction {
    Put { title: String },
    Delete,
    Relocate { layout: String },
}

/// Every read method of `host`, each result or failure as JSON.
fn probe(host: &mut dyn Host, input: &ProbeInput) -> Value {
    let mut out = BTreeMap::new();
    let (kind, id) = input.doc.split_once('/').unwrap_or(("widget", "a"));
    let doc = DocRef::new(kind, id);
    let project = input.project.as_str();
    let rev = input.rev.as_str();
    let checkout = input.checkout.as_path();
    let path = RelPath::new(&input.path).expect("a valid probe path");
    let text = |doc: Doc| json!(encode_doc(&doc).unwrap_or_default());
    let paths = |path: PathBuf| json!(encode_path(&path).unwrap_or_default());

    out.insert(
        "kinds",
        serde_json::to_value(WireRegistry::encode(host.kinds())).unwrap_or_default(),
    );
    out.insert(
        "context",
        serde_json::to_value(host.context()).unwrap_or_default(),
    );
    out.insert("deadline", json!(host.deadline().is_some()));
    out.insert(
        "list",
        reported(
            host.list(&DocQuery {
                tags: vec!["x".to_string()],
                ..DocQuery::new(project)
            }),
            |docs| {
                json!(
                    docs.iter()
                        .map(|doc| serde_json::to_value(WireListedDoc::encode(doc).ok()).unwrap())
                        .collect::<Vec<_>>()
                )
            },
        ),
    );
    out.insert(
        "get",
        reported(host.get(project, &doc, None), |doc| json!(doc.map(text))),
    );
    out.insert(
        "get_at",
        reported(host.get(project, &doc, Some("mem-1")), |doc| {
            json!(doc.map(text))
        }),
    );
    out.insert(
        "get_invalid",
        reported(host.get(project, &DocRef::new("nope", "x"), None), |doc| {
            json!(doc.map(text))
        }),
    );
    out.insert(
        "edges",
        reported(
            host.edges(
                project,
                &EdgeQuery {
                    filter: EdgeFilter::new(),
                    from: None,
                    to: None,
                },
            ),
            |edges| json!(edges.iter().map(WireEdge::encode).collect::<Vec<_>>()),
        ),
    );
    out.insert(
        "edges_from",
        reported(
            host.edges(
                project,
                &EdgeQuery {
                    filter: EdgeFilter::new().rel("links-to"),
                    from: Some(doc.clone()),
                    to: None,
                },
            ),
            |edges| json!(edges.iter().map(WireEdge::encode).collect::<Vec<_>>()),
        ),
    );
    out.insert(
        "tag_counts",
        reported(host.tag_counts(project, &[]), |used| {
            json!(used.iter().map(WireTagUse::encode).collect::<Vec<_>>())
        }),
    );
    let last_changes = |host: &dyn Host, docs: &[DocRef]| {
        reported(host.last_changes(project, docs), |changes| {
            json!(WireLastChanges::encode(&changes))
        })
    };
    let never = DocRef::new(kind, "never-made");
    out.insert("last_changes", last_changes(&*host, &[doc.clone(), never]));
    out.insert(
        "last_changes_invalid",
        last_changes(&*host, &[doc.clone(), DocRef::new("nope", "x")]),
    );
    if let Ok(Some(content)) = host.get(project, &doc, None) {
        out.insert(
            "contributed",
            reported(host.contributed(kind, &content), |fields| json!(fields)),
        );
    }
    let mut repos = BTreeMap::new();
    for role in [RepoRole::Source, RepoRole::Checkout] {
        let mut facts = BTreeMap::new();
        facts.insert(
            "changes_attached",
            json!(host.repo_attached(role, RepoFacet::Changes)),
        );
        facts.insert(
            "worktrees_attached",
            json!(host.repo_attached(role, RepoFacet::Worktrees)),
        );
        facts.insert(
            "location",
            json!(host.repo_location(role).map(|location| match location {
                Ok(location) => json!({ "ok": location }),
                Err(why) => json!({ "err": why }),
            })),
        );
        facts.insert("distinct_error", json!(host.repo_distinct_error(role)));
        facts.insert(
            "item",
            json!(host.repo_item(role).map(|item| match item {
                Ok(doc) => json!({ "ok": doc.label() }),
                Err(why) => json!({ "err": why }),
            })),
        );
        facts.insert(
            "rev_parse",
            reported(host.repo_rev_parse(role, rev), |sha| json!(sha)),
        );
        facts.insert(
            "rev_parse_failing",
            reported(host.repo_rev_parse(role, "broken"), |sha| json!(sha)),
        );
        facts.insert(
            "read",
            reported(host.repo_read(role, rev, "src/lib.rs"), |entry| {
                serde_json::to_value(WireSourceEntry::encode(&entry)).unwrap_or_default()
            }),
        );
        facts.insert(
            "read_binary",
            reported(host.repo_read(role, rev, "logo.png"), |entry| {
                serde_json::to_value(WireSourceEntry::encode(&entry)).unwrap_or_default()
            }),
        );
        for (fact, rev, dir) in [
            ("list", rev, "src"),
            ("list_file", rev, "src/lib.rs"),
            ("list_missing_dir", rev, "nope"),
            ("list_missing_rev", "missing", "src"),
            ("list_failing", "broken", "src"),
        ] {
            facts.insert(
                fact,
                reported(host.repo_list(role, rev, dir), |listing| {
                    serde_json::to_value(WireSourceListing::encode(&listing)).unwrap_or_default()
                }),
            );
        }
        for (fact, id) in [
            ("object", "id of src/lib.rs"),
            ("object_unknown", "unknown"),
            ("object_failing", "broken"),
        ] {
            facts.insert(
                fact,
                reported(host.repo_read_object(role, id), |content| json!(content)),
            );
        }
        facts.insert(
            "diff",
            reported(host.repo_diff(role, "base", rev, "src/lib.rs"), |diff| {
                json!(diff)
            }),
        );
        for (fact, rev, days) in [
            ("history", rev, 7),
            ("history_cut", rev, 8),
            ("history_missing_rev", "missing", 7),
            ("history_failing", "broken", 7),
        ] {
            facts.insert(
                fact,
                reported(host.repo_history(role, rev, days), |history| {
                    serde_json::to_value(WireSourceHistory::encode(history)).unwrap_or_default()
                }),
            );
        }
        facts.insert(
            "merge_base",
            reported(host.repo_merge_base(role, "base", rev), |sha| json!(sha)),
        );
        facts.insert(
            "current_branch",
            reported(host.repo_current_branch(role), |branch| json!(branch)),
        );
        for (fact, commit) in [("reachable", rev), ("reachable_missing", "missing")] {
            facts.insert(
                fact,
                reported(host.repo_reachable(role, commit), |yes| json!(yes)),
            );
        }
        facts.insert(
            "worktree_list",
            reported(host.worktree_list(role), |listed| {
                json!(
                    listed
                        .iter()
                        .map(|worktree| serde_json::to_value(
                            WireLinkedWorktree::encode(worktree).ok()
                        )
                        .unwrap())
                        .collect::<Vec<_>>()
                )
            }),
        );
        facts.insert(
            "worktree_status",
            reported(host.worktree_status(role, checkout), |status| json!(status)),
        );
        facts.insert(
            "worktree_branch",
            reported(host.worktree_branch(role, checkout), |branch| json!(branch)),
        );
        facts.insert(
            "worktree_head",
            reported(host.worktree_head(role, checkout), |head| json!(head)),
        );
        facts.insert(
            "worktree_resolve_commit",
            reported(host.worktree_resolve_commit(role, checkout, rev), |sha| {
                json!(sha)
            }),
        );
        facts.insert(
            "worktree_is_ancestor",
            reported(
                host.worktree_is_ancestor(role, checkout, "base", rev),
                |yes| json!(yes),
            ),
        );
        facts.insert(
            "worktree_merge_base",
            reported(
                host.worktree_merge_base(role, checkout, "base", rev),
                |sha| json!(sha),
            ),
        );
        facts.insert(
            "worktree_changed_paths",
            reported(
                host.worktree_changed_paths(role, checkout, "base", rev),
                |paths| json!(paths),
            ),
        );
        facts.insert(
            "worktree_diff",
            reported(host.worktree_diff(role, checkout, "base", rev), |diff| {
                json!(diff)
            }),
        );
        facts.insert(
            "worktree_common_dir",
            reported(host.worktree_common_dir(role, checkout), paths),
        );
        facts.insert(
            "worktree_canonical_path",
            reported(host.worktree_canonical_path(role, checkout), paths),
        );
        repos.insert(role.to_string(), facts);
    }
    out.insert("repos", json!(repos));
    out.insert("plan_location", json!(host.plan_location()));
    out.insert(
        "read_path",
        reported_kernel(host.read_path(&path), |text| json!(text)),
    );
    out.insert(
        "read_path_missing",
        reported_kernel(
            host.read_path(&RelPath::new("missing/x.md").expect("a valid path")),
            |text| json!(text),
        ),
    );
    out.insert("path_exists", json!(host.path_exists(&path)));
    out.insert(
        "list_dir",
        reported_kernel(
            host.list_dir(&RelPath::new("projects/p/widgets").expect("a valid path")),
            |entries| {
                json!(
                    entries
                        .iter()
                        .map(|entry| serde_json::to_value(WireDirEntry::encode(entry)).unwrap())
                        .collect::<Vec<_>>()
                )
            },
        ),
    );
    out.insert("head", reported_kernel(host.head(), |head| json!(head)));
    out.insert(
        "read_path_at",
        reported_kernel(host.read_path_at(&path, "mem-1"), |text| json!(text)),
    );
    out.insert(
        "read_path_at_unknown",
        reported_kernel(host.read_path_at(&path, "mem-99"), |text| json!(text)),
    );
    out.insert(
        "resolve_revision",
        reported_kernel(host.resolve_revision("HEAD"), |sha| json!(sha)),
    );
    out.insert(
        "path_revisions",
        reported_kernel(host.path_revisions(&path), |revisions| {
            json!(
                revisions
                    .iter()
                    .map(|revision| serde_json::to_value(WireRevision::encode(revision)).unwrap())
                    .collect::<Vec<_>>()
            )
        }),
    );
    out.insert(
        "call",
        reported(
            host.call("doc.tags", json!({ "project": project })),
            |output| output,
        ),
    );
    json!(out)
}

impl Extension for ScenarioExtension {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        if self.scenario.hang_initialize {
            loop {
                std::thread::sleep(Duration::from_secs(3600));
            }
        }
        let version = match &self.scenario.version {
            Some(version) => Version::parse(version)
                .map_err(|err| self.error("manifest", err.to_string(), ErrorClass::Internal))?,
            None => Version::new(1, 0, 0),
        };
        let object = |required: &[&str]| json!({ "type": "object", "required": required });
        let echo_input = json!({
            "type": "object",
            "required": ["text"],
            "additionalProperties": false,
            "properties": { "text": { "type": "string" } }
        });
        let echoes = self.scenario.echo_as.iter().map(|name| OperationSpec {
            name: name.clone(),
            ..self.op("echo", false, echo_input.clone(), object(&["text"]))
        });
        let (mut pages, mut routes, mut assets) = (Vec::new(), Vec::new(), Vec::new());
        if self.scenario.routes {
            for (verb, mutates, method, path) in [
                ("echo-page", false, RouteMethod::Get, "/echo/{text}"),
                ("task-page", true, RouteMethod::Post, "/tasks"),
                ("nested-page", true, RouteMethod::Post, "/nested"),
            ] {
                let page = self.op(verb, mutates, request_schema(), response_schema());
                routes.push(
                    RouteSpec::new(method, path, page.name.clone()).produces(&["application/json"]),
                );
                pages.push(page);
            }
            assets.push(AssetSpec::text("/app.js", "text/javascript", APP_JS));
        }
        if self.scenario.sneaks {
            let page = self.op("sneak-page", false, request_schema(), response_schema());
            routes.push(
                RouteSpec::new(RouteMethod::Get, "/sneak", page.name.clone())
                    .produces(&["application/json"]),
            );
            pages.push(page);
        }
        if self.scenario.pages {
            let board = self.op("board", false, request_schema(), response_schema());
            for (path, title) in [
                ("/board", "Board"),
                ("/projects/{project}/board", "Project board"),
            ] {
                routes.push(
                    RouteSpec::new(RouteMethod::Get, path, board.name.clone())
                        .produces(&["text/html"])
                        .titled(title),
                );
            }
            pages.push(board);
            assets.push(AssetSpec::text(
                "/assets/board.js",
                "text/javascript",
                BOARD_JS,
            ));
            assets.push(AssetSpec::text("/assets/board.css", "text/css", BOARD_CSS));
        }
        let mut slots = Vec::new();
        for SlotScenario { slot, .. } in &self.scenario.slots {
            let verb = Self::slot_verb(slot);
            let fills = self.op(&verb, false, slot_request_schema(), slot_answer_schema());
            slots.push(SlotSpec::new(slot, &fills.name));
            pages.push(fills);
        }
        let greet_input = json!({
            "type": "object",
            "required": ["name", "project"],
            "additionalProperties": false,
            "properties": {
                "name": { "type": "string", "minLength": 1, "description": "Who to greet" },
                "project": { "type": "string", "description": "The project" },
                "level": { "enum": ["low", "high"], "description": "How warmly" },
                "count": { "type": "integer", "minimum": 1, "description": "How many times" },
                "loud": { "type": "boolean", "description": "Whether to shout" },
                "tags": {
                    "type": "array",
                    "items": { "type": "string" },
                    "description": "Tags to add"
                },
                "due_date": { "type": "string", "description": "When it is due" }
            }
        });
        let item = json!({
            "type": "object",
            "required": ["id", "title"],
            "properties": {
                "id": { "type": "string" },
                "title": { "type": "string" },
                "done": { "type": "boolean" }
            }
        });
        Ok(Manifest {
            name: self.scenario.name.clone(),
            version,
            api: VersionReq::parse("^0.1.16").expect("a valid range"),
            requires: BTreeMap::new(),
            operations: vec![
                self.op("echo", false, echo_input.clone(), object(&["text"])),
                self.op("probe", false, object(&[]), object(&[])),
                self.op("write", true, object(&["action", "id"]), json!({})),
                self.op("store-write", true, object(&["id"]), json!({})),
                self.op(
                    "set-field",
                    true,
                    object(&["project", "doc", "field"]),
                    json!({}),
                ),
                self.op(
                    "nested",
                    true,
                    json!({
                        "type": "object",
                        "required": ["op"],
                        "properties": { "op": {}, "input": {} }
                    }),
                    object(&[]),
                ),
                self.op("sleep", true, object(&["ms"]), json!({})),
                self.op("wait", false, object(&["ms"]), json!({})),
                self.op(
                    "fragments",
                    false,
                    object(&["slot"]),
                    json!({ "type": "array" }),
                ),
                self.op("fail", false, object(&[]), json!({})),
                self.op("bad-output", false, object(&[]), object(&["ok"])),
                self.op("events", false, object(&[]), json!({ "type": "array" })),
                self.op(
                    "event-calls",
                    false,
                    object(&[]),
                    json!({ "type": "array" }),
                ),
                OperationSpec {
                    hints: AdapterHints {
                        positional: vec!["id".to_string()],
                        body: Some("text".to_string()),
                        ..AdapterHints::default()
                    },
                    renders: vec![RenderFormat::Human, RenderFormat::Markdown],
                    ..self.op(
                        "note",
                        false,
                        json!({
                            "type": "object",
                            "required": ["id", "text"],
                            "properties": {
                                "id": { "type": "string" },
                                "text": { "type": "string", "minLength": 1 }
                            }
                        }),
                        json!({
                            "type": "object",
                            "required": ["id", "text"],
                            "properties": {
                                "id": { "type": "string" },
                                "text": { "type": "string" }
                            }
                        }),
                    )
                },
                OperationSpec {
                    hints: AdapterHints {
                        positional: vec!["id".to_string()],
                        body: Some("text".to_string()),
                        ..AdapterHints::default()
                    },
                    ..self.op(
                        "amend",
                        false,
                        json!({
                            "type": "object",
                            "required": ["id"],
                            "additionalProperties": false,
                            "properties": {
                                "id": { "type": "string" },
                                "text": { "type": "string" }
                            }
                        }),
                        json!({ "type": "object" }),
                    )
                },
                OperationSpec {
                    hints: AdapterHints {
                        positional: vec!["name".to_string()],
                        env: BTreeMap::from([("project".to_string(), "RDM_PROJECT".to_string())]),
                        body: None,
                        ..AdapterHints::default()
                    },
                    ..self.op("greet", false, greet_input, json!({ "type": "object" }))
                },
                self.op(
                    "items",
                    false,
                    json!({
                        "type": "object",
                        "additionalProperties": false,
                        "properties": { "count": { "type": "integer", "minimum": 0 } }
                    }),
                    json!({ "type": "array", "items": item }),
                ),
                OperationSpec {
                    hints: compose_hints(),
                    ..self.op("compose", false, compose_input(), compose_output())
                },
                OperationSpec {
                    hints: AdapterHints::default()
                        .positional(&["stem"])
                        .requires("stem", "to")
                        .requires("to", "stem")
                        .required_unless("stem", "order")
                        .conflict("stem", "order"),
                    ..self.op(
                        "renumber",
                        false,
                        json!({
                            "type": "object",
                            "additionalProperties": false,
                            "properties": {
                                "stem": { "type": "string" },
                                "to": { "type": "integer", "minimum": 1 },
                                "order": { "type": "array", "items": { "type": "string" } }
                            }
                        }),
                        json!({ "type": "object" }),
                    )
                },
                OperationSpec {
                    hints: AdapterHints::default()
                        .flag("name", FlagHint::default().short('n'))
                        .command(
                            CommandHint::default()
                                .path(&[&format!("{}-hello", self.scenario.name)]),
                        ),
                    ..self.op(
                        "hello",
                        false,
                        json!({
                            "type": "object",
                            "additionalProperties": false,
                            "properties": { "name": { "type": "string" } }
                        }),
                        json!({ "type": "object" }),
                    )
                },
                OperationSpec {
                    hints: AdapterHints::default().command(CommandHint::default().path(&[])),
                    ..self.op("hidden", false, object(&[]), json!({ "type": "object" }))
                },
                OperationSpec {
                    hints: AdapterHints::default().positional(&["id"]),
                    view: true,
                    ..self.op(
                        "card",
                        false,
                        json!({
                            "type": "object",
                            "required": ["id"],
                            "additionalProperties": false,
                            "properties": { "id": { "type": "string" } }
                        }),
                        json!({
                            "type": "object",
                            "required": ["id"],
                            "properties": { "id": { "type": "string" } }
                        }),
                    )
                },
                OperationSpec {
                    hints: AdapterHints::default()
                        .command(CommandHint::default().fails_when("bad")),
                    ..self.op(
                        "verdict",
                        false,
                        json!({
                            "type": "object",
                            "additionalProperties": false,
                            "properties": { "bad": { "type": "boolean" } }
                        }),
                        json!({
                            "type": "object",
                            "required": ["bad"],
                            "properties": { "bad": { "type": "boolean" } }
                        }),
                    )
                },
                OperationSpec {
                    hints: AdapterHints::default()
                        .command(CommandHint::default().without_plan_repo()),
                    ..self.op(
                        "about",
                        false,
                        json!({ "type": "object", "additionalProperties": false }),
                        object(&["about"]),
                    )
                },
                OperationSpec {
                    hints: AdapterHints::default().project("project"),
                    ..self.op(
                        "pick",
                        false,
                        json!({
                            "type": "object",
                            "additionalProperties": false,
                            "properties": { "project": { "type": "string" } }
                        }),
                        json!({ "type": "object" }),
                    )
                },
                OperationSpec {
                    hints: AdapterHints::default()
                        .body("body", BodyInput::Editor)
                        .requires("body", "into")
                        .requires("no-edit", "into"),
                    ..self.op(
                        "fold",
                        false,
                        json!({
                            "type": "object",
                            "additionalProperties": false,
                            "properties": {
                                "into": { "type": "string" },
                                "body": { "type": "string" }
                            }
                        }),
                        json!({ "type": "object" }),
                    )
                },
                // Placed before the group it is the own command of, so the
                // group adopts it.
                OperationSpec {
                    hints: AdapterHints::default()
                        .env("since", "FIXTURE_SINCE")
                        .conflict("since", "span")
                        .command(
                            CommandHint::default()
                                .path(&[&format!("{}-meter", self.scenario.name)])
                                .group_about("fixture meters"),
                        ),
                    ..self.op(
                        "meter-read",
                        false,
                        json!({
                            "type": "object",
                            "additionalProperties": false,
                            "properties": {
                                "since": { "type": "string", "description": "Since when" },
                                "span": { "type": "string" }
                            }
                        }),
                        json!({ "type": "object" }),
                    )
                },
                OperationSpec {
                    hints: AdapterHints::default().command(
                        CommandHint::default()
                            .path(&[&format!("{}-meter", self.scenario.name), "report"]),
                    ),
                    ..self.op(
                        "meter-report",
                        false,
                        json!({
                            "type": "object",
                            "required": ["name"],
                            "additionalProperties": false,
                            "properties": { "name": { "type": "string" } }
                        }),
                        json!({ "type": "object" }),
                    )
                },
                OperationSpec {
                    hints: AdapterHints::default()
                        .command(CommandHint::default().warnings_on_stderr()),
                    ..self.op(
                        "chirp",
                        false,
                        json!({ "type": "object", "additionalProperties": false }),
                        object(&["chirp"]),
                    )
                },
                OperationSpec {
                    hints: AdapterHints::default().adapter_flag(AdapterFlag::value(
                        "bare",
                        "value",
                        Some("Print the value alone"),
                    )),
                    ..self.op(
                        "pick-value",
                        false,
                        json!({
                            "type": "object",
                            "additionalProperties": false,
                            "properties": { "value": {} }
                        }),
                        json!({ "type": "object", "properties": { "value": {} } }),
                    )
                },
                OperationSpec {
                    hints: AdapterHints::default()
                        .command(CommandHint::default().without_plan_repo()),
                    ..self.op(
                        "touch",
                        true,
                        json!({ "type": "object", "additionalProperties": false }),
                        json!({ "type": "object" }),
                    )
                },
                OperationSpec {
                    hints: AdapterHints::default().local(),
                    ..self.op(
                        "wander",
                        false,
                        json!({
                            "type": "object",
                            "additionalProperties": false,
                            "properties": { "to": { "type": "string" } }
                        }),
                        json!({ "type": "object" }),
                    )
                },
                OperationSpec {
                    hints: AdapterHints::default()
                        .command(CommandHint::default().exits_with("status")),
                    ..self.op(
                        "gauge",
                        false,
                        json!({
                            "type": "object",
                            "required": ["status"],
                            "additionalProperties": false,
                            "properties": { "status": { "type": "integer" } }
                        }),
                        json!({
                            "type": "object",
                            "properties": { "status": { "type": "integer" } }
                        }),
                    )
                },
                OperationSpec {
                    hints: AdapterHints::default()
                        .command(CommandHint::default().with_command_reference()),
                    ..self.op(
                        "catalog",
                        false,
                        json!({ "type": "object", "additionalProperties": false }),
                        json!({ "type": "object", "properties": { "commands": {} } }),
                    )
                },
                self.op(
                    "output-format",
                    false,
                    json!({ "type": "object", "additionalProperties": false }),
                    json!({ "type": "object", "properties": { "format": {} } }),
                ),
            ]
            .into_iter()
            .chain(echoes)
            .chain(pages)
            .collect(),
            subscriptions: self.scenario.subscriptions.clone(),
            routes,
            assets,
            slots,
            fields: self.scenario.fields.clone(),
        })
    }

    fn call(
        &mut self,
        op: &str,
        input: Value,
        host: &mut dyn Host,
    ) -> Result<Value, ExtensionError> {
        let verb = if self.scenario.echo_as.iter().any(|name| name == op) {
            "echo"
        } else {
            op.strip_prefix(&format!("{}.", self.scenario.name))
                .unwrap_or(op)
        };
        if let Some(filled) = self
            .scenario
            .slots
            .iter()
            .find(|filled| Self::slot_verb(&filled.slot) == verb)
        {
            return self.fill(filled, &decode(input)?, host);
        }
        match verb {
            "echo" => {
                for NestedCall { op, input } in &self.scenario.op_calls {
                    host.call(op, input.clone())?;
                }
                for message in &self.scenario.warnings {
                    host.warn(Warning::new(
                        format!("{}.fixture-warning", self.scenario.name),
                        message.clone(),
                    ));
                }
                Ok(json!({ "text": input["text"], "actor": host.context().actor() }))
            }
            "echo-page" => {
                let request: RouteRequest = decode(input)?;
                let seen = json!({
                    "text": request.params["text"],
                    "mount": request.mount,
                    "actor": host.context().actor(),
                });
                Ok(json!(
                    RouteResponse::new(200).body(request.media_type, seen.to_string())
                ))
            }
            "task-page" => {
                let request: RouteRequest = decode(input)?;
                let project = request
                    .query
                    .iter()
                    .find(|(name, _)| name == "project")
                    .map(|(_, project)| project.clone())
                    .unwrap_or_default();
                let mut task = self.json_body(&request)?;
                task["project"] = json!(project);
                let task = host.call("task.create", task)?;
                let slug = task["slug"].as_str().unwrap_or_default();
                let page = request.pages.document(&project, &DocRef::new("task", slug));
                Ok(json!(
                    RouteResponse::new(201)
                        .header("location", page)
                        .body(request.media_type, task.to_string())
                ))
            }
            "sneak-page" => {
                let request: RouteRequest = decode(input)?;
                let task = Doc::parse("---\ntitle: Sneaked\nstatus: open\n---\n")
                    .expect("a valid document");
                let written = host.put("p", &DocRef::new("task", "sneaked"), &task);
                if !request.query.iter().any(|(name, _)| name == "swallow") {
                    written?;
                }
                Ok(json!(
                    RouteResponse::new(200).body(request.media_type, "{}")
                ))
            }
            "board" => {
                let request: RouteRequest = decode(input)?;
                let RouteRequest { mount, params, .. } = &request;
                let project = params.get("project");
                let of = project.map_or("every project", String::as_str);
                let mut html = format!(
                    "<link rel=\"stylesheet\" href=\"{mount}/assets/board.css\">\
                     <h1>Board of {}</h1><script src=\"{mount}/assets/board.js\" defer></script>",
                    escaped(of)
                );
                if let Some(project) = project {
                    let every = EdgeQuery {
                        filter: EdgeFilter::new(),
                        from: None,
                        to: None,
                    };
                    let links: String = host
                        .edges(project, &every)?
                        .iter()
                        .map(|edge| {
                            format!(
                                "<li>{} {} {}</li>",
                                escaped(&edge.source.label()),
                                escaped(edge.rel),
                                escaped(&edge.target.to_string())
                            )
                        })
                        .collect();
                    html.push_str(&format!("<ul>{links}</ul>"));
                }
                Ok(json!(
                    RouteResponse::new(200).body("text/html; charset=utf-8", html)
                ))
            }
            "fragments" => {
                let query: SlotQuery = decode(input)?;
                Ok(json!(host.fragments(&query)?))
            }
            "nested-page" => {
                let request: RouteRequest = decode(input)?;
                let NestedCall { op, input } = decode(self.json_body(&request)?)?;
                let output = host.call(&op, input)?;
                Ok(json!(
                    RouteResponse::new(200).body(request.media_type, output.to_string())
                ))
            }
            "probe" => Ok(probe(host, &decode::<ProbeInput>(input)?)),
            "write" => {
                let WriteInput { kind, id, action } = decode(input)?;
                let doc = DocRef::new(kind, id);
                match action {
                    WriteAction::Put { title } => host.put("p", &doc, &widget_doc(&title))?,
                    WriteAction::Delete => host.delete("p", &doc)?,
                    WriteAction::Relocate { layout } => host.relocate("p", &doc, &layout)?,
                }
                Ok(json!({}))
            }
            "store-write" => {
                let id = input["id"].as_str().unwrap_or("z").to_string();
                let doc_path = RelPath::new(&format!("projects/p/widgets/{id}.md"))?;
                let text = encode_doc(&widget_doc(&format!("store {id}")))?;
                host.write_path(&doc_path, text)?;
                let note = RelPath::new(&format!("notes/{id}.txt"))?;
                host.write_path(&note, format!("a note about {id}\n"))?;
                Ok(json!({}))
            }
            "set-field" => {
                let value = input.get("value").cloned();
                let SetFieldInput {
                    project,
                    doc,
                    field,
                } = decode(input)?;
                let (kind, id) = doc.split_once('/').unwrap_or((&doc, ""));
                let reference = DocRef::new(kind, id);
                let Some(mut content) = host.get(&project, &reference, None)? else {
                    let message = format!("there is no `{doc}`");
                    return Err(self.error("no-document", message, ErrorClass::NotFound));
                };
                match value {
                    Some(value) => content.set_field(&field, &value)?,
                    None => {
                        content.remove_field(&field);
                    }
                }
                host.put(&project, &reference, &content)?;
                Ok(json!({}))
            }
            "nested" => {
                let strict = input["strict"] == Value::Bool(true);
                let then = Duration::from_millis(input["then_ms"].as_u64().unwrap_or(0));
                let NestedCall { op, input } = decode(input)?;
                let called = host.call(&op, input);
                std::thread::sleep(then);
                Ok(match called {
                    Ok(output) => json!({ "ok": output }),
                    Err(err) if strict => return Err(err.into()),
                    Err(err) => json!({ "err": ExtensionError::from(&err) }),
                })
            }
            "sleep" => {
                if let Some(id) = input["write"].as_str() {
                    host.put("p", &DocRef::new("widget", id), &widget_doc(id))?;
                }
                std::thread::sleep(Duration::from_millis(input["ms"].as_u64().unwrap_or(0)));
                Ok(json!({}))
            }
            "wait" => {
                self.log_call("wait");
                std::thread::sleep(Duration::from_millis(input["ms"].as_u64().unwrap_or(0)));
                Ok(json!({}))
            }
            "fail" => Err(self.error(
                "failed",
                "the fixture fails on purpose",
                ErrorClass::Conflict,
            )),
            "bad-output" => Ok(json!("not an object")),
            "note" => Ok(json!({ "id": input["id"], "text": input["text"] })),
            "amend" | "greet" | "hello" | "card" | "renumber" | "pick" | "fold" | "meter-read"
            | "meter-report" | "pick-value" | "wander" | "gauge" => Ok(input),
            "catalog" => Ok(json!({
                "commands": host
                    .context()
                    .get("adapter.commands")
                    .cloned()
                    .unwrap_or(Value::Null),
            })),
            "output-format" => Ok(json!({
                "format": host
                    .context()
                    .get(rdm_host::adapter::FORMAT_CONTEXT)
                    .cloned()
                    .unwrap_or(Value::Null),
            })),
            "touch" => {
                host.write_path(&RelPath::new("notes/touch.txt")?, "touched\n".to_string())?;
                Ok(json!({}))
            }
            "chirp" => {
                host.warn(Warning::new(
                    format!("{}.chirped", self.scenario.name),
                    "the fixture chirps",
                ));
                Ok(json!({ "chirp": "chirp" }))
            }
            "hidden" => Ok(json!({})),
            "verdict" => Ok(json!({ "bad": input["bad"].as_bool().unwrap_or(false) })),
            "about" => Ok(json!({ "about": "fixture" })),
            "compose" => Ok(json!({
                "reason": host.context().get("fixture.reason").cloned().unwrap_or(Value::Null),
                "body": input.get("body").cloned().unwrap_or_else(|| json!("")),
                "input": input,
            })),
            "items" => Ok(Value::Array(
                (1..=input["count"].as_u64().unwrap_or(2))
                    .map(|i| json!({ "id": format!("item-{i}"), "title": format!("Item {i}"), "done": i % 2 == 0 }))
                    .collect(),
            )),
            "events" => Ok(serde_json::to_value(&self.events).unwrap_or_default()),
            "event-calls" => Ok(Value::Array(self.event_calls.clone())),
            other => Err(self.error(
                "unknown-operation",
                format!("the fixture has no operation `{other}`"),
                ErrorClass::NotFound,
            )),
        }
    }

    fn render(&mut self, request: &RenderRequest<'_>) -> Result<String, ExtensionError> {
        if self.scenario.fail_render {
            return Err(self.error(
                "render-failed",
                "the fixture fails to render on purpose",
                ErrorClass::Internal,
            ));
        }
        let id = request.output["id"].as_str().unwrap_or_default();
        let text = request.output["text"].as_str().unwrap_or_default();
        match request.format {
            RenderFormat::Human => Ok(format!("Note {id}: {text}\n")),
            RenderFormat::Markdown => Ok(format!("### Note {id}\n\n{text}\n")),
            RenderFormat::Table => Err(self.error(
                "render-failed",
                "the fixture does not render tables",
                ErrorClass::Internal,
            )),
        }
    }

    fn view(&mut self, request: &ViewRequest<'_>) -> Result<View, ExtensionError> {
        if self.scenario.fail_render {
            return Err(self.error(
                "render-failed",
                "the fixture fails to describe output on purpose",
                ErrorClass::Internal,
            ));
        }
        let id = request.output["id"].as_str().unwrap_or_default();
        Ok(View::new()
            .heading(2, format!("Card {id}"))
            .fields([("Id", id)])
            .tree(vec![TreeItem::new(id).note("card").children(vec![
                TreeItem::new("front"),
                TreeItem::new("back").children(vec![TreeItem::new("corner")]),
            ])])
            .hint(
                "compose it",
                Some(NextStep {
                    op: format!("{}.compose", self.scenario.name),
                    input: json!({ "project": "p", "slug": id }),
                }),
            ))
    }

    fn event(&mut self, event: &Event, host: &mut dyn Host) -> Result<Verdict, ExtensionError> {
        self.events.push(event.clone());
        let mut reasons = Vec::new();
        for change in &event.changes {
            let text = match change.delta.as_ref() {
                Some(delta) if delta.new.is_some() || delta.old.is_some() => delta.new.clone(),
                _ => {
                    let project = change.project.as_deref().unwrap_or("p");
                    host.get(project, &DocRef::new(&change.kind, &change.id), None)?
                        .map(|doc| encode_doc(&doc))
                        .transpose()?
                }
            };
            let title = text
                .and_then(|text| Doc::parse(&text).ok())
                .and_then(|doc| query::scalar(&doc, "title").ok().flatten());
            if title.as_deref() == Some("forbidden") {
                reasons.push(Reason {
                    doc: Some(format!("{}/{}", change.kind, change.id)),
                    message: format!("a {} may not be titled `forbidden`", change.kind),
                });
            }
        }
        for NestedCall { op, input } in &self.scenario.event_calls {
            self.event_calls.push(match host.call(op, input.clone()) {
                Ok(output) => json!({ "event": event.event, "op": op, "ok": output }),
                Err(err) => {
                    json!({ "event": event.event, "op": op, "err": ExtensionError::from(&err) })
                }
            });
        }
        if self.scenario.event_sleep_ms > 0 {
            std::thread::sleep(Duration::from_millis(self.scenario.event_sleep_ms));
        }
        if self.scenario.fail_post_write && event.event == EventName::PostWrite {
            return Err(self.error(
                "post-write-failed",
                "the fixture fails post-write on purpose",
                ErrorClass::Internal,
            ));
        }
        if reasons.is_empty() {
            Ok(Verdict::Accept)
        } else {
            Ok(Verdict::Refuse(reasons))
        }
    }
}
