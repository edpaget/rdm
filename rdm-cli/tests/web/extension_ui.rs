//! What extensions add to the project pages: their fragments in each slot,
//! the notice in the place of one that failed, and their own pages in the
//! navigation. The contributors here are built in; over the protocol they
//! are tested with `rdm serve`, in `cli_serve_ops.rs`.

use std::path::Path;
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::http::{Request, StatusCode};
use rdm_host::{ErrorClass, Extension, ExtensionError, Host, Manifest, RouteResponse};
use rdm_kernel::kind::KindRegistry;
use rdm_kernel::session::SessionId;
use rdm_kernel::store::VersionedStore;
use rdm_server::host::ServerHost;
use rdm_server::router::build_router;
use rdm_server::state::AppState;
use rdm_store_git::GitStore;
use serde_json::{Value, json};
use tempfile::TempDir;
use tower::ServiceExt;

/// Every slot.
const SLOTS: [&str; 5] = rdm_host::SLOTS;

/// What an extension answers when asked for a fragment.
type Fill = fn(&Value) -> Result<Value, ExtensionError>;

/// The verb of the operation that fills `slot`.
fn verb(slot: &str) -> String {
    slot.replace('.', "-")
}

/// An extension that fills `slots`, each with what its function answers, and
/// declares pages, `(path, title)`. It records what it is asked.
#[derive(Clone)]
pub(crate) struct Contributor {
    name: &'static str,
    slots: Vec<(&'static str, Fill)>,
    pages: Vec<(&'static str, &'static str)>,
    asked: Arc<Mutex<Vec<Value>>>,
}

impl Contributor {
    pub(crate) fn new(name: &'static str) -> Contributor {
        Contributor {
            name,
            slots: Vec::new(),
            pages: Vec::new(),
            asked: Arc::default(),
        }
    }

    fn fills(mut self, slot: &'static str, fill: Fill) -> Contributor {
        self.slots.push((slot, fill));
        self
    }

    pub(crate) fn page(mut self, path: &'static str, title: &'static str) -> Contributor {
        self.pages.push((path, title));
        self
    }

    /// What it was asked since the last time this was read, without the
    /// canonical pages every request holds.
    fn asked(&self) -> Vec<Value> {
        let mut asked = std::mem::take(&mut *self.asked.lock().unwrap());
        for request in &mut asked {
            request.as_object_mut().unwrap().remove("pages");
        }
        asked
    }
}

impl Extension for Contributor {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        let name = self.name;
        let op = |verb: &str| {
            json!({
                "name": format!("{name}.{verb}"),
                "summary": verb,
                "input": { "type": "object" },
                "output": {},
                "mutates": false,
            })
        };
        let slot = |(slot, _): &(&str, Fill)| json!({ "slot": slot, "op": format!("{name}.{}", verb(slot)) });
        let page = |(path, title): &(&str, &str)| json!({ "method": "GET", "path": path, "op": format!("{name}.page"), "title": title });
        let mut operations: Vec<Value> =
            self.slots.iter().map(|(slot, _)| op(&verb(slot))).collect();
        operations.push(op("page"));
        let manifest = json!({
            "name": name,
            "version": "1.0.0",
            "api": "^0.1.11",
            "operations": operations,
            "slots": self.slots.iter().map(slot).collect::<Vec<_>>(),
            "routes": self.pages.iter().map(page).collect::<Vec<_>>(),
        });
        Ok(serde_json::from_value(manifest).unwrap())
    }

    fn call(&mut self, op: &str, input: Value, _: &mut dyn Host) -> Result<Value, ExtensionError> {
        let asked = op.split_once('.').unwrap().1;
        if asked == "page" {
            let path = input["path"].as_str().unwrap();
            let html = format!("<h1>Boards</h1><p>at {path}</p>");
            return Ok(json!(RouteResponse::new(200).body("text/html", html)));
        }
        let (_, fill) = self
            .slots
            .iter()
            .find(|(slot, _)| verb(slot) == asked)
            .unwrap();
        self.asked.lock().unwrap().push(input.clone());
        fill(&input)
    }
}

/// A fragment that says which slot it is in.
fn here(request: &Value) -> Result<Value, ExtensionError> {
    let slot = request["slot"].as_str().unwrap();
    Ok(json!({ "html": format!("<p>in {slot}</p>") }))
}

/// The same for each hit of a search.
fn here_too(request: &Value) -> Result<Value, ExtensionError> {
    let docs = request["docs"].as_array().unwrap();
    let docs: serde_json::Map<String, Value> = docs
        .iter()
        .map(|doc| doc.as_str().unwrap())
        .map(|doc| (doc.to_string(), json!(format!("<p>hit {doc}</p>"))))
        .collect();
    Ok(json!({ "docs": docs }))
}

fn fails(_: &Value) -> Result<Value, ExtensionError> {
    Err(ExtensionError::new(
        "broken.failed",
        "cannot read /home/ed/secret",
        ErrorClass::Internal,
    ))
}

/// The server's host with `contributors` beside the built-ins.
pub(crate) fn host_of(contributors: &[&Contributor]) -> ServerHost {
    let contributors: Vec<Contributor> = contributors.iter().map(|it| (*it).clone()).collect();
    crate::support::host_with(move || {
        contributors
            .iter()
            .map(|it| Box::new(it.clone()) as Box<dyn Extension>)
            .collect()
    })
}

/// A plan repo with project `demo`: roadmap `r`, its phase `one` and
/// task `t`, all of whose titles hold `Widget`.
fn plan_repo() -> TempDir {
    let dir = TempDir::new().unwrap();
    let mut store = rdm_store_fs::FsStore::new(dir.path());
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "demo", "Demo").unwrap();
    rdm_kernel::store::Store::commit(&mut store).unwrap();
    for (op, input) in [
        (
            "roadmap.create",
            json!({ "project": "demo", "slug": "r", "title": "Widget roadmap" }),
        ),
        (
            "phase.create",
            json!({
                "project": "demo", "roadmap": "r", "slug": "one", "title": "Widget phase",
                "number": 1,
            }),
        ),
        (
            "task.create",
            json!({ "project": "demo", "slug": "t", "title": "Widget task" }),
        ),
    ] {
        crate::test_call(dir.path(), op, input);
    }
    dir
}

/// The server's state with `host`, over the plan repo at `root`.
fn state(host: &ServerHost, root: &Path) -> AppState {
    AppState {
        host: host.clone(),
        plan_root: root.to_path_buf(),
        ..Default::default()
    }
}

/// `host`'s answer to `GET path` as `accept`, over the plan repo at `root`.
async fn get_as(host: &ServerHost, root: &Path, path: &str, accept: &str) -> (StatusCode, String) {
    get_from(state(host, root), path, accept).await
}

/// The answer to `GET path` as `accept` of the server with `state`.
async fn get_from(state: AppState, path: &str, accept: &str) -> (StatusCode, String) {
    let request = Request::get(path)
        .header("host", "localhost")
        .header("accept", accept)
        .body(Body::empty())
        .unwrap();
    let response = build_router(state).oneshot(request).await.unwrap();
    let status = response.status();
    let body = axum::body::to_bytes(response.into_body(), usize::MAX).await;
    let body = String::from_utf8(body.unwrap().to_vec()).unwrap();
    (status, body)
}

/// The page at `path`, a 200.
async fn page(host: &ServerHost, root: &Path, path: &str) -> String {
    let (status, body) = get_as(host, root, path, "text/html").await;
    assert_eq!(status, 200, "{path}: {body}");
    body
}

/// Where `what` stands in `page`, once.
fn at(page: &str, what: &str) -> usize {
    assert_eq!(page.matches(what).count(), 1, "`{what}` in {page}");
    page.find(what).unwrap()
}

const TASK: &str = "/projects/demo/tasks/t";
const PHASE: &str = "/projects/demo/roadmaps/r/phases/one";
const ROADMAP: &str = "/projects/demo/roadmaps/r";
const SEARCH: &str = "/projects/demo/search?q=widget";

/// Every page of the project pages.
const PAGES: [&str; 9] = [
    "/",
    "/projects",
    "/projects/demo/roadmaps",
    ROADMAP,
    PHASE,
    "/projects/demo/tasks",
    TASK,
    SEARCH,
    "/projects/demo/annotations?target=src/lib.rs",
];

#[tokio::test]
async fn each_slot_is_filled_in_its_place_with_what_the_page_shows() {
    let plan = plan_repo();
    let acme = Contributor::new("acme")
        .fills("task.aside", here)
        .fills("phase.aside", here)
        .fills("roadmap.header", here)
        .fills("nav", here)
        .fills("search.result", here_too);
    assert_eq!(acme.slots.len(), SLOTS.len());
    let host = host_of(&[&acme]);
    let nav = json!({ "slot": "nav", "project": "demo", "mount": "/x/acme" });
    for (path, slot, doc) in [
        (TASK, "task.aside", "task/t"),
        (PHASE, "phase.aside", "phase/r/one"),
        (ROADMAP, "roadmap.header", "roadmap/r"),
    ] {
        let html = page(&host, plan.path(), path).await;
        // The page's own slot is asked first.
        let own = json!({ "slot": slot, "project": "demo", "doc": doc, "mount": "/x/acme" });
        assert_eq!(acme.asked(), [own, nav.clone()], "{path}");
        let own = at(&html, &format!("<p>in {slot}</p>"));
        let (facts, body) = (at(&html, "</dl>"), at(&html, "Edit body"));
        if slot == "roadmap.header" {
            assert!(facts < own && own < body, "{html}");
        } else {
            assert!(body < own && own < at(&html, "</main>"), "{html}");
        }
        assert!(at(&html, "<p>in nav</p>") < at(&html, "<main"), "{html}");
    }

    let html = page(&host, plan.path(), SEARCH).await;
    let asked = acme.asked();
    assert_eq!(asked.len(), 2, "once for all the hits, then `nav`");
    let mut hits: Vec<&str> = asked[0]["docs"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    hits.sort_unstable();
    assert_eq!(hits, ["phase/r/one", "roadmap/r", "task/t"]);
    for (doc, title) in [
        ("phase/r/one", "Widget phase"),
        ("roadmap/r", "Widget roadmap"),
        ("task/t", "Widget task"),
    ] {
        // In the row of its document.
        let row = &html[at(&html, &format!(">{title}</a>"))..];
        let row = &row[..row.find("</tr>").unwrap()];
        assert!(row.contains(&format!("<p>hit {doc}</p>")), "{row}");
    }

    page(&host, plan.path(), "/").await;
    assert_eq!(
        acme.asked(),
        [json!({ "slot": "nav", "mount": "/x/acme" })],
        "a page of no project"
    );
}

#[tokio::test]
async fn a_page_of_a_revision_asks_for_its_own_slot_at_that_revision() {
    let plan = plan_repo();
    let store = GitStore::init(plan.path()).unwrap();
    store.commit_whole_tree("seed").unwrap();
    let sha = store.head_sha().unwrap();
    let acme = Contributor::new("acme")
        .fills("task.aside", here)
        .fills("phase.aside", here)
        .fills("roadmap.header", here)
        .fills("nav", here);
    // A store with history, whatever the features of this build.
    let state = state(&host_of(&[&acme]), plan.path()).with_store_factory(Arc::new(
        |root: &Path, _: Option<&SessionId>, _: &'static KindRegistry| {
            Box::new(GitStore::new(root).unwrap()) as Box<dyn VersionedStore + Send + Sync>
        },
    ));
    for (path, slot) in [
        (TASK, "task.aside"),
        (PHASE, "phase.aside"),
        (ROADMAP, "roadmap.header"),
    ] {
        let path = format!("{path}?at={sha}");
        let (status, body) = get_from(state.clone(), &path, "text/html").await;
        assert_eq!(status, 200, "{path}: {body}");
        let asked: Vec<(Value, Value)> = acme
            .asked()
            .iter()
            .map(|it| (it["slot"].clone(), it["at"].clone()))
            .collect();
        let expected = [(json!(slot), json!(sha)), (json!("nav"), Value::Null)];
        assert_eq!(asked, expected, "{path}");
    }
}

#[tokio::test]
async fn fragments_name_their_extension_and_keep_the_order_given() {
    let plan = plan_repo();
    let zeta = Contributor::new("zeta").fills("task.aside", here);
    let alpha = Contributor::new("alpha").fills("task.aside", here);
    let html = page(&host_of(&[&zeta, &alpha]), plan.path(), TASK).await;
    let wrapper = |name: &str| {
        format!(
            "<section class=\"ext-fragment\" data-ext=\"{name}\" aria-label=\"From extension \
             {name}\">"
        )
    };
    let (first, second) = (at(&html, &wrapper("zeta")), at(&html, &wrapper("alpha")));
    assert!(first < second, "{html}");
    let shown = &html[first..second];
    assert!(shown.contains("<p class=\"ext-name\">zeta</p>"), "{shown}");
    assert!(shown.contains("<p>in task.aside</p>"), "{shown}");
}

#[tokio::test]
async fn a_search_without_hits_and_data_answers_ask_nobody() {
    let plan = plan_repo();
    let acme = Contributor::new("acme")
        .fills("task.aside", here)
        .fills("nav", here)
        .fills("search.result", here_too);
    let host = host_of(&[&acme]);
    page(&host, plan.path(), "/projects/demo/search?q=zzzzzz").await;
    let asked: Vec<Value> = acme.asked().iter().map(|it| it["slot"].clone()).collect();
    assert_eq!(asked, ["nav"]);

    for accept in ["application/hal+json", "application/json"] {
        for path in [TASK, SEARCH, "/"] {
            let (status, body) = get_as(&host, plan.path(), path, accept).await;
            assert_eq!(status, 200, "{path}: {body}");
            assert!(!body.contains("<p>"), "{path}: {body}");
        }
    }
    assert_eq!(acme.asked(), [] as [Value; 0]);
}

#[tokio::test]
async fn an_extension_that_fails_leaves_a_notice_and_the_page() {
    let plan = plan_repo();
    let broken = Contributor::new("broken")
        .fills("task.aside", fails)
        .fills("nav", fails)
        .fills("search.result", fails);
    let fine = Contributor::new("fine").fills("task.aside", here);
    let host = host_of(&[&broken, &fine]);
    let notice = "<p class=\"ext-notice\" role=\"status\">broken answered with an error.</p>";

    let html = page(&host, plan.path(), TASK).await;
    assert!(html.contains("<h1>Widget task</h1>"), "{html}");
    assert_eq!(html.matches(notice).count(), 2, "aside and nav: {html}");
    assert!(html.contains("<p>in task.aside</p>"), "{html}");
    assert!(!html.contains("secret"), "the message is not shown: {html}");

    // Three hits, but one notice, above them.
    let html = page(&host, plan.path(), SEARCH).await;
    assert_eq!(html.matches(notice).count(), 2, "search and nav: {html}");
    let (own, hits) = (html.rfind(notice).unwrap(), at(&html, "<table>"));
    assert!(at(&html, "<h1>") < own && own < hits, "{html}");
}

#[tokio::test]
async fn titled_pages_are_in_the_navigation_of_the_pages_that_can_link_them() {
    let plan = plan_repo();
    let acme = Contributor::new("acme")
        .page("/board", "All <b>boards</b>")
        .page("/projects/{project}/board", "Board");
    let host = host_of(&[&acme]);
    let all =
        "<li><a href=\"/x/acme/board\" title=\"acme\">All &#60;b&#62;boards&#60;/b&#62;</a></li>";
    let own = "<li><a href=\"/x/acme/projects/demo/board\" title=\"acme\">Board</a></li>";
    for path in PAGES {
        let html = page(&host, plan.path(), path).await;
        assert!(
            at(&html, "class=\"ext-nav\"") < at(&html, "<main"),
            "{html}"
        );
        at(&html, all);
        let of_a_project = path.starts_with("/projects/demo");
        assert_eq!(html.contains(own), of_a_project, "{path}: {html}");
    }
}

#[tokio::test]
async fn an_extension_s_page_is_in_the_project_pages_layout() {
    let plan = plan_repo();
    let acme = Contributor::new("acme")
        .page("/board", "All <b>boards</b>")
        .page("/projects/{project}/board", "Board")
        .fills("nav", here);
    let host = host_of(&[&acme]);
    for (path, title, here, other) in [
        (
            "/x/acme/board",
            "All &#60;b&#62;boards&#60;/b&#62;",
            "/x/acme/board",
            None,
        ),
        (
            "/x/acme/projects/demo/board",
            "Board - demo",
            "/x/acme/projects/demo/board",
            Some("/x/acme/board"),
        ),
    ] {
        let html = page(&host, plan.path(), path).await;
        at(&html, &format!("<title>{title} - rdm</title>"));
        at(&html, "href=\"/static/styles.css\"");
        let content = at(&html, &format!("<h1>Boards</h1><p>at {path}</p>"));
        let nav = at(&html, "class=\"ext-nav\"");
        assert!(nav < at(&html, "<main") && at(&html, "<main") < content);
        // Its own link is the current one, and its own fragment is there.
        at(
            &html,
            &format!("<a href=\"{here}\" title=\"acme\" aria-current=\"page\">"),
        );
        if let Some(other) = other {
            at(&html, &format!("<a href=\"{other}\" title=\"acme\">"));
        }
        at(&html, "<p>in nav</p>");
    }
    let asked: Vec<Value> = acme
        .asked()
        .iter()
        .map(|it| it["project"].clone())
        .collect();
    assert_eq!(asked, [Value::Null, json!("demo")]);
}

#[tokio::test]
async fn pages_without_a_contributor_hold_no_slot_markup() {
    let plan = plan_repo();
    // One that is there but has nothing to show changes nothing either.
    let quiet = Contributor::new("quiet")
        .fills("task.aside", |_| Ok(json!({})))
        .fills("search.result", |_| Ok(json!({})))
        .fills("nav", |_| Ok(json!({ "html": "" })));
    for host in [crate::test_host(), host_of(&[&quiet])] {
        for path in PAGES {
            let html = page(&host, plan.path(), path).await;
            for markup in ["ext-nav", "ext-fragment", "ext-notice", "data-ext"] {
                assert!(!html.contains(markup), "{path} has {markup}: {html}");
            }
        }
    }
}
