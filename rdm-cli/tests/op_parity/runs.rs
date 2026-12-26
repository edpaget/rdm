//! The runs and cost family (`rdm-ext-runs`).

use crate::fixture::{claude_config_dir, meta};
use crate::harness::Opts;

/// The cost rows read the checked-in transcript fixture.
fn transcripts() -> Opts {
    let dir = claude_config_dir();
    Opts::default()
        .env("CLAUDE_CONFIG_DIR", &dir.to_string_lossy())
        .env("HOME", &dir.parent().expect("a home").to_string_lossy())
}

read_rows! {
    run_list: ["run", "list", "--project", "fbm"]
        => "run.list" { "project": "fbm" },
    run_list_roadmap: ["run", "list", "--roadmap", "second-roadmap", "--project", "fbm"]
        => "run.list" { "project": "fbm", "roadmap": "second-roadmap" },
    run_list_task: ["run", "list", "--task", "review-task", "--project", "fbm"]
        => "run.list" { "project": "fbm", "task": "review-task" },
    run_show: ["run", "show", meta("run_closed"), "--project", "fbm"]
        => "run.show" { "project": "fbm", "id": meta("run_closed") },
    cost_session: ["cost", "--session", "11111111-2222-4333-8444-555555555555"]
        => "cost.session" { "session": "11111111-2222-4333-8444-555555555555" }; transcripts(),
    cost_workflow_run: ["cost", "--workflow-run", "wf_R1"]
        => "cost.session" { "workflow_run": "wf_R1" }; transcripts(),
    cost_report: ["cost", "report", "--roadmap", "demo", "--project", "fixture"]
        => "cost.report" { "project": "fixture", "roadmap": "demo" }; transcripts(),
}

write_rows! {
    run_record(output): [
        "run", "record", "--driver", "dispatch-phase", "--task", "plain-task",
        "--session-uuid", "11111111-2222-4333-8444-555555555555", "--session-uuids", "one,two",
        "--args", "--auto", "--project", "fbm"
    ] => "run.record" {
        "project": "fbm", "driver": "dispatch-phase", "task": "plain-task",
        "session_uuid": "11111111-2222-4333-8444-555555555555",
        "session_uuids": ["one", "two"], "args": "--auto"
    },
    run_unit_start(output): [
        "run", "unit-start", meta("run_open"), "--unit", "phase-6-zeta", "--project", "fbm"
    ] => "run.unit-start" { "project": "fbm", "id": meta("run_open"), "unit": "phase-6-zeta" },
    run_unit_start_second_attempt(output): [
        "run", "unit-start", meta("run_open"), "--unit", "phase-2-beta", "--project", "fbm"
    ] => "run.unit-start" {
        "project": "fbm", "id": meta("run_open"), "unit": "phase-2-beta"
    },
    run_unit_end(output): [
        "run", "unit-end", meta("run_active"), "--outcome", "needs-review", "--project", "fbm"
    ] => "run.unit-end" {
        "project": "fbm", "id": meta("run_active"), "outcome": "needs-review"
    },
    run_round(output): [
        "run", "round", meta("run_active"), "--step", "implement-rework", "--model", "sonnet",
        "--effort", "xhigh", "--round", "2", "--provider", "anthropic", "--project", "fbm"
    ] => "run.round" {
        "project": "fbm", "id": meta("run_active"), "step": "implement-rework",
        "model": "sonnet", "effort": "xhigh", "round": 2, "provider": "anthropic"
    },
    run_close(output): [
        "run", "close", meta("run_open"), "--stop-reason", "done", "--project", "fbm"
    ] => "run.close" { "project": "fbm", "id": meta("run_open"), "stop_reason": "done" },
    run_close_abandoned(output): [
        "run", "close", meta("run_open"), "--stop-reason", "interrupted", "--status",
        "abandoned", "--project", "fbm"
    ] => "run.close" {
        "project": "fbm", "id": meta("run_open"), "stop_reason": "interrupted",
        "status": "abandoned"
    },
}

refusal_rows! {
    run_record_no_target: [
        "run", "record", "--driver", "dispatch-phase", "--project", "fbm"
    ] => "run.record" { "project": "fbm", "driver": "dispatch-phase" },
    run_record_both_targets: [
        "run", "record", "--driver", "dispatch-phase", "--roadmap", "second-roadmap", "--task",
        "plain-task", "--project", "fbm"
    ] => "run.record" {
        "project": "fbm", "driver": "dispatch-phase", "roadmap": "second-roadmap",
        "task": "plain-task"
    },
    cost_session_and_workflow_run: [
        "cost", "--session", "11111111-2222-4333-8444-555555555555", "--workflow-run", "wf_R1"
    ] => "cost.session" {
        "session": "11111111-2222-4333-8444-555555555555", "workflow_run": "wf_R1"
    }; transcripts(),
}
