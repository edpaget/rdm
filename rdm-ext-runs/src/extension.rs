//! The `runs` extension: its manifest, operation specs and dispatch over the
//! crate's own run, JSON and cost-report functions.

use chrono::Utc;
use rdm_core::kind::KindSpec;
use rdm_core::model::Effort;
use rdm_extkit::Kit;
use rdm_extkit::schema::{array_of, enum_of, integer, object, object_with, project, slug, string};
use rdm_host::{AdapterHints, Extension, ExtensionError, Host, HostStore, Manifest, OperationSpec};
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

/// The keys every run (`run show --format json`) carries.
fn run_schema() -> Value {
    object_with(&["id", "project", "driver", "status", "started", "units"])
}

/// Hints: `project` from `RDM_PROJECT`, `positional` as given, and `extra`
/// inputs defaulted from the environment.
fn hints(positional: &[&str], extra: &[(&str, &str)]) -> AdapterHints {
    let mut hints = rdm_extkit::hints(positional, None);
    for (input, var) in extra {
        hints.env.insert((*input).to_string(), (*var).to_string());
    }
    hints
}

fn run_op(name: &str, summary: &str, required: &[&str], properties: Value) -> OperationSpec {
    let positional: &[&str] = if required.contains(&"id") {
        &["id"]
    } else {
        &[]
    };
    OperationSpec {
        name: name.to_string(),
        summary: summary.to_string(),
        input: object(required, properties),
        output: run_schema(),
        mutates: true,
        hints: hints(positional, &[]),
        renders: Vec::new(),
        view: false,
    }
}

fn operations() -> Vec<OperationSpec> {
    vec![
        OperationSpec {
            name: "run.record".to_string(),
            summary: "Open a run record for a roadmap or task the lane is driving".to_string(),
            input: object(
                &["project", "driver"],
                json!({
                    "project": project(),
                    "driver": enum_of(&["autopilot", "dispatch-phase"]),
                    "roadmap": slug(),
                    "task": slug(),
                    "session_uuid": string(),
                    "args": string()
                }),
            ),
            output: run_schema(),
            mutates: true,
            hints: hints(&[], &[("session_uuid", SESSION_ENV)]),
            renders: Vec::new(),
            view: false,
        },
        run_op(
            "run.unit-start",
            "Start a dispatched unit on an open run",
            &["project", "id", "unit"],
            json!({ "project": project(), "id": slug(), "unit": slug() }),
        ),
        run_op(
            "run.unit-end",
            "End the run's open unit with an outcome",
            &["project", "id", "outcome"],
            json!({ "project": project(), "id": slug(), "outcome": string() }),
        ),
        run_op(
            "run.round",
            "Record a resolved dispatch round on the run's open unit",
            &["project", "id", "step", "model", "effort", "round"],
            json!({
                "project": project(),
                "id": slug(),
                "step": slug(),
                "model": slug(),
                "effort": slug(),
                "round": integer(0),
                "provider": string()
            }),
        ),
        run_op(
            "run.close",
            "Close a run, finished or abandoned",
            &["project", "id", "stop_reason"],
            json!({
                "project": project(),
                "id": slug(),
                "stop_reason": string(),
                "status": { "enum": ["closed", "abandoned"], "default": "closed" }
            }),
        ),
        OperationSpec {
            name: "run.list".to_string(),
            summary: "List run records, by roadmap or task".to_string(),
            input: object(
                &["project"],
                json!({ "project": project(), "roadmap": slug(), "task": slug() }),
            ),
            output: array_of(run_schema()),
            mutates: false,
            hints: hints(&[], &[]),
            renders: Vec::new(),
            view: false,
        },
        OperationSpec {
            name: "run.show".to_string(),
            summary: "Show a run record".to_string(),
            input: object(
                &["project", "id"],
                json!({ "project": project(), "id": slug() }),
            ),
            output: run_schema(),
            mutates: false,
            hints: hints(&["id"], &[]),
            renders: Vec::new(),
            view: false,
        },
        OperationSpec {
            name: "cost.session".to_string(),
            summary: "The tokens a Claude Code session, or one Workflow run in it, spent"
                .to_string(),
            input: object(&[], json!({ "session": slug(), "workflow_run": slug() })),
            output: object_with(&["session_id", "models", "totals", "sources"]),
            mutates: false,
            hints: AdapterHints {
                env: [("session".to_string(), SESSION_ENV.to_string())].into(),
                ..AdapterHints::default()
            },
            renders: Vec::new(),
            view: false,
        },
        OperationSpec {
            name: "cost.report".to_string(),
            summary: "What a roadmap's recorded runs spent, joined to their sessions".to_string(),
            input: object(
                &["project", "roadmap"],
                json!({ "project": project(), "roadmap": slug() }),
            ),
            output: object_with(&["project", "roadmap", "counts", "totals"]),
            mutates: false,
            hints: hints(&[], &[]),
            renders: Vec::new(),
            view: false,
        },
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
    args: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UnitStartInput {
    project: String,
    id: String,
    unit: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UnitEndInput {
    project: String,
    id: String,
    outcome: String,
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
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CloseInput {
    project: String,
    id: String,
    stop_reason: String,
    status: Option<String>,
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
                        now: Utc::now(),
                    },
                )
                .map_err(|e| e.into_extension_error(KIT))?;
                run_json(&doc)
            }
            "run.unit-start" => {
                let UnitStartInput { project, id, unit } = KIT.input(raw)?;
                let doc = runs::start_unit(&mut store, &project, &id, &unit, Utc::now())
                    .map_err(|e| e.into_extension_error(KIT))?;
                run_json(&doc)
            }
            "run.unit-end" => {
                let UnitEndInput {
                    project,
                    id,
                    outcome,
                } = KIT.input(raw)?;
                let doc = runs::end_unit(&mut store, &project, &id, &outcome, Utc::now())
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
                .map_err(|e| e.into_extension_error(KIT))?;
                run_json(&doc)
            }
            "run.close" => {
                let CloseInput {
                    project,
                    id,
                    stop_reason,
                    status,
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
                let doc = runs::close_run(&mut store, &project, &id, end, &stop_reason, Utc::now())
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
                let doc = runs::get_run(&store, &project, &id)
                    .map_err(|e| e.into_extension_error(KIT))?;
                run_json(&doc)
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
                        return Err(
                            KIT.invalid_input("no session to report: pass session or workflow_run")
                        );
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
            assert_eq!(host.operation(op).map(|(ext, _)| ext), Some("runs"));
        }
    }
}
