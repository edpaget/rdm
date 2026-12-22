//! The scripts, the stylesheet and the icon the pages link.

use axum::body::to_bytes;
use axum::http::Request;
use tower::ServiceExt;

use rdm_server::router::build_router;
use rdm_server::state::AppState;

fn test_state() -> AppState {
    AppState {
        host: crate::test_host(),
        loopback_only: false,
        plan_root: std::path::PathBuf::from("/tmp/rdm-test"),
        ..Default::default()
    }
}

#[tokio::test]
async fn styles_css_returns_200_with_css_content_type() {
    let app = build_router(test_state());
    let response = app
        .oneshot(
            Request::get("/static/styles.css")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let ctype = response
        .headers()
        .get("content-type")
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    assert!(
        ctype.contains("text/css"),
        "expected text/css content-type, got: {ctype}"
    );
    let body = to_bytes(response.into_body(), 65536).await.unwrap();
    let text = String::from_utf8(body.to_vec()).unwrap();
    assert!(!text.is_empty(), "styles.css body should not be empty");
    assert!(
        text.contains(".tag-edit"),
        "styles.css should contain the tag-edit rule"
    );
}

#[tokio::test]
async fn favicon_returns_200_with_svg_content_type() {
    let app = build_router(test_state());
    let response = app
        .oneshot(
            Request::get("/favicon.ico")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let ctype = response
        .headers()
        .get("content-type")
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    assert!(
        ctype.contains("image/svg+xml"),
        "expected image/svg+xml content-type, got: {ctype}"
    );
    let body = to_bytes(response.into_body(), 4096).await.unwrap();
    let text = String::from_utf8(body.to_vec()).unwrap();
    assert!(!text.is_empty(), "favicon body should not be empty");
    assert!(text.contains("<svg"), "favicon should be valid SVG");
}

#[tokio::test]
async fn favicon_is_cacheable() {
    let app = build_router(test_state());
    let response = app
        .oneshot(
            Request::get("/favicon.ico")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let cache_control = response
        .headers()
        .get("cache-control")
        .expect("favicon should set cache-control")
        .to_str()
        .unwrap();
    assert!(
        cache_control.contains("max-age="),
        "favicon should be cacheable, got: {cache_control}"
    );
    assert!(
        !cache_control.contains("no-store"),
        "favicon should not be no-store, got: {cache_control}"
    );
}

#[tokio::test]
async fn review_highlight_js_returns_200_with_javascript_content_type() {
    let app = build_router(test_state());
    let response = app
        .oneshot(
            Request::get("/static/review-highlight.js")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let ctype = response
        .headers()
        .get("content-type")
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    assert!(
        ctype.contains("javascript"),
        "expected javascript content-type, got: {ctype}"
    );
    let body = to_bytes(response.into_body(), 16384).await.unwrap();
    let text = String::from_utf8(body.to_vec()).unwrap();
    assert!(
        text.contains("data-rdm-anchor-ref"),
        "review-highlight.js should bind quote previews"
    );
    assert!(
        text.contains("rdm-anchor"),
        "review-highlight.js should toggle inline marks"
    );
}

#[tokio::test]
async fn review_anchor_js_returns_200_with_javascript_content_type() {
    let app = build_router(test_state());
    let response = app
        .oneshot(
            Request::get("/static/review-anchor.js")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let ctype = response
        .headers()
        .get("content-type")
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    assert!(
        ctype.contains("javascript"),
        "expected javascript content-type, got: {ctype}"
    );
    let body = to_bytes(response.into_body(), 32768).await.unwrap();
    let text = String::from_utf8(body.to_vec()).unwrap();
    assert!(
        text.contains("data-rdm-annotated"),
        "review-anchor.js should target annotated bodies"
    );
    assert!(
        text.contains("data-rdm-anchor-action"),
        "review-anchor.js should read the panel's anchor endpoint"
    );
    assert!(
        text.contains("rendered_text"),
        "review-anchor.js should ship the selected text for the cross-check"
    );
}

#[tokio::test]
async fn edit_js_returns_200_with_javascript_content_type() {
    let app = build_router(test_state());
    let response = app
        .oneshot(
            Request::get("/static/edit.js")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let ctype = response
        .headers()
        .get("content-type")
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    assert!(
        ctype.contains("javascript"),
        "expected javascript content-type, got: {ctype}"
    );
    assert_eq!(
        response
            .headers()
            .get("cache-control")
            .unwrap()
            .to_str()
            .unwrap(),
        // Asked for again on every page, answered by its `ETag`.
        "no-cache"
    );
    let body = to_bytes(response.into_body(), 16384).await.unwrap();
    let text = String::from_utf8(body.to_vec()).unwrap();
    assert!(!text.is_empty(), "edit.js body should not be empty");
    assert!(
        text.contains("data-rdm-edit"),
        "edit.js should reference data-rdm-edit selector"
    );
}
