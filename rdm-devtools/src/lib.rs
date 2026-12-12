//! Repository-only developer tooling for rdm.
//!
//! This crate is never published or packaged with the rdm release: it holds
//! reusable support for development-time checks that should not live in the
//! shipped `rdm` binary. Today that is [`process`], a bounded process runner
//! used by live smoke checks (for example the opt-in Codex coexistence check)
//! to guarantee that a child process group is terminated and reaped, and that a
//! private file copy is removed, on every catchable exit path;
//! [`workflow`], a repository-only binding (tests and measurement tools) that
//! executes the real Claude Workflow JavaScript sources under Node so Rust can
//! drive them; [`measure`], the token/refuter measurement and corpus tools
//! behind the `rdm-measure` binary; and [`codex_coexistence`], the opt-in live
//! Codex coexistence smoke flow behind `rdm-smoke codex-coexistence`; and
//! [`ext_fixture`], the extension transport's conformance fixture behind the
//! `rdm-devtools-ext-fixture` binary.

#![warn(missing_docs)]

#[cfg(not(unix))]
compile_error!(
    "rdm-devtools process support requires a unix target (process groups and SIGINT/SIGTERM)"
);

pub mod codex_coexistence;
pub mod ext_fixture;
pub mod measure;
pub mod process;
pub mod workflow;
