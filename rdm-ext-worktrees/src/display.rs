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

/// `rdm review source`: the source identity a review of an item binds — its
/// item, repository, checkout, branch, base and head, a head that moved
/// from the expected one, why the base fell back, and a declared no-code
/// review — then its changed files and its diff, in the shared rendering
/// vocabulary.
///
/// # Errors
///
/// The decode error, when `output` is not a source identity.
pub fn review_source(output: &serde_json::Value) -> Result<rdm_host::View, serde_json::Error> {
    let identity: crate::source::ReviewSource = serde_json::from_value(output.clone())?;
    let mut fields = vec![
        ("Item", identity.item),
        ("Repository", identity.repository),
        ("Path", identity.path),
        ("Branch", identity.branch),
        ("Base", identity.base),
        ("Head", identity.head),
    ];
    if let Some(moved) = identity.head_moved_from {
        fields.push(("Head moved from", moved));
    }
    if let Some(note) = identity.base_note {
        fields.push(("Base note", note));
    }
    if identity.no_code {
        fields.push(("No code", "declared".to_string()));
    }
    let mut view = rdm_host::View::new().fields(fields);
    if !identity.changed_files.is_empty() {
        view = view.list(identity.changed_files);
    }
    if !identity.diff_text.is_empty() {
        view = view.body(identity.diff_text);
    }
    Ok(view)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rdm_host::view::NoSpell;
    use serde_json::json;

    fn identity(extra: serde_json::Value) -> serde_json::Value {
        let mut identity = json!({
            "item": "rdm:task/fix",
            "repository": "/src/.git",
            "path": "/src",
            "branch": "task/fix",
            "base": "b".repeat(40),
            "head": "a".repeat(40),
            "changedFiles": ["src/lib.rs"],
            "diffText": "diff --git a/src/lib.rs b/src/lib.rs\n",
            "noCode": false
        });
        identity
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        identity
    }

    #[test]
    fn review_source_lists_the_identity_its_files_and_its_diff() {
        assert_eq!(
            review_source(&identity(json!({}))).unwrap().text(&NoSpell),
            format!(
                "Item: rdm:task/fix\nRepository: /src/.git\nPath: /src\nBranch: task/fix\n\
                 Base: {}\nHead: {}\n\nsrc/lib.rs\n\n\
                 diff --git a/src/lib.rs b/src/lib.rs\n",
                "b".repeat(40),
                "a".repeat(40)
            )
        );
    }

    #[test]
    fn review_source_names_a_moved_head_a_base_note_and_no_code() {
        let text = review_source(&identity(json!({
            "changedFiles": [],
            "diffText": "",
            "noCode": true,
            "headMovedFrom": "c".repeat(40),
            "baseNote": "merge-base with main"
        })))
        .unwrap()
        .text(&NoSpell);
        assert!(
            text.ends_with(&format!(
                "Head moved from: {}\nBase note: merge-base with main\nNo code: declared\n",
                "c".repeat(40)
            )),
            "{text}"
        );
        assert!(review_source(&json!({})).is_err());
    }
}
