//! `tag list` over the real kinds, read through the registry the
//! extensions that declare them assemble.

use std::sync::LazyLock;

use rdm_ext_search::tag::*;
use rdm_host::ExtensionHost;
use rdm_kernel::kind::KindRegistry;

/// The registry of the kinds the tasks, roadmaps, plans and reviews
/// extensions declare, over the host builder's base: the registry `rdm`
/// reads them through.
fn kinds() -> &'static KindRegistry {
    static KINDS: LazyLock<KindRegistry> = LazyLock::new(|| {
        ExtensionHost::builder(rdm_core::vocabulary::base_registry())
            .extension(Box::new(rdm_ext_tasks::TasksExtension::new()))
            .extension(Box::new(rdm_ext_roadmaps::RoadmapsExtension::new()))
            .extension(Box::new(rdm_ext_plans::PlansExtension::new()))
            .extension(Box::new(rdm_ext_reviews::ReviewsExtension::new()))
            .build()
            .into_kinds()
    });
    &KINDS
}

use rdm_core::error::Error;
use rdm_core::model::Priority;
use rdm_extkit::test_support::seed::{SeedTask, seed_task, set_task_status};
use rdm_kernel::store::MemoryStore;

fn setup_store() -> MemoryStore {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "acme", "Acme Corp").unwrap();
    store
}

fn task(store: &mut MemoryStore, slug: &str, tags: Option<Vec<String>>) {
    seed_task(
        store,
        SeedTask {
            project: "acme",
            slug,
            title: slug,
            priority: Priority::Medium,
            tags,
            body: None,
            close_reason: None,
        },
    )
    .unwrap();
}

fn roadmap(store: &mut MemoryStore, slug: &str, tags: Option<Vec<String>>) {
    rdm_extkit::test_support::seed::seed_roadmap(
        store,
        rdm_extkit::test_support::seed::SeedRoadmap {
            project: "acme",
            slug,
            title: slug,
            tags,
            ..Default::default()
        },
    )
    .unwrap();
}

fn tags(v: &[&str]) -> Option<Vec<String>> {
    Some(v.iter().map(|s| (*s).to_string()).collect())
}

#[test]
fn counts_tags_across_roadmaps_and_tasks() {
    let mut store = setup_store();
    roadmap(&mut store, "alpha", tags(&["cli"]));
    task(&mut store, "t1", tags(&["cli", "bug"]));
    task(&mut store, "t2", tags(&["cli"]));

    let out = tag_list(kinds(), &store, "acme").unwrap();
    assert_eq!(
        out,
        vec![
            TagCount {
                tag: "cli".to_string(),
                count: 3,
                roadmaps: 1,
                tasks: 2,
            },
            TagCount {
                tag: "bug".to_string(),
                count: 1,
                roadmaps: 0,
                tasks: 1,
            },
        ]
    );
}

#[test]
fn untagged_items_contribute_nothing() {
    let mut store = setup_store();
    roadmap(&mut store, "alpha", None);
    task(&mut store, "t1", None);
    assert!(tag_list(kinds(), &store, "acme").unwrap().is_empty());
}

#[test]
fn duplicate_tag_within_one_item_counts_once() {
    let mut store = setup_store();
    task(&mut store, "t1", tags(&["cli", "cli"]));
    let out = tag_list(kinds(), &store, "acme").unwrap();
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].count, 1);
    assert_eq!(out[0].tasks, 1);
}

#[test]
fn empty_project_returns_empty_vec() {
    let store = setup_store();
    assert!(tag_list(kinds(), &store, "acme").unwrap().is_empty());
}

#[test]
fn unknown_project_is_project_not_found() {
    let store = MemoryStore::new();
    let err = tag_list(kinds(), &store, "nope").unwrap_err();
    assert!(matches!(err, Error::ProjectNotFound(_)));
}

#[test]
fn ordering_is_count_desc_then_tag_asc() {
    let mut store = setup_store();
    // zeta: 2, alpha: 2, solo: 1 — the 2s must come first, tie-broken
    // alphabetically (alpha before zeta).
    task(&mut store, "t1", tags(&["zeta", "alpha"]));
    task(&mut store, "t2", tags(&["zeta", "alpha", "solo"]));

    let out = tag_list(kinds(), &store, "acme").unwrap();
    let order: Vec<(&str, usize)> = out.iter().map(|t| (t.tag.as_str(), t.count)).collect();
    assert_eq!(order, vec![("alpha", 2), ("zeta", 2), ("solo", 1)]);
}

#[test]
fn terminal_tasks_are_still_counted() {
    let mut store = setup_store();
    task(&mut store, "t1", tags(&["legacy"]));
    set_task_status(&mut store, kinds(), "acme", "t1", "done").unwrap();

    let out = tag_list(kinds(), &store, "acme").unwrap();
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].tag, "legacy");
    assert_eq!(out[0].count, 1);
}

#[test]
fn tags_are_compared_verbatim_without_case_folding() {
    let mut store = setup_store();
    task(&mut store, "t1", tags(&["CLI"]));
    task(&mut store, "t2", tags(&["cli"]));

    let out = tag_list(kinds(), &store, "acme").unwrap();
    let names: Vec<&str> = out.iter().map(|t| t.tag.as_str()).collect();
    assert_eq!(names, vec!["CLI", "cli"]);
    assert!(out.iter().all(|t| t.count == 1));
}
