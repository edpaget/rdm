//! A plan reads the item it implements only through the host's item
//! operations — a task through `task.get`, a phase through `phase.get`:
//! each item here exists only in the `test-support` stand-in, never in the
//! store.

use rdm_core::item_ref::ItemRef;
use rdm_core::model::ReviewTarget;
use rdm_core::store::MemoryStore;
use rdm_ext_plans::ops::{CreatePlan, create_plan};
use rdm_extkit::items::Hosted;
use rdm_extkit::test_support::{Items, ItemsStub, Phase, Task};
use rdm_host::{CallContext, ExtensionHost};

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
    let mut host = ExtensionHost::builder(rdm_core::builtin_kinds::builtin())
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
    let mut host = ExtensionHost::builder(rdm_core::builtin_kinds::builtin()).build();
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
    let mut host = ExtensionHost::builder(rdm_core::builtin_kinds::builtin())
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
