//! One trusted executable extension that contributes everything the
//! extension protocol has a place for — operations, fields, event
//! subscribers, routes, slots, pages and assets — driven through the real
//! `rdm` and `rdm serve`.
//!
//! Each contribution's own cases are in `cli_ext`, `cli_generated` and
//! `cli_serve_ops`; the tests here are of the host calls a page makes, of
//! the event subscribers, and of what holds when one extension does it all.
//!
//! Every process has its own `HOME` and XDG directories ([`Fixture`]).

#![cfg(unix)]

#[path = "support/ext_fixture.rs"]
mod ext_fixture;
#[path = "common/sandbox.rs"]
mod sandbox;
#[path = "support/serve.rs"]
mod serve;

use assert_cmd::assert::Assert;
use predicates::prelude::*;
use predicates::str::contains;
use rdm_devtools::ext_fixture::{NestedCall, Scenario, SlotDoes, SlotScenario};
use rdm_host::{EventDetail, EventName, Subscription};
use serde_json::{Value, json};

use ext_fixture::{Fixture, acme, trust_acme};
use serve::{Response, Served};

/// The extension `acme-dag` with every contribution type: [`acme`]'s fields,
/// routes, pages and their assets, a fragment that says what it was sent and
/// one that reads the link graph, and a subscriber to each event of a task's
/// write.
fn conforming() -> Scenario {
    let subscribe = |event: EventName| Subscription {
        event,
        kinds: vec!["task".to_string()],
        detail: EventDetail::Full,
    };
    Scenario {
        routes: true,
        pages: true,
        slots: vec![
            SlotScenario::new("task.aside", SlotDoes::Html("beside".to_string())),
            SlotScenario::new(
                "roadmap.header",
                SlotDoes::Calls(NestedCall {
                    op: "edge.list".to_string(),
                    input: json!({ "project": "p" }),
                }),
            ),
        ],
        subscriptions: vec![
            subscribe(EventName::PreWrite),
            subscribe(EventName::Validate),
            subscribe(EventName::PostWrite),
        ],
        ..acme()
    }
}

/// Has the trusted extension give `field` of task `t` the value `value`.
fn set_field(fx: &Fixture, field: &str, value: Value) {
    let input = json!({ "project": "p", "doc": "task/t", "field": field, "value": value });
    let input = input.to_string();
    fx.run_ok(&["op", "call", "acme-dag.set-field", "--input", &input]);
}

/// An operation reads the edges its extension's field makes, and so do a page
/// and a fragment while they are built.
#[test]
fn an_operation_a_page_and_a_slot_read_the_link_graph_through_the_host() {
    let fx = Fixture::new();
    trust_acme(&fx, conforming());
    set_field(&fx, "acme_blocks", json!(["rdm:phase/r/one"]));

    let nested = json!({ "op": "edge.list", "input": { "project": "p", "rel": "blocks" } });
    let listed = fx.run_json(&[
        "op",
        "call",
        "acme-dag.nested",
        "--input",
        &nested.to_string(),
    ]);
    let edges = listed["ok"].as_array().unwrap();
    assert_eq!(edges.len(), 1, "{listed}");
    assert_eq!(edges[0]["source"], "task/t", "{listed}");
    assert_eq!(edges[0]["rel"], "blocks", "{listed}");
    assert_eq!(edges[0]["target"], "rdm:phase/r/one", "{listed}");

    let served = Served::start(&fx, &[]);
    let board = served.get("/x/acme-dag/projects/p/board", "text/html");
    assert_eq!(board.status, 200, "{}", board.body);
    let edge = "<li>task/t blocks rdm:phase/r/one</li>";
    assert!(board.body.contains(edge), "{}", board.body);

    // Answered only once the call the fragment makes has succeeded.
    served.page_with("acme-dag", "/projects/p/roadmaps/r", "<p>called</p>");
}

/// Has the trusted extension create task `slug` titled `title` through the
/// host, as `rdm op call acme-dag.nested`: an extension on the call stack is
/// sent `validate` and `post-write`, but no `pre-write`, of its own writes.
fn create_through_acme(fx: &Fixture, slug: &str, title: &str) -> Assert {
    let task = json!({ "project": "p", "slug": slug, "title": title });
    let input = json!({ "op": "task.create", "input": task }).to_string();
    fx.rdm()
        .args(["op", "call", "acme-dag.nested", "--input", &input])
        .assert()
}

/// `rdm task show <slug>`.
fn show_task(fx: &Fixture, slug: &str) -> Assert {
    fx.rdm()
        .args(["task", "show", slug, "--project", "p"])
        .assert()
}

/// `POST /ops/task.create` of task `slug` titled `title`.
fn post_task(served: &Served, slug: &str, title: &str) -> Response {
    let task = json!({ "project": "p", "slug": slug, "title": title });
    served.post("/ops/task.create", &task)
}

/// The status `POST /ops/task.show` answers for task `slug`.
fn shown(served: &Served, slug: &str) -> u16 {
    let task = json!({ "project": "p", "slug": slug });
    served.post("/ops/task.show", &task).status
}

/// Calls `acme-dag.echo`, which has 60 s, so the executable is running when
/// an event with a deadline of 10 s reaches it.
fn warm(served: &Served) {
    let up = served.post("/ops/acme-dag.echo", &json!({ "text": "up" }));
    assert_eq!(up.status, 200, "{}", up.body);
}

#[test]
fn a_pre_write_refusal_and_a_post_write_delivery_over_http() {
    let fx = Fixture::new();
    trust_acme(&fx, conforming());
    let served = Served::start(&fx, &[]);
    warm(&served);
    let events = || {
        let answer = served.post("/ops/acme-dag.events", &json!({}));
        assert_eq!(answer.status, 200, "{}", answer.body);
        answer.json()["output"].as_array().unwrap().clone()
    };
    let names = |events: &[Value]| -> Vec<String> {
        events
            .iter()
            .map(|event| event["event"].as_str().unwrap().to_string())
            .collect()
    };

    let refused = post_task(&served, "no", "forbidden");
    assert_eq!(refused.status, 409, "{}", refused.body);
    for part in ["pre-write", "may not be titled"] {
        assert!(refused.body.contains(part), "{}", refused.body);
    }
    assert_eq!(shown(&served, "no"), 404);
    assert_eq!(names(&events()), ["pre-write"]);

    let created = post_task(&served, "fine", "Fine");
    assert_eq!(created.status, 200, "{}", created.body);
    let events = events();
    assert_eq!(
        names(&events),
        ["pre-write", "pre-write", "validate", "post-write"]
    );
    let written = &events[3];
    assert_eq!(written["operation"], "task.create", "{written}");
    let changes = written["changes"].as_array().unwrap();
    assert_eq!(changes.len(), 1, "{written}");
    assert_eq!(changes[0]["kind"], "task", "{written}");
    assert_eq!(changes[0]["id"], "fine", "{written}");
    assert_eq!(changes[0]["delta"]["action"], "created", "{written}");
}

#[test]
fn a_validate_refusal_through_the_cli_writes_nothing() {
    let fx = Fixture::new();
    trust_acme(&fx, conforming());
    create_through_acme(&fx, "no", "forbidden")
        .failure()
        .stderr(contains("validate").and(contains("may not be titled")));
    show_task(&fx, "no").failure();

    create_through_acme(&fx, "fine", "Fine").success();
    show_task(&fx, "fine").success();
}

#[test]
fn a_failed_post_write_is_a_warning_and_undoes_nothing() {
    let fx = Fixture::new();
    let failing = Scenario {
        fail_post_write: true,
        ..conforming()
    };
    trust_acme(&fx, failing);
    let created = create_through_acme(&fx, "fine", "Fine").success();
    let stderr = String::from_utf8_lossy(&created.get_output().stderr).into_owned();
    let warned = stderr
        .lines()
        .any(|line| line.starts_with("warning:") && line.contains("fails post-write on purpose"));
    assert!(warned, "{stderr}");
    show_task(&fx, "fine").success();
}
