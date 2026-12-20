//! Report types for the working-tree views `rdm status`, `rdm commit` and
//! `rdm discard` print.
//!
//! Each porcelain builds one report value ([`StatusView`], [`ScopedCommit`],
//! [`ScopedDiscard`]); interfaces render it — the CLI builds the
//! `--format json` documents in `rdm-cli`.
//!
//! [`ScopedCommit`]: crate::ScopedCommit
//! [`ScopedDiscard`]: crate::ScopedDiscard

use crate::{StatusReport, SyncStatus};

/// A merge in progress in the plan repo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MergeState {
    /// Number of paths still carrying unresolved conflicts.
    pub unmerged: usize,
}

/// Everything `rdm status` reports, gathered before anything is printed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StatusView {
    /// The working tree, in the scoped or the whole-tree (`--all`) view.
    pub report: StatusReport,
    /// The merge in progress, or `None` when there is none.
    pub merge: Option<MergeState>,
    /// The sync state against the default remote, or `None` when no default
    /// remote is configured, there is no tracking ref, or the query failed.
    pub sync: Option<SyncStatus>,
    /// Warnings for stderr (a failed fetch, an undeterminable sync state).
    /// Printed in every output format and never part of the JSON document.
    pub warnings: Vec<String>,
}
