//! `/ops` serves every registered operation: a create then a show round
//! trip, the schema's and the events' refusals, and every operation
//! described in JSON, HAL and HTML — against a real git-backed plan repo
//! and a real bound listener.

mod support;

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;

use rdm_host::semver::{Version, VersionReq};
use rdm_host::{
    ErrorClass, Event, EventDetail, EventName, Extension, ExtensionError, Host, Manifest, Reason,
    Subscription, Verdict,
};
use rdm_kernel::session::SessionId;
use rdm_kernel::store::repo::PlanRepo;
use rdm_kernel::store::{Store, VersionedStore};
use rdm_server::host::ServerHost;
use rdm_server::router::STAGED_HEADER;
use rdm_server::state::AppState;
use rdm_store_git::GitStore;
use reqwest::Client;
use serde_json::{Value, json};
use tempfile::TempDir;

/// A committed git plan repo with project `demo`, served with `host`.
async fn spawn(host: ServerHost) -> (TempDir, SocketAddr, Client) {
    let dir = TempDir::new().unwrap();
    let mut store = GitStore::init(dir.path()).unwrap();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "demo", "Demo Project").unwrap();
    Store::commit(&mut store).unwrap();
    store.commit_whole_tree("seed").unwrap();

    let state = AppState {
        host,
        plan_root: dir.path().to_path_buf(),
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
    .with_resolved_changeset(Some("server-cs".to_string()));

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

/// GETs `path` accepting `accept`.
async fn get(client: &Client, addr: SocketAddr, path: &str, accept: &str) -> reqwest::Response {
    client
        .get(format!("http://{addr}{path}"))
        .header("accept", accept)
        .send()
        .await
        .unwrap()
}

/// A response's content type.
fn content_type(resp: &reqwest::Response) -> String {
    resp.headers()
        .get("content-type")
        .unwrap()
        .to_str()
        .unwrap()
        .to_string()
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

#[tokio::test]
async fn task_create_then_show_round_trips_and_only_the_create_is_staged() {
    let (_dir, addr, client) = spawn(support::host()).await;

    let resp = call(
        &client,
        addr,
        "task.create",
        json!({ "project": "demo", "slug": "t1", "title": "T" }),
    )
    .await;
    assert_eq!(resp.status(), 200);
    assert!(resp.headers().get(STAGED_HEADER).is_some());

    let resp = call(
        &client,
        addr,
        "task.show",
        json!({ "project": "demo", "slug": "t1" }),
    )
    .await;
    assert_eq!(resp.status(), 200);
    assert!(resp.headers().get(STAGED_HEADER).is_none());
    let body: Value = resp.json().await.unwrap();
    assert_eq!(body["output"]["slug"], "t1", "{body}");
    assert_eq!(body["output"]["title"], "T", "{body}");
}

#[tokio::test]
async fn input_the_schema_refuses_is_a_bad_request_naming_it() {
    let (_dir, addr, client) = spawn(support::host()).await;
    let resp = call(
        &client,
        addr,
        "task.create",
        json!({ "project": "demo", "title": "T" }),
    )
    .await;
    assert_eq!(resp.status(), 400);
    assert!(content_type(&resp).starts_with("application/problem+json"));
    let body: Value = resp.json().await.unwrap();
    let detail = body["detail"].as_str().unwrap();
    assert!(detail.contains("slug"), "{detail}");
}

/// A built-in that subscribes to `event` on tasks and refuses one titled
/// `forbidden`.
struct Gatekeeper(EventName);

impl Extension for Gatekeeper {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        Ok(Manifest {
            name: "gatekeeper".to_string(),
            version: Version::new(1, 0, 0),
            api: VersionReq::parse("^0.1").unwrap(),
            requires: BTreeMap::new(),
            operations: Vec::new(),
            subscriptions: vec![Subscription {
                event: self.0,
                kinds: vec!["task".to_string()],
                detail: EventDetail::Full,
            }],
            routes: Vec::new(),
            assets: Vec::new(),
        })
    }

    fn call(&mut self, op: &str, _: Value, _: &mut dyn Host) -> Result<Value, ExtensionError> {
        Err(ExtensionError::new(
            "gatekeeper.unknown",
            format!("no operation {op}"),
            ErrorClass::NotFound,
        ))
    }

    fn event(&mut self, event: &Event, _: &mut dyn Host) -> Result<Verdict, ExtensionError> {
        let forbidden = event.changes.iter().any(|change| {
            change
                .delta
                .as_ref()
                .and_then(|delta| delta.new.as_deref())
                .and_then(|text| rdm_kernel::Doc::parse(text).ok())
                .and_then(|doc| rdm_kernel::query::scalar(&doc, "title").ok().flatten())
                .as_deref()
                == Some("forbidden")
        });
        Ok(if forbidden {
            Verdict::Refuse(vec![Reason {
                doc: None,
                message: "a task may not be titled `forbidden`".to_string(),
            }])
        } else {
            Verdict::Accept
        })
    }
}

#[tokio::test]
async fn a_pre_write_or_validate_refusal_is_a_conflict_and_writes_nothing() {
    for event in [EventName::PreWrite, EventName::Validate] {
        let host = support::host_with(move || vec![Box::new(Gatekeeper(event)) as Box<_>]);
        let (dir, addr, client) = spawn(host).await;

        let resp = call(
            &client,
            addr,
            "task.create",
            json!({ "project": "demo", "slug": "nope", "title": "forbidden" }),
        )
        .await;
        assert_eq!(resp.status(), 409, "{event:?}");
        let body: Value = resp.json().await.unwrap();
        assert!(
            body["detail"].as_str().unwrap().contains("forbidden"),
            "{event:?}: {body}"
        );
        assert!(
            !dir.path().join("projects/demo/tasks/nope.md").exists(),
            "{event:?}: the task was written"
        );
        assert_eq!(dirty(dir.path()), Vec::<String>::new(), "{event:?}");

        let resp = call(
            &client,
            addr,
            "task.create",
            json!({ "project": "demo", "slug": "fine", "title": "Fine" }),
        )
        .await;
        assert_eq!(resp.status(), 200, "{event:?}: an allowed write stands");
    }
}

#[tokio::test]
async fn every_operation_is_described_in_json_hal_and_html() {
    let (_dir, addr, client) = spawn(support::host()).await;

    let resp = get(&client, addr, "/ops", "application/json").await;
    assert_eq!(resp.status(), 200);
    assert!(content_type(&resp).starts_with("application/json"));
    let listing: Value = resp.json().await.unwrap();
    let names: Vec<String> = listing["operations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|op| op["name"].as_str().unwrap().to_string())
        .collect();
    let expected: Vec<String> = support::host()
        .host()
        .operations()
        .into_iter()
        .map(|(_, spec)| spec.name.clone())
        .collect();
    assert_eq!(names, expected);
    assert_eq!(listing["refused"], json!([]));

    let resp = get(&client, addr, "/ops", "application/hal+json").await;
    assert_eq!(resp.status(), 200);
    assert!(content_type(&resp).starts_with("application/hal+json"));
    let hal: Value = resp.json().await.unwrap();
    assert_eq!(hal["_links"]["self"]["href"], "/ops");
    assert_eq!(
        hal["_links"]["rdm:operation"].as_array().unwrap().len(),
        names.len()
    );

    let resp = get(&client, addr, "/ops", "text/html").await;
    assert_eq!(resp.status(), 200);
    assert!(content_type(&resp).starts_with("text/html"));
    let html = resp.text().await.unwrap();
    assert!(html.contains("task.create"), "{html}");

    for name in &names {
        let path = format!("/ops/{name}");
        let resp = get(&client, addr, &path, "application/json").await;
        assert_eq!(resp.status(), 200, "{name}");
        let spec: Value = resp.json().await.unwrap();
        for key in ["input", "output", "mutates"] {
            assert!(spec.get(key).is_some(), "{name}: no {key}: {spec}");
        }
        let resp = get(&client, addr, &path, "application/hal+json").await;
        assert_eq!(resp.status(), 200, "{name}");
        let hal: Value = resp.json().await.unwrap();
        assert_eq!(hal["_links"]["self"]["href"], path.as_str());
        assert_eq!(hal["_links"]["collection"]["href"], "/ops");
        let resp = get(&client, addr, &path, "text/html").await;
        assert_eq!(resp.status(), 200, "{name}");
        assert!(resp.text().await.unwrap().contains(name.as_str()), "{name}");
    }

    let resp = get(&client, addr, "/ops/no.such-op", "application/json").await;
    assert_eq!(resp.status(), 404);
    assert!(content_type(&resp).starts_with("application/problem+json"));
}
