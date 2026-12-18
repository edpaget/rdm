#![warn(missing_docs)]
//! rdm-ext-runs: rdm's built-in `runs` extension, and the run-record and
//! spend logic it serves.
//!
//! The crate owns run records and cost reporting: the `run` kind ([`kind`],
//! [`model`]), the run operations and run-file I/O ([`ops`]), their refusals ([`Error`]), their JSON ([`json`]),
//! their terminal and Markdown rendering ([`display`]), the roadmap cost
//! report that joins runs to session spend ([`cost_report`]), and the human
//! output of the spend commands ([`render`]). The `rdm run …` and
//! `rdm cost …` commands call these functions directly, and so does the
//! extension.
//!
//! [`RunsExtension`] offers them as host operations: `run.record`,
//! `run.unit-start`, `run.unit-end`, `run.round`, `run.close`, `run.list`,
//! `run.show`, `cost.session` and `cost.report`. Each returns what the
//! command prints with `--format json`. Run records are read and written
//! through a [`HostStore`](rdm_host::HostStore); the clock is read at each
//! call, as the commands read it.
//!
//! The cost operations read Claude Code's transcripts through
//! [`rdm_transcript::FsTranscriptSource::from_env`], the source the
//! commands use, located by `CLAUDE_CONFIG_DIR` (else `HOME`). The
//! commands' fallbacks to `CLAUDE_CODE_SESSION_ID` — `run record`'s session
//! uuid and `cost`'s session — are adapter defaults, offered as hints.
//!
//! [`RunsExtension`] declares the kind, whose typed view is [`Run`], through
//! [`Extension::kinds`](rdm_host::Extension::kinds), so a host with the
//! extension reads run records for links, tags and the edge table, and one
//! without it has no such kind.
//!
//! The crate depends on `rdm-host`, `rdm-core`, `rdm-transcript` and the
//! shared `rdm-extkit`, and on no other extension crate. The `rdm` binary
//! compiles it in behind its default `ext-runs` cargo feature.
//!
//! [`Run`]: crate::model::Run

pub mod cost_report;
pub mod display;
pub mod error;
mod extension;
pub mod json;
pub mod kind;
pub mod model;
pub mod ops;
pub mod render;

pub use error::{Error, Result};
pub use extension::RunsExtension;

/// The registry of the kinds core and the extensions that own them
/// declare: what the unit tests read plan-repo files through.
#[cfg(test)]
pub(crate) fn test_kinds() -> &'static rdm_core::kind::KindRegistry {
    static KINDS: std::sync::LazyLock<rdm_core::kind::KindRegistry> =
        std::sync::LazyLock::new(|| {
            rdm_host::ExtensionHost::builder(rdm_core::vocabulary::base_registry())
                .extension(Box::new(rdm_ext_tasks::TasksExtension::new()))
                .extension(Box::new(rdm_ext_roadmaps::RoadmapsExtension::new()))
                .build()
                .into_kinds()
        });
    &KINDS
}
