//! `link.resolve-text`: every `rdm:` link of a set of texts resolved, in
//! order, each document link with its target and that target's status.

use rdm_host::{CallContext, ExtensionHost, Ports};
use rdm_kernel::store::{MemoryStore, Store};
use serde_json::{Value, json};

const PROJECT: &str = "demo";

fn host() -> ExtensionHost<'static> {
    let host = ExtensionHost::builder(rdm_core::vocabulary::base_registry())
        .extension(Box::new(rdm_ext_tasks::TasksExtension::new()))
        .extension(Box::new(rdm_ext_roadmaps::RoadmapsExtension::new()))
        .extension(Box::new(rdm_ext_links::LinksExtension::new()))
        .build();
    assert!(host.refusals().is_empty(), "{:?}", host.refusals());
    host
}

/// `op` on `input` as one top-level call, committed.
fn call(store: &mut MemoryStore, op: &str, mut input: Value) -> Value {
    input["project"] = json!(PROJECT);
    let context = CallContext::new(None);
    let output = host()
        .call(Ports::new(store, &context), op, input)
        .unwrap_or_else(|err| panic!("{op}: {err}"))
        .output;
    store.commit().unwrap();
    output
}

/// A project with task `done-task` (done) and roadmap `r` with phase `one`.
fn seeded() -> MemoryStore {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, PROJECT, "Demo").unwrap();
    store.commit().unwrap();
    call(
        &mut store,
        "task.create",
        json!({ "slug": "done-task", "title": "Done" }),
    );
    call(
        &mut store,
        "task.update",
        json!({ "slug": "done-task", "status": "done" }),
    );
    call(
        &mut store,
        "roadmap.create",
        json!({ "slug": "r", "title": "R" }),
    );
    call(
        &mut store,
        "phase.create",
        json!({ "roadmap": "r", "slug": "one", "title": "One" }),
    );
    store
}

/// The links `link.resolve-text` finds in each of `texts`.
fn resolve(store: &mut MemoryStore, texts: Value) -> Vec<Vec<Value>> {
    let out = call(store, "link.resolve-text", json!({ "texts": texts }));
    out.as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["links"].as_array().unwrap().clone())
        .collect()
}

#[test]
fn every_link_resolves_in_order_with_its_target_and_status() {
    let mut store = seeded();
    let text = "See [p](rdm:phase/r/1), [t](rdm:task/done-task), [gone](rdm:task/nope) \
                and [again](rdm:task/done-task).";
    let found = resolve(
        &mut store,
        json!([{ "text": text }, { "text": "No links." }]),
    );
    assert_eq!(found.len(), 2);
    assert!(found[1].is_empty());
    let links = &found[0];
    assert_eq!(links.len(), 4, "{links:?}");
    let starts: Vec<u64> = links.iter().map(|l| l["start"].as_u64().unwrap()).collect();
    assert!(starts.windows(2).all(|w| w[0] < w[1]), "{starts:?}");
    for link in links {
        let (start, end) = (
            link["start"].as_u64().unwrap() as usize,
            link["end"].as_u64().unwrap() as usize,
        );
        assert!(text[start..end].contains("rdm:"), "{link}");
    }
    assert_eq!(links[0]["target"], "phase/r/1", "{}", links[0]);
    assert_eq!(links[0]["resolved"]["exists"], true);
    assert_eq!(links[0]["status"], "not-started");
    assert_eq!(links[1]["uri"], "rdm:task/done-task");
    assert_eq!(links[1]["status"], "done", "{}", links[1]);
    assert!(
        links[1]["item_path"]
            .as_str()
            .unwrap()
            .ends_with("done-task.md")
    );
    assert_eq!(links[2]["resolved"]["exists"], false, "{}", links[2]);
    assert!(links[2].get("status").is_none());
    assert_eq!(links[3]["status"], "done");
}

#[test]
fn a_code_link_defaults_to_the_texts_commit() {
    let mut store = seeded();
    let found = resolve(
        &mut store,
        json!([
            { "text": "[c](rdm:src/a.rs)", "commit": "abc1234" },
            { "text": "[c](rdm:src/a.rs)" },
            { "text": "[c](rdm:src/a.rs@def5678)", "commit": "abc1234" },
        ]),
    );
    assert_eq!(found[0][0]["resolved"]["kind"], "code");
    assert_eq!(found[0][0]["resolved"]["rev"], "abc1234", "{:?}", found[0]);
    assert!(
        found[1][0]["resolved"].get("rev").is_none() || found[1][0]["resolved"]["rev"].is_null()
    );
    assert_eq!(found[2][0]["resolved"]["rev"], "def5678");
}

#[test]
fn a_malformed_link_is_broken() {
    let mut store = seeded();
    let found = resolve(&mut store, json!([{ "text": "Bad [x](rdm:nope/x) link." }]));
    let link = &found[0][0];
    assert_eq!(link["resolved"]["kind"], "broken", "{link}");
    assert!(
        link["resolved"]["reason"]
            .as_str()
            .is_some_and(|r| !r.is_empty())
    );
    assert_eq!(link["uri"], "rdm:nope/x");
}
