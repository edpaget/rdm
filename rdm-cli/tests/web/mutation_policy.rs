//! The mutation policy over the review routes: a submitted verdict reaches a
//! commit, with every document it changes, or fails having written nothing.

use crate::support;

use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;

use rdm_kernel::session::SessionId;
use rdm_kernel::store::{Store, VersionedStore};
use rdm_server::state::{AppState, MutationPolicy};
use rdm_store_git::GitStore;
use reqwest::Client;
use tempfile::TempDir;

/// Seeds a committed git-backed plan repo and spawns a server over it under
/// the given policy, pinned to an explicit changeset id.
///
/// The id is explicit so the test does not depend on whatever session the
/// test runner's own environment resolves to — and so the assertion that
/// the advertised id is the one that actually commits is meaningful.
async fn spawn(policy: MutationPolicy, changeset: &str) -> (TempDir, SocketAddr, Client) {
    let dir = TempDir::new().unwrap();
    let mut store = GitStore::init(dir.path()).unwrap();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "demo", "Demo Project").unwrap();
    Store::commit(&mut store).unwrap();
    store.commit_whole_tree("seed").unwrap();

    let state = AppState {
        host: support::host(),
        plan_root: dir.path().to_path_buf(),
        quick_filters: Vec::new(),
        mutation_policy: policy,
        ..Default::default()
    }
    // The real default factory shape: the store is pinned to the changeset
    // the server advertises, so the writes journal where the response says
    // they did.
    .with_store_factory(Arc::new(
        |root: &Path,
         changeset: Option<&SessionId>,
         _kinds: &'static rdm_kernel::kind::KindRegistry| {
            let store = GitStore::new(root).expect("temp dir must be a git repo");
            Box::new(match changeset {
                Some(id) => store.with_session_id(id.clone()),
                None => store,
            }) as Box<dyn VersionedStore + Send + Sync>
        },
    ))
    .with_resolved_changeset(Some(changeset.to_string()));

    let app = rdm_server::router::build_router(state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    (dir, addr, Client::new())
}

fn head_sha(root: &Path) -> String {
    VersionedStore::head_sha(&GitStore::new(root).unwrap()).unwrap()
}

/// The paths in the temp repo's HEAD commit.
///
/// Scrubs the ambient git environment before shelling out. Load-bearing, not
/// hygiene: this suite runs under rdm's own pre-commit hook, which exports
/// `GIT_DIR`/`GIT_WORK_TREE`, and an inherited pair points `git` at the
/// developer's repo instead of the temp one — so the assertions below would
/// be made against an unrelated commit.
fn head_paths(root: &Path) -> Vec<String> {
    let out = std::process::Command::new("git")
        .args(["show", "--name-only", "--pretty=format:", "HEAD"])
        .current_dir(root)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env_remove("GIT_COMMON_DIR")
        .env_remove("GIT_OBJECT_DIRECTORY")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git show failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(str::to_string)
        .collect()
}

#[tokio::test]
async fn autocommit_lands_a_review_verdict_submitted_with_no_summary() {
    // The regression this covers: `submit_review` used to call
    // `post_mutate()` from *inside* the `ops::mutate` closure, behind the
    // guard that decides whether to set a summary. A verdict submitted with
    // no summary therefore never reached a commit at all.
    let (dir, addr, client) = spawn(MutationPolicy::Autocommit, "server-cs").await;

    let resp = client
        .post(format!("http://{addr}/projects/demo/tasks"))
        .header("accept", "application/hal+json")
        .json(&serde_json::json!({ "slug": "reviewed-task", "title": "Reviewed" }))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 201);

    let resp = client
        .post(format!("http://{addr}/projects/demo/reviews"))
        .header("accept", "application/hal+json")
        .json(&serde_json::json!({
            "author": "tester",
            "target": "task/reviewed-task",
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 201, "review draft must be created");
    let created: serde_json::Value = resp.json().await.unwrap();
    let review_id = created["id"].as_str().expect("review id").to_string();

    let resp = client
        .post(format!(
            "http://{addr}/projects/demo/reviews/{review_id}/comments"
        ))
        .header("accept", "application/hal+json")
        .json(&serde_json::json!({ "body": "Looks fine." }))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 201, "comment must be added");

    let before = head_sha(dir.path());
    // No `summary` field at all — the case that used to skip post_mutate.
    let resp = client
        .post(format!(
            "http://{addr}/projects/demo/reviews/{review_id}/submit"
        ))
        .header("accept", "application/hal+json")
        .json(&serde_json::json!({ "verdict": "approve" }))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200, "verdict submission must succeed");

    assert_ne!(
        head_sha(dir.path()),
        before,
        "a verdict submitted with no summary must still reach a commit"
    );
}

/// `git status --porcelain` in the temp repo, with the ambient git
/// environment scrubbed (see [`head_paths`]).
fn porcelain(root: &Path) -> String {
    let out = std::process::Command::new("git")
        .args(["status", "--porcelain"])
        .current_dir(root)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env_remove("GIT_COMMON_DIR")
        .env_remove("GIT_OBJECT_DIRECTORY")
        .output()
        .unwrap();
    assert!(out.status.success());
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// Starts a draft review of `plan/<slug>` with a summary, returning its id.
async fn start_plan_review(client: &Client, addr: SocketAddr, slug: &str) -> String {
    let resp = client
        .post(format!("http://{addr}/projects/demo/reviews"))
        .header("accept", "application/hal+json")
        .json(&serde_json::json!({
            "author": "tester",
            "target": format!("plan/{slug}"),
            "summary": "Looks right.",
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 201, "review draft must be created");
    let created: serde_json::Value = resp.json().await.unwrap();
    created["id"].as_str().expect("review id").to_string()
}

/// Submits review `id` approving it.
async fn approve(client: &Client, addr: SocketAddr, id: &str) -> reqwest::Response {
    client
        .post(format!("http://{addr}/projects/demo/reviews/{id}/submit"))
        .header("accept", "application/hal+json")
        .json(&serde_json::json!({ "verdict": "approve" }))
        .send()
        .await
        .unwrap()
}

/// Commits plan `slug` to the repo at `root` with `content` as its file.
fn commit_plan_file(root: &Path, slug: &str, content: &str) {
    let mut store = GitStore::new(root).unwrap();
    store
        .write(
            &rdm_ext_plans::kind::plan_path("demo", slug),
            content.to_string(),
        )
        .unwrap();
    Store::commit(&mut store).unwrap();
    store.commit_whole_tree("seed: a plan").unwrap();
}

#[tokio::test]
async fn a_submit_whose_plan_cannot_be_read_is_refused_and_writes_nothing() {
    let (dir, addr, client) = spawn(MutationPolicy::Autocommit, "server-cs").await;
    commit_plan_file(dir.path(), "p1", "---\nplan: [unclosed\n---\n");
    let id = start_plan_review(&client, addr, "p1").await;
    let plan_file = dir.path().join("projects/demo/plans/p1.md");
    let review_file = dir.path().join(format!("projects/demo/reviews/{id}.md"));
    let plan_before = std::fs::read(&plan_file).unwrap();
    let review_before = std::fs::read(&review_file).unwrap();
    let before = head_sha(dir.path());

    let resp = approve(&client, addr, &id).await;
    assert!(resp.status().is_server_error(), "{}", resp.status());

    assert_eq!(head_sha(dir.path()), before, "nothing was committed");
    assert_eq!(std::fs::read(&plan_file).unwrap(), plan_before);
    assert_eq!(std::fs::read(&review_file).unwrap(), review_before);
    assert_eq!(porcelain(dir.path()), "", "nothing is left on disk");
}

#[tokio::test]
async fn a_plan_review_submit_lands_the_review_and_the_plan_in_one_commit() {
    let (dir, addr, client) = spawn(MutationPolicy::Autocommit, "server-cs").await;
    commit_plan_file(
        dir.path(),
        "p1",
        "---\nproject: demo\nplan: p1\ntitle: P1\nimplements: rdm:task/item-x\n\
         status: draft\ncreated: 2026-09-13\nupdated: 2026-09-13\n---\n",
    );
    let id = start_plan_review(&client, addr, "p1").await;
    let before = head_sha(dir.path());

    let resp = approve(&client, addr, &id).await;
    assert_eq!(resp.status(), 200);

    assert_ne!(head_sha(dir.path()), before);
    let mut paths = head_paths(dir.path());
    paths.sort();
    assert_eq!(
        paths,
        [
            "projects/demo/plans/p1.md".to_string(),
            format!("projects/demo/reviews/{id}.md"),
        ]
    );
    let plan_md = std::fs::read_to_string(dir.path().join("projects/demo/plans/p1.md")).unwrap();
    assert!(plan_md.contains("status: approved"), "{plan_md}");
}
