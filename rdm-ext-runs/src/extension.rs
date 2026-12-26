//! The `runs` extension: its manifest, operation specs and dispatch over the
//! crate's own run, JSON and cost-report functions.

use rdm_core::model::Effort;
use rdm_extkit::Kit;
use rdm_extkit::schema::{
    array_of, described, enum_of, integer, object, object_with, project, slug, string,
    with_contributed,
};
use rdm_host::{
    AdapterHints, CommandHint, Extension, ExtensionError, FlagHint, Host, HostStore, Manifest,
    OperationSpec, View, ViewRequest, Warning,
};
use rdm_kernel::Timestamp;
use rdm_kernel::kind::DocRef;
use rdm_kernel::kind::KindSpec;
use rdm_transcript::FsTranscriptSource;
use rdm_transcript::transcript::{
    locate_session, locate_workflow_run, reap_session, reap_workflow_run,
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::json;
use crate::kind::RUN_KIND;
use crate::model::{Run, RunDriver, RunTarget};
use crate::ops::{self as runs, CreateRun, RecordRound, RunEnd, RunFilter};

/// The built-in `runs` extension.
#[derive(Debug, Default)]
pub struct RunsExtension;

impl RunsExtension {
    /// The extension's name.
    pub const NAME: &'static str = "runs";

    /// The extension.
    #[must_use]
    pub fn new() -> RunsExtension {
        RunsExtension
    }
}

const KIT: Kit = Kit::new(RunsExtension::NAME);

/// The variable the commands fall back to for a session uuid.
const SESSION_ENV: &str = "CLAUDE_CODE_SESSION_ID";

/// The variable in which a host, such as rdm's extension for pi, names the
/// sessions that it noted.
const SESSIONS_ENV: &str = "RDM_RUN_SESSION_UUIDS";

/// The keys every run (`run show --format json`) carries.
fn run_schema() -> Value {
    object_with(&["id", "project", "driver", "status", "started", "units"])
}

/// `name`'s spec, a command described in the shared rendering vocabulary
/// ([`RunsExtension::view`]).
fn spec(
    name: &str,
    summary: &str,
    input: Value,
    output: Value,
    mutates: bool,
    hints: AdapterHints,
) -> OperationSpec {
    OperationSpec {
        name: name.to_string(),
        summary: summary.to_string(),
        input,
        output,
        mutates,
        view: hints.command.is_some(),
        hints,
        renders: Vec::new(),
    }
}

/// The hints of a run or cost command: `positional` as given, its
/// `project` resolved as every command resolves one, and `command` placing
/// it.
fn command(positional: &[&str], command: CommandHint) -> AdapterHints {
    AdapterHints::default()
        .positional(positional)
        .project("project")
        .command(command)
}

/// `rdm run <verb>`, with its long help.
fn run_command(verb: &str, about: &str) -> CommandHint {
    CommandHint::default()
        .path(&["run", verb])
        .about(about)
        .group_about(RUN_ABOUT)
}

/// `rdm run`'s help line.
const RUN_ABOUT: &str = "Record what an autonomous-lane run drove, in which sessions, and each \
                         dispatched unit's time window and outcome";

/// `rdm cost`'s help line and long help.
const COST_ABOUT: &str = "Report the tokens a Claude Code session, or one Workflow run in it, \
                          spent, per model and per token class, with a per-source breakdown";
const COST_LONG: &str = "Reads the session transcripts under `$CLAUDE_CONFIG_DIR/projects` \
(default `~/.claude/projects`). Local and read-only: it needs no plan repo and never touches the \
network. Tokens only, no dollars. With no selector it reports the session named by \
`CLAUDE_CODE_SESSION_ID`. `--format json` prints the full report on stdout (warnings inside \
it).\n\n`rdm cost report --roadmap <slug>` instead joins the roadmap's run records to their \
sessions' spend by time window: tokens per roadmap and per phase. Unlike bare `rdm cost`, it \
reads the plan repo.";

/// A run id, as the run commands take it.
fn run_id() -> Value {
    described(slug(), "Run id")
}

/// The sessions that every command adds which writes a run.
fn noted_sessions() -> Value {
    described(
        array_of(string()),
        "Session uuids to add to the run, as its host noted them",
    )
}

/// The project a run belongs to.
fn run_project() -> Value {
    described(project(), "Project the run belongs to")
}

#[allow(clippy::too_many_lines)]
fn operations() -> Vec<OperationSpec> {
    vec![
        spec(
            "run.record",
            "Record a new open run and print its id",
            object(
                &["project", "driver"],
                json!({
                    "project": run_project(),
                    "driver": described(
                        enum_of(&["autopilot", "dispatch-phase"]),
                        "Which lane driver is opening the run: `autopilot` or `dispatch-phase`"
                    ),
                    "roadmap": described(slug(), "The roadmap the run drives"),
                    "task": described(slug(), "The task the run drives"),
                    "session_uuid": described(
                        string(),
                        "The Claude Code session uuid to record (overrides \
                         `CLAUDE_CODE_SESSION_ID`)"
                    ),
                    "session_uuids": noted_sessions(),
                    "args": described(string(), "Free-form invocation arguments of the driver")
                }),
            ),
            run_schema(),
            true,
            command(
                &[],
                run_command(
                    "record",
                    "The human output is the bare id on its own line, so `id=$(rdm run record \
                     ...)` captures it. The session uuid is `--session-uuid` if given, else the \
                     raw `CLAUDE_CODE_SESSION_ID`. A host that notes the sessions of a run \
                     itself names them in `RDM_RUN_SESSION_UUIDS`. A run without any session \
                     cannot be joined to spend.",
                )
                .warnings_on_stderr(),
            )
            .env("session_uuid", SESSION_ENV)
            .env("session_uuids", SESSIONS_ENV)
            .flag("session_uuid", FlagHint::default().value_name("UUID"))
            .flag(
                "args",
                FlagHint::default().value_name("TEXT").hyphen_values(),
            )
            .conflict("roadmap", "task")
            .required_unless("roadmap", "task")
            .required_unless("task", "roadmap"),
        ),
        spec(
            "run.unit-start",
            "Start a unit entry on an open run",
            object(
                &["project", "id", "unit"],
                json!({
                    "project": run_project(),
                    "id": run_id(),
                    "unit": described(
                        slug(),
                        "Phase stem or number on a roadmap run; the task slug on a task run"
                    ),
                    "session_uuids": noted_sessions()
                }),
            ),
            run_schema(),
            true,
            command(
                &["id"],
                run_command(
                    "unit-start",
                    "Refused while another unit of the run is still open. A second start of \
                     the same unit records the next attempt.",
                ),
            )
            .env("session_uuids", SESSIONS_ENV),
        ),
        spec(
            "run.unit-end",
            "End the run's open unit entry with an outcome",
            object(
                &["project", "id", "outcome"],
                json!({
                    "project": run_project(),
                    "id": run_id(),
                    "outcome": described(
                        string(),
                        "The unit's outcome (free-form, e.g. reviewed, rework, escalated)"
                    ),
                    "session_uuids": noted_sessions()
                }),
            ),
            run_schema(),
            true,
            command(&["id"], CommandHint::default().path(&["run", "unit-end"]))
                .env("session_uuids", SESSIONS_ENV),
        ),
        spec(
            "run.round",
            "Record the profile a round of the run's open unit ran on",
            object(
                &["project", "id", "step", "model", "effort", "round"],
                json!({
                    "project": run_project(),
                    "id": run_id(),
                    "step": described(
                        slug(),
                        "The dispatch step the round resolved, as `rdm model resolve` accepts \
                         it (e.g. implement, implement-rework)"
                    ),
                    "model": described(
                        slug(),
                        "The model id rdm requested for the round (as `rdm model resolve` \
                         reported it — never the transcript's model)"
                    ),
                    "effort": described(
                        slug(),
                        "The reasoning effort the round requested (low, medium, high, xhigh, \
                         max)"
                    ),
                    "round": described(
                        integer(0),
                        "The round number: 0 for the initial resolution, higher for \
                         revise/rework rounds"
                    ),
                    "provider": described(
                        string(),
                        "The provider the round was routed to, when known"
                    ),
                    "session_uuids": noted_sessions()
                }),
            ),
            run_schema(),
            true,
            command(
                &["id"],
                run_command(
                    "round",
                    "Round 0 is the unit's initial resolution of a step; higher rounds are its \
                     revise/rework rounds. The entry is plain data — rdm does not compare \
                     rounds.",
                ),
            )
            .env("session_uuids", SESSIONS_ENV),
        ),
        spec(
            "run.close",
            "Close an open run with a stop reason",
            object(
                &["project", "id", "stop_reason"],
                json!({
                    "project": run_project(),
                    "id": run_id(),
                    "stop_reason": described(string(), "Why the run stopped"),
                    "status": described(
                        json!({ "enum": ["closed", "abandoned"], "default": "closed" }),
                        "Terminal status: `closed` (default) or `abandoned` for an interrupted \
                         run"
                    ),
                    "session_uuids": noted_sessions()
                }),
            ),
            run_schema(),
            true,
            command(&["id"], CommandHint::default().path(&["run", "close"]))
                .env("session_uuids", SESSIONS_ENV)
                .flag("stop_reason", FlagHint::default().hyphen_values()),
        ),
        spec(
            "run.list",
            "List runs, oldest first",
            object(
                &["project"],
                json!({
                    "project": described(project(), "Project to list runs for"),
                    "roadmap": described(slug(), "Only runs driving this roadmap"),
                    "task": described(slug(), "Only runs driving this task")
                }),
            ),
            array_of(run_schema()),
            false,
            command(&[], CommandHint::default().path(&["run", "list"])),
        ),
        spec(
            "run.show",
            "Show a run and its unit entries",
            object(
                &["project", "id"],
                json!({ "project": run_project(), "id": run_id() }),
            ),
            with_contributed(run_schema()),
            false,
            command(&["id"], CommandHint::default().path(&["run", "show"])),
        ),
        spec(
            "cost.session",
            COST_ABOUT,
            object(
                &[],
                json!({
                    "session": described(slug(), "The session uuid to report"),
                    "workflow_run": described(
                        slug(),
                        "A Workflow run id (`wf_…`, the prefix optional): report only that \
                         run's agents"
                    )
                }),
            ),
            object_with(&["session_id", "models", "totals", "sources"]),
            false,
            AdapterHints::default()
                .env("session", SESSION_ENV)
                .conflict("session", "workflow_run")
                .flag("session", FlagHint::default().value_name("UUID"))
                .flag("workflow_run", FlagHint::default().value_name("WF_ID"))
                .command(
                    CommandHint::default()
                        .path(&["cost"])
                        .group_about(COST_ABOUT)
                        .about(COST_LONG)
                        .without_plan_repo(),
                ),
        ),
        spec(
            "cost.report",
            "What a roadmap's recorded runs spent: roadmap totals, a per-phase breakdown \
             (tokens by class, attempts, wall clock), run overhead, itemised unattributed spend \
             and an excluded count",
            object(
                &["project", "roadmap"],
                json!({
                    "project": described(project(), "Project the roadmap belongs to"),
                    "roadmap": described(slug(), "The roadmap to report")
                }),
            ),
            object_with(&["project", "roadmap", "counts", "totals"]),
            false,
            command(
                &[],
                CommandHint::default().path(&["cost", "report"]).about(
                    "Joins every run record targeting the roadmap to its Claude Code sessions by \
                     time window. A source launched inside a unit's window counts toward that \
                     phase; the turns of the sessions themselves count by their own timestamps. \
                     `Not counted` lists each run that was not counted, in whole or in part, with \
                     the reason; the rest of the report still prints. Tokens only. `--format json` prints the full report on stdout \
                     (warnings inside it).",
                ),
            ),
        ),
    ]
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RecordInput {
    project: String,
    driver: String,
    roadmap: Option<String>,
    task: Option<String>,
    session_uuid: Option<String>,
    #[serde(default)]
    session_uuids: Vec<String>,
    args: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UnitStartInput {
    project: String,
    id: String,
    unit: String,
    #[serde(default)]
    session_uuids: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UnitEndInput {
    project: String,
    id: String,
    outcome: String,
    #[serde(default)]
    session_uuids: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RoundInput {
    project: String,
    id: String,
    step: String,
    model: String,
    effort: String,
    round: u32,
    provider: Option<String>,
    #[serde(default)]
    session_uuids: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CloseInput {
    project: String,
    id: String,
    stop_reason: String,
    status: Option<String>,
    #[serde(default)]
    session_uuids: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ListInput {
    project: String,
    roadmap: Option<String>,
    task: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ShowInput {
    project: String,
    id: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CostInput {
    session: Option<String>,
    workflow_run: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReportInput {
    project: String,
    roadmap: String,
}

fn run_json(doc: &rdm_core::document::Document<Run>) -> Result<Value, ExtensionError> {
    KIT.output(json::run_to_json(doc))
}

/// `step` as the models extension's `model.step` operation canonicalises
/// it: the dispatch-step vocabulary is model policy, which this extension
/// reaches only through the host.
///
/// A step the operation refuses as invalid input is refused here as this
/// extension's invalid input, with the same message; any other failure
/// (no extension offering `model.step`, for one) is passed on.
fn checked_step(host: &mut dyn Host, step: &str) -> Result<String, ExtensionError> {
    let output = host
        .call("model.step", json!({ "step": step }))
        .map_err(|err| {
            let err = ExtensionError::from(err);
            if err.class == rdm_host::ErrorClass::InvalidInput {
                KIT.invalid_input(err.message)
            } else {
                err
            }
        })?;
    output["step"]
        .as_str()
        .map(ToString::to_string)
        .ok_or_else(|| KIT.internal("model-step", "model.step returned no step"))
}

/// The transcript source the commands read, from the environment.
fn transcripts() -> Result<FsTranscriptSource, ExtensionError> {
    FsTranscriptSource::from_env().map_err(|err| KIT.internal("transcripts", err.to_string()))
}

impl Extension for RunsExtension {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        KIT.manifest(env!("CARGO_PKG_VERSION"), operations())
    }

    fn kinds(&self) -> Vec<KindSpec> {
        vec![RUN_KIND]
    }

    fn view(&mut self, request: &ViewRequest<'_>) -> Result<View, ExtensionError> {
        use crate::display::view;
        let built = match request.op {
            "run.record" => view::record(request.output),
            "run.unit-start" => view::unit_start(request.output),
            "run.unit-end" => view::unit_end(request.output),
            "run.round" => view::round(request.output),
            "run.close" => view::close(request.output),
            "run.list" => view::list(request.output),
            "run.show" => view::show(request.output),
            "cost.session" => view::session_cost(request.output),
            "cost.report" => view::cost_report(request.output),
            other => return Err(KIT.unknown_operation(other)),
        };
        built.map_err(|err| {
            KIT.internal(
                "unreadable-output",
                format!(
                    "`{}` returned output its view cannot read: {err}",
                    request.op
                ),
            )
        })
    }

    #[allow(clippy::too_many_lines)]
    fn call(&mut self, op: &str, raw: Value, host: &mut dyn Host) -> Result<Value, ExtensionError> {
        let mut store = HostStore::new(host);
        match op {
            "run.record" => {
                let RecordInput {
                    project,
                    driver,
                    roadmap,
                    task,
                    session_uuid,
                    session_uuids,
                    args,
                } = KIT.input(raw)?;
                let driver = driver
                    .parse::<RunDriver>()
                    .map_err(|err| KIT.invalid_input(err.to_string()))?;
                let target = match (roadmap, task) {
                    (Some(r), None) => RunTarget::Roadmap(r),
                    (None, Some(t)) => RunTarget::Task(t),
                    _ => {
                        return Err(KIT.invalid_input("pass exactly one of roadmap or task"));
                    }
                };
                let session = session_uuid.filter(|s| !s.is_empty());
                let doc = runs::create_run(
                    &mut store,
                    CreateRun {
                        project: &project,
                        driver,
                        target,
                        session_uuid: session.as_deref(),
                        args: args.as_deref(),
                        now: Timestamp::now(),
                    },
                )
                .and_then(|doc| runs::name_sessions(&mut store, &project, doc, &session_uuids))
                .map_err(|e| e.into_extension_error(KIT))?;
                if doc.frontmatter.sessions().is_empty() {
                    store.host().warn(Warning::new(
                        "runs.no-session-uuid",
                        "no session recorded, so what this run uses cannot be joined to spend",
                    ));
                }
                run_json(&doc)
            }
            "run.unit-start" => {
                let UnitStartInput {
                    project,
                    id,
                    unit,
                    session_uuids,
                } = KIT.input(raw)?;
                let doc = runs::start_unit(&mut store, &project, &id, &unit, Timestamp::now())
                    .and_then(|doc| runs::name_sessions(&mut store, &project, doc, &session_uuids))
                    .map_err(|e| e.into_extension_error(KIT))?;
                run_json(&doc)
            }
            "run.unit-end" => {
                let UnitEndInput {
                    project,
                    id,
                    outcome,
                    session_uuids,
                } = KIT.input(raw)?;
                let doc = runs::end_unit(&mut store, &project, &id, &outcome, Timestamp::now())
                    .and_then(|doc| runs::name_sessions(&mut store, &project, doc, &session_uuids))
                    .map_err(|e| e.into_extension_error(KIT))?;
                run_json(&doc)
            }
            "run.round" => {
                let RoundInput {
                    project,
                    id,
                    step,
                    model,
                    effort,
                    round,
                    provider,
                    session_uuids,
                } = KIT.input(raw)?;
                let step = checked_step(store.host(), &step)?;
                let effort = effort
                    .parse::<Effort>()
                    .map_err(|err| KIT.invalid_input(err.to_string()))?;
                let doc = runs::record_round(
                    &mut store,
                    RecordRound {
                        project: &project,
                        run_id: &id,
                        step: &step,
                        model: &model,
                        effort,
                        round,
                        provider: provider.as_deref(),
                    },
                )
                .and_then(|doc| runs::name_sessions(&mut store, &project, doc, &session_uuids))
                .map_err(|e| e.into_extension_error(KIT))?;
                run_json(&doc)
            }
            "run.close" => {
                let CloseInput {
                    project,
                    id,
                    stop_reason,
                    status,
                    session_uuids,
                } = KIT.input(raw)?;
                let end = match status.as_deref() {
                    None | Some("closed") => RunEnd::Closed,
                    Some("abandoned") => RunEnd::Abandoned,
                    Some(other) => {
                        return Err(KIT.invalid_input(format!(
                            "status '{other}' is not one of closed, abandoned"
                        )));
                    }
                };
                let doc = runs::close_run(
                    &mut store,
                    &project,
                    &id,
                    end,
                    &stop_reason,
                    Timestamp::now(),
                )
                .and_then(|doc| runs::name_sessions(&mut store, &project, doc, &session_uuids))
                .map_err(|e| e.into_extension_error(KIT))?;
                run_json(&doc)
            }
            "run.list" => {
                let ListInput {
                    project,
                    roadmap,
                    task,
                } = KIT.input(raw)?;
                let all =
                    runs::list_runs(&store, &project).map_err(|e| e.into_extension_error(KIT))?;
                let filtered = runs::filter_runs(all, &RunFilter { roadmap, task });
                KIT.output(
                    filtered
                        .iter()
                        .map(|(_, doc)| json::run_to_json(doc))
                        .collect::<Vec<_>>(),
                )
            }
            "run.show" => {
                let ShowInput { project, id } = KIT.input(raw)?;
                let run = runs::get_run(&store, &project, &id)
                    .map_err(|e| e.into_extension_error(KIT))?;
                let doc = DocRef::new("run", id);
                KIT.with_contributed(store.host_ref(), &project, &doc, run_json(&run)?)
            }
            "cost.session" => {
                let CostInput {
                    session,
                    workflow_run,
                } = KIT.input(raw)?;
                let failed = |err: rdm_transcript::transcript::TranscriptError| {
                    KIT.internal("transcript", err.to_string())
                };
                let report = match (session, workflow_run) {
                    (Some(_), Some(_)) => {
                        return Err(
                            KIT.invalid_input("pass one of session or workflow_run, not both")
                        );
                    }
                    (Some(id), None) => {
                        let src = transcripts()?;
                        reap_session(&src, &locate_session(&src, &id).map_err(failed)?)
                            .map_err(failed)?
                    }
                    (None, Some(id)) => {
                        let src = transcripts()?;
                        reap_workflow_run(&src, &locate_workflow_run(&src, &id).map_err(failed)?)
                            .map_err(failed)?
                    }
                    (None, None) => {
                        return Err(KIT.invalid_input(format!(
                            "no session to report: pass --session <uuid> or --workflow-run \
                             <wf_id>, or run inside a Claude Code session so {SESSION_ENV} is set"
                        )));
                    }
                };
                KIT.output(report)
            }
            "cost.report" => {
                let ReportInput { project, roadmap } = KIT.input(raw)?;
                let runs: Vec<Run> = runs::list_runs(&store, &project)
                    .map_err(|e| e.into_extension_error(KIT))?
                    .into_iter()
                    .map(|(_, doc)| doc.frontmatter)
                    .collect();
                let src = transcripts()?;
                let report = crate::cost_report::cost_report(&roadmap, &runs, &src);
                KIT.output(json::cost_report_to_json(&project, &report))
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
            .extension(Box::new(RunsExtension::new()))
            .build();
        assert!(host.refusals().is_empty(), "{:?}", host.refusals());
        for op in [
            "run.record",
            "run.unit-start",
            "run.unit-end",
            "run.round",
            "run.close",
            "run.list",
            "run.show",
            "cost.session",
            "cost.report",
        ] {
            let (extension, spec) = host.operation(op).unwrap();
            assert_eq!(extension, "runs");
            assert!(spec.view && spec.hints.command.is_some(), "{op}");
        }
    }
}
