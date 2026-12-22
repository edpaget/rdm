//! The project routes: list and create.

use axum::body::to_bytes;
use axum::http::Request;
use tempfile::TempDir;
use tower::ServiceExt;

use rdm_server::router::build_router;
use rdm_server::state::AppState;

fn setup() -> (TempDir, AppState) {
    let dir = TempDir::new().unwrap();
    let mut store = rdm_store_fs::FsStore::new(dir.path());
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "alpha", "Alpha Project").unwrap();
    rdm_core::ops::project::create_project(&mut store, "beta", "Beta Project").unwrap();
    rdm_kernel::store::Store::commit(&mut store).unwrap();
    let state = AppState {
        host: crate::test_host(),
        loopback_only: false,
        plan_root: dir.path().to_path_buf(),
        quick_filters: Vec::new(),
        ..Default::default()
    };
    (dir, state)
}

#[tokio::test]
async fn list_projects_returns_embedded() {
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(
            Request::get("/projects")
                .header("accept", "application/hal+json")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    assert_eq!(
        response.headers().get("content-type").unwrap(),
        "application/hal+json"
    );
    let body = to_bytes(response.into_body(), 16384).await.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let projects = json["_embedded"]["projects"].as_array().unwrap();
    assert_eq!(projects.len(), 2);
    assert_eq!(projects[0]["name"], "alpha");
    assert_eq!(projects[1]["name"], "beta");
    assert_eq!(projects[0]["_links"]["self"]["href"], "/projects/alpha");
    assert_eq!(
        projects[0]["_links"]["roadmaps"]["href"],
        "/projects/alpha/roadmaps"
    );
}

#[tokio::test]
async fn list_projects_empty() {
    let dir = TempDir::new().unwrap();
    let mut store = rdm_store_fs::FsStore::new(dir.path());
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_kernel::store::Store::commit(&mut store).unwrap();
    let state = AppState {
        host: crate::test_host(),
        loopback_only: false,
        plan_root: dir.path().to_path_buf(),
        quick_filters: Vec::new(),
        ..Default::default()
    };
    let app = build_router(state);
    let response = app
        .oneshot(
            Request::get("/projects")
                .header("accept", "application/hal+json")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let body = to_bytes(response.into_body(), 16384).await.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(json["_links"]["self"]["href"], "/projects");
}

#[tokio::test]
async fn list_projects_returns_html() {
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(
            Request::get("/projects")
                .header("accept", "text/html")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    assert!(
        response
            .headers()
            .get("content-type")
            .unwrap()
            .to_str()
            .unwrap()
            .contains("text/html")
    );
    let body = to_bytes(response.into_body(), 16384).await.unwrap();
    let html = String::from_utf8(body.to_vec()).unwrap();
    assert!(html.contains("<!DOCTYPE html>"));
    assert!(html.contains("Alpha Project"));
    assert!(html.contains("Beta Project"));
}

fn post_json(uri: &str, body: &str) -> Request<axum::body::Body> {
    Request::post(uri)
        .header("accept", "application/hal+json")
        .header("content-type", "application/json")
        .body(axum::body::Body::from(body.to_string()))
        .unwrap()
}

fn post_json_html(uri: &str, body: &str) -> Request<axum::body::Body> {
    Request::post(uri)
        .header("accept", "text/html")
        .header("content-type", "application/json")
        .body(axum::body::Body::from(body.to_string()))
        .unwrap()
}

#[tokio::test]
async fn create_project_returns_201() {
    let dir = TempDir::new().unwrap();
    let mut store = rdm_store_fs::FsStore::new(dir.path());
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_kernel::store::Store::commit(&mut store).unwrap();
    let state = AppState {
        host: crate::test_host(),
        loopback_only: false,
        plan_root: dir.path().to_path_buf(),
        quick_filters: Vec::new(),
        ..Default::default()
    };
    let app = build_router(state);
    let response = app
        .oneshot(post_json(
            "/projects",
            r#"{"name":"gamma","title":"Gamma Project"}"#,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), 201);
    assert_eq!(
        response.headers().get("location").unwrap(),
        "/projects/gamma/roadmaps"
    );
    assert_eq!(
        response.headers().get("content-type").unwrap(),
        "application/hal+json"
    );
    let body = to_bytes(response.into_body(), 16384).await.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(json["name"], "gamma");
    assert_eq!(json["title"], "Gamma Project");
}

#[tokio::test]
async fn create_project_duplicate_returns_409() {
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(post_json(
            "/projects",
            r#"{"name":"alpha","title":"Alpha Again"}"#,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), 409);
}

#[tokio::test]
async fn create_project_malformed_json_returns_422() {
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(post_json("/projects", r#"{"bad":true}"#))
        .await
        .unwrap();
    assert_eq!(response.status(), 422);
}

#[tokio::test]
async fn create_project_html_returns_303() {
    let dir = TempDir::new().unwrap();
    let mut store = rdm_store_fs::FsStore::new(dir.path());
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_kernel::store::Store::commit(&mut store).unwrap();
    let state = AppState {
        host: crate::test_host(),
        loopback_only: false,
        plan_root: dir.path().to_path_buf(),
        quick_filters: Vec::new(),
        ..Default::default()
    };
    let app = build_router(state);
    let response = app
        .oneshot(post_json_html(
            "/projects",
            r#"{"name":"gamma","title":"Gamma Project"}"#,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), 303);
    assert_eq!(
        response.headers().get("location").unwrap(),
        "/projects/gamma/roadmaps"
    );
}
