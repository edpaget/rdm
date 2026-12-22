//! What requests see of a project's edges while the server keeps them
//! between requests.

mod support;

use std::sync::Arc;

use serde_json::{Value, json};

use support::ext::{Gate, Latch};
use support::host_with;
use support::server::Server;

/// The edges of `demo` as `source -> target`, from the output of an
/// operation.
fn edges(output: &Value) -> Vec<String> {
    let edges = output.as_array().unwrap().iter();
    edges
        .map(|edge| {
            let end = |key: &str| edge[key].as_str().unwrap().to_string();
            format!("{} -> {}", end("source"), end("target"))
        })
        .collect()
}

/// What `edge.list` answers now.
async fn listed(server: &Server) -> Vec<String> {
    let project = json!({ "project": "demo" });
    let answer = server.post("/ops/edge.list", &project).await;
    assert_eq!(answer.status(), 200);
    edges(&answer.json::<Value>().await.unwrap()["output"])
}

#[tokio::test]
async fn a_mutating_call_sees_its_own_edge_and_a_concurrent_request_does_not() {
    let latch = Arc::new(Latch::default());
    let gate = latch.clone();
    let host = host_with(move || vec![Box::new(Gate(gate.clone()))]);
    let server = Server::start(host).await;
    for note in [
        json!({ "project": "demo", "slug": "a", "title": "A" }),
        json!({ "project": "demo", "slug": "b", "title": "B", "follows": "a" }),
    ] {
        assert_eq!(server.post("/ops/note.create", &note).await.status(), 200);
    }
    let before = ["note/b -> rdm:note/a"];
    assert_eq!(listed(&server).await, before);

    let input = json!({ "project": "demo", "slug": "c", "follows": "b" });
    let request = server
        .request(reqwest::Method::POST, "/ops/gate.put-then-edges")
        .json(&input);
    let call = tokio::spawn(async move { request.send().await.unwrap() });
    latch.parked(1).await;
    // The call has staged its note and read the edges.
    assert_eq!(listed(&server).await, before);
    latch.open();
    let answer = call.await.unwrap();
    assert_eq!(answer.status(), 200);
    let after = ["note/b -> rdm:note/a", "note/c -> rdm:note/b"];
    let answer: Value = answer.json().await.unwrap();
    assert_eq!(edges(&answer["output"]), after);
    assert_eq!(listed(&server).await, after);
}
