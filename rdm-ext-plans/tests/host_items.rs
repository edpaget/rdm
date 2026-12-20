//! A plan reads the item it implements only through the host's item
//! operations — a task through `task.get`, a phase through `phase.get`:
//! each item here exists only in the `test-support` stand-in, never in the
//! store.

use rdm_core::item_ref::ItemRef;
use rdm_core::model::ReviewTarget;
use rdm_ext_plans::ops::{CreatePlan, create_plan};
use rdm_extkit::items::Hosted;
use rdm_extkit::test_support::{Items, ItemsStub, Phase, Task};
use rdm_host::{CallContext, ExtensionHost};
use rdm_kernel::store::MemoryStore;

/// The registry of the kinds core and the extensions that own them
/// declare: what these tests read plan-repo files through.
fn kinds() -> &'static rdm_kernel::kind::KindRegistry {
    static KINDS: std::sync::LazyLock<rdm_kernel::kind::KindRegistry> =
        std::sync::LazyLock::new(|| {
            rdm_host::ExtensionHost::builder(rdm_core::vocabulary::base_registry())
                .extension(Box::new(rdm_ext_tasks::TasksExtension::new()))
                .extension(Box::new(rdm_ext_roadmaps::RoadmapsExtension::new()))
                .extension(Box::new(rdm_ext_plans::PlansExtension::new()))
                .build()
                .into_kinds()
        });
    &KINDS
}

fn plan_for(slug: &str) -> CreatePlan<'static> {
    CreatePlan {
        project: "demo",
        slug: "the-plan",
        title: "The plan",
        implements: ReviewTarget::Item(ItemRef::Task {
            slug: slug.to_string(),
        }),
        supersedes: None,
        body: None,
    }
}

#[test]
fn a_plan_implements_a_task_only_the_host_knows() {
    let (stub, calls) = ItemsStub::new(Items::tasks(vec![Task::new("hosted", "open")]));
    let mut host = ExtensionHost::builder(kinds())
        .extension(Box::new(stub))
        .build();
    let mut store = MemoryStore::new();
    rdm_core::ops::project::create_project(&mut store, "demo", "Demo").unwrap();
    let mut hosted = Hosted::new(&mut store, &mut host, CallContext::new(None));
    let err = create_plan(&mut hosted, plan_for("gone")).unwrap_err();
    assert_eq!(
        err.to_string(),
        rdm_ext_plans::Error::PlanImplementsMissing("task/gone".to_string()).to_string()
    );
    let doc = create_plan(&mut hosted, plan_for("hosted")).unwrap();
    assert_eq!(doc.frontmatter.implements.label(), "task/hosted");
    assert_eq!(
        *calls.lock().unwrap(),
        [
            r#"task.get {"project":"demo","slug":"gone"}"#,
            r#"task.get {"project":"demo","slug":"hosted"}"#
        ]
    );
}

#[test]
fn a_plan_implementing_a_task_fails_in_a_host_without_task_operations() {
    let mut host = ExtensionHost::builder(kinds()).build();
    let mut store = MemoryStore::new();
    rdm_core::ops::project::create_project(&mut store, "demo", "Demo").unwrap();
    let mut hosted = Hosted::new(&mut store, &mut host, CallContext::new(None));
    let err = create_plan(&mut hosted, plan_for("hosted")).unwrap_err();
    assert!(matches!(err, rdm_ext_plans::Error::Host(_)), "{err:?}");
    assert_eq!(err.class(), rdm_host::ErrorClass::NotFound);
    let message = err.to_string();
    let reported = err.into_extension_error();
    assert_eq!(reported.code, "host.unknown-operation");
    assert_eq!(reported.class, rdm_host::ErrorClass::NotFound);
    assert_eq!(reported.message, message);
    assert!(reported.message.contains("`task.get`"), "{reported:?}");
}

fn plan_for_phase(stem: &str) -> CreatePlan<'static> {
    CreatePlan {
        implements: ReviewTarget::Item(ItemRef::Phase {
            roadmap: "hosted".to_string(),
            stem: stem.to_string(),
        }),
        ..plan_for("unused")
    }
}

#[test]
fn a_plan_implements_a_phase_only_the_host_knows() {
    let (stub, calls) = ItemsStub::new(Items {
        phases: vec![Phase {
            roadmap: "hosted",
            number: 1,
            stem: "phase-1-hosted",
            status: "not-started",
            started_head: None,
        }],
        ..Items::default()
    });
    let mut host = ExtensionHost::builder(kinds())
        .extension(Box::new(stub))
        .build();
    let mut store = MemoryStore::new();
    rdm_core::ops::project::create_project(&mut store, "demo", "Demo").unwrap();
    let mut hosted = Hosted::new(&mut store, &mut host, CallContext::new(None));
    let err = create_plan(&mut hosted, plan_for_phase("phase-9-gone")).unwrap_err();
    assert_eq!(
        err.to_string(),
        rdm_ext_plans::Error::PlanImplementsMissing("phase/hosted/phase-9-gone".to_string())
            .to_string()
    );
    let doc = create_plan(&mut hosted, plan_for_phase("phase-1-hosted")).unwrap();
    assert_eq!(
        doc.frontmatter.implements.label(),
        "phase/hosted/phase-1-hosted"
    );
    assert_eq!(
        *calls.lock().unwrap(),
        [
            r#"phase.get {"project":"demo","roadmap":"hosted","stem":"phase-9-gone"}"#,
            r#"phase.get {"project":"demo","roadmap":"hosted","stem":"phase-1-hosted"}"#
        ]
    );
}

/// A committed project holding plan `the-plan`, implementing `task/x`.
fn store_with_a_plan() -> MemoryStore {
    let mut store = MemoryStore::new();
    rdm_core::ops::project::create_project(&mut store, "demo", "Demo").unwrap();
    let day = chrono::NaiveDate::from_ymd_opt(2026, 9, 13).unwrap();
    rdm_ext_plans::io::write_plan(
        &mut store,
        "demo",
        "the-plan",
        &rdm_core::document::Document {
            frontmatter: rdm_ext_plans::model::Plan {
                project: "demo".to_string(),
                plan: "the-plan".to_string(),
                title: "The plan".to_string(),
                implements: ItemRef::Task {
                    slug: "x".to_string(),
                },
                supersedes: None,
                status: rdm_ext_plans::model::PlanStatus::Draft,
                created: day,
                updated: day,
            },
            body: String::new(),
            unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
        },
    )
    .unwrap();
    rdm_kernel::store::Store::commit(&mut store).unwrap();
    store
}

#[test]
fn plan_show_lists_reviews_only_the_host_knows() {
    use rdm_extkit::test_support::{PlanReviewStub, StubReview};
    let change = |id: &'static str, plan: &str| StubReview {
        implements: Some(ItemRef::Plan {
            slug: plan.to_string(),
        }),
        ..StubReview::new(
            id,
            ReviewTarget::Change {
                head: "c".repeat(40),
                base: None,
            },
        )
    };
    let (stub, calls) = PlanReviewStub::new(
        Vec::new(),
        vec![
            StubReview::new(
                "2026-09-13-1000-onpl",
                ReviewTarget::Item(ItemRef::Plan {
                    slug: "the-plan".to_string(),
                }),
            ),
            change("2026-09-13-1100-chng", "the-plan"),
            change("2026-09-13-1200-othr", "another-plan"),
        ],
    );
    let mut host = ExtensionHost::builder(kinds())
        .extension(Box::new(stub))
        .build();
    let mut store = store_with_a_plan();
    let mut hosted = Hosted::new(&mut store, &mut host, CallContext::new(None));
    let view = rdm_ext_plans::ops::plan_view(&mut hosted, "demo", "the-plan", None, false).unwrap();
    let view = serde_json::to_value(view).unwrap();
    let ids = |list: &serde_json::Value| -> Vec<String> {
        list.as_array()
            .unwrap()
            .iter()
            .map(|review| review["id"].as_str().unwrap().to_string())
            .collect()
    };
    assert_eq!(ids(&view["reviews"]), ["2026-09-13-1000-onpl"]);
    assert_eq!(ids(&view["change_reviews"]), ["2026-09-13-1100-chng"]);
    assert_eq!(view["change_reviews"][0]["head"], "c".repeat(40));
    assert_eq!(
        *calls.lock().unwrap(),
        [r#"review.records {"no_body":true,"project":"demo"}"#]
    );
}

#[test]
fn without_review_operations_plan_show_lists_no_reviews() {
    let mut host = ExtensionHost::builder(kinds()).build();
    let mut store = store_with_a_plan();
    let mut hosted = Hosted::new(&mut store, &mut host, CallContext::new(None));
    let view = rdm_ext_plans::ops::plan_view(&mut hosted, "demo", "the-plan", None, false).unwrap();
    assert!(view.reviews.is_empty(), "{view:?}");
    assert!(view.change_reviews.is_empty(), "{view:?}");
}

#[test]
fn a_review_that_cannot_be_read_fails_plan_show_with_the_reviews_error() {
    use rdm_extkit::test_support::{PlanReviewStub, unreadable_record_error};
    let (mut stub, _) = PlanReviewStub::new(Vec::new(), Vec::new());
    stub.unreadable = vec!["review/2026-09-13-1000-brkn"];
    let mut host = ExtensionHost::builder(kinds())
        .extension(Box::new(stub))
        .build();
    let mut store = store_with_a_plan();
    let mut hosted = Hosted::new(&mut store, &mut host, CallContext::new(None));
    let err =
        rdm_ext_plans::ops::plan_view(&mut hosted, "demo", "the-plan", None, false).unwrap_err();
    // What `plan.show` reports.
    let reported = err.into_extension_error();
    assert_eq!(reported.code, "reviews.frontmatter-parse", "{reported:?}");
    assert_eq!(
        reported,
        unreadable_record_error("review/2026-09-13-1000-brkn")
    );
}
