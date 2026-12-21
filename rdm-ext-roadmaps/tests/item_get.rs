//! `roadmap.get` and `phase.get` read one document and nothing else: a
//! sibling phase or a plan whose file does not parse — which fails
//! `roadmap.show` and `phase.show`, as they read those too — cannot fail
//! them. A missing item is the extension's own `not-found`; an item whose
//! own file does not parse is that parse error.

use rdm_ext_roadmaps::RoadmapsExtension;
use rdm_extkit::test_support::seed::{SeedPhase, SeedRoadmap, seed_phase, seed_roadmap};
use rdm_host::{CallContext, ErrorClass, ExtensionError, ExtensionHost, Ports};
use rdm_kernel::store::{MemoryStore, Store};
use serde_json::{Value, json};

const PROJECT: &str = "demo";
const ROADMAP: &str = "rm";

/// Frontmatter that does not parse as any document.
const UNPARSEABLE: &str = "---\nphase: [unclosed\n---\n";

/// The roadmaps extension, and the plans extension whose `plan.list`
/// `phase.show` reads.
fn host() -> ExtensionHost<'static> {
    let host = ExtensionHost::builder(rdm_core::vocabulary::base_registry())
        .extension(Box::new(RoadmapsExtension::new()))
        .extension(Box::new(rdm_ext_plans::PlansExtension::new()))
        .build();
    assert!(host.refusals().is_empty(), "{:?}", host.refusals());
    host
}

/// A project with roadmap `rm` and its phase 1 (`phase-1-one`), committed.
fn seed() -> MemoryStore {
    let mut store = MemoryStore::new();
    rdm_core::ops::project::create_project(&mut store, PROJECT, "Demo").unwrap();
    seed_roadmap(
        &mut store,
        SeedRoadmap {
            project: PROJECT,
            slug: ROADMAP,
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
            roadmap: ROADMAP,
            slug: "one",
            title: "One",
            number: Some(1),
            body: None,
            tags: None,
            difficulty: None,
            model: None,
        },
    )
    .unwrap();
    store.commit().unwrap();
    store
}

/// Commits an unparseable plan, which names no item.
fn break_a_plan(store: &mut MemoryStore) {
    store
        .write(
            &rdm_ext_plans::kind::plan_path(PROJECT, "broken"),
            UNPARSEABLE.to_string(),
        )
        .unwrap();
    store.commit().unwrap();
}

/// Commits an unparseable phase 2 of `rm`, `phase-2-broken`.
fn break_a_sibling_phase(store: &mut MemoryStore) {
    store
        .write(
            &rdm_ext_roadmaps::kind::phase_path(PROJECT, ROADMAP, "phase-2-broken"),
            UNPARSEABLE.to_string(),
        )
        .unwrap();
    store.commit().unwrap();
}

fn call(store: &mut MemoryStore, op: &str, input: Value) -> Result<Value, ExtensionError> {
    let context = CallContext::new(None);
    host()
        .call(Ports::new(store, &context), op, input)
        .map(|outcome| outcome.output)
        .map_err(ExtensionError::from)
}

fn phase(store: &mut MemoryStore, op: &str, stem: &str) -> Result<Value, ExtensionError> {
    call(
        store,
        op,
        json!({ "project": PROJECT, "roadmap": ROADMAP, "stem": stem }),
    )
}

fn roadmap(store: &mut MemoryStore, op: &str, slug: &str) -> Result<Value, ExtensionError> {
    call(store, op, json!({ "project": PROJECT, "slug": slug }))
}

#[test]
fn phase_get_reads_the_phase_alone_beside_a_plan_that_does_not_parse() {
    let mut store = seed();
    break_a_plan(&mut store);
    assert!(
        phase(&mut store, "phase.show", "phase-1-one").is_err(),
        "phase.show reads the plans implementing the phase"
    );
    for id in ["phase-1-one", "1"] {
        let got = phase(&mut store, "phase.get", id).unwrap();
        assert_eq!(got["kind"], "phase", "{got}");
        assert_eq!(got["stem"], "phase-1-one", "{got}");
        assert_eq!(got["roadmap"], ROADMAP, "{got}");
        assert_eq!(got["status"], "not-started", "{got}");
        assert!(got.get("plans").is_none(), "{got}");
        assert!(got.get("next_phase").is_none(), "{got}");
    }
}

#[test]
fn phase_get_by_stem_reads_the_phase_alone_beside_a_sibling_that_does_not_parse() {
    let mut store = seed();
    break_a_sibling_phase(&mut store);
    assert!(
        phase(&mut store, "phase.show", "phase-1-one").is_err(),
        "phase.show reads the phase's neighbours"
    );
    let got = phase(&mut store, "phase.get", "phase-1-one").unwrap();
    assert_eq!(got["stem"], "phase-1-one", "{got}");
    // A number is resolved against every phase of the roadmap, so the
    // sibling's parse error is the answer, not a missing phase.
    let err = phase(&mut store, "phase.get", "1").unwrap_err();
    assert_ne!(err.class, ErrorClass::NotFound, "{err:?}");
    assert!(err.message.contains("phase-2-broken.md"), "{err:?}");
}

#[test]
fn roadmap_get_reads_the_roadmap_alone_beside_a_phase_that_does_not_parse() {
    let mut store = seed();
    break_a_sibling_phase(&mut store);
    assert!(
        roadmap(&mut store, "roadmap.show", ROADMAP).is_err(),
        "roadmap.show reads the roadmap's phases"
    );
    let got = roadmap(&mut store, "roadmap.get", ROADMAP).unwrap();
    assert_eq!(got["kind"], "roadmap", "{got}");
    assert_eq!(got["slug"], ROADMAP, "{got}");
    assert_eq!(got["title"], "Roadmap", "{got}");
    for read_from_phases in ["phases", "total_phases", "done_phases", "progress"] {
        assert!(got.get(read_from_phases).is_none(), "{got}");
    }
}

#[test]
fn a_missing_item_is_not_found_and_an_unparseable_one_is_its_parse_error() {
    let mut store = seed();
    for (err, code) in [
        (
            phase(&mut store, "phase.get", "phase-9-gone").unwrap_err(),
            "roadmaps.phase-not-found",
        ),
        (
            phase(&mut store, "phase.get", "9").unwrap_err(),
            "roadmaps.phase-not-found",
        ),
        (
            roadmap(&mut store, "roadmap.get", "gone").unwrap_err(),
            "roadmaps.roadmap-not-found",
        ),
    ] {
        assert_eq!(err.code, code, "{err:?}");
        assert_eq!(err.class, ErrorClass::NotFound, "{err:?}");
    }

    break_a_sibling_phase(&mut store);
    let err = phase(&mut store, "phase.get", "phase-2-broken").unwrap_err();
    assert_ne!(err.class, ErrorClass::NotFound, "{err:?}");
    assert!(err.message.contains("phase-2-broken.md"), "{err:?}");
}
