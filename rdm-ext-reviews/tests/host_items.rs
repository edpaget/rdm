//! The reviews extension reaches tasks only through the host's item
//! operations: each task here exists only in the `test-support` stand-in,
//! never in the store, so a review started on one, the needs-review queue
//! listing one and a restamp writing one each prove the read or write went
//! through the host.

use rdm_core::item_ref::ItemRef;
use rdm_core::model::ReviewTarget;
use rdm_core::store::MemoryStore;
use rdm_ext_reviews::ops::{CreateReview, create_review};
use rdm_ext_reviews::pending::{PendingReviewKind, Restamp, pending_review_items, restamp};
use rdm_extkit::items::Hosted;
use rdm_extkit::test_support::{Items, ItemsStub, Task};
use rdm_host::{CallContext, ExtensionHost};

const PROJECT: &str = "demo";

fn store() -> MemoryStore {
    let mut store = MemoryStore::new();
    rdm_core::ops::project::create_project(&mut store, PROJECT, "Demo").unwrap();
    store
}

fn host(
    tasks: Vec<Task>,
) -> (
    ExtensionHost<'static>,
    std::sync::Arc<std::sync::Mutex<Vec<String>>>,
) {
    let (stub, calls) = ItemsStub::new(Items::tasks(tasks));
    let host = ExtensionHost::builder(rdm_core::builtin_kinds::builtin())
        .extension(Box::new(stub))
        .build();
    assert!(host.refusals().is_empty(), "{:?}", host.refusals());
    (host, calls)
}

fn review_on(slug: &str) -> CreateReview<'static> {
    CreateReview {
        project: PROJECT,
        author: "tester",
        target: ReviewTarget::Item(ItemRef::Task {
            slug: slug.to_string(),
        }),
        body: None,
        implements: None,
        change_branch: None,
        follows: None,
    }
}

#[test]
fn a_review_starts_on_a_task_only_the_host_knows() {
    let (mut host, calls) = host(vec![Task::new("hosted", "open")]);
    let mut store = store();
    let mut hosted = Hosted::new(&mut store, &mut host, CallContext::new(None));
    let doc = create_review(&mut hosted, review_on("hosted")).unwrap();
    assert_eq!(doc.frontmatter.target.label(), "task/hosted");
    let err = create_review(&mut hosted, review_on("gone")).unwrap_err();
    assert_eq!(err.to_string(), "review target not found: task 'gone'");
    let log = calls.lock().unwrap();
    assert!(log[0].starts_with("task.get "), "{log:?}");
}

#[test]
fn the_needs_review_queue_lists_a_task_only_the_host_knows() {
    let mut stamped = Task::new("stamped", "needs-review");
    stamped.review_sha = Some("a".repeat(40));
    stamped.review_branch = Some("task/stamped".to_string());
    let (mut host, calls) = host(vec![stamped, Task::new("idle", "open")]);
    let mut store = store();
    let mut hosted = Hosted::new(&mut store, &mut host, CallContext::new(None));
    let items = pending_review_items(&mut hosted, PROJECT).unwrap();
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0].kind, PendingReviewKind::Task);
    assert_eq!(items[0].identifier, "stamped");
    assert_eq!(
        items[0].review_sha.as_deref(),
        Some("a".repeat(40).as_str())
    );
    assert_eq!(items[0].review_branch.as_deref(), Some("task/stamped"));
    assert_eq!(
        *calls.lock().unwrap(),
        [r#"task.records {"project":"demo"}"#]
    );
}

#[test]
fn a_restamp_writes_the_task_through_task_stamp_review() {
    let (mut host, calls) = host(vec![Task::new("stamped", "needs-review")]);
    let mut store = store();
    let mut hosted = Hosted::new(&mut store, &mut host, CallContext::new(None));
    let head = "b".repeat(40);
    restamp(
        &mut hosted,
        PROJECT,
        &Restamp {
            kind: PendingReviewKind::Task,
            identifier: "stamped".to_string(),
            branch: Some("task/stamped".to_string()),
        },
        &head,
    )
    .unwrap();
    assert_eq!(
        *calls.lock().unwrap(),
        [format!(
            r#"task.stamp-review {{"branch":"task/stamped","project":"demo","sha":"{head}","slug":"stamped"}}"#
        )]
    );
}

/// What every failure below reports: the host's own `host.unknown-operation`
/// for `op`, passed through unchanged as `Error::Host`.
fn assert_unoffered(err: rdm_ext_reviews::Error, op: &str) {
    assert!(matches!(err, rdm_ext_reviews::Error::Host(_)), "{err:?}");
    assert_eq!(err.class(), rdm_host::ErrorClass::NotFound);
    let message = err.to_string();
    let reported = err.into_extension_error();
    assert_eq!(reported.code, "host.unknown-operation");
    assert_eq!(reported.class, rdm_host::ErrorClass::NotFound);
    assert_eq!(reported.message, message);
    assert!(
        reported.message.contains(&format!("`{op}`")),
        "{reported:?}"
    );
}

#[test]
fn a_review_on_a_task_fails_in_a_host_without_task_operations() {
    let mut host = ExtensionHost::builder(rdm_core::builtin_kinds::builtin()).build();
    let mut store = store();
    let mut hosted = Hosted::new(&mut store, &mut host, CallContext::new(None));
    let err = create_review(&mut hosted, review_on("hosted")).unwrap_err();
    assert_unoffered(err, "task.get");
}

#[test]
fn the_needs_review_queue_fails_in_a_host_without_task_operations() {
    let mut host = ExtensionHost::builder(rdm_core::builtin_kinds::builtin()).build();
    let mut store = store();
    let mut hosted = Hosted::new(&mut store, &mut host, CallContext::new(None));
    let err = pending_review_items(&mut hosted, PROJECT).unwrap_err();
    assert_unoffered(err, "task.records");
}
