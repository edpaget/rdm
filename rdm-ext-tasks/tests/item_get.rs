//! `task.get` reads the task and nothing else: a plan whose file does not
//! parse — which fails `task.show`, as it reads the plans implementing the
//! task — cannot fail it. A missing task is the extension's own
//! `not-found`; a task whose own file does not parse is that parse error.

use rdm_ext_tasks::TasksExtension;
use rdm_host::{CallContext, ErrorClass, ExtensionError, ExtensionHost, Ports};
use rdm_kernel::store::{MemoryStore, Store};
use serde_json::{Value, json};

const PROJECT: &str = "demo";

/// Frontmatter that does not parse as any document.
const UNPARSEABLE: &str = "---\nstatus: [unclosed\n---\n";

/// A project with task `solo`, and an unparseable plan naming no item,
/// committed.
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
    store
        .write(
            &rdm_ext_plans::kind::plan_path(PROJECT, "broken"),
            UNPARSEABLE.to_string(),
        )
        .unwrap();
    store.commit().unwrap();
    store
}

fn task(store: &mut MemoryStore, op: &str, slug: &str) -> Result<Value, ExtensionError> {
    // With the plans extension, whose `plan.list` `task.show` reads.
    let mut host = ExtensionHost::builder(rdm_core::vocabulary::base_registry())
        .extension(Box::new(TasksExtension::new()))
        .extension(Box::new(rdm_ext_plans::PlansExtension::new()))
        .build();
    assert!(host.refusals().is_empty(), "{:?}", host.refusals());
    let context = CallContext::new(None);
    host.call(
        Ports::new(store, &context),
        op,
        json!({ "project": PROJECT, "slug": slug }),
    )
    .map(|outcome| outcome.output)
    .map_err(ExtensionError::from)
}

#[test]
fn task_get_reads_the_task_alone_beside_a_plan_that_does_not_parse() {
    let mut store = seed();
    assert!(
        task(&mut store, "task.show", "solo").is_err(),
        "task.show reads the plans implementing the task"
    );
    let got = task(&mut store, "task.get", "solo").unwrap();
    assert_eq!(got["kind"], "task", "{got}");
    assert_eq!(got["slug"], "solo", "{got}");
    assert_eq!(got["status"], "open", "{got}");
    assert!(got.get("plans").is_none(), "{got}");
}

#[test]
fn a_missing_task_is_not_found_and_an_unparseable_one_is_its_parse_error() {
    let mut store = seed();
    let err = task(&mut store, "task.get", "gone").unwrap_err();
    assert_eq!(err.code, "tasks.task-not-found", "{err:?}");
    assert_eq!(err.class, ErrorClass::NotFound, "{err:?}");

    store
        .write(
            &rdm_ext_tasks::kind::task_path(PROJECT, "broken"),
            UNPARSEABLE.to_string(),
        )
        .unwrap();
    store.commit().unwrap();
    let err = task(&mut store, "task.get", "broken").unwrap_err();
    assert_ne!(err.class, ErrorClass::NotFound, "{err:?}");
    assert!(err.message.contains("broken.md"), "{err:?}");
}

#[test]
fn task_get_carries_the_review_stamp_when_one_is_set() {
    let mut store = seed();
    let got = task(&mut store, "task.get", "solo").unwrap();
    assert!(got.get("review_sha").is_none(), "{got}");
    assert!(got.get("review_branch").is_none(), "{got}");

    let mut doc = rdm_ext_tasks::io::load_task(&store, PROJECT, "solo").unwrap();
    doc.frontmatter.review_sha = Some("a".repeat(40));
    doc.frontmatter.review_branch = Some("task/solo".to_string());
    rdm_ext_tasks::io::write_task(&mut store, PROJECT, "solo", &doc).unwrap();
    store.commit().unwrap();
    let got = task(&mut store, "task.get", "solo").unwrap();
    assert_eq!(got["review_sha"], "a".repeat(40), "{got}");
    assert_eq!(got["review_branch"], "task/solo", "{got}");
}
