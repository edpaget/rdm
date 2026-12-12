//! An executable extension's operations and event subscriptions work
//! exactly as a built-in extension's do.
//!
//! Every scenario runs the same `ScenarioExtension` on two hosts over
//! identically seeded stores: once as a built-in, and once as an
//! executable (a copy of `rdm-devtools-ext-fixture` serving it over
//! stdio). The call outcomes, the flushed store contents and the events
//! the extension received must be equal.

mod support;

use std::path::Path;

use rdm_devtools::ext_fixture::{Scenario, ScenarioExtension};
use rdm_host::{EventDetail, EventName, Extension};
use serde_json::{Value, json};

use support::ext::{Step, call, err_code, none, same, scenario, widgets};

#[test]
fn echo_and_input_refused_before_running() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("log");
    let outcomes = same(
        dir.path(),
        &scenario("fx", &log),
        none,
        &[
            call("fx.echo", json!({ "text": "hi" })),
            call("fx.echo", json!({ "text": 3 })),
            call("fx.echo", json!({ "text": "hi", "extra": true })),
            call("fx.nope", json!({})),
        ],
        false,
    );
    assert_eq!(
        outcomes[0],
        json!({ "ok": { "text": "hi", "actor": "tester" }, "reports": [] })
    );
    assert_eq!(err_code(&outcomes[1]), "host.invalid-input");
    assert_eq!(err_code(&outcomes[2]), "host.invalid-input");
    assert_eq!(err_code(&outcomes[3]), "host.unknown-operation");
}

#[test]
fn bad_output_and_an_operation_failure() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("log");
    let outcomes = same(
        dir.path(),
        &scenario("fx", &log),
        none,
        &[call("fx.bad-output", json!({})), call("fx.fail", json!({}))],
        false,
    );
    assert_eq!(err_code(&outcomes[0]), "host.invalid-output");
    assert_eq!(
        outcomes[1]["err"],
        json!({
            "code": "fx.failed",
            "message": "the fixture fails on purpose",
            "class": "conflict"
        })
    );
}

#[test]
fn writes_through_the_document_methods_and_the_store_port() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("log");
    let outcomes = same(
        dir.path(),
        &scenario("fx", &log),
        none,
        &[
            call(
                "fx.write",
                json!({ "action": "put", "id": "n", "title": "New" }),
            ),
            call(
                "fx.write",
                json!({ "action": "put", "id": "a", "title": "A2" }),
            ),
            call("fx.write", json!({ "action": "delete", "id": "b" })),
            call("fx.write", json!({ "action": "delete", "id": "zz" })),
            call(
                "fx.write",
                json!({ "action": "relocate", "id": "n", "layout": "archive" }),
            ),
            call(
                "fx.write",
                json!({ "action": "relocate", "id": "a", "layout": "attic" }),
            ),
            call(
                "fx.write",
                json!({ "action": "put", "kind": "nope", "id": "x", "title": "X" }),
            ),
            call("fx.store-write", json!({ "id": "s" })),
        ],
        false,
    );
    assert!(outcomes[0]["ok"].is_object(), "{}", outcomes[0]);
    assert_eq!(err_code(&outcomes[3]), "host.document-not-found");
    assert_eq!(err_code(&outcomes[5]), "host.unknown-layout");
    assert_eq!(err_code(&outcomes[6]), "host.invalid-doc-ref");
    assert!(outcomes[7]["ok"].is_object(), "{}", outcomes[7]);
}

#[test]
fn every_read_host_method_without_a_workspace() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("log");
    let outcomes = same(
        dir.path(),
        &scenario("fx", &log),
        none,
        &[call("fx.probe", probe_input())],
        false,
    );
    let probe = &outcomes[0]["ok"];
    assert_eq!(
        probe["repos"]["source"]["rev_parse"]["err"]["code"],
        "host.no-repository"
    );
    assert_eq!(probe["head"], json!({ "ok": "mem-2" }));
    assert_eq!(probe["deadline"], json!(true));
}

#[test]
fn every_read_host_method_with_a_workspace() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("log");
    let outcomes = same(
        dir.path(),
        &scenario("fx", &log),
        none,
        &[call("fx.probe", probe_input())],
        true,
    );
    let probe = &outcomes[0]["ok"];
    let source = &probe["repos"]["source"];
    assert_eq!(
        source["read_binary"],
        json!({ "ok": { "entry": "blob", "base64": "iVBOR/8A" } })
    );
    assert_eq!(source["rev_parse_failing"]["err"]["code"], "host.kernel");
    assert_eq!(
        source["worktree_resolve_commit"]["err"]["code"],
        "host.kernel"
    );
    assert_eq!(
        probe["repos"]["checkout"]["item"],
        json!({ "ok": "widget/a" })
    );
    assert_eq!(probe["plan_location"]["path"], "/plans");
    assert!(
        probe["edges"]["ok"]
            .as_array()
            .is_some_and(|edges| edges.len() >= 3)
    );
    assert_eq!(probe["read_path_at_unknown"]["err"]["code"], "host.kernel");
}

fn probe_input() -> Value {
    json!({
        "project": "p",
        "doc": "widget/a",
        "path": "projects/p/widgets/a.md",
        "rev": "HEAD",
        "checkout": "/worktrees/t"
    })
}

/// The fixture `fx`, subscribed to every event for widgets with `detail`.
fn subscriber(log: &Path, detail: EventDetail) -> Scenario {
    Scenario {
        subscriptions: vec![
            widgets(EventName::PreWrite, detail),
            widgets(EventName::Validate, detail),
            widgets(EventName::PostWrite, detail),
            widgets(EventName::PostCommit, detail),
        ],
        ..scenario("fx", log)
    }
}

/// A second fixture, `other`, as a built-in on both hosts: it writes, and
/// subscribes to nothing.
fn other() -> Vec<Box<dyn Extension>> {
    vec![Box::new(ScenarioExtension::new(Scenario::new("other")))]
}

/// Events in both detail modes: a refusal on `pre-write` (another
/// extension's write) and on `validate` (the fixture's own), an accepted
/// write, `post-commit`, a gadget write that does not wake the fixture,
/// and `doc.list` from the kernel, which raises no event.
fn events_in(detail: EventDetail) {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("log");
    let outcomes = same(
        dir.path(),
        &subscriber(&log, detail),
        other,
        &[
            call(
                "other.write",
                json!({ "action": "put", "id": "f", "title": "forbidden" }),
            ),
            call(
                "fx.write",
                json!({ "action": "put", "id": "g", "title": "forbidden" }),
            ),
            call(
                "other.write",
                json!({ "action": "put", "id": "ok", "title": "Fine" }),
            ),
            call(
                "other.write",
                json!({ "action": "put", "kind": "gadget", "id": "h", "title": "H" }),
            ),
            call("doc.list", json!({ "project": "p", "kinds": ["widget"] })),
            Step::Committed(&["projects/p/widgets/ok.md", "projects/p/gadgets/h.md"]),
            call("fx.events", json!({})),
        ],
        false,
    );
    let refused_on = |outcome: &Value| {
        assert_eq!(err_code(outcome), "host.refused", "{outcome}");
        let message = outcome["err"]["message"].as_str().unwrap().to_string();
        if message.contains("on `pre-write`") {
            "pre-write"
        } else {
            "validate"
        }
    };
    // With references only, `pre-write` cannot see the new title (the
    // write is not staged yet), so the refusal comes on `validate`.
    let first = match detail {
        EventDetail::Refs => "validate",
        EventDetail::Full => "pre-write",
    };
    assert_eq!(refused_on(&outcomes[0]), first);
    assert_eq!(refused_on(&outcomes[1]), "validate");
    assert!(outcomes[2]["ok"].is_object(), "{}", outcomes[2]);
    assert!(outcomes[3]["ok"].is_object(), "{}", outcomes[3]);
    assert_eq!(outcomes[5], json!({ "committed": [] }));
    let events = outcomes[6]["ok"].as_array().unwrap();
    let names: Vec<&str> = events
        .iter()
        .map(|event| event["event"].as_str().unwrap())
        .collect();
    let mut expected = vec!["pre-write"];
    if detail == EventDetail::Refs {
        expected.push("validate");
    }
    expected.extend([
        "validate",
        "pre-write",
        "validate",
        "post-write",
        "post-commit",
    ]);
    assert_eq!(
        names, expected,
        "the gadget write and doc.list woke nothing"
    );
    assert!(
        events
            .iter()
            .flat_map(|event| event["changes"].as_array().unwrap())
            .all(|change| change["kind"] == "widget")
    );
}

#[test]
fn events_with_references_only() {
    events_in(EventDetail::Refs);
}

#[test]
fn events_with_full_documents() {
    events_in(EventDetail::Full);
}

#[test]
fn a_failing_post_write_is_reported_and_undoes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("log");
    let outcomes = same(
        dir.path(),
        &Scenario {
            fail_post_write: true,
            ..subscriber(&log, EventDetail::Refs)
        },
        other,
        &[
            call(
                "other.write",
                json!({ "action": "put", "id": "n", "title": "New" }),
            ),
            Step::Committed(&["projects/p/widgets/n.md"]),
        ],
        false,
    );
    let reports = outcomes[0]["reports"].as_array().unwrap();
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0]["failure"]["code"], "fx.post-write-failed");
}
