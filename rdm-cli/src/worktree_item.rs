//! Where the two item-reference types meet: `rdm-git`'s worktree
//! [`ItemRef`] (the `<roadmap>`, `<roadmap>/<phase>`, `task/<slug>` grammar
//! worktrees and branches are named in) and rdm-core's kind-prefixed
//! [`CoreItemRef`].
//!
//! `rdm-git` knows only git and its own worktree naming; every rule about
//! which plan items exist and which are done lives in `rdm_core::worktree`.
//! These helpers compose the two for the `rdm worktree`, `rdm verify` and
//! `rdm review` commands, the only callers.

use std::path::Path;

use rdm_core::item_ref::ItemRef as CoreItemRef;
use rdm_core::store::Store;
use rdm_core::worktree::WorktreeItemError;
use rdm_git::worktree::{ItemRef, PruneOptions, PruneResult, Result, WorktreeError, WorktreeInfo};

/// Converts a worktree item reference to rdm-core's kind-prefixed one, the
/// type core policy such as `review_worktree_item` and `item_is_done` takes.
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

/// Converts a core item reference back to a worktree one. Only a roadmap,
/// phase or task names a worktree; anything else is refused as core's
/// [`WorktreeItemError::NoWorktree`] would word it.
fn from_core(item: CoreItemRef) -> Result<ItemRef> {
    match item {
        CoreItemRef::Phase { roadmap, stem } => Ok(ItemRef::Phase { roadmap, stem }),
        CoreItemRef::Task { slug } => Ok(ItemRef::Task { slug }),
        CoreItemRef::Roadmap { roadmap } => Ok(ItemRef::Roadmap { roadmap }),
        other @ CoreItemRef::Plan { .. } => Err(WorktreeError::NotFound(
            WorktreeItemError::NoWorktree {
                item: other.label(),
            }
            .to_string(),
        )),
    }
}

/// Canonicalizes an item reference against the plan `store`, validating that
/// it exists before any git mutation. A numeric phase identifier is resolved
/// to its stem.
///
/// # Errors
///
/// Returns [`WorktreeError::NotFound`] if `raw` is not a valid item
/// reference, if the roadmap/phase number cannot be resolved, or if the
/// referenced roadmap, phase or task does not exist in `project`.
pub fn resolve_item(store: &impl Store, project: &str, raw: &str) -> Result<ItemRef> {
    let item = ItemRef::parse(raw)?;
    let resolved = rdm_core::worktree::resolve_worktree_item(store, project, to_core(&item))
        .map_err(|e| WorktreeError::NotFound(e.to_string()))?;
    from_core(resolved)
}

/// Best-effort canonicalization of a `remove` target.
///
/// An item reference with a numeric phase identifier is resolved to its stem
/// against the plan `store`; anything that does not parse or resolve as an
/// item (a filesystem path, or an item whose phase no longer exists) is
/// returned verbatim so it can still match by path or stored canonical
/// string.
pub fn resolve_target(store: &impl Store, project: &str, raw: &str) -> String {
    let Ok(item) = ItemRef::parse(raw) else {
        return raw.to_string();
    };
    // Only a numeric phase stem needs plan-repo resolution; everything else is
    // already canonical.
    if let ItemRef::Phase { roadmap, stem } = &item
        && stem.parse::<u32>().is_ok()
    {
        if let Ok(resolved) =
            rdm_core::ops::phase::resolve_phase_stem(store, project, roadmap, stem)
        {
            return format!("{roadmap}/{resolved}");
        }
        return raw.to_string();
    }
    item.canonical()
}

/// Resolves the single registered worktree at `repo_root` that serves
/// `item`, using the roadmap-collapse policy every review-source reader
/// shares: `rdm_core::worktree::review_worktree_item` computes the key (a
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
pub fn registered_worktree_for(repo_root: &Path, item: &ItemRef) -> Result<Option<WorktreeInfo>> {
    let Some(key) = rdm_core::worktree::review_worktree_item(&to_core(item)) else {
        return Ok(None);
    };
    rdm_git::worktree::registered_worktree(repo_root, &key)
}

/// Removes every rdm worktree at `repo_root` whose plan item is already
/// `done` in `project`, as `rdm_core::worktree::item_is_done` decides.
///
/// # Errors
///
/// Propagates the errors of `rdm_git::worktree::prune`'s single listing
/// pass; a single worktree's removal failure is reported in its
/// [`PruneResult`] instead.
pub fn prune(
    repo_root: &Path,
    store: &impl Store,
    project: &str,
    opts: PruneOptions,
) -> Result<Vec<PruneResult>> {
    rdm_git::worktree::prune(
        repo_root,
        |item| rdm_core::worktree::item_is_done(store, project, &to_core(item)),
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

    /// Builds a plan store fixture with one roadmap (`my-roadmap`) carrying phase
    /// number 2 (`phase-2-do-thing`) and one task (`fix-bug`).
    fn plan_fixture() -> (tempfile::TempDir, rdm_store_fs::FsStore) {
        let dir = tempfile::tempdir().unwrap();
        let mut store = rdm_store_fs::FsStore::new(dir.path());
        rdm_core::ops::init::init(&mut store).unwrap();
        rdm_core::ops::project::create_project(&mut store, "proj", "Proj").unwrap();
        rdm_core::ops::roadmap::create_roadmap(
            &mut store,
            rdm_core::ops::roadmap::CreateRoadmap {
                project: "proj",
                slug: "my-roadmap",
                title: "My Roadmap",
                ..Default::default()
            },
        )
        .unwrap();
        rdm_core::ops::phase::create_phase(
            &mut store,
            rdm_core::ops::phase::CreatePhase {
                project: "proj",
                roadmap: "my-roadmap",
                slug: "do-thing",
                title: "Do Thing",
                number: Some(2),
                ..Default::default()
            },
        )
        .unwrap();
        rdm_core::ops::task::create_task(
            &mut store,
            rdm_core::ops::task::CreateTask {
                project: "proj",
                slug: "fix-bug",
                title: "Fix Bug",
                priority: rdm_core::model::Priority::Medium,
                ..Default::default()
            },
        )
        .unwrap();
        (dir, store)
    }

    #[test]
    fn resolve_item_resolves_phase_number_to_stem() {
        let (_dir, store) = plan_fixture();
        let item = resolve_item(&store, "proj", "my-roadmap/2").unwrap();
        assert_eq!(
            item,
            ItemRef::Phase {
                roadmap: "my-roadmap".to_string(),
                stem: "phase-2-do-thing".to_string(),
            }
        );
    }

    #[test]
    fn resolve_item_validates_roadmap() {
        let (_dir, store) = plan_fixture();
        assert_eq!(
            resolve_item(&store, "proj", "my-roadmap").unwrap(),
            ItemRef::Roadmap {
                roadmap: "my-roadmap".to_string(),
            }
        );
        assert!(matches!(
            resolve_item(&store, "proj", "no-such-roadmap"),
            Err(WorktreeError::NotFound(_))
        ));
    }

    #[test]
    fn resolve_item_unknown_phase_is_not_found() {
        let (_dir, store) = plan_fixture();
        // Numeric identifier with no matching phase.
        assert!(matches!(
            resolve_item(&store, "proj", "my-roadmap/99"),
            Err(WorktreeError::NotFound(_))
        ));
        // Non-numeric stem that does not exist passes resolve_phase_stem but
        // fails the load_phase existence check.
        assert!(matches!(
            resolve_item(&store, "proj", "my-roadmap/phase-9-nope"),
            Err(WorktreeError::NotFound(_))
        ));
    }

    #[test]
    fn resolve_item_validates_task() {
        let (_dir, store) = plan_fixture();
        assert_eq!(
            resolve_item(&store, "proj", "task/fix-bug").unwrap(),
            ItemRef::Task {
                slug: "fix-bug".to_string()
            }
        );
        assert!(matches!(
            resolve_item(&store, "proj", "task/nope"),
            Err(WorktreeError::NotFound(_))
        ));
    }

    #[test]
    fn resolve_target_resolves_phase_number() {
        let (_dir, store) = plan_fixture();
        assert_eq!(
            resolve_target(&store, "proj", "my-roadmap/2"),
            "my-roadmap/phase-2-do-thing"
        );
    }

    #[test]
    fn resolve_target_passes_through_unparseable_and_tasks() {
        let (_dir, store) = plan_fixture();
        // A filesystem path (leading slash → empty roadmap) is returned verbatim.
        assert_eq!(resolve_target(&store, "proj", "/some/path"), "/some/path");
        // A task ref is returned canonically.
        assert_eq!(
            resolve_target(&store, "proj", "task/fix-bug"),
            "task/fix-bug"
        );
        // An unresolvable numeric phase falls back to the raw input verbatim.
        assert_eq!(
            resolve_target(&store, "proj", "my-roadmap/99"),
            "my-roadmap/99"
        );
    }
}
