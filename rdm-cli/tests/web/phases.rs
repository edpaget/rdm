//! The phase routes: list, detail, create and update.

use axum::body::to_bytes;
use axum::http::Request;
use rdm_core::item_ref::ItemRef;
use rdm_extkit::test_support::seed::{SeedTask, seed_task};
use tempfile::TempDir;
use tower::ServiceExt;

use rdm_server::router::build_router;
use rdm_server::state::AppState;

fn setup() -> (TempDir, AppState) {
    let dir = TempDir::new().unwrap();
    let mut store = rdm_store_fs::FsStore::new(dir.path());
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "demo", "Demo").unwrap();
    rdm_extkit::test_support::seed::seed_roadmap(
        &mut store,
        rdm_extkit::test_support::seed::SeedRoadmap {
            project: "demo",
            slug: "alpha",
            title: "Alpha",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_extkit::test_support::seed::seed_phase(
        &mut store,
        rdm_extkit::test_support::seed::SeedPhase {
            project: "demo",
            roadmap: "alpha",
            slug: "first",
            title: "First",
            number: Some(1),
            ..Default::default()
        },
    )
    .unwrap();
    rdm_extkit::test_support::seed::seed_phase(
        &mut store,
        rdm_extkit::test_support::seed::SeedPhase {
            project: "demo",
            roadmap: "alpha",
            slug: "second",
            title: "Second",
            number: Some(2),
            body: Some("## Details\n\nSome **bold** text.\n"),
            ..Default::default()
        },
    )
    .unwrap();
    rdm_extkit::test_support::seed::seed_phase(
        &mut store,
        rdm_extkit::test_support::seed::SeedPhase {
            project: "demo",
            roadmap: "alpha",
            slug: "third",
            title: "Third",
            number: Some(3),
            ..Default::default()
        },
    )
    .unwrap();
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
async fn get_phase_by_stem() {
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(
            Request::get("/projects/demo/roadmaps/alpha/phases/phase-2-second")
                .header("accept", "application/hal+json")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let body = to_bytes(response.into_body(), 65536).await.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(json["phase"], 2);
    assert_eq!(json["title"], "Second");
    assert_eq!(json["stem"], "phase-2-second");
    // Should have prev and next
    assert!(json["_links"]["prev"]["href"].as_str().is_some());
    assert!(json["_links"]["next"]["href"].as_str().is_some());
    assert_eq!(
        json["_links"]["roadmap"]["href"],
        "/projects/demo/roadmaps/alpha"
    );
}

#[tokio::test]
async fn get_phase_by_number() {
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(
            Request::get("/projects/demo/roadmaps/alpha/phases/2")
                .header("accept", "application/hal+json")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let body = to_bytes(response.into_body(), 65536).await.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(json["phase"], 2);
}

#[tokio::test]
async fn get_first_phase_no_prev_link() {
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(
            Request::get("/projects/demo/roadmaps/alpha/phases/1")
                .header("accept", "application/hal+json")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let body = to_bytes(response.into_body(), 65536).await.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert!(json["_links"]["prev"].is_null());
    assert!(json["_links"]["next"]["href"].as_str().is_some());
}

#[tokio::test]
async fn get_last_phase_no_next_link() {
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(
            Request::get("/projects/demo/roadmaps/alpha/phases/3")
                .header("accept", "application/hal+json")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let body = to_bytes(response.into_body(), 65536).await.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert!(json["_links"]["prev"]["href"].as_str().is_some());
    assert!(json["_links"]["next"].is_null());
}

#[tokio::test]
async fn get_phase_not_found() {
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(
            Request::get("/projects/demo/roadmaps/alpha/phases/99")
                .header("accept", "application/hal+json")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 404);
}

#[tokio::test]
async fn get_phase_returns_html() {
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(
            Request::get("/projects/demo/roadmaps/alpha/phases/2")
                .header("accept", "text/html")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let body = to_bytes(response.into_body(), 65536).await.unwrap();
    let html = String::from_utf8(body.to_vec()).unwrap();
    assert!(html.contains("<!DOCTYPE html>"));
    assert!(html.contains("Phase 2: Second"));
    assert!(html.contains("<strong>bold</strong>"));
    assert!(html.contains("Previous phase"));
    assert!(html.contains("Next phase"));
    assert!(html.contains("#main-content"));
    assert!(html.contains("aria-current=\"page\""));
}

#[tokio::test]
async fn get_phase_html_includes_status_edit_form() {
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(
            Request::get("/projects/demo/roadmaps/alpha/phases/phase-2-second")
                .header("accept", "text/html")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let body = to_bytes(response.into_body(), 65536).await.unwrap();
    let html = String::from_utf8(body.to_vec()).unwrap();
    assert!(html.contains("data-rdm-edit"));
    assert!(html.contains("data-rdm-method=\"PATCH\""));
    assert!(html.contains("action=\"/projects/demo/roadmaps/alpha/phases/phase-2-second\""));
    assert!(html.contains("<select id=\"phase-status-edit\" name=\"status\">"));
    for s in [
        "not-started",
        "in-progress",
        "needs-review",
        "reviewed",
        "done",
        "blocked",
        "wont-fix",
    ] {
        assert!(
            html.contains(&format!("value=\"{s}\"")),
            "missing option value={s} in:\n{html}"
        );
    }
    // The phase is freshly created so its status is "not-started" — verify it is marked selected.
    assert!(html.contains("value=\"not-started\" selected"));
}

#[tokio::test]
async fn get_phase_html_includes_body_edit_form() {
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(
            Request::get("/projects/demo/roadmaps/alpha/phases/phase-2-second")
                .header("accept", "text/html")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let body = to_bytes(response.into_body(), 65536).await.unwrap();
    let html = String::from_utf8(body.to_vec()).unwrap();
    assert!(html.contains("<details"));
    assert!(html.contains("<summary"));
    assert!(html.contains("data-rdm-edit"));
    assert!(html.contains("data-rdm-method=\"PATCH\""));
    assert!(html.contains("action=\"/projects/demo/roadmaps/alpha/phases/phase-2-second\""));
    assert!(html.contains("<textarea"));
    assert!(html.contains("name=\"body\""));
    // The raw markdown source must appear inside the textarea (Askama auto-escapes,
    // so ## stays as ## but `**bold**` shows up as escaped or literal text).
    assert!(
        html.contains("## Details"),
        "raw markdown heading missing in:\n{html}"
    );
    assert!(
        html.contains("Some **bold** text."),
        "raw markdown emphasis missing in:\n{html}"
    );
}

/// The HTML spec strips a single newline immediately following a `<textarea>`
/// opening tag. To make a body whose first character is `\n` survive a
/// render→edit→PATCH round-trip, the template must emit a literal newline
/// right after the opening tag (which gets stripped) so the author's own
/// leading newline is preserved.
#[tokio::test]
async fn get_phase_html_textarea_preserves_leading_newline() {
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(
            Request::get("/projects/demo/roadmaps/alpha/phases/phase-2-second")
                .header("accept", "text/html")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let body = to_bytes(response.into_body(), 65536).await.unwrap();
    let html = String::from_utf8(body.to_vec()).unwrap();
    let needle = "<textarea id=\"phase-body-edit\" name=\"body\" rows=\"12\">";
    let idx = html.find(needle).expect("textarea opening tag missing");
    let after = &html[idx + needle.len()..];
    assert!(
        after.starts_with('\n'),
        "textarea must have a literal newline immediately after the opening tag so leading-newline bodies survive round-trip; got: {:?}",
        &after.chars().take(10).collect::<String>()
    );
}

#[tokio::test]
async fn patch_phase_clears_body_with_empty_string() {
    let (_dir, state) = setup();
    let app = build_router(state.clone());
    let response = app
        .oneshot(patch_json(
            "/projects/demo/roadmaps/alpha/phases/phase-2-second",
            r#"{"clear_body":true}"#,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), 200);

    // Follow-up GET: the body-content div should be absent.
    let app2 = build_router(state);
    let response = app2
        .oneshot(
            Request::get("/projects/demo/roadmaps/alpha/phases/phase-2-second")
                .header("accept", "text/html")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let body = to_bytes(response.into_body(), 65536).await.unwrap();
    let html = String::from_utf8(body.to_vec()).unwrap();
    assert!(
        !html.contains(r#"<div class="body-content">"#),
        "body-content div should be gone after clearing"
    );
}

#[tokio::test]
async fn get_phase_html_first_no_prev() {
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(
            Request::get("/projects/demo/roadmaps/alpha/phases/1")
                .header("accept", "text/html")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let body = to_bytes(response.into_body(), 65536).await.unwrap();
    let html = String::from_utf8(body.to_vec()).unwrap();
    assert!(!html.contains("Previous phase"));
    assert!(html.contains("Next phase"));
}

#[tokio::test]
async fn get_phase_404_returns_html_error() {
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(
            Request::get("/projects/demo/roadmaps/alpha/phases/99")
                .header("accept", "text/html")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 404);
    let body = to_bytes(response.into_body(), 65536).await.unwrap();
    let html = String::from_utf8(body.to_vec()).unwrap();
    assert!(html.contains("<!DOCTYPE html>"));
    assert!(html.contains("Not Found"));
}

fn post_json(uri: &str, body: &str) -> Request<axum::body::Body> {
    Request::post(uri)
        .header("accept", "application/hal+json")
        .header("content-type", "application/json")
        .body(axum::body::Body::from(body.to_string()))
        .unwrap()
}

fn patch_json(uri: &str, body: &str) -> Request<axum::body::Body> {
    Request::patch(uri)
        .header("accept", "application/hal+json")
        .header("content-type", "application/json")
        .body(axum::body::Body::from(body.to_string()))
        .unwrap()
}

#[tokio::test]
async fn create_phase_returns_201() {
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(post_json(
            "/projects/demo/roadmaps/alpha/phases",
            r#"{"slug":"fourth","title":"Fourth Phase","number":4}"#,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), 201);
    assert_eq!(
        response.headers().get("location").unwrap(),
        "/projects/demo/roadmaps/alpha/phases/fourth"
    );
    let body = to_bytes(response.into_body(), 65536).await.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(json["phase"], 4);
    assert_eq!(json["title"], "Fourth Phase");
    assert_eq!(json["stem"], "fourth");
}

#[tokio::test]
async fn create_phase_auto_number() {
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(post_json(
            "/projects/demo/roadmaps/alpha/phases",
            r#"{"slug":"auto","title":"Auto Phase"}"#,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), 201);
    // Should auto-assign number 4 (after 1, 2, 3)
    assert_eq!(
        response.headers().get("location").unwrap(),
        "/projects/demo/roadmaps/alpha/phases/auto"
    );
}

#[tokio::test]
async fn create_phase_missing_roadmap_returns_404() {
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(post_json(
            "/projects/demo/roadmaps/nonexistent/phases",
            r#"{"slug":"x","title":"X"}"#,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), 404);
}

#[tokio::test]
async fn create_phase_duplicate_returns_409() {
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(post_json(
            "/projects/demo/roadmaps/alpha/phases",
            r#"{"slug":"first","title":"First Again","number":1}"#,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), 409);
}

#[tokio::test]
async fn create_phase_html_returns_303() {
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(
            Request::post("/projects/demo/roadmaps/alpha/phases")
                .header("accept", "text/html")
                .header("content-type", "application/json")
                .body(axum::body::Body::from(
                    r#"{"slug":"fourth","title":"Fourth","number":4}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 303);
    assert!(
        response
            .headers()
            .get("location")
            .unwrap()
            .to_str()
            .unwrap()
            .ends_with("/phases/fourth")
    );
}

#[tokio::test]
async fn update_phase_returns_200() {
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(patch_json(
            "/projects/demo/roadmaps/alpha/phases/phase-2-second",
            r#"{"status":"done"}"#,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let body = to_bytes(response.into_body(), 65536).await.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(json["status"], "done");
    assert!(json["completed"].as_str().is_some());
}

#[tokio::test]
async fn update_phase_by_number() {
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(patch_json(
            "/projects/demo/roadmaps/alpha/phases/2",
            r#"{"status":"in-progress"}"#,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let body = to_bytes(response.into_body(), 65536).await.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(json["status"], "in-progress");
}

#[tokio::test]
async fn update_phase_not_found_returns_404() {
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(patch_json(
            "/projects/demo/roadmaps/alpha/phases/99",
            r#"{"status":"done"}"#,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), 404);
}

#[tokio::test]
async fn update_phase_invalid_status_returns_400() {
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(patch_json(
            "/projects/demo/roadmaps/alpha/phases/1",
            r#"{"status":"bogus"}"#,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), 400);
    let body = to_bytes(response.into_body(), 65536).await.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let detail = json["detail"].as_str().unwrap();
    assert!(detail.contains("expected one of"), "{detail}");
    assert!(detail.contains("bogus"));
    assert!(detail.contains("needs-review"));
    assert!(detail.contains("reviewed"));
}

#[tokio::test]
async fn update_phase_html_returns_303() {
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(
            Request::patch("/projects/demo/roadmaps/alpha/phases/1")
                .header("accept", "text/html")
                .header("content-type", "application/json")
                .body(axum::body::Body::from(r#"{"status":"done"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 303);
    assert!(
        response
            .headers()
            .get("location")
            .unwrap()
            .to_str()
            .unwrap()
            .contains("phase-1-first")
    );
}

fn setup_with_phase_tags() -> (TempDir, AppState) {
    let dir = TempDir::new().unwrap();
    let mut store = rdm_store_fs::FsStore::new(dir.path());
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "demo", "Demo").unwrap();
    rdm_extkit::test_support::seed::seed_roadmap(
        &mut store,
        rdm_extkit::test_support::seed::SeedRoadmap {
            project: "demo",
            slug: "alpha",
            title: "Alpha",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_extkit::test_support::seed::seed_phase(
        &mut store,
        rdm_extkit::test_support::seed::SeedPhase {
            project: "demo",
            roadmap: "alpha",
            slug: "tagged",
            title: "Tagged",
            number: Some(1),
            body: None,
            tags: Some(vec!["bug".to_string(), "ui".to_string()]),
            ..Default::default()
        },
    )
    .unwrap();
    rdm_extkit::test_support::seed::seed_phase(
        &mut store,
        rdm_extkit::test_support::seed::SeedPhase {
            project: "demo",
            roadmap: "alpha",
            slug: "untagged",
            title: "Untagged",
            number: Some(2),
            ..Default::default()
        },
    )
    .unwrap();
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
async fn list_phases_filter_by_tag() {
    let (_dir, state) = setup_with_phase_tags();
    let app = build_router(state);
    let response = app
        .oneshot(
            Request::get("/projects/demo/roadmaps/alpha/phases?tag=bug")
                .header("accept", "application/hal+json")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let body = to_bytes(response.into_body(), 65536).await.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let phases = json["_embedded"]["phases"].as_array().unwrap();
    assert_eq!(phases.len(), 1);
    assert_eq!(phases[0]["stem"], "phase-1-tagged");
}

#[tokio::test]
async fn list_phases_filters_by_status_alone_and_with_a_tag() {
    let (_dir, state) = setup_with_phase_tags();
    let send = |request: Request<axum::body::Body>| build_router(state.clone()).oneshot(request);
    for stem in ["phase-1-tagged", "phase-2-untagged"] {
        let response = send(
            Request::patch(format!("/projects/demo/roadmaps/alpha/phases/{stem}"))
                .header("accept", "application/hal+json")
                .header("content-type", "application/json")
                .body(axum::body::Body::from(r#"{"status":"in-progress"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
        assert_eq!(response.status(), 200, "{stem}");
    }
    let response = send(
        Request::post("/projects/demo/roadmaps/alpha/phases")
            .header("accept", "application/hal+json")
            .header("content-type", "application/json")
            .body(axum::body::Body::from(
                r#"{"slug":"later","title":"Later","tags":["bug"]}"#,
            ))
            .unwrap(),
    )
    .await
    .unwrap();
    assert_eq!(response.status(), 201);

    // `later` stays `not-started` and shares one tag with the first.
    for (query, expected) in [
        (
            "status=in-progress",
            vec!["phase-1-tagged", "phase-2-untagged"],
        ),
        ("status=not-started", vec!["later"]),
        ("status=done", vec![]),
        ("tag=bug", vec!["phase-1-tagged", "later"]),
        ("status=in-progress&tag=bug", vec!["phase-1-tagged"]),
        ("status=not-started&tag=bug", vec!["later"]),
        ("status=not-started&tag=ui", vec![]),
    ] {
        let response = send(
            Request::get(format!("/projects/demo/roadmaps/alpha/phases?{query}"))
                .header("accept", "application/hal+json")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
        assert_eq!(response.status(), 200, "{query}");
        let body = to_bytes(response.into_body(), 65536).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        let stems: Vec<&str> = json["_embedded"]["phases"]
            .as_array()
            .unwrap()
            .iter()
            .map(|phase| phase["stem"].as_str().unwrap())
            .collect();
        assert_eq!(stems, expected, "{query}");
    }
}

#[tokio::test]
async fn list_phases_no_filter_returns_all() {
    let (_dir, state) = setup_with_phase_tags();
    let app = build_router(state);
    let response = app
        .oneshot(
            Request::get("/projects/demo/roadmaps/alpha/phases")
                .header("accept", "application/hal+json")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let body = to_bytes(response.into_body(), 65536).await.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let phases = json["_embedded"]["phases"].as_array().unwrap();
    assert_eq!(phases.len(), 2);
}

#[tokio::test]
async fn list_phases_invalid_status_returns_400() {
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(
            Request::get("/projects/demo/roadmaps/alpha/phases?status=bogus")
                .header("accept", "application/hal+json")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 400);
    let body = to_bytes(response.into_body(), 65536).await.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let detail = json["detail"].as_str().unwrap();
    assert!(detail.contains("expected one of"), "{detail}");
    assert!(detail.contains("bogus"));
    assert!(detail.contains("needs-review"));
    assert!(detail.contains("reviewed"));
}

#[tokio::test]
async fn list_phases_unknown_roadmap_returns_404() {
    let (_dir, state) = setup_with_phase_tags();
    let app = build_router(state);
    let response = app
        .oneshot(
            Request::get("/projects/demo/roadmaps/nope/phases?tag=bug")
                .header("accept", "application/hal+json")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 404);
}

#[tokio::test]
async fn list_phases_html_redirects_to_roadmap() {
    let (_dir, state) = setup_with_phase_tags();
    let app = build_router(state);
    let response = app
        .oneshot(
            Request::get("/projects/demo/roadmaps/alpha/phases?tag=bug")
                .header("accept", "text/html")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 303);
    let location = response
        .headers()
        .get("location")
        .unwrap()
        .to_str()
        .unwrap();
    assert_eq!(location, "/projects/demo/roadmaps/alpha?tag=bug");
}

#[tokio::test]
async fn create_phase_persists_tags() {
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(post_json(
            "/projects/demo/roadmaps/alpha/phases",
            r#"{"slug":"new","title":"New","number":4,"tags":["foo","bar"]}"#,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), 201);
    let body = to_bytes(response.into_body(), 65536).await.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let tags = json["tags"].as_array().unwrap();
    assert_eq!(tags.len(), 2);
}

#[tokio::test]
async fn update_phase_replaces_tags() {
    let (_dir, state) = setup_with_phase_tags();
    let app = build_router(state);
    let response = app
        .oneshot(patch_json(
            "/projects/demo/roadmaps/alpha/phases/1",
            r#"{"tags":["only"]}"#,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let body = to_bytes(response.into_body(), 65536).await.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let tags = json["tags"].as_array().unwrap();
    assert_eq!(tags.len(), 1);
    assert_eq!(tags[0], "only");
}

#[tokio::test]
async fn update_phase_clear_tags() {
    let (_dir, state) = setup_with_phase_tags();
    let app = build_router(state);
    let response = app
        .oneshot(patch_json(
            "/projects/demo/roadmaps/alpha/phases/1",
            r#"{"clear_tags":true}"#,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let body = to_bytes(response.into_body(), 65536).await.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert!(json.get("tags").is_none() || json["tags"].is_null());
}

#[tokio::test]
async fn get_phase_html_includes_tags_in_read_view() {
    let (_dir, state) = setup_with_phase_tags();
    let app = build_router(state);
    let response = app
        .oneshot(
            Request::get("/projects/demo/roadmaps/alpha/phases/phase-1-tagged")
                .header("accept", "text/html")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let body = to_bytes(response.into_body(), 65536).await.unwrap();
    let html = String::from_utf8(body.to_vec()).unwrap();
    assert!(
        html.contains("<dt>Tags</dt>"),
        "missing Tags dt in:\n{html}"
    );
    assert!(html.contains("bug, ui"), "missing tag list in:\n{html}");
}

#[tokio::test]
async fn get_phase_html_tag_edit_form_renders_when_no_tags() {
    // `phase-2-untagged` in setup_with_phase_tags has no tags; the editor
    // should still render with an empty input value and the Clear button.
    let (_dir, state) = setup_with_phase_tags();
    let app = build_router(state);
    let response = app
        .oneshot(
            Request::get("/projects/demo/roadmaps/alpha/phases/phase-2-untagged")
                .header("accept", "text/html")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let body = to_bytes(response.into_body(), 65536).await.unwrap();
    let html = String::from_utf8(body.to_vec()).unwrap();
    assert!(!html.contains("<dt>Tags</dt>"), "Tags row should be absent");
    assert!(html.contains("id=\"phase-tags-edit\""));
    assert!(
        html.contains("value=\"\""),
        "empty tag input value missing in:\n{html}"
    );
    assert!(html.contains("name=\"clear_tags\""));
}

/// Round-trip: clearing tags via PATCH must remove the `<dt>Tags</dt>` row
/// on the next GET. Pins the contract that rdm-core normalizes an empty
/// `Vec` to `None` rather than `Some(vec![])`, so the template never
/// renders an empty Tags row.
#[tokio::test]
async fn patch_phase_clear_tags_html_omits_tags_row() {
    let (_dir, state) = setup_with_phase_tags();
    let app = build_router(state.clone());
    let response = app
        .oneshot(patch_json(
            "/projects/demo/roadmaps/alpha/phases/phase-1-tagged",
            r#"{"clear_tags":true}"#,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), 200);

    let app2 = build_router(state);
    let response = app2
        .oneshot(
            Request::get("/projects/demo/roadmaps/alpha/phases/phase-1-tagged")
                .header("accept", "text/html")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let body = to_bytes(response.into_body(), 65536).await.unwrap();
    let html = String::from_utf8(body.to_vec()).unwrap();
    assert!(
        !html.contains("<dt>Tags</dt>"),
        "Tags row should be gone after clear in:\n{html}"
    );
}

#[tokio::test]
async fn get_phase_html_includes_tag_edit_form() {
    let (_dir, state) = setup_with_phase_tags();
    let app = build_router(state);
    let response = app
        .oneshot(
            Request::get("/projects/demo/roadmaps/alpha/phases/phase-1-tagged")
                .header("accept", "text/html")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let body = to_bytes(response.into_body(), 65536).await.unwrap();
    let html = String::from_utf8(body.to_vec()).unwrap();
    assert!(html.contains("<details"));
    assert!(html.contains("<summary"));
    assert!(html.contains("data-rdm-edit"));
    assert!(html.contains("data-rdm-method=\"PATCH\""));
    assert!(html.contains("action=\"/projects/demo/roadmaps/alpha/phases/phase-1-tagged\""));
    assert!(html.contains("name=\"tags\""));
    assert!(
        html.contains("value=\"bug, ui\""),
        "missing pre-populated tag input value in:\n{html}"
    );
    assert!(
        html.contains("name=\"clear_tags\"") && html.contains("value=\"true\""),
        "missing clear_tags submitter in:\n{html}"
    );
}

#[tokio::test]
async fn update_phase_conflicting_tag_fields_returns_400() {
    let (_dir, state) = setup_with_phase_tags();
    let app = build_router(state);
    let response = app
        .oneshot(patch_json(
            "/projects/demo/roadmaps/alpha/phases/1",
            r#"{"tags":["x"],"clear_tags":true}"#,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), 400);
}

// -- reviews section --

use rdm_core::model::ReviewTarget;
use rdm_ext_reviews::model::{Anchor, CommentDoc, Verdict};

/// Text-quote anchor with empty context (fine for unique quotes).
fn tq(quote: &str) -> Anchor {
    Anchor::TextQuote {
        quote: quote.to_string(),
        prefix: String::new(),
        suffix: String::new(),
    }
}

/// Authors a review with the given comments via core ops, optionally
/// submitting it; returns the review id.
fn author_review(
    state: &AppState,
    target: ReviewTarget,
    comments: &[(Option<Anchor>, Option<CommentDoc>, &str)],
    submit: bool,
) -> String {
    let mut store = state.store();
    let doc = rdm_ext_reviews::ops::create_review(
        &mut crate::test_hosted(&mut store, &mut crate::test_host().host()),
        rdm_ext_reviews::ops::CreateReview {
            project: "demo",
            author: "reviewer",
            target,
            body: Some("Overall **summary** text."),
            implements: None,
            change_branch: None,
            follows: None,
        },
    )
    .unwrap();
    let id = doc.frontmatter.id.clone();
    for (anchor, doc_scope, body) in comments {
        rdm_ext_reviews::ops::add_comment(
            &mut crate::test_hosted(&mut store, &mut crate::test_host().host()),
            rdm_ext_reviews::ops::AddComment {
                project: "demo",
                review_id: &id,
                body,
                doc: doc_scope.clone(),
                anchor: anchor.clone(),
                ..Default::default()
            },
        )
        .unwrap();
    }
    if submit {
        rdm_ext_reviews::ops::submit_review(
            &mut crate::test_hosted(&mut store, &mut crate::test_host().host()),
            "demo",
            &id,
            Some(Verdict::RequestChanges),
        )
        .unwrap();
    }
    rdm_kernel::store::Store::commit(&mut store).unwrap();
    id
}

async fn get_html(state: &AppState, uri: &str) -> String {
    let response = build_router(state.clone())
        .oneshot(
            Request::get(uri)
                .header("accept", "text/html")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let body = to_bytes(response.into_body(), 262144).await.unwrap();
    String::from_utf8(body.to_vec()).unwrap()
}

#[tokio::test]
async fn get_phase_html_renders_submitted_review_with_highlight() {
    let (_dir, state) = setup();
    let id = author_review(
        &state,
        ReviewTarget::Item(ItemRef::Phase {
            roadmap: "alpha".to_string(),
            stem: "phase-2-second".to_string(),
        }),
        &[(
            Some(tq("Some **bold** text.")),
            None,
            "Tighten this *wording*.",
        )],
        true,
    );
    let html = get_html(&state, "/projects/demo/roadmaps/alpha/phases/2").await;
    // Section, state and verdict badges, author, summary.
    assert!(html.contains(r#"<section id="reviews""#), "got: {html}");
    assert!(html.contains(r#"badge-submitted">Submitted</span>"#));
    assert!(html.contains(r#"badge-request-changes">Request changes</span>"#));
    assert!(html.contains("reviewer"));
    assert!(
        html.contains("Overall <strong>summary</strong> text."),
        "summary must render as markdown: {html}"
    );
    // Comment body rendered as markdown, quote preview wired for hover.
    assert!(html.contains("Tighten this <em>wording</em>."));
    let anchor_ref = format!("{id}-c1");
    assert!(
        html.contains(&format!(r#"data-rdm-anchor-ref="{anchor_ref}""#)),
        "quote preview must carry the anchor ref: {html}"
    );
    // Inline highlight in the rendered body.
    assert!(
            html.contains(&format!(
                r#"<mark class="rdm-anchor" data-rdm-anchor="{anchor_ref}">Some <strong>bold</strong> text.</mark>"#
            )),
            "body must carry the inline mark: {html}"
        );
    assert!(
        !html.contains("badge-outdated"),
        "resolved anchor is not outdated"
    );
}

#[tokio::test]
async fn get_phase_html_hides_draft_reviews() {
    let (_dir, state) = setup();
    author_review(
        &state,
        ReviewTarget::Item(ItemRef::Phase {
            roadmap: "alpha".to_string(),
            stem: "phase-2-second".to_string(),
        }),
        &[(None, None, "Draft-only note.")],
        false,
    );
    let html = get_html(&state, "/projects/demo/roadmaps/alpha/phases/2").await;
    assert!(
        !html.contains(r#"<section id="reviews""#),
        "drafts must not render: {html}"
    );
    assert!(!html.contains("Draft-only note."));
}

#[tokio::test]
async fn get_phase_html_unresolved_anchor_shows_outdated_with_original_quote() {
    let (_dir, state) = setup();
    author_review(
        &state,
        ReviewTarget::Item(ItemRef::Phase {
            roadmap: "alpha".to_string(),
            stem: "phase-2-second".to_string(),
        }),
        &[(Some(tq("vanished quote text")), None, "About the old text.")],
        true,
    );
    let html = get_html(&state, "/projects/demo/roadmaps/alpha/phases/2").await;
    assert!(
        html.contains(r#"badge-outdated">outdated</span>"#),
        "got: {html}"
    );
    assert!(
        html.contains("vanished quote text"),
        "original quote must render as the fallback preview: {html}"
    );
    assert!(
        !html.contains("<mark"),
        "unresolved anchors never highlight: {html}"
    );
    assert!(
        !html.contains("data-rdm-anchor-ref"),
        "unresolved quote must not wire hover: {html}"
    );
}

#[tokio::test]
async fn get_phase_html_whole_document_comment_shows_label_not_quote() {
    let (_dir, state) = setup();
    author_review(
        &state,
        ReviewTarget::Item(ItemRef::Phase {
            roadmap: "alpha".to_string(),
            stem: "phase-2-second".to_string(),
        }),
        &[(None, None, "General note.")],
        true,
    );
    let html = get_html(&state, "/projects/demo/roadmaps/alpha/phases/2").await;
    assert!(html.contains("Whole document"), "got: {html}");
    assert!(
        !html.contains("anchor-quote"),
        "no quote preview for whole-doc comments"
    );
    assert!(
        !html.contains("badge-outdated"),
        "whole-doc comments are never outdated"
    );
}

#[tokio::test]
async fn get_phase_html_shows_doc_scoped_roadmap_review_comment_with_backlink() {
    let (_dir, state) = setup();
    let id = author_review(
        &state,
        ReviewTarget::Item(ItemRef::Roadmap {
            roadmap: "alpha".to_string(),
        }),
        &[
            (
                Some(tq("Some **bold** text.")),
                Some(CommentDoc {
                    kind: rdm_ext_reviews::model::CommentDocKind::Phase,
                    stem: "phase-2-second".to_string(),
                }),
                "Phase-scoped remark.",
            ),
            (None, None, "Roadmap-level remark."),
        ],
        true,
    );
    let html = get_html(&state, "/projects/demo/roadmaps/alpha/phases/2").await;
    // The doc-scoped comment appears, highlights in this phase's body,
    // and links back to the roadmap review.
    assert!(html.contains("Phase-scoped remark."), "got: {html}");
    assert!(html.contains(&format!(
        r#"href="/projects/demo/roadmaps/alpha#review-{id}""#
    )));
    assert!(html.contains("From roadmap review by reviewer"));
    assert!(html.contains(&format!(r#"data-rdm-anchor="{id}-c1""#)));
    // The roadmap-level comment does not leak onto the phase page.
    assert!(!html.contains("Roadmap-level remark."), "got: {html}");
}

#[tokio::test]
async fn get_phase_html_renders_reply_and_applied_commit() {
    let (_dir, state) = setup();
    let id = author_review(
        &state,
        ReviewTarget::Item(ItemRef::Phase {
            roadmap: "alpha".to_string(),
            stem: "phase-2-second".to_string(),
        }),
        &[(None, None, "Please fix.")],
        true,
    );
    let mut store = state.store();
    let mut host = crate::test_host().host();
    rdm_ext_reviews::ops::update_comment(
        &mut crate::test_hosted(&mut store, &mut host),
        rdm_ext_reviews::ops::UpdateComment {
            project: "demo",
            review_id: &id,
            comment_id: 1,
            body: None,
            anchor: rdm_ext_reviews::ops::AnchorUpdate::Keep,
            doc: rdm_ext_reviews::ops::DocUpdate::Keep,
            status: Some(rdm_ext_reviews::model::ReviewCommentStatus::Addressed),
            applied_commit: Some("c2d9db220824277d2518d7cbeab8560ddd7f9448"),
            applied_commit_repo: None,
            reply: Some("Fixed in c2d9db2."),
        },
    )
    .unwrap();
    rdm_kernel::store::Store::commit(&mut store).unwrap();

    let html = get_html(&state, "/projects/demo/roadmaps/alpha/phases/2").await;
    assert!(
        html.contains(r#"badge-addressed">Addressed</span>"#),
        "got: {html}"
    );
    assert!(html.contains("applied in <code>c2d9db220824277d2518d7cbeab8560ddd7f9448</code>"));
    assert!(html.contains("Fixed in c2d9db2."));
}

// -- draft panel --

async fn get_html_with_cookie(state: &AppState, uri: &str, cookie: &str) -> String {
    let response = build_router(state.clone())
        .oneshot(
            Request::get(uri)
                .header("accept", "text/html")
                .header("cookie", cookie)
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let body = to_bytes(response.into_body(), 262144).await.unwrap();
    String::from_utf8(body.to_vec()).unwrap()
}

#[tokio::test]
async fn get_phase_html_shows_start_review_form_when_no_draft() {
    let (_dir, state) = setup();
    let html = get_html(&state, "/projects/demo/roadmaps/alpha/phases/2").await;
    assert!(html.contains(r#"id="review-draft""#), "got: {html}");
    assert!(html.contains(r#"action="/projects/demo/reviews/form""#));
    assert!(html.contains(r#"value="phase/alpha/phase-2-second""#));
    assert!(html.contains(r#"<label for="review-author""#));
}

#[tokio::test]
async fn get_phase_html_draft_panel_keeps_draft_private_to_its_author() {
    let (_dir, state) = setup();
    author_review(
        &state,
        ReviewTarget::Item(ItemRef::Phase {
            roadmap: "alpha".to_string(),
            stem: "phase-2-second".to_string(),
        }),
        &[(None, None, "Draft-only note.")],
        false,
    );
    let html = get_html_with_cookie(
        &state,
        "/projects/demo/roadmaps/alpha/phases/2",
        "rdm_author=reviewer",
    )
    .await;
    // The author sees their pending review in the panel...
    assert!(html.contains("Your pending review"), "got: {html}");
    assert!(html.contains("Draft-only note."));
    assert!(html.contains("form/submit"));
    assert!(html.contains("Leave blank to keep the current summary."));
    // ...but it never leaks into the public reviews section.
    assert!(!html.contains(r#"<section id="reviews""#), "got: {html}");
    // Phase pages have no doc-scope dropdown.
    assert!(!html.contains("draft-new-comment-doc"));
}

#[tokio::test]
async fn get_phase_html_hides_other_authors_draft() {
    let (_dir, state) = setup();
    author_review(
        &state,
        ReviewTarget::Item(ItemRef::Phase {
            roadmap: "alpha".to_string(),
            stem: "phase-2-second".to_string(),
        }),
        &[(None, None, "Draft-only note.")],
        false,
    );
    let html = get_html_with_cookie(
        &state,
        "/projects/demo/roadmaps/alpha/phases/2",
        "rdm_author=someone-else",
    )
    .await;
    assert!(!html.contains("Draft-only note."), "got: {html}");
    assert!(html.contains(r#"action="/projects/demo/reviews/form""#));
    // The cookie identity prefills the start form.
    assert!(html.contains(r#"value="someone-else""#));
}

#[tokio::test]
async fn get_phase_html_renders_draft_error_banner_from_query_param() {
    let (_dir, state) = setup();
    let html = get_html(
            &state,
            "/projects/demo/roadmaps/alpha/phases/2?draft_error=comment%20body%20must%20not%20be%20empty",
        )
        .await;
    assert!(
        html.contains(r#"class="form-error" role="alert""#),
        "got: {html}"
    );
    assert!(html.contains("comment body must not be empty"));
}

/// A bare `?draft_error=` (present but empty) must not render an
/// empty `role="alert"` banner.
#[tokio::test]
async fn get_phase_html_blank_draft_error_renders_no_banner() {
    let (_dir, state) = setup();
    let html = get_html(
        &state,
        "/projects/demo/roadmaps/alpha/phases/2?draft_error=",
    )
    .await;
    assert!(!html.contains("form-error"), "got: {html}");
}

/// Exclusive render modes on the phase page: with the viewer's draft
/// open the body carries `rdm-src` selection annotations and no
/// phase-6 `<mark>` renders even though a submitted review's anchor
/// resolves; without a draft the highlight renders and no annotations
/// do (the latter pinned by
/// `get_phase_html_renders_submitted_review_with_highlight`).
#[tokio::test]
async fn get_phase_html_annotates_body_when_draft_open() {
    let (_dir, state) = setup();
    author_review(
        &state,
        ReviewTarget::Item(ItemRef::Phase {
            roadmap: "alpha".to_string(),
            stem: "phase-2-second".to_string(),
        }),
        &[(Some(tq("Some **bold** text.")), None, "Tighten this.")],
        true,
    );
    // The viewer's own open draft on the same phase.
    author_review(
        &state,
        ReviewTarget::Item(ItemRef::Phase {
            roadmap: "alpha".to_string(),
            stem: "phase-2-second".to_string(),
        }),
        &[],
        false,
    );
    let html = get_html_with_cookie(
        &state,
        "/projects/demo/roadmaps/alpha/phases/2",
        "rdm_author=reviewer",
    )
    .await;
    assert!(
        html.contains(r#"<div class="body-content" data-rdm-annotated>"#),
        "{html}"
    );
    assert!(html.contains(r#"<span class="rdm-src" data-so="#), "{html}");
    assert!(!html.contains("<mark"), "exclusive modes: {html}");
    // The panel advertises the anchor endpoint for the client script.
    assert!(html.contains("data-rdm-anchor-action="), "{html}");
}

#[tokio::test]
async fn get_phase_html_dismiss_control_only_on_submitted_reviews() {
    let (_dir, state) = setup();
    let id = author_review(
        &state,
        ReviewTarget::Item(ItemRef::Phase {
            roadmap: "alpha".to_string(),
            stem: "phase-2-second".to_string(),
        }),
        &[(None, None, "Please fix.")],
        true,
    );
    let html = get_html(&state, "/projects/demo/roadmaps/alpha/phases/2").await;
    assert!(
        html.contains(&format!(
            r#"action="/projects/demo/reviews/{id}/form/dismiss""#
        )),
        "got: {html}"
    );

    // Once dismissed, the control disappears.
    let mut store = state.store();
    rdm_ext_reviews::ops::update_review(
        &mut store,
        "demo",
        &id,
        rdm_ext_reviews::ops::ReviewTransition::Dismissed,
    )
    .unwrap();
    rdm_kernel::store::Store::commit(&mut store).unwrap();
    let html = get_html(&state, "/projects/demo/roadmaps/alpha/phases/2").await;
    assert!(!html.contains("form/dismiss"), "got: {html}");
}

/// AC1: an `rdm:task/<slug>` link in a phase body renders as an anchor
/// to the task detail page with a status class, and the linked page
/// loads.
#[tokio::test]
async fn get_phase_html_renders_task_link_with_status_class() {
    let (_dir, state) = setup();
    let mut store = state.store();
    seed_task(
        &mut store,
        SeedTask {
            project: "demo",
            slug: "fix-bug",
            title: "Fix bug",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_extkit::test_support::seed::edit_phase(
        &mut store,
        crate::test_kinds(),
        "demo",
        "alpha",
        "phase-2-second",
        &[],
        Some(&|_: &str| "See [the task](rdm:task/fix-bug) for details.".to_string()),
    )
    .unwrap();
    rdm_kernel::store::Store::commit(&mut store).unwrap();

    let html = get_html(&state, "/projects/demo/roadmaps/alpha/phases/2").await;
    assert!(
            html.contains(
                r#"<a class="rdm-link-item rdm-status-open" href="/projects/demo/tasks/fix-bug">the task</a>"#
            ),
            "got: {html}"
        );

    // The linked page loads.
    get_html(&state, "/projects/demo/tasks/fix-bug").await;
}

#[tokio::test]
async fn get_phase_json_includes_link_relations() {
    let (_dir, state) = setup();
    let mut store = state.store();
    seed_task(
        &mut store,
        SeedTask {
            project: "demo",
            slug: "referenced",
            title: "Referenced",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_extkit::test_support::seed::edit_phase(
        &mut store,
        crate::test_kinds(),
        "demo",
        "alpha",
        "phase-1-first",
        &[],
        Some(&|_: &str| "See [the task](rdm:task/referenced) for details.".to_string()),
    )
    .unwrap();
    // Give "first" a backlink too, from "second".
    rdm_extkit::test_support::seed::edit_phase(
        &mut store,
        crate::test_kinds(),
        "demo",
        "alpha",
        "phase-2-second",
        &[],
        Some(&|_: &str| "See [phase one](rdm:phase/alpha/phase-1-first).".to_string()),
    )
    .unwrap();
    rdm_kernel::store::Store::commit(&mut store).unwrap();

    let response = build_router(state.clone())
        .oneshot(
            Request::get("/projects/demo/roadmaps/alpha/phases/phase-1-first")
                .header("accept", "application/hal+json")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let body = to_bytes(response.into_body(), 65536).await.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();

    assert_eq!(
        json["_links"]["rdm:link"]["href"],
        "/projects/demo/tasks/referenced"
    );
    let links_embedded = json["_embedded"]["links"].as_array().unwrap();
    assert_eq!(links_embedded.len(), 1);
    assert_eq!(links_embedded[0]["kind"], "item");
    assert_eq!(links_embedded[0]["exists"], true);

    assert_eq!(
        json["_links"]["rdm:backlink"]["href"],
        "/projects/demo/roadmaps/alpha/phases/phase-2-second"
    );
    let backlinks_embedded = json["_embedded"]["backlinks"].as_array().unwrap();
    assert_eq!(backlinks_embedded.len(), 1);
    assert_eq!(backlinks_embedded[0]["kind"], "phase");
}
