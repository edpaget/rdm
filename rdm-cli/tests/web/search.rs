//! The search page.

use axum::body::to_bytes;
use axum::http::Request;
use rdm_extkit::test_support::seed::{SeedTask, seed_task};
use tempfile::TempDir;
use tower::ServiceExt;

use rdm_core::model::Priority;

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
            slug: "widget-launch",
            title: "Widget Launch",
            body: Some("Launch widgets."),
            ..Default::default()
        },
    )
    .unwrap();
    rdm_extkit::test_support::seed::seed_phase(
        &mut store,
        rdm_extkit::test_support::seed::SeedPhase {
            project: "demo",
            roadmap: "widget-launch",
            slug: "design",
            title: "Design the Widget",
            number: Some(1),
            body: Some("Create mockups and wireframes."),
            ..Default::default()
        },
    )
    .unwrap();
    seed_task(
        &mut store,
        SeedTask {
            project: "demo",
            slug: "fix-login",
            title: "Fix Login Bug",
            priority: Priority::High,
            tags: None,
            body: Some("Users cannot log in with special characters."),
            close_reason: None,
        },
    )
    .unwrap();
    seed_task(
        &mut store,
        SeedTask {
            project: "demo",
            slug: "add-search",
            title: "Add Search Feature",
            priority: Priority::Medium,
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
async fn search_returns_results_json() {
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(
            Request::get("/projects/demo/search?q=widget")
                .header("accept", "application/hal+json")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let body = to_bytes(response.into_body(), 16384).await.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(json["query"], "widget");
    let results = json["_embedded"]["results"].as_array().unwrap();
    assert!(!results.is_empty());
}

#[tokio::test]
async fn search_returns_results_html() {
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(
            Request::get("/projects/demo/search?q=widget")
                .header("accept", "text/html")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let body = to_bytes(response.into_body(), 16384).await.unwrap();
    let html = String::from_utf8(body.to_vec()).unwrap();
    assert!(html.contains("<!DOCTYPE html>"));
    assert!(html.contains("widget"));
    assert!(html.contains("Widget Launch"));
    // Should contain links to detail pages
    assert!(html.contains("/projects/demo/roadmaps/widget-launch"));
}

#[tokio::test]
async fn search_missing_query_returns_400() {
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(
            Request::get("/projects/demo/search")
                .header("accept", "application/hal+json")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 400);
}

#[tokio::test]
async fn search_empty_query_returns_400() {
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(
            Request::get("/projects/demo/search?q=")
                .header("accept", "application/hal+json")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 400);
}

#[tokio::test]
async fn search_with_type_filter() {
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(
            Request::get("/projects/demo/search?q=widget&type=roadmap")
                .header("accept", "application/hal+json")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let body = to_bytes(response.into_body(), 16384).await.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let results = json["_embedded"]["results"].as_array().unwrap();
    for r in results {
        assert_eq!(r["kind"], "roadmap");
    }
}

#[tokio::test]
async fn search_no_matches_returns_empty() {
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(
            Request::get("/projects/demo/search?q=xyzzy-nonexistent-qqq")
                .header("accept", "application/hal+json")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let body = to_bytes(response.into_body(), 16384).await.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(json["total"], 0);
}

#[tokio::test]
async fn search_html_contains_form_and_links() {
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(
            Request::get("/projects/demo/search?q=login")
                .header("accept", "text/html")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let body = to_bytes(response.into_body(), 16384).await.unwrap();
    let html = String::from_utf8(body.to_vec()).unwrap();
    // Should contain search form
    assert!(html.contains("<form"));
    assert!(html.contains("name=\"q\""));
    // Should contain task link
    assert!(html.contains("/projects/demo/tasks/fix-login"));
    assert!(html.contains("Fix Login Bug"));
}

#[tokio::test]
async fn search_min_score_ratio_zero_keeps_all() {
    let (_dir, state) = setup();
    let app = build_router(state);

    // With ratio 0, all scored results are kept
    let response_all = app
        .clone()
        .oneshot(
            Request::get("/projects/demo/search?q=w&min_score_ratio=0")
                .header("accept", "application/hal+json")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response_all.status(), 200);
    let body_all = to_bytes(response_all.into_body(), 16384).await.unwrap();
    let json_all: serde_json::Value = serde_json::from_slice(&body_all).unwrap();
    let count_all = json_all["total"].as_u64().unwrap();

    // With strict ratio, fewer results
    let response_strict = app
        .oneshot(
            Request::get("/projects/demo/search?q=w&min_score_ratio=0.99")
                .header("accept", "application/hal+json")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response_strict.status(), 200);
    let body_strict = to_bytes(response_strict.into_body(), 16384).await.unwrap();
    let json_strict: serde_json::Value = serde_json::from_slice(&body_strict).unwrap();
    let count_strict = json_strict["total"].as_u64().unwrap();

    assert!(
        count_all >= count_strict,
        "Zero cutoff ({count_all}) should keep at least as many as strict ({count_strict})"
    );
}

#[tokio::test]
async fn search_invalid_type_returns_400() {
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(
            Request::get("/projects/demo/search?q=test&type=bogus")
                .header("accept", "application/hal+json")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 400);
}

#[tokio::test]
async fn search_with_multi_type_filter_keeps_only_those_kinds() {
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(
            Request::get("/projects/demo/search?q=i&type=roadmap,phase&min_score_ratio=0")
                .header("accept", "application/hal+json")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let body = to_bytes(response.into_body(), 16384).await.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let kinds: Vec<&str> = json["_embedded"]["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["kind"].as_str().unwrap())
        .collect();
    assert!(kinds.contains(&"roadmap"), "{kinds:?}");
    assert!(kinds.contains(&"phase"), "{kinds:?}");
    assert!(
        kinds.iter().all(|k| *k == "roadmap" || *k == "phase"),
        "{kinds:?}"
    );
}

#[tokio::test]
async fn each_hit_links_to_its_kinds_page() {
    let (dir, state) = setup();
    let reviews = dir.path().join("projects/demo/reviews");
    std::fs::create_dir_all(&reviews).unwrap();
    std::fs::write(
        reviews.join("2026-01-09-1000-abcd.md"),
        "---
id: 2026-01-09-1000-abcd
author: ed
target:
  kind: task
  slug: fix-login
state: draft
created: 2026-01-09T10:00:00Z
comments: []
---

The widget login needs a second look.
",
    )
    .unwrap();
    let hits = |state: AppState, uri: &'static str| async move {
        let response = build_router(state)
            .oneshot(
                Request::get(uri)
                    .header("accept", "application/hal+json")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let body = to_bytes(response.into_body(), 16384).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        json["_embedded"]["results"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| {
                (
                    r["kind"].as_str().unwrap().to_string(),
                    r["_links"]["self"]["href"].as_str().unwrap().to_string(),
                )
            })
            .collect::<Vec<_>>()
    };

    let links = hits(
        state.clone(),
        "/projects/demo/search?q=widget&min_score_ratio=0",
    )
    .await;
    for (kind, href) in [
        (
            "phase",
            "/projects/demo/roadmaps/widget-launch/phases/phase-1-design",
        ),
        ("review", "/projects/demo/reviews/2026-01-09-1000-abcd"),
        ("roadmap", "/projects/demo/roadmaps/widget-launch"),
    ] {
        assert!(
            links.contains(&(kind.to_string(), href.to_string())),
            "missing ({kind}, {href}) in {links:?}"
        );
    }

    let links = hits(state, "/projects/demo/search?q=login&type=task").await;
    assert_eq!(
        links.first(),
        Some(&(
            "task".to_string(),
            "/projects/demo/tasks/fix-login".to_string()
        ))
    );
}

#[tokio::test]
async fn search_multi_type_with_a_bad_member_returns_400() {
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(
            Request::get("/projects/demo/search?q=test&type=phase,bogus")
                .header("accept", "application/hal+json")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 400);
}
