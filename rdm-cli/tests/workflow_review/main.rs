//! Rust-driven component tests for the review workflow (`.claude/workflows/`
//! `lib/review.mjs`, `lib/plan-review.mjs`, and the `rdm-wf-review-refute-fix`
//! and `rdm-wf-plan-review` engines) and of the sweep built on it
//! (`rdm-wf-standards-sweep`), executed under Node through
//! `rdm_devtools::workflow`.
//!
//! Rust owns every scenario, scripted fake-agent reply, expected value and
//! assertion; the JavaScript under test is the real source. Persistence and
//! gates run against the real `rdm` binary.

#[macro_use]
#[path = "../common/workflow_support.rs"]
mod workflow_support;

mod support;

#[path = "../common/sandbox.rs"]
mod sandbox;

#[path = "../common/plan_fixture.rs"]
mod plan_fixture;

mod consolidate;
mod contract;
mod coverage;
mod cross_find;
mod disposition;
mod driver;
mod effort;
mod engine;
mod generators;
mod guidance;
mod late;
mod old_violations;
mod outcome;
mod persist;
mod pipeline;
mod plan;
mod plan_contract;
mod plan_driver;
mod recheck;
mod settled;
mod sweep;
mod trust_model;
mod worktree;
