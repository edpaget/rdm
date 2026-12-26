//! The JSON the run and cost commands print with `--format json`: a run
//! record ([`RunJson`], [`run_to_json`]) and a roadmap's cost report
//! ([`CostReportJson`], [`cost_report_to_json`]).

use rdm_core::document::Document;
use rdm_kernel::Timestamp;
use serde::Serialize;

use crate::model::{Run, RunDriver, RunStatus};

/// One unit entry of a run, in JSON.
#[derive(Debug, Clone, Serialize)]
pub struct RunUnitJson {
    /// Phase stem, or the task slug for a task run.
    pub unit: String,
    /// 1-based attempt ordinal for this unit within the run.
    pub attempt: u32,
    /// When the unit started (RFC 3339).
    pub started: Timestamp,
    /// When the unit ended (RFC 3339); absent until it ends.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ended: Option<Timestamp>,
    /// The lane's outcome for the unit; absent until it ends.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outcome: Option<String>,
    /// Whether the unit has ended ([`RunUnit::is_complete`](crate::model::RunUnit::is_complete)).
    pub complete: bool,
    /// The unit's round entries, in the order recorded. Always present —
    /// an empty array for a unit with none.
    pub rounds: Vec<RunRoundJson>,
}

/// One round entry of a run unit, in JSON: the profile the round ran on.
#[derive(Debug, Clone, Serialize)]
pub struct RunRoundJson {
    /// The dispatch step the round resolved (e.g. `implement`).
    pub step: String,
    /// The model id rdm requested for the round.
    pub model: String,
    /// The reasoning effort the round requested.
    pub effort: rdm_core::model::Effort,
    /// The round number: 0 for the unit's initial resolution of a step.
    pub round: u32,
    /// The provider the round was routed to; absent when not recorded.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
}

/// A run record, in JSON: every frontmatter field plus derived
/// completeness, so consumers need not re-derive it.
#[derive(Debug, Clone, Serialize)]
pub struct RunJson {
    /// Run id (also the file stem under `runs/`).
    pub id: String,
    /// Project the run belongs to.
    pub project: String,
    /// Which lane driver opened the run.
    pub driver: RunDriver,
    /// The roadmap the run drives, when it drives one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub roadmap: Option<String>,
    /// The task the run drives, when it drives one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
    /// Raw uuid of the Claude Code session that recorded the run; absent
    /// when none was captured.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_uuid: Option<String>,
    /// The sessions of the run that its host noted; absent when there are
    /// none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub session_uuids: Vec<String>,
    /// Free-form invocation arguments.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub args: Option<String>,
    /// Lifecycle status.
    pub status: RunStatus,
    /// When the run was recorded (RFC 3339).
    pub started: Timestamp,
    /// When the run was closed or abandoned (RFC 3339); absent while open.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ended: Option<Timestamp>,
    /// Why the run stopped; absent while open.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stop_reason: Option<String>,
    /// Whether the run has been closed or abandoned
    /// ([`Run::is_complete`]).
    pub complete: bool,
    /// Dispatched units, in start order.
    pub units: Vec<RunUnitJson>,
}

/// Build a [`RunJson`] from a run document.
pub fn run_to_json(doc: &Document<Run>) -> RunJson {
    let fm = &doc.frontmatter;
    RunJson {
        id: fm.id.clone(),
        project: fm.project.clone(),
        driver: fm.driver,
        roadmap: fm.target.roadmap().map(str::to_string),
        task: fm.target.task().map(str::to_string),
        session_uuid: fm.session_uuid.clone(),
        session_uuids: fm.session_uuids.clone(),
        args: fm.args.clone(),
        status: fm.status,
        started: fm.started,
        ended: fm.ended,
        stop_reason: fm.stop_reason.clone(),
        complete: fm.is_complete(),
        units: fm
            .units
            .iter()
            .map(|u| RunUnitJson {
                unit: u.unit.clone(),
                attempt: u.attempt,
                started: u.started,
                ended: u.ended,
                outcome: u.outcome.clone(),
                complete: u.is_complete(),
                rounds: u
                    .rounds
                    .iter()
                    .map(|r| RunRoundJson {
                        step: r.step.clone(),
                        model: r.model.clone(),
                        effort: r.effort,
                        round: r.round,
                        provider: r.provider.clone(),
                    })
                    .collect(),
            })
            .collect(),
    }
}

/// The JSON `rdm cost report --format json` prints: the
/// [`RoadmapCostReport`](crate::cost_report::RoadmapCostReport), flattened,
/// plus the project its run records were read from.
#[derive(Debug, Serialize)]
pub struct CostReportJson<'a> {
    /// The project the run records were read from.
    pub project: &'a str,
    /// The report.
    #[serde(flatten)]
    pub report: &'a crate::cost_report::RoadmapCostReport,
}

/// Build a [`CostReportJson`] from the project and its report.
#[must_use]
pub fn cost_report_to_json<'a>(
    project: &'a str,
    report: &'a crate::cost_report::RoadmapCostReport,
) -> CostReportJson<'a> {
    CostReportJson { project, report }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A time keeps its trailing zeros in JSON, as it does in the file.
    #[test]
    fn run_to_json_writes_each_time_with_every_digit_it_had() {
        let text = "---\nid: r1\nproject: p\ndriver: autopilot\nroadmap: s\nstatus: closed\nstarted: 2026-07-01T14:30:05.120Z\nended: 2026-07-01T15:30:05.123400Z\nstop_reason: s\nunits:\n- unit: s\n  attempt: 1\n  started: 2026-07-01T14:40:05.123456700Z\n  ended: 2026-07-01T14:50:05.450Z\n  outcome: s\n---\n";
        let doc = Document::<Run>::parse(text).unwrap();
        let v = serde_json::to_value(run_to_json(&doc)).unwrap();
        assert_eq!(v["started"], "2026-07-01T14:30:05.120Z");
        assert_eq!(v["ended"], "2026-07-01T15:30:05.123400Z");
        assert_eq!(v["units"][0]["started"], "2026-07-01T14:40:05.123456700Z");
        assert_eq!(v["units"][0]["ended"], "2026-07-01T14:50:05.450Z");
    }

    #[test]
    fn run_to_json_carries_target_keys_and_derived_completeness() {
        use crate::model::{RunRound, RunTarget, RunUnit};
        use rdm_core::model::Effort;
        let at = |s: &str| s.parse().unwrap();
        let doc = Document {
            frontmatter: Run {
                id: "2026-09-24-1530-a1b2".to_string(),
                project: "rdm".to_string(),
                driver: RunDriver::Autopilot,
                target: RunTarget::Roadmap("alpha".to_string()),
                session_uuid: None,
                session_uuids: vec![],
                args: None,
                status: RunStatus::Open,
                started: at("2026-09-24T15:30:12.345Z"),
                ended: None,
                stop_reason: None,
                units: vec![
                    RunUnit {
                        unit: "phase-1-one".to_string(),
                        attempt: 1,
                        started: at("2026-09-24T15:31:00Z"),
                        ended: Some(at("2026-09-24T15:40:00Z")),
                        outcome: Some("reviewed".to_string()),
                        rounds: vec![],
                    },
                    RunUnit {
                        unit: "phase-2-two".to_string(),
                        attempt: 1,
                        started: at("2026-09-24T15:41:00Z"),
                        ended: None,
                        outcome: None,
                        rounds: vec![
                            RunRound {
                                step: "implement".to_string(),
                                model: "opus".to_string(),
                                effort: Effort::Medium,
                                round: 0,
                                provider: None,
                            },
                            RunRound {
                                step: "implement-rework".to_string(),
                                model: "fable".to_string(),
                                effort: Effort::High,
                                round: 1,
                                provider: Some("anthropic".to_string()),
                            },
                        ],
                    },
                ],
            },
            body: String::new(),
            unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
        };
        let v = serde_json::to_value(run_to_json(&doc)).unwrap();
        assert_eq!(v["units"][0]["rounds"], serde_json::json!([]));
        assert_eq!(
            v["units"][1]["rounds"],
            serde_json::json!([
                {"step": "implement", "model": "opus", "effort": "medium", "round": 0},
                {"step": "implement-rework", "model": "fable", "effort": "high", "round": 1, "provider": "anthropic"},
            ])
        );
        assert_eq!(v["roadmap"], "alpha");
        assert!(v.get("task").is_none());
        assert!(v.get("session_uuid").is_none());
        assert!(v.get("session_uuids").is_none());
        assert_eq!(v["status"], "open");
        assert_eq!(v["driver"], "autopilot");
        assert_eq!(v["complete"], false);
        assert_eq!(v["started"], "2026-09-24T15:30:12.345Z");
        assert_eq!(v["units"][0]["complete"], true);
        assert_eq!(v["units"][0]["outcome"], "reviewed");
        assert_eq!(v["units"][1]["complete"], false);
        assert!(v["units"][1].get("ended").is_none());
    }
}
