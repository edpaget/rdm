//! The `rdm worktree` item resolution: an item reference is validated and
//! canonicalized through the host's item operations (answered here by a
//! stand-in over an empty store) before any git mutation.

mod support;

use rdm_core::store::MemoryStore;
use rdm_ext_worktrees::commands::{resolve_item, resolve_target};
use rdm_ext_worktrees::{PlanItems, TopLevel};
use rdm_git::worktree::{ItemRef, WorktreeError};
use support::{Items, Phase, Task, context, host};

/// One roadmap (`my-roadmap`) carrying phase number 2
/// (`phase-2-do-thing`) and one task (`fix-bug`).
fn plan_fixture() -> Items {
    Items {
        phases: vec![Phase {
            roadmap: "my-roadmap",
            number: 2,
            stem: "phase-2-do-thing",
            status: "not-started",
            started_head: None,
        }],
        tasks: vec![Task {
            slug: "fix-bug",
            status: "open",
            started_head: None,
        }],
        empty_roadmaps: Vec::new(),
    }
}

/// Runs `f` over plan items read through a host answering for
/// [`plan_fixture`].
fn with_items<T>(f: impl FnOnce(&mut PlanItems<TopLevel<'_, 'static, MemoryStore>>) -> T) -> T {
    let (mut host, _) = host(plan_fixture());
    let mut store = MemoryStore::new();
    f(&mut PlanItems::new(TopLevel::new(
        &mut host,
        &mut store,
        context(),
    )))
}

#[test]
fn resolve_item_resolves_phase_number_to_stem() {
    let item = with_items(|items| resolve_item(items, "proj", "my-roadmap/2").unwrap());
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
    with_items(|items| {
        assert_eq!(
            resolve_item(items, "proj", "my-roadmap").unwrap(),
            ItemRef::Roadmap {
                roadmap: "my-roadmap".to_string(),
            }
        );
        assert!(matches!(
            resolve_item(items, "proj", "no-such-roadmap"),
            Err(WorktreeError::NotFound(_))
        ));
    });
}

#[test]
fn resolve_item_unknown_phase_is_not_found() {
    with_items(|items| {
        // Numeric identifier with no matching phase.
        assert!(matches!(
            resolve_item(items, "proj", "my-roadmap/99"),
            Err(WorktreeError::NotFound(_))
        ));
        // A stem that names no phase.
        assert!(matches!(
            resolve_item(items, "proj", "my-roadmap/phase-9-nope"),
            Err(WorktreeError::NotFound(_))
        ));
    });
}

#[test]
fn resolve_item_validates_task() {
    with_items(|items| {
        assert_eq!(
            resolve_item(items, "proj", "task/fix-bug").unwrap(),
            ItemRef::Task {
                slug: "fix-bug".to_string()
            }
        );
        assert!(matches!(
            resolve_item(items, "proj", "task/nope"),
            Err(WorktreeError::NotFound(_))
        ));
    });
}

#[test]
fn resolve_target_resolves_phase_number() {
    let target = with_items(|items| resolve_target(items, "proj", "my-roadmap/2"));
    assert_eq!(target, "my-roadmap/phase-2-do-thing");
}

#[test]
fn resolve_target_passes_through_unparseable_and_tasks() {
    with_items(|items| {
        // A filesystem path (leading slash → empty roadmap) is returned verbatim.
        assert_eq!(resolve_target(items, "proj", "/some/path"), "/some/path");
        // A task ref is returned canonically.
        assert_eq!(
            resolve_target(items, "proj", "task/fix-bug"),
            "task/fix-bug"
        );
        // An unresolvable numeric phase falls back to the raw input verbatim.
        assert_eq!(
            resolve_target(items, "proj", "my-roadmap/99"),
            "my-roadmap/99"
        );
    });
}
