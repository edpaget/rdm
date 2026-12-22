//! `AppState::default()`'s own store reads history: `?at=<sha>` on the
//! generic document route, over a git plan repo, with no
//! `with_store_factory` override. What the resource routes answer at a
//! revision is tested in `rdm-cli/tests/web/git_history.rs`.

#![cfg(feature = "git")]

mod support;

use rdm_kernel::store::{RelPath, Store, VersionedStore};
use rdm_store_git::GitStore;
use reqwest::Client;
use tempfile::TempDir;

/// Proves `rdm_server::state::AppState::default()` — with NO
/// `with_store_factory` override — resolves `?at=<sha>` against a real
/// git-backed store when the plan root is a git repository. This is the
/// production path (`rdm serve` opens `AppState::default()` and only
/// overrides `plan_root` and what the operator set). Only meaningful when
/// built with the `git` cargo feature, since that's what compiles
/// `default_store_factory`'s `GitStore` branch in; without it the default
/// factory always falls back to `FsStore` and `?at=` would 404.
#[tokio::test]
async fn default_store_factory_uses_git_store_for_git_repo() {
    let dir = TempDir::new().unwrap();
    let mut store = GitStore::init(dir.path()).unwrap();

    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "demo", "Demo Project").unwrap();
    let note = RelPath::new("projects/demo/notes/api.md").unwrap();
    let text = "---\ntitle: API\nstatus: open\n---\noriginal-body-marker\n";
    Store::write(&mut store, &note, text.to_string()).unwrap();
    Store::commit(&mut store).unwrap();
    store.commit_whole_tree("seed original body").unwrap();
    let old_sha = VersionedStore::head_sha(&store).unwrap();

    // Second commit changes the body, so the "current" read (no ?at=) would
    // show different content than the pinned "old" read.
    let note = RelPath::new("projects/demo/notes/api.md").unwrap();
    let text = "---\ntitle: API\nstatus: open\n---\nnew-body-marker\n";
    Store::write(&mut store, &note, text.to_string()).unwrap();
    Store::commit(&mut store).unwrap();
    store
        .commit_whole_tree("overwrite body with new marker")
        .unwrap();

    // No `.with_store_factory(...)` override: exercises
    // `default_store_factory` exactly as `rdm serve` would.
    let state = rdm_server::state::AppState {
        host: support::host(),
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
        .get(format!(
            "http://{addr}/projects/demo/docs/note/api?at={old_sha}"
        ))
        .header("accept", "application/hal+json")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let json: serde_json::Value = resp.json().await.unwrap();
    assert_eq!(json["body"], "original-body-marker\n");

    let resp = client
        .get(format!(
            "http://{addr}/projects/demo/docs/note/api?at={old_sha}"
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
