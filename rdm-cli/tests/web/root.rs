//! The home page.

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
    rdm_core::ops::project::create_project(&mut store, "alpha", "Alpha").unwrap();
    rdm_core::ops::project::create_project(&mut store, "beta", "Beta").unwrap();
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
async fn root_returns_hal_with_links() {
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(
            Request::get("/")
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
    let body = to_bytes(response.into_body(), 4096).await.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(json["_links"]["self"]["href"], "/");
    assert_eq!(json["_links"]["projects"]["href"], "/projects");
    assert_eq!(json["_links"]["alpha"]["href"], "/projects/alpha");
    assert_eq!(json["_links"]["beta"]["href"], "/projects/beta");
}

#[tokio::test]
async fn root_returns_html() {
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(
            Request::get("/")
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
    assert!(html.contains("#main-content"));
    assert!(html.contains("aria-label=\"Breadcrumb\""));
    assert!(html.contains("aria-current=\"page\""));
    assert!(html.contains("<main id=\"main-content\""));
    assert!(html.contains("<footer>"));
    assert!(html.contains("Alpha"));
    assert!(html.contains("Beta"));
}

#[tokio::test]
async fn base_template_renders_edit_js_script_tag() {
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(
            Request::get("/")
                .header("accept", "text/html")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let body = to_bytes(response.into_body(), 16384).await.unwrap();
    let html = String::from_utf8(body.to_vec()).unwrap();
    assert!(html.contains("src=\"/static/edit.js\""));
    assert!(html.contains("defer"));
}

#[tokio::test]
async fn base_template_renders_favicon_link() {
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(
            Request::get("/")
                .header("accept", "text/html")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let body = to_bytes(response.into_body(), 16384).await.unwrap();
    let html = String::from_utf8(body.to_vec()).unwrap();
    assert!(html.contains("rel=\"icon\""));
    assert!(html.contains("href=\"/favicon.ico\""));
    assert!(html.contains("type=\"image/svg+xml\""));
}

#[tokio::test]
async fn root_default_accept_returns_html() {
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(Request::get("/").body(axum::body::Body::empty()).unwrap())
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
}
