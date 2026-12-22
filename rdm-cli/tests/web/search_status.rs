//! The search route's `status` filter is `search.query`'s: a status the
//! filtered kinds do not have is a 400 carrying the search extension's
//! refusal, and a valid one keeps only the hits in that status.

use crate::support;

use std::net::SocketAddr;

use reqwest::Client;
use serde_json::{Value, json};
use tempfile::TempDir;

/// A plan repo with project `demo`, and a server over it.
async fn spawn() -> (TempDir, SocketAddr, Client) {
    let dir = TempDir::new().unwrap();
    let mut store = rdm_store_fs::FsStore::new(dir.path());
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "demo", "Demo").unwrap();
    rdm_kernel::store::Store::commit(&mut store).unwrap();
    let state = rdm_server::state::AppState {
        host: support::host(),
        plan_root: dir.path().to_path_buf(),
        loopback_only: false,
        ..Default::default()
    };
    let app = rdm_server::router::build_router(state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    (dir, addr, Client::new())
}

/// Sends `method path` with JSON `body`, asserting a 2xx answer.
async fn write(client: &Client, addr: SocketAddr, method: &str, path: &str, body: Value) {
    let resp = client
        .request(method.parse().unwrap(), format!("http://{addr}{path}"))
        .header("accept", "application/hal+json")
        .json(&body)
        .send()
        .await
        .unwrap();
    let status = resp.status();
    assert!(
        status.is_success(),
        "{method} {path}: {status} {}",
        resp.text().await.unwrap()
    );
}

/// `GET /projects/demo/search?{query}`: the status and the JSON body.
async fn search(client: &Client, addr: SocketAddr, query: &str) -> (u16, Value) {
    let resp = client
        .get(format!("http://{addr}/projects/demo/search?{query}"))
        .header("accept", "application/hal+json")
        .send()
        .await
        .unwrap();
    (resp.status().as_u16(), resp.json().await.unwrap())
}

/// The refusal names what to change by its parameter, never as a CLI flag
/// or command.
#[tokio::test]
async fn a_status_on_a_kind_without_one_is_a_400_naming_the_parameters() {
    let (_dir, addr, client) = spawn().await;
    for (kind, remedy) in [
        ("roadmap", "remove `status` or change `type`"),
        ("review", "remove `status`, or list the reviews by `state`"),
    ] {
        let (status, body) = search(&client, addr, &format!("q=x&type={kind}&status=done")).await;
        assert_eq!(status, 400, "{body}");
        let detail = body["detail"].as_str().unwrap_or_default();
        assert!(detail.contains("do not have a status"), "{detail}");
        assert!(detail.contains(remedy), "{detail}");
        assert!(!detail.contains("--"), "{detail}");
    }
}

#[tokio::test]
async fn a_status_a_phase_does_not_have_is_a_400_listing_the_phase_statuses() {
    let (_dir, addr, client) = spawn().await;
    let (status, body) = search(&client, addr, "q=x&type=phase&status=open").await;
    assert_eq!(status, 400, "{body}");
    let detail = body["detail"].as_str().unwrap_or_default();
    for expected in [
        "not-started",
        "in-progress",
        "needs-review",
        "reviewed",
        "done",
        "blocked",
        "wont-fix",
    ] {
        assert!(detail.contains(expected), "{expected}: {detail}");
    }
}

#[tokio::test]
async fn a_valid_status_returns_only_matching_hits() {
    let (_dir, addr, client) = spawn().await;
    write(
        &client,
        addr,
        "POST",
        "/projects/demo/roadmaps",
        json!({ "slug": "gadgets", "title": "Gadgets" }),
    )
    .await;
    for (slug, status) in [
        ("widget-one", "in-progress"),
        ("widget-two", "done"),
        ("widget-three", "not-started"),
    ] {
        write(
            &client,
            addr,
            "POST",
            "/projects/demo/roadmaps/gadgets/phases",
            json!({ "slug": slug, "title": format!("Widget {slug}") }),
        )
        .await;
        write(
            &client,
            addr,
            "PATCH",
            &format!("/projects/demo/roadmaps/gadgets/phases/{slug}"),
            json!({ "status": status }),
        )
        .await;
    }
    for (slug, status) in [
        ("widget-task-a", "in-progress"),
        ("widget-task-b", "open"),
        ("widget-task-c", "done"),
    ] {
        write(
            &client,
            addr,
            "POST",
            "/projects/demo/tasks",
            json!({ "slug": slug, "title": format!("Widget {slug}") }),
        )
        .await;
        write(
            &client,
            addr,
            "PATCH",
            &format!("/projects/demo/tasks/{slug}"),
            json!({ "status": status }),
        )
        .await;
    }

    let (status, body) = search(
        &client,
        addr,
        "q=widget&type=phase,task&status=in-progress&min_score_ratio=0",
    )
    .await;
    assert_eq!(status, 200, "{body}");
    let mut hits: Vec<(String, String)> = body["_embedded"]["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|hit| {
            (
                hit["kind"].as_str().unwrap().to_string(),
                hit["identifier"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    hits.sort();
    assert_eq!(
        hits,
        vec![
            ("phase".to_string(), "gadgets/widget-one".to_string()),
            ("task".to_string(), "widget-task-a".to_string()),
        ],
        "{body}"
    );
}
