//! `tree.show` takes its task leaves from the host's `task.list`: the
//! tasks here exist only in the `test-support` stand-in, never in the
//! store. A host that offers no task operations shows a tree with no tasks.

use rdm_ext_roadmaps::RoadmapsExtension;
use rdm_extkit::test_support::{Items, ItemsStub, Task};
use rdm_host::{CallContext, ExtensionHost, Ports};
use rdm_kernel::store::MemoryStore;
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

fn store() -> MemoryStore {
    let mut store = MemoryStore::new();
    rdm_core::ops::project::create_project(&mut store, "demo", "Demo").unwrap();
    store
}

fn tree(host: &mut ExtensionHost<'_>, active: bool) -> Value {
    let mut store = store();
    let context = CallContext::new(None);
    host.call(
        Ports::new(&mut store, &context),
        "tree.show",
        json!({ "project": "demo", "active": active }),
    )
    .unwrap()
    .output
}

fn task_leaves(tree: &Value) -> Vec<String> {
    tree["children"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|node| node["kind"] == "task")
        .map(|node| format!("{} {}", node["name"], node["status"]))
        .collect()
}

#[test]
fn the_tree_lists_tasks_only_the_host_knows() {
    let (stub, calls) = ItemsStub::tasks_only(Items::tasks(vec![
        Task::new("busy", "in-progress"),
        Task::new("idle", "open"),
        Task::new("shipped", "done"),
    ]));
    let mut host = ExtensionHost::builder(kinds())
        .extension(Box::new(RoadmapsExtension::new()))
        .extension(Box::new(stub))
        .build();
    assert!(host.refusals().is_empty(), "{:?}", host.refusals());
    let all = tree(&mut host, false);
    let active = tree(&mut host, true);
    assert_eq!(
        task_leaves(&all),
        [
            r#""busy" "in-progress""#,
            r#""idle" "open""#,
            r#""shipped" "done""#
        ]
    );
    assert_eq!(task_leaves(&active), [r#""busy" "in-progress""#]);
    assert_eq!(
        *calls.lock().unwrap(),
        [
            r#"task.list {"project":"demo","status":"all"}"#,
            r#"task.list {"active":true,"project":"demo"}"#
        ]
    );
}

#[test]
fn a_host_without_task_operations_shows_no_tasks() {
    let mut host = ExtensionHost::builder(kinds())
        .extension(Box::new(RoadmapsExtension::new()))
        .build();
    assert!(task_leaves(&tree(&mut host, false)).is_empty());
}
