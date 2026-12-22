//! A server over a git-backed plan repo and a real bound listener.

#![allow(dead_code)]

use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;

use rdm_kernel::kind::KindRegistry;
use rdm_kernel::session::SessionId;
use rdm_kernel::store::repo::PlanRepo;
use rdm_kernel::store::{Store, VersionedStore};
use rdm_server::host::ServerHost;
use rdm_server::state::AppState;
use rdm_store_git::GitStore;
use reqwest::{Client, Method, RequestBuilder, Response};
use serde_json::Value;
use tempfile::TempDir;

/// The changeset the server is pinned to.
pub const SERVER_CS: &str = "server-cs";

/// A served plan repo with project `demo`, committed.
pub struct Server {
    /// The plan repo.
    pub dir: TempDir,
    /// Where the server listens.
    pub addr: SocketAddr,
    /// A client that follows no redirect.
    pub client: Client,
}

impl Server {
    /// A server of `host`, bound to loopback, staging into [`SERVER_CS`].
    pub async fn start(host: ServerHost) -> Server {
        Server::start_with(host, |state| state).await
    }

    /// [`start`](Self::start) with the state as `adjust` makes it.
    pub async fn start_with(host: ServerHost, adjust: impl FnOnce(AppState) -> AppState) -> Server {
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
            |root: &Path, changeset: Option<&SessionId>, kinds: &'static KindRegistry| {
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
        let app = rdm_server::router::build_router(adjust(state));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        let client = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap();
        Server { dir, addr, client }
    }

    /// A request of `method` to `path`.
    pub fn request(&self, method: Method, path: &str) -> RequestBuilder {
        self.client
            .request(method, format!("http://{}{path}", self.addr))
    }

    /// GETs `path`, accepting `accept`.
    pub async fn get(&self, path: &str, accept: &str) -> Response {
        let request = self.request(Method::GET, path).header("accept", accept);
        request.send().await.unwrap()
    }

    /// POSTs `body` as JSON to `path`, accepting JSON.
    pub async fn post(&self, path: &str, body: &Value) -> Response {
        let request = self
            .request(Method::POST, path)
            .header("accept", "application/json");
        request.json(body).send().await.unwrap()
    }

    /// Whether the plan repo holds `path`.
    pub fn holds(&self, path: &str) -> bool {
        self.dir.path().join(path).exists()
    }

    /// Every dirty path of the whole tree, sorted.
    pub fn dirty(&self) -> Vec<String> {
        let mut store = GitStore::new(self.dir.path()).unwrap();
        let repo: &mut dyn PlanRepo = &mut store;
        let report = repo.status_report(true).unwrap();
        let mut paths: Vec<String> = report.all().into_iter().map(|file| file.path).collect();
        paths.sort();
        paths
    }

    /// The dirty paths the server's changeset claims, sorted.
    pub fn staged(&self) -> Vec<String> {
        let mut store = GitStore::new(self.dir.path())
            .unwrap()
            .with_session_id(SessionId::new(SERVER_CS).unwrap());
        let repo: &mut dyn PlanRepo = &mut store;
        let report = repo.status_report(false).unwrap();
        let mut paths: Vec<String> = report.user.into_iter().map(|file| file.path).collect();
        paths.sort();
        paths
    }
}

/// The value of response header `name`, when it has one.
pub fn header<'r>(response: &'r Response, name: &str) -> Option<&'r str> {
    let value = response.headers().get(name)?;
    Some(value.to_str().unwrap())
}
