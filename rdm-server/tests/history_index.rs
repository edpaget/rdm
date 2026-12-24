//! What requests are told of each document's last commit, from the index the
//! server keeps of the plan repo's history.

mod support;

use std::sync::Arc;
use std::time::{Duration, Instant};

use rdm_host::{
    AdapterHints, Extension, ExtensionError, HistoryIndex, Host, LastChanges, Manifest,
    OperationSpec, RouteMethod, RouteResponse, RouteSpec,
};
use rdm_kernel::Result as KernelResult;
use rdm_kernel::commit_log::{CommitLog, LoggedCommit};
use rdm_kernel::kind::DocRef;
use rdm_server::state::AppState;
use rdm_store_git::GitCommitLog;
use serde_json::{Value, json};

use support::ext::{Latch, WATCHDOG, manifest};
use support::git_test_support::git;
use support::host_with;
use support::server::Server;

/// The `dates` extension: `dates.last` answers what the host says of note
/// `first`, and so does the page `GET /last`.
struct Dates;

impl Extension for Dates {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        let operation = |name: &str| OperationSpec {
            name: name.to_string(),
            summary: "The last commit of the note".to_string(),
            input: json!({ "type": "object" }),
            output: json!({}),
            mutates: false,
            hints: AdapterHints::default(),
            renders: Vec::new(),
            view: false,
        };
        let page = RouteSpec::new(RouteMethod::Get, "/last", "dates.page");
        Ok(Manifest {
            operations: vec![operation("dates.last"), operation("dates.page")],
            routes: vec![page.produces(&["application/json"])],
            ..manifest("dates")
        })
    }

    fn call(&mut self, op: &str, _: Value, host: &mut dyn Host) -> Result<Value, ExtensionError> {
        let notes = [DocRef::new("note", "first")];
        let answer = match host.last_changes("demo", &notes)? {
            LastChanges::NotIndexed => json!("not indexed"),
            LastChanges::Reading => json!("reading"),
            LastChanges::Known(changes) => json!({
                "commit": changes[0].commit.as_ref().map(|commit| &commit.sha),
                "uncommitted": changes[0].uncommitted,
            }),
        };
        Ok(match op {
            "dates.page" => {
                json!(RouteResponse::new(200).body("application/json", answer.to_string()))
            }
            _ => answer,
        })
    }
}

/// What the next call is told of the note.
async fn last(server: &Server) -> Value {
    let answer = server.post("/ops/dates.last", &json!({})).await;
    assert_eq!(answer.status(), 200);
    answer.json::<Value>().await.unwrap()["output"].take()
}

/// What a call is told of the note once the first walk is done.
async fn known(server: &Server) -> Value {
    let by = Instant::now() + WATCHDOG;
    loop {
        let answer = last(server).await;
        if answer != "reading" {
            return answer;
        }
        assert!(Instant::now() < by, "the walk never ended");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

/// Writes note `first`, through the server.
async fn create(server: &Server) {
    let note = json!({ "project": "demo", "slug": "first", "title": "First" });
    assert_eq!(server.post("/ops/note.create", &note).await.status(), 200);
}

fn head(server: &Server) -> String {
    let output = git(server.dir.path(), &["rev-parse", "HEAD"]);
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}

#[tokio::test]
async fn the_call_after_a_commit_names_it() {
    let host = host_with(|| vec![Box::new(Dates)]);
    let server = Server::start_with(host, AppState::with_history_index).await;
    let nothing = json!({ "commit": null, "uncommitted": false });
    assert_eq!(known(&server).await, nothing);

    create(&server).await;
    let written = json!({ "commit": null, "uncommitted": true });
    assert_eq!(last(&server).await, written);

    let commit = server.post("/ops/repo.commit", &json!({})).await;
    assert_eq!(commit.status(), 200);
    let committed = json!({ "commit": head(&server), "uncommitted": false });
    assert_eq!(last(&server).await, committed);
}

#[tokio::test]
async fn an_extension_s_page_is_told_what_a_call_is() {
    let host = host_with(|| vec![Box::new(Dates)]);
    let server = Server::start_with(host, AppState::with_history_index).await;
    create(&server).await;
    let commit = server.post("/ops/repo.commit", &json!({})).await;
    assert_eq!(commit.status(), 200);
    let committed = json!({ "commit": head(&server), "uncommitted": false });
    assert_eq!(known(&server).await, committed);

    let page = server.get("/x/dates/last", "application/json").await;
    assert_eq!(page.status(), 200);
    assert_eq!(page.json::<Value>().await.unwrap(), committed);
}

#[tokio::test]
async fn a_server_given_no_index_says_so() {
    let server = Server::start(host_with(|| vec![Box::new(Dates)])).await;
    assert_eq!(last(&server).await, "not indexed");
}

/// A git log whose whole walk stops at the latch.
struct Held(GitCommitLog, Arc<Latch>);

impl CommitLog for Held {
    fn head(&self) -> KernelResult<Option<String>> {
        self.0.head()
    }

    fn is_ancestor(&self, ancestor: &str, descendant: &str) -> KernelResult<bool> {
        self.0.is_ancestor(ancestor, descendant)
    }

    fn commits(&self, head: &str, since: Option<&str>) -> KernelResult<Vec<LoggedCommit>> {
        if since.is_none() {
            self.1.park();
        }
        self.0.commits(head, since)
    }

    fn content_id(&self, text: &str) -> KernelResult<String> {
        self.0.content_id(text)
    }
}

#[tokio::test]
async fn pages_and_calls_are_answered_while_the_history_is_first_read() {
    let latch = Arc::new(Latch::default());
    let held = latch.clone();
    let host = host_with(|| vec![Box::new(Dates)]);
    let server = Server::start_with(host, |state| {
        let log = GitCommitLog::open(&state.plan_root).unwrap();
        let index = HistoryIndex::new(Arc::new(Held(log, held)));
        index.start();
        AppState {
            history: Some(index),
            ..state
        }
    })
    .await;
    latch.parked(1).await;

    create(&server).await;
    let page = server
        .get("/projects/demo/docs/note/first", "text/html")
        .await;
    assert_eq!(page.status(), 200);
    assert!(page.text().await.unwrap().contains("<h1>First</h1>"));
    assert_eq!(last(&server).await, "reading");

    latch.open();
    let written = json!({ "commit": null, "uncommitted": true });
    assert_eq!(known(&server).await, written);
}
