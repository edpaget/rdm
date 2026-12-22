//! Requests that overlap on one plan repo: what a reader sees of a call that
//! fails. Where the requests must overlap, they stop at a latch the test
//! opens ([`Gate`]).

mod support;

use std::sync::Arc;

use serde_json::{Value, json};

use support::ext::{Gate, Latch};
use support::host_with;
use support::server::Server;

/// A server with the `gate` extension, and its latch.
async fn gated() -> (Server, Arc<Latch>) {
    let latch = Arc::new(Latch::default());
    let gate = latch.clone();
    let host = host_with(move || vec![Box::new(Gate(gate.clone()))]);
    (Server::start(host).await, latch)
}

/// The status and body of `GET` of note `slug`.
async fn note(server: &Server, slug: &str) -> (u16, String) {
    let path = format!("/projects/demo/docs/note/{slug}");
    let response = server.get(&path, "application/json").await;
    (response.status().as_u16(), response.text().await.unwrap())
}

/// Sends `POST` of `body` to `path` and does not wait for the answer.
fn send(server: &Server, path: &str, body: Value) -> tokio::task::JoinHandle<(u16, String)> {
    let request = server
        .request(reqwest::Method::POST, path)
        .header("accept", "application/json")
        .json(&body);
    tokio::spawn(async move {
        let response = request.send().await.unwrap();
        (response.status().as_u16(), response.text().await.unwrap())
    })
}

/// The call writes two documents in one flush and the second cannot be
/// written: its directory is a file.
#[tokio::test]
async fn a_reader_never_sees_a_note_whose_call_failed_in_the_flush() {
    let (server, _latch) = gated().await;
    let in_the_way = server.dir.path().join("projects/demo/sections/x");
    std::fs::create_dir_all(in_the_way.parent().unwrap()).unwrap();
    std::fs::write(&in_the_way, "in the way").unwrap();

    let create = json!({ "slug": "x", "title": "X" });
    let created = server.post("/x/notes/projects/demo/notes", &create).await;
    assert!(created.status().is_server_error(), "{created:?}");
    let (status, body) = note(&server, "x").await;
    assert_eq!(status, 404, "{body}");
    assert_eq!(server.staged(), Vec::<String>::new());
    assert_eq!(server.dirty(), ["projects/demo/sections/x"]);

    // It is safe to repeat once the cause is gone.
    std::fs::remove_file(&in_the_way).unwrap();
    let created = server.post("/x/notes/projects/demo/notes", &create).await;
    assert_eq!(created.status(), 201);
    assert_eq!(note(&server, "x").await.0, 200);
}

/// What a call stages is its own until it is committed, and gone when it
/// fails.
#[tokio::test]
async fn a_reader_never_sees_a_note_whose_call_is_then_refused() {
    let (server, latch) = gated().await;
    let call = send(
        &server,
        "/ops/gate.put-then-fail",
        json!({ "project": "demo", "slug": "x" }),
    );
    latch.parked(1).await;
    assert_eq!(note(&server, "x").await.0, 404, "staged, not committed");
    latch.open();
    let (status, body) = call.await.unwrap();
    assert_eq!(status, 400, "{body}");
    assert_eq!(note(&server, "x").await.0, 404);
    assert_eq!(server.dirty(), Vec::<String>::new());
}
