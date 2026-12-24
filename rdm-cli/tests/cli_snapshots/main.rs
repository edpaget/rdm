//! What `rdm` prints, recorded: every case runs the binary against a
//! throwaway plan repo and compares the commands, their exit status, stdout
//! and stderr, and any files the case reads back, with a stored snapshot.
//!
//! One module per command family holds its plan files and its cases;
//! [`harness`] runs them. The `json` family instead runs 36 commands with
//! `--format json` in one fixed order, and records only their stdout.
//! docs/guides/dev-harnesses.md § "Accepting a change in CLI output" says how to
//! change a snapshot and how to add a case.

#[macro_use]
#[allow(unused_macros)]
#[path = "../common/workflow_support.rs"]
mod workflow_support;

#[path = "../common/seeded_plan.rs"]
mod seeded_plan;

#[path = "../common/redact.rs"]
mod redact;

#[path = "../common/sandbox.rs"]
mod sandbox;

mod cost;
mod harness;
mod history;
mod json;
mod link;
mod migrate;
mod model;
mod plan;
mod process;
mod review;
mod roadmap;
mod run;
mod search;
mod task;
mod worktree;
