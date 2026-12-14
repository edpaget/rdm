//! Where the two item-reference types meet: `rdm-git`'s worktree
//! [`ItemRef`] (the `<roadmap>`, `<roadmap>/<phase>`, `task/<slug>` grammar
//! worktrees and branches are named in) and rdm-core's kind-prefixed
//! [`CoreItemRef`].
//!
//! `rdm-git` knows only git and its own worktree naming; every rule about
//! which plan items exist and which are done is the worktrees extension's
//! (`rdm_ext_worktrees::items`), read through the host's item operations.
//! These helpers compose the two for the `rdm worktree` and `rdm verify`
//! commands; [`checkout_item`] is the workspace's.

use std::path::Path;

use rdm_core::item_ref::ItemRef as CoreItemRef;
#[cfg(feature = "ext-worktrees")]
use rdm_ext_worktrees::items::{Calls, PlanItems, from_core};
use rdm_git::worktree::ItemRef;
#[cfg(feature = "ext-worktrees")]
use rdm_git::worktree::{PruneOptions, PruneResult, Result, WorktreeError, WorktreeInfo};

/// Converts a worktree item reference to rdm-core's kind-prefixed one.
///
/// The workspace attaches the checkout's item in every build with `git`,
/// with or without the worktrees extension, so this one type conversion is
/// kept here too (`rdm_ext_worktrees::items::to_core` is the same).
#[must_use]
pub fn to_core(item: &ItemRef) -> CoreItemRef {
    match item {
        ItemRef::Phase { roadmap, stem } => CoreItemRef::Phase {
            roadmap: roadmap.clone(),
            stem: stem.clone(),
        },
        ItemRef::Task { slug } => CoreItemRef::Task { slug: slug.clone() },
        ItemRef::Roadmap { roadmap } => CoreItemRef::Roadmap {
            roadmap: roadmap.clone(),
        },
    }
}

/// The plan item the checkout containing `cwd` is a worktree for, as
/// [`rdm_git::worktree::current`] reads it (the rdm marker, else the
/// branch name), converted to rdm-core's reference: `Ok(None)` when the
/// checkout is on none (or `cwd` is in no checkout), `Err` with why when
/// its item does not parse.
///
/// The one reading of "which item is this checkout for" both `rdm review
/// start` and the workspace an operation runs in use.
pub fn checkout_item(cwd: &Path) -> std::result::Result<Option<CoreItemRef>, String> {
    let Some(current) = rdm_git::worktree::current(cwd).ok().flatten() else {
        return Ok(None);
    };
    ItemRef::parse(&current.item)
        .map(|item| Some(to_core(&item)))
        .map_err(|e| e.to_string())
}

/// Canonicalizes an item reference against the plan items, validating that
/// it exists before any git mutation. A numeric phase identifier is resolved
/// to its stem.
///
/// # Errors
///
/// Returns [`WorktreeError::NotFound`] if `raw` is not a valid item
/// reference, if the roadmap/phase number cannot be resolved, or if the
/// referenced roadmap, phase or task does not exist in `project`.
#[cfg(feature = "ext-worktrees")]
pub fn resolve_item<C: Calls>(
    items: &mut PlanItems<C>,
    project: &str,
    raw: &str,
) -> Result<ItemRef> {
    let item = ItemRef::parse(raw)?;
    let resolved = items
        .resolve(project, to_core(&item))
        .map_err(|e| WorktreeError::NotFound(e.to_string()))?;
    from_core(resolved)
}

/// Best-effort canonicalization of a `remove` target.
///
/// An item reference with a numeric phase identifier is resolved to its stem
/// through the plan items; anything that does not parse or resolve as an
/// item (a filesystem path, or an item whose phase no longer exists) is
/// returned verbatim so it can still match by path or stored canonical
/// string.
#[cfg(feature = "ext-worktrees")]
pub fn resolve_target<C: Calls>(items: &mut PlanItems<C>, project: &str, raw: &str) -> String {
    let Ok(item) = ItemRef::parse(raw) else {
        return raw.to_string();
    };
    // Only a numeric phase stem needs plan-repo resolution; everything else is
    // already canonical.
    if let ItemRef::Phase { roadmap, stem } = &item
        && stem.parse::<u32>().is_ok()
    {
        if let Ok(resolved) = items.phase_stem(project, roadmap, stem) {
            return format!("{roadmap}/{resolved}");
        }
        return raw.to_string();
    }
    item.canonical()
}

/// Resolves the single registered worktree at `repo_root` that serves
/// `item`, using the roadmap-collapse policy every review-source reader
/// shares: `rdm_ext_worktrees::probe::review_worktree_item` computes the key (a
/// phase collapses to its roadmap's shared worktree; a task keys
/// `task/<slug>`), then `rdm_git::worktree::registered_worktree` looks it up.
///
/// Returns `Ok(None)` both when `item` names no worktree at all (never true
/// for a [`Phase`](ItemRef::Phase)/[`Task`](ItemRef::Task)/[`Roadmap`](ItemRef::Roadmap),
/// which always yield a key) and when no registered entry matches that key —
/// callers that need to distinguish those report the same "no worktree"
/// outcome for both.
///
/// # Errors
///
/// Returns any error from listing the registered worktrees at `repo_root`.
#[cfg(feature = "ext-worktrees")]
pub fn registered_worktree_for(repo_root: &Path, item: &ItemRef) -> Result<Option<WorktreeInfo>> {
    let Some(key) = rdm_ext_worktrees::probe::review_worktree_item(&to_core(item)) else {
        return Ok(None);
    };
    rdm_git::worktree::registered_worktree(repo_root, &key)
}

/// Removes every rdm worktree at `repo_root` whose plan item is already
/// `done` in `project`, as `rdm_ext_worktrees::items::PlanItems::is_done`
/// decides.
///
/// # Errors
///
/// Propagates the errors of `rdm_git::worktree::prune`'s single listing
/// pass; a single worktree's removal failure is reported in its
/// [`PruneResult`] instead.
#[cfg(feature = "ext-worktrees")]
pub fn prune<C: Calls>(
    repo_root: &Path,
    items: &mut PlanItems<C>,
    project: &str,
    opts: PruneOptions,
) -> Result<Vec<PruneResult>> {
    rdm_git::worktree::prune(
        repo_root,
        |item| items.is_done(project, &to_core(item)),
        opts,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn to_core_maps_each_variant_with_fields_preserved() {
        assert_eq!(
            to_core(&ItemRef::Phase {
                roadmap: "auth".to_string(),
                stem: "phase-1-design".to_string(),
            }),
            CoreItemRef::Phase {
                roadmap: "auth".to_string(),
                stem: "phase-1-design".to_string(),
            }
        );
        assert_eq!(
            to_core(&ItemRef::Task {
                slug: "fix-bug".to_string(),
            }),
            CoreItemRef::Task {
                slug: "fix-bug".to_string(),
            }
        );
        assert_eq!(
            to_core(&ItemRef::Roadmap {
                roadmap: "auth".to_string(),
            }),
            CoreItemRef::Roadmap {
                roadmap: "auth".to_string(),
            }
        );
    }
}
