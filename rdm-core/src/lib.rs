#![warn(missing_docs)]
//! rdm-core: the shared layer below rdm's extensions.
//!
//! It holds what more than one extension or adapter must agree on, since
//! extension crates never depend on one another: the vocabulary and base
//! registry, the field types and reference grammar kinds share, the shared
//! error enum, the plan repo's configuration and scope, and the few
//! operations more than one owner calls. It declares no kind. Every module
//! and the reason it is shared are listed in `docs/extension-architecture.md`
//! § "What the shared crates hold, and why".
//!
//! It re-exports nothing from `rdm-kernel`: a crate that names a kernel item
//! depends on `rdm-kernel` and imports it from `rdm_kernel`.

/// Plan repo configuration (`rdm.toml`).
pub mod config;
/// The label helpers roadmaps and tasks share, and the body numbering review
/// anchors and numbered bodies agree on.
pub mod display;
/// Generic document wrapper combining frontmatter with a markdown body.
pub mod document;
/// Error types for rdm-core.
pub mod error;
/// The kernel's YAML frontmatter reader and writer, tested over rdm's own
/// document types.
#[cfg(test)]
mod frontmatter;
/// Document I/O primitives for plan repo data.
pub mod io;
/// The typed view of a reference to a roadmap, phase, task or plan.
pub mod item_ref;
/// The JSON shapes more than one extension emits.
pub mod json;
/// The pieces of link checking and backlinks a kind supplies as code: its
/// structural commit references, its parts' code anchors, and its
/// not-found error.
pub mod kind_links;
/// The field types and reference grammar more than one kind shares.
pub mod model;
/// The mutation seam and the operations more than one owner calls.
pub mod ops;
/// Path builders for plan repo layout.
pub mod paths;
/// Plan repo root resolution: locating the plan repo directory and expanding
/// path shorthand (`~`, `.`, `..`).
pub mod root;
/// Which source repository a command reads from, as a pure decision shared
/// by `rdm link check` and `rdm review --on change/…`.
pub mod source_select;
/// A frontmatter type for the generic document and frontmatter tests.
#[cfg(test)]
pub(crate) mod test_fixture;
/// The kind, layout and relation names every extension spells alike, and
/// the base registry every host starts from.
pub mod vocabulary;
/// The worktree observation vocabulary the worktrees extension answers in
/// and the `reviewed` transition gate's cleanliness precondition reads.
pub mod worktree;
