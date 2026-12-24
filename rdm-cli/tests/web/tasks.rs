//! The task routes: list, detail, create, update and promote.

use axum::body::to_bytes;
use axum::http::Request;
use rdm_core::item_ref::ItemRef;
use tempfile::TempDir;
use tower::ServiceExt;

use rdm_core::model::Priority;
use rdm_ext_tasks::model::TaskStatus;

use rdm_server::router::build_router;
use rdm_server::state::AppState;

fn setup() -> (TempDir, AppState) {
    let dir = TempDir::new().unwrap();
    let mut store = rdm_store_fs::FsStore::new(dir.path());
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "demo", "Demo").unwrap();
    rdm_ext_tasks::ops::create_task(
        &mut store,
        rdm_ext_tasks::ops::CreateTask {
            project: "demo",
            slug: "bug-fix",
            title: "Fix the Bug",
            priority: Priority::High,
            tags: Some(vec!["bug".to_string()]),
            body: Some("Bug details.\n"),
        },
    )
    .unwrap();
    rdm_ext_tasks::ops::create_task(
        &mut store,
        rdm_ext_tasks::ops::CreateTask {
            project: "demo",
            slug: "feature",
            title: "New Feature",
            priority: Priority::Low,
            ..Default::default()
        },
    )
    .unwrap();
    rdm_kernel::store::Store::commit(&mut store).unwrap();
    let state = AppState {
        host: crate::test_host(),
        loopback_only: false,
        plan_root: dir.path().to_path_buf(),
        ..Default::default()
    };
    (dir, state)
}

#[tokio::test]
async fn list_tasks_returns_all() {
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(
            Request::get("/projects/demo/tasks")
                .header("accept", "application/hal+json")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let body = to_bytes(response.into_body(), 65536).await.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let tasks = json["_embedded"]["tasks"].as_array().unwrap();
    assert_eq!(tasks.len(), 2);
}

#[tokio::test]
async fn list_tasks_filter_by_priority() {
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(
            Request::get("/projects/demo/tasks?priority=high")
                .header("accept", "application/hal+json")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let body = to_bytes(response.into_body(), 65536).await.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let tasks = json["_embedded"]["tasks"].as_array().unwrap();
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0]["priority"], "high");
}

#[tokio::test]
async fn list_tasks_filter_by_tag() {
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(
            Request::get("/projects/demo/tasks?tag=bug")
                .header("accept", "application/hal+json")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let body = to_bytes(response.into_body(), 65536).await.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let tasks = json["_embedded"]["tasks"].as_array().unwrap();
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0]["title"], "Fix the Bug");
}

#[tokio::test]
async fn list_tasks_invalid_status_returns_400() {
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(
            Request::get("/projects/demo/tasks?status=bogus")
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
async fn list_tasks_invalid_priority_returns_400() {
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(
            Request::get("/projects/demo/tasks?priority=bogus")
                .header("accept", "application/hal+json")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 400);
}

#[tokio::test]
async fn get_task_returns_detail() {
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(
            Request::get("/projects/demo/tasks/bug-fix")
                .header("accept", "application/hal+json")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let body = to_bytes(response.into_body(), 65536).await.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(json["slug"], "bug-fix");
    assert_eq!(json["title"], "Fix the Bug");
    assert_eq!(json["body"], "Bug details.\n");
    assert_eq!(json["_links"]["project"]["href"], "/projects/demo");
}

#[tokio::test]
async fn get_task_not_found() {
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(
            Request::get("/projects/demo/tasks/nonexistent")
                .header("accept", "application/hal+json")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 404);
}

#[tokio::test]
async fn list_tasks_project_not_found() {
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(
            Request::get("/projects/nonexistent/tasks")
                .header("accept", "application/hal+json")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 404);
}

#[tokio::test]
async fn list_tasks_returns_html() {
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(
            Request::get("/projects/demo/tasks")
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
    assert!(html.contains("Fix the Bug"));
    assert!(html.contains("New Feature"));
    assert!(html.contains("badge-high"));
}

#[tokio::test]
async fn get_task_returns_html() {
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(
            Request::get("/projects/demo/tasks/bug-fix")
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
    assert!(html.contains("Fix the Bug"));
    assert!(html.contains("Bug details."));
    assert!(html.contains("badge-high"));
    assert!(html.contains("#main-content"));
    assert!(html.contains("aria-current=\"page\""));
}

#[tokio::test]
async fn get_task_html_includes_status_edit_form() {
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(
            Request::get("/projects/demo/tasks/bug-fix")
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
    assert!(html.contains("action=\"/projects/demo/tasks/bug-fix\""));
    assert!(html.contains("<select id=\"task-status-edit\" name=\"status\">"));
    for s in [
        "open",
        "in-progress",
        "needs-review",
        "reviewed",
        "done",
        "wont-fix",
    ] {
        assert!(
            html.contains(&format!("value=\"{s}\"")),
            "missing option value={s} in:\n{html}"
        );
    }
    // Freshly created task — its status is "open"; verify it is marked selected.
    assert!(html.contains("value=\"open\" selected"));
}

#[tokio::test]
async fn get_task_html_includes_body_edit_form() {
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(
            Request::get("/projects/demo/tasks/bug-fix")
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
    assert!(html.contains("action=\"/projects/demo/tasks/bug-fix\""));
    assert!(html.contains("<textarea"));
    assert!(html.contains("name=\"body\""));
    // The raw markdown body must appear inside the textarea.
    assert!(
        html.contains("Bug details."),
        "raw markdown body missing in:\n{html}"
    );
}

#[tokio::test]
async fn get_task_html_tag_edit_form_renders_when_no_tags() {
    // `feature` task in setup() has no tags; tag editor should still render
    // with an empty input value and the Clear button still present.
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(
            Request::get("/projects/demo/tasks/feature")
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
    assert!(html.contains("id=\"task-tags-edit\""));
    assert!(
        html.contains("value=\"\""),
        "empty tag input value missing in:\n{html}"
    );
    assert!(html.contains("name=\"clear_tags\""));
}

#[tokio::test]
async fn get_task_html_includes_tag_edit_form() {
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(
            Request::get("/projects/demo/tasks/bug-fix")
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
    assert!(html.contains("action=\"/projects/demo/tasks/bug-fix\""));
    assert!(html.contains("name=\"tags\""));
    assert!(
        html.contains("value=\"bug\""),
        "missing pre-populated tag input value in:\n{html}"
    );
    assert!(
        html.contains("name=\"clear_tags\"") && html.contains("value=\"true\""),
        "missing clear_tags submitter in:\n{html}"
    );
}

#[tokio::test]
async fn get_task_404_returns_html_error() {
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(
            Request::get("/projects/demo/tasks/nonexistent")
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
async fn create_task_returns_201() {
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(post_json(
            "/projects/demo/tasks",
            r#"{"slug":"new-task","title":"New Task","priority":"high","tags":["ui"]}"#,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), 201);
    assert_eq!(
        response.headers().get("location").unwrap(),
        "/projects/demo/tasks/new-task"
    );
    let body = to_bytes(response.into_body(), 65536).await.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(json["slug"], "new-task");
    assert_eq!(json["title"], "New Task");
    assert_eq!(json["priority"], "high");
}

#[tokio::test]
async fn create_task_defaults_to_medium_priority() {
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(post_json(
            "/projects/demo/tasks",
            r#"{"slug":"bare","title":"Bare Task"}"#,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), 201);
    let body = to_bytes(response.into_body(), 65536).await.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(json["priority"], "medium");
}

#[tokio::test]
async fn create_task_duplicate_returns_409() {
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(post_json(
            "/projects/demo/tasks",
            r#"{"slug":"bug-fix","title":"Duplicate"}"#,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), 409);
}

#[tokio::test]
async fn create_task_missing_project_returns_404() {
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(post_json(
            "/projects/nonexistent/tasks",
            r#"{"slug":"x","title":"X"}"#,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), 404);
}

#[tokio::test]
async fn create_task_invalid_priority_returns_400() {
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(post_json(
            "/projects/demo/tasks",
            r#"{"slug":"x","title":"X","priority":"bogus"}"#,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), 400);
}

#[tokio::test]
async fn create_task_html_returns_303() {
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(
            Request::post("/projects/demo/tasks")
                .header("accept", "text/html")
                .header("content-type", "application/json")
                .body(axum::body::Body::from(
                    r#"{"slug":"new-task","title":"New Task"}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 303);
    assert_eq!(
        response.headers().get("location").unwrap(),
        "/projects/demo/tasks/new-task"
    );
}

#[tokio::test]
async fn update_task_status() {
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(patch_json(
            "/projects/demo/tasks/bug-fix",
            r#"{"status":"done"}"#,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let body = to_bytes(response.into_body(), 65536).await.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(json["status"], "done");
}

#[tokio::test]
async fn update_task_priority() {
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(patch_json(
            "/projects/demo/tasks/bug-fix",
            r#"{"priority":"critical"}"#,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let body = to_bytes(response.into_body(), 65536).await.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(json["priority"], "critical");
}

#[tokio::test]
async fn update_task_multiple_fields() {
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(patch_json(
            "/projects/demo/tasks/bug-fix",
            r#"{"status":"done","priority":"low","tags":["fixed"]}"#,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let body = to_bytes(response.into_body(), 65536).await.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(json["status"], "done");
    assert_eq!(json["priority"], "low");
    assert_eq!(json["tags"][0], "fixed");
}

#[tokio::test]
async fn update_task_not_found_returns_404() {
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(patch_json(
            "/projects/demo/tasks/nonexistent",
            r#"{"status":"done"}"#,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), 404);
}

#[tokio::test]
async fn update_task_invalid_status_returns_400() {
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(patch_json(
            "/projects/demo/tasks/bug-fix",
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
async fn patch_task_clears_body_with_empty_string() {
    let (_dir, state) = setup();
    let app = build_router(state.clone());
    let response = app
        .oneshot(patch_json(
            "/projects/demo/tasks/bug-fix",
            r#"{"clear_body":true}"#,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), 200);

    let app2 = build_router(state);
    let response = app2
        .oneshot(
            Request::get("/projects/demo/tasks/bug-fix")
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
async fn update_task_html_returns_303() {
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(
            Request::patch("/projects/demo/tasks/bug-fix")
                .header("accept", "text/html")
                .header("content-type", "application/json")
                .body(axum::body::Body::from(r#"{"status":"done"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 303);
    assert_eq!(
        response.headers().get("location").unwrap(),
        "/projects/demo/tasks/bug-fix"
    );
}

#[tokio::test]
async fn promote_task_returns_201() {
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(post_json(
            "/projects/demo/tasks/bug-fix/promote",
            r#"{"roadmap_slug":"bug-fix-roadmap"}"#,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), 201);
    assert_eq!(
        response.headers().get("location").unwrap(),
        "/projects/demo/roadmaps/bug-fix-roadmap"
    );
}

#[tokio::test]
async fn promote_task_old_task_gone() {
    let (_dir, state) = setup();
    let app = build_router(state.clone());
    // Promote the task
    let response = app
        .oneshot(post_json(
            "/projects/demo/tasks/bug-fix/promote",
            r#"{"roadmap_slug":"bug-fix-rm"}"#,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), 201);

    // Original task should be gone
    let app2 = build_router(state);
    let response = app2
        .oneshot(
            Request::get("/projects/demo/tasks/bug-fix")
                .header("accept", "application/hal+json")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 404);
}

#[tokio::test]
async fn promote_task_not_found_returns_404() {
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(post_json(
            "/projects/demo/tasks/nonexistent/promote",
            r#"{"roadmap_slug":"x"}"#,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), 404);
}

#[tokio::test]
async fn promote_task_html_returns_303() {
    let (_dir, state) = setup();
    let app = build_router(state);
    let response = app
        .oneshot(
            Request::post("/projects/demo/tasks/bug-fix/promote")
                .header("accept", "text/html")
                .header("content-type", "application/json")
                .body(axum::body::Body::from(r#"{"roadmap_slug":"bug-fix-rm"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 303);
    assert_eq!(
        response.headers().get("location").unwrap(),
        "/projects/demo/roadmaps/bug-fix-rm"
    );
}

/// Helper to set up a project with tasks in various statuses (open, done, wont-fix).
fn setup_with_completed() -> (TempDir, AppState) {
    let dir = TempDir::new().unwrap();
    let mut store = rdm_store_fs::FsStore::new(dir.path());
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "demo", "Demo").unwrap();
    rdm_ext_tasks::ops::create_task(
        &mut store,
        rdm_ext_tasks::ops::CreateTask {
            project: "demo",
            slug: "open-task",
            title: "Open Task",
            priority: Priority::Medium,
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_tasks::ops::create_task(
        &mut store,
        rdm_ext_tasks::ops::CreateTask {
            project: "demo",
            slug: "done-task",
            title: "Done Task",
            priority: Priority::Medium,
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_tasks::ops::update_task(
        &mut store,
        "demo",
        "done-task",
        Some(TaskStatus::Done),
        None,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    rdm_ext_tasks::ops::create_task(
        &mut store,
        rdm_ext_tasks::ops::CreateTask {
            project: "demo",
            slug: "wontfix-task",
            title: "Wont Fix Task",
            priority: Priority::Low,
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_tasks::ops::update_task(
        &mut store,
        "demo",
        "wontfix-task",
        Some(TaskStatus::WontFix),
        None,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    rdm_kernel::store::Store::commit(&mut store).unwrap();
    let state = AppState {
        host: crate::test_host(),
        loopback_only: false,
        plan_root: dir.path().to_path_buf(),
        ..Default::default()
    };
    (dir, state)
}

#[tokio::test]
async fn list_tasks_hides_completed_by_default_html() {
    let (_dir, state) = setup_with_completed();
    let app = build_router(state);
    let response = app
        .oneshot(
            Request::get("/projects/demo/tasks")
                .header("accept", "text/html")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let body = to_bytes(response.into_body(), 65536).await.unwrap();
    let html = String::from_utf8(body.to_vec()).unwrap();
    assert!(html.contains("Open Task"));
    assert!(!html.contains("Done Task"));
    assert!(!html.contains("Wont Fix Task"));
    assert!(html.contains("Show completed tasks"));
}

#[tokio::test]
async fn list_tasks_shows_completed_when_requested_html() {
    let (_dir, state) = setup_with_completed();
    let app = build_router(state);
    let response = app
        .oneshot(
            Request::get("/projects/demo/tasks?show_completed=true")
                .header("accept", "text/html")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let body = to_bytes(response.into_body(), 65536).await.unwrap();
    let html = String::from_utf8(body.to_vec()).unwrap();
    assert!(html.contains("Open Task"));
    assert!(html.contains("Done Task"));
    assert!(html.contains("Wont Fix Task"));
    assert!(html.contains("Hide completed tasks"));
}

#[tokio::test]
async fn list_tasks_hides_completed_by_default_hal() {
    let (_dir, state) = setup_with_completed();
    let app = build_router(state);
    let response = app
        .oneshot(
            Request::get("/projects/demo/tasks")
                .header("accept", "application/hal+json")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let body = to_bytes(response.into_body(), 65536).await.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let tasks = json["_embedded"]["tasks"].as_array().unwrap();
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0]["title"], "Open Task");
}

/// `status` alone decides what is listed: `show_completed` is only the
/// default for a request without one.
#[tokio::test]
async fn list_tasks_filters_by_a_completed_status() {
    let (_dir, state) = setup_with_completed();
    for (query, expected) in [
        ("status=done", vec!["done-task"]),
        ("status=all", vec!["done-task", "open-task", "wontfix-task"]),
        ("status=done&show_completed=false", vec!["done-task"]),
    ] {
        let response = build_router(state.clone())
            .oneshot(
                Request::get(format!("/projects/demo/tasks?{query}"))
                    .header("accept", "application/hal+json")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 200, "{query}");
        let body = to_bytes(response.into_body(), 65536).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        let mut slugs: Vec<&str> = json["_embedded"]["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|task| task["slug"].as_str().unwrap())
            .collect();
        slugs.sort_unstable();
        assert_eq!(slugs, expected, "{query}");
    }
}

#[tokio::test]
async fn list_tasks_shows_completed_when_requested_hal() {
    let (_dir, state) = setup_with_completed();
    let app = build_router(state);
    let response = app
        .oneshot(
            Request::get("/projects/demo/tasks?show_completed=true")
                .header("accept", "application/hal+json")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let body = to_bytes(response.into_body(), 65536).await.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let tasks = json["_embedded"]["tasks"].as_array().unwrap();
    assert_eq!(tasks.len(), 3);
}

// -- reviews section & open-review counts --

use rdm_core::model::ReviewTarget;
use rdm_ext_reviews::model::{Anchor, Verdict};

/// Authors a review of the `bug-fix` task via core ops; returns its id.
fn author_review(state: &AppState, anchor: Option<Anchor>, submit: bool) -> String {
    let mut store = state.store();
    let doc = rdm_ext_reviews::ops::create_review(
        &mut crate::test_hosted(&mut store, &mut crate::test_host().host()),
        rdm_ext_reviews::ops::CreateReview {
            project: "demo",
            author: "reviewer",
            target: ReviewTarget::Item(ItemRef::Task {
                slug: "bug-fix".to_string(),
            }),
            body: Some("Task review summary."),
            implements: None,
            change_branch: None,
            follows: None,
            rechecked: &[],
            guidance: None,
        },
    )
    .unwrap();
    let id = doc.frontmatter.id.clone();
    rdm_ext_reviews::ops::add_comment(
        &mut crate::test_hosted(&mut store, &mut crate::test_host().host()),
        rdm_ext_reviews::ops::AddComment {
            project: "demo",
            review_id: &id,
            body: "Look at this.",
            doc: None,
            anchor,
            ..Default::default()
        },
    )
    .unwrap();
    if submit {
        rdm_ext_reviews::ops::submit_review(
            &mut crate::test_hosted(&mut store, &mut crate::test_host().host()),
            "demo",
            &id,
            Some(Verdict::Approve),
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
async fn get_task_html_renders_reviews_section_with_highlight() {
    let (_dir, state) = setup();
    let id = author_review(
        &state,
        Some(Anchor::TextQuote {
            quote: "Bug details.".to_string(),
            prefix: String::new(),
            suffix: String::new(),
        }),
        true,
    );
    let html = get_html(&state, "/projects/demo/tasks/bug-fix").await;
    assert!(html.contains(r#"<section id="reviews""#), "got: {html}");
    assert!(html.contains(r#"badge-approve">Approve</span>"#));
    assert!(html.contains("Task review summary."));
    assert!(html.contains("Look at this."));
    assert!(html.contains(&format!(
        r#"<mark class="rdm-anchor" data-rdm-anchor="{id}-c1">Bug details.</mark>"#
    )));
}

/// Sends a JSON `POST` through the router, asserting `status`, and
/// returns the parsed response body.
async fn post_json_ok(
    state: &AppState,
    uri: &str,
    body: serde_json::Value,
    status: u16,
) -> serde_json::Value {
    let response = build_router(state.clone())
        .oneshot(
            Request::post(uri)
                .header("accept", "application/hal+json")
                .header("content-type", "application/json")
                .body(axum::body::Body::from(body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), status, "{uri}");
    let bytes = to_bytes(response.into_body(), 262144).await.unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

/// A comment added over REST with `line` renders its range label and the
/// captured snippet in the task page's Reviews section once submitted.
#[tokio::test]
async fn get_task_html_renders_a_line_anchored_comment_range_and_snippet() {
    let (_dir, state) = setup();
    {
        let mut store = rdm_store_fs::FsStore::new(&state.plan_root);
        let mut task = rdm_ext_tasks::io::load_task(&store, "demo", "bug-fix").unwrap();
        task.body = "Bug details.\nStep two.\nStep three.\n".to_string();
        rdm_ext_tasks::io::write_task(&mut store, "demo", "bug-fix", &task).unwrap();
        rdm_kernel::store::Store::commit(&mut store).unwrap();
    }
    let review = post_json_ok(
        &state,
        "/projects/demo/reviews",
        serde_json::json!({ "target": "task/bug-fix", "author": "reviewer" }),
        201,
    )
    .await;
    let id = review["id"].as_str().unwrap().to_string();
    post_json_ok(
        &state,
        &format!("/projects/demo/reviews/{id}/comments"),
        serde_json::json!({ "body": "Look at these lines.", "line": "2-3" }),
        201,
    )
    .await;
    post_json_ok(
        &state,
        &format!("/projects/demo/reviews/{id}/submit"),
        serde_json::json!({ "verdict": "approve" }),
        200,
    )
    .await;

    let html = get_html(&state, "/projects/demo/tasks/bug-fix").await;
    assert!(
        html.contains(r#"<p class="anchor-label anchor-lines">lines 2-3</p>"#),
        "got: {html}"
    );
    assert!(
        html.contains("Step two.\nStep three.</blockquote>"),
        "got: {html}"
    );
    assert!(html.contains("Look at these lines."), "got: {html}");
}

/// An `rdm:` link written inside a review summary or comment body must
/// get the same item/broken rewrite as roadmap/phase/task bodies, never
/// a raw `rdm:`-scheme href (which no browser can navigate).
#[tokio::test]
async fn get_task_html_renders_rdm_links_in_review_bodies() {
    let (_dir, state) = setup();
    let mut store = state.store();
    let doc = rdm_ext_reviews::ops::create_review(
        &mut crate::test_hosted(&mut store, &mut crate::test_host().host()),
        rdm_ext_reviews::ops::CreateReview {
            project: "demo",
            author: "reviewer",
            target: ReviewTarget::Item(ItemRef::Task {
                slug: "bug-fix".to_string(),
            }),
            body: Some("See [the other task](rdm:task/feature) for context."),
            implements: None,
            change_branch: None,
            follows: None,
            rechecked: &[],
            guidance: None,
        },
    )
    .unwrap();
    let id = doc.frontmatter.id.clone();
    rdm_ext_reviews::ops::add_comment(
        &mut crate::test_hosted(&mut store, &mut crate::test_host().host()),
        rdm_ext_reviews::ops::AddComment {
            project: "demo",
            review_id: &id,
            body: "Also see [a ghost](rdm:task/does-not-exist).",
            doc: None,
            anchor: None,
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_reviews::ops::submit_review(
        &mut crate::test_hosted(&mut store, &mut crate::test_host().host()),
        "demo",
        &id,
        Some(Verdict::Comment),
    )
    .unwrap();
    rdm_kernel::store::Store::commit(&mut store).unwrap();

    let html = get_html(&state, "/projects/demo/tasks/bug-fix").await;
    assert!(
            html.contains(
                r#"<a class="rdm-link-item rdm-status-open" href="/projects/demo/tasks/feature">the other task</a>"#
            ),
            "review summary link did not get item-link markup: {html}"
        );
    assert!(
            html.contains(r#"<span class="rdm-link-broken" title="target not found: task/does-not-exist">a ghost</span>"#),
            "review comment link did not get broken-link markup: {html}"
        );
    assert!(
        !html.contains("href=\"rdm:"),
        "a raw, non-navigable rdm: href leaked into the rendered page: {html}"
    );
}

/// Reviewer-controlled fields (author, anchor quote) must render
/// entity-escaped: Askama auto-escaping is the XSS boundary for review
/// content, so pin it.
#[tokio::test]
async fn get_task_html_escapes_reviewer_controlled_fields() {
    let (_dir, state) = setup();
    let mut store = state.store();
    let doc = rdm_ext_reviews::ops::create_review(
        &mut crate::test_hosted(&mut store, &mut crate::test_host().host()),
        rdm_ext_reviews::ops::CreateReview {
            project: "demo",
            author: "<script>alert(1)</script>",
            target: ReviewTarget::Item(ItemRef::Task {
                slug: "bug-fix".to_string(),
            }),
            body: Some("Summary."),
            implements: None,
            change_branch: None,
            follows: None,
            rechecked: &[],
            guidance: None,
        },
    )
    .unwrap();
    let id = doc.frontmatter.id.clone();
    // The quote does not occur in the task body, so it renders through
    // the unresolved stored-quote preview path.
    rdm_ext_reviews::ops::add_comment(
        &mut crate::test_hosted(&mut store, &mut crate::test_host().host()),
        rdm_ext_reviews::ops::AddComment {
            project: "demo",
            review_id: &id,
            body: "Hostile quote.",
            doc: None,
            anchor: Some(Anchor::TextQuote {
                quote: "<b>x</b>".to_string(),
                prefix: String::new(),
                suffix: String::new(),
            }),
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_reviews::ops::submit_review(
        &mut crate::test_hosted(&mut store, &mut crate::test_host().host()),
        "demo",
        &id,
        Some(Verdict::Comment),
    )
    .unwrap();
    rdm_kernel::store::Store::commit(&mut store).unwrap();

    let html = get_html(&state, "/projects/demo/tasks/bug-fix").await;
    // Askama escapes with numeric character references.
    assert!(
        html.contains("&#60;script&#62;alert(1)&#60;/script&#62;"),
        "author must render entity-escaped: {html}"
    );
    assert!(
        !html.contains("<script>alert(1)</script>"),
        "raw author markup must never reach the page: {html}"
    );
    assert!(
        html.contains("&#60;b&#62;x&#60;/b&#62;"),
        "quote must render entity-escaped: {html}"
    );
    assert!(
        !html.contains("<b>x</b>"),
        "raw quote markup must never reach the page: {html}"
    );
}

#[tokio::test]
async fn get_task_html_hides_draft_reviews() {
    let (_dir, state) = setup();
    author_review(&state, None, false);
    let html = get_html(&state, "/projects/demo/tasks/bug-fix").await;
    assert!(!html.contains(r#"<section id="reviews""#), "got: {html}");
    assert!(!html.contains("Look at this."));
}

#[tokio::test]
async fn list_tasks_html_shows_open_review_counts() {
    let (_dir, state) = setup();
    author_review(&state, None, true);
    let html = get_html(&state, "/projects/demo/tasks").await;
    assert!(
        html.contains(r#"<th scope="col">Reviews</th>"#),
        "got: {html}"
    );
    assert!(
        html.contains(r#"<a href="/projects/demo/tasks/bug-fix#reviews">1 open (1 comments)</a>"#),
        "got: {html}"
    );
}

#[tokio::test]
async fn list_tasks_html_dash_when_no_open_reviews() {
    let (_dir, state) = setup();
    let html = get_html(&state, "/projects/demo/tasks").await;
    assert!(
        !html.contains("#reviews\">"),
        "no count link without open reviews: {html}"
    );
}

// -- draft panel --

#[tokio::test]
async fn get_task_html_shows_start_review_form_when_no_draft() {
    let (_dir, state) = setup();
    let html = get_html(&state, "/projects/demo/tasks/bug-fix").await;
    assert!(html.contains(r#"id="review-draft""#), "got: {html}");
    assert!(html.contains(r#"action="/projects/demo/reviews/form""#));
    assert!(html.contains(r#"value="task/bug-fix""#));
    assert!(html.contains(r#"<label for="review-author""#));
    // Task pages have no doc-scope dropdown.
    assert!(!html.contains("draft-new-comment-doc"));
}

/// Exclusive render modes on the task page: an open draft switches
/// the body from phase-6 inline highlights to `rdm-src` selection
/// annotations; without a draft (pinned by
/// `get_task_html_renders_reviews_section_with_highlight`) the
/// highlight renders and no annotations do.
#[tokio::test]
async fn get_task_html_annotates_body_when_draft_open() {
    let (_dir, state) = setup();
    // A submitted review whose anchor resolves...
    author_review(
        &state,
        Some(Anchor::TextQuote {
            quote: "Bug details.".to_string(),
            prefix: String::new(),
            suffix: String::new(),
        }),
        true,
    );
    // ...and the viewer's own open draft.
    author_review(&state, None, false);
    let response = build_router(state.clone())
        .oneshot(
            Request::get("/projects/demo/tasks/bug-fix")
                .header("accept", "text/html")
                .header("cookie", "rdm_author=reviewer")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let body = to_bytes(response.into_body(), 262144).await.unwrap();
    let html = String::from_utf8(body.to_vec()).unwrap();
    assert!(
        html.contains(r#"<div class="body-content" data-rdm-annotated>"#),
        "{html}"
    );
    assert!(html.contains(r#"<span class="rdm-src" data-so="#), "{html}");
    assert!(!html.contains("<mark"), "exclusive modes: {html}");
    assert!(html.contains("data-rdm-anchor-action="), "{html}");
}

/// AC5: a task referenced by a phase's `rdm:` link shows a "Referenced
/// by" section listing that phase.
#[tokio::test]
async fn get_task_html_shows_referenced_by_section() {
    let (_dir, state) = setup();
    let mut store = state.store();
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
            slug: "design",
            title: "Design",
            number: Some(1),
            body: Some("See [the bug](rdm:task/bug-fix)."),
            ..Default::default()
        },
    )
    .unwrap();
    rdm_kernel::store::Store::commit(&mut store).unwrap();

    let html = get_html(&state, "/projects/demo/tasks/bug-fix").await;
    assert!(html.contains("Referenced by"), "got: {html}");
    assert!(
        html.contains(
            r#"<a href="/projects/demo/roadmaps/alpha/phases/phase-1-design">Phase 1: Design</a>"#
        ),
        "got: {html}"
    );
}

/// AC5: the section is absent entirely when there are no backlinks.
#[tokio::test]
async fn get_task_html_omits_referenced_by_when_no_backlinks() {
    let (_dir, state) = setup();
    let html = get_html(&state, "/projects/demo/tasks/bug-fix").await;
    assert!(!html.contains("Referenced by"), "got: {html}");
    assert!(!html.contains("referenced-by-section"), "got: {html}");
}

/// AC6: the JSON detail response carries resolved outgoing links and
/// backlinks as HAL `_links`/`_embedded`.
#[tokio::test]
async fn get_task_json_includes_link_relations() {
    let (_dir, state) = setup();
    let mut store = state.store();
    rdm_ext_tasks::ops::update_task(
        &mut store,
        "demo",
        "bug-fix",
        None,
        None,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Set("See [the feature](rdm:task/feature) too.".to_string()),
        None,
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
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
            slug: "design",
            title: "Design",
            number: Some(1),
            body: Some("See [the bug](rdm:task/bug-fix)."),
            ..Default::default()
        },
    )
    .unwrap();
    rdm_kernel::store::Store::commit(&mut store).unwrap();

    let response = build_router(state.clone())
        .oneshot(
            Request::get("/projects/demo/tasks/bug-fix")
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
        "/projects/demo/tasks/feature"
    );
    let links_embedded = json["_embedded"]["links"].as_array().unwrap();
    assert_eq!(links_embedded.len(), 1);
    assert_eq!(links_embedded[0]["kind"], "item");
    assert_eq!(links_embedded[0]["exists"], true);

    assert_eq!(
        json["_links"]["rdm:backlink"]["href"],
        "/projects/demo/roadmaps/alpha/phases/phase-1-design"
    );
    let backlinks_embedded = json["_embedded"]["backlinks"].as_array().unwrap();
    assert_eq!(backlinks_embedded.len(), 1);
    assert_eq!(backlinks_embedded[0]["kind"], "phase");
}
