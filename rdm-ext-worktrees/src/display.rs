//! The human output of `rdm worktree add`/`list`/`current`/`remove`/
//! `prune`: each function returns the lines a command prints, each ending
//! in a newline.

use rdm_git::worktree::{CurrentWorktree, PruneAction, PruneResult, WorktreeInfo};

use crate::json::PruneCounts;

/// `rdm worktree add`: the worktree's path on stdout, and the note for an
/// existing worktree on stderr (`None` when it was created).
#[must_use]
pub fn added(info: &WorktreeInfo) -> (String, Option<String>) {
    let note = (!info.created).then(|| "(existing worktree — nothing to create)\n".to_string());
    (format!("{}\n", info.path.display()), note)
}

/// `rdm worktree list`: one line per worktree, or that there are none.
#[must_use]
pub fn list(worktrees: &[WorktreeInfo]) -> String {
    if worktrees.is_empty() {
        return "No rdm worktrees.\n".to_string();
    }
    worktrees
        .iter()
        .map(|w| {
            let dirty = if w.dirty { " (dirty)" } else { "" };
            format!("{}  {}  {}{}\n", w.item, w.branch, w.path.display(), dirty)
        })
        .collect()
}

/// `rdm worktree current`: the checkout's item, or that it is in none.
#[must_use]
pub fn current(current: Option<&CurrentWorktree>) -> String {
    match current {
        Some(c) => {
            let inferred = if c.rdm_managed {
                ""
            } else {
                "  (inferred from branch)"
            };
            format!(
                "{}  {}  {}{}\n",
                c.item,
                c.branch,
                c.path.display(),
                inferred
            )
        }
        None => "Not in an rdm worktree.\n".to_string(),
    }
}

/// `rdm worktree remove`: what was removed, as the user named it.
#[must_use]
pub fn removed(target: &str) -> String {
    format!("Removed worktree for {target}\n")
}

/// `rdm worktree prune`: one line per result and the counts, or that there
/// was nothing to prune.
#[must_use]
pub fn pruned(results: &[PruneResult], dry_run: bool) -> String {
    if results.is_empty() {
        return "No done worktrees to prune.\n".to_string();
    }
    let mut out = String::new();
    for r in results {
        let note = match &r.action {
            PruneAction::Removed => "removed".to_string(),
            PruneAction::WouldRemove => "would remove".to_string(),
            PruneAction::SkippedDirty => "skipped (dirty — pass --force)".to_string(),
            PruneAction::RemovedBranchKept { reason } => {
                format!("removed, branch kept ({reason})")
            }
            PruneAction::Failed(e) => format!("failed: {e}"),
        };
        out.push_str(&format!("{}  {}  {}\n", r.item, r.path.display(), note));
    }
    let c = PruneCounts::of(results);
    if dry_run {
        out.push_str(&format!(
            "{} would be removed, {} skipped (dirty).\n",
            c.would_remove, c.skipped_dirty
        ));
    } else {
        out.push_str(&format!(
            "{} removed, {} branch kept, {} skipped (dirty), {} failed.\n",
            c.removed, c.branch_kept, c.skipped_dirty, c.failed
        ));
    }
    out
}
