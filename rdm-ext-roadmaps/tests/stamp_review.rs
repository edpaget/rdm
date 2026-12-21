//! `phase.stamp-review` sets a phase to `needs-review` with the review
//! stamp `rdm review restamp` records: the source HEAD and, when given,
//! its branch.

use rdm_ext_roadmaps::RoadmapsExtension;
use rdm_ext_roadmaps::model::PhaseStatus;
use rdm_extkit::items::{PlanItems, TopLevel};
use rdm_extkit::test_support::seed::{
    SeedPhase, SeedRoadmap, seed_phase, seed_roadmap, set_phase_status,
};
use rdm_host::{CallContext, ExtensionHost};
use rdm_kernel::store::{MemoryStore, Store};

const PROJECT: &str = "demo";

/// The registry the roadmaps extension's host assembles: what the seeds
/// edit a phase through.
fn kinds() -> &'static rdm_kernel::kind::KindRegistry {
    static KINDS: std::sync::LazyLock<rdm_kernel::kind::KindRegistry> =
        std::sync::LazyLock::new(|| host().into_kinds());
    &KINDS
}

fn host() -> ExtensionHost<'static> {
    let host = ExtensionHost::builder(rdm_core::vocabulary::base_registry())
        .extension(Box::new(RoadmapsExtension::new()))
        .build();
    assert!(host.refusals().is_empty(), "{:?}", host.refusals());
    host
}

/// Roadmap `rm` with phase 1, `done` — so the stamp also clears its
/// completion.
fn seed() -> MemoryStore {
    let mut store = MemoryStore::new();
    rdm_core::ops::project::create_project(&mut store, PROJECT, "Demo").unwrap();
    seed_roadmap(
        &mut store,
        SeedRoadmap {
            project: PROJECT,
            slug: "rm",
            title: "Roadmap",
            body: None,
            priority: None,
            tags: None,
        },
    )
    .unwrap();
    seed_phase(
        &mut store,
        SeedPhase {
            project: PROJECT,
            roadmap: "rm",
            slug: "one",
            title: "One",
            number: Some(1),
            ..Default::default()
        },
    )
    .unwrap();
    set_phase_status(&mut store, kinds(), PROJECT, "rm", "phase-1-one", "done").unwrap();
    store.commit().unwrap();
    store
}

#[test]
fn a_stamp_sets_needs_review_with_the_head_and_branch() {
    let mut store = seed();
    let mut host = host();
    let mut calls = TopLevel::new(&mut host, &mut store, CallContext::new(None));
    PlanItems::new(&mut calls)
        .stamp_phase_review(PROJECT, "rm", "phase-1-one", "abc123", Some("feature"))
        .unwrap();
    drop(calls);

    let phase = rdm_ext_roadmaps::io::load_phase(&store, PROJECT, "rm", "phase-1-one").unwrap();
    let fm = &phase.frontmatter;
    assert_eq!(fm.status, PhaseStatus::NeedsReview);
    assert_eq!(fm.review_sha.as_deref(), Some("abc123"));
    assert_eq!(fm.review_branch.as_deref(), Some("feature"));
    assert_eq!(fm.completed, None);
}

#[test]
fn a_stamp_without_a_branch_records_none() {
    let mut store = seed();
    let mut host = host();
    let mut calls = TopLevel::new(&mut host, &mut store, CallContext::new(None));
    PlanItems::new(&mut calls)
        .stamp_phase_review(PROJECT, "rm", "phase-1-one", "abc123", None)
        .unwrap();
    drop(calls);

    let phase = rdm_ext_roadmaps::io::load_phase(&store, PROJECT, "rm", "phase-1-one").unwrap();
    assert_eq!(phase.frontmatter.review_sha.as_deref(), Some("abc123"));
    assert_eq!(phase.frontmatter.review_branch, None);
}

#[test]
fn a_missing_phase_is_the_extensions_phase_not_found() {
    let mut store = seed();
    let mut host = host();
    let mut calls = TopLevel::new(&mut host, &mut store, CallContext::new(None));
    let err = PlanItems::new(&mut calls)
        .stamp_phase_review(PROJECT, "rm", "phase-9-gone", "abc123", None)
        .unwrap_err();
    assert_eq!(err.code, "roadmaps.phase-not-found");
}
