//! The `web` extension on a host of its own: what its manifest declares,
//! and how a page is made when the extensions it reads through are there,
//! stood in for by a stub, or missing. The pages over the real extensions
//! are tested where they are put together, in `rdm-cli/tests/web/`.

use rdm_core::config::QuickFilter;
use rdm_ext_web::WebExtension;
use rdm_host::{
    CallContext, Error, ErrorClass, Extension, ExtensionError, ExtensionHost, Host, HttpMounts,
    Manifest, Ports, Resolved, RouteRequest, RouteResponse,
};
use rdm_kernel::store::{MemoryStore, RelPath, Store};
use serde_json::{Value, json};

/// Stands in for the tasks extension: one task, and an operation with none
/// of the optional ones beside it.
struct Tasks;

const TASK: &str = r#"{
    "slug": "fix", "title": "Fix it", "status": "open", "priority": "low",
    "created": "2026-01-01", "tags": ["bug"], "body": "See [it](rdm:task/fix)."
}"#;

impl Extension for Tasks {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        let operation = |name: &str, mutates: bool| {
            json!({
                "name": name,
                "summary": name,
                "input": { "type": "object" },
                "output": {},
                "mutates": mutates,
            })
        };
        Ok(serde_json::from_value(json!({
            "name": "tasks",
            "version": "1.0.0",
            "api": "^0.1",
            "operations": [
                operation("task.list", false),
                operation("task.show", false),
                operation("task.create", true),
            ],
        }))
        .unwrap())
    }

    fn call(&mut self, op: &str, input: Value, _: &mut dyn Host) -> Result<Value, ExtensionError> {
        let task: Value = serde_json::from_str(TASK).unwrap();
        match (op, input["slug"].as_str()) {
            ("task.list", _) => Ok(json!([task])),
            (_, Some("fix")) => Ok(task),
            _ => Err(ExtensionError::new(
                "tasks.not-found",
                "no such task",
                ErrorClass::NotFound,
            )),
        }
    }
}

/// A host with `web` mounted at `/`, beside the stub when `tasks`.
fn host(web: WebExtension, tasks: bool) -> ExtensionHost<'static> {
    let mounts = HttpMounts::new("/x", "/projects/{project}/docs/{kind}/{id}").mount("web", "/");
    let mut builder = ExtensionHost::builder(rdm_core::vocabulary::base_registry()).http(mounts);
    if tasks {
        builder = builder.extension(Box::new(Tasks));
    }
    let host = builder.extension(Box::new(web)).build();
    assert_eq!(host.refusals(), &[]);
    host
}

/// A plan repo whose `rdm.toml` configures one quick filter.
fn plan_repo() -> MemoryStore {
    let mut store = MemoryStore::new();
    let config = "[server]\nquick_filters = [{ label = \"Bugs\", tag = \"bug\" }]\n";
    Store::write(
        &mut store,
        &RelPath::new("rdm.toml").unwrap(),
        config.to_string(),
    )
    .unwrap();
    Store::commit(&mut store).unwrap();
    store
}

/// The answer to `method path` in `media_type`, with the JSON body `body`.
fn serve(
    host: &mut ExtensionHost<'static>,
    (method, path): (&str, &str),
    media_type: &str,
    body: Option<Value>,
) -> Result<RouteResponse, Error> {
    serve_in(
        host,
        (method, path),
        media_type,
        body,
        CallContext::new(None),
    )
}

/// [`serve`]'s answer to a call in `context`.
fn serve_in(
    host: &mut ExtensionHost<'static>,
    (method, path): (&str, &str),
    media_type: &str,
    body: Option<Value>,
    context: CallContext,
) -> Result<RouteResponse, Error> {
    let (route, params) = match host.resolve(method, path) {
        Resolved::Route { route, params, .. } => (route.clone(), params),
        other => panic!("{method} {path} is no route: {other:?}"),
    };
    let request = RouteRequest {
        method: method.to_string(),
        path: path.to_string(),
        mount: String::new(),
        params,
        query: Vec::new(),
        media_type: media_type.to_string(),
        cookies: Default::default(),
        body: body.map(|body| {
            rdm_host::HttpBody::from_bytes(Some("application/json"), body.to_string().as_bytes())
        }),
        pages: host.pages().clone(),
    };
    let mut store = plan_repo();
    host.serve_route(Ports::new(&mut store, &context), &route, &request)
        .map(|outcome| outcome.response)
}

/// The text of `response`'s body.
fn text(response: &RouteResponse) -> String {
    response.body.clone().unwrap().text.unwrap()
}

/// Every route and asset registers and resolves, and no route is without
/// its operation, on a host that has no other extension.
#[test]
fn the_manifest_registers_and_every_route_has_its_operation() {
    let manifest = WebExtension::new().manifest().unwrap();
    assert_eq!((manifest.routes.len(), manifest.assets.len()), (34, 7));
    // One for each route, and the layout.
    assert_eq!(manifest.operations.len(), 35);
    let host = host(WebExtension::new(), false);
    for declared in &manifest.routes {
        let path = declared.path.as_str().replace(['{', '}'], "");
        let Resolved::Route {
            extension, route, ..
        } = host.resolve(declared.method.as_str(), &path)
        else {
            panic!("{declared} does not resolve");
        };
        assert_eq!((extension, route), ("web", declared));
        assert!(host.operation(&declared.op).is_some(), "{declared}");
    }
    for asset in &manifest.assets {
        let resolved = host.resolve("GET", asset.path.as_str());
        assert!(
            matches!(resolved, Resolved::Asset(served) if served == asset),
            "{}",
            asset.path
        );
    }
}

/// A task page needs the tasks extension only: its reviews, its links and
/// the documents linking to it are left out with the extensions that
/// answer them.
#[test]
fn a_page_leaves_out_what_an_extension_the_host_lacks_would_add() {
    let mut host = host(WebExtension::new(), true);
    let task = ("GET", "/projects/demo/tasks/fix");
    let page = serve(&mut host, task, "text/html", None).unwrap();
    assert_eq!(page.status, 200);
    let html = text(&page);
    assert!(html.contains("Fix it"), "{html}");
    assert!(!html.contains("Referenced by"), "{html}");

    let missing = serve(
        &mut host,
        ("GET", "/projects/demo/tasks/none"),
        "text/html",
        None,
    );
    let missing = ExtensionError::from(missing.unwrap_err());
    assert_eq!(missing.class, ErrorClass::NotFound);
    assert_eq!(missing.message, "no such task");
}

/// A page whose own extension is missing is not found.
#[test]
fn a_page_without_its_extension_is_not_found() {
    let mut host = host(WebExtension::new(), false);
    for path in ["/projects/demo/tasks", "/projects/demo/roadmaps", "/"] {
        let missing = serve(&mut host, ("GET", path), "text/html", None).unwrap_err();
        assert_eq!(
            ExtensionError::from(missing).class,
            ErrorClass::NotFound,
            "{path}"
        );
    }
}

/// `application/json` is the HAL resource without its links.
#[test]
fn json_is_the_hal_resource_without_its_links() {
    let mut host = host(WebExtension::new(), true);
    let list = ("GET", "/projects/demo/tasks");
    let mut read = |media_type: &str| -> Value {
        let answer = serve(&mut host, list, media_type, None).unwrap();
        let body = answer.body.clone().unwrap();
        assert_eq!(body.media_type.as_deref(), Some(media_type));
        serde_json::from_str(&text(&answer)).unwrap()
    };
    let hal = read("application/hal+json");
    assert_eq!(hal["_links"]["self"]["href"], "/projects/demo/tasks");
    let task = &hal["_embedded"]["tasks"][0];
    assert_eq!(task["_links"]["self"]["href"], "/projects/demo/tasks/fix");
    let task: Value = serde_json::from_str(TASK).unwrap();
    assert_eq!(
        read("application/json"),
        json!({ "_embedded": { "tasks": [task] } })
    );
}

/// A created resource is answered with its place, or redirected to; a body
/// that cannot be read is refused by the page.
#[test]
fn a_create_answers_with_the_new_resource_or_redirects_to_it() {
    let mut host = host(WebExtension::new(), true);
    let create = ("POST", "/projects/demo/tasks");
    let body = json!({ "slug": "fix", "title": "Fix it" });
    let mut post = |media_type: &str, body: Value| {
        let answer = serve(&mut host, create, media_type, Some(body)).unwrap();
        (answer.status, answer.headers.get("location").cloned())
    };
    let location = Some("/projects/demo/tasks/fix".to_string());
    assert_eq!(
        post("application/json", body.clone()),
        (201, location.clone())
    );
    assert_eq!(post("text/html", body), (303, location));
    assert_eq!(post("text/html", json!({ "slug": "fix" })), (422, None));
}

/// The chips of a list page: the plan repo's own, unless the server was
/// started with others.
#[test]
fn quick_filters_are_the_plan_repo_s_unless_they_are_given() {
    let given = WebExtension::new().with_quick_filters(vec![QuickFilter {
        label: "Interface".to_string(),
        tag: "ui".to_string(),
    }]);
    for (web, shown, hidden) in [
        (WebExtension::new(), "?tag=bug", "?tag=ui"),
        (given, "?tag=ui", "?tag=bug"),
    ] {
        let mut host = host(web, true);
        let list = ("GET", "/projects/demo/tasks");
        let html = text(&serve(&mut host, list, "text/html", None).unwrap());
        assert!(html.contains(shown), "{shown}: {html}");
        assert!(!html.contains(hidden), "{hidden}: {html}");
    }
}

/// The task page of a call that was told `uncommitted` is not committed, or
/// nothing, and that its request may use the level `access`, or nothing.
fn told(uncommitted: Option<Value>, access: Option<&str>) -> String {
    task_page([
        ("adapter.uncommitted", uncommitted),
        ("adapter.access", access.map(Value::from)),
    ])
}

/// The task page of a call with these context entries.
fn task_page(entries: [(&str, Option<Value>); 2]) -> String {
    let mut context = CallContext::new(None);
    for (name, entry) in entries {
        if let Some(entry) = entry {
            context = context.with_entry(name, entry).unwrap();
        }
    }
    let mut host = host(WebExtension::new(), true);
    let task = ("GET", "/projects/demo/tasks/fix");
    text(&serve_in(&mut host, task, "text/html", None, context).unwrap())
}

/// What the page says of the uncommitted files it is told about, and that it
/// has the controls only with them.
#[test]
fn a_page_shows_the_uncommitted_files_it_is_told_of() {
    let html = told(
        Some(json!({ "files": [
        { "path": "a.md", "change": "added" },
        { "path": "b/<i>\"it's\"</i>.md", "change": "deleted" },
    ] })),
        Some("commit"),
    );
    assert!(html.contains("2 uncommitted file(s)"), "{html}");
    assert!(html.contains("<code>a.md</code>"), "{html}");
    let escaped = "<code>b/&#60;i&#62;&#34;it&#39;s&#34;&#60;/i&#62;.md</code>";
    assert!(html.contains(escaped), "{html}");
    assert!(!html.contains("<i>"), "{html}");
    assert!(html.contains("Commit changes"), "{html}");
    assert!(html.contains("Discard changes"), "{html}");

    let html = told(Some(json!("unreadable")), Some("commit"));
    assert!(html.contains("could not be read"), "{html}");
    for control in ["Commit changes", "Discard changes"] {
        assert!(!html.contains(control), "{control}: {html}");
    }

    let without = told(None, Some("commit"));
    assert!(!without.contains("Uncommitted changes"), "{without}");
    for nothing in [json!({ "files": [] }), json!({ "files": "a.md" }), json!(3)] {
        let html = told(Some(nothing.clone()), Some("commit"));
        assert_eq!(html, without, "{nothing}");
    }
}

/// Only a request that may commit gets the controls and what goes with them,
/// the marker the script looks for included; everybody gets the list.
#[test]
fn a_page_has_the_controls_only_for_a_request_that_may_commit() {
    let files = json!({ "files": [{ "path": "a.md", "change": "added" }] });
    for (access, offered) in [
        (Some("sync"), true),
        (Some("commit"), true),
        (Some("write"), false),
        (Some("read"), false),
        (Some("everything"), false),
        (None, false),
    ] {
        let html = told(Some(files.clone()), access);
        assert!(html.contains("1 uncommitted file(s)"), "{access:?}: {html}");
        assert!(html.contains("<code>a.md</code>"), "{access:?}: {html}");
        for markup in [
            "data-rdm-uncommitted",
            "Commit changes",
            "Discard changes",
            "It cannot be undone",
            "<noscript>",
        ] {
            assert_eq!(html.contains(markup), offered, "{markup} at {access:?}");
        }
    }
}

/// Each thing the server can say of the default remote, and that a page has
/// the controls only where they can do something and the request may.
#[test]
fn a_page_says_how_far_its_remote_is() {
    let known = json!({ "known": {
        "remote": "up<b>", "branch": "main", "ahead": 2, "behind": 1
    } });
    let unknown = json!({ "unknown": { "remote": "up<b>" } });
    let line = |sync: &Value, access: &str| {
        task_page([
            ("adapter.sync", Some(sync.clone())),
            ("adapter.access", Some(json!(access))),
        ])
    };
    for (sync, says, controls) in [
        (
            &known,
            "<code>up&#60;b&#62;/main</code>: 2 ahead, 1 behind, as of the last fetch",
            true,
        ),
        (
            &unknown,
            "from <code>up&#60;b&#62;</code> is not known yet",
            true,
        ),
        (&json!("no-default"), "rdm config set remote.default", false),
        (&json!("unreadable"), "could not be read", false),
    ] {
        for access in ["read", "write", "commit", "sync"] {
            let html = line(sync, access);
            assert!(html.contains(says), "{sync} at {access}: {html}");
            assert!(!html.contains("up<b>"), "{html}");
            let offered = controls && access == "sync";
            for markup in [
                "data-rdm-remote",
                "data-rdm-sync-controls",
                ">Fetch<",
                ">Pull<",
                ">Push<",
            ] {
                assert_eq!(
                    html.contains(markup),
                    offered,
                    "{markup}: {sync} at {access}"
                );
            }
        }
    }
    let without = task_page([
        ("adapter.sync", None),
        ("adapter.access", Some(json!("sync"))),
    ]);
    assert!(!without.contains("aria-label=\"Remote\""), "{without}");
    assert_eq!(line(&json!(3), "sync"), without);
}
