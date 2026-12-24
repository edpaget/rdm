//! An executable extension can call host methods while handling a host
//! request, over the same pipe: during `op/call` and during `event`,
//! nested through other extensions, built-in and executable, with the same
//! re-entry and poison rules as a built-in.

#[path = "../../rdm-git/src/git_test_support.rs"]
mod git_test_support;
mod support;

use std::sync::{Arc, Barrier};
use std::time::{Duration, Instant};

use git_test_support::git;
use rdm_devtools::ext_fixture::{NestedCall, Scenario};
use rdm_host::{
    EventDetail, EventName, ExecutableExtension, Extension, ExtensionHost, HistoryIndex,
    LastChanges, Ports, Warning,
};
use rdm_kernel::Store;
use rdm_kernel::commit_log::{CommitLog, LoggedCommit};
use rdm_store_git::{GitCommitLog, GitStore};
use serde_json::{Value, json};

use support::ext::{
    CountingStore, Helper, call, context, err_code, fixture_copy, kinds, outcome, same, scenario,
    starts, store, widgets,
};

fn helper() -> Vec<Box<dyn Extension>> {
    vec![Box::new(Helper)]
}

#[test]
fn during_op_call_the_child_calls_host_methods_and_operations() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("log");
    let outcomes = same(
        dir.path(),
        &scenario("fx", &log),
        helper,
        &[
            // host/call into the kernel's operation and into a built-in.
            call(
                "fx.nested",
                json!({ "op": "doc.list", "input": { "project": "p", "tags": ["x"] } }),
            ),
            call("fx.nested", json!({ "op": "helper.read", "input": {} })),
            // host/get, host/list and the rest of the reads.
            call(
                "fx.probe",
                json!({
                    "project": "p",
                    "doc": "widget/a",
                    "path": "projects/p/widgets/a.md",
                    "rev": "HEAD",
                    "checkout": "/x"
                }),
            ),
            // host/put, then a nested built-in's write in the same call.
            call(
                "fx.write",
                json!({ "action": "put", "id": "n", "title": "New" }),
            ),
            call(
                "fx.nested",
                json!({
                    "op": "helper.call",
                    "input": {
                        "op": "doc.get",
                        "input": { "project": "p", "kind": "widget", "id": "n" }
                    }
                }),
            ),
        ],
        false,
    );
    let listed = outcomes[0]["ok"]["ok"].as_array().unwrap();
    let ids: Vec<&str> = listed
        .iter()
        .map(|doc| doc["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["a"]);
    assert_eq!(outcomes[1]["ok"], json!({ "ok": {} }));
    let probe = &outcomes[2]["ok"];
    assert_eq!(
        probe["get"]["ok"]
            .as_str()
            .map(|text| text.contains("title: A")),
        Some(true)
    );
    assert_eq!(probe["list"]["ok"].as_array().map(Vec::len), Some(1));
    assert_eq!(outcomes[4]["ok"]["ok"]["body"], "Widget New.\n");
}

#[test]
fn an_executables_writes_and_a_nested_built_ins_join_one_changeset() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("log");
    let kinds = kinds();
    let exe = fixture_copy(dir.path(), "fx", &scenario("fx", &log));
    let mut host = ExtensionHost::builder(&kinds)
        .extension(Box::new(ExecutableExtension::new(&exe)))
        .extension(Box::new(rdm_devtools::ext_fixture::ScenarioExtension::new(
            Scenario::new("other"),
        )))
        .build();
    let mut store = CountingStore::new(store());

    let result = host.call(
        Ports::new(&mut store, context()),
        "fx.nested",
        json!({
            "op": "other.store-write",
            "input": { "id": "s" }
        }),
    );
    assert_eq!(outcome(&result)["ok"], json!({ "ok": {} }));
    let result = host.call(
        Ports::new(&mut store, context()),
        "fx.store-write",
        json!({ "id": "t" }),
    );
    assert!(result.is_ok(), "{result:?}");

    assert_eq!(store.commits, 2, "each top-level call is flushed once");
    let files = support::ext::dump(&store.inner);
    for path in [
        "projects/p/widgets/s.md",
        "notes/s.txt",
        "projects/p/widgets/t.md",
        "notes/t.txt",
    ] {
        assert!(files.contains_key(path), "{path} was flushed");
    }
}

#[test]
fn an_executable_calls_a_second_executable_over_its_own_pipe() {
    let dir = tempfile::tempdir().unwrap();
    let (log_a, log_b) = (dir.path().join("log-a"), dir.path().join("log-b"));
    let kinds = kinds();
    let a = fixture_copy(dir.path(), "fx", &scenario("fx", &log_a));
    let b = fixture_copy(dir.path(), "fx-b", &scenario("fx-b", &log_b));
    let mut host = ExtensionHost::builder(&kinds)
        .extension(Box::new(ExecutableExtension::new(&a)))
        .extension(Box::new(ExecutableExtension::new(&b)))
        .build();
    let mut store = CountingStore::new(store());

    let result = host.call(
        Ports::new(&mut store, context()),
        "fx.nested",
        json!({ "op": "fx-b.echo", "input": { "text": "deep" } }),
    );
    assert_eq!(
        outcome(&result)["ok"],
        json!({ "ok": { "text": "deep", "actor": "tester" } })
    );
    let result = host.call(
        Ports::new(&mut store, context()),
        "fx.nested",
        json!({ "op": "fx-b.write", "input": { "action": "put", "id": "w", "title": "W" } }),
    );
    assert_eq!(outcome(&result)["ok"], json!({ "ok": {} }));
    assert!(
        store
            .inner
            .exists(&rdm_kernel::RelPath::new("projects/p/widgets/w.md").unwrap())
    );
    assert_eq!(starts(&log_a).len(), 1);
    assert_eq!(starts(&log_b).len(), 1);
}

#[test]
fn re_entry_through_a_built_in_is_refused_as_for_a_built_in() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("log");
    let outcomes = same(
        dir.path(),
        &scenario("fx", &log),
        helper,
        &[call(
            "fx.nested",
            json!({
                "op": "helper.call",
                "input": { "op": "fx.echo", "input": { "text": "again" } }
            }),
        )],
        false,
    );
    assert_eq!(outcomes[0]["ok"]["err"]["code"], "host.reentrant");
}

#[test]
fn during_an_event_the_child_reads_and_calls_read_only_operations_only() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("log");
    let guard = Scenario {
        subscriptions: vec![widgets(EventName::Validate, EventDetail::Refs)],
        event_calls: vec![
            NestedCall {
                op: "doc.get".to_string(),
                input: json!({ "project": "p", "kind": "widget", "id": "n" }),
            },
            NestedCall {
                op: "helper.call".to_string(),
                input: json!({ "op": "helper.read", "input": {} }),
            },
        ],
        ..scenario("fx", &log)
    };
    let outcomes = same(
        dir.path(),
        &guard,
        || {
            let mut others = helper();
            others.push(Box::new(rdm_devtools::ext_fixture::ScenarioExtension::new(
                Scenario::new("other"),
            )));
            others
        },
        &[
            call(
                "other.write",
                json!({ "action": "put", "id": "n", "title": "New" }),
            ),
            call("fx.event-calls", json!({})),
        ],
        false,
    );
    assert!(outcomes[0]["ok"].is_object(), "{}", outcomes[0]);
    let calls = outcomes[1]["ok"].as_array().unwrap();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0]["event"], "validate");
    assert_eq!(
        calls[0]["ok"]["body"], "Widget New.\n",
        "the subscriber read the staged write with host/get"
    );
    assert_eq!(calls[1]["err"]["code"], "host.write-in-event");
}

#[test]
fn a_nested_call_that_wrote_and_failed_poisons_on_both_transports() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("log");
    let outcomes = same(
        dir.path(),
        &scenario("fx", &log),
        helper,
        &[call(
            "fx.nested",
            json!({ "op": "helper.write-then-fail", "input": {} }),
        )],
        false,
    );
    assert_eq!(err_code(&outcomes[0]), "host.nested-call-failed");
    let message: &Value = &outcomes[0]["err"]["message"];
    assert!(
        message
            .as_str()
            .is_some_and(|text| text.contains("helper.write-then-fail")),
        "{message}"
    );
}

#[test]
fn a_nested_calls_warning_crosses_the_executable_transport_once() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("log");
    let kinds = kinds();
    // The executable's echo calls a built-in's echo, which warns `inner`,
    // then warns `outer` itself.
    let exe = fixture_copy(
        dir.path(),
        "fx",
        &Scenario {
            op_calls: vec![NestedCall {
                op: "inner.echo".to_string(),
                input: json!({ "text": "nested" }),
            }],
            warnings: vec!["outer".to_string()],
            ..scenario("fx", &log)
        },
    );
    let mut host = ExtensionHost::builder(&kinds)
        .extension(Box::new(ExecutableExtension::new(&exe)))
        .extension(Box::new(rdm_devtools::ext_fixture::ScenarioExtension::new(
            Scenario {
                warnings: vec!["inner".to_string()],
                ..Scenario::new("inner")
            },
        )))
        .build();
    let mut store = CountingStore::new(store());

    let result = host
        .call(
            Ports::new(&mut store, context()),
            "fx.echo",
            json!({ "text": "hi" }),
        )
        .unwrap();
    assert_eq!(
        result.warnings,
        [
            Warning::new("inner.fixture-warning", "inner"),
            Warning::new("fx.fixture-warning", "outer"),
        ]
    );
}

#[test]
fn the_guard_checks_an_executables_nested_calls() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("log");
    let kinds = kinds();
    let exe = fixture_copy(dir.path(), "fx", &scenario("fx", &log));
    let mut host = ExtensionHost::builder(&kinds)
        .extension(Box::new(ExecutableExtension::new(&exe)))
        .extension(Box::new(rdm_devtools::ext_fixture::ScenarioExtension::new(
            Scenario::new("other"),
        )))
        .call_guard(|spec, input| {
            if spec.name == "other.store-write" && input["id"] == "secret" {
                Err("not for you".to_string())
            } else {
                Ok(())
            }
        })
        .build();
    let mut store = CountingStore::new(store());
    let before = support::ext::dump(&store.inner);

    // Reported by the caller, or passed on: refused either way, and nothing
    // written.
    let write = |id: &str, strict: bool| json!({ "op": "other.store-write", "input": { "id": id }, "strict": strict });
    let ports = Ports::new(&mut store, context());
    let reported = outcome(&host.call(ports, "fx.nested", write("secret", false)));
    assert_eq!(reported["ok"]["err"]["code"], "host.call-not-served");
    let ports = Ports::new(&mut store, context());
    let passed_on = outcome(&host.call(ports, "fx.nested", write("secret", true)));
    assert_eq!(err_code(&passed_on), "host.call-not-served");
    store.assert_nothing_staged();
    assert_eq!(support::ext::dump(&store.inner), before);

    let ports = Ports::new(&mut store, context());
    let served = outcome(&host.call(ports, "fx.nested", write("open", true)));
    assert_eq!(served["ok"], json!({ "ok": {} }));
}

/// A git log whose walk waits until the test meets it.
struct HeldLog(GitCommitLog, Arc<Barrier>);

impl CommitLog for HeldLog {
    fn head(&self) -> rdm_kernel::Result<Option<String>> {
        self.0.head()
    }
    fn is_ancestor(&self, ancestor: &str, descendant: &str) -> rdm_kernel::Result<bool> {
        self.0.is_ancestor(ancestor, descendant)
    }
    fn commits(&self, head: &str, since: Option<&str>) -> rdm_kernel::Result<Vec<LoggedCommit>> {
        self.1.wait();
        self.0.commits(head, since)
    }
    fn content_id(&self, text: &str) -> rdm_kernel::Result<String> {
        self.0.content_id(text)
    }
}

/// The one repo and the one index are asked by the fixture as a built-in and
/// as an executable, about each document and one that was never made.
#[test]
fn both_transports_answer_last_changes_alike() {
    let dir = tempfile::tempdir().unwrap();
    let plan = dir.path().join("plan");
    std::fs::create_dir_all(plan.join("projects/p/widgets")).unwrap();
    let widget = |id: &str, text: &str| {
        std::fs::write(plan.join(format!("projects/p/widgets/{id}.md")), text).unwrap();
    };
    git(&plan, &["init", "-b", "main"]);
    widget("a", "---\ntitle: A\n---\n");
    widget("b", "---\ntitle: B\n---\n");
    git(&plan, &["add", "-A"]);
    git(&plan, &["commit", "-m", "make: a and b"]);
    let head = git(&plan, &["rev-parse", "HEAD"]).stdout;
    let head = String::from_utf8(head).unwrap().trim().to_string();
    widget("b", "---\ntitle: Edited\n---\n");
    widget("new", "---\ntitle: New\n---\n");

    let kinds = kinds();
    let fixture = scenario("fx", &dir.path().join("log"));
    let exe = fixture_copy(dir.path(), "fx", &fixture);
    let built_in = rdm_devtools::ext_fixture::ScenarioExtension::new(fixture);
    let mut hosts = [
        Box::new(built_in) as Box<dyn Extension>,
        Box::new(ExecutableExtension::new(&exe)),
    ]
    .map(|extension| ExtensionHost::builder(&kinds).extension(extension).build());
    let mut store = GitStore::new(&plan).unwrap();
    let mut ask = |index: Option<&HistoryIndex>, id: &str| {
        let answers = hosts.each_mut().map(|host| {
            let mut ports = Ports::new(&mut store, context());
            if let Some(index) = index {
                ports = ports.with_history(index);
            }
            let input = json!({
                "project": "p",
                "doc": format!("widget/{id}"),
                "path": "projects/p/widgets/a.md",
                "rev": "HEAD",
                "checkout": "/x"
            });
            let probe = host.call(ports, "fx.probe", input).unwrap().output;
            assert_eq!(
                probe["last_changes_invalid"]["err"]["code"],
                "host.invalid-doc-ref"
            );
            probe["last_changes"].clone()
        });
        assert_eq!(answers[0], answers[1], "the transports differ");
        let [answer, _] = answers;
        answer
    };

    assert_eq!(ask(None, "a"), json!({ "ok": { "state": "not-indexed" } }));

    let held = Arc::new(Barrier::new(2));
    let log = HeldLog(GitCommitLog::open(&plan).unwrap(), held.clone());
    let index = HistoryIndex::new(Arc::new(log));
    index.start();
    let reading = json!({ "ok": { "state": "reading" } });
    assert_eq!(ask(Some(&index), "a"), reading);
    held.wait();
    let by = Instant::now() + Duration::from_secs(30);
    let reader = GitStore::new(&plan).unwrap();
    while index.read(&reader, &[]).unwrap() == LastChanges::Reading {
        assert!(Instant::now() < by, "the walk never ended");
        std::thread::sleep(Duration::from_millis(1));
    }

    let never = json!({ "uncommitted": false });
    let committed = |id: &str| {
        let answer = ask(Some(&index), id);
        assert_eq!(answer["ok"]["state"], "known");
        assert_eq!(answer["ok"]["docs"][1], never, "one that was never made");
        answer["ok"]["docs"][0].clone()
    };
    let answers = ["a", "b", "new"].map(committed);
    assert_eq!(answers[0]["commit"]["sha"], *head);
    assert_eq!(answers[0]["commit"]["summary"], "make: a and b");
    assert_eq!(answers[0]["uncommitted"], false);
    assert_eq!(answers[1]["commit"], answers[0]["commit"]);
    assert_eq!(answers[1]["uncommitted"], true);
    assert_eq!(answers[2], json!({ "uncommitted": true }));
}
