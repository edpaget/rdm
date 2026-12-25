//! `rdm-extkit`'s `test-support` stand-in reads and writes task files
//! generically, through no typed view: these pin that what it writes and
//! answers is what the tasks extension itself writes and answers, byte for
//! byte, on a canonical task file.

use rdm_core::document::Document;
use rdm_core::model::{GateOverride, Priority};
use rdm_ext_tasks::TasksExtension;
use rdm_ext_tasks::model::{Task, TaskStatus};
use rdm_extkit::items::{Calls, TopLevel};
use rdm_extkit::test_support::StoreItems;
use rdm_extkit::test_support::seed::{SeedTask, seed_task};
use rdm_host::{CallContext, ExtensionHost};
use rdm_kernel::frontmatter::UnknownKeys;
use rdm_kernel::store::{MemoryStore, RelPath, Store};
use serde_json::{Value, json};

const PROJECT: &str = "demo";
const SLUG: &str = "fix";

/// The registry of the kinds core and the tasks extension declare.
fn kinds() -> &'static rdm_kernel::kind::KindRegistry {
    static KINDS: std::sync::LazyLock<rdm_kernel::kind::KindRegistry> =
        std::sync::LazyLock::new(|| host().into_kinds());
    &KINDS
}

fn host() -> ExtensionHost<'static> {
    let host = ExtensionHost::builder(rdm_core::vocabulary::base_registry())
        .extension(Box::new(TasksExtension::new()))
        .build();
    assert!(host.refusals().is_empty(), "{:?}", host.refusals());
    host
}

fn path() -> RelPath {
    rdm_ext_tasks::kind::task_path(PROJECT, SLUG)
}

/// A project holding `text` as task `fix`, committed.
fn store_with(text: &str) -> MemoryStore {
    let mut store = MemoryStore::new();
    rdm_core::ops::project::create_project(&mut store, PROJECT, "Demo").unwrap();
    store.write(&path(), text.to_string()).unwrap();
    store.commit().unwrap();
    store
}

/// A canonical task, in review, with every field a stamp or a fold
/// changes set, tags, a multi-line close reason, a gate override, and a
/// key no task declares after the task's own.
fn canonical() -> String {
    let doc = Document {
        frontmatter: Task {
            project: PROJECT.to_string(),
            title: "Fix: it".to_string(),
            status: TaskStatus::Reviewed,
            priority: Priority::High,
            created: "2026-01-02".parse().unwrap(),
            tags: Some(vec!["bug".to_string(), "ui".to_string()]),
            fingerprints: None,
            completed: None,
            commit: Some("0123abc".to_string()),
            review_sha: Some("abc123".to_string()),
            review_branch: Some("feature".to_string()),
            started_head: Some("fedcba9".to_string()),
            close_reason: Some("done\nhere".to_string()),
            gate_override: Some(GateOverride {
                reason: "waived".to_string(),
                actor: "ed".to_string(),
                at: "2026-01-03".parse().unwrap(),
            }),
        },
        body: "Fix it.\n".to_string(),
        unknown: UnknownKeys::default(),
    };
    let text = doc.render().unwrap();
    let close = text[3..].find("\n---\n").unwrap() + 4;
    format!("{}other_tool: 1.10\n{}", &text[..close], &text[close..])
}

/// `op` on `input`, once through the stand-in and once through the tasks
/// extension, each over its own store holding [`canonical`]: the two
/// outputs, and the two task files after.
fn both(op: &str, input: Value) -> ((Value, String), (Value, String)) {
    let mut stand_in = store_with(&canonical());
    let by_stand_in = StoreItems::new(&mut stand_in, kinds())
        .call(op, input.clone())
        .unwrap();
    let mut real = store_with(&canonical());
    let mut host = host();
    let by_extension = TopLevel::new(&mut host, &mut real, CallContext::new(None))
        .call(op, input)
        .unwrap();
    (
        (by_stand_in, stand_in.read(&path()).unwrap()),
        (by_extension, real.read(&path()).unwrap()),
    )
}

#[test]
fn seed_task_writes_what_the_task_kind_renders() {
    for (tags, close_reason) in [
        (
            Some(vec!["b".to_string(), "a".to_string()]),
            Some("done\nhere"),
        ),
        (None, None),
    ] {
        let mut store = MemoryStore::new();
        let path = seed_task(
            &mut store,
            SeedTask {
                project: PROJECT,
                slug: SLUG,
                title: "Fix it",
                priority: Priority::Low,
                tags,
                body: Some("Details.\n"),
                close_reason,
            },
        )
        .unwrap();
        assert_eq!(path, self::path());
        let text = store.read(&path).unwrap();
        let doc = Document::<Task>::parse(&text).unwrap();
        assert!(doc.unknown.is_empty(), "{text}");
        assert_eq!(doc.render().unwrap(), text);
    }
}

#[test]
fn stamp_review_writes_what_the_tasks_extension_writes() {
    let input = json!({ "project": PROJECT, "slug": SLUG, "sha": "f00d", "branch": "topic" });
    let ((stand_in, written), (extension, expected)) = both("task.stamp-review", input);
    assert_eq!(written, expected);
    assert_eq!(stand_in, extension);
}

#[test]
fn fold_into_writes_what_the_tasks_extension_writes() {
    let input = json!({ "project": PROJECT, "slug": SLUG, "roadmap": "rm", "stem": "fix" });
    let ((stand_in, written), (extension, expected)) = both("task.fold-into", input);
    assert_eq!(written, expected);
    assert_eq!(stand_in, extension);
}

#[test]
fn task_get_answers_what_the_tasks_extension_answers() {
    let input = json!({ "project": PROJECT, "slug": SLUG });
    let ((stand_in, written), (extension, expected)) = both("task.get", input);
    assert_eq!(stand_in, extension);
    assert_eq!(written, expected);
    assert_eq!(written, canonical());
}

/// A commit's time keeps its trailing zeros in `task.history`'s JSON.
#[test]
fn history_writes_each_commit_time_with_every_digit_it_had() {
    let mut store = MemoryStore::new();
    rdm_core::ops::project::create_project(&mut store, PROJECT, "Demo").unwrap();
    store.commit().unwrap();
    for (at, text) in [
        ("2026-07-01T14:30:05.120Z", canonical()),
        (
            "2026-07-01T14:40:05.123400Z",
            canonical().replace("0123abc", "4567def"),
        ),
    ] {
        store.set_next_commit_time(at.parse().unwrap());
        store.write(&path(), text).unwrap();
        store.commit().unwrap();
    }
    let mut host = host();
    let history = TopLevel::new(&mut host, &mut store, CallContext::new(None))
        .call("task.history", json!({ "project": PROJECT, "slug": SLUG }))
        .unwrap();
    let times: Vec<&Value> = history
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| &entry["committed_at"])
        .collect();
    assert_eq!(
        times,
        ["2026-07-01T14:30:05.120Z", "2026-07-01T14:40:05.123400Z"]
    );
}
