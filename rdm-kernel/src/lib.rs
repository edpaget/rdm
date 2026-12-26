#![warn(missing_docs)]
//! rdm-kernel: the document kernel rdm is built on.
//!
//! The kernel holds mechanism, never domain: generic documents (top-level
//! frontmatter entries plus a markdown body) and the frontmatter reader and
//! writer, the kind registry that says where each kind of document lives
//! and how it is identified, `rdm:` link parsing over a registry, the edge
//! table, tags, the read-only source-repository port, the relocate
//! primitive that moves a document between layouts as one changeset
//! ([`relocate`]), the port an index of last commits reads a commit log
//! through ([`commit_log`]), the storage traits
//! and their in-memory backends, the per-session changeset journal and
//! lease machinery, and the file locks. It names no domain kind and
//! depends on no other rdm crate; the kinds rdm ships, and every rule about
//! them, live in `rdm-core`, which registers its kinds on this crate's
//! registry.

/// The commit log as data: every commit with the paths it changed against
/// each of its parents, for an index that answers for many paths at once.
pub mod commit_log;
/// What each kind's documents look like: the entry a kind declares through
/// its `describe` hook.
pub mod describe;
/// The generic document: top-level frontmatter entries as source text plus
/// a markdown body.
pub mod doc;
/// The edge table: every link from a document, or from a place inside it,
/// to its target, read in bulk over the registered kinds and filtered.
pub mod edge;
/// The kernel's error type.
pub mod error;
/// The YAML frontmatter reader and writer every document read and write
/// goes through.
pub mod frontmatter;
/// The headings of a markdown file: their text, the fragment a git forge
/// gives each one, and where each one's section ends.
pub mod heading;
/// The committed history of one document, read across every layout of its
/// kind.
pub mod history;
/// The kind registry: where each kind of document lives, how it is
/// identified, its aliases, presentation roles and reference fields.
pub mod kind;
/// The `rdm:` link scheme: parsing document references over a kind
/// registry and code references, and extracting them from markdown bodies.
pub mod link;
/// The two file locks: one that excludes, which the store's flush, commit and
/// discard hold, and a best-effort one, for the scoped commit.
pub mod lock;
/// Markdown frontmatter splitting and joining utilities.
pub mod markdown;
/// Respelling a document's bare reference entries as `rdm:` links, in
/// place.
pub mod migrate;
/// Document queries: the documents of chosen kinds in one project, kept by
/// tag and field predicates, and the one scalar field read a predicate
/// compares.
pub mod query;
/// Moving a document between its kind's layouts as one staged change.
pub mod relocate;
/// Session identity and the per-session changeset journal.
pub mod session;
/// The read-only source-repository port — resolve a revision, read what a
/// path holds at a revision, diff a path between two revisions — plus an
/// in-memory implementation, and its read-only history and linked-worktree
/// extensions.
pub mod source;
/// Storage abstraction: the store traits, store-relative paths and an
/// in-memory backend.
pub mod store;
/// Tags over documents of any registered kind: reading, writing, filtering,
/// counting and renaming them, plus the shared tag-filter predicate and tag
/// normalization.
pub mod tags;
/// A point in time, read and written in the one text form rdm's files and
/// JSON use.
pub mod timestamp;

pub use commit_log::{CommitLog, LoggedChange, LoggedCommit};
pub use doc::Doc;
pub use edge::{Edge, EdgeFilter, EdgeTable};
pub use error::{Error, FrontmatterError, Result, SyncError, SyncStep, ViewError};
pub use heading::{Heading, headings};
pub use kind::{DocRef, Kind, KindRegistry, KindSpec};
pub use link::{CodeFragment, Link, LinkParseError};
pub use lock::AdvisoryLock;
pub use query::{DocQuery, FieldPredicate, ListedDoc};
pub use session::{SessionId, SessionPaths};
pub use source::{
    ChangeSource, LinkedWorktree, ListedFile, ListedKind, MemorySourceRepo, SourceCommit,
    SourceEntry, SourceHistory, SourceListing, SourceRepo, WorktreeRepo,
};
pub use store::{MemoryStore, RelPath, Store, VersionedStore};
pub use timestamp::{ParseTimestampError, Timestamp};
