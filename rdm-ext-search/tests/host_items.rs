//! Search and the backlog report read tasks only through the host's
//! `task.records`: each task here exists only in the `test-support`
//! stand-in, never in the store. A host that offers no task operations
//! leaves the tasks out rather than failing.

use rdm_core::builtin_kinds::builtin;
use rdm_core::store::MemoryStore;
use rdm_ext_search::backlog::{ReportOptions, report};
use rdm_ext_search::search::{SearchFilter, search};
use rdm_extkit::items::Hosted;
use rdm_extkit::test_support::{Items, ItemsStub, Task};
use rdm_host::{CallContext, ExtensionHost};

fn store() -> MemoryStore {
    let mut store = MemoryStore::new();
    rdm_core::ops::project::create_project(&mut store, "demo", "Demo").unwrap();
    store
}

fn hosted_task() -> Task {
    let mut task = Task::new("lantern", "open");
    task.title = "Polish the brass";
    task.body = "The lantern needs a new wick.";
    task
}

fn every_hit() -> SearchFilter {
    SearchFilter {
        min_score_ratio: Some(0.0),
        ..SearchFilter::default()
    }
}

#[test]
fn search_finds_a_task_only_the_host_knows_by_its_body() {
    let (stub, calls) = ItemsStub::new(Items::tasks(vec![hosted_task()]));
    let mut host = ExtensionHost::builder(builtin())
        .extension(Box::new(stub))
        .build();
    let mut store = store();
    let mut hosted = Hosted::new(&mut store, &mut host, CallContext::new(None));
    let results = search(&mut hosted, builtin(), "wick", &every_hit()).unwrap();
    assert_eq!(results.len(), 1, "{results:?}");
    assert_eq!(results[0].kind, "task");
    assert_eq!(results[0].identifier, "lantern");
    assert_eq!(
        *calls.lock().unwrap(),
        [r#"task.records {"project":"demo"}"#]
    );
}

#[test]
fn the_backlog_reports_a_task_only_the_host_knows_as_stale() {
    let (stub, calls) = ItemsStub::new(Items::tasks(vec![hosted_task()]));
    let mut host = ExtensionHost::builder(builtin())
        .extension(Box::new(stub))
        .build();
    let mut store = store();
    let mut hosted = Hosted::new(&mut store, &mut host, CallContext::new(None));
    let report = report(&mut hosted, builtin(), "demo", &ReportOptions::default()).unwrap();
    assert_eq!(report.stale_tasks.len(), 1, "{report:?}");
    assert_eq!(report.stale_tasks[0].slug, "lantern");
    assert_eq!(report.stale_tasks[0].title, "Polish the brass");
    // One read serves the stale, duplicate and tag sections alike.
    assert_eq!(
        *calls.lock().unwrap(),
        [r#"task.records {"project":"demo"}"#]
    );
}

#[test]
fn a_host_without_task_operations_searches_and_reports_no_tasks() {
    let mut host = ExtensionHost::builder(builtin()).build();
    let mut store = store();
    let mut hosted = Hosted::new(&mut store, &mut host, CallContext::new(None));
    assert!(
        search(&mut hosted, builtin(), "", &every_hit())
            .unwrap()
            .is_empty()
    );
    let report = report(&mut hosted, builtin(), "demo", &ReportOptions::default()).unwrap();
    assert!(report.stale_tasks.is_empty());
    assert!(report.tag_clusters.is_empty());
}

#[test]
fn a_failing_task_read_fails_the_backlog_with_the_operation_s_error() {
    let mut items = Items::tasks(vec![hosted_task()]);
    items.unreadable.push("task/lantern");
    let (stub, _) = ItemsStub::new(items);
    let mut host = ExtensionHost::builder(builtin())
        .extension(Box::new(stub))
        .build();
    let mut store = store();
    let mut hosted = Hosted::new(&mut store, &mut host, CallContext::new(None));
    let err = report(&mut hosted, builtin(), "demo", &ReportOptions::default()).unwrap_err();
    let rdm_ext_search::Error::Host(err) = err else {
        panic!("a host error, not {err:?}");
    };
    assert_eq!(err.code, "items-stub.frontmatter-parse");
}
