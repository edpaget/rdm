//! `POST /ops/{name}`: the host's plan-repo operations over HTTP, under the
//! policy of `docs/specs/server/operation-policy.md#the-policy`, against a
//! real git-backed plan repo and a real bound listener, with the server
//! pinned to its own changeset.

mod support;

use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;

use rdm_kernel::session::SessionId;
use rdm_kernel::store::repo::PlanRepo;
use rdm_kernel::store::{RelPath, Store, VersionedStore};
use rdm_server::router::{CHANGESET_HEADER, STAGED_HEADER};
use rdm_server::state::AppState;
use rdm_store_git::GitStore;
use reqwest::Client;
use serde_json::{Value, json};
use support::git_test_support::git_command;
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

/// Stages a note through its operation, journaled to the server's
/// changeset.
async fn create_note(client: &Client, addr: SocketAddr, slug: &str) {
    let input = json!({ "project": "demo", "slug": slug, "title": "A Note" });
    let resp = call(client, addr, "note.create", input).await;
    assert_eq!(resp.status(), 200);
}

/// Writes `path` in changeset `id`, journaled there, as another session.
fn write_as(root: &Path, id: &str, path: &str) {
    let mut store = GitStore::new(root)
        .unwrap()
        .with_session_id(SessionId::new(id).unwrap());
    Store::write(&mut store, &RelPath::new(path).unwrap(), "other\n".into()).unwrap();
    Store::commit(&mut store).unwrap();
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

/// Runs `git` in `dir`, whatever its exit status: one caller expects its
/// merge to conflict.
fn git(dir: &Path, args: &[&str]) -> std::process::Output {
    git_command().args(args).current_dir(dir).output().unwrap()
}

/// Leaves the plan repo at `dir` mid-merge with `conflict.md` unresolved,
/// as an operator's conflicting pull would, using raw git.
fn start_conflicting_merge(dir: &Path) {
    let ok = |args: &[&str]| {
        let out = git(dir, args);
        assert!(out.status.success(), "git {args:?} failed: {out:?}");
    };
    ok(&["checkout", "-q", "-b", "side"]);
    std::fs::write(dir.join("conflict.md"), "side\n").unwrap();
    ok(&["add", "conflict.md"]);
    ok(&["commit", "-q", "-m", "side"]);
    ok(&["checkout", "-q", "-"]);
    std::fs::write(dir.join("conflict.md"), "main\n").unwrap();
    ok(&["add", "conflict.md"]);
    ok(&["commit", "-q", "-m", "main"]);
    let out = git(dir, &["merge", "side"]);
    assert!(
        !out.status.success(),
        "the merge was expected to conflict: {out:?}"
    );
}

#[tokio::test]
async fn status_answers_with_the_output_and_the_warnings() {
    let (_dir, addr, client) = spawn(true).await;
    create_note(&client, addr, "staged").await;

    let resp = call(&client, addr, "repo.status", json!({})).await;
    assert_eq!(resp.status(), 200);
    assert!(
        resp.headers()
            .get("content-type")
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with("application/json")
    );
    let body = body(resp).await;
    assert_eq!(body["warnings"], json!([]));
    let user = body["output"]["changes"]["user"].as_array().unwrap();
    assert!(
        user.iter()
            .any(|file| file["path"].as_str().unwrap().ends_with("notes/staged.md")),
        "{body}"
    );
    assert_eq!(body["output"]["merge"], Value::Null);
}

#[tokio::test]
async fn status_reports_sync_against_the_plan_repo_s_remote_default() {
    let (dir, addr, client) = spawn(true).await;
    let bare = TempDir::new().unwrap();
    assert!(git(bare.path(), &["init", "--bare", "-q"]).status.success());
    let mut store = GitStore::new(dir.path()).unwrap();
    let repo: &mut dyn PlanRepo = &mut store;
    repo.add_remote("origin", bare.path().to_str().unwrap())
        .unwrap();
    repo.push("origin", false).unwrap();
    repo.fetch("origin").unwrap();

    let resp = call(&client, addr, "repo.status", json!({})).await;
    let status = body(resp).await;
    assert_eq!(status["output"]["sync"], Value::Null, "{status}");

    // `remote.default` set, and one commit the remote does not have.
    let config = dir.path().join("rdm.toml");
    let mut text = std::fs::read_to_string(&config).unwrap();
    text.push_str("\n[remote]\ndefault = \"origin\"\n");
    std::fs::write(&config, text).unwrap();
    store.commit_whole_tree("set remote.default").unwrap();

    let resp = call(&client, addr, "repo.status", json!({})).await;
    assert_eq!(resp.status(), 200);
    let status = body(resp).await;
    let sync = &status["output"]["sync"];
    assert_eq!(sync["remote"], "origin", "{status}");
    assert_eq!(sync["ahead"], 1, "{status}");
    assert_eq!(sync["behind"], 0, "{status}");
}

#[tokio::test]
async fn commit_lands_only_the_server_s_changeset() {
    let (dir, addr, client) = spawn(true).await;
    write_as(dir.path(), "other-cs", "notes/other.md");
    create_note(&client, addr, "landed").await;

    let resp = call(
        &client,
        addr,
        "repo.commit",
        json!({ "message": "land it" }),
    )
    .await;
    assert_eq!(resp.status(), 200);
    let advertised = resp
        .headers()
        .get(CHANGESET_HEADER)
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    let body = body(resp).await;
    assert_eq!(body["output"]["changeset"], json!(advertised));
    assert_eq!(advertised, SERVER_CS);
    assert!(body["output"]["commit"].is_string(), "{body}");

    let dirty = dirty(dir.path());
    assert_eq!(dirty, vec!["notes/other.md".to_string()], "{dirty:?}");
}

#[tokio::test]
async fn inputs_beyond_the_server_s_changeset_are_forbidden() {
    let (_dir, addr, client) = spawn(true).await;
    for (op, input, command) in [
        ("repo.commit", json!({ "all": true }), "rdm commit --all"),
        (
            "repo.commit",
            json!({ "changeset": "other" }),
            "rdm commit --changeset",
        ),
        (
            "repo.status",
            json!({ "fetch": true }),
            "rdm status --fetch",
        ),
        (
            "repo.discard",
            json!({ "force": true, "all": true }),
            "rdm discard --force --all",
        ),
    ] {
        let resp = call(&client, addr, op, input.clone()).await;
        assert_eq!(resp.status(), 403, "{op} {input}");
        let detail = body(resp).await["detail"].as_str().unwrap().to_string();
        assert!(detail.contains(command), "{op} {input}: {detail}");
    }
}

#[tokio::test]
async fn discard_needs_force() {
    let (dir, addr, client) = spawn(true).await;
    create_note(&client, addr, "dropped").await;

    let resp = call(&client, addr, "repo.discard", json!({})).await;
    assert_eq!(resp.status(), 409);
    assert!(!dirty(dir.path()).is_empty(), "nothing was discarded");

    let resp = call(&client, addr, "repo.discard", json!({ "force": true })).await;
    assert_eq!(resp.status(), 200);
    assert!(dirty(dir.path()).is_empty(), "{:?}", dirty(dir.path()));
}

#[tokio::test]
async fn discard_is_forbidden_while_the_operator_s_merge_is_in_progress() {
    let (dir, addr, client) = spawn(true).await;
    start_conflicting_merge(dir.path());
    // The operator's resolution, made in the tree.
    std::fs::write(dir.path().join("conflict.md"), "resolved\n").unwrap();

    let resp = call(&client, addr, "repo.discard", json!({ "force": true })).await;
    assert_eq!(resp.status(), 403);
    let detail = body(resp).await["detail"].as_str().unwrap().to_string();
    assert!(detail.contains("rdm discard --force"), "{detail}");

    let mut store = GitStore::new(dir.path()).unwrap();
    let repo: &mut dyn PlanRepo = &mut store;
    assert!(repo.merge_in_progress().unwrap(), "the merge was aborted");
    assert_eq!(
        repo.unmerged().unwrap(),
        vec!["conflict.md".to_string()],
        "the merge's conflicts are intact"
    );
    assert_eq!(
        std::fs::read_to_string(dir.path().join("conflict.md")).unwrap(),
        "resolved\n",
        "the operator's resolution survives"
    );
}

#[tokio::test]
async fn commit_is_forbidden_while_the_operator_s_merge_is_in_progress() {
    let (dir, addr, client) = spawn(true).await;
    create_note(&client, addr, "staged").await;
    start_conflicting_merge(dir.path());
    // The operator's resolution, made in the tree.
    std::fs::write(dir.path().join("conflict.md"), "resolved\n").unwrap();
    let head = git(dir.path(), &["rev-parse", "HEAD"]).stdout;

    let resp = call(&client, addr, "repo.commit", json!({ "message": "land" })).await;
    assert_eq!(resp.status(), 403);
    let detail = body(resp).await["detail"].as_str().unwrap().to_string();
    assert!(detail.contains("rdm resolve <file>"), "{detail}");

    assert!(dir.path().join(".git/MERGE_HEAD").exists());
    assert_eq!(git(dir.path(), &["rev-parse", "HEAD"]).stdout, head);
    let mut store = GitStore::new(dir.path()).unwrap();
    let repo: &mut dyn PlanRepo = &mut store;
    assert_eq!(repo.unmerged().unwrap(), ["conflict.md"]);
    assert_eq!(
        std::fs::read_to_string(dir.path().join("conflict.md")).unwrap(),
        "resolved\n",
        "the operator's resolution survives"
    );
    assert!(
        dirty(dir.path()).contains(&"projects/demo/notes/staged.md".to_string()),
        "the server's change stays staged"
    );
}

#[tokio::test]
async fn every_refused_operation_names_its_command_and_others_are_not_found() {
    let (_dir, addr, client) = spawn(true).await;
    for (op, input, command) in [
        ("repo.resolve", json!({ "file": "x" }), "rdm resolve"),
        ("session.adopt", json!({ "id": "x" }), "rdm session adopt"),
        (
            "session.discard",
            json!({ "id": "x", "force": true }),
            "rdm session discard",
        ),
        ("session.gc", json!({}), "rdm session gc"),
        (
            "remote.add",
            json!({ "name": "o", "url": "https://example.invalid/x.git" }),
            "rdm remote add",
        ),
        ("remote.remove", json!({ "name": "o" }), "rdm remote remove"),
        ("remote.list", json!({}), "rdm remote list"),
        ("remote.fetch", json!({}), "rdm remote fetch"),
        ("remote.push", json!({}), "rdm remote push"),
        ("remote.pull", json!({}), "rdm remote pull"),
    ] {
        let resp = call(&client, addr, op, input).await;
        assert_eq!(resp.status(), 403, "{op}");
        let detail = body(resp).await["detail"].as_str().unwrap().to_string();
        assert!(detail.contains(command), "{op}: {detail}");
    }
    let resp = call(&client, addr, "no.such-op", json!({})).await;
    assert_eq!(resp.status(), 404);
}

#[tokio::test]
async fn the_session_reads_are_answered() {
    let (_dir, addr, client) = spawn(true).await;
    let resp = call(&client, addr, "session.id", json!({})).await;
    assert_eq!(resp.status(), 200);
    assert_eq!(body(resp).await["output"]["id"], json!(SERVER_CS));
    for op in ["session.list", "session.journal", "repo.conflicts"] {
        let resp = call(&client, addr, op, json!({})).await;
        assert_eq!(resp.status(), 200, "{op}");
    }
}

#[tokio::test]
async fn invalid_input_is_a_bad_request() {
    let (_dir, addr, client) = spawn(true).await;
    let resp = call(&client, addr, "repo.status", json!({ "bogus": 1 })).await;
    assert_eq!(resp.status(), 400);
}

#[tokio::test]
async fn a_form_encoded_body_is_unsupported() {
    let (_dir, addr, client) = spawn(true).await;
    let resp = client
        .post(format!("http://{addr}/ops/repo.commit"))
        .header("content-type", "application/x-www-form-urlencoded")
        .body("message=x")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 415);
}

#[tokio::test]
async fn a_foreign_host_header_is_forbidden_while_loopback_only() {
    let (_dir, addr, client) = spawn(true).await;
    let resp = client
        .post(format!("http://{addr}/ops/repo.status"))
        .header("host", "evil.example")
        .json(&json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 403);

    let (_dir, addr, client) = spawn(false).await;
    let resp = client
        .post(format!("http://{addr}/ops/repo.status"))
        .header("host", "evil.example")
        .json(&json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
}

#[tokio::test]
async fn ops_responses_are_never_marked_staged() {
    let (_dir, addr, client) = spawn(true).await;
    create_note(&client, addr, "staged").await;
    for op in ["repo.status", "repo.commit"] {
        let resp = call(&client, addr, op, json!({})).await;
        assert_eq!(resp.status(), 200, "{op}");
        assert!(resp.headers().get(STAGED_HEADER).is_none(), "{op}");
        assert_eq!(resp.headers().get(CHANGESET_HEADER).unwrap(), SERVER_CS);
    }
}
