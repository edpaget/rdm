//! The history of every kind `rdm serve` registers, at `?view=history` of its
//! generic page: the commits that changed a document, each with its diff,
//! over a git plan repo; and the pages that link to it. What an entry holds
//! is tested in `rdm-host/tests/doc_history.rs`, and the page over any kind
//! in `rdm-server/tests/doc_history.rs`.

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
const HAL: &str = "application/hal+json";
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

/// The links of `html` whose text starts with `text`, unescaped.
fn links(html: &str, text: &str) -> Vec<String> {
    html.split("<a href=\"")
        .skip(1)
        .filter_map(|link| {
            let (href, rest) = link.split_once('"').unwrap();
            let (_, shown) = rest.split_once('>').unwrap();
            shown.starts_with(text).then(|| href.replace("&#38;", "&"))
        })
        .collect()
}

/// The pages of the roadmap, the phase, the task and the plan, with what each
/// is.
const PAGES: [(&str, &str, &str, &str); 4] = [
    ("/projects/demo/roadmaps/r", "roadmap", "r", "Road"),
    (
        "/projects/demo/roadmaps/r/phases/one",
        "phase",
        "r/one",
        "One",
    ),
    ("/projects/demo/tasks/t1", "task", "t1", "Task"),
    ("/projects/demo/docs/plan/p1", "plan", "p1", "Plan"),
];

#[tokio::test]
async fn the_pages_link_to_their_history_and_its_entries_to_each_revision() {
    let served = Served::start().await;
    for (page, kind, id, title) in PAGES {
        let html = served.html(page).await;
        let link = if kind == "plan" {
            links(&html, "History")
        } else {
            links(&html, "Revisions and diffs")
        };
        assert_eq!(link, [history(kind, id)], "{page}");
        let hal = served.json(page, HAL).await;
        assert_eq!(hal["_links"]["rdm:history"]["href"], link[0], "{page}");

        let entries = links(&served.html(&link[0]).await, "<code>");
        let at = |sha: &String| format!("/projects/demo/docs/{kind}/{id}?at={sha}");
        assert_eq!(entries, served.commits.each_ref().map(at));
        for (entry, title, edited) in [
            (&entries[0], format!("New {title}"), true),
            (&entries[1], title.to_string(), false),
        ] {
            let html = served.html(entry).await;
            let row = format!("<th scope=\"row\">title</th><td>{title}</td>");
            assert!(html.contains(&row), "{entry}: {html}");
            assert_eq!(html.contains("An added line."), edited, "{entry}");
        }
    }

    // A phase asked for by its number is the document of its stem.
    let html = served.html("/projects/demo/roadmaps/r/phases/1").await;
    assert_eq!(
        links(&html, "Revisions and diffs"),
        [history("phase", "r/one")]
    );
}

#[tokio::test]
async fn an_archived_roadmap_and_a_deleted_task_keep_their_history() {
    let served = Served::start().await;
    let root = served.dir.path();
    let docs = [("roadmap", "r"), ("phase", "r/one")];
    let stored = |(kind, id)| {
        let input = json!({ "project": "demo", "kind": kind, "id": id });
        let doc = support::call(root, "doc.get", input);
        doc["path"].as_str().unwrap().to_string()
    };
    let before = docs.map(stored);
    let archive = json!({ "project": "demo", "slug": "r", "force": true });
    support::call(root, "roadmap.archive", archive);
    let after = docs.map(stored);
    std::fs::remove_file(served.file("task", "t1")).unwrap();
    let last = served.commit("Put away", "2026-05-01T12:00:00Z");
    let [second, first] = served.commits.clone();
    let shas = [last, second, first];

    for ((kind, id), (from, to)) in docs.into_iter().zip(before.iter().zip(&after)) {
        let path = history(kind, id);
        let page = served.json(&path, JSON).await;
        assert_eq!(each(&page, "sha"), shas, "{path}");
        assert_eq!(page["revisions"][0]["moved_from"], *from);
        assert_eq!(page["revisions"][0]["path"], *to);
        assert_eq!(page["revisions"][0]["diff"], "");
        let html = served.html(&path).await;
        // The newest entry says where it moved from, then where to, and that
        // its text is the same; the older ones say neither.
        let shown: Vec<&str> = html.split("<section").skip(1).collect();
        assert_eq!(shown.len(), 3, "{html}");
        let place = |path: &str| shown[0].find(&format!("<code>{path}</code>"));
        let (old, new) = (place(from), place(to));
        assert!(old.is_some() && old < new, "{old:?} {new:?} {}", shown[0]);
        assert!(
            shown[0].contains("Its text did not change."),
            "{}",
            shown[0]
        );
        for entry in &shown[1..] {
            assert!(!entry.contains(from.as_str()), "{entry}");
            assert!(!entry.contains("Its text did not change."), "{entry}");
        }
        let entries = links(&html, "<code>");
        assert_eq!(entries.len(), 3, "{html}");
        for entry in &entries[..2] {
            assert!(served.html(entry).await.contains("An added line."));
        }
        assert!(!served.html(&entries[2]).await.contains("An added line."));
    }

    let path = history("task", "t1");
    let page = served.json(&path, JSON).await;
    assert_eq!(each(&page, "sha"), shas);
    assert_eq!(page["revisions"][0]["path"], Value::Null);
    let entries = links(&served.html(&path).await, "<code>");
    assert_eq!(entries.len(), 2);
    for entry in &entries {
        served.html(entry).await;
    }
}

#[tokio::test]
async fn a_revision_that_is_no_task_is_listed_with_its_diff() {
    let served = Served::start().await;
    let file = served.file("task", "t1");
    let good = std::fs::read_to_string(&file).unwrap();
    // A status rdm does not know, then YAML that does not read.
    let status = good.replace("status: open", "status: parked");
    assert_ne!(status, good);
    std::fs::write(&file, status).unwrap();
    let parked = served.commit("Park it", "2026-05-01T12:00:00Z");
    std::fs::write(&file, good.replace("status: open", "status: [open")).unwrap();
    served.commit("Spoil it", "2026-05-02T12:00:00Z");
    std::fs::write(&file, &good).unwrap();
    let mended = served.commit("Mend it", "2026-05-03T12:00:00Z");

    let path = history("task", "t1");
    let page = served.json(&path, JSON).await;
    assert_eq!(
        each(&page, "summary"),
        ["Mend it", "Spoil it", "Park it", "Edit them", "Write them"]
    );
    let diffs = each(&page, "diff");
    for (diff, lines) in diffs.iter().zip([
        "-status: [open\n+status: open\n",
        "-status: parked\n+status: [open\n",
        "-status: open\n+status: parked\n",
    ]) {
        assert!(diff.contains(lines), "{diff}");
    }
    let html = served.html(&path).await;
    assert!(html.contains("cannot be read as this commit left it"));
    let entries = links(&html, "<code>");
    let at = |sha: &String| format!("/projects/demo/docs/task/t1?at={sha}");
    let [second, first] = &served.commits;
    assert_eq!(entries, [&mended, &parked, second, first].map(at));
    let html = served.html(&entries[1]).await;
    assert!(html.contains("<td>parked</td>"), "{html}");
}
