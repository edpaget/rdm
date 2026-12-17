//! `task.show` lists the plans implementing a task as the host's
//! `plan.list` reports them: the plan here exists only in the
//! `test-support` stand-in, never in the store. A plan `plan.list` cannot
//! read fails `task.show` with that operation's error.

use rdm_core::item_ref::ItemRef;
use rdm_core::model::PlanStatus;
use rdm_core::store::{MemoryStore, Store};
use rdm_ext_tasks::TasksExtension;
use rdm_extkit::test_support::{PlanReviewStub, StubPlan, unreadable_record_error};
use rdm_host::{CallContext, ExtensionError, ExtensionHost, Ports};
use serde_json::{Value, json};

const PROJECT: &str = "demo";

/// A project with task `solo`, committed; no plan.
fn seed() -> MemoryStore {
    let mut store = MemoryStore::new();
    rdm_core::ops::project::create_project(&mut store, PROJECT, "Demo").unwrap();
    rdm_ext_tasks::ops::create_task(
        &mut store,
        rdm_ext_tasks::ops::CreateTask {
            project: PROJECT,
            slug: "solo",
            title: "Solo",
            priority: rdm_core::model::Priority::Medium,
            tags: None,
            body: None,
        },
    )
    .unwrap();
    store.commit().unwrap();
    store
}

fn task_show(host: &mut ExtensionHost<'static>) -> Result<Value, ExtensionError> {
    let mut store = seed();
    let context = CallContext::new(None);
    host.call(
        Ports::new(&mut store, &context),
        "task.show",
        json!({ "project": PROJECT, "slug": "solo", "no_body": true }),
    )
    .map(|outcome| outcome.output)
    .map_err(ExtensionError::from)
}

#[test]
fn task_show_lists_a_plan_only_the_host_knows() {
    let (stub, calls) = PlanReviewStub::new(
        vec![StubPlan {
            slug: "hosted-plan",
            title: "Hosted plan",
            status: PlanStatus::Draft,
            implements: ItemRef::Task {
                slug: "solo".to_string(),
            },
        }],
        Vec::new(),
    );
    let mut host = ExtensionHost::builder(rdm_core::builtin_kinds::builtin())
        .extension(Box::new(TasksExtension::new()))
        .extension(Box::new(stub))
        .build();
    let shown = task_show(&mut host).unwrap();
    assert_eq!(
        shown["plans"],
        json!([{ "slug": "hosted-plan", "title": "Hosted plan", "status": "draft" }])
    );
    assert_eq!(
        *calls.lock().unwrap(),
        [r#"plan.list {"implements":"task/solo","project":"demo"}"#]
    );
}

#[test]
fn a_plan_that_cannot_be_read_fails_task_show_with_the_plans_error() {
    let (mut stub, _) = PlanReviewStub::new(Vec::new(), Vec::new());
    stub.unreadable = vec!["plan/broken"];
    let mut host = ExtensionHost::builder(rdm_core::builtin_kinds::builtin())
        .extension(Box::new(TasksExtension::new()))
        .extension(Box::new(stub))
        .build();
    let err = task_show(&mut host).unwrap_err();
    assert_eq!(err.code, "plans.frontmatter-parse", "{err:?}");
    assert_eq!(err, unreadable_record_error("plan/broken"));
}

#[test]
fn without_plan_operations_task_show_lists_no_plans() {
    let mut host = ExtensionHost::builder(rdm_core::builtin_kinds::builtin())
        .extension(Box::new(TasksExtension::new()))
        .build();
    let shown = task_show(&mut host).unwrap();
    assert!(
        shown.get("plans").is_none_or(|plans| plans == &json!([])),
        "{shown}"
    );
}
