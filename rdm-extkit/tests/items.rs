//! `rdm_extkit::items` reaches plan items only through the host's item
//! operations: every test runs over an **empty** store, with the
//! `test-support` stand-in answering those operations from a fixed table,
//! so a direct store read would find nothing. The stand-in's call log shows
//! which operation each question issued.
//!
//! [`Hosted`] joins each call to the caller's open mutation: a call never
//! commits or discards the caller's store.

use std::sync::{Arc, Mutex};

use rdm_core::item_ref::ItemRef;
use rdm_core::kind::Lifecycle;
use rdm_core::model::{PhaseStatus, Priority, TaskStatus};
use rdm_core::store::{MemoryStore, RelPath, Store};
use rdm_extkit::items::{Calls, Hosted, PlanItems, TaskRecord, TopLevel, is_absent};
use rdm_extkit::test_support::{Items, ItemsStub, Phase, Task, unreadable_error};
use rdm_host::{
    CallContext, Extension, ExtensionError, ExtensionHost, Host, HostStore, Manifest, OperationSpec,
};
use serde_json::{Value, json};

fn host(items: Items) -> (ExtensionHost<'static>, Arc<Mutex<Vec<String>>>) {
    let (stub, calls) = ItemsStub::new(items);
    let host = ExtensionHost::builder(rdm_core::builtin_kinds::builtin())
        .extension(Box::new(stub))
        .extension(Box::new(Writer))
        .build();
    assert!(host.refusals().is_empty(), "{:?}", host.refusals());
    (host, calls)
}

fn bare_host() -> ExtensionHost<'static> {
    ExtensionHost::builder(rdm_core::builtin_kinds::builtin()).build()
}

fn context() -> CallContext {
    CallContext::new(Some("tester".to_string()))
}

fn phase(roadmap: &str, stem: &str) -> ItemRef {
    ItemRef::Phase {
        roadmap: roadmap.to_string(),
        stem: stem.to_string(),
    }
}

fn task(slug: &str) -> ItemRef {
    ItemRef::Task {
        slug: slug.to_string(),
    }
}

fn roadmap(slug: &str) -> ItemRef {
    ItemRef::Roadmap {
        roadmap: slug.to_string(),
    }
}

/// The operation each logged call named, in order.
fn ops(calls: &Arc<Mutex<Vec<String>>>) -> Vec<String> {
    calls
        .lock()
        .unwrap()
        .iter()
        .map(|call| call.split(' ').next().unwrap_or_default().to_string())
        .collect()
}

/// A task with a body, tags and stamps, as only the stand-in knows it.
fn stamped() -> Task {
    Task {
        title: "Stamped",
        priority: "high",
        created: "2026-01-02",
        tags: vec!["bug"],
        body: "The lexer drops a token.\n",
        review_sha: Some("a".repeat(40)),
        review_branch: Some("task/stamped".to_string()),
        started_head: Some("b".repeat(40)),
        ..Task::new("stamped", "needs-review")
    }
}

#[test]
fn item_is_done_answers_each_arm_with_one_call_each() {
    let (mut host, calls) = host(Items::standard());
    let mut store = MemoryStore::new();
    let mut items = PlanItems::new(TopLevel::new(&mut host, &mut store, context()));
    assert!(items.is_done("proj", &phase("rm", "phase-1-done")));
    assert!(!items.is_done("proj", &phase("rm", "phase-2-open")));
    assert!(items.is_done("proj", &task("done-task")));
    assert!(!items.is_done("proj", &task("open-task")));
    assert!(items.is_done("proj", &roadmap("finished")));
    assert!(!items.is_done("proj", &roadmap("rm")));
    assert!(!items.is_done("proj", &roadmap("empty")));
    assert!(!items.is_done("proj", &task("gone")));
    assert_eq!(
        ops(&calls),
        [
            "phase.get",
            "phase.get",
            "task.get",
            "task.get",
            "roadmap.show",
            "roadmap.show",
            "roadmap.show",
            "task.get"
        ]
    );
}

#[test]
fn started_head_phase_stem_and_roadmap_existence_each_read_one_item() {
    let mut fixture = Items::standard();
    fixture.phases.push(Phase {
        roadmap: "rm",
        number: 3,
        stem: "phase-3-begun",
        status: "in-progress",
        started_head: Some("c".repeat(40)),
    });
    let (mut host, calls) = host(fixture);
    let mut store = MemoryStore::new();
    let mut items = PlanItems::new(TopLevel::new(&mut host, &mut store, context()));
    assert_eq!(
        items
            .started_head("proj", &phase("rm", "phase-3-begun"))
            .unwrap(),
        Some("c".repeat(40))
    );
    assert_eq!(items.started_head("proj", &task("gone")).unwrap(), None);
    assert_eq!(
        items.phase_stem("proj", "rm", "3").unwrap(),
        "phase-3-begun"
    );
    let missing = items.phase_stem("proj", "rm", "9").unwrap_err();
    assert_eq!(missing.code, "roadmaps.phase-not-found");
    assert_eq!(missing.to_string(), "phase not found: 9");
    assert!(items.roadmap_exists("proj", "empty").unwrap());
    assert!(!items.roadmap_exists("proj", "gone").unwrap());
    assert_eq!(
        ops(&calls),
        [
            "phase.get",
            "task.get",
            "phase.get",
            "phase.get",
            "roadmap.get",
            "roadmap.get"
        ]
    );
}

/// [`Items::standard`] plus phase 3 of `rm`, stored under the bare stem
/// `begun`.
fn with_bare_phase() -> Items {
    let mut fixture = Items::standard();
    fixture.phases.push(Phase {
        roadmap: "rm",
        number: 3,
        stem: "begun",
        status: "in-progress",
        started_head: None,
    });
    fixture
}

#[test]
fn resolve_phase_stem_resolves_an_alias_and_passes_a_legacy_stem_naming_no_phase_through() {
    let (mut host, calls) = host(with_bare_phase());
    let mut store = MemoryStore::new();
    let mut items = PlanItems::new(TopLevel::new(&mut host, &mut store, context()));
    // A stem in no alias form is returned as written, without a call.
    assert_eq!(
        items.resolve_phase_stem("proj", "rm", "ghost").unwrap(),
        "ghost"
    );
    assert!(ops(&calls).is_empty());
    for (roadmap, identifier, stem) in [
        ("rm", "3", "begun"),
        ("rm", "phase-7-begun", "begun"),
        ("rm", "phase-1-done", "phase-1-done"),
        ("rm", "phase-9-ghost", "phase-9-ghost"),
        ("gone", "phase-1-x", "phase-1-x"),
    ] {
        assert_eq!(
            items
                .resolve_phase_stem("proj", roadmap, identifier)
                .unwrap(),
            stem,
            "{roadmap} {identifier}"
        );
    }
    // Only a phase number can name nothing.
    let missing = items.resolve_phase_stem("proj", "rm", "9").unwrap_err();
    assert!(is_absent(&missing));
    assert_eq!(missing.code, "roadmaps.phase-not-found");
    let gone = items.resolve_phase_stem("proj", "gone", "1").unwrap_err();
    assert_eq!(gone.code, "roadmaps.roadmap-not-found");
    assert_eq!(ops(&calls), ["phase.get"; 7]);
}

#[test]
fn resolve_phase_stem_reports_a_legacy_stem_that_cannot_be_read() {
    let mut fixture = with_bare_phase();
    fixture.unreadable = vec!["phase/rm/begun"];
    let (mut host, _) = host(fixture);
    let mut store = MemoryStore::new();
    let mut items = PlanItems::new(TopLevel::new(&mut host, &mut store, context()));
    assert_eq!(
        items
            .resolve_phase_stem("proj", "rm", "phase-7-begun")
            .unwrap_err(),
        unreadable_error("phase/rm/begun")
    );
}

#[test]
fn a_task_is_read_through_task_get_with_its_stamps() {
    let (mut host, calls) = host(Items::tasks(vec![stamped()]));
    let mut store = MemoryStore::new();
    let mut items = PlanItems::new(TopLevel::new(&mut host, &mut store, context()));
    let record = items.task("proj", "stamped").unwrap().unwrap();
    assert_eq!(
        record,
        TaskRecord {
            slug: "stamped".to_string(),
            title: "Stamped".to_string(),
            status: "needs-review".to_string(),
            lifecycle: Lifecycle::NeedsReview,
            priority: Priority::High,
            created: "2026-01-02".parse().unwrap(),
            tags: Some(vec!["bug".to_string()]),
            body: "The lexer drops a token.\n".to_string(),
            started_head: Some("b".repeat(40)),
            review_sha: Some("a".repeat(40)),
            review_branch: Some("task/stamped".to_string()),
            close_reason: None,
            completed: None,
            commit: None,
        }
    );
    assert_eq!(items.task("proj", "gone").unwrap(), None);
    assert!(items.task_exists("proj", "stamped").unwrap());
    assert!(!items.task_exists("proj", "gone").unwrap());
    assert_eq!(
        ops(&calls),
        ["task.get", "task.get", "task.get", "task.get"]
    );
    assert_eq!(
        calls.lock().unwrap()[0],
        r#"task.get {"project":"proj","slug":"stamped"}"#
    );
}

#[test]
fn a_projects_tasks_are_read_in_one_call() {
    let (mut host, calls) = host(Items::tasks(vec![
        Task::new("b-open", "open"),
        stamped(),
        Task::new("a-done", "done"),
    ]));
    let mut store = MemoryStore::new();
    let mut items = PlanItems::new(TopLevel::new(&mut host, &mut store, context()));
    let slugs: Vec<String> = items
        .tasks("proj")
        .unwrap()
        .into_iter()
        .map(|record| record.slug)
        .collect();
    assert_eq!(slugs, ["a-done", "b-open", "stamped"]);
    let leaf = |slug: &str, status: &str| rdm_extkit::items::TaskLeaf {
        slug: slug.to_string(),
        status: status.to_string(),
    };
    assert_eq!(
        items.task_leaves("proj", false).unwrap(),
        [
            leaf("a-done", "done"),
            leaf("b-open", "open"),
            leaf("stamped", "needs-review")
        ]
    );
    assert_eq!(
        items.task_leaves("proj", true).unwrap(),
        [leaf("stamped", "needs-review")]
    );
    assert_eq!(
        *calls.lock().unwrap(),
        [
            r#"task.records {"project":"proj"}"#,
            r#"task.list {"project":"proj","status":"all"}"#,
            r#"task.list {"active":true,"project":"proj"}"#,
        ]
    );
}

#[test]
fn a_review_stamp_is_written_through_task_stamp_review() {
    let (mut host, calls) = host(Items::tasks(vec![Task::new("t", "in-progress")]));
    let mut store = MemoryStore::new();
    let mut items = PlanItems::new(TopLevel::new(&mut host, &mut store, context()));
    items
        .stamp_review("proj", "t", &"c".repeat(40), Some("task/t"))
        .unwrap();
    items
        .stamp_review("proj", "t", &"d".repeat(40), None)
        .unwrap();
    let missing = items
        .stamp_review("proj", "gone", &"d".repeat(40), None)
        .unwrap_err();
    assert!(is_absent(&missing));
    let log = calls.lock().unwrap();
    assert_eq!(
        log[0],
        format!(
            r#"task.stamp-review {{"branch":"task/t","project":"proj","sha":"{}","slug":"t"}}"#,
            "c".repeat(40)
        )
    );
    assert_eq!(
        log[1],
        format!(
            r#"task.stamp-review {{"project":"proj","sha":"{}","slug":"t"}}"#,
            "d".repeat(40)
        )
    );
}

#[test]
fn a_missing_task_is_absent_but_a_missing_operation_is_a_failure() {
    let mut host = bare_host();
    let mut store = MemoryStore::new();
    let mut items = PlanItems::new(TopLevel::new(&mut host, &mut store, context()));
    for err in [
        items.task_exists("proj", "t").unwrap_err(),
        items.task("proj", "t").unwrap_err(),
        items.tasks("proj").unwrap_err(),
        items.started_head("proj", &task("t")).unwrap_err(),
    ] {
        assert_eq!(err.code, "host.unknown-operation", "{err:?}");
        assert!(!is_absent(&err));
    }
    assert!(!items.is_done("proj", &task("t")));
    // The tree alone lists no tasks rather than failing.
    assert!(items.task_leaves("proj", false).unwrap().is_empty());
}

#[test]
fn a_task_that_does_not_parse_fails_the_read_and_the_listing() {
    let mut fixture = Items::tasks(vec![Task::new("bad", "open"), Task::new("ok", "open")]);
    fixture.unreadable = vec!["task/bad"];
    let (mut host, _) = host(fixture);
    let mut store = MemoryStore::new();
    let mut items = PlanItems::new(TopLevel::new(&mut host, &mut store, context()));
    assert!(items.task("proj", "ok").unwrap().is_some());
    let err = items.task_exists("proj", "bad").unwrap_err();
    assert_eq!(err.code, "items-stub.frontmatter-parse");
    assert_eq!(
        items.tasks("proj").unwrap_err().code,
        "items-stub.frontmatter-parse"
    );
}

#[test]
fn phase_existence_is_read_through_phase_get() {
    let (mut host, calls) = host(Items::standard());
    let mut store = MemoryStore::new();
    let mut items = PlanItems::new(TopLevel::new(&mut host, &mut store, context()));
    assert!(items.phase_exists("proj", "rm", "phase-1-done").unwrap());
    assert!(items.phase_exists("proj", "rm", "2").unwrap());
    // A missing phase and a missing roadmap are both absent.
    assert!(!items.phase_exists("proj", "rm", "9").unwrap());
    assert!(!items.phase_exists("proj", "gone", "1").unwrap());
    assert_eq!(ops(&calls), ["phase.get"; 4]);
    assert_eq!(
        calls.lock().unwrap()[1],
        r#"phase.get {"project":"proj","roadmap":"rm","stem":"2"}"#
    );
}

#[test]
fn a_missing_phase_operation_is_a_failure_not_an_absence() {
    let mut host = bare_host();
    let mut store = MemoryStore::new();
    let mut items = PlanItems::new(TopLevel::new(&mut host, &mut store, context()));
    for err in [
        items.phase_exists("proj", "rm", "1").unwrap_err(),
        items.roadmaps("proj", false).unwrap_err(),
        items
            .stamp_phase_review("proj", "rm", "phase-1-a", "sha", None)
            .unwrap_err(),
        items
            .fold_task_into("proj", "t", "rm", "phase-1-t")
            .unwrap_err(),
    ] {
        assert_eq!(err.code, "host.unknown-operation", "{err:?}");
    }
}

#[test]
fn a_projects_roadmaps_are_read_in_one_call_with_the_leniency_forwarded() {
    let (mut host, calls) = host(Items::standard());
    let mut store = MemoryStore::new();
    let mut items = PlanItems::new(TopLevel::new(&mut host, &mut store, context()));
    let roadmaps = items.roadmaps("proj", false).unwrap();
    let slugs: Vec<&str> = roadmaps.iter().map(|r| r.slug.as_str()).collect();
    assert_eq!(slugs, ["empty", "finished", "rm"]);
    let rm = &roadmaps[2];
    assert_eq!(rm.status, "in-progress");
    let phases = rm.phases.as_ref().unwrap();
    let stems: Vec<&str> = phases.iter().map(|p| p.stem.as_str()).collect();
    assert_eq!(stems, ["phase-1-done", "phase-2-open"]);
    assert_eq!(phases[0].number, 1);
    assert_eq!(phases[0].status, PhaseStatus::Done.to_string());
    assert_eq!(phases[0].lifecycle, Lifecycle::Done);
    assert_eq!(roadmaps[1].status, "done");
    assert_eq!(roadmaps[0].status, "not-started");
    items.roadmaps("proj", true).unwrap();
    let log = calls.lock().unwrap();
    assert_eq!(log[0], r#"roadmap.records {"project":"proj"}"#);
    assert_eq!(
        log[1],
        r#"roadmap.records {"lenient":true,"project":"proj"}"#
    );
}

#[test]
fn a_roadmap_whose_phases_do_not_parse_fails_strictly_and_is_kept_leniently() {
    let mut fixture = Items::standard();
    fixture.unreadable = vec!["phase/rm/phase-2-open"];
    let (mut host, _) = host(fixture);
    let mut store = MemoryStore::new();
    let mut items = PlanItems::new(TopLevel::new(&mut host, &mut store, context()));
    assert_eq!(
        items.roadmaps("proj", false).unwrap_err().code,
        "items-stub.frontmatter-parse"
    );
    let lenient = items.roadmaps("proj", true).unwrap();
    let rm = lenient.iter().find(|r| r.slug == "rm").unwrap();
    assert!(rm.phases.is_none());
}

#[test]
fn a_phase_review_stamp_is_written_through_phase_stamp_review() {
    let (mut host, calls) = host(Items::standard());
    let mut store = MemoryStore::new();
    let mut items = PlanItems::new(TopLevel::new(&mut host, &mut store, context()));
    items
        .stamp_phase_review(
            "proj",
            "rm",
            "phase-2-open",
            &"c".repeat(40),
            Some("roadmap/rm"),
        )
        .unwrap();
    items
        .stamp_phase_review("proj", "rm", "phase-2-open", &"d".repeat(40), None)
        .unwrap();
    let missing = items
        .stamp_phase_review("proj", "rm", "phase-9-gone", &"d".repeat(40), None)
        .unwrap_err();
    assert!(is_absent(&missing));
    let log = calls.lock().unwrap();
    assert_eq!(
        log[0],
        format!(
            r#"phase.stamp-review {{"branch":"roadmap/rm","project":"proj","roadmap":"rm","sha":"{}","stem":"phase-2-open"}}"#,
            "c".repeat(40)
        )
    );
    assert_eq!(
        log[1],
        format!(
            r#"phase.stamp-review {{"project":"proj","roadmap":"rm","sha":"{}","stem":"phase-2-open"}}"#,
            "d".repeat(40)
        )
    );
}

#[test]
fn folding_a_task_into_a_phase_is_written_through_task_fold_into() {
    let (mut host, calls) = host(Items::tasks(vec![Task {
        body: "Fix it.\n",
        ..Task::new("t", "open")
    }]));
    let mut store = MemoryStore::new();
    let mut items = PlanItems::new(TopLevel::new(&mut host, &mut store, context()));
    let folded = items
        .fold_task_into("proj", "t", "rm", "phase-3-t")
        .unwrap();
    assert_eq!(folded.status, TaskStatus::Done.to_string());
    assert_eq!(folded.lifecycle, Lifecycle::Done);
    assert_eq!(
        folded.body,
        "Fix it.\n\n\nConsolidated into roadmap `rm` as `phase-3-t`."
    );
    assert!(is_absent(
        &items
            .fold_task_into("proj", "gone", "rm", "phase-3-t")
            .unwrap_err()
    ));
    assert_eq!(
        calls.lock().unwrap()[0],
        r#"task.fold-into {"project":"proj","roadmap":"rm","slug":"t","stem":"phase-3-t"}"#
    );
}

/// A mutating operation, `note.write`, that writes `{path, content}`
/// through the host's store.
struct Writer;

const WRITER: rdm_extkit::Kit = rdm_extkit::Kit::new("writer");

impl Extension for Writer {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        WRITER.manifest(
            "0.1.0",
            vec![OperationSpec {
                name: "note.write".to_string(),
                summary: "Write a file".to_string(),
                input: json!({
                    "type": "object",
                    "properties": {
                        "project": { "type": "string" },
                        "path": { "type": "string" },
                        "content": { "type": "string" }
                    }
                }),
                output: json!({}),
                mutates: true,
                hints: rdm_extkit::hints(&[], None),
                renders: Vec::new(),
            }],
        )
    }

    fn call(&mut self, op: &str, raw: Value, host: &mut dyn Host) -> Result<Value, ExtensionError> {
        let mut store = HostStore::new(host);
        match op {
            "note.write" => {
                let path = RelPath::new(raw["path"].as_str().unwrap_or_default())
                    .map_err(|e| WRITER.invalid_input(e.to_string()))?;
                store
                    .write(
                        &path,
                        raw["content"].as_str().unwrap_or_default().to_string(),
                    )
                    .map_err(ExtensionError::from)?;
                Ok(json!({}))
            }
            other => Err(WRITER.unknown_operation(other)),
        }
    }
}

fn path(name: &str) -> RelPath {
    RelPath::new(name).unwrap()
}

#[test]
fn a_failed_read_through_hosted_keeps_what_the_caller_staged() {
    let (mut host, _) = host(Items::standard());
    let mut store = MemoryStore::new();
    store.write(&path("notes/a.txt"), "a".to_string()).unwrap();
    {
        let mut hosted = Hosted::new(&mut store, &mut host, context());
        // `task.get` answers not-found, on which the host discards.
        let mut items = PlanItems::new(&mut hosted);
        assert!(!items.task_exists("proj", "gone").unwrap());
        assert!(hosted.exists(&path("notes/a.txt")));
    }
    assert_eq!(store.read(&path("notes/a.txt")).unwrap(), "a");
    store.commit().unwrap();
    store.discard();
    assert_eq!(store.read(&path("notes/a.txt")).unwrap(), "a");
}

#[test]
fn a_mutating_call_through_hosted_is_staged_with_the_callers_writes() {
    let (mut host, _) = host(Items::standard());
    let mut store = MemoryStore::new();
    store.write(&path("notes/a.txt"), "a".to_string()).unwrap();
    {
        let mut hosted = Hosted::new(&mut store, &mut host, context());
        hosted
            .call(
                "note.write",
                json!({ "path": "notes/b.txt", "content": "b" }),
            )
            .unwrap();
        // The caller reads the call's write before anything is flushed.
        assert_eq!(hosted.read(&path("notes/b.txt")).unwrap(), "b");
    }
    // Neither write was flushed by the call: discarding drops both.
    let mut discarded = store.clone();
    discarded.discard();
    assert!(!discarded.exists(&path("notes/a.txt")));
    assert!(!discarded.exists(&path("notes/b.txt")));
    // The caller's one commit flushes both.
    store.commit().unwrap();
    store.discard();
    assert_eq!(store.read(&path("notes/a.txt")).unwrap(), "a");
    assert_eq!(store.read(&path("notes/b.txt")).unwrap(), "b");
}

#[test]
fn a_hosted_store_is_the_callers_store() {
    let mut host = bare_host();
    let mut store = MemoryStore::new();
    {
        let mut hosted = Hosted::new(&mut store, &mut host, context());
        hosted.write(&path("notes/c.txt"), "c".to_string()).unwrap();
        hosted.commit().unwrap();
    }
    store.discard();
    assert_eq!(store.read(&path("notes/c.txt")).unwrap(), "c");
}
