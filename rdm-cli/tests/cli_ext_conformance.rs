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

use rdm_devtools::ext_fixture::{NestedCall, Scenario, SlotDoes, SlotScenario};
use rdm_host::{EventDetail, EventName, Subscription};
use serde_json::{Value, json};

use ext_fixture::{Fixture, acme, trust_acme};
use serve::Served;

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
