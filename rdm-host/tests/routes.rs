//! Routes and assets on a host that mounts them: which declaration a
//! request resolves to, who may claim a path, the pages other documents
//! link to, and a route served as one changeset.

mod support;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use rdm_host::http::{
    AssetSpec, HttpBody, HttpMounts, PageOf, Pages, Resolved, RouteMethod, RouteRequest,
    RouteResponse, RouteSpec, request_schema, response_schema,
};
use rdm_host::{
    AdapterHints, Error, EventDetail, EventName, ExtensionHost, OperationSpec, Ports,
    RefusalReason, RouteOutcome, Verdict,
};
use rdm_kernel::kind::DocRef;
use rdm_kernel::store::MemoryStore;
use serde_json::{Value, json};

use support::{
    CountingStore, ScriptedExtension, assert_nothing_staged, context, kinds, refuse, widget,
    widget_doc,
};

/// The mounts of a test server: `/x/<extension>`, `/status` and everything
/// under `/api` its own.
fn mounts() -> HttpMounts {
    HttpMounts::new("/x", "/projects/{project}/docs/{kind}/{id}")
        .reserve("/status")
        .reserve("/api")
        .reserve("/api/{*rest}")
}

/// An extension `name` with a read-only `<name>.read` and a mutating
/// `<name>.write`, each answering `204`.
fn extension(name: &str) -> ScriptedExtension {
    ScriptedExtension::new(name)
        .op(&format!("{name}.read"), false, |_, _| {
            Ok(json!({ "status": 204 }))
        })
        .op(&format!("{name}.write"), true, |_, _| {
            Ok(json!({ "status": 204 }))
        })
}

fn get(name: &str, path: &str) -> RouteSpec {
    RouteSpec::new(RouteMethod::Get, path, format!("{name}.read"))
}

fn post(name: &str, path: &str) -> RouteSpec {
    RouteSpec::new(RouteMethod::Post, path, format!("{name}.write"))
}

fn host(extensions: Vec<ScriptedExtension>, mounts: HttpMounts) -> ExtensionHost<'static> {
    let kinds = Box::leak(Box::new(kinds()));
    let mut builder = ExtensionHost::builder(kinds).http(mounts);
    for extension in extensions {
        builder = builder.extension(extension.boxed());
    }
    builder.build()
}

/// What `method path` resolves to, in one line.
fn resolved(host: &ExtensionHost<'_>, method: &str, path: &str) -> String {
    match host.resolve(method, path) {
        Resolved::Route {
            extension,
            route,
            params,
            mount,
        } => {
            let params: Vec<String> = params.iter().map(|(k, v)| format!("{k}={v}")).collect();
            format!("{extension}@{mount} {route} [{}]", params.join(","))
        }
        Resolved::Asset(asset) => format!("asset {}", asset.path),
        Resolved::MethodNotAllowed(allowed) => format!("405 {}", allowed.join(",")),
        Resolved::NotFound => "404".to_string(),
        Resolved::Malformed(segment) => format!("400 {segment}"),
    }
}

#[test]
fn a_request_resolves_to_the_most_specific_declaration_below_its_mount() {
    let a = extension("a")
        .route(get("a", "/"))
        .route(get("a", "/reviews/{id}"))
        .route(post("a", "/reviews/{id}"))
        .route(post("a", "/reviews/form"))
        .route(get("a", "/files/{*rest}"))
        .asset(AssetSpec::text("/app.js", "text/javascript", "1"));
    let b = extension("b").route(get("b", "/"));
    let host = host(vec![a, b], mounts().mount("b", "/"));
    assert_eq!(host.refusals(), &[]);

    for (method, path, says) in [
        ("GET", "/x/a", "a@/x/a GET / []"),
        ("GET", "/", "b@ GET / []"),
        ("GET", "/x/a/reviews/7", "a@/x/a GET /reviews/{id} [id=7]"),
        ("HEAD", "/x/a/reviews/7", "a@/x/a GET /reviews/{id} [id=7]"),
        ("POST", "/x/a/reviews/7", "a@/x/a POST /reviews/{id} [id=7]"),
        ("POST", "/x/a/reviews/form", "a@/x/a POST /reviews/form []"),
        // The method is looked up on the pattern that won, never on a less
        // specific one.
        ("GET", "/x/a/reviews/form", "405 POST"),
        ("DELETE", "/x/a/reviews/7", "405 GET,HEAD,POST"),
        ("OPTIONS", "/x/a/reviews/7", "405 GET,HEAD,POST"),
        (
            "GET",
            "/x/a/files/b/c%2Fd",
            "a@/x/a GET /files/{*rest} [rest=b/c/d]",
        ),
        ("GET", "/x/a/app.js", "asset /app.js"),
        ("HEAD", "/x/a/app.js", "asset /app.js"),
        ("POST", "/x/a/app.js", "405 GET,HEAD"),
        ("GET", "/x/b", "404"),
        ("GET", "/reviews/7", "404"),
        ("GET", "/status", "404"),
        ("GET", "/x/a/reviews/%FF", "400 %FF"),
    ] {
        assert_eq!(resolved(&host, method, path), says, "{method} {path}");
    }
}

#[test]
fn a_host_without_mounts_resolves_nothing() {
    let kinds = kinds();
    let host = ExtensionHost::builder(&kinds)
        .extension(extension("a").route(get("a", "/b")).boxed())
        .build();
    assert_eq!(host.refusals(), &[]);
    assert_eq!(resolved(&host, "GET", "/x/a/b"), "404");
}

/// The route conflicts of `host`, `(extension, route, owner)`.
fn conflicts(host: &ExtensionHost<'_>) -> Vec<(String, String, String)> {
    host.refusals()
        .iter()
        .map(|refusal| match &refusal.reason {
            RefusalReason::RouteConflict { route, owner } => {
                assert!(refusal.to_string().contains(route.as_str()), "{refusal}");
                assert!(refusal.to_string().contains(owner.as_str()), "{refusal}");
                (refusal.extension.clone(), route.clone(), owner.clone())
            }
            other => panic!("{other:?}"),
        })
        .collect()
}

fn conflict(extension: &str, route: &str, owner: &str) -> (String, String, String) {
    (extension.into(), route.into(), owner.into())
}

#[test]
fn a_path_of_the_server_s_is_not_an_extension_s_to_answer() {
    for (route, named) in [
        (get("a", "/status"), "GET /status"),
        // Whatever the method, and whatever else the pattern matches.
        (post("a", "/status"), "POST /status"),
        (get("a", "/{page}"), "GET /{page}"),
        (get("a", "/api/{project}/tasks"), "GET /api/{project}/tasks"),
        // The prefix belongs to the extensions mounted below it.
        (get("a", "/x/b/c"), "GET /x/b/c"),
    ] {
        let host = host(vec![extension("a").route(route)], mounts().mount("a", "/"));
        assert_eq!(conflicts(&host), [conflict("a", named, "the server")]);
        assert!(host.operation("a.read").is_none(), "refused whole");
    }
    let host = host(
        vec![extension("a").asset(AssetSpec::text("/api/a.css", "text/css", ""))],
        mounts().mount("a", "/"),
    );
    assert_eq!(
        conflicts(&host),
        [conflict("a", "GET /api/a.css", "the server")]
    );
}

#[test]
fn a_path_belongs_to_the_first_extension_given_that_declares_it() {
    let shared = || mounts().mount("a", "/").mount("b", "/");
    let host_of =
        |first: ScriptedExtension, second: ScriptedExtension| host(vec![first, second], shared());
    // Different methods and parameter names still collide.
    let both = host_of(
        extension("a").route(get("a", "/w/{id}")),
        extension("b").route(post("b", "/w/new")),
    );
    assert_eq!(conflicts(&both), [conflict("b", "POST /w/new", "a")]);
    assert_eq!(resolved(&both, "GET", "/w/new"), "a@ GET /w/{id} [id=new]");

    // The order given decides, not the name.
    let other = host_of(
        extension("b").route(get("b", "/w/{id}")),
        extension("a").route(get("a", "/w/{id}")),
    );
    assert_eq!(conflicts(&other), [conflict("a", "GET /w/{id}", "b")]);

    // The first keeps its claim even when it goes on to be refused.
    let refused = host_of(
        extension("a").route(get("a", "/w")).requires("gone", "*"),
        extension("b").route(get("b", "/w")),
    );
    assert_eq!(refused.refusals().len(), 2);
    assert!(
        refused.refusals().iter().any(|refusal| refusal.extension == "b"
            && matches!(&refusal.reason, RefusalReason::RouteConflict { owner, .. } if owner == "a"))
    );

    // Disjoint paths at one mount are no conflict.
    let apart = host_of(
        extension("a").route(get("a", "/a")),
        extension("b").route(get("b", "/b")),
    );
    assert_eq!(apart.refusals(), &[]);
}

#[test]
fn extensions_below_the_prefix_never_collide() {
    let host = host(
        vec![
            extension("a").route(get("a", "/{*all}")),
            extension("b").route(get("b", "/{*all}")),
        ],
        mounts(),
    );
    assert_eq!(host.refusals(), &[]);
    assert_eq!(
        resolved(&host, "GET", "/x/b/c"),
        "b@/x/b GET /{*all} [all=c]"
    );
}

#[test]
fn pages_link_a_document_to_the_route_contributed_for_its_kind() {
    let host = host(
        vec![
            extension("a")
                .route(
                    get("a", "/projects/{project}/w/{widget}")
                        .page(PageOf::Document("widget".to_string())),
                )
                .route(
                    get("a", "/projects/{project}/r/{roadmap}/p/{phase}")
                        .page(PageOf::Document("phase".to_string())),
                )
                .route(get("a", "/projects/{project}/code").page(PageOf::Source)),
            extension("b").route(
                get("b", "/{project}/{widget}").page(PageOf::Document("widget".to_string())),
            ),
        ],
        mounts().mount("a", "/"),
    );
    assert_eq!(host.refusals(), &[]);
    let pages = host.pages();
    let href = |kind: &str, id: &str| pages.document("p", &DocRef::new(kind, id));
    assert_eq!(
        href("widget", "one"),
        "/projects/p/w/one",
        "the first given"
    );
    assert_eq!(href("widget", "a b"), "/projects/p/w/a%20b");
    assert_eq!(href("phase", "r/phase-1-x"), "/projects/p/r/r/p/phase-1-x");
    // No page of its kind, or an id its page does not fit.
    assert_eq!(href("plan", "x"), "/projects/p/docs/plan/x");
    assert_eq!(href("widget", "a/b"), "/projects/p/docs/widget/a/b");
    assert!(pages.contributes("phase") && !pages.contributes("plan"));
    assert_eq!(
        pages.source("p", "src/a b.rs#L3").as_deref(),
        Some("/projects/p/code?target=src/a%20b.rs%23L3")
    );
    assert_eq!(
        serde_json::to_value(&pages).unwrap(),
        json!({
            "documents": {
                "phase": "/projects/{project}/r/{roadmap}/p/{phase}",
                "widget": "/projects/{project}/w/{widget}",
            },
            "source": "/projects/{project}/code",
            "fallback": "/projects/{project}/docs/{kind}/{id}",
        })
    );

    let bare = Pages::fallback("/d/{project}/{kind}/{id}");
    assert_eq!(bare.source("p", "src/a"), None);
    assert_eq!(
        bare.document("p", &DocRef::new("phase", "r/s")),
        "/d/p/phase/r/s"
    );
}

#[test]
fn a_titled_page_a_link_can_reach_is_in_the_navigation() {
    let everywhere = |title: &str| get("a", "/board").titled(title);
    let a = extension("a")
        .route(get("a", "/projects/{project}/board").titled("Project board"))
        .route(everywhere("Board"))
        .route(get("a", "/").titled("Home & co"))
        // Not listed: no title, a parameter no link can fill, a catch-all,
        // or the page of a document, which documents link to already.
        .route(get("a", "/plain"))
        .route(get("a", "/widgets/{widget}").titled("Widget"))
        .route(get("a", "/files/{*project}").titled("Files"))
        .route(
            get("a", "/projects/{project}/source")
                .page(PageOf::Source)
                .titled("Source"),
        );
    // Listed in the order given, whatever order they register in: `z`
    // requires `b`, and is given first.
    let z = extension("z")
        .requires("b", "^1")
        .route(get("z", "/last").titled("Board"));
    let b = extension("b").route(get("b", "/b").titled("Bees"));
    let host = host(vec![z, a, b], mounts().mount("b", "/"));
    assert_eq!(host.refusals(), &[]);
    let pages = host.pages();
    let listed = |project: Option<&str>| -> Vec<String> {
        pages
            .navigation(project)
            .into_iter()
            .map(|link| format!("{} {} {}", link.extension, link.title, link.href))
            .collect()
    };
    assert_eq!(
        listed(Some("p q")),
        [
            "z Board /x/z/last",
            "a Project board /x/a/projects/p%20q/board",
            "a Board /x/a/board",
            "a Home & co /x/a",
            "b Bees /b",
        ]
    );
    assert_eq!(
        listed(None),
        [
            "z Board /x/z/last",
            "a Board /x/a/board",
            "a Home & co /x/a",
            "b Bees /b",
        ]
    );
    let sent = serde_json::to_value(&pages).unwrap();
    assert_eq!(
        sent["navigation"][1],
        json!({
            "extension": "a",
            "title": "Project board",
            "path": "/x/a/projects/{project}/board",
        })
    );
    assert_eq!(serde_json::from_value::<Pages>(sent).unwrap(), pages);
    assert!(Pages::fallback("/d").navigation(Some("p")).is_empty());
}

/// A route operation's spec, with the published schemas.
fn route_op(name: &str) -> OperationSpec {
    OperationSpec {
        name: name.to_string(),
        summary: "Serves a route".to_string(),
        input: request_schema(),
        output: response_schema(),
        mutates: true,
        hints: AdapterHints::default(),
        renders: Vec::new(),
        view: false,
    }
}

/// Serves `POST /widgets` of extension `w`, whose operation answers with
/// `answer` after writing widgets `a` and `b` through two nested calls when
/// `writes`; `guard` answers the `validate` it is sent.
fn serve(
    writes: bool,
    answer: Value,
    guard: Verdict,
) -> (
    Result<RouteOutcome, Error>,
    CountingStore<MemoryStore>,
    usize,
) {
    let w = ScriptedExtension::new("w").op_with(route_op("w.make"), move |input, host| {
        let request: RouteRequest = serde_json::from_value(input).unwrap();
        assert_eq!(request.params["project"], "p");
        if writes {
            for id in ["a", "b"] {
                host.call("store.put", json!({ "id": id }))?;
            }
        }
        Ok(answer.clone())
    });
    let store_ext = ScriptedExtension::new("store").op("store.put", true, |input, host| {
        let id = input["id"].as_str().unwrap().to_string();
        host.put("p", &widget(&id), &widget_doc(&id))?;
        Ok(json!({}))
    });
    let guards = ScriptedExtension::new("guard")
        .subscribe(EventName::Validate, &["widget"], EventDetail::Refs)
        .on_event(move |_, _| Ok(guard.clone()));
    let events = guards.events();
    let route =
        RouteSpec::new(RouteMethod::Post, "/projects/{project}/widgets", "w.make").cookie("seen");
    let mut host = host(vec![w.route(route.clone()), store_ext, guards], mounts());
    assert_eq!(host.refusals(), &[]);
    let request = RouteRequest {
        method: "POST".to_string(),
        path: "/x/w/projects/p/widgets".to_string(),
        mount: "/x/w".to_string(),
        params: BTreeMap::from([("project".to_string(), "p".to_string())]),
        query: vec![("tag".to_string(), "a".to_string())],
        media_type: "text/html".to_string(),
        cookies: BTreeMap::new(),
        body: Some(HttpBody::from_bytes(None, b"x=1")),
        pages: host.pages(),
    };
    let mut store = CountingStore::new(MemoryStore::new());
    let result = host.serve_route(Ports::new(&mut store, context()), &route, &request);
    let delivered = events.lock().unwrap().len();
    (result, store, delivered)
}

#[test]
fn a_mutating_route_is_one_changeset_and_one_validate() {
    let (result, store, validated) = serve(
        true,
        json!({ "status": 303, "headers": { "location": "/x/w/a" } }),
        Verdict::Accept,
    );
    let outcome = result.unwrap();
    assert_eq!(outcome.response, RouteResponse::redirect("/x/w/a"));
    assert!(outcome.wrote);
    assert_eq!(
        store.flushes,
        [["projects/p/widgets/a.md", "projects/p/widgets/b.md"]]
    );
    assert_eq!(validated, 1);
}

#[test]
fn a_refused_validate_writes_nothing() {
    let (result, mut store, _) = serve(true, json!({ "status": 204 }), refuse("no"));
    assert!(
        matches!(
            result,
            Err(Error::Refused {
                event: EventName::Validate,
                ..
            })
        ),
        "{result:?}"
    );
    assert_eq!(store.commits, 0);
    assert_nothing_staged(&mut store);
}

#[test]
fn an_error_response_discards_what_the_route_staged() {
    for status in [400, 422, 500] {
        let (result, mut store, validated) = serve(
            true,
            json!({ "status": status, "body": { "media_type": "text/plain", "text": "no" } }),
            Verdict::Accept,
        );
        let outcome = result.unwrap();
        assert_eq!(outcome.response.status, status);
        assert!(!outcome.wrote);
        assert_eq!((store.commits, validated), (0, 0), "{status}");
        assert_nothing_staged(&mut store);
    }
}

#[test]
fn a_route_that_staged_nothing_reports_no_write() {
    let (result, _, validated) = serve(false, json!({ "status": 204 }), Verdict::Accept);
    assert!(!result.unwrap().wrote);
    assert_eq!(validated, 0);
}

#[test]
fn a_response_the_server_could_not_send_writes_nothing() {
    for (answer, at) in [
        (json!({ "status": 99 }), "/status"),
        (json!({ "status": 600 }), "/status"),
        // A redirect goes somewhere.
        (json!({ "status": 303 }), "/headers/location"),
        (
            json!({ "status": 200, "headers": { "access-control-allow-origin": "*" } }),
            "/headers/access-control-allow-origin",
        ),
        (
            json!({ "status": 200, "headers": { "Set-Cookie": "a=b" } }),
            "/headers/Set-Cookie",
        ),
        (
            json!({ "status": 200, "headers": { "x-rdm-staged": "no" } }),
            "/headers/x-rdm-staged",
        ),
        (
            json!({ "status": 200, "headers": { "link": "a\r\nset-cookie: b=c" } }),
            "/headers/link",
        ),
        (
            json!({ "status": 200, "cookies": [{ "name": "other", "value": "1" }] }),
            "/cookies/0",
        ),
        (
            json!({ "status": 200, "body": { "media_type": "text/plain", "text": "a", "base64": "" } }),
            "/body",
        ),
        (
            json!({ "status": 200, "body": { "media_type": "text/plain" } }),
            "/body",
        ),
        (
            json!({ "status": 200, "body": { "text": "a" } }),
            "/body/media_type",
        ),
        (
            json!({ "status": 200, "body": { "media_type": "a\nb", "text": "a" } }),
            "/body/media_type",
        ),
        // Refused by the published schema itself.
        (json!({ "status": 200, "extra": 1 }), "/extra"),
        (json!("text"), ""),
    ] {
        let (result, mut store, validated) = serve(true, answer.clone(), Verdict::Accept);
        let Err(Error::InvalidOutput { violations, .. }) = &result else {
            panic!("{answer}: {result:?}");
        };
        assert_eq!(violations[0].pointer, at, "{answer}: {violations:?}");
        assert_eq!((store.commits, validated), (0, 0), "{answer}");
        assert_nothing_staged(&mut store);
    }
}

#[test]
fn a_full_response_is_kept_as_given() {
    let answer = json!({
        "status": 200,
        "headers": { "ETag": "\"a\"", "content-language": "en" },
        "cookies": [{ "name": "seen", "value": "caf\u{e9}; x", "max_age": 60 }],
        "body": { "media_type": "image/png", "base64": "/w==" },
    });
    let (result, _, _) = serve(false, answer.clone(), Verdict::Accept);
    let response = result.unwrap().response;
    assert_eq!(serde_json::to_value(&response).unwrap(), answer);
    assert_eq!(response.body.unwrap().bytes().unwrap(), [255]);
}

#[test]
fn a_body_is_text_when_it_is_utf_8() {
    let text = HttpBody::from_bytes(Some("text/plain"), "h\u{e9}".as_bytes());
    assert_eq!(text.text.as_deref(), Some("h\u{e9}"));
    assert_eq!(text.bytes().unwrap(), "h\u{e9}".as_bytes());
    let bytes = HttpBody::from_bytes(Some("image/png"), &[0, 255]);
    assert_eq!(
        (bytes.text.as_deref(), bytes.base64.as_deref()),
        (None, Some("AP8="))
    );
    assert_eq!(bytes.bytes().unwrap(), [0, 255]);
}

#[test]
fn a_request_is_what_the_published_schema_describes() {
    let seen = Arc::new(Mutex::new(Value::Null));
    let record = Arc::clone(&seen);
    let mut spec = route_op("w.read");
    spec.mutates = false;
    let w = ScriptedExtension::new("w").op_with(spec, move |input, _| {
        *record.lock().unwrap() = input;
        Ok(json!({ "status": 204 }))
    });
    let route = RouteSpec::new(RouteMethod::Get, "/a", "w.read");
    let mut host = host(vec![w.route(route.clone())], mounts());
    let request = RouteRequest {
        method: "GET".to_string(),
        path: "/x/w/a".to_string(),
        mount: "/x/w".to_string(),
        params: BTreeMap::new(),
        query: vec![("t".into(), "1".into()), ("t".into(), "2".into())],
        media_type: "application/json".to_string(),
        cookies: BTreeMap::from([("seen".to_string(), "1".to_string())]),
        body: None,
        pages: host.pages(),
    };
    let mut store = MemoryStore::new();
    host.serve_route(Ports::new(&mut store, context()), &route, &request)
        .unwrap();
    let input = seen.lock().unwrap().clone();
    assert_eq!(input["query"], json!([["t", "1"], ["t", "2"]]));
    assert_eq!(
        serde_json::from_value::<RouteRequest>(input).unwrap(),
        request
    );
}
