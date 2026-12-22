//! The generic document routes: every registered kind read at
//! `/projects/{project}/docs/{kind}/{id}` in JSON, HAL and HTML, a phase by
//! its two-segment id, `?at=` reading an earlier body, and the 404s —
//! against a real git-backed plan repo seeded through `/ops`.

use crate::support;

use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;

use rdm_kernel::session::SessionId;
use rdm_kernel::store::{Store, VersionedStore};
use rdm_server::state::AppState;
use rdm_store_git::GitStore;
use reqwest::Client;
use serde_json::{Value, json};
use tempfile::TempDir;

/// A served plan repo with project `demo`: roadmap `r`, its phase
/// `r/one`, task `t1` (whose body links `rdm:roadmap/r`), plan `p1`
/// implementing it, a run of `r` and a review of `t1`, all committed at
/// `seed`, then `t1`'s body updated (staged).
struct Seeded {
    _dir: TempDir,
    addr: SocketAddr,
    client: Client,
    seed: String,
    ids: Vec<(&'static str, String)>,
}

/// POSTs `input` to `/ops/{op}`, asserting 200, and returns its output.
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

async fn seeded() -> Seeded {
    let dir = TempDir::new().unwrap();
    let mut store = GitStore::init(dir.path()).unwrap();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "demo", "Demo Project").unwrap();
    Store::commit(&mut store).unwrap();
    store.commit_whole_tree("init").unwrap();

    let state = AppState {
        host: support::host(),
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
    let client = Client::new();

    let p = |extra: Value| {
        let mut input = json!({ "project": "demo" });
        for (key, value) in extra.as_object().unwrap() {
            input[key] = value.clone();
        }
        input
    };
    op(
        &client,
        addr,
        "roadmap.create",
        p(json!({ "slug": "r", "title": "Road", "body": "The road." })),
    )
    .await;
    op(
        &client,
        addr,
        "phase.create",
        p(json!({ "roadmap": "r", "slug": "one", "title": "One", "number": 1, "body": "Phase one." })),
    )
    .await;
    op(
        &client,
        addr,
        "task.create",
        p(json!({ "slug": "t1", "title": "Task One", "body": "Old body, see [the road](rdm:roadmap/r)." })),
    )
    .await;
    op(
        &client,
        addr,
        "plan.create",
        p(json!({ "slug": "p1", "title": "Plan One", "implements": "task/t1", "body": "The plan." })),
    )
    .await;
    let run = op(
        &client,
        addr,
        "run.record",
        p(json!({ "driver": "autopilot", "roadmap": "r" })),
    )
    .await;
    let review = op(
        &client,
        addr,
        "review.start",
        p(json!({ "on": "task/t1", "author": "tester", "body": "Looks fine." })),
    )
    .await;
    let store = GitStore::new(dir.path()).unwrap();
    let seed = store.commit_whole_tree("seed").unwrap();
    let seed = seed.sha.expect("the seed landed a commit");

    op(
        &client,
        addr,
        "task.update",
        p(json!({ "slug": "t1", "body": "New body, see [the road](rdm:roadmap/r)." })),
    )
    .await;

    let ids = vec![
        ("roadmap", "r".to_string()),
        ("phase", "r/one".to_string()),
        ("task", "t1".to_string()),
        ("plan", "p1".to_string()),
        ("run", run["id"].as_str().unwrap().to_string()),
        ("review", review["id"].as_str().unwrap().to_string()),
    ];
    Seeded {
        _dir: dir,
        addr,
        client,
        seed,
        ids,
    }
}

impl Seeded {
    /// GETs `path` accepting `accept`, asserting `status`.
    async fn get(&self, path: &str, accept: &str, status: u16) -> reqwest::Response {
        let resp = self
            .client
            .get(format!("http://{}{path}", self.addr))
            .header("accept", accept)
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), status, "{path} as {accept}");
        resp
    }

    async fn json(&self, path: &str, accept: &str) -> Value {
        self.get(path, accept, 200).await.json().await.unwrap()
    }

    async fn html(&self, path: &str) -> String {
        self.get(path, "text/html", 200).await.text().await.unwrap()
    }
}

/// The hrefs under relation `rel` of a HAL resource's `_links`, one link or
/// many.
fn hrefs(hal: &Value, rel: &str) -> Vec<String> {
    match &hal["_links"][rel] {
        Value::Array(links) => links
            .iter()
            .map(|l| l["href"].as_str().unwrap().to_string())
            .collect(),
        Value::Object(link) => vec![link["href"].as_str().unwrap().to_string()],
        _ => Vec::new(),
    }
}

#[tokio::test]
async fn every_registered_kind_reads_in_json_hal_and_html() {
    let s = seeded().await;
    let registered: Vec<&str> = support::host().kinds().kinds().map(|k| k.name()).collect();
    let mut covered: Vec<&str> = s.ids.iter().map(|(kind, _)| *kind).collect();
    covered.sort_unstable();
    let mut expected = registered.clone();
    expected.sort_unstable();
    assert_eq!(covered, expected, "the table covers every registered kind");

    for (kind, id) in &s.ids {
        let path = format!("/projects/demo/docs/{kind}/{id}");
        let doc = s.json(&path, "application/json").await;
        let got = op(
            &s.client,
            s.addr,
            "doc.get",
            json!({ "project": "demo", "kind": kind, "id": id }),
        )
        .await;
        assert_eq!(doc, got, "{path}: JSON is doc.get's output");

        let hal = s.json(&path, "application/hal+json").await;
        assert_eq!(hrefs(&hal, "self"), vec![path.clone()]);
        assert_eq!(hrefs(&hal, "project"), vec!["/projects/demo/docs"]);
        assert_eq!(
            hrefs(&hal, "collection"),
            vec![format!("/projects/demo/docs/{kind}")]
        );
        assert_eq!(hal["body"], doc["body"], "{path}");

        let html = s.html(&path).await;
        let first_key = doc["entries"][0]["key"].as_str().unwrap();
        assert!(
            html.contains(&format!("<th scope=\"row\">{first_key}</th>")),
            "{path}: a frontmatter row: {html}"
        );

        let list = s
            .json(&format!("/projects/demo/docs/{kind}"), "application/json")
            .await;
        assert!(
            list.as_array()
                .unwrap()
                .iter()
                .any(|d| d["id"] == id.as_str()),
            "{kind} list: {list}"
        );
        let list = s
            .json(
                &format!("/projects/demo/docs/{kind}"),
                "application/hal+json",
            )
            .await;
        assert!(
            list["_embedded"]["docs"]
                .as_array()
                .unwrap()
                .iter()
                .any(|d| d["_links"]["self"]["href"] == path.as_str()),
            "{kind} list: {list}"
        );
        s.html(&format!("/projects/demo/docs/{kind}")).await;
    }

    let task = s.html("/projects/demo/docs/task/t1").await;
    assert!(task.contains("<h1>Task One</h1>"), "{task}");
    assert!(task.contains("New body"), "{task}");
    let hal = s
        .json("/projects/demo/docs/task/t1", "application/hal+json")
        .await;
    assert!(
        hrefs(&hal, "rdm:link").contains(&"/projects/demo/docs/roadmap/r".to_string()),
        "{hal}"
    );
    let hal = s
        .json("/projects/demo/docs/roadmap/r", "application/hal+json")
        .await;
    assert!(
        hrefs(&hal, "rdm:backlink").contains(&"/projects/demo/docs/task/t1".to_string()),
        "{hal}"
    );
    let roadmap = s.html("/projects/demo/docs/roadmap/r").await;
    assert!(
        roadmap.contains(r#"<a href="/projects/demo/docs/task/t1">task/t1</a>"#),
        "the page lists its backlinks: {roadmap}"
    );

    let index = s.json("/projects/demo/docs", "application/json").await;
    assert_eq!(index["kinds"], json!(registered));
}

#[tokio::test]
async fn at_reads_an_earlier_body() {
    let s = seeded().await;
    let now = s
        .json("/projects/demo/docs/task/t1", "application/json")
        .await;
    assert!(
        now["body"].as_str().unwrap().starts_with("New body"),
        "{now}"
    );
    let then = s
        .json(
            &format!("/projects/demo/docs/task/t1?at={}", s.seed),
            "application/json",
        )
        .await;
    assert!(
        then["body"].as_str().unwrap().starts_with("Old body"),
        "{then}"
    );
}

#[tokio::test]
async fn unknown_kind_and_missing_document_are_not_found() {
    let s = seeded().await;
    for path in [
        "/projects/demo/docs/widget/x",
        "/projects/demo/docs/widget",
        "/projects/demo/docs/task/nope",
        "/projects/demo/docs/phase/r/nope",
    ] {
        for accept in ["application/json", "application/hal+json", "text/html"] {
            let resp = s.get(path, accept, 404).await;
            let content_type = resp.headers()["content-type"].to_str().unwrap().to_string();
            assert!(
                content_type.starts_with("application/problem+json"),
                "{path} as {accept}: {content_type}"
            );
        }
    }
}

#[tokio::test]
async fn the_generic_page_links_documents_to_their_docs_urls() {
    let s = seeded().await;
    let html = s.html("/projects/demo/docs/task/t1").await;
    assert!(
        html.contains(r#"href="/projects/demo/docs/roadmap/r""#),
        "{html}"
    );
}

#[tokio::test]
async fn the_generic_page_shows_decoded_frontmatter_values() {
    let s = seeded().await;
    let t1 = s
        .json("/projects/demo/docs/task/t1", "application/json")
        .await;
    let path = s._dir.path().join(t1["path"].as_str().unwrap());
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("title: Task One\n"), "{text}");
    for (slug, title) in [
        ("folded", "title: >-\n  Folded\n  title\n"),
        ("quoted", "title: \"a \\\"b\\\"\"\n"),
    ] {
        std::fs::write(
            path.with_file_name(format!("{slug}.md")),
            text.replace("title: Task One\n", title),
        )
        .unwrap();
    }

    let folded = s.html("/projects/demo/docs/task/folded").await;
    assert!(folded.contains("<h1>Folded title</h1>"), "{folded}");
    assert!(
        folded.contains("<th scope=\"row\">title</th><td>Folded title</td>"),
        "{folded}"
    );
    let quoted = s.html("/projects/demo/docs/task/quoted").await;
    assert!(quoted.contains("<h1>a &#34;b&#34;</h1>"), "{quoted}");
    let list = s.html("/projects/demo/docs/task").await;
    assert!(list.contains(">Folded title</a>"), "{list}");
}

#[tokio::test]
async fn the_generic_page_shows_a_non_scalar_entry_without_its_key() {
    let s = seeded().await;
    let t1 = s
        .json("/projects/demo/docs/task/t1", "application/json")
        .await;
    let path = s._dir.path().join(t1["path"].as_str().unwrap());
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(!text.contains("tags:"), "{text}");
    for (slug, tags) in [("flow", "tags: [ui]\n"), ("block", "tags:\n  - a\n  - b\n")] {
        std::fs::write(
            path.with_file_name(format!("{slug}.md")),
            text.replace("title: Task One\n", &format!("title: Task One\n{tags}")),
        )
        .unwrap();
    }

    let flow = s.html("/projects/demo/docs/task/flow").await;
    assert!(
        flow.contains("<th scope=\"row\">tags</th><td>[ui]</td>"),
        "{flow}"
    );
    let block = s.html("/projects/demo/docs/task/block").await;
    assert!(
        block.contains("<th scope=\"row\">tags</th><td>- a\n- b</td>"),
        "{block}"
    );
}
