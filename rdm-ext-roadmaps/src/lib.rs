#![warn(missing_docs)]
//! rdm-ext-roadmaps: rdm's built-in `roadmaps` extension.
//!
//! The crate owns roadmaps' and phases' logic: the operations ([`ops`]:
//! create, update with its transition stamping, estimates and blocked
//! reasons, dependencies, delete, split, archive and unarchive, the list
//! filters and sort, `next`), the tree ([`tree`]), promote ([`promote`]),
//! their refusals ([`Error`]), and their JSON ([`json`]) and human output
//! ([`display`]).
//!
//! It offers the roadmap and phase commands as host operations
//! ([`RoadmapsExtension`]), from which the `rdm roadmap …`, `rdm phase …`,
//! `rdm list`, `rdm next`, `rdm tree` and `rdm promote` commands are
//! generated, each printing its text and markdown through its view
//! ([`display::view`]):
//!
//! - `roadmap.create`, `roadmap.show`, `roadmap.update`, `roadmap.list`,
//!   `roadmap.depend`, `roadmap.undepend`, `roadmap.deps`, `roadmap.delete`,
//!   `roadmap.split`, `roadmap.archive`, `roadmap.unarchive` (`rdm roadmap
//!   …`) and `roadmap.overview` (`rdm list`);
//! - `phase.create`, `phase.list`, `phase.show`, `phase.history`,
//!   `phase.remove` (`rdm phase …`) and `phase.next` (`rdm next`);
//! - `tree.show` (`rdm tree`);
//! - `roadmap.promote` (`rdm promote`): a task promoted to a new roadmap,
//!   or consolidated into an existing one as a phase ([`promote`]).
//!
//! A command that prints JSON has an operation returning that JSON; a
//! command that prints only a line of text has one returning what it wrote
//! — the roadmap, or `{deleted}`, `{archived}`, `{unarchived}`, `{removed}`
//! naming the document. Every read and write goes through a
//! [`rdm_host::HostStore`].
//!
//! `roadmap.get` and `phase.get` have no command: each reads one document
//! and nothing else (a roadmap without its phases; a phase without its
//! neighbours or implementing plans), for an extension that needs only the
//! item itself — so a document elsewhere in the project that does not
//! parse cannot fail the read. `roadmap.records` and `phase.stamp-review`
//! have no command either: the first lists a project's roadmaps, each with
//! its computed status and its phases, for an extension that reads them
//! all (search, the backlog report, the review queues); the second sets a
//! phase to `needs-review` with a review stamp (`rdm review restamp`).
//!
//! Promote reads and writes the task it promotes only through the host
//! (`task.get`, `task.fold-into`), and its refusals are this crate's
//! [`Error`].
//!
//! The crate declares the roadmap and phase kinds
//! ([`rdm_host::Extension::kinds`]): their declaration, layouts and path
//! builders ([`kind`]), their document types and status enum ([`model`]),
//! and their typed readers and writers ([`io`]), which raise
//! `RoadmapNotFound` and `PhaseNotFound`. What more than one kind uses
//! stays in `rdm-core`: the kind and layout names, the phase `stem` alias
//! forms and the reserved roadmap slugs (`rdm_core::vocabulary`), the
//! shared reference grammar, the field types `GateOverride`, `Difficulty`
//! and `ModelTier`, the field-update vocabulary `rdm_core::ops::update::*`,
//! the kind-generic status write `rdm_core::ops::status_write`, and
//! `rdm_core::json::PlanRefJson`. Archive
//! and unarchive move documents with the kernel's relocate primitive
//! (`rdm_kernel::relocate`).
//!
//! The crate depends on `rdm-host`, `rdm-kernel`, `rdm-core` and the shared `rdm-extkit`,
//! and on no other extension crate. The `rdm` binary compiles it in behind
//! its default `ext-roadmaps` cargo feature.

pub mod display;
pub mod error;
mod extension;
pub mod io;
pub mod json;
pub mod kind;
pub mod model;
pub mod ops;
pub mod promote;
pub mod tree;

pub use error::{Error, Result};
pub use extension::RoadmapsExtension;

/// The registry of the kinds core and the roadmaps extension declare: what
/// the unit tests read roadmap and phase files through.
#[cfg(test)]
pub(crate) fn test_kinds() -> &'static rdm_kernel::kind::KindRegistry {
    static KINDS: std::sync::LazyLock<rdm_kernel::kind::KindRegistry> =
        std::sync::LazyLock::new(|| {
            rdm_host::ExtensionHost::builder(rdm_core::vocabulary::base_registry())
                .extension(Box::new(crate::RoadmapsExtension::new()))
                .build()
                .into_kinds()
        });
    &KINDS
}
