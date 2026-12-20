//! The `rdm worktree` item resolution: an item reference is validated and
//! canonicalized through the host's item operations (answered here by a
//! stand-in over an empty store) before any git mutation.

mod support;

use rdm_ext_worktrees::commands::{ResolveError, resolve_item, resolve_target};
use rdm_ext_worktrees::{Error, PlanItems, TopLevel, source};
use rdm_git::worktree::{ItemRef, WorktreeError};
use rdm_kernel::store::MemoryStore;
use support::{Items, Phase, Task, context, host, host_without_items, unreadable_error};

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
        tasks: vec![Task::new("fix-bug", "open")],
        empty_roadmaps: Vec::new(),
        unreadable: Vec::new(),
    }
}

/// [`plan_fixture`] plus phase 7 of `my-roadmap`, stored under the bare
/// stem `ship`, the way a new phase is.
fn bare_fixture() -> Items {
    let mut items = plan_fixture();
    items.phases.push(Phase {
        roadmap: "my-roadmap",
        number: 7,
        stem: "ship",
        status: "not-started",
        started_head: None,
    });
    items
}

/// Runs `f` over plan items read through a host answering for
/// [`plan_fixture`].
fn with_items<T>(f: impl FnOnce(&mut PlanItems<TopLevel<'_, 'static, MemoryStore>>) -> T) -> T {
    with_fixture(plan_fixture(), f)
}

/// Runs `f` over plan items read through a host answering for `fixture`.
fn with_fixture<T>(
    fixture: Items,
    f: impl FnOnce(&mut PlanItems<TopLevel<'_, 'static, MemoryStore>>) -> T,
) -> T {
    let (mut host, _) = host(fixture);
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
            Err(ResolveError::Worktree(WorktreeError::NotFound(_)))
        ));
    });
}

#[test]
fn resolve_item_unknown_phase_is_not_found() {
    with_items(|items| {
        // Numeric identifier with no matching phase.
        assert!(matches!(
            resolve_item(items, "proj", "my-roadmap/99"),
            Err(ResolveError::Worktree(WorktreeError::NotFound(_)))
        ));
        // A stem that names no phase.
        assert!(matches!(
            resolve_item(items, "proj", "my-roadmap/phase-9-nope"),
            Err(ResolveError::Worktree(WorktreeError::NotFound(_)))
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
            Err(ResolveError::Worktree(WorktreeError::NotFound(_)))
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

#[test]
fn resolve_target_resolves_a_legacy_stem_to_the_bare_phase() {
    with_fixture(bare_fixture(), |items| {
        // Whatever number the legacy spelling carries.
        for raw in ["my-roadmap/phase-7-ship", "my-roadmap/phase-1-ship"] {
            assert_eq!(
                resolve_target(items, "proj", raw),
                "my-roadmap/ship",
                "{raw}"
            );
        }
        // A legacy stem naming a legacy file is that file.
        assert_eq!(
            resolve_target(items, "proj", "my-roadmap/phase-2-do-thing"),
            "my-roadmap/phase-2-do-thing"
        );
        // A legacy stem naming no phase keeps its canonical spelling, not
        // the raw input.
        assert_eq!(
            resolve_target(items, "proj", " my-roadmap / phase-9-ghost "),
            "my-roadmap/phase-9-ghost"
        );
    });
}

#[test]
fn review_source_resolves_a_legacy_stem_and_keeps_one_naming_no_phase() {
    let phase = |stem: &str| rdm_core::item_ref::ItemRef::Phase {
        roadmap: "my-roadmap".to_string(),
        stem: stem.to_string(),
    };
    with_fixture(bare_fixture(), |items| {
        assert_eq!(
            source::resolve_target(items, "proj", "phase/my-roadmap/phase-7-ship").unwrap(),
            (phase("ship"), None)
        );
        assert_eq!(
            source::resolve_target(items, "proj", "phase/my-roadmap/phase-9-missing").unwrap(),
            (phase("phase-9-missing"), None)
        );
        // A number naming no phase is the lookup's own failure.
        let err = source::resolve_target(items, "proj", "phase/my-roadmap/99").unwrap_err();
        assert!(
            matches!(&err, Error::Lookup(lookup) if lookup.code == "roadmaps.phase-not-found"),
            "{err:?}"
        );
    });
}

#[test]
fn resolve_item_reports_an_unreadable_item_with_its_own_error() {
    let mut fixture = plan_fixture();
    fixture.unreadable = vec!["task/fix-bug", "phase/my-roadmap/phase-2-do-thing"];
    let (mut host, _) = host(fixture);
    let mut store = MemoryStore::new();
    let mut items = PlanItems::new(TopLevel::new(&mut host, &mut store, context()));
    for (raw, label) in [
        ("task/fix-bug", "task/fix-bug"),
        ("my-roadmap/2", "phase/my-roadmap/phase-2-do-thing"),
        (
            "my-roadmap/phase-2-do-thing",
            "phase/my-roadmap/phase-2-do-thing",
        ),
    ] {
        let err = resolve_item(&mut items, "proj", raw).unwrap_err();
        assert!(
            matches!(&err, ResolveError::Lookup(lookup) if *lookup == unreadable_error(label)),
            "{raw}: {err:?}"
        );
        assert_eq!(err.to_string(), format!("failed to parse {label}.md"));
    }
}

#[test]
fn resolve_item_without_the_item_operations_reports_them_missing_not_the_item() {
    let mut host = host_without_items();
    let mut store = MemoryStore::new();
    let mut items = PlanItems::new(TopLevel::new(&mut host, &mut store, context()));
    for (raw, op) in [
        ("task/fix-bug", "task.get"),
        ("my-roadmap/2", "phase.get"),
        ("my-roadmap", "roadmap.get"),
    ] {
        let err = resolve_item(&mut items, "proj", raw).unwrap_err();
        let ResolveError::Lookup(lookup) = &err else {
            panic!("{raw}: {err:?}");
        };
        assert_eq!(lookup.code, "host.unknown-operation", "{raw}");
        assert!(err.to_string().contains(&format!("`{op}`")), "{raw}: {err}");
        assert!(!err.to_string().contains("not found"), "{raw}: {err}");
    }
}
