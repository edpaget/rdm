#![warn(missing_docs)]
//! rdm-core: data model, parsing, file I/O, and index generation for rdm.

/// Agent configuration generation for AI coding assistants.
pub mod agent_config;
/// Anchor resolution: locating a review comment's span in a body,
/// including after the body has been edited.
pub mod anchor;
/// Internal Markdown AST types for structured document generation.
pub mod ast;
/// The kinds rdm stores — roadmap, phase, task, plan, review and run —
/// registered on the kind registry.
pub mod builtin_kinds;
/// Cross-repository change review: hunk-restricted anchoring of a review
/// comment to a quoted span of a source-repository file, and resolving it
/// again against a later tip.
pub mod change;
/// A review comment's coarsest true target: the range, file, commit, or
/// plan item it can honestly link to.
pub mod comment_target;
/// Plan repo configuration (`rdm.toml`).
pub mod config;
/// Conflict classification for merge conflict paths.
pub mod conflict;
/// Joining run records to session spend by time window: tokens per roadmap
/// and per phase.
pub mod cost_report;
/// Model introspection: discover what rdm tracks and the shape of each entity.
pub mod describe;
/// Display formatting functions for roadmaps, phases, and projects.
pub mod display;
/// The generic plan document: top-level frontmatter entries as source text
/// plus a markdown body.
pub mod doc;
/// Generic document wrapper combining frontmatter with a markdown body.
pub mod document;
/// The edge table: every link from a document, or from a place inside it,
/// to its target, read in bulk over the registered kinds and filtered.
pub mod edge;
/// Error types for rdm-core.
pub mod error;
/// The YAML frontmatter reader and writer every document read and write
/// goes through.
mod frontmatter;
/// Document I/O primitives for plan repo data.
pub mod io;
/// The typed view of a reference to a roadmap, phase, task or plan.
pub mod item_ref;
/// Serializable JSON output types for CLI and API consumers.
pub mod json;
/// The kind registry: where each kind of document lives, how it is
/// identified, its aliases, presentation roles and reference fields.
pub mod kind;
/// The `rdm:` link scheme: parsing document references over the kind
/// registry and code references, and extracting them from markdown bodies.
pub mod link;

/// Markdown frontmatter splitting and joining utilities.
pub mod markdown;
/// Data model types for roadmaps, phases, and tasks.
pub mod model;
/// Model-tier sizing policy: resolves a dispatch step (plus an optional
/// caller hint) to a concrete model id via the `[models]` config.
pub mod model_policy;
/// Domain operations for plan repo entities.
pub mod ops;
/// Path builders for plan repo layout.
pub mod paths;
/// Plan repo root resolution: locating the plan repo directory and expanding
/// path shorthand (`~`, `.`, `..`).
pub mod root;
/// Fuzzy search across plan repo content (roadmaps, phases, and tasks).
pub mod search;
/// The read-only source-repository port — resolve a revision, read what a
/// path holds at a revision, diff a path between two revisions — plus an
/// in-memory implementation.
pub mod source;
/// Which source repository a command reads from, as a pure decision shared
/// by `rdm link check` and `rdm review --on change/…`.
pub mod source_select;
/// Tag primitives: the shared tag-filter predicate and tag normalization.
pub mod tags;
/// Locating a Claude Code session on disk and building its anchored token
/// ledger, behind the read-only `TranscriptSource` port.
pub mod transcript;
/// Hierarchical tree view of plan repo contents.
pub mod tree;
/// Per-model, per-token-class token accounting over already-read transcript
/// text.
pub mod usage;
/// The read-only worktree port the `reviewed` transition gate's cleanliness
/// precondition reads through, plus a fail-closed `git status --porcelain`
/// parser and an in-memory double for tests.
pub mod worktree;

/// The document kernel this crate builds on, for naming its items (such as
/// [`kernel::Error`]) without a direct dependency on `rdm-kernel`.
pub use rdm_kernel as kernel;
/// The store, session and lock machinery, re-exported from `rdm-kernel` at
/// the paths they had in this crate.
pub use rdm_kernel::{lock, session, store};

pub use transcript::{
    EntryKind, MemoryTranscriptSource, ModelRow, ReportScope, ReportWarning, SessionLocation,
    SessionReport, SourceKind, SourceReport, TranscriptEntry, TranscriptError, TranscriptPath,
    TranscriptSource, UnanchoredEntry, UnanchoredKind, UsageSummary, WarningScope,
    WorkflowRunLocation, WorkflowRunReport, list_sessions, locate_session, locate_workflow_run,
    reap_session, reap_workflow_run,
};
pub use usage::{
    ModelUsage, ParsedTranscript, RequestUsage, TokenUsage, ToolUse, UsageLedger, UsageWarning,
    parse_transcript,
};
pub use worktree::{ReviewSource, ReviewSourceRequest, resolve_review_source};
