//! What a manifest may declare over HTTP: routes and static assets, and
//! every declaration [`Manifest::check`] refuses.

mod support;

use std::collections::BTreeMap;

use rdm_host::http::{AssetSpec, PageOf, RouteMethod, RoutePattern, RouteSpec};
use rdm_host::{AdapterHints, ExtensionHost, Manifest, ManifestError, OperationSpec, SlotSpec};
use rdm_kernel::KindRegistry;
use semver::{Version, VersionReq};
use serde_json::json;

use support::ScriptedExtension;

/// Operation `name`, which mutates when `mutates`.
fn op(name: &str, mutates: bool) -> OperationSpec {
    OperationSpec {
        name: name.to_string(),
        summary: "An operation".to_string(),
        input: json!({ "type": "object" }),
        output: json!({}),
        mutates,
        hints: AdapterHints::default(),
        renders: Vec::new(),
        view: false,
    }
}

/// A manifest with a read-only `fx.read`, a mutating `fx.write` and a local
/// `fx.local`, declaring `routes` and `assets`.
fn manifest(routes: Vec<RouteSpec>, assets: Vec<AssetSpec>) -> Manifest {
    let mut local = op("fx.local", false);
    local.hints = AdapterHints::default().local();
    Manifest {
        name: "fx".to_string(),
        version: Version::new(1, 0, 0),
        api: VersionReq::parse("^0.1.8").unwrap(),
        requires: BTreeMap::new(),
        operations: vec![op("fx.read", false), op("fx.write", true), local],
        subscriptions: Vec::new(),
        routes,
        assets,
        slots: Vec::new(),
        fields: Vec::new(),
    }
}

fn get(path: &str) -> RouteSpec {
    RouteSpec::new(RouteMethod::Get, path, "fx.read")
}

fn post(path: &str) -> RouteSpec {
    RouteSpec::new(RouteMethod::Post, path, "fx.write")
}

fn asset(path: &str) -> AssetSpec {
    AssetSpec::text(path, "text/css", "body {}")
}

/// Why `route`, declared alone, is refused, once it is checked that the
/// refusal names it.
fn route_refusal(route: RouteSpec) -> String {
    let named = format!("{} {}", route.method, route.path);
    match manifest(vec![route], Vec::new()).check() {
        Err(ManifestError::InvalidRoute { route, why }) => {
            assert_eq!(route, named);
            why
        }
        other => panic!("{named}: {other:?}"),
    }
}

/// Why `asset`, declared alone, is refused.
fn asset_refusal(asset: AssetSpec) -> String {
    let named = asset.path.to_string();
    match manifest(Vec::new(), vec![asset]).check() {
        Err(ManifestError::InvalidAsset { path, why }) => {
            assert_eq!(path, named);
            why
        }
        other => panic!("{named}: {other:?}"),
    }
}

#[test]
fn a_full_declaration_is_accepted_and_registers_on_a_host_that_mounts_nothing() {
    let routes = vec![
        get("/"),
        get("/projects/{project}/widgets/{widget}")
            .page(PageOf::Document("widget".to_string()))
            .cookie("fx_seen"),
        get("/projects/{project}/source").page(PageOf::Source),
        get("/projects/{project}/files/{*rest}").produces(&["text/plain"]),
        // One path, several methods; a more specific sibling.
        post("/projects/{project}/widgets/{widget}").context("gate.override", "override_gate"),
        post("/projects/{project}/widgets/form"),
        RouteSpec::new(RouteMethod::Patch, "/things/{a}", "fx.write"),
        RouteSpec::new(RouteMethod::Put, "/things/{b}", "fx.read"),
        RouteSpec::new(RouteMethod::Delete, "/things/{c}", "fx.write"),
    ];
    let assets = vec![
        asset("/static/app.css").max_age(60),
        AssetSpec::bytes("/logo.png", "image/png", &[0, 159, 146, 150]),
    ];
    let declared = manifest(routes.clone(), assets.clone());
    declared.check().unwrap();

    let mut extension = ScriptedExtension::new("fx")
        .op("fx.read", false, |_, _| Ok(json!({})))
        .op("fx.write", true, |_, _| Ok(json!({})));
    for route in routes {
        extension = extension.route(route);
    }
    for asset in assets {
        extension = extension.asset(asset);
    }
    let kinds = KindRegistry::new();
    let host = ExtensionHost::builder(&kinds)
        .extension(extension.boxed())
        .build();
    assert_eq!(host.refusals(), &[]);
    assert_eq!(host.extensions()[1].routes.len(), 9);
}

#[test]
fn a_malformed_path_is_refused() {
    for path in [
        "",
        "tasks",
        "/tasks/",
        "//tasks",
        "/a b",
        "/caf\u{e9}",
        "/a%20b",
        "/tasks?x=1",
        "/{}",
        "/{Task}",
        "/{1a}",
        "/{a-b}",
        "/x{a}",
        "/{a}x",
        "/{a}/{a}",
        "/{*rest}/more",
        "/{*}",
        "/a/{a}/{*a}",
        "/..",
        "/a/./b",
    ] {
        let why = route_refusal(get(path));
        assert!(why.contains("path"), "{path}: {why}");
    }
}

#[test]
fn a_route_s_operation_is_its_manifest_s_own_and_not_local() {
    let mut route = get("/a");
    route.op = "task.list".to_string();
    assert!(route_refusal(route).contains("`task.list`"));
    let mut route = get("/a");
    route.op = "fx.local".to_string();
    assert!(route_refusal(route).contains("local"));
}

#[test]
fn a_get_route_s_operation_may_not_mutate() {
    let why = route_refusal(RouteSpec::new(RouteMethod::Get, "/a", "fx.write"));
    assert!(why.contains("mutates"), "{why}");
}

#[test]
fn a_malformed_media_type_or_cookie_is_refused() {
    for media_type in ["", "html", "text/", "/html", "text/html; q=1", "te xt/html"] {
        let why = route_refusal(get("/a").produces(&[media_type]));
        assert!(why.contains("media type"), "{media_type}: {why}");
    }
    assert!(route_refusal(get("/a").produces(&[])).contains("media type"));
    for cookie in ["", "a b", "a=b", "a;b", "caf\u{e9}"] {
        let why = route_refusal(get("/a").cookie(cookie));
        assert!(why.contains("cookie"), "{cookie}: {why}");
    }
}

#[test]
fn a_context_entry_is_well_formed_and_not_the_host_s_own() {
    for key in [
        "override",
        "Gate.override",
        "repo.remotes",
        "adapter.commands",
    ] {
        let why = route_refusal(post("/a").context(key, "x"));
        assert!(why.contains(&format!("`{key}`")), "{key}: {why}");
    }
}

#[test]
fn a_page_is_a_get_route_of_a_project() {
    let document = || PageOf::Document("widget".to_string());
    for (route, says) in [
        (
            RouteSpec::new(RouteMethod::Post, "/p/{project}/{w}", "fx.write").page(document()),
            "GET",
        ),
        (get("/w/{widget}").page(document()), "{project}"),
        (get("/p/{project}/{*rest}").page(document()), "{*rest}"),
        (get("/p/{project}/w").page(document()), "parameter"),
        (get("/source").page(PageOf::Source), "{project}"),
        (get("/p/{project}/{file}").page(PageOf::Source), "parameter"),
        (
            get("/p/{project}/{w}").page(PageOf::Document("Widget".to_string())),
            "kind",
        ),
    ] {
        let why = route_refusal(route);
        assert!(why.contains(says), "{says}: {why}");
    }
}

#[test]
fn a_titled_route_is_a_get_route_that_answers_html() {
    for (route, says) in [
        (get("/a").titled(" "), "blank"),
        (get("/a").titled(""), "blank"),
        (get("/a").titled("Board\n"), "control character"),
        (post("/a").titled("Board"), "GET"),
        (
            get("/a").produces(&["application/json"]).titled("Board"),
            "text/html",
        ),
    ] {
        let why = route_refusal(route);
        assert!(why.contains(says), "{says}: {why}");
    }
    // A title and `page` are independent, and so is what else it answers in.
    let both = get("/p/{project}/{w}")
        .page(PageOf::Document("widget".to_string()))
        .titled("Widget <1>");
    let json_too = get("/a")
        .produces(&["application/json", "text/html"])
        .titled("Board");
    manifest(vec![both, json_too], Vec::new()).check().unwrap();
}

#[test]
fn an_asset_has_a_literal_path_a_media_type_and_exactly_one_content() {
    assert!(asset_refusal(asset("/a/{b}")).contains("parameter"));
    assert!(asset_refusal(asset("a.css")).contains("path"));
    let mut bad = asset("/a.css");
    bad.media_type = "css".to_string();
    assert!(asset_refusal(bad).contains("media type"));
    let mut both = asset("/a.css");
    both.base64 = Some("AA==".to_string());
    assert!(asset_refusal(both).contains("exactly one"));
    let mut neither = asset("/a.css");
    neither.text = None;
    assert!(asset_refusal(neither).contains("exactly one"));
    let mut garbled = asset("/a.png");
    garbled.text = None;
    garbled.base64 = Some("not base64!".to_string());
    assert!(asset_refusal(garbled).contains("base64"));
    // A parameter of the media type is fine: `text/css; charset=utf-8`.
    let mut charset = asset("/a.css");
    charset.media_type = "text/css; charset=utf-8".to_string();
    manifest(Vec::new(), vec![charset]).check().unwrap();
}

#[test]
fn two_declarations_of_one_shape_are_refused() {
    // Parameter names are no difference; another method is.
    let twice = manifest(vec![get("/a/{x}"), get("/a/{y}")], Vec::new()).check();
    assert!(
        matches!(&twice, Err(ManifestError::InvalidRoute { route, why })
            if route == "GET /a/{y}" && why.contains("GET /a/{x}")),
        "{twice:?}"
    );
    manifest(vec![get("/a/{x}"), post("/a/{y}")], Vec::new())
        .check()
        .unwrap();

    let taken = manifest(vec![get("/a.css")], vec![asset("/a.css")]).check();
    assert!(
        matches!(&taken, Err(ManifestError::InvalidAsset { path, .. }) if path == "/a.css"),
        "{taken:?}"
    );
    let twice = manifest(Vec::new(), vec![asset("/a.css"), asset("/a.css")]).check();
    assert!(
        matches!(twice, Err(ManifestError::InvalidAsset { .. })),
        "{twice:?}"
    );
    // An asset answers GET only, so another method may share its path.
    manifest(vec![post("/a.css")], vec![asset("/a.css")])
        .check()
        .unwrap();
}

#[test]
fn declarations_round_trip_and_default() {
    let route: RouteSpec =
        serde_json::from_value(json!({ "method": "GET", "path": "/a/{b}", "op": "fx.read" }))
            .unwrap();
    assert_eq!(route, get("/a/{b}"));
    assert_eq!(
        route.produces,
        ["text/html", "application/hal+json", "application/json"]
    );
    assert_eq!(
        serde_json::to_value(&route).unwrap(),
        json!({
            "method": "GET",
            "path": "/a/{b}",
            "op": "fx.read",
            "produces": ["text/html", "application/hal+json", "application/json"],
        })
    );

    let mut full = manifest(
        vec![
            get("/p/{project}/{w}")
                .page(PageOf::Document("widget".to_string()))
                .cookie("seen"),
            get("/p/{project}").page(PageOf::Source).titled("Source"),
            post("/a").context("gate.override", "override_gate"),
        ],
        vec![
            asset("/a.css").max_age(9),
            AssetSpec::bytes("/b", "image/png", &[255]),
        ],
    );
    full.slots.push(SlotSpec::new("task.aside", "fx.read"));
    let value = serde_json::to_value(&full).unwrap();
    assert_eq!(value["routes"][1]["title"], json!("Source"));
    assert!(value["routes"][0].get("title").is_none());
    assert_eq!(
        value["slots"],
        json!([{ "slot": "task.aside", "op": "fx.read" }])
    );
    assert_eq!(value["routes"][0]["page"], json!({ "document": "widget" }));
    assert_eq!(value["routes"][1]["page"], json!("source"));
    assert_eq!(
        value["assets"][0],
        json!({ "path": "/a.css", "media_type": "text/css", "text": "body {}", "max_age": 9 })
    );
    assert_eq!(serde_json::from_value::<Manifest>(value).unwrap(), full);

    // A manifest that declares none is written as it always was.
    let plain = serde_json::to_value(manifest(Vec::new(), Vec::new())).unwrap();
    for key in ["routes", "assets", "slots"] {
        assert!(plain.get(key).is_none(), "{key}");
    }

    // No route answers OPTIONS or HEAD: neither can be written.
    for method in ["OPTIONS", "HEAD", "get"] {
        let bad = json!({ "method": method, "path": "/a", "op": "fx.read" });
        assert!(
            serde_json::from_value::<RouteSpec>(bad).is_err(),
            "{method}"
        );
    }
}

#[test]
fn a_host_refuses_the_extension_of_an_invalid_route() {
    let kinds = KindRegistry::new();
    let host = ExtensionHost::builder(&kinds)
        .extension(
            ScriptedExtension::new("fx")
                .op("fx.read", false, |_, _| Ok(json!({})))
                .route(get("nope"))
                .boxed(),
        )
        .build();
    let refusal = &host.refusals()[0];
    assert_eq!(refusal.extension, "fx");
    assert!(refusal.to_string().contains("GET nope"), "{refusal}");
    assert_eq!(RoutePattern::new("nope").to_string(), "nope");
}
