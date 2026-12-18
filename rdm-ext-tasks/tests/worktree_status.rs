//! `task.update` reaches the worktree side of its write through the host's
//! `worktree.status` operation, never through worktree code linked into
//! this crate: with a stand-in offering `worktree.status`, the update stamps
//! the source identity it binds and hands the gate the observation it
//! takes; with nothing offering it, a source binding or a start commit is
//! refused and a `reviewed` write reaches the gate unobserved.

use std::sync::{Arc, Mutex};

use rdm_core::store::{MemoryStore, RelPath, Store, VersionedStore};
use rdm_ext_tasks::TasksExtension;
use rdm_extkit::Kit;
use rdm_extkit::schema::{object, object_with, string};
use rdm_host::{
    CallContext, ErrorClass, Extension, ExtensionError, ExtensionHost, Host, Manifest,
    OperationSpec, Ports,
};
use serde_json::{Value, json};

const PROJECT: &str = "demo";
const TASK: &str = "solo";

const STUB: Kit = Kit::new("stand-in");

/// A stand-in for the worktrees and gates extensions: it offers
/// `worktree.status` (answering `worktree`) when `worktree` is given, and
/// `gate.check` (answering `satisfied`) always, recording each call's input
/// as `<op> <input>`.
struct Stub {
    worktree: Option<Value>,
    calls: Arc<Mutex<Vec<(String, Value)>>>,
}

fn op(name: &str) -> OperationSpec {
    OperationSpec {
        name: name.to_string(),
        summary: format!("Stand-in {name}"),
        input: object(
            &["project", "item"],
            json!({
                "project": string(), "item": { "type": "object" },
                "observed": { "type": "object" }, "source": { "type": "object" },
                "start_commit": string(), "started_head": string(),
                "observe": { "type": "boolean" }
            }),
        ),
        output: object_with(&[]),
        mutates: false,
        hints: rdm_extkit::hints(&[], None),
        renders: Vec::new(),
        view: false,
    }
}

impl Extension for Stub {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        let mut ops = vec![op("gate.check")];
        if self.worktree.is_some() {
            ops.push(op("worktree.status"));
        }
        STUB.manifest("0.1.0", ops)
    }

    fn call(
        &mut self,
        op: &str,
        raw: Value,
        _host: &mut dyn Host,
    ) -> Result<Value, ExtensionError> {
        self.calls.lock().unwrap().push((op.to_string(), raw));
        match op {
            "gate.check" => Ok(json!({ "decision": "satisfied" })),
            "worktree.status" => Ok(self.worktree.clone().unwrap_or_default()),
            other => Err(STUB.unknown_operation(other)),
        }
    }
}

type Calls = Arc<Mutex<Vec<(String, Value)>>>;

/// A host over `TasksExtension` and the stand-in.
fn host(worktree: Option<Value>) -> (ExtensionHost<'static>, Calls) {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let host = ExtensionHost::builder(rdm_core::vocabulary::base_registry())
        .extension(Box::new(TasksExtension::new()))
        .extension(Box::new(Stub {
            worktree,
            calls: Arc::clone(&calls),
        }))
        .build();
    assert!(host.refusals().is_empty(), "{:?}", host.refusals());
    (host, calls)
}

/// A project with one `in-progress` task that recorded a `started_head`,
/// committed, with the `reviewed` gate enabled.
fn seed() -> MemoryStore {
    let mut store = MemoryStore::new();
    rdm_core::ops::project::create_project(&mut store, PROJECT, "Demo").unwrap();
    rdm_ext_tasks::ops::create_task(
        &mut store,
        rdm_ext_tasks::ops::CreateTask {
            project: PROJECT,
            slug: TASK,
            title: "Solo",
            priority: rdm_core::model::Priority::Medium,
            tags: None,
            body: None,
        },
    )
    .unwrap();
    let text = store.read(&task_path()).unwrap();
    let text = text.replacen(
        "status: open\n",
        &format!("status: in-progress\nstarted_head: {}\n", "c".repeat(40)),
        1,
    );
    assert!(text.contains("started_head"), "{text}");
    store.write(&task_path(), text).unwrap();
    store
        .write(
            &rdm_core::paths::config_path(),
            "[gates]\nreviewed = true\n".to_string(),
        )
        .unwrap();
    store.commit().unwrap();
    store
}

fn task_path() -> RelPath {
    rdm_ext_tasks::kind::task_path(PROJECT, TASK)
}

/// `task.update` of the task with `fields` added.
fn update(
    host: &mut ExtensionHost<'_>,
    store: &mut MemoryStore,
    fields: Value,
) -> Result<Value, rdm_host::Error> {
    let mut input = json!({ "project": PROJECT, "slug": TASK });
    for (key, value) in fields.as_object().unwrap() {
        input[key] = value.clone();
    }
    let context = CallContext::new(Some("alice".to_string()));
    host.call(Ports::new(store, &context), "task.update", input)
        .map(|outcome| outcome.output)
}

/// Asserts nothing is staged.
fn assert_untouched(store: &mut MemoryStore) {
    let head = store.head_sha().unwrap();
    store.commit().unwrap();
    assert_eq!(store.head_sha().unwrap(), head, "something was staged");
}

fn calls_to(calls: &Calls, op: &str) -> Vec<Value> {
    calls
        .lock()
        .unwrap()
        .iter()
        .filter(|(name, _)| name == op)
        .map(|(_, input)| input.clone())
        .collect()
}

#[test]
fn the_update_stamps_the_source_the_worktrees_extension_binds() {
    let head = "a".repeat(40);
    let (mut host, calls) = host(Some(json!({
        "source": { "head": head, "branch": "task/solo" },
        "start_commit": null,
        "observed": null
    })));
    let mut store = seed();
    update(
        &mut host,
        &mut store,
        json!({ "status": "needs-review", "source": "/wt/solo", "base": "b".repeat(40) }),
    )
    .unwrap();
    let text = store.read(&task_path()).unwrap();
    assert!(text.contains(&format!("review_sha: {head}")), "{text}");
    assert!(text.contains("review_branch: task/solo"), "{text}");
    let seen = calls_to(&calls, "worktree.status");
    assert_eq!(seen.len(), 1, "{seen:?}");
    assert_eq!(seen[0]["started_head"], "c".repeat(40));
    assert_eq!(
        seen[0]["source"],
        json!({ "path": "/wt/solo", "base": "b".repeat(40) })
    );
    assert_eq!(seen[0]["item"], json!({ "kind": "task", "slug": TASK }));
}

#[test]
fn the_gate_receives_the_worktrees_extensions_observation() {
    let observed = json!({ "kind": "error", "message": "the probe failed" });
    let (mut host, calls) = host(Some(json!({ "observed": observed })));
    let mut store = seed();
    update(&mut host, &mut store, json!({ "status": "reviewed" })).unwrap();
    let asked = calls_to(&calls, "worktree.status");
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert_eq!(asked[0]["observe"], true);
    let gate = calls_to(&calls, "gate.check");
    assert_eq!(gate.len(), 1, "{gate:?}");
    assert_eq!(gate[0]["observed"], observed);
}

#[test]
fn a_source_binding_without_the_worktrees_extension_is_refused() {
    let (mut host, _) = host(None);
    let mut store = seed();
    let err = ExtensionError::from(
        update(
            &mut host,
            &mut store,
            json!({ "status": "needs-review", "source": "/wt/solo" }),
        )
        .unwrap_err(),
    );
    assert_eq!(err.class, ErrorClass::Refused, "{err:?}");
    assert_eq!(err.code, "tasks.worktrees-unavailable", "{err:?}");
    assert!(
        err.message
            .contains("explicit source binding needs the `worktrees` extension"),
        "{err:?}"
    );
    assert_untouched(&mut store);
}

#[test]
fn a_start_commit_without_the_worktrees_extension_is_refused() {
    let (mut host, _) = host(None);
    let mut store = seed();
    let err = ExtensionError::from(
        update(
            &mut host,
            &mut store,
            json!({ "start_commit": "d".repeat(40) }),
        )
        .unwrap_err(),
    );
    assert_eq!(err.class, ErrorClass::Refused, "{err:?}");
    assert_eq!(err.code, "tasks.worktrees-unavailable", "{err:?}");
    assert!(
        err.message
            .contains("--start-commit needs the `worktrees` extension"),
        "{err:?}"
    );
    assert_untouched(&mut store);
}

#[test]
fn a_reviewed_update_without_the_worktrees_extension_reaches_the_gate_unobserved() {
    let (mut host, calls) = host(None);
    let mut store = seed();
    update(&mut host, &mut store, json!({ "status": "reviewed" })).unwrap();
    let gate = calls_to(&calls, "gate.check");
    assert_eq!(gate.len(), 1, "{gate:?}");
    assert!(gate[0].get("observed").is_none(), "{:?}", gate[0]);
    let text = store.read(&task_path()).unwrap();
    assert!(text.contains("status: reviewed"), "{text}");
}
