use crate::support;

use rdm_extkit::test_support::seed::{SeedTask, seed_task, set_task_status};
use std::net::SocketAddr;

use rdm_core::model::Priority;
use rdm_ext_roadmaps::model::PhaseStatus;
use rdm_store_fs::FsStore;
use reqwest::Client;
use tempfile::TempDir;

/// Spawn a real TCP server with seeded data. Returns TempDir (must outlive the test),
/// the bound address, and a reqwest client.
async fn spawn_server() -> (TempDir, SocketAddr, Client) {
    let dir = TempDir::new().unwrap();
    let mut store = FsStore::new(dir.path());
    rdm_core::ops::init::init(&mut store).unwrap();

    // Seed data
    rdm_core::ops::project::create_project(&mut store, "demo", "Demo Project").unwrap();
    rdm_extkit::test_support::seed::seed_roadmap(
        &mut store,
        rdm_extkit::test_support::seed::SeedRoadmap {
            project: "demo",
            slug: "api",
            title: "API Roadmap",
            body: Some("API roadmap body."),
            ..Default::default()
        },
    )
    .unwrap();
    rdm_extkit::test_support::seed::seed_phase(
        &mut store,
        rdm_extkit::test_support::seed::SeedPhase {
            project: "demo",
            roadmap: "api",
            slug: "design",
            title: "Design Phase",
            number: Some(1),
            body: Some("Design details."),
            ..Default::default()
        },
    )
    .unwrap();
    rdm_extkit::test_support::seed::seed_phase(
        &mut store,
        rdm_extkit::test_support::seed::SeedPhase {
            project: "demo",
            roadmap: "api",
            slug: "build",
            title: "Build Phase",
            number: Some(2),
            ..Default::default()
        },
    )
    .unwrap();
    rdm_extkit::test_support::seed::set_phase_status(
        &mut store,
        support::host().kinds(),
        "demo",
        "api",
        "phase-1-design",
        "done",
    )
    .unwrap();
    seed_task(
        &mut store,
        SeedTask {
            project: "demo",
            slug: "bug-1",
            title: "Fix Bug One",
            priority: Priority::High,
            tags: Some(vec!["bug".to_string()]),
            body: Some("Bug details."),
            close_reason: None,
        },
    )
    .unwrap();
    seed_task(
        &mut store,
        SeedTask {
            project: "demo",
            slug: "feature-1",
            title: "Add Feature One",
            priority: Priority::Low,
            ..Default::default()
        },
    )
    .unwrap();
    rdm_kernel::store::Store::commit(&mut store).unwrap();

    let state = rdm_server::state::AppState {
        host: support::host(),
        plan_root: dir.path().to_path_buf(),
        ..Default::default()
    };
    let app = rdm_server::router::build_router(state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();

    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    let client = Client::new();
    (dir, addr, client)
}

fn url(addr: SocketAddr, path: &str) -> String {
    format!("http://{addr}{path}")
}

// ── Step 3: Read endpoint tests ───────────────────────────────────────────────

#[tokio::test]
async fn healthz_returns_200() {
    let (_dir, addr, client) = spawn_server().await;
    let resp = client.get(url(addr, "/healthz")).send().await.unwrap();
    assert_eq!(resp.status(), 200);
}

#[tokio::test]
async fn root_hal_json_has_links() {
    let (_dir, addr, client) = spawn_server().await;
    let resp = client
        .get(url(addr, "/"))
        .header("accept", "application/hal+json")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let json: serde_json::Value = resp.json().await.unwrap();
    assert!(json["_links"]["self"]["href"].is_string());
}

#[tokio::test]
async fn root_html_returns_doctype() {
    let (_dir, addr, client) = spawn_server().await;
    let resp = client
        .get(url(addr, "/"))
        .header("accept", "text/html")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let body = resp.text().await.unwrap();
    assert!(body.contains("<!DOCTYPE html>"));
}

#[tokio::test]
async fn projects_hal_json() {
    let (_dir, addr, client) = spawn_server().await;
    let resp = client
        .get(url(addr, "/projects"))
        .header("accept", "application/hal+json")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let json: serde_json::Value = resp.json().await.unwrap();
    let projects = json["_embedded"]["projects"].as_array().unwrap();
    assert_eq!(projects.len(), 1);
    assert_eq!(projects[0]["name"], "demo");
}

#[tokio::test]
async fn projects_html() {
    let (_dir, addr, client) = spawn_server().await;
    let resp = client
        .get(url(addr, "/projects"))
        .header("accept", "text/html")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let body = resp.text().await.unwrap();
    assert!(body.contains("<!DOCTYPE html>"));
    assert!(body.contains("Demo Project"));
}

#[tokio::test]
async fn roadmaps_hal_json() {
    let (_dir, addr, client) = spawn_server().await;
    let resp = client
        .get(url(addr, "/projects/demo/roadmaps"))
        .header("accept", "application/hal+json")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let json: serde_json::Value = resp.json().await.unwrap();
    let roadmaps = json["_embedded"]["roadmaps"].as_array().unwrap();
    assert_eq!(roadmaps.len(), 1);
    assert_eq!(roadmaps[0]["slug"], "api");
}

#[tokio::test]
async fn roadmaps_html() {
    let (_dir, addr, client) = spawn_server().await;
    let resp = client
        .get(url(addr, "/projects/demo/roadmaps"))
        .header("accept", "text/html")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let body = resp.text().await.unwrap();
    assert!(body.contains("<!DOCTYPE html>"));
    assert!(body.contains("API Roadmap"));
}

#[tokio::test]
async fn roadmap_detail_with_embedded_phases() {
    let (_dir, addr, client) = spawn_server().await;
    let resp = client
        .get(url(addr, "/projects/demo/roadmaps/api"))
        .header("accept", "application/hal+json")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let json: serde_json::Value = resp.json().await.unwrap();
    assert_eq!(json["slug"], "api");
    let phases = json["_embedded"]["phases"].as_array().unwrap();
    assert_eq!(phases.len(), 2);
}

#[tokio::test]
async fn phase_detail_hal_json() {
    let (_dir, addr, client) = spawn_server().await;
    let resp = client
        .get(url(
            addr,
            "/projects/demo/roadmaps/api/phases/phase-1-design",
        ))
        .header("accept", "application/hal+json")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let json: serde_json::Value = resp.json().await.unwrap();
    assert_eq!(json["phase"], 1);
    assert_eq!(json["title"], "Design Phase");
    assert_eq!(json["status"], "done");
}

#[tokio::test]
async fn phase_detail_html() {
    let (_dir, addr, client) = spawn_server().await;
    let resp = client
        .get(url(
            addr,
            "/projects/demo/roadmaps/api/phases/phase-1-design",
        ))
        .header("accept", "text/html")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let body = resp.text().await.unwrap();
    assert!(body.contains("<!DOCTYPE html>"));
    assert!(body.contains("Design Phase"));
}

#[tokio::test]
async fn tasks_hal_json() {
    let (_dir, addr, client) = spawn_server().await;
    let resp = client
        .get(url(addr, "/projects/demo/tasks"))
        .header("accept", "application/hal+json")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let json: serde_json::Value = resp.json().await.unwrap();
    let tasks = json["_embedded"]["tasks"].as_array().unwrap();
    assert_eq!(tasks.len(), 2);
}

#[tokio::test]
async fn tasks_html() {
    let (_dir, addr, client) = spawn_server().await;
    let resp = client
        .get(url(addr, "/projects/demo/tasks"))
        .header("accept", "text/html")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let body = resp.text().await.unwrap();
    assert!(body.contains("<!DOCTYPE html>"));
    assert!(body.contains("Fix Bug One"));
}

#[tokio::test]
async fn tasks_filter_by_priority() {
    let (_dir, addr, client) = spawn_server().await;
    let resp = client
        .get(url(addr, "/projects/demo/tasks?priority=high"))
        .header("accept", "application/hal+json")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let json: serde_json::Value = resp.json().await.unwrap();
    let tasks = json["_embedded"]["tasks"].as_array().unwrap();
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0]["priority"], "high");
}

#[tokio::test]
async fn tasks_default_filter_shows_active_only() {
    use rdm_ext_tasks::model::TaskStatus;

    // Stand up a fresh plan repo with one task in every status.
    let dir = TempDir::new().unwrap();
    let mut store = FsStore::new(dir.path());
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "demo", "Demo Project").unwrap();

    let seed = [
        ("open-task", "Open Task", None),
        (
            "in-progress-task",
            "In Progress Task",
            Some(TaskStatus::InProgress),
        ),
        (
            "needs-review-task",
            "Needs Review Task",
            Some(TaskStatus::NeedsReview),
        ),
        ("reviewed-task", "Reviewed Task", Some(TaskStatus::Reviewed)),
        ("done-task", "Done Task", Some(TaskStatus::Done)),
        ("wont-fix-task", "Wont Fix Task", Some(TaskStatus::WontFix)),
    ];
    for (slug, title, status) in seed {
        seed_task(
            &mut store,
            SeedTask {
                project: "demo",
                slug,
                title,
                priority: Priority::Medium,
                ..Default::default()
            },
        )
        .unwrap();
        if let Some(status) = status {
            set_task_status(
                &mut store,
                support::host().kinds(),
                "demo",
                slug,
                &status.to_string(),
            )
            .unwrap();
        }
    }
    rdm_kernel::store::Store::commit(&mut store).unwrap();

    let state = rdm_server::state::AppState {
        host: support::host(),
        plan_root: dir.path().to_path_buf(),
        ..Default::default()
    };
    let app = rdm_server::router::build_router(state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    // No status / show_completed params: only non-terminal tasks come back.
    let resp = Client::new()
        .get(url(addr, "/projects/demo/tasks"))
        .header("accept", "application/hal+json")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let json: serde_json::Value = resp.json().await.unwrap();
    let tasks = json["_embedded"]["tasks"].as_array().unwrap();
    assert_eq!(tasks.len(), 4, "expected exactly the four active tasks");

    let titles: Vec<&str> = tasks.iter().filter_map(|t| t["title"].as_str()).collect();
    assert!(titles.contains(&"Open Task"));
    assert!(titles.contains(&"In Progress Task"));
    assert!(titles.contains(&"Needs Review Task"));
    assert!(titles.contains(&"Reviewed Task"));
    assert!(!titles.contains(&"Done Task"));
    assert!(!titles.contains(&"Wont Fix Task"));
}

#[tokio::test]
async fn task_detail_hal_json() {
    let (_dir, addr, client) = spawn_server().await;
    let resp = client
        .get(url(addr, "/projects/demo/tasks/bug-1"))
        .header("accept", "application/hal+json")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let json: serde_json::Value = resp.json().await.unwrap();
    assert_eq!(json["slug"], "bug-1");
    assert_eq!(json["title"], "Fix Bug One");
}

#[tokio::test]
async fn task_detail_html() {
    let (_dir, addr, client) = spawn_server().await;
    let resp = client
        .get(url(addr, "/projects/demo/tasks/bug-1"))
        .header("accept", "text/html")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let body = resp.text().await.unwrap();
    assert!(body.contains("<!DOCTYPE html>"));
    assert!(body.contains("Fix Bug One"));
}

#[tokio::test]
async fn content_negotiation_no_accept_defaults_to_html() {
    let (_dir, addr, client) = spawn_server().await;
    let resp = client.get(url(addr, "/")).send().await.unwrap();
    assert_eq!(resp.status(), 200);
    let ct = resp
        .headers()
        .get("content-type")
        .unwrap()
        .to_str()
        .unwrap();
    assert!(ct.contains("text/html"));
}

#[tokio::test]
async fn content_negotiation_wildcard_defaults_to_html() {
    let (_dir, addr, client) = spawn_server().await;
    let resp = client
        .get(url(addr, "/"))
        .header("accept", "*/*")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let ct = resp
        .headers()
        .get("content-type")
        .unwrap()
        .to_str()
        .unwrap();
    assert!(ct.contains("text/html"));
}

#[tokio::test]
async fn content_negotiation_explicit_hal_json() {
    let (_dir, addr, client) = spawn_server().await;
    let resp = client
        .get(url(addr, "/"))
        .header("accept", "application/hal+json")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let ct = resp
        .headers()
        .get("content-type")
        .unwrap()
        .to_str()
        .unwrap();
    assert!(ct.contains("application/hal+json"));
}

// ── Step 4: Write endpoint tests ──────────────────────────────────────────────

#[tokio::test]
async fn create_project_returns_201_and_exists_on_disk() {
    let (dir, addr, client) = spawn_server().await;
    let resp = client
        .post(url(addr, "/projects"))
        .header("accept", "application/hal+json")
        .json(&serde_json::json!({"name": "new-proj", "title": "New Project"}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 201);
    assert!(resp.headers().get("location").is_some());

    // Verify on disk
    let store = FsStore::new(dir.path());
    let doc = rdm_core::io::load_project(&store, "new-proj").unwrap();
    assert_eq!(doc.frontmatter.title, "New Project");
}

#[tokio::test]
async fn create_roadmap_returns_201_and_exists_on_disk() {
    let (dir, addr, client) = spawn_server().await;
    let resp = client
        .post(url(addr, "/projects/demo/roadmaps"))
        .header("accept", "application/hal+json")
        .json(&serde_json::json!({"slug": "new-rm", "title": "New Roadmap"}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 201);
    assert!(resp.headers().get("location").is_some());

    let store = FsStore::new(dir.path());
    let doc = rdm_ext_roadmaps::io::load_roadmap(&store, "demo", "new-rm").unwrap();
    assert_eq!(doc.frontmatter.title, "New Roadmap");
}

#[tokio::test]
async fn create_phase_returns_201_and_exists_on_disk() {
    let (dir, addr, client) = spawn_server().await;
    let resp = client
        .post(url(addr, "/projects/demo/roadmaps/api/phases"))
        .header("accept", "application/hal+json")
        .json(&serde_json::json!({"slug": "test-ph", "title": "Test Phase", "number": 3}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 201);
    assert!(resp.headers().get("location").is_some());

    let store = FsStore::new(dir.path());
    let doc = rdm_ext_roadmaps::io::load_phase(&store, "demo", "api", "test-ph").unwrap();
    assert_eq!(doc.frontmatter.title, "Test Phase");
}

#[tokio::test]
async fn create_task_returns_201_and_exists_on_disk() {
    let (dir, addr, client) = spawn_server().await;
    let resp = client
        .post(url(addr, "/projects/demo/tasks"))
        .header("accept", "application/hal+json")
        .json(&serde_json::json!({"slug": "new-task", "title": "New Task"}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 201);
    let location = resp.headers().get("location").unwrap().to_str().unwrap();
    assert_eq!(location, "/projects/demo/tasks/new-task");

    let store = FsStore::new(dir.path());
    let doc = rdm_ext_tasks::io::load_task(&store, "demo", "new-task").unwrap();
    assert_eq!(doc.frontmatter.title, "New Task");
}

#[tokio::test]
async fn create_task_duplicate_returns_409() {
    let (_dir, addr, client) = spawn_server().await;
    let resp = client
        .post(url(addr, "/projects/demo/tasks"))
        .header("accept", "application/hal+json")
        .json(&serde_json::json!({"slug": "bug-1", "title": "Duplicate"}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 409);
    let json: serde_json::Value = resp.json().await.unwrap();
    assert_eq!(json["status"], 409);
}

#[tokio::test]
async fn update_task_status_via_patch() {
    let (dir, addr, client) = spawn_server().await;
    let resp = client
        .patch(url(addr, "/projects/demo/tasks/bug-1"))
        .header("accept", "application/hal+json")
        .json(&serde_json::json!({"status": "done"}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let json: serde_json::Value = resp.json().await.unwrap();
    assert_eq!(json["status"], "done");

    // Verify on disk
    let store = FsStore::new(dir.path());
    let doc = rdm_ext_tasks::io::load_task(&store, "demo", "bug-1").unwrap();
    assert_eq!(doc.frontmatter.status.to_string(), "done");
}

#[tokio::test]
async fn update_phase_via_patch() {
    let (dir, addr, client) = spawn_server().await;
    let resp = client
        .patch(url(
            addr,
            "/projects/demo/roadmaps/api/phases/phase-2-build",
        ))
        .header("accept", "application/hal+json")
        .json(&serde_json::json!({"status": "in-progress"}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let json: serde_json::Value = resp.json().await.unwrap();
    assert_eq!(json["status"], "in-progress");

    let store = FsStore::new(dir.path());
    let doc = rdm_ext_roadmaps::io::load_phase(&store, "demo", "api", "phase-2-build").unwrap();
    assert_eq!(doc.frontmatter.status, PhaseStatus::InProgress);
}

#[tokio::test]
async fn promote_task_returns_201_and_removes_task() {
    let (dir, addr, client) = spawn_server().await;
    let resp = client
        .post(url(addr, "/projects/demo/tasks/bug-1/promote"))
        .header("accept", "application/hal+json")
        .json(&serde_json::json!({"roadmap_slug": "bug-1-roadmap"}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 201);
    let location = resp.headers().get("location").unwrap().to_str().unwrap();
    assert_eq!(location, "/projects/demo/roadmaps/bug-1-roadmap");

    // Old task should be gone
    let store = FsStore::new(dir.path());
    assert!(rdm_ext_tasks::io::load_task(&store, "demo", "bug-1").is_err());
    // New roadmap should exist
    assert!(rdm_ext_roadmaps::io::load_roadmap(&store, "demo", "bug-1-roadmap").is_ok());
}

#[tokio::test]
async fn malformed_json_returns_422() {
    let (_dir, addr, client) = spawn_server().await;
    let resp = client
        .post(url(addr, "/projects/demo/tasks"))
        .header("accept", "application/hal+json")
        .header("content-type", "application/json")
        .body(r#"{"bad":true}"#)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 422);
    let json: serde_json::Value = resp.json().await.unwrap();
    assert_eq!(json["status"], 422);
}

#[tokio::test]
async fn invalid_status_value_returns_400() {
    let (_dir, addr, client) = spawn_server().await;
    let resp = client
        .patch(url(addr, "/projects/demo/tasks/bug-1"))
        .header("accept", "application/hal+json")
        .json(&serde_json::json!({"status": "invalid-status"}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 400);
}

#[tokio::test]
async fn post_with_html_accept_returns_303() {
    let (_dir, addr, _client) = spawn_server().await;
    // Use a no-redirect client to verify 303
    let client_no_redirect = Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();
    let resp = client_no_redirect
        .post(url(addr, "/projects/demo/tasks"))
        .header("accept", "text/html")
        .json(&serde_json::json!({"slug": "html-task", "title": "HTML Task"}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 303);
    assert!(resp.headers().get("location").is_some());
}

// ── Roadmap priority tests ────────────────────────────────────────────────────

#[tokio::test]
async fn create_roadmap_with_priority() {
    let (dir, addr, client) = spawn_server().await;
    let resp = client
        .post(url(addr, "/projects/demo/roadmaps"))
        .header("accept", "application/hal+json")
        .json(&serde_json::json!({"slug": "urgent", "title": "Urgent", "priority": "high"}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 201);
    let json: serde_json::Value = resp.json().await.unwrap();
    assert_eq!(json["priority"], "high");

    let store = FsStore::new(dir.path());
    let doc = rdm_ext_roadmaps::io::load_roadmap(&store, "demo", "urgent").unwrap();
    assert_eq!(doc.frontmatter.priority, Some(Priority::High));
}

#[tokio::test]
async fn list_roadmaps_includes_priority() {
    let (_dir, addr, client) = spawn_server().await;
    // Create a roadmap with priority
    client
        .post(url(addr, "/projects/demo/roadmaps"))
        .header("accept", "application/hal+json")
        .json(&serde_json::json!({"slug": "urgent", "title": "Urgent", "priority": "critical"}))
        .send()
        .await
        .unwrap();

    let resp = client
        .get(url(addr, "/projects/demo/roadmaps"))
        .header("accept", "application/hal+json")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let json: serde_json::Value = resp.json().await.unwrap();
    let roadmaps = json["_embedded"]["roadmaps"].as_array().unwrap();
    // Find the urgent roadmap
    let urgent = roadmaps.iter().find(|r| r["slug"] == "urgent").unwrap();
    assert_eq!(urgent["priority"], "critical");
    // api roadmap has no priority — field should be absent
    let api = roadmaps.iter().find(|r| r["slug"] == "api").unwrap();
    assert!(api.get("priority").is_none());
}

#[tokio::test]
async fn list_roadmaps_filter_by_priority() {
    let (_dir, addr, client) = spawn_server().await;
    client
        .post(url(addr, "/projects/demo/roadmaps"))
        .header("accept", "application/hal+json")
        .json(&serde_json::json!({"slug": "urgent", "title": "Urgent", "priority": "high"}))
        .send()
        .await
        .unwrap();

    let resp = client
        .get(url(addr, "/projects/demo/roadmaps?priority=high"))
        .header("accept", "application/hal+json")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let json: serde_json::Value = resp.json().await.unwrap();
    let roadmaps = json["_embedded"]["roadmaps"].as_array().unwrap();
    assert_eq!(roadmaps.len(), 1);
    assert_eq!(roadmaps[0]["slug"], "urgent");
}

#[tokio::test]
async fn list_roadmaps_sort_by_priority() {
    let (_dir, addr, client) = spawn_server().await;
    client
        .post(url(addr, "/projects/demo/roadmaps"))
        .header("accept", "application/hal+json")
        .json(&serde_json::json!({"slug": "critical-rm", "title": "Critical", "priority": "critical"}))
        .send()
        .await
        .unwrap();

    let resp = client
        .get(url(
            addr,
            "/projects/demo/roadmaps?sort=priority&show_completed=true",
        ))
        .header("accept", "application/hal+json")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let json: serde_json::Value = resp.json().await.unwrap();
    let roadmaps = json["_embedded"]["roadmaps"].as_array().unwrap();
    assert_eq!(roadmaps[0]["slug"], "critical-rm");
}

#[tokio::test]
async fn update_roadmap_priority_via_patch() {
    let (dir, addr, client) = spawn_server().await;
    let resp = client
        .patch(url(addr, "/projects/demo/roadmaps/api"))
        .header("accept", "application/hal+json")
        .json(&serde_json::json!({"priority": "critical"}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let json: serde_json::Value = resp.json().await.unwrap();
    assert_eq!(json["priority"], "critical");

    let store = FsStore::new(dir.path());
    let doc = rdm_ext_roadmaps::io::load_roadmap(&store, "demo", "api").unwrap();
    assert_eq!(doc.frontmatter.priority, Some(Priority::Critical));
}

#[tokio::test]
async fn update_roadmap_clear_priority_via_patch() {
    let (_dir, addr, client) = spawn_server().await;
    // First set a priority
    client
        .patch(url(addr, "/projects/demo/roadmaps/api"))
        .header("accept", "application/hal+json")
        .json(&serde_json::json!({"priority": "high"}))
        .send()
        .await
        .unwrap();

    // Then clear it
    let resp = client
        .patch(url(addr, "/projects/demo/roadmaps/api"))
        .header("accept", "application/hal+json")
        .json(&serde_json::json!({"clear_priority": true}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let json: serde_json::Value = resp.json().await.unwrap();
    assert!(json.get("priority").is_none());
}

#[tokio::test]
async fn roadmap_detail_includes_priority() {
    let (_dir, addr, client) = spawn_server().await;
    // Set priority on existing roadmap
    client
        .patch(url(addr, "/projects/demo/roadmaps/api"))
        .header("accept", "application/hal+json")
        .json(&serde_json::json!({"priority": "medium"}))
        .send()
        .await
        .unwrap();

    let resp = client
        .get(url(addr, "/projects/demo/roadmaps/api"))
        .header("accept", "application/hal+json")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let json: serde_json::Value = resp.json().await.unwrap();
    assert_eq!(json["priority"], "medium");
}

// ── Roadmap priority error case tests ─────────────────────────────────────────

#[tokio::test]
async fn create_roadmap_invalid_priority_returns_400() {
    let (_dir, addr, client) = spawn_server().await;
    let resp = client
        .post(url(addr, "/projects/demo/roadmaps"))
        .header("accept", "application/hal+json")
        .json(&serde_json::json!({"slug": "bad", "title": "Bad", "priority": "bogus"}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 400);
}

#[tokio::test]
async fn update_roadmap_invalid_priority_returns_400() {
    let (_dir, addr, client) = spawn_server().await;
    let resp = client
        .patch(url(addr, "/projects/demo/roadmaps/api"))
        .header("accept", "application/hal+json")
        .json(&serde_json::json!({"priority": "bogus"}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 400);
}

#[tokio::test]
async fn update_roadmap_conflicting_priority_fields_returns_400() {
    let (_dir, addr, client) = spawn_server().await;
    let resp = client
        .patch(url(addr, "/projects/demo/roadmaps/api"))
        .header("accept", "application/hal+json")
        .json(&serde_json::json!({"priority": "high", "clear_priority": true}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 400);
}

#[tokio::test]
async fn list_roadmaps_invalid_priority_filter_returns_400() {
    let (_dir, addr, client) = spawn_server().await;
    let resp = client
        .get(url(addr, "/projects/demo/roadmaps?priority=bogus"))
        .header("accept", "application/hal+json")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 400);
}

#[tokio::test]
async fn list_roadmaps_invalid_sort_returns_400() {
    let (_dir, addr, client) = spawn_server().await;
    let resp = client
        .get(url(addr, "/projects/demo/roadmaps?sort=bogus"))
        .header("accept", "application/hal+json")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 400);
}

// ── Step 5: Error case tests ──────────────────────────────────────────────────

#[tokio::test]
async fn get_nonexistent_project_roadmaps_returns_404() {
    let (_dir, addr, client) = spawn_server().await;
    let resp = client
        .get(url(addr, "/projects/nonexistent/roadmaps"))
        .header("accept", "application/hal+json")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 404);
    let json: serde_json::Value = resp.json().await.unwrap();
    assert_eq!(json["status"], 404);
    assert!(json["title"].as_str().is_some());
    assert!(json["detail"].as_str().is_some());
}

#[tokio::test]
async fn get_nonexistent_roadmap_returns_404() {
    let (_dir, addr, client) = spawn_server().await;
    let resp = client
        .get(url(addr, "/projects/demo/roadmaps/nonexistent"))
        .header("accept", "application/hal+json")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 404);
}

#[tokio::test]
async fn get_nonexistent_task_returns_404() {
    let (_dir, addr, client) = spawn_server().await;
    let resp = client
        .get(url(addr, "/projects/demo/tasks/nonexistent"))
        .header("accept", "application/hal+json")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 404);
}

#[tokio::test]
async fn get_nonexistent_phase_returns_404() {
    let (_dir, addr, client) = spawn_server().await;
    let resp = client
        .get(url(addr, "/projects/demo/roadmaps/api/phases/99"))
        .header("accept", "application/hal+json")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 404);
}

#[tokio::test]
async fn hal_json_404_has_problem_json_content_type() {
    let (_dir, addr, client) = spawn_server().await;
    let resp = client
        .get(url(addr, "/projects/nonexistent/roadmaps"))
        .header("accept", "application/hal+json")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 404);
    let ct = resp
        .headers()
        .get("content-type")
        .unwrap()
        .to_str()
        .unwrap();
    assert_eq!(ct, "application/problem+json");
}

#[tokio::test]
async fn html_404_returns_styled_error_page() {
    let (_dir, addr, client) = spawn_server().await;
    let resp = client
        .get(url(addr, "/projects/nonexistent/roadmaps"))
        .header("accept", "text/html")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 404);
    let body = resp.text().await.unwrap();
    assert!(body.contains("<!DOCTYPE html>"));
    assert!(body.contains("Not Found"));
}

#[tokio::test]
async fn roadmap_detail_html_renders_body() {
    let (_dir, addr, client) = spawn_server().await;
    let resp = client
        .get(url(addr, "/projects/demo/roadmaps/api"))
        .header("accept", "text/html")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let body = resp.text().await.unwrap();
    assert!(body.contains("body-content"));
    assert!(body.contains("API roadmap body."));
}

// ── ?at=<sha> revision-history tests ─────────────────────────────────────────
//
// `spawn_server`'s temp dir is seeded via a plain `FsStore::new` and is
// never `git init`-ed, so `AppState::default()`'s store factory (which
// tries a git-backed `GitStore` first, see
// `rdm_server::state::default_store_factory`) falls back to `FsStore`
// here, whose `fetch_body_at` always returns `Error::HistoryUnavailable`.
// That covers the wire-shape concerns at the HTTP layer: `?at=<sha>` is
// accepted, parsed, and routed through the `fetch_body_at` path, with
// errors surfaced as 404 Problem+JSON. Since the fixture never becomes a
// git repo, these three tests exercise the fallback branch unchanged
// regardless of the default factory's git-first preference. The
// historical-body happy path is exercised end-to-end against `GitStore` in
// `rdm-cli/tests/cli_{roadmap,phase,task}.rs` and, for the server's own
// default factory specifically, in
// `rdm-server/tests/git_history.rs`'s
// `default_store_factory_uses_git_store_for_git_repo`.

#[tokio::test]
async fn roadmap_show_at_revision_with_fs_store_returns_404() {
    let (_dir, addr, client) = spawn_server().await;
    let resp = client
        .get(url(
            addr,
            "/projects/demo/roadmaps/api?at=deadbeefdeadbeefdeadbeefdeadbeefdeadbeef",
        ))
        .header("accept", "application/hal+json")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 404);
    let ct = resp
        .headers()
        .get("content-type")
        .unwrap()
        .to_str()
        .unwrap();
    assert_eq!(ct, "application/problem+json");
    let json: serde_json::Value = resp.json().await.unwrap();
    assert_eq!(json["status"], 404);
    assert!(
        json["detail"]
            .as_str()
            .unwrap()
            .contains("no history available"),
        "detail should mention HistoryUnavailable: {}",
        json["detail"]
    );
}

#[tokio::test]
async fn phase_show_at_revision_with_fs_store_returns_404() {
    let (_dir, addr, client) = spawn_server().await;
    let resp = client
        .get(url(
            addr,
            "/projects/demo/roadmaps/api/phases/phase-1-design?at=deadbeefdeadbeefdeadbeefdeadbeefdeadbeef",
        ))
        .header("accept", "application/hal+json")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 404);
    let ct = resp
        .headers()
        .get("content-type")
        .unwrap()
        .to_str()
        .unwrap();
    assert_eq!(ct, "application/problem+json");
}

#[tokio::test]
async fn task_show_at_revision_with_fs_store_returns_404() {
    let (_dir, addr, client) = spawn_server().await;
    let resp = client
        .get(url(
            addr,
            "/projects/demo/tasks/bug-1?at=deadbeefdeadbeefdeadbeefdeadbeefdeadbeef",
        ))
        .header("accept", "application/hal+json")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 404);
    let ct = resp
        .headers()
        .get("content-type")
        .unwrap()
        .to_str()
        .unwrap();
    assert_eq!(ct, "application/problem+json");
}

/// The generic page answers what the project pages do.
#[tokio::test]
async fn a_document_at_a_revision_with_fs_store_returns_404() {
    let (_dir, addr, client) = spawn_server().await;
    for accept in ["application/json", "application/hal+json", "text/html"] {
        let resp = client
            .get(url(addr, "/projects/demo/docs/task/bug-1?at=deadbeef"))
            .header("accept", accept)
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), 404, "{accept}");
        assert_eq!(resp.headers()["content-type"], "application/problem+json");
        let json: serde_json::Value = resp.json().await.unwrap();
        let detail = json["detail"].as_str().unwrap();
        assert!(detail.contains("no history available"), "{detail}");
    }
}

#[tokio::test]
async fn there_is_no_history_without_a_git_repository() {
    let (_dir, addr, client) = spawn_server().await;
    for doc in [
        "roadmap/api",
        "phase/api/phase-1-design",
        "task/bug-1",
        "task/nope",
    ] {
        let history = url(addr, &format!("/projects/demo/docs/{doc}?view=history"));
        for accept in ["application/json", "application/hal+json", "text/html"] {
            let request = client.get(&history).header("accept", accept);
            let resp = request.send().await.unwrap();
            assert_eq!(resp.status(), 404, "{doc} as {accept}");
            assert_eq!(resp.headers()["content-type"], "application/problem+json");
            let json: serde_json::Value = resp.json().await.unwrap();
            let detail = json["detail"].as_str().unwrap();
            assert!(detail.contains("no history available"), "{detail}");
        }
    }
}

#[tokio::test]
async fn no_page_links_to_a_history_there_is_not() {
    let (dir, addr, client) = spawn_server().await;
    let plan = serde_json::json!({
        "project": "demo", "slug": "fix", "title": "Fix", "implements": "task/bug-1",
    });
    support::call(dir.path(), "plan.create", plan);
    for path in [
        "/projects/demo/roadmaps/api",
        "/projects/demo/roadmaps/api/phases/phase-1-design",
        "/projects/demo/tasks/bug-1",
        "/projects/demo/docs/plan/fix",
    ] {
        let get = |accept| client.get(url(addr, path)).header("accept", accept).send();
        let page = get("text/html").await.unwrap();
        assert_eq!(page.status(), 200, "{path}");
        let page = page.text().await.unwrap();
        assert!(!page.contains("view=history"), "{path}: {page}");
        let hal: serde_json::Value = get("application/hal+json")
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(hal["_links"]["self"].is_object(), "{path}: {hal}");
        assert!(hal["_links"].get("rdm:history").is_none(), "{path}: {hal}");
    }
}

#[tokio::test]
async fn roadmap_show_without_at_omits_revision_field() {
    let (_dir, addr, client) = spawn_server().await;
    let resp = client
        .get(url(addr, "/projects/demo/roadmaps/api"))
        .header("accept", "application/hal+json")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let json: serde_json::Value = resp.json().await.unwrap();
    assert!(
        json.get("revision").is_none() || json["revision"].is_null(),
        "revision field must not appear without ?at=, got: {json}"
    );
}

// ── Pin: tag filters before the kernel tag facility ──────────────────────────

/// A served plan repo whose items carry case-distinct and multi-tag lists:
/// roadmaps `r1` (`bug, ui`), `r2` (`Bug`) and `r3` (untagged); `r1`'s
/// phases `phase-1-a` (`ui, bug`), `phase-2-b` (`Bug`) and `phase-3-c`
/// (untagged); tasks `t1` (`bug, ui`), `t2` (`Bug`), `t3` (`ui`) and `t4`
/// (untagged), every task's `created` rewritten to `2026-01-01`.
async fn spawn_tag_server() -> (TempDir, SocketAddr, Client) {
    let dir = TempDir::new().unwrap();
    let mut store = FsStore::new(dir.path());
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "demo", "Demo Project").unwrap();
    let tags = |list: &[&str]| -> Option<Vec<String>> {
        (!list.is_empty()).then(|| list.iter().map(|t| (*t).to_string()).collect())
    };
    for (slug, list) in [("r1", &["bug", "ui"][..]), ("r2", &["Bug"]), ("r3", &[])] {
        rdm_extkit::test_support::seed::seed_roadmap(
            &mut store,
            rdm_extkit::test_support::seed::SeedRoadmap {
                project: "demo",
                slug,
                title: slug,
                tags: tags(list),
                ..Default::default()
            },
        )
        .unwrap();
    }
    for (number, slug, list) in [
        (1, "a", &["ui", "bug"][..]),
        (2, "b", &["Bug"]),
        (3, "c", &[]),
    ] {
        rdm_extkit::test_support::seed::seed_phase(
            &mut store,
            rdm_extkit::test_support::seed::SeedPhase {
                project: "demo",
                roadmap: "r1",
                slug,
                title: slug,
                number: Some(number),
                tags: tags(list),
                ..Default::default()
            },
        )
        .unwrap();
    }
    for (slug, list) in [
        ("t1", &["bug", "ui"][..]),
        ("t2", &["Bug"]),
        ("t3", &["ui"]),
        ("t4", &[]),
    ] {
        seed_task(
            &mut store,
            SeedTask {
                project: "demo",
                slug,
                title: slug,
                priority: Priority::Medium,
                tags: tags(list),
                body: None,
                close_reason: None,
            },
        )
        .unwrap();
    }
    rdm_kernel::store::Store::commit(&mut store).unwrap();
    for slug in ["t1", "t2", "t3", "t4"] {
        let path = dir.path().join(format!("projects/demo/tasks/{slug}.md"));
        let text = std::fs::read_to_string(&path).unwrap();
        let (head, rest) = text.split_once("created: ").unwrap();
        let rest = &rest[rest.find('\n').unwrap()..];
        std::fs::write(&path, format!("{head}created: 2026-01-01{rest}")).unwrap();
    }

    let state = rdm_server::state::AppState {
        host: support::host(),
        plan_root: dir.path().to_path_buf(),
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

#[tokio::test]
async fn tag_filtered_resources_are_as_before() {
    use serde_json::json;
    let (_dir, addr, client) = spawn_tag_server().await;
    let get = |path: &'static str| {
        let client = client.clone();
        async move {
            let resp = client
                .get(url(addr, path))
                .header("accept", "application/hal+json")
                .send()
                .await
                .unwrap();
            assert_eq!(resp.status(), 200, "{path}");
            resp.json::<serde_json::Value>().await.unwrap()
        }
    };
    let task = |slug: &str, tags: &[&str]| {
        json!({
            "_links": {"project": {"href": "/projects/demo"},
                       "self": {"href": format!("/projects/demo/tasks/{slug}")}},
            "created": "2026-01-01", "priority": "medium", "ref": format!("task/{slug}"),
            "review_ref": format!("task/{slug}"), "slug": slug,
            "status": "open", "tags": tags, "title": slug,
        })
    };
    let tasks = |items: Vec<serde_json::Value>| {
        json!({
            "_embedded": {"tasks": items},
            "_links": {"project": {"href": "/projects/demo"},
                       "self": {"href": "/projects/demo/tasks"}},
        })
    };
    assert_eq!(
        get("/projects/demo/tasks?tag=bug").await,
        tasks(vec![task("t1", &["bug", "ui"])])
    );
    assert_eq!(
        get("/projects/demo/tasks?tag=ui").await,
        tasks(vec![task("t1", &["bug", "ui"]), task("t3", &["ui"])])
    );
    assert_eq!(
        get("/projects/demo/tasks?tag=Bug").await,
        tasks(vec![task("t2", &["Bug"])])
    );
    assert_eq!(get("/projects/demo/tasks?tag=nope").await, tasks(vec![]));

    let roadmaps = |path: &'static str| get(path);
    let roadmap = |slug: &str, tags: &[&str], total: u32| {
        json!({
            "_links": {"project": {"href": "/projects/demo"},
                       "self": {"href": format!("/projects/demo/roadmaps/{slug}")}},
            "done_phases": 0, "slug": slug, "ref": slug,
            "review_ref": format!("roadmap/{slug}"),
            "progress": if total == 0 { "no phases".to_string() } else { format!("0/{total} done") },
            "status": "not-started", "tags": tags, "title": slug, "total_phases": total,
        })
    };
    let roadmap_list = |items: Vec<serde_json::Value>| {
        json!({
            "_embedded": {"roadmaps": items},
            "_links": {"project": {"href": "/projects/demo"},
                       "self": {"href": "/projects/demo/roadmaps"}},
        })
    };
    assert_eq!(
        roadmaps("/projects/demo/roadmaps?tag=bug").await,
        roadmap_list(vec![roadmap("r1", &["bug", "ui"], 3)])
    );
    assert_eq!(
        roadmaps("/projects/demo/roadmaps?tag=Bug").await,
        roadmap_list(vec![roadmap("r2", &["Bug"], 0)])
    );

    let phase = |number: u32, stem: &str, title: &str, tags: &[&str]| {
        json!({
            "_links": {"roadmap": {"href": "/projects/demo/roadmaps/r1"},
                       "self": {"href": format!("/projects/demo/roadmaps/r1/phases/{stem}")}},
            "body": "", "kind": "phase", "phase": number, "project": "demo",
            "ref": format!("r1/{stem}"), "review_ref": format!("phase/r1/{stem}"),
            "roadmap": "r1", "status": "not-started", "stem": stem,
            "tags": tags, "title": title,
        })
    };
    let phases = |items: Vec<serde_json::Value>| {
        json!({
            "_embedded": {"phases": items},
            "_links": {"roadmap": {"href": "/projects/demo/roadmaps/r1"},
                       "self": {"href": "/projects/demo/roadmaps/r1/phases"}},
        })
    };
    assert_eq!(
        get("/projects/demo/roadmaps/r1/phases?tag=bug").await,
        phases(vec![phase(1, "phase-1-a", "a", &["ui", "bug"])])
    );
    assert_eq!(
        get("/projects/demo/roadmaps/r1/phases?tag=Bug").await,
        phases(vec![phase(2, "phase-2-b", "b", &["Bug"])])
    );
}
