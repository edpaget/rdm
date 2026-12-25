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
//! `rdm-devtools-ext-fixture` binary; and [`fake_scorer`], a stand-in for the
//! local model server that the estimator's scorer asks, for tests.

#![warn(missing_docs)]

#[cfg(not(unix))]
compile_error!(
    "rdm-devtools process support requires a unix target (process groups and SIGINT/SIGTERM)"
);

pub mod codex_coexistence;
pub mod ext_fixture;
pub mod fake_scorer;
#[cfg(test)]
#[path = "../../rdm-git/src/git_test_support.rs"]
mod git_test_support;
pub mod measure;
pub mod process;
pub mod workflow;

/// The kinds of plan document the measurement tools read: the host
/// builder's base with the kinds the tasks, roadmaps, plans and reviews
/// extensions declare, assembled once as `rdm` assembles its own.
pub fn kinds() -> &'static rdm_kernel::kind::KindRegistry {
    static KINDS: std::sync::LazyLock<rdm_kernel::kind::KindRegistry> =
        std::sync::LazyLock::new(|| {
            rdm_host::ExtensionHost::builder(rdm_core::vocabulary::base_registry())
                .extension(Box::new(rdm_ext_tasks::TasksExtension::new()))
                .extension(Box::new(rdm_ext_roadmaps::RoadmapsExtension::new()))
                .extension(Box::new(rdm_ext_plans::PlansExtension::new()))
                .extension(Box::new(rdm_ext_reviews::ReviewsExtension::new()))
                .build()
                .into_kinds()
        });
    &KINDS
}
