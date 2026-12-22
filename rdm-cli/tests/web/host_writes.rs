//! Every HTTP write is one host call: a `validate` subscriber's refusal of a
//! route's write is a 409 that writes nothing, and a `post-write`
//! subscriber sees the write a route makes.
//!
//! The server runs over a real git-backed plan repo, seeded through `/ops`,
//! with a test-only extension registered beside the built-ins.

use crate::support;

use std::net::SocketAddr;
use std::path::Path;
use std::sync::{Arc, Mutex};

use rdm_extkit::Kit;
use rdm_host::{
    Event, EventDetail, EventName, Extension, ExtensionError, Host, Manifest, Reason, Subscription,
    Verdict,
};
use rdm_kernel::session::SessionId;
use rdm_kernel::store::{Store, VersionedStore};
use rdm_server::state::AppState;
use rdm_store_git::GitStore;
use reqwest::Client;
use serde_json::{Value, json};
use tempfile::TempDir;

/// The text the test extension refuses.
const FORBIDDEN: &str = "FORBIDDEN";

/// The events the test extension saw: `(event, operation, document)`.
type Seen = Arc<Mutex<Vec<(EventName, Option<String>, String)>>>;

/// Refuses (at `validate`) any task or review whose source text holds
/// [`FORBIDDEN`], and records every `validate` and `post-write` it is
/// sent.
struct Forbid {
    seen: Seen,
}

const KIT: Kit = Kit::new("forbid");

impl Extension for Forbid {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        let kinds = vec!["task".to_string(), "review".to_string()];
        KIT.manifest_with(
            "0.1.0",
            Vec::new(),
            vec![
                Subscription {
                    event: EventName::Validate,
                    kinds: kinds.clone(),
                    detail: EventDetail::Full,
                },
                Subscription {
                    event: EventName::PostWrite,
                    kinds,
                    detail: EventDetail::Refs,
                },
            ],
        )
    }

    fn call(&mut self, op: &str, _: Value, _: &mut dyn Host) -> Result<Value, ExtensionError> {
        Err(KIT.unknown_operation(op))
    }

    fn event(&mut self, event: &Event, _: &mut dyn Host) -> Result<Verdict, ExtensionError> {
        let mut reasons = Vec::new();
        for change in &event.changes {
            let doc = format!("{}/{}", change.kind, change.id);
            self.seen
                .lock()
                .unwrap()
                .push((event.event, event.operation.clone(), doc.clone()));
            let text = change
                .delta
                .as_ref()
                .and_then(|delta| delta.new.as_deref())
                .unwrap_or_default();
            if event.event == EventName::Validate && text.contains(FORBIDDEN) {
                reasons.push(Reason {
                    doc: Some(doc),
                    message: format!("the document holds {FORBIDDEN}"),
                });
            }
        }
        Ok(if reasons.is_empty() {
            Verdict::Accept
        } else {
            Verdict::Refuse(reasons)
        })
    }
}

/// A committed git plan repo with project `demo`, and a server over it
/// pinned to its own changeset, with [`Forbid`] registered; what it saw.
async fn spawn() -> (TempDir, SocketAddr, Client, Seen) {
    let dir = TempDir::new().unwrap();
    let mut store = GitStore::init(dir.path()).unwrap();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "demo", "Demo").unwrap();
    Store::commit(&mut store).unwrap();
    store.commit_whole_tree("seed").unwrap();

    let seen: Seen = Arc::default();
    let host_seen = seen.clone();
    let state = AppState {
        host: support::host_with(move || {
            vec![Box::new(Forbid {
                seen: host_seen.clone(),
            }) as Box<dyn Extension>]
        }),
        plan_root: dir.path().to_path_buf(),
        loopback_only: false,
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
    .with_resolved_changeset(Some("host-writes".to_string()));

    let app = rdm_server::router::build_router(state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    (dir, addr, Client::new(), seen)
}

/// `POST /ops/{op}` of `input`: the output, after asserting success.
async fn op(client: &Client, addr: SocketAddr, op: &str, input: Value) -> Value {
    let resp = client
        .post(format!("http://{addr}/ops/{op}"))
        .json(&input)
        .send()
        .await
        .unwrap();
    let status = resp.status();
    let body: Value = resp.json().await.unwrap();
    assert_eq!(status, 200, "{op}: {body}");
    body["output"].clone()
}

/// Task `t` with body `Before.`, created and committed through `/ops`.
async fn seed_task(client: &Client, addr: SocketAddr) {
    op(
        client,
        addr,
        "task.create",
        json!({ "project": "demo", "slug": "t", "title": "T", "body": "Before." }),
    )
    .await;
    op(client, addr, "repo.commit", json!({ "message": "seed" })).await;
}

/// The plan repo's uncommitted paths, as `repo.status` lists them.
async fn pending(client: &Client, addr: SocketAddr) -> Vec<String> {
    let status = op(client, addr, "repo.status", json!({})).await;
    status["changes"]
        .as_object()
        .into_iter()
        .flat_map(|groups| groups.values())
        .filter_map(Value::as_array)
        .flatten()
        .filter_map(|file| file["path"].as_str().map(str::to_string))
        .collect()
}

#[tokio::test]
async fn a_validate_refusal_of_a_task_patch_is_a_409_and_writes_nothing() {
    let (_dir, addr, client, _) = spawn().await;
    seed_task(&client, addr).await;
    assert_eq!(pending(&client, addr).await, Vec::<String>::new());

    let resp = client
        .patch(format!("http://{addr}/projects/demo/tasks/t"))
        .header("accept", "application/hal+json")
        .json(&json!({ "body": FORBIDDEN }))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 409);
    assert_eq!(
        resp.headers().get("content-type").unwrap(),
        "application/problem+json"
    );
    let problem: Value = resp.json().await.unwrap();
    let detail = problem["detail"].as_str().unwrap_or_default();
    assert!(detail.contains("the document holds FORBIDDEN"), "{problem}");

    let task = op(
        &client,
        addr,
        "task.show",
        json!({ "project": "demo", "slug": "t" }),
    )
    .await;
    assert_eq!(
        task["body"].as_str().map(str::trim),
        Some("Before."),
        "{task}"
    );
    assert_eq!(pending(&client, addr).await, Vec::<String>::new());
}

#[tokio::test]
async fn a_post_write_subscriber_sees_a_task_patch() {
    let (_dir, addr, client, seen) = spawn().await;
    seed_task(&client, addr).await;
    seen.lock().unwrap().clear();

    let resp = client
        .patch(format!("http://{addr}/projects/demo/tasks/t"))
        .header("accept", "application/hal+json")
        .json(&json!({ "body": "After." }))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);

    let seen = seen.lock().unwrap().clone();
    assert!(
        seen.contains(&(
            EventName::PostWrite,
            Some("web.task-update".to_string()),
            "task/t".to_string()
        )),
        "{seen:?}"
    );
}

#[tokio::test]
async fn a_validate_refusal_of_a_review_form_post_is_a_409_and_writes_nothing() {
    let (_dir, addr, client, _) = spawn().await;
    seed_task(&client, addr).await;
    let review = op(
        &client,
        addr,
        "review.start",
        json!({ "project": "demo", "on": "task/t", "author": "ed" }),
    )
    .await;
    let id = review["id"].as_str().unwrap().to_string();
    let form = format!("http://{addr}/projects/demo/reviews/{id}/form/comments");
    let comment = format!("body=Holds+{FORBIDDEN}.&doc_stem=");

    let resp = client
        .post(&form)
        .header("accept", "text/html")
        .header("content-type", "application/x-www-form-urlencoded")
        .body(comment.clone())
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 409);
    assert!(
        resp.headers()["content-type"]
            .to_str()
            .unwrap()
            .starts_with("text/html")
    );
    let page = resp.text().await.unwrap();
    assert!(page.contains("the document holds FORBIDDEN"), "{page}");

    let resp = client
        .post(&form)
        .header("accept", "application/json")
        .header("content-type", "application/x-www-form-urlencoded")
        .body(comment)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 409);
    let body: Value = resp.json().await.unwrap();
    assert!(
        body["detail"]
            .as_str()
            .is_some_and(|e| e.contains("the document holds FORBIDDEN")),
        "{body}"
    );

    let shown = op(
        &client,
        addr,
        "review.show",
        json!({ "project": "demo", "review_id": id }),
    )
    .await;
    assert_eq!(shown["comments"], json!([]), "{shown}");
}
