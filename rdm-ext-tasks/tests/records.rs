//! `task.records` lists every task of a project with its body and stamps,
//! and `task.stamp-review` sets a task `needs-review` with the stamp it is
//! given: the two operations other extensions read and write tasks through.

use rdm_core::document::Document;
use rdm_core::model::Priority;
use rdm_ext_tasks::TasksExtension;
use rdm_ext_tasks::model::{Task, TaskStatus};
use rdm_host::{CallContext, ErrorClass, ExtensionError, ExtensionHost, Ports};
use rdm_kernel::store::{MemoryStore, Store};
use serde_json::{Value, json};

const PROJECT: &str = "demo";

fn seed_task(store: &mut MemoryStore, slug: &str, status: TaskStatus, body: &str) {
    let doc = Document {
        frontmatter: Task {
            project: PROJECT.to_string(),
            title: slug.to_uppercase(),
            status,
            priority: Priority::High,
            created: "2026-01-02".parse().unwrap(),
            tags: Some(vec!["bug".to_string()]),
            fingerprints: None,
            completed: None,
            commit: None,
            review_sha: None,
            review_branch: None,
            started_head: None,
            close_reason: None,
            gate_override: None,
        },
        body: body.to_string(),
        unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
    };
    rdm_ext_tasks::io::write_task(store, PROJECT, slug, &doc).unwrap();
}

/// A project with tasks `b-open` and `a-done`, committed.
fn seed() -> MemoryStore {
    let mut store = MemoryStore::new();
    rdm_core::ops::project::create_project(&mut store, PROJECT, "Demo").unwrap();
    seed_task(&mut store, "b-open", TaskStatus::Open, "Open work.\n");
    seed_task(&mut store, "a-done", TaskStatus::Done, "Finished.\n");
    store.commit().unwrap();
    store
}

fn call(store: &mut MemoryStore, op: &str, input: Value) -> Result<Value, ExtensionError> {
    let mut host = ExtensionHost::builder(rdm_core::vocabulary::base_registry())
        .extension(Box::new(TasksExtension::new()))
        .build();
    assert!(host.refusals().is_empty(), "{:?}", host.refusals());
    let context = CallContext::new(None);
    host.call(Ports::new(store, &context), op, input)
        .map(|outcome| outcome.output)
        .map_err(ExtensionError::from)
}

#[test]
fn task_records_lists_every_task_with_its_body_sorted_by_slug() {
    let mut store = seed();
    let records = call(&mut store, "task.records", json!({ "project": PROJECT })).unwrap();
    let records = records.as_array().unwrap();
    assert_eq!(records.len(), 2, "{records:?}");
    assert_eq!(records[0]["slug"], "a-done");
    assert_eq!(records[0]["status"], "done");
    assert_eq!(records[0]["body"], "Finished.\n");
    assert_eq!(records[1]["slug"], "b-open");
    assert_eq!(records[1]["title"], "B-OPEN");
    assert_eq!(records[1]["priority"], "high");
    assert_eq!(records[1]["created"], "2026-01-02");
    assert_eq!(records[1]["tags"], json!(["bug"]));
    assert!(records[1].get("plans").is_none());
}

#[test]
fn task_records_of_a_missing_project_is_project_not_found() {
    let mut store = seed();
    let err = call(&mut store, "task.records", json!({ "project": "nope" })).unwrap_err();
    assert_eq!(err.code, "tasks.project-not-found", "{err:?}");
}

#[test]
fn task_stamp_review_sets_needs_review_with_the_stamp() {
    let mut store = seed();
    let sha = "c".repeat(40);
    call(
        &mut store,
        "task.stamp-review",
        json!({ "project": PROJECT, "slug": "b-open", "sha": sha, "branch": "task/b-open" }),
    )
    .unwrap();
    let doc = rdm_ext_tasks::io::load_task(&store, PROJECT, "b-open").unwrap();
    assert_eq!(doc.frontmatter.status, TaskStatus::NeedsReview);
    assert_eq!(doc.frontmatter.review_sha.as_deref(), Some(sha.as_str()));
    assert_eq!(
        doc.frontmatter.review_branch.as_deref(),
        Some("task/b-open")
    );
    let records = call(&mut store, "task.records", json!({ "project": PROJECT })).unwrap();
    assert_eq!(records[1]["review_sha"], sha);
    assert_eq!(records[1]["review_branch"], "task/b-open");
}

#[test]
fn task_stamp_review_of_a_missing_task_is_not_found() {
    let mut store = seed();
    let err = call(
        &mut store,
        "task.stamp-review",
        json!({ "project": PROJECT, "slug": "gone", "sha": "d".repeat(40) }),
    )
    .unwrap_err();
    assert_eq!(err.code, "tasks.task-not-found", "{err:?}");
    assert_eq!(err.class, ErrorClass::NotFound);
}
