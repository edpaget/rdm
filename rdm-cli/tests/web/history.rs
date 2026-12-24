//! The history of every kind `rdm serve` registers, at `?view=history` of its
//! generic page: the commits that changed a document, each with its diff,
//! over a git plan repo. What an entry holds is tested in
//! `rdm-host/tests/doc_history.rs`, and the page over any kind in
//! `rdm-server/tests/doc_history.rs`.

use crate::sandbox::git_test_support::{git, git_command};
use crate::support;

use std::net::SocketAddr;
use std::path::PathBuf;

use rdm_kernel::store::Store;
use rdm_server::state::AppState;
use rdm_store_git::GitStore;
use reqwest::Client;
use serde_json::{Value, json};
use tempfile::TempDir;

const JSON: &str = "application/json";
const HTML: &str = "text/html";

/// A served plan repo with project `demo`: roadmap `r`, its phase `r/one`,
/// task `t1`, plan `p1` implementing it, a run of `r` and a review of `t1`.
/// They were committed, then each was edited, and committed again.
struct Served {
    dir: TempDir,
    addr: SocketAddr,
    client: Client,
    /// Each document: its kind and its id.
    docs: Vec<(&'static str, String)>,
    /// The two commits, newest first.
    commits: [String; 2],
}

impl Served {
    async fn start() -> Served {
        let dir = TempDir::new().unwrap();
        let mut store = GitStore::init(dir.path()).unwrap();
        rdm_core::ops::init::init(&mut store).unwrap();
        rdm_core::ops::project::create_project(&mut store, "demo", "Demo").unwrap();
        Store::commit(&mut store).unwrap();
        store.commit_whole_tree("Start").unwrap();

        let create = |op: &str, mut input: Value| {
            input["project"] = json!("demo");
            support::call(dir.path(), op, input)["id"]
                .as_str()
                .map(str::to_string)
        };
        create("roadmap.create", json!({ "slug": "r", "title": "Road" }));
        let phase = json!({ "roadmap": "r", "slug": "one", "title": "One", "number": 1 });
        create("phase.create", phase);
        create("task.create", json!({ "slug": "t1", "title": "Task" }));
        let plan = json!({ "slug": "p1", "title": "Plan", "implements": "task/t1", "body": "Do." });
        create("plan.create", plan);
        let run = create(
            "run.record",
            json!({ "driver": "autopilot", "roadmap": "r" }),
        );
        let review = create(
            "review.start",
            json!({ "on": "task/t1", "author": "tester" }),
        );
        let docs = vec![
            ("roadmap", "r".to_string()),
            ("phase", "r/one".to_string()),
            ("task", "t1".to_string()),
            ("plan", "p1".to_string()),
            ("run", run.unwrap()),
            ("review", review.unwrap()),
        ];

        let state = AppState {
            host: support::host(),
            plan_root: dir.path().to_path_buf(),
            ..Default::default()
        };
        let app = rdm_server::router::build_router(state);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let mut served = Served {
            dir,
            addr,
            client: Client::new(),
            docs,
            commits: Default::default(),
        };

        let first = served.commit("Write them", "2026-03-01T23:30:00-05:00");
        for (kind, id) in &served.docs {
            let file = served.file(kind, id);
            let text = std::fs::read_to_string(&file).unwrap();
            let text = text.replace("\ntitle: ", "\ntitle: New ");
            std::fs::write(&file, format!("{text}\nAn added line.\n")).unwrap();
        }
        let second = served.commit("Edit them", "2026-04-05T12:00:00Z");
        served.commits = [second, first];
        served
    }

    /// Commits the whole tree as of `at`, returning the commit's id.
    fn commit(&self, summary: &str, at: &str) -> String {
        let root = self.dir.path();
        git(root, &["add", "-A"]);
        let committed = git_command()
            .args(["commit", "-q", "-m", summary])
            .env("GIT_COMMITTER_DATE", at)
            .current_dir(root)
            .output()
            .unwrap();
        assert!(committed.status.success(), "{committed:?}");
        let head = git(root, &["rev-parse", "HEAD"]).stdout;
        String::from_utf8(head).unwrap().trim().to_string()
    }

    /// Where document `<kind>/<id>` is stored.
    fn file(&self, kind: &str, id: &str) -> PathBuf {
        let input = json!({ "project": "demo", "kind": kind, "id": id });
        let doc = support::call(self.dir.path(), "doc.get", input);
        self.dir.path().join(doc["path"].as_str().unwrap())
    }

    async fn get(&self, path: &str, accept: &str) -> reqwest::Response {
        let request = self.client.get(format!("http://{}{path}", self.addr));
        let answer = request.header("accept", accept).send().await.unwrap();
        assert_eq!(answer.status(), 200, "{path} as {accept}");
        answer
    }

    async fn json(&self, path: &str, accept: &str) -> Value {
        self.get(path, accept).await.json().await.unwrap()
    }

    async fn html(&self, path: &str) -> String {
        self.get(path, HTML).await.text().await.unwrap()
    }
}

/// The address of the history of document `<kind>/<id>`.
fn history(kind: &str, id: &str) -> String {
    format!("/projects/demo/docs/{kind}/{id}?view=history")
}

/// `key` of every revision of the history `page`.
fn each(page: &Value, key: &str) -> Vec<String> {
    let revisions = page["revisions"].as_array().unwrap();
    let values = revisions.iter().map(|revision| revision[key].as_str());
    values.map(|value| value.unwrap().to_string()).collect()
}

#[tokio::test]
async fn every_registered_kind_has_its_history_newest_first() {
    let served = Served::start().await;
    let mut covered: Vec<&str> = served.docs.iter().map(|(kind, _)| *kind).collect();
    covered.sort_unstable();
    let host = support::host();
    let mut registered: Vec<&str> = host.kinds().kinds().map(|kind| kind.name()).collect();
    registered.sort_unstable();
    assert_eq!(covered, registered, "a kind has no document here");

    for (kind, id) in &served.docs {
        let path = history(kind, id);
        let page = served.json(&path, JSON).await;
        let input = json!({ "project": "demo", "kind": kind, "id": id });
        let called = support::call(served.dir.path(), "doc.history", input);
        assert_eq!(page, called, "{path}");
        assert_eq!(each(&page, "sha"), served.commits, "{path}");
        assert_eq!(each(&page, "summary"), ["Edit them", "Write them"]);
        assert_eq!(
            each(&page, "committed_at"),
            ["2026-04-05T12:00:00Z", "2026-03-02T04:30:00Z"]
        );
        let [edit, add] = &each(&page, "diff")[..] else {
            panic!("{page}");
        };
        assert!(edit.contains("\n+An added line.\n"), "{edit}");
        assert!(add.starts_with("@@ -0,0 +1,"), "{add}");
        assert!(add.lines().skip(1).all(|line| line.starts_with('+')));
        for revision in page["revisions"].as_array().unwrap() {
            assert_eq!(revision.get("problem"), None, "{path}: {revision}");
        }

        let html = served.html(&path).await;
        let shown = [
            "Edit them</h2>",
            "2026-04-05 12:00:00 UTC</time>",
            "+An added line.\n",
            "Write them</h2>",
            "2026-03-02 04:30:00 UTC</time>",
        ];
        let places: Vec<_> = shown.iter().map(|text| html.find(text)).collect();
        assert!(places.iter().all(Option::is_some), "{path}: {html}");
        assert!(places.is_sorted(), "{path}: {html}");
    }
}
