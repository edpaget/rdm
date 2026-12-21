//! `phase.show` lists the plans implementing a phase as the host's
//! `plan.list` reports them: the plan here exists only in the
//! `test-support` stand-in, never in the store. A plan `plan.list` cannot
//! read fails `phase.show` with that operation's error.

use rdm_core::item_ref::ItemRef;
use rdm_ext_roadmaps::RoadmapsExtension;
use rdm_extkit::test_support::seed::{SeedPhase, SeedRoadmap, seed_phase, seed_roadmap};
use rdm_extkit::test_support::{PlanReviewStub, StubPlan, unreadable_record_error};
use rdm_host::{CallContext, ExtensionError, ExtensionHost, Ports};
use rdm_kernel::store::{MemoryStore, Store};
use serde_json::{Value, json};

/// The registry of the kinds core and the tasks and plans extensions
/// declare: what these tests read task and plan files through.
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

/// A project with roadmap `rm` and its phase 1, committed; no plan.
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

fn phase_show(host: &mut ExtensionHost<'static>) -> Result<Value, ExtensionError> {
    let mut store = seed();
    let context = CallContext::new(None);
    host.call(
        Ports::new(&mut store, &context),
        "phase.show",
        json!({ "project": PROJECT, "roadmap": "rm", "stem": "1", "no_body": true }),
    )
    .map(|outcome| outcome.output)
    .map_err(ExtensionError::from)
}

#[test]
fn phase_show_lists_a_plan_only_the_host_knows() {
    let (stub, calls) = PlanReviewStub::new(
        vec![StubPlan {
            slug: "hosted-plan",
            title: "Hosted plan",
            status: "approved",
            implements: ItemRef::Phase {
                roadmap: "rm".to_string(),
                stem: "phase-1-one".to_string(),
            },
        }],
        Vec::new(),
    );
    let mut host = ExtensionHost::builder(kinds())
        .extension(Box::new(RoadmapsExtension::new()))
        .extension(Box::new(stub))
        .build();
    let shown = phase_show(&mut host).unwrap();
    assert_eq!(
        shown["plans"],
        json!([{ "slug": "hosted-plan", "title": "Hosted plan", "status": "approved" }])
    );
    assert_eq!(
        *calls.lock().unwrap(),
        [r#"plan.list {"implements":"phase/rm/phase-1-one","project":"demo"}"#]
    );
}

#[test]
fn a_plan_that_cannot_be_read_fails_phase_show_with_the_plans_error() {
    let (mut stub, _) = PlanReviewStub::new(Vec::new(), Vec::new());
    stub.unreadable = vec!["plan/broken"];
    let mut host = ExtensionHost::builder(kinds())
        .extension(Box::new(RoadmapsExtension::new()))
        .extension(Box::new(stub))
        .build();
    let err = phase_show(&mut host).unwrap_err();
    assert_eq!(err.code, "plans.frontmatter-parse", "{err:?}");
    assert_eq!(err, unreadable_record_error("plan/broken"));
}

#[test]
fn without_plan_operations_phase_show_lists_no_plans() {
    let mut host = ExtensionHost::builder(kinds())
        .extension(Box::new(RoadmapsExtension::new()))
        .build();
    let shown = phase_show(&mut host).unwrap();
    assert!(
        shown.get("plans").is_none_or(|plans| plans == &json!([])),
        "{shown}"
    );
}
