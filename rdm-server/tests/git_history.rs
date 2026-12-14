//! Happy-path integration tests for `?at=<sha>` against a real git-backed
//! server.
//!
//! `rdm-server/tests/integration.rs` seeds every fixture through a plain
//! `FsStore`, whose `VersionedStore` impl always returns
//! `Error::HistoryUnavailable` — so its `?at=<sha>` tests only prove the
//! wire shape of a *failed* pinned read (404 Problem+JSON). This file
//! backs the server with a real `rdm_store_git::GitStore` and proves the
//! *successful* path: a historical SHA resolves to the historical body and
//! is surfaced in the `revision` field / HTML badge.
//!
//! Most tests here go through an explicit
//! `AppState::with_store_factory(GitStore::new)` override to pin the
//! backend deterministically. `default_store_factory_uses_git_store_for_git_repo`
//! (gated on the `git` cargo feature) instead exercises
//! `AppState::default()` with no override, proving that `rdm serve`'s own
//! default factory — not just an explicitly-injected one — resolves
//! `?at=<sha>` against real git history when the plan root is a git
//! repository.

use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;

use rdm_core::model::Priority;
use rdm_core::ops::{BodyUpdate, PriorityUpdate, TagsUpdate, TitleUpdate};
use rdm_core::session::SessionId;
use rdm_core::store::{Store, VersionedStore};
use rdm_store_git::GitStore;
use reqwest::Client;
use tempfile::TempDir;

/// Spawns a real TCP server backed by a real git repository.
///
/// Returns the `TempDir` (must outlive the test), the bound address, a
/// `reqwest` client, and the SHA of the commit captured right after the
/// "old" body was written for roadmap `api`, phase `phase-1-design`, and
/// task `bug-1`. A second commit then overwrites all three bodies with
/// `"new-body-marker"`, so a plain (non-`?at=`) read would observe
/// different content than the pinned "old" read.
async fn spawn_git_backed_server() -> (TempDir, SocketAddr, Client, String) {
    let dir = TempDir::new().unwrap();
    let mut store = GitStore::init(dir.path()).unwrap();

    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "demo", "Demo Project").unwrap();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "demo",
            slug: "api",
            title: "API Roadmap",
            body: Some("original-body-marker"),
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
            project: "demo",
            roadmap: "api",
            slug: "design",
            title: "Design Phase",
            number: Some(1),
            body: Some("original-body-marker"),
            ..Default::default()
        },
    )
    .unwrap();
    seed_task(
        &mut store,
        SeedTask {
            project: "demo",
            slug: "bug-1",
            title: "Fix Bug One",
            priority: Priority::High,
            body: Some("original-body-marker"),
            ..Default::default()
        },
    )
    .unwrap();
    Store::commit(&mut store).unwrap();
    store.commit_whole_tree("seed original bodies").unwrap();
    let old_sha = VersionedStore::head_sha(&store).unwrap();

    // Second commit that changes all three bodies, so the "current" read
    // (no ?at=) would show different content than the pinned "old" read.
    rdm_core::ops::roadmap::update_roadmap(
        &mut store,
        "demo",
        "api",
        BodyUpdate::Set("new-body-marker".to_string()),
        PriorityUpdate::Keep,
        TagsUpdate::Keep,
        TitleUpdate::Keep,
    )
    .unwrap();
    rdm_core::ops::phase::update_phase(
        &mut store,
        "demo",
        "api",
        "phase-1-design",
        None,
        TagsUpdate::Keep,
        BodyUpdate::Set("new-body-marker".to_string()),
        None,
        None,
        None,
        None,
        TitleUpdate::Keep,
    )
    .unwrap();
    let mut task = rdm_core::io::load_task(&store, "demo", "bug-1").unwrap();
    task.body = "new-body-marker".to_string();
    rdm_core::io::write_task(&mut store, "demo", "bug-1", &task).unwrap();
    Store::commit(&mut store).unwrap();
    store
        .commit_whole_tree("overwrite bodies with new markers")
        .unwrap();

    let state = rdm_server::state::AppState {
        plan_root: dir.path().to_path_buf(),
        quick_filters: Vec::new(),
        ..Default::default()
    }
    .with_store_factory(Arc::new(|root: &Path, _changeset: Option<&SessionId>| {
        // Only ever invoked against the git-initialized temp dir created by
        // `GitStore::init` above, so `GitStore::new` cannot realistically
        // fail here.
        Box::new(GitStore::new(root).expect("temp dir must be a git repo"))
            as Box<dyn VersionedStore + Send + Sync>
    }));

    let app = rdm_server::router::build_router(state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();

    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    (dir, addr, Client::new(), old_sha)
}

fn url(addr: SocketAddr, path: &str) -> String {
    format!("http://{addr}{path}")
}

#[tokio::test]
async fn roadmap_show_at_revision_returns_historical_body_and_revision() {
    let (_dir, addr, client, old_sha) = spawn_git_backed_server().await;

    let resp = client
        .get(url(
            addr,
            &format!("/projects/demo/roadmaps/api?at={old_sha}"),
        ))
        .header("accept", "application/hal+json")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let json: serde_json::Value = resp.json().await.unwrap();
    assert_eq!(json["revision"], old_sha);

    let resp = client
        .get(url(
            addr,
            &format!("/projects/demo/roadmaps/api?at={old_sha}"),
        ))
        .header("accept", "text/html")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let body = resp.text().await.unwrap();
    assert!(body.contains("original-body-marker"));
    assert!(!body.contains("new-body-marker"));
    assert!(body.contains(&format!("Viewing revision {old_sha}")));
}

#[tokio::test]
async fn phase_show_at_revision_returns_historical_body_and_revision() {
    let (_dir, addr, client, old_sha) = spawn_git_backed_server().await;

    let resp = client
        .get(url(
            addr,
            &format!("/projects/demo/roadmaps/api/phases/phase-1-design?at={old_sha}"),
        ))
        .header("accept", "application/hal+json")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let json: serde_json::Value = resp.json().await.unwrap();
    assert_eq!(json["revision"], old_sha);
    assert_eq!(json["body"], "original-body-marker\n");
    assert_ne!(json["body"], "new-body-marker\n");
}

#[tokio::test]
async fn task_show_at_revision_returns_historical_body_and_revision() {
    let (_dir, addr, client, old_sha) = spawn_git_backed_server().await;

    let resp = client
        .get(url(
            addr,
            &format!("/projects/demo/tasks/bug-1?at={old_sha}"),
        ))
        .header("accept", "application/hal+json")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let json: serde_json::Value = resp.json().await.unwrap();
    assert_eq!(json["revision"], old_sha);
    assert_eq!(json["body"], "original-body-marker\n");
}

/// Proves the git-backed store's *unknown revision* error path at the HTTP
/// layer: unlike `FsStore` (which reports a blanket `HistoryUnavailable`
/// regardless of the SHA), a real `GitStore` looks the revision up and
/// fails with `RevisionUnknown`, which must still surface as a 404
/// Problem+JSON — never a 500 or a panic.
#[tokio::test]
async fn roadmap_show_at_unknown_revision_with_git_store_returns_404() {
    let (_dir, addr, client, _old_sha) = spawn_git_backed_server().await;

    let unknown_sha = "deadbeefdeadbeefdeadbeefdeadbeefdeadbeef";
    let resp = client
        .get(url(
            addr,
            &format!("/projects/demo/roadmaps/api?at={unknown_sha}"),
        ))
        .header("accept", "application/hal+json")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 404);
    assert_eq!(resp.headers()["content-type"], "application/problem+json");
    let json: serde_json::Value = resp.json().await.unwrap();
    assert_eq!(json["status"], 404);
    assert_eq!(
        json["detail"],
        format!("revision '{unknown_sha}' is not known to the store")
    );
}

/// Proves `rdm_server::state::AppState::default()` — with NO
/// `with_store_factory` override — resolves `?at=<sha>` against a real
/// git-backed store when the plan root is a git repository. This is the
/// production path (`rdm serve` opens `AppState::default()` and only
/// overrides `plan_root`/`quick_filters`); the other tests in this file
/// exercise the same wire behavior but via an explicit
/// `with_store_factory(GitStore::new)` override, which proves the HTTP
/// contract without touching `AppState`'s own default. Only meaningful
/// when built with the `git` cargo feature, since that's what compiles
/// `default_store_factory`'s `GitStore` branch in; without it the default
/// factory always falls back to `FsStore` and `?at=` would 404 (covered by
/// `rdm-server/tests/integration.rs`'s `..._with_fs_store_returns_404`
/// tests).
#[cfg(feature = "git")]
#[tokio::test]
async fn default_store_factory_uses_git_store_for_git_repo() {
    let dir = TempDir::new().unwrap();
    let mut store = GitStore::init(dir.path()).unwrap();

    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "demo", "Demo Project").unwrap();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "demo",
            slug: "api",
            title: "API Roadmap",
            body: Some("original-body-marker"),
            ..Default::default()
        },
    )
    .unwrap();
    Store::commit(&mut store).unwrap();
    store.commit_whole_tree("seed original body").unwrap();
    let old_sha = VersionedStore::head_sha(&store).unwrap();

    // Second commit changes the body, so the "current" read (no ?at=) would
    // show different content than the pinned "old" read.
    rdm_core::ops::roadmap::update_roadmap(
        &mut store,
        "demo",
        "api",
        BodyUpdate::Set("new-body-marker".to_string()),
        PriorityUpdate::Keep,
        TagsUpdate::Keep,
        TitleUpdate::Keep,
    )
    .unwrap();
    Store::commit(&mut store).unwrap();
    store
        .commit_whole_tree("overwrite body with new marker")
        .unwrap();

    // No `.with_store_factory(...)` override: exercises
    // `default_store_factory` exactly as `rdm serve` would.
    let state = rdm_server::state::AppState {
        plan_root: dir.path().to_path_buf(),
        quick_filters: Vec::new(),
        ..Default::default()
    };

    let app = rdm_server::router::build_router(state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();

    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    let client = Client::new();
    let resp = client
        .get(url(
            addr,
            &format!("/projects/demo/roadmaps/api?at={old_sha}"),
        ))
        .header("accept", "application/hal+json")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let json: serde_json::Value = resp.json().await.unwrap();
    assert_eq!(json["revision"], old_sha);

    let resp = client
        .get(url(
            addr,
            &format!("/projects/demo/roadmaps/api?at={old_sha}"),
        ))
        .header("accept", "text/html")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let body = resp.text().await.unwrap();
    assert!(body.contains("original-body-marker"));
    assert!(!body.contains("new-body-marker"));
}

/// A task [`seed_task`] writes. `priority` defaults to medium, `tags` to
/// none and `body` to empty.
#[derive(Debug, Clone)]
struct SeedTask<'a> {
    project: &'a str,
    slug: &'a str,
    title: &'a str,
    priority: rdm_core::model::Priority,
    tags: Option<Vec<String>>,
    body: Option<&'a str>,
}

impl Default for SeedTask<'_> {
    fn default() -> Self {
        SeedTask {
            project: "",
            slug: "",
            title: "",
            priority: rdm_core::model::Priority::Medium,
            tags: None,
            body: None,
        }
    }
}

/// Writes `req` as an open task created today, straight through the task
/// kind's typed view: the task operations live in the tasks extension.
fn seed_task(
    store: &mut impl rdm_core::store::Store,
    req: SeedTask<'_>,
) -> rdm_core::error::Result<rdm_core::document::Document<rdm_core::model::Task>> {
    let doc = rdm_core::document::Document {
        frontmatter: rdm_core::model::Task {
            project: req.project.to_string(),
            title: req.title.to_string(),
            status: rdm_core::model::TaskStatus::Open,
            priority: req.priority,
            created: chrono::Local::now().date_naive(),
            tags: rdm_core::tags::normalize_optional_tags(req.tags),
            completed: None,
            commit: None,
            review_sha: None,
            review_branch: None,
            started_head: None,
            close_reason: None,
            gate_override: None,
        },
        body: req.body.unwrap_or_default().to_string(),
        unknown: rdm_core::document::UnknownKeys::default(),
    };
    rdm_core::io::write_task(store, req.project, req.slug, &doc)?;
    Ok(doc)
}
