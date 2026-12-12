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

#[cfg(test)]
mod tests {
    use crate::{FileChange, FileStatus, ScopedCommit, StatusReport};

    fn fs(path: &str, change: FileChange) -> FileStatus {
        FileStatus {
            path: path.to_owned(),
            change,
        }
    }

    fn report() -> StatusReport {
        StatusReport {
            user: vec![
                fs("a.md", FileChange::Added),
                fs("m.md", FileChange::Modified),
                fs("d.md", FileChange::Deleted),
            ],
            others: vec![fs("o.md", FileChange::Modified)],
            unattributed: vec![fs("u.md", FileChange::Added)],
        }
    }

    #[test]
    fn only_an_empty_commit_over_a_dirty_tree_is_a_continuity_symptom() {
        let dirty = ScopedCommit {
            report: report(),
            ..ScopedCommit::default()
        };
        assert!(dirty.is_continuity_symptom());
        let clean = ScopedCommit::default();
        assert!(!clean.is_continuity_symptom(), "a clean tree is no symptom");
        let landed = ScopedCommit {
            sha: Some("abc".to_owned()),
            report: report(),
            ..ScopedCommit::default()
        };
        assert!(
            !landed.is_continuity_symptom(),
            "a landed commit is no symptom"
        );
    }
}
