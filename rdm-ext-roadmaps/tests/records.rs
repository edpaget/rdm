//! `roadmap.records` lists a project's roadmaps, each with its status
//! computed from its phases and its phases in phase order — the one read
//! search, the backlog report and the review queues make of every roadmap.
//! Strict, a roadmap whose phases do not read fails the listing with that
//! error; lenient, it is kept with no phases.

use rdm_core::model::Priority;
use rdm_ext_roadmaps::RoadmapsExtension;
use rdm_ext_roadmaps::model::PhaseStatus;
use rdm_extkit::items::{PlanItems, TopLevel};
use rdm_extkit::test_support::seed::{
    SeedPhase, SeedRoadmap, edit_phase, seed_phase, seed_roadmap, set_phase_status,
};
use rdm_host::{CallContext, ExtensionHost};
use rdm_kernel::store::{MemoryStore, Store};

/// The registry of the kinds core and the tasks and plans extensions
/// declare: the base [`host`] registers the roadmaps extension over.
fn kinds() -> &'static rdm_kernel::kind::KindRegistry {
    static KINDS: std::sync::LazyLock<rdm_kernel::kind::KindRegistry> =
        std::sync::LazyLock::new(|| {
            rdm_host::ExtensionHost::builder(rdm_core::vocabulary::base_registry())
                .extension(Box::new(rdm_ext_tasks::TasksExtension::new()))
                .extension(Box::new(rdm_ext_plans::PlansExtension::new()))
                .build()
                .into_kinds()
        });
    &KINDS
}

const PROJECT: &str = "demo";

/// The registry [`host`] assembles: what the seeds edit a phase through.
fn registered() -> &'static rdm_kernel::kind::KindRegistry {
    static KINDS: std::sync::LazyLock<rdm_kernel::kind::KindRegistry> =
        std::sync::LazyLock::new(|| host().into_kinds());
    &KINDS
}

fn host() -> ExtensionHost<'static> {
    let host = ExtensionHost::builder(kinds())
        .extension(Box::new(RoadmapsExtension::new()))
        .build();
    assert!(host.refusals().is_empty(), "{:?}", host.refusals());
    host
}

fn roadmap(store: &mut MemoryStore, slug: &str, priority: Option<Priority>) {
    seed_roadmap(
        store,
        SeedRoadmap {
            project: PROJECT,
            slug,
            title: &format!("Roadmap {slug}"),
            body: Some("About it.\n"),
            priority,
            tags: None,
        },
    )
    .unwrap();
}

fn phase(store: &mut MemoryStore, roadmap: &str, slug: &str, number: u32) {
    seed_phase(
        store,
        SeedPhase {
            project: PROJECT,
            roadmap,
            slug,
            title: slug,
            number: Some(number),
            body: Some("Do it.\n"),
            ..Default::default()
        },
    )
    .unwrap();
}

/// `empty` (no phases), `mixed` (phase 2 done, phase 10 blocked with a
/// reason, written out of number order) and `shipped` (every phase done).
fn seed() -> MemoryStore {
    let mut store = MemoryStore::new();
    rdm_core::ops::project::create_project(&mut store, PROJECT, "Demo").unwrap();
    roadmap(&mut store, "shipped", None);
    phase(&mut store, "shipped", "only", 1);
    set_phase_status(
        &mut store,
        registered(),
        PROJECT,
        "shipped",
        "phase-1-only",
        "done",
    )
    .unwrap();
    roadmap(&mut store, "mixed", Some(Priority::High));
    phase(&mut store, "mixed", "late", 10);
    phase(&mut store, "mixed", "early", 2);
    set_phase_status(
        &mut store,
        registered(),
        PROJECT,
        "mixed",
        "phase-2-early",
        "done",
    )
    .unwrap();
    edit_phase(
        &mut store,
        registered(),
        PROJECT,
        "mixed",
        "phase-10-late",
        &[
            ("status", Some(serde_json::json!("blocked"))),
            ("blocked_reason", Some(serde_json::json!("waiting"))),
        ],
        None,
    )
    .unwrap();
    roadmap(&mut store, "empty", None);
    store.commit().unwrap();
    store
}

#[test]
fn every_roadmap_is_listed_with_its_computed_status_and_its_phases_in_order() {
    let mut store = seed();
    let mut host = host();
    let mut calls = TopLevel::new(&mut host, &mut store, CallContext::new(None));
    let records = PlanItems::new(&mut calls).roadmaps(PROJECT, false).unwrap();

    let summary: Vec<(String, String, Option<Vec<String>>)> = records
        .iter()
        .map(|r| {
            (
                r.slug.clone(),
                r.status.clone(),
                r.phases
                    .as_ref()
                    .map(|phases| phases.iter().map(|p| p.stem.clone()).collect()),
            )
        })
        .collect();
    assert_eq!(
        summary,
        vec![
            ("empty".to_string(), "not-started".to_string(), Some(vec![])),
            (
                "mixed".to_string(),
                "in-progress".to_string(),
                Some(vec![
                    "phase-2-early".to_string(),
                    "phase-10-late".to_string()
                ])
            ),
            (
                "shipped".to_string(),
                "done".to_string(),
                Some(vec!["phase-1-only".to_string()])
            ),
        ]
    );

    let mixed = &records[1];
    assert_eq!(mixed.title, "Roadmap mixed");
    assert_eq!(mixed.priority, Some(Priority::High));
    assert_eq!(mixed.body, "About it.\n");
    let late = &mixed.phases.as_ref().unwrap()[1];
    assert_eq!(late.number, 10);
    assert_eq!(late.status, PhaseStatus::Blocked.to_string());
    assert_eq!(late.lifecycle, rdm_kernel::kind::Lifecycle::Blocked);
    assert_eq!(late.blocked_reason.as_deref(), Some("waiting"));
    assert_eq!(late.body, "Do it.\n");
}

#[test]
fn a_roadmap_whose_phases_do_not_read_fails_strictly_and_has_no_phases_leniently() {
    let mut store = seed();
    store
        .write(
            &rdm_ext_roadmaps::kind::phase_path(PROJECT, "mixed", "phase-3-broken"),
            "---\nphase: [unclosed\n---\n".to_string(),
        )
        .unwrap();
    store.commit().unwrap();
    let expected = rdm_ext_roadmaps::io::list_phases(&store, PROJECT, "mixed")
        .unwrap_err()
        .into_extension_error();

    let mut host = host();
    let mut calls = TopLevel::new(&mut host, &mut store, CallContext::new(None));
    let err = PlanItems::new(&mut calls)
        .roadmaps(PROJECT, false)
        .unwrap_err();
    assert_eq!(
        (err.code.as_str(), err.message.as_str(), err.class),
        (
            expected.code.as_str(),
            expected.message.as_str(),
            expected.class
        )
    );

    let records = PlanItems::new(&mut calls).roadmaps(PROJECT, true).unwrap();
    let phases: Vec<(&str, bool)> = records
        .iter()
        .map(|r| (r.slug.as_str(), r.phases.is_some()))
        .collect();
    assert_eq!(
        phases,
        vec![("empty", true), ("mixed", false), ("shipped", true)]
    );
}

#[test]
fn a_missing_project_fails_the_listing_as_the_listing_does() {
    let mut store = MemoryStore::new();
    let expected = rdm_ext_roadmaps::io::list_roadmaps(&store, "nope")
        .unwrap_err()
        .into_extension_error();
    let mut host = host();
    let mut calls = TopLevel::new(&mut host, &mut store, CallContext::new(None));
    let err = PlanItems::new(&mut calls)
        .roadmaps("nope", true)
        .unwrap_err();
    assert_eq!(
        (err.code.as_str(), err.message.as_str()),
        (expected.code.as_str(), expected.message.as_str())
    );
}
