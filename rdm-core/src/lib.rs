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

/// Plan repo configuration (`rdm.toml`).
pub mod config;
/// The kernel's model introspection types, re-exported.
pub mod describe;
/// The label helpers roadmaps and tasks share, and the body numbering review
/// anchors and numbered bodies agree on.
pub mod display;
/// Generic document wrapper combining frontmatter with a markdown body.
pub mod document;
/// Error types for rdm-core.
pub mod error;
/// The kernel's YAML frontmatter reader and writer, which every document
/// read and write goes through, plus its tests over rdm's own document types.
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
/// The `rdm:` link scheme: the kernel's grammar, re-exported, plus parsing
/// and extraction over the registry a host assembled.
pub mod link;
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

/// The document kernel this crate builds on, for naming its items (such as
/// [`kernel::Error`]) without a direct dependency on `rdm-kernel`.
pub use rdm_kernel as kernel;
/// Generic documents, the kind registry, the edge table, tags, the source
/// port, and the store, session and lock machinery, re-exported from
/// `rdm-kernel` at the paths they had in this crate.
pub use rdm_kernel::{doc, edge, kind, lock, markdown, query, session, source, store, tags};
