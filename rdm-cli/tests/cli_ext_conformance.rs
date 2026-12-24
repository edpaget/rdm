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

use std::time::{Duration, Instant};
use std::{fs, slice, thread};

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

/// Gives task `t` a value in both of the extension's fields for tasks.
fn set_both_fields(fx: &Fixture) {
    set_field(fx, "acme_blocks", json!(["rdm:phase/r/one"]));
    set_field(fx, "acme_weight", json!(3));
}

/// The links of `page`'s navigation to extensions' pages, or nothing when it
/// has none.
fn extension_nav(page: &str) -> &str {
    let Some((_, nav)) = page.split_once("<nav class=\"ext-nav\"") else {
        return "";
    };
    nav.split_once("</nav>").expect("the navigation ends").0
}

#[test]
fn a_trusted_extension_adds_its_field_fragment_and_page_and_refuses_a_write() {
    let fx = Fixture::new();
    trust_acme(&fx, conforming());
    set_both_fields(&fx);

    let show = ["task", "show", "t", "--project", "p", "--format"];
    let human = fx.run_ok(&[&show[..], &["human"]].concat());
    for part in [
        "acme_blocks (acme-dag)",
        "rdm:phase/r/one",
        "acme_weight (acme-dag)",
    ] {
        assert!(human.contains(part), "no {part}: {human}");
    }
    let contributed = json!([
        { "extension": "acme-dag", "field": "acme_blocks", "value": ["rdm:phase/r/one"] },
        { "extension": "acme-dag", "field": "acme_weight", "value": 3 },
    ]);
    let json = fx.run_json(&[&show[..], &["json"]].concat());
    assert_eq!(json["contributed"], contributed, "{json}");

    let served = Served::start(&fx, &[]);
    let task = "/projects/p/tasks/t";
    let hal = served.get(task, "application/hal+json");
    assert_eq!(hal.status, 200, "{}", hal.body);
    assert_eq!(hal.json()["contributed"], contributed, "{}", hal.body);

    let fragment = "<p>beside [task.aside p task/t -]</p>";
    let page = served.page_with("acme-dag", task, fragment);
    let nav = extension_nav(&page);
    for href in ["/x/acme-dag/board", "/x/acme-dag/projects/p/board"] {
        assert!(
            nav.contains(&format!("<a href=\"{href}\"")),
            "{href}: {page}"
        );
        let own = served.get(href, "text/html");
        assert_eq!(own.status, 200, "{href}: {}", own.body);
        assert!(own.body.contains("<h1>Board of "), "{href}: {}", own.body);
    }

    let refused = post_task(&served, "no", "forbidden");
    assert_eq!(refused.status, 409, "{}", refused.body);
    assert_eq!(shown(&served, "no"), 404);
}

/// Without the extension its fields stay in the file, and everything that
/// answers what refers to a document still names the task whose field does.
#[test]
fn an_uninstalled_extension_leaves_its_fields_and_every_backlink_answer() {
    let fx = Fixture::new();
    trust_acme(&fx, conforming());
    set_both_fields(&fx);
    let file = fx.root.path().join("projects/p/tasks/t.md");
    let written = fs::read_to_string(&file).unwrap();
    for entry in ["acme_blocks:\n- rdm:phase/r/one\n", "acme_weight: 3\n"] {
        assert!(written.contains(entry), "no {entry}: {written}");
    }

    fx.run_ok(&["ext", "untrust", "acme-dag"]);
    let served = Served::start(&fx, &[]);

    let backlinks = fx.run_json(&[
        "backlinks",
        "phase/r/one",
        "--project",
        "p",
        "--format",
        "json",
    ]);
    assert_eq!(backlinks.as_array().unwrap().len(), 1, "{backlinks}");
    assert_eq!(backlinks[0]["document"], "task/t", "{backlinks}");
    let to_phase = json!({ "project": "p", "to": "phase/r/one" }).to_string();
    let edges = fx.run_json(&["op", "call", "edge.list", "--input", &to_phase]);
    // The roadmap's own list of its phases is the other edge to it.
    let of_t = |edge: &&Value| edge["source"] == "task/t";
    let of_t: Vec<_> = edges.as_array().unwrap().iter().filter(of_t).collect();
    assert_eq!(of_t.len(), 1, "{edges}");
    assert_eq!(of_t[0]["locator"]["path"], "acme_blocks[0]", "{edges}");
    for path in [
        "/projects/p/roadmaps/r/phases/one",
        "/projects/p/docs/phase/r/one",
    ] {
        let hal = served.get(path, "application/hal+json").json();
        let links = &hal["_links"]["rdm:backlink"];
        // One link is an object, several are an array.
        let links = links
            .as_array()
            .map_or(slice::from_ref(links), Vec::as_slice);
        let named = links
            .iter()
            .any(|link| link["href"] == "/projects/p/tasks/t");
        assert!(named, "{path}: {hal}");
        let page = served.get(path, "text/html").body;
        let (_, after) = page.split_once("<h2>Referenced by</h2>").expect(&page);
        let list = after.split_once("</ul>").expect(&page).0;
        assert!(
            list.contains("<a href=\"/projects/p/tasks/t\">"),
            "{path}: {page}"
        );
    }

    let page = served.get("/projects/p/tasks/t", "text/html");
    assert_eq!(page.status, 200, "{}", page.body);
    assert_eq!(extension_nav(&page.body), "", "{}", page.body);
    assert!(!page.body.contains("acme"), "{}", page.body);
    let board = served.get("/x/acme-dag/projects/p/board", "text/html");
    assert_eq!(board.status, 404, "{}", board.body);
    let created = post_task(&served, "no", "forbidden");
    assert_eq!(created.status, 200, "{}", created.body);
    assert_eq!(shown(&served, "no"), 200);
    assert_eq!(fs::read_to_string(&file).unwrap(), written);
}

/// `rdm serve` gives the executable the last commit of a document, and names
/// the one another process made in its next answer. A command's host keeps no
/// index of the history, and says so.
#[test]
fn a_served_extension_is_told_the_commit_another_process_made() {
    let fx = Fixture::new();
    trust_acme(&fx, acme());
    let ask = json!({
        "project": "p", "doc": "task/t", "path": "projects/p/tasks/t.md", "rev": "HEAD",
        "checkout": "/x",
    });
    let told = |output: &Value| output["last_changes"]["ok"].clone();

    let input = ask.to_string();
    let command = fx.run_json(&["op", "call", "acme-dag.probe", "--input", &input]);
    assert_eq!(told(&command), json!({ "state": "not-indexed" }));

    let served = Served::start(&fx, &[]);
    let next = || {
        let answer = served.post("/ops/acme-dag.probe", &ask);
        assert_eq!(answer.status, 200, "{}", answer.body);
        told(&answer.json()["output"])
    };
    let by = Instant::now() + Duration::from_secs(60);
    let seeded = loop {
        let answer = next();
        if answer["state"] != "reading" {
            break answer;
        }
        assert!(Instant::now() < by, "the walk never ended");
        thread::sleep(Duration::from_millis(10));
    };
    assert_eq!(seeded["state"], "known", "{seeded}");
    assert_eq!(seeded["docs"][0]["commit"]["summary"], "seed", "{seeded}");
    assert_eq!(seeded["docs"][0]["uncommitted"], false, "{seeded}");

    fx.run_ok(&[
        "task",
        "update",
        "t",
        "--title",
        "Other",
        "--no-edit",
        "--project",
        "p",
    ]);
    let edited = next();
    assert_eq!(edited["docs"][0]["commit"]["summary"], "seed", "{edited}");
    assert_eq!(edited["docs"][0]["uncommitted"], true, "{edited}");

    fx.run_ok(&["commit", "-m", "from a terminal"]);
    let committed = &next()["docs"][0];
    assert_eq!(committed["commit"]["summary"], "from a terminal");
    assert_eq!(committed["uncommitted"], false);
}
