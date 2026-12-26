#![warn(missing_docs)]
//! rdm-ext-runs: rdm's built-in `runs` extension, and the run-record and
//! spend logic it serves.
//!
//! The crate owns run records and cost reporting: the `run` kind ([`kind`],
//! [`model`]), the run operations and run-file I/O ([`ops`]), their refusals ([`Error`]), their JSON ([`json`]),
//! the views of the run and cost commands ([`display`]), and the roadmap
//! cost report that joins runs to session spend ([`cost_report`]).
//!
//! [`RunsExtension`] offers them as host operations: `run.record`,
//! `run.unit-start`, `run.unit-end`, `run.round`, `run.close`, `run.list`,
//! `run.show`, `cost.session` and `cost.report`. Each carries a command
//! hint, so every `rdm run …` command, `rdm cost` and `rdm cost report` is
//! generated from them, printed through its view. Run records are read and
//! written through a [`HostStore`](rdm_host::HostStore); the clock is read
//! at each call.
//!
//! The cost operations read Claude Code's transcripts through
//! [`rdm_transcript::FsTranscriptSource::from_env`], located by
//! `CLAUDE_CONFIG_DIR` (else `HOME`). The fallbacks to
//! `CLAUDE_CODE_SESSION_ID` — `run record`'s session uuid and `cost`'s
//! session — and to `RDM_RUN_SESSION_UUIDS` — the sessions a host noted,
//! which each command that writes a run adds to it — are adapter defaults,
//! offered as hints.
//!
//! [`RunsExtension`] declares the kind, whose typed view is [`Run`], through
//! [`Extension::kinds`](rdm_host::Extension::kinds), so a host with the
//! extension reads run records for links, tags and the edge table, and one
//! without it has no such kind.
//!
//! The crate depends on `rdm-host`, `rdm-kernel`, `rdm-core`, `rdm-transcript` and the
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

pub use error::{Error, Result};
pub use extension::RunsExtension;

/// The registry of the kinds core and the extensions that own them
/// declare: what the unit tests read plan-repo files through.
#[cfg(test)]
pub(crate) fn test_kinds() -> &'static rdm_kernel::kind::KindRegistry {
    static KINDS: std::sync::LazyLock<rdm_kernel::kind::KindRegistry> =
        std::sync::LazyLock::new(|| {
            rdm_host::ExtensionHost::builder(rdm_core::vocabulary::base_registry())
                .extension(Box::new(rdm_ext_tasks::TasksExtension::new()))
                .extension(Box::new(rdm_ext_roadmaps::RoadmapsExtension::new()))
                .build()
                .into_kinds()
        });
    &KINDS
}
