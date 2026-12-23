//! What `rdm` prints, recorded: every case runs the binary against a
//! throwaway plan repo and compares the commands, their exit status, stdout
//! and stderr, and any files the case reads back, with a stored snapshot.
//!
//! One module per command family holds its plan files and its cases;
//! [`harness`] runs them. docs/dev-harnesses.md § "Accepting a change in CLI
//! output" says how to change a snapshot and how to add a case.

#[path = "../common/sandbox.rs"]
mod sandbox;

mod harness;
mod history;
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
