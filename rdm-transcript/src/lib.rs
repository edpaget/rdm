#![warn(missing_docs)]
//! rdm-transcript: reading Claude Code session transcripts and accounting
//! for their tokens.
//!
//! - [`transcript`] locates a session (or one Workflow run in it) in a
//!   Claude Code projects tree and builds its anchored token ledger, behind
//!   the read-only [`TranscriptSource`] port.
//! - [`usage`] is the per-model, per-token-class token accounting over
//!   already-read transcript text.
//! - [`FsTranscriptSource`] is the port over a projects directory on disk,
//!   located by `CLAUDE_CONFIG_DIR` (else `HOME`) through [`projects_root`].
//!
//! It depends on no rdm crate: transcript reading stays outside the plan
//! store, and rdm's runs extension reads spend through it.

mod fs;
pub mod transcript;
pub mod usage;

pub use fs::{FsTranscriptSource, ProjectsRootError, projects_root};
pub use transcript::{
    CountedRequests, EntryKind, MemoryTranscriptSource, ModelRow, ReportScope, ReportWarning,
    SessionLocation, SessionReport, SourceKind, SourceReport, TranscriptEntry, TranscriptError,
    TranscriptPath, TranscriptSource, UnanchoredEntry, UnanchoredKind, UsageSummary, WarningScope,
    WorkflowRunLocation, WorkflowRunReport, list_sessions, locate_session, locate_workflow_run,
    reap_session, reap_workflow_run,
};
pub use usage::{
    ModelUsage, ParsedTranscript, RequestUsage, TokenUsage, ToolUse, UsageLedger, UsageWarning,
    parse_transcript,
};
