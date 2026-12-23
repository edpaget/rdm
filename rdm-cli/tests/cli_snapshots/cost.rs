//! `rdm cost` over the transcripts in `tests/fixtures/cost-session/`, and
//! `rdm cost report` over a copy of the plan repo in
//! `tests/fixtures/cost-report/plan/`, joined to the same transcripts.

use std::path::Path;

use crate::harness::{Case, DATE, Files, Suite, World, copy_dir, rdm};

const HOME: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../tests/fixtures/cost-session/home"
);
const CLAUDE_DIR: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../tests/fixtures/cost-session/home/.claude"
);
const PLAN: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../tests/fixtures/cost-report/plan"
);

/// Cases against the plan repo `template` makes, with the fixture's
/// transcripts as the user's own.
const fn suite(template: fn(&mut World, Files<'_>)) -> Suite {
    Suite {
        name: "cost",
        env: &[("HOME", HOME), ("CLAUDE_CONFIG_DIR", CLAUDE_DIR)],
        template,
        masks: |world| world.mask_paths(&[(CLAUDE_DIR, "<CLAUDE_CONFIG_DIR>")]),
    }
}

/// With no plan repo: `rdm cost` needs none, and given one would report its
/// uncommitted changes.
const SESSIONS: Suite = suite(|_, _| {});

/// With a copy of the fixture's plan repo, not committed.
const REPORT: Suite = suite(|world, _| {
    copy_dir(Path::new(PLAN), &world.path("{plan}"));
    world.git("{plan}", DATE, &["init", "-q"]);
});

/// `rdm <args>` in its default format and as JSON.
fn both(name: &str, args: &[&str]) -> [Case; 2] {
    let json = [args, &["--format", "json"]].concat();
    [
        Case::new(name, vec![rdm("{outside}", args).into()]),
        Case::new(
            &format!("{name}.json"),
            vec![rdm("{outside}", &json).into()],
        ),
    ]
}

#[test]
fn session() {
    SESSIONS.check(&both(
        "session",
        &["cost", "--session", "11111111-2222-4333-8444-555555555555"],
    ));
}

#[test]
fn workflow_run() {
    SESSIONS.check(&both("workflow-run", &["cost", "--workflow-run", "wf_R1"]));
}

#[test]
fn report() {
    REPORT.check(&both(
        "report",
        &[
            "cost",
            "report",
            "--roadmap",
            "demo",
            "--project",
            "fixture",
        ],
    ));
}
