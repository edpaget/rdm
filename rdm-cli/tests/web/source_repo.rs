//! No HTTP caller chooses a path the server opens: which `source_repo` a
//! project may be given over `/ops`, and that nothing else sets one.

use crate::support;

use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;

use rdm_kernel::session::SessionId;
use rdm_kernel::store::repo::PlanRepo;
use rdm_kernel::store::{Store, VersionedStore};
use rdm_server::state::AppState;
use rdm_store_git::GitStore;
use reqwest::Client;
use serde_json::{Value, json};
use tempfile::TempDir;

/// The changeset the server is pinned to.
const SERVER_CS: &str = "server-cs";

/// A committed git plan repo with one project, and a server over it pinned
/// to [`SERVER_CS`], `loopback_only` as given.
async fn spawn(loopback_only: bool) -> (TempDir, SocketAddr, Client) {
    let dir = TempDir::new().unwrap();
    let mut store = GitStore::init(dir.path()).unwrap();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "demo", "Demo Project").unwrap();
    Store::commit(&mut store).unwrap();
    store.commit_whole_tree("seed").unwrap();

    let state = AppState {
        host: support::host(),
        plan_root: dir.path().to_path_buf(),
        loopback_only,
        ..Default::default()
    }
    .with_store_factory(Arc::new(
        |root: &Path,
         changeset: Option<&SessionId>,
         kinds: &'static rdm_kernel::kind::KindRegistry| {
            let store = GitStore::new(root)
                .expect("temp dir must be a git repo")
                .with_kinds(kinds);
            Box::new(match changeset {
                Some(id) => store.with_session_id(id.clone()),
                None => store,
            }) as Box<dyn VersionedStore + Send + Sync>
        },
    ))
    .with_resolved_changeset(Some(SERVER_CS.to_string()));

    let app = rdm_server::router::build_router(state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    (dir, addr, Client::new())
}

/// POSTs `input` as JSON to `/ops/{op}`.
async fn call(client: &Client, addr: SocketAddr, op: &str, input: Value) -> reqwest::Response {
    client
        .post(format!("http://{addr}/ops/{op}"))
        .json(&input)
        .send()
        .await
        .unwrap()
}

/// A response's JSON body.
async fn body(resp: reqwest::Response) -> Value {
    resp.json().await.unwrap()
}

/// Every dirty path of the whole tree.
fn dirty(root: &Path) -> Vec<String> {
    let mut store = GitStore::new(root).unwrap();
    let repo: &mut dyn PlanRepo = &mut store;
    repo.status_report(true)
        .unwrap()
        .all()
        .into_iter()
        .map(|file| file.path)
        .collect()
}

/// Project `demo` as `project.show` returns it.
async fn shown_project(client: &Client, addr: SocketAddr) -> Value {
    let resp = call(client, addr, "project.show", json!({ "name": "demo" })).await;
    assert_eq!(resp.status(), 200);
    body(resp).await["output"].clone()
}

/// No HTTP client chooses a path the server opens: a `source_repo` that is
/// not plainly a remote URL is refused, whether or not it exists now, and
/// nothing is written.
#[tokio::test]
async fn a_local_source_repo_is_refused_and_writes_nothing() {
    let (dir, addr, client) = spawn(false).await;
    let existing = TempDir::new().unwrap();
    let existing = existing.path().to_str().unwrap();
    for source_repo in [
        existing,
        &format!("file://{existing}"),
        &format!("file:{existing}"),
        &format!("FILE://{existing}"),
        &format!(" {existing}"),
        &format!("https://{existing}"),
        "/nowhere/yet",
        ".",
        "..",
        "../repo",
        "repo",
        "~/repo",
        "C:\\repo",
        "host:repo",
        "./git@host:repo",
        "",
    ] {
        for input in [
            json!({ "name": "demo", "source_repo": source_repo }),
            json!({ "name": "demo", "source_repo": source_repo, "source_branch": "main" }),
        ] {
            let resp = call(&client, addr, "project.update", input).await;
            assert_eq!(resp.status(), 403, "{source_repo:?}");
            let refusal = body(resp).await;
            let detail = refusal["detail"].as_str().unwrap();
            assert!(
                detail.contains("rdm project update <name> --source-repo <path>"),
                "{source_repo:?}: {detail}"
            );
        }
    }
    // Not a string at all: the operation's schema refuses it.
    let input = json!({ "name": "demo", "source_repo": [existing] });
    let resp = call(&client, addr, "project.update", input).await;
    assert_eq!(resp.status(), 400);

    assert_eq!(shown_project(&client, addr).await.get("source"), None);
    assert_eq!(dirty(dir.path()), Vec::<String>::new());
}

/// Creating a project sets no source, through the operation or the route,
/// and the operation that writes configuration is not served at all.
#[tokio::test]
async fn no_other_route_sets_a_source_repo() {
    let (dir, addr, client) = spawn(false).await;
    let input = json!({ "name": "new", "source_repo": "/srv/repo" });
    let resp = call(&client, addr, "project.create", input).await;
    assert_eq!(resp.status(), 400);
    let input = json!({ "key": "source_repo", "value": "/srv/repo", "project": "demo" });
    let resp = call(&client, addr, "config.set", input).await;
    assert_eq!(resp.status(), 403);
    assert_eq!(dirty(dir.path()), Vec::<String>::new());

    let resp = client
        .post(format!("http://{addr}/projects"))
        .header("accept", "application/hal+json")
        .json(&json!({
            "name": "new",
            "title": "New",
            "source_repo": "/srv/repo",
            "source": { "repo": "/srv/repo" }
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 201);
    let resp = call(&client, addr, "project.show", json!({ "name": "new" })).await;
    assert_eq!(body(resp).await["output"].get("source"), None);
}

#[tokio::test]
async fn a_remote_source_repo_a_branch_and_clearing_are_still_served() {
    let (_dir, addr, client) = spawn(false).await;
    for source_repo in [
        "https://github.com/org/repo",
        "http://git.example.com/org/repo.git",
        "ssh://git@example.com/org/repo.git",
        "git://example.com/repo.git",
        "git@github.com:org/repo.git",
    ] {
        let input = json!({ "name": "demo", "source_repo": source_repo });
        let resp = call(&client, addr, "project.update", input).await;
        assert_eq!(resp.status(), 200, "{source_repo}");
        let project = shown_project(&client, addr).await;
        assert_eq!(project["source"]["repo"], source_repo);
    }
    let input = json!({ "name": "demo", "source_branch": "trunk" });
    let resp = call(&client, addr, "project.update", input).await;
    assert_eq!(resp.status(), 200);
    let project = shown_project(&client, addr).await;
    assert_eq!(project["source"]["default_branch"], "trunk");

    let input = json!({ "name": "demo", "clear_source": true });
    let resp = call(&client, addr, "project.update", input).await;
    assert_eq!(resp.status(), 200);
    assert_eq!(shown_project(&client, addr).await.get("source"), None);
}
