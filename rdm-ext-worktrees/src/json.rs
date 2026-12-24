//! The worktree JSON `rdm worktree add`/`list`/`current`/`remove`/`prune`
//! and `throwaway` print with `--format json`.

use rdm_core::item_ref::ItemRef;
use rdm_core::model::ReviewTarget;
use rdm_git::throwaway::Throwaway;
use rdm_git::worktree::{PruneAction, PruneResult, WorktreeInfo};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::items::to_core;

/// The structured identity of a roadmap, phase, or task: the target's own
/// fields (`kind`, then `roadmap`/`stem`/`slug`) plus its `ref` and
/// `review_ref` strings.
///
/// # Examples
///
/// ```
/// use rdm_core::item_ref::ItemRef;
/// use rdm_core::model::ReviewTarget;
/// use rdm_ext_worktrees::json::ItemRefJson;
///
/// let json = ItemRefJson::new(ReviewTarget::Item(ItemRef::Phase {
///     roadmap: "alpha".into(),
///     stem: "phase-1-setup".into(),
/// }))
/// .unwrap();
/// let value = serde_json::to_value(&json).unwrap();
/// assert_eq!(value["kind"], "phase");
/// assert_eq!(value["roadmap"], "alpha");
/// assert_eq!(value["stem"], "phase-1-setup");
/// assert_eq!(value["ref"], "alpha/phase-1-setup");
/// assert_eq!(value["review_ref"], "phase/alpha/phase-1-setup");
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ItemRefJson {
    /// The item, flattened into this object as `kind` plus its fields.
    #[serde(flatten)]
    pub target: ReviewTarget,
    /// The item reference (`<roadmap>`, `<roadmap>/<stem>`, or
    /// `task/<slug>`) — the grammar `rdm worktree` accepts.
    #[serde(rename = "ref")]
    pub item_ref: String,
    /// The review-target reference — the form `rdm review --on` accepts.
    pub review_ref: String,
}

impl ItemRefJson {
    /// Builds the block for a roadmap, phase, or task target; `None` for a
    /// plan or change target, which is not an item.
    #[must_use]
    pub fn new(target: ReviewTarget) -> Option<Self> {
        match target {
            ReviewTarget::Item(ItemRef::Plan { .. }) | ReviewTarget::Change { .. } => None,
            _ => {
                let item_ref = target.item_ref()?;
                let review_ref = target.label();
                Some(ItemRefJson {
                    target,
                    item_ref,
                    review_ref,
                })
            }
        }
    }
}

/// The current state of a worktree's item, as `rdm worktree current`
/// reports it: a phase's or task's `status`, or a roadmap's phase counts
/// under the same rule `roadmap show` uses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ItemStateJson {
    /// A phase's status.
    Phase {
        /// Current status, as the phase stores it.
        status: String,
    },
    /// A task's status.
    Task {
        /// Current status, as the task stores it.
        status: String,
    },
    /// A roadmap's progress.
    Roadmap {
        /// Total number of phases.
        total_phases: usize,
        /// Number of terminal (`done` or `wont-fix`) phases.
        done_phases: usize,
        /// Progress as a human-readable string (e.g. "2/5 done").
        progress: String,
    },
}

impl ItemStateJson {
    /// The state of `target` in what its item operation returned (a
    /// phase's or task's `status`, as `phase.get`/`task.get` or the show
    /// operations carry it; a roadmap's counts, as `roadmap.show` does);
    /// `None` for a plan or change target, or an answer without the fields.
    #[must_use]
    pub fn from_show(target: &ReviewTarget, shown: &Value) -> Option<ItemStateJson> {
        match target {
            ReviewTarget::Item(ItemRef::Phase { .. }) => Some(ItemStateJson::Phase {
                status: shown["status"].as_str()?.to_string(),
            }),
            ReviewTarget::Item(ItemRef::Task { .. }) => Some(ItemStateJson::Task {
                status: shown["status"].as_str()?.to_string(),
            }),
            ReviewTarget::Item(ItemRef::Roadmap { .. }) => Some(ItemStateJson::Roadmap {
                total_phases: usize::try_from(shown["total_phases"].as_u64()?).ok()?,
                done_phases: usize::try_from(shown["done_phases"].as_u64()?).ok()?,
                progress: shown["progress"].as_str()?.to_string(),
            }),
            ReviewTarget::Item(ItemRef::Plan { .. }) | ReviewTarget::Change { .. } => None,
        }
    }
}

/// One rdm worktree, as `rdm worktree add`/`list`/`current`/`remove`
/// report it.
///
/// Every object carries `item`, `branch` and `path`, plus the item's
/// structured identity ([`ItemRefJson`]) whenever the stored `item` string
/// parses. Each command then sets its own flag: `created` (`add`), `dirty`
/// (`list`), `rdm_managed` and the optional item `state` (`current`), or
/// `branch_deleted` (`remove`). Unset fields are omitted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WorktreeJson {
    /// The item string stored for the worktree (equals `ref` when it parses).
    pub item: String,
    /// The branch checked out in the worktree.
    pub branch: String,
    /// The worktree's absolute path.
    pub path: String,
    /// The item's structured identity, absent when `item` does not parse.
    #[serde(flatten)]
    pub item_ref: Option<ItemRefJson>,
    /// `add`: whether the worktree was created (`false` when it existed).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created: Option<bool>,
    /// `list`: whether the worktree has uncommitted changes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dirty: Option<bool>,
    /// `current`: whether an rdm marker identified the worktree (vs. the
    /// branch name alone).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rdm_managed: Option<bool>,
    /// `remove`: whether `--delete-branch` deleted the branch.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub branch_deleted: Option<bool>,
    /// `current`: the item's status or roadmap progress, when it could be
    /// loaded.
    #[serde(flatten)]
    pub state: Option<ItemStateJson>,
}

impl WorktreeJson {
    /// Builds the common fields; `target` is the parsed `item` string, if it
    /// parsed. Every command-specific field starts unset.
    #[must_use]
    pub fn new(
        item: &str,
        branch: &str,
        path: &std::path::Path,
        target: Option<ReviewTarget>,
    ) -> Self {
        WorktreeJson {
            item: item.to_string(),
            branch: branch.to_string(),
            path: path.display().to_string(),
            item_ref: target.and_then(ItemRefJson::new),
            created: None,
            dirty: None,
            rdm_managed: None,
            branch_deleted: None,
            state: None,
        }
    }

    /// The common fields of the rdm worktree `info`.
    #[must_use]
    pub fn of(info: &WorktreeInfo) -> Self {
        WorktreeJson::new(
            &info.item,
            &info.branch,
            &info.path,
            info.item_ref().map(|i| ReviewTarget::from(to_core(&i))),
        )
    }
}

/// A disposable worktree, as `rdm worktree throwaway` reports it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThrowawayJson {
    /// The id it was asked for by.
    pub id: String,
    /// The commit it has checked out.
    pub head: String,
    /// Its absolute path.
    pub path: String,
    /// Whether it was created (`false` when it was reset).
    pub created: bool,
}

impl From<Throwaway> for ThrowawayJson {
    fn from(made: Throwaway) -> Self {
        ThrowawayJson {
            id: made.id,
            head: made.head,
            path: made.path.display().to_string(),
            created: made.created,
        }
    }
}

/// Maps a [`PruneAction`] to its stable JSON discriminator.
#[must_use]
pub fn action_str(action: &PruneAction) -> &'static str {
    match action {
        PruneAction::Removed => "removed",
        PruneAction::WouldRemove => "would-remove",
        PruneAction::SkippedDirty => "skipped-dirty",
        PruneAction::RemovedBranchKept { .. } => "removed-branch-kept",
        PruneAction::Failed(_) => "failed",
    }
}

/// How many prune results took each action.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PruneCounts {
    /// Removed.
    pub removed: usize,
    /// Would be removed (`--dry-run`).
    pub would_remove: usize,
    /// Skipped as dirty.
    pub skipped_dirty: usize,
    /// Removed with the branch kept.
    pub branch_kept: usize,
    /// Failed.
    pub failed: usize,
}

impl PruneCounts {
    /// The counts of `results`.
    #[must_use]
    pub fn of(results: &[PruneResult]) -> PruneCounts {
        let count =
            |want: fn(&PruneAction) -> bool| results.iter().filter(|r| want(&r.action)).count();
        PruneCounts {
            removed: count(|a| matches!(a, PruneAction::Removed)),
            would_remove: count(|a| matches!(a, PruneAction::WouldRemove)),
            skipped_dirty: count(|a| matches!(a, PruneAction::SkippedDirty)),
            branch_kept: count(|a| matches!(a, PruneAction::RemovedBranchKept { .. })),
            failed: count(|a| matches!(a, PruneAction::Failed(_))),
        }
    }
}

/// The `rdm worktree prune --format json` object: each result, with the
/// retention reason of a removed-branch-kept one and the error of a failed
/// one, and the counts.
#[must_use]
pub fn prune_json(results: &[PruneResult]) -> Value {
    let arr: Vec<_> = results
        .iter()
        .map(|r| {
            let mut obj = json!({
                "item": r.item,
                "branch": r.branch,
                "path": r.path.display().to_string(),
                "action": action_str(&r.action),
            });
            // Surface the retention reason per-result for the
            // removed-branch-kept action so JSON is as informative as the
            // text note; absent for every other action.
            if let PruneAction::RemovedBranchKept { reason } = &r.action {
                obj["reason"] = Value::String(reason.clone());
            }
            // And a failed removal's error.
            if let PruneAction::Failed(error) = &r.action {
                obj["error"] = Value::String(error.clone());
            }
            obj
        })
        .collect();
    let counts = PruneCounts::of(results);
    json!({
        "results": arr,
        "removed": counts.removed,
        "would_remove": counts.would_remove,
        "skipped_dirty": counts.skipped_dirty,
        "branch_kept": counts.branch_kept,
        "failed": counts.failed,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn item_ref_json_serializes_roadmap_phase_and_task() {
        let v = serde_json::to_value(
            ItemRefJson::new(ReviewTarget::Item(ItemRef::Roadmap {
                roadmap: "alpha".into(),
            }))
            .unwrap(),
        )
        .unwrap();
        assert_eq!(
            v,
            serde_json::json!({
                "kind": "roadmap",
                "roadmap": "alpha",
                "ref": "alpha",
                "review_ref": "roadmap/alpha",
            })
        );
        let v = serde_json::to_value(
            ItemRefJson::new(ReviewTarget::Item(ItemRef::Phase {
                roadmap: "alpha".into(),
                stem: "phase-1-setup".into(),
            }))
            .unwrap(),
        )
        .unwrap();
        assert_eq!(
            v,
            serde_json::json!({
                "kind": "phase",
                "roadmap": "alpha",
                "stem": "phase-1-setup",
                "ref": "alpha/phase-1-setup",
                "review_ref": "phase/alpha/phase-1-setup",
            })
        );
        let v = serde_json::to_value(
            ItemRefJson::new(ReviewTarget::Item(ItemRef::Task { slug: "fix".into() })).unwrap(),
        )
        .unwrap();
        assert_eq!(
            v,
            serde_json::json!({
                "kind": "task",
                "slug": "fix",
                "ref": "task/fix",
                "review_ref": "task/fix",
            })
        );
    }

    #[test]
    fn item_ref_json_is_none_for_plan_and_change() {
        assert!(ItemRefJson::new(ReviewTarget::Item(ItemRef::Plan { slug: "p".into() })).is_none());
        assert!(
            ItemRefJson::new(ReviewTarget::Change {
                head: "a".repeat(40),
                base: None,
            })
            .is_none()
        );
    }

    #[test]
    fn worktree_json_omits_unset_fields_and_unparsed_item() {
        let json = WorktreeJson::new("", "b", std::path::Path::new("/w"), None);
        assert_eq!(
            serde_json::to_value(&json).unwrap(),
            serde_json::json!({ "item": "", "branch": "b", "path": "/w" })
        );
        let json = WorktreeJson {
            dirty: Some(true),
            ..WorktreeJson::new(
                "task/fix",
                "task/fix",
                std::path::Path::new("/w"),
                Some(ReviewTarget::Item(ItemRef::Task { slug: "fix".into() })),
            )
        };
        assert_eq!(
            serde_json::to_value(&json).unwrap(),
            serde_json::json!({
                "item": "task/fix",
                "branch": "task/fix",
                "path": "/w",
                "kind": "task",
                "slug": "fix",
                "ref": "task/fix",
                "review_ref": "task/fix",
                "dirty": true,
            })
        );
    }

    /// The state `rdm worktree current` reports is what the item's show
    /// operation answered: a phase's or task's status, a roadmap's progress
    /// (`roadmap.show` counts `wont-fix` as done, the rule `roadmap show`
    /// uses), and nothing for a plan.
    #[test]
    fn item_state_json_reports_status_and_roadmap_progress() {
        let phase = ReviewTarget::Item(ItemRef::Phase {
            roadmap: "alpha".into(),
            stem: "phase-3-c".into(),
        });
        assert_eq!(
            ItemStateJson::from_show(&phase, &json!({ "status": "in-progress" })),
            Some(ItemStateJson::Phase {
                status: "in-progress".to_string()
            })
        );
        let task = ReviewTarget::Item(ItemRef::Task { slug: "fix".into() });
        assert_eq!(
            ItemStateJson::from_show(&task, &json!({ "status": "open" })),
            Some(ItemStateJson::Task {
                status: "open".to_string()
            })
        );
        let roadmap = ReviewTarget::Item(ItemRef::Roadmap {
            roadmap: "alpha".into(),
        });
        let state = ItemStateJson::from_show(
            &roadmap,
            &json!({ "total_phases": 3, "done_phases": 2, "progress": "2/3 done" }),
        )
        .unwrap();
        assert_eq!(
            serde_json::to_value(&state).unwrap(),
            json!({ "total_phases": 3, "done_phases": 2, "progress": "2/3 done" })
        );
        assert_eq!(ItemStateJson::from_show(&task, &json!({})), None);
        assert_eq!(
            ItemStateJson::from_show(
                &ReviewTarget::Item(ItemRef::Plan { slug: "p".into() }),
                &json!({ "status": "draft" })
            ),
            None
        );
    }
}
