//! The HTML and HAL routes answer from the host's operations: a roadmap's
//! status is the one `roadmap.show` computes, and the list pages count
//! open reviews through `review.counts`.
//!
//! The server runs over a real git-backed plan repo, seeded through `/ops`.

mod support;

use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;

use rdm_kernel::session::SessionId;
use rdm_kernel::store::{Store, VersionedStore};
use rdm_server::state::AppState;
use rdm_store_git::GitStore;
use reqwest::Client;
use serde_json::{Value, json};
use tempfile::TempDir;

/// A committed git plan repo with project `demo`, and a server over it
/// pinned to its own changeset.
async fn spawn() -> (TempDir, SocketAddr, Client) {
    let dir = TempDir::new().unwrap();
    let mut store = GitStore::init(dir.path()).unwrap();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "demo", "Demo").unwrap();
    Store::commit(&mut store).unwrap();
    store.commit_whole_tree("seed").unwrap();

    let state = AppState {
        host: support::host(),
        plan_root: dir.path().to_path_buf(),
        loopback_only: false,
        ..Default::default()
    }
    .with_store_factory(Arc::new(
        |root: &Path,
         changeset: Option<&SessionId>,
         kinds: &'static rdm_kernel::kind::KindRegistry| {
            let store = GitStore::new(root)
                .expect("temp dir must be a git repo")
                .with_kinds(kinds);
            Box::new(match changeset {
                Some(id) => store.with_session_id(id.clone()),
                None => store,
            }) as Box<dyn VersionedStore + Send + Sync>
        },
    ))
    .with_resolved_changeset(Some("route-operations".to_string()));

    let app = rdm_server::router::build_router(state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    (dir, addr, Client::new())
}

/// `POST /ops/{op}` of `input`, as actor `ed`: the output, after asserting
/// success.
async fn op(client: &Client, addr: SocketAddr, op: &str, input: Value) -> Value {
    let resp = client
        .post(format!("http://{addr}/ops/{op}"))
        .header("x-rdm-actor", "ed")
        .json(&input)
        .send()
        .await
        .unwrap();
    let status = resp.status();
    let body: Value = resp.json().await.unwrap();
    assert_eq!(status, 200, "{op}: {body}");
    body["output"].clone()
}

/// `GET path` as `accept`: the body text, after asserting a 200.
async fn get(client: &Client, addr: SocketAddr, path: &str, accept: &str) -> String {
    let resp = client
        .get(format!("http://{addr}{path}"))
        .header("accept", accept)
        .send()
        .await
        .unwrap();
    let status = resp.status();
    let text = resp.text().await.unwrap();
    assert_eq!(status, 200, "{path}: {text}");
    text
}

/// `GET path` as HAL+JSON.
async fn get_hal(client: &Client, addr: SocketAddr, path: &str) -> Value {
    serde_json::from_str(&get(client, addr, path, "application/hal+json").await).unwrap()
}

#[tokio::test]
async fn roadmap_list_and_detail_report_the_computed_status() {
    let (_dir, addr, client) = spawn().await;
    op(
        &client,
        addr,
        "roadmap.create",
        json!({ "project": "demo", "slug": "r", "title": "R" }),
    )
    .await;
    for slug in ["one", "two"] {
        op(
            &client,
            addr,
            "phase.create",
            json!({ "project": "demo", "roadmap": "r", "slug": slug, "title": slug }),
        )
        .await;
    }
    op(
        &client,
        addr,
        "phase.update",
        json!({ "project": "demo", "roadmap": "r", "stem": "phase-1-one", "status": "done" }),
    )
    .await;

    let computed = op(
        &client,
        addr,
        "roadmap.show",
        json!({ "project": "demo", "slug": "r" }),
    )
    .await["status"]
        .clone();
    assert_eq!(computed, "in-progress");

    let list = get_hal(&client, addr, "/projects/demo/roadmaps").await;
    let listed = &list["_embedded"]["roadmaps"][0];
    assert_eq!(listed["slug"], "r", "{list}");
    assert_eq!(listed["status"], computed, "{list}");
    let detail = get_hal(&client, addr, "/projects/demo/roadmaps/r").await;
    assert_eq!(detail["status"], computed, "{detail}");

    let page = get(&client, addr, "/projects/demo/roadmaps/r", "text/html").await;
    assert!(page.contains("badge-in-progress"), "{page}");
    let page = get(&client, addr, "/projects/demo/roadmaps", "text/html").await;
    assert!(page.contains("badge-in-progress"), "{page}");
}

#[tokio::test]
async fn list_pages_show_open_review_counts() {
    let (_dir, addr, client) = spawn().await;
    op(
        &client,
        addr,
        "roadmap.create",
        json!({ "project": "demo", "slug": "r", "title": "R" }),
    )
    .await;
    op(
        &client,
        addr,
        "task.create",
        json!({ "project": "demo", "slug": "t", "title": "T" }),
    )
    .await;
    op(&client, addr, "repo.commit", json!({ "message": "items" })).await;
    for on in ["roadmap/r", "task/t"] {
        let review = op(
            &client,
            addr,
            "review.start",
            json!({ "project": "demo", "on": on }),
        )
        .await;
        let id = review["id"].as_str().unwrap().to_string();
        for body in ["First.", "Second."] {
            op(
                &client,
                addr,
                "review.comment",
                json!({ "project": "demo", "review_id": id, "body": body }),
            )
            .await;
        }
        op(
            &client,
            addr,
            "review.submit",
            json!({ "project": "demo", "review_id": id, "verdict": "request-changes" }),
        )
        .await;
    }

    let page = get(&client, addr, "/projects/demo/roadmaps", "text/html").await;
    assert!(
        page.contains(r#"<a href="/projects/demo/roadmaps/r#reviews">1 open (2 comments)</a>"#),
        "{page}"
    );
    let page = get(&client, addr, "/projects/demo/tasks", "text/html").await;
    assert!(
        page.contains(r#"<a href="/projects/demo/tasks/t#reviews">1 open (2 comments)</a>"#),
        "{page}"
    );
}
