//! `rdm run show` and `rdm run list` in their human, Markdown and table
//! formats, and how `rdm run round` checks and stores a round's step.
//!
//! The runs are hand-written files with fixed ids and timestamps, so the
//! output does not depend on the clock. Stdout is a pipe, so the table
//! renders at its fixed fallback width.

use crate::harness::{Case, Masks, Suite, file, rdm, write};

const SUITE: Suite = Suite {
    name: "run",
    env: &[],
    template: |world, _| {
        world.rdm(&["init"]);
        world.rdm(&["project", "create", "test", "--title", "Test"]);
    },
    masks: |_| Masks::default(),
};

/// A closed run with arguments, a provider-tagged round and two attempts of
/// one unit.
const CLOSED_ID: &str = "2026-09-24-1530-a1b2";
const CLOSED: &str = "---
id: 2026-09-24-1530-a1b2
project: test
driver: autopilot
roadmap: alpha
session_uuid: 0f3c9a1e-1111-4222-8333-444455556666
args: --from 1
status: closed
started: 2026-09-24T15:30:12.345Z
ended: 2026-09-24T16:40:00.001Z
stop_reason: all phases reviewed
units:
- unit: phase-1-one
  attempt: 1
  started: 2026-09-24T15:31:00Z
  ended: 2026-09-24T15:58:10Z
  outcome: rework
  rounds:
  - step: implement
    model: opus
    effort: medium
    round: 0
  - step: review
    model: sonnet
    effort: high
    round: 1
    provider: codex
- unit: phase-1-one
  attempt: 2
  started: 2026-09-24T15:59:02Z
  ended: 2026-09-24T16:20:44Z
  outcome: reviewed
---
";

/// A never-closed run with no session uuid and an open unit.
const OPEN_ID: &str = "2026-09-25-0900-c3d4";
const OPEN: &str = "---
id: 2026-09-25-0900-c3d4
project: test
driver: dispatch-phase
task: fix-bug
status: open
started: 2026-09-25T09:00:00Z
units:
- unit: fix-bug
  attempt: 1
  started: 2026-09-25T09:01:30.5Z
---
";

/// A closed run with no units, abandoned by its driver.
const EMPTY_ID: &str = "2026-09-26-1200-e5f6";
const EMPTY: &str = "---
id: 2026-09-26-1200-e5f6
project: test
driver: autopilot
roadmap: beta
session_uuid: 9a8b7c6d-1111-4222-8333-444455556666
status: abandoned
started: 2026-09-26T12:00:00Z
ended: 2026-09-26T12:05:00Z
stop_reason: interrupted
---
";

/// Every run file, by id.
const RUNS: &[(&str, &str)] = &[(CLOSED_ID, CLOSED), (OPEN_ID, OPEN), (EMPTY_ID, EMPTY)];

/// Where the plan repo holds the run `id`.
fn run_file(id: &str) -> String {
    format!("projects/test/runs/{id}.md")
}

/// One run of the binary over a plan repo holding `runs`.
fn case(name: &str, runs: &[(&str, &str)], args: &[&str]) -> Case {
    let mut case = Case::new(name, vec![rdm("{outside}", args).into()]);
    for (id, text) in runs {
        case = case.after(write(&format!("{{plan}}/{}", run_file(id)), text));
    }
    case
}

#[test]
fn list() {
    let mut cases = Vec::new();
    for (stem, runs) in [("list", RUNS), ("list-none", &[])] {
        for format in ["human", "markdown", "table"] {
            cases.push(case(
                &format!("{stem}.{format}"),
                runs,
                &["run", "list", "--project", "test", "--format", format],
            ));
        }
    }
    SUITE.check(&cases);
}

#[test]
fn show() {
    let mut cases = Vec::new();
    for (stem, id) in [
        ("closed", CLOSED_ID),
        ("open", OPEN_ID),
        ("empty", EMPTY_ID),
    ] {
        for format in ["human", "markdown"] {
            cases.push(case(
                &format!("show-{stem}.{format}"),
                RUNS,
                &["run", "show", id, "--project", "test", "--format", format],
            ));
        }
    }
    SUITE.check(&cases);
}

/// An unknown step is refused by the command and by the operation; a valid
/// round is written to the run file.
#[test]
fn round() {
    let open = &[(OPEN_ID, OPEN)];
    let round = |step, round| {
        [
            "run",
            "round",
            OPEN_ID,
            "--project",
            "test",
            "--step",
            step,
            "--model",
            "opus",
            "--effort",
            "high",
            "--round",
            round,
        ]
    };
    let input = serde_json::json!({
        "project": "test",
        "id": OPEN_ID,
        "step": "bogus",
        "model": "opus",
        "effort": "high",
        "round": 0
    })
    .to_string();
    let written = run_file(OPEN_ID);
    SUITE.check(&[
        case("round-bogus-step", open, &round("bogus", "0")),
        case(
            "round-op-bogus-step",
            open,
            &["op", "call", "run.round", "--input", &input],
        ),
        case("round-recorded", open, &round("implement-rework", "1"))
            .then(file(&written, &format!("{{plan}}/{written}"))),
    ]);
}
