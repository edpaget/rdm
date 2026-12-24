//! End-to-end CLI loops driven through the real `rdm` binary, each in its own
//! sandboxed temp tree: the editor/plugin argv and JSON contract
//! ([`plugin_loop`]), the Claude Code web bootstrap and land loop
//! ([`claude_code_web`]), backlog grooming ([`backlog_groom`]), the document
//! review revision loop ([`review_revision`]), the one-worktree-per-roadmap
//! review scoping ([`worktree_review`]) and the release install script
//! ([`install_script`]).
//!
//! Rust owns every fixture, command sequence, assertion and teardown; the
//! only scripts executed are the shipped `SessionStart.sh` template and
//! `install.sh`. All but [`install_script`] were ported from five retired
//! shell harnesses (the plugin, Claude Code web, backlog-groom,
//! review-revision and worktree-review loops); see
//! `docs/test-migration-inventory.md` § 8.

#[macro_use]
#[path = "../common/workflow_support.rs"]
mod workflow_support;

#[path = "../common/sandbox.rs"]
mod sandbox;

#[path = "../common/plan_fixture.rs"]
mod plan_fixture;

#[path = "../common/seeded_plan.rs"]
mod seeded_plan;

mod backlog_groom;
mod claude_code_web;
mod install_script;
mod plugin_loop;
mod review_revision;
mod worktree_review;

use std::process::Output;

use serde_json::Value;

use crate::workflow_support::Failure;

/// Unwraps a fixture result, panicking with the failure.
pub fn must<T>(r: Result<T, Failure>) -> T {
    r.unwrap_or_else(|f| panic!("{f}"))
}

/// Stdout of `out` as text.
pub fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// Stderr of `out` as text.
pub fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

/// The objects of a JSON array (or empty).
pub fn items(v: &Value) -> Vec<Value> {
    v.as_array().cloned().unwrap_or_default()
}

/// The string values of `key` across a JSON array.
pub fn field(v: &Value, key: &str) -> Vec<String> {
    items(v)
        .iter()
        .filter_map(|i| i[key].as_str().map(str::to_owned))
        .collect()
}
