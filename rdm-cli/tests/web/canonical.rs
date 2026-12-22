//! Where documents are linked: at the page an extension contributes for
//! their kind, else at their generic one, from the generic pages and the
//! project pages alike.

use std::path::Path;

use axum::body::Body;
use axum::http::Request;
use rdm_host::http::{request_schema, response_schema};
use rdm_host::{Extension, ExtensionError, Host, Manifest, PageOf, RouteResponse, RouteSpec};
use rdm_server::host::ServerHost;
use rdm_server::router::build_router;
use rdm_server::state::AppState;
use serde_json::{Value, json};
use tempfile::TempDir;
use tower::ServiceExt;

/// A plan repo with project `demo`: roadmap `r` and its phase
/// `phase-1-one`, task `t`, plan `p` implementing it, and task `linker`,
/// which links all of them and a source location.
fn plan_repo() -> TempDir {
    let dir = TempDir::new().unwrap();
    let mut store = rdm_store_fs::FsStore::new(dir.path());
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "demo", "Demo").unwrap();
    rdm_kernel::store::Store::commit(&mut store).unwrap();
    let body = "[r](rdm:roadmap/r) [one](rdm:phase/r/phase-1-one) [t](rdm:task/t) \
                [p](rdm:plan/p) [src](rdm:src/src/lib.rs)\n";
    for (op, input) in [
        ("roadmap.create", json!({ "slug": "r", "title": "R" })),
        (
            "phase.create",
            json!({ "roadmap": "r", "slug": "one", "title": "One", "number": 1 }),
        ),
        ("task.create", json!({ "slug": "t", "title": "T" })),
        (
            "plan.create",
            json!({ "slug": "p", "title": "P", "implements": "task/t" }),
        ),
        (
            "task.create",
            json!({ "slug": "linker", "title": "Linker", "body": body }),
        ),
    ] {
        let mut input = input;
        input["project"] = json!("demo");
        crate::test_call(dir.path(), op, input);
    }
    dir
}

/// `host`'s answer to `GET path` as `accept` over the plan repo at `root`,
/// a 200.
async fn get(host: &ServerHost, root: &Path, path: &str, accept: &str) -> String {
    let state = AppState {
        host: host.clone(),
        plan_root: root.to_path_buf(),
        ..Default::default()
    };
    let request = Request::get(path)
        .header("host", "localhost")
        .header("accept", accept)
        .body(Body::empty())
        .unwrap();
    let response = build_router(state).oneshot(request).await.unwrap();
    let status = response.status();
    let body = axum::body::to_bytes(response.into_body(), usize::MAX).await;
    let body = String::from_utf8(body.unwrap().to_vec()).unwrap();
    assert_eq!(status, 200, "{path}: {body}");
    body
}

/// The hrefs under relation `rel` of a HAL resource, one link or many.
fn hrefs(hal: &Value, rel: &str) -> Vec<String> {
    let links = &hal["_links"][rel];
    let one = std::slice::from_ref(links);
    let links = links.as_array().map_or(one, Vec::as_slice);
    links
        .iter()
        .filter_map(|link| link["href"].as_str().map(str::to_string))
        .collect()
}

#[tokio::test]
async fn a_generic_page_links_the_pages_of_web_and_names_its_canonical_one() {
    let dir = plan_repo();
    let host = crate::test_host();
    let pages = [
        "/projects/demo/roadmaps/r",
        "/projects/demo/roadmaps/r/phases/phase-1-one",
        "/projects/demo/tasks/t",
        // `web` has no page for a plan.
        "/projects/demo/docs/plan/p",
        "/projects/demo/annotations?target=rdm%3Asrc/src/lib.rs",
    ];
    let path = "/projects/demo/docs/task/linker";
    let html = get(&host, dir.path(), path, "text/html").await;
    for page in pages {
        assert!(html.contains(&format!("href=\"{page}\"")), "{page}: {html}");
    }
    assert!(
        html.contains(r#"<a href="/projects/demo/tasks/linker" rel="canonical">"#),
        "{html}"
    );
    let hal = get(&host, dir.path(), path, "application/hal+json").await;
    let hal: Value = serde_json::from_str(&hal).unwrap();
    assert_eq!(hrefs(&hal, "rdm:link"), pages);
    assert_eq!(hrefs(&hal, "canonical"), ["/projects/demo/tasks/linker"]);
    // The resource itself and its collection stay where they were read.
    assert_eq!(hrefs(&hal, "self"), [path]);
    assert_eq!(hrefs(&hal, "collection"), ["/projects/demo/docs/task"]);

    // A backlink goes to the page of the document linking.
    let plan = "/projects/demo/docs/plan/p";
    let hal = get(&host, dir.path(), plan, "application/hal+json").await;
    let hal: Value = serde_json::from_str(&hal).unwrap();
    assert_eq!(hrefs(&hal, "rdm:backlink"), ["/projects/demo/tasks/linker"]);
    assert_eq!(hrefs(&hal, "canonical"), Vec::<String>::new());
    let html = get(&host, dir.path(), plan, "text/html").await;
    assert!(!html.contains("canonical"), "{html}");
}

/// An extension whose only page is the page of a plan.
struct Planner;

impl Extension for Planner {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        let mut manifest: Manifest = serde_json::from_value(json!({
            "name": "planner",
            "version": "1.0.0",
            "api": "^0.1.8",
            "operations": [{
                "name": "planner.plan",
                "summary": "The page of a plan",
                "input": request_schema(),
                "output": response_schema(),
                "mutates": false,
            }],
        }))
        .unwrap();
        manifest.routes = vec![
            RouteSpec::new(
                rdm_host::RouteMethod::Get,
                "/projects/{project}/plans/{plan}",
                "planner.plan",
            )
            .page(PageOf::Document("plan".to_string())),
        ];
        Ok(manifest)
    }

    fn call(&mut self, _: &str, input: Value, _: &mut dyn Host) -> Result<Value, ExtensionError> {
        let page = format!("<h1>Plan {}</h1>", input["params"]["plan"]);
        Ok(json!(
            RouteResponse::new(200).body("text/html; charset=utf-8", page)
        ))
    }
}

#[tokio::test]
async fn a_page_an_extension_contributes_is_linked_from_docs_and_from_web() {
    let dir = plan_repo();
    let host = crate::support::host_with(|| vec![Box::new(Planner) as Box<dyn Extension>]);
    let page = "/x/planner/projects/demo/plans/p";
    for from in [
        "/projects/demo/docs/task/linker",
        "/projects/demo/tasks/linker",
        // The page of the plan's own item lists it as a backlink.
        "/projects/demo/tasks/t",
    ] {
        let html = get(&host, dir.path(), from, "text/html").await;
        assert!(html.contains(&format!("href=\"{page}\"")), "{from}: {html}");
        assert!(!html.contains("/docs/plan/p"), "{from}: {html}");
    }
    let plan = "/projects/demo/docs/plan/p";
    let hal = get(&host, dir.path(), plan, "application/hal+json").await;
    let hal: Value = serde_json::from_str(&hal).unwrap();
    assert_eq!(hrefs(&hal, "canonical"), [page]);
    let shown = get(&host, dir.path(), page, "text/html").await;
    assert_eq!(shown, "<h1>Plan \"p\"</h1>");
}
