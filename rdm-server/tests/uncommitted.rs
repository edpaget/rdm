//! What a page's operation is told of the files the server has staged: the
//! call-context entry `adapter.uncommitted`, over a real listener. The page
//! that shows it is tested with the first-party ones.

mod support;

use std::sync::Arc;

use rdm_host::{
    Extension, ExtensionError, ExtensionHost, Host, HttpBody, Manifest, OperationSpec, RouteMethod,
    RouteRequest, RouteResponse, RouteSpec,
};
use rdm_kernel::session::SessionId;
use rdm_kernel::store::{RelPath, Store};
use rdm_server::host::ServerHost;
use rdm_store_git::GitStore;
use reqwest::Method;
use serde_json::{Value, json};
use support::ext;
use support::server::{SERVER_CS, Server};

/// Answers each of its routes with the context entry it was given, `null`
/// for none.
struct Echo;

impl Extension for Echo {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        let route = |method: RouteMethod, op: &str| {
            RouteSpec::new(method, "/entry", op).produces(&["application/json", "text/html"])
        };
        let operation = |name: &str, mutates: bool| OperationSpec {
            name: name.to_string(),
            summary: "Echoes".to_string(),
            input: rdm_host::http::request_schema(),
            output: rdm_host::http::response_schema(),
            mutates,
            hints: Default::default(),
            renders: Vec::new(),
            view: false,
        };
        Ok(Manifest {
            operations: vec![operation("echo.read", false), operation("echo.write", true)],
            routes: vec![
                route(RouteMethod::Get, "echo.read"),
                route(RouteMethod::Post, "echo.write"),
            ],
            ..ext::manifest("echo")
        })
    }

    fn call(
        &mut self,
        _: &str,
        input: Value,
        host: &mut dyn Host,
    ) -> Result<Value, ExtensionError> {
        let request: RouteRequest = serde_json::from_value(input).unwrap();
        let entry = host.context().get("adapter.uncommitted");
        let mut answer = RouteResponse::new(200);
        answer.body = Some(HttpBody::from_bytes(
            Some(&request.media_type),
            json!(entry).to_string().as_bytes(),
        ));
        Ok(json!(answer))
    }
}

/// A host of [`Echo`], with the plan-repo operations when `repo`.
fn host(repo: bool) -> ServerHost {
    ServerHost::new(move || {
        let builder =
            ExtensionHost::builder(rdm_core::vocabulary::base_registry()).extension(Box::new(Echo));
        if repo {
            builder.repo_operations()
        } else {
            builder
        }
    })
}

/// Writes `path` into the changeset `id` of the plan repo of `server`.
fn stage(server: &Server, id: &str, path: &str) {
    let mut store = GitStore::new(server.dir.path())
        .unwrap()
        .with_session_id(SessionId::new(id).unwrap());
    Store::write(&mut store, &RelPath::new(path).unwrap(), "new\n".into()).unwrap();
    Store::commit(&mut store).unwrap();
}

/// The entry the answer to a request of `method` as `accept` had.
async fn entry(server: &Server, method: Method, accept: &str) -> Value {
    let request = server.request(method, "/x/echo/entry");
    let answer = request.header("accept", accept).send().await.unwrap();
    assert_eq!(answer.status(), 200);
    serde_json::from_str(&answer.text().await.unwrap()).unwrap()
}

#[tokio::test]
async fn a_page_is_told_the_files_of_the_server_s_changeset() {
    let server = Server::start(host(true)).await;
    assert_eq!(
        entry(&server, Method::GET, "text/html").await,
        json!({ "files": [] })
    );
    stage(&server, SERVER_CS, "ours.md");
    stage(&server, "another", "theirs.md");
    assert_eq!(
        entry(&server, Method::GET, "text/html").await,
        json!({ "files": [{ "path": "ours.md", "change": "added" }] })
    );
}

#[tokio::test]
async fn an_answer_that_is_no_page_is_told_nothing() {
    let server = Server::start(host(true)).await;
    stage(&server, SERVER_CS, "ours.md");
    for (method, accept) in [
        (Method::GET, "application/json"),
        (Method::POST, "text/html"),
        (Method::POST, "application/json"),
    ] {
        let told = entry(&server, method.clone(), accept).await;
        assert_eq!(told, Value::Null, "{method} as {accept}");
    }
}

#[tokio::test]
async fn a_page_is_told_nothing_without_plan_repo_operations_or_a_plan_repo() {
    let server = Server::start(host(false)).await;
    stage(&server, SERVER_CS, "ours.md");
    assert_eq!(entry(&server, Method::GET, "text/html").await, Value::Null);

    // The operations are there, but the store keeps no plan repo.
    let server = Server::start_with(host(true), |state| {
        state.with_store_factory(Arc::new(|root, _, kinds| {
            Box::new(rdm_store_fs::FsStore::new(root).with_kinds(kinds))
        }))
    })
    .await;
    stage(&server, SERVER_CS, "ours.md");
    assert_eq!(entry(&server, Method::GET, "text/html").await, Value::Null);
}

#[tokio::test]
async fn a_changeset_that_cannot_be_read_is_told_as_that_and_fails_no_page() {
    let server = Server::start(host(true)).await;
    stage(&server, SERVER_CS, "ours.md");
    let store = GitStore::new(server.dir.path()).unwrap();
    let changesets = store.session_paths().unwrap().changesets_dir();
    let journal = std::fs::read_dir(changesets)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| path.file_stem().is_some_and(|stem| stem == SERVER_CS))
        .unwrap();
    std::fs::remove_file(&journal).unwrap();
    std::fs::create_dir(&journal).unwrap();
    assert_eq!(
        entry(&server, Method::GET, "text/html").await,
        json!("unreadable")
    );
}
