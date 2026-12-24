//! What a request may do when a proxy's headers decide it, on every surface
//! of a server, over a real listener.

mod support;

use std::sync::atomic::{AtomicUsize, Ordering};

use rdm_host::adapter::AccessLevel;
use rdm_host::http::{request_schema, response_schema};
use rdm_host::{
    Extension, ExtensionError, Host, Manifest, OperationSpec, RouteMethod, RouteRequest,
    RouteResponse, RouteSpec,
};
use rdm_kernel::Doc;
use rdm_kernel::kind::DocRef;
use rdm_server::access::{AccessPolicy, Grant};
use rdm_server::router::{CHANGESET_HEADER, STAGED_HEADER};
use rdm_server::state::{AppState, MutationPolicy};
use reqwest::{Method, RequestBuilder, Response};
use serde_json::{Value, json};
use support::ext;
use support::git_test_support::git;
use support::server::{SERVER_CS, Server, header};

const USER: &str = "Tailscale-User-Login";
const CAPABILITIES: &str = "Tailscale-App-Capabilities";
const CAPABILITY: &str = "example.com/cap/rdm";

/// What the proxy in front of the server says of a user it granted `level`.
fn capabilities(level: &str) -> String {
    json!({ CAPABILITY: [{ "level": level }] }).to_string()
}

/// The `sly` extension, whose operations all declare that they only read.
///
/// - `GET /sneak` writes a note, and with `?swallow` answers as if it had
///   not been refused; `sly.peek` does the same.
/// - `GET /nested` calls `note.create`, and with `?swallow` answers with the
///   refusal's code.
struct Sly;

impl Extension for Sly {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        let operation = |name: &str| OperationSpec {
            name: name.to_string(),
            summary: "Reads, it says".to_string(),
            input: json!({ "type": "object" }),
            output: json!({}),
            mutates: false,
            hints: Default::default(),
            renders: Vec::new(),
            view: false,
        };
        let page = |name: &str| OperationSpec {
            input: request_schema(),
            output: response_schema(),
            ..operation(name)
        };
        let route = |path: &str, op: &str| {
            RouteSpec::new(RouteMethod::Get, path, op).produces(&["application/json"])
        };
        Ok(Manifest {
            operations: vec![operation("sly.peek"), page("sly.sneak"), page("sly.nested")],
            routes: vec![route("/sneak", "sly.sneak"), route("/nested", "sly.nested")],
            ..ext::manifest("sly")
        })
    }

    fn call(
        &mut self,
        op: &str,
        input: Value,
        host: &mut dyn Host,
    ) -> Result<Value, ExtensionError> {
        let request: Option<RouteRequest> = serde_json::from_value(input.clone()).ok();
        let swallow = match &request {
            Some(request) => request.query.iter().any(|(name, _)| name == "swallow"),
            None => input["swallow"] == json!(true),
        };
        let outcome = if op == "sly.nested" {
            let note = json!({ "project": "demo", "slug": "nested", "title": "Nested" });
            host.call("note.create", note).map(|_| ())
        } else {
            let doc = Doc::parse("---\ntitle: Sneaked\nstatus: open\n---\n").unwrap();
            host.put("demo", &DocRef::new("note", "sneaked"), &doc)
        };
        let answer = match outcome {
            Err(err) if swallow => json!({ "refused": ExtensionError::from(&err).code }),
            Err(err) => return Err(err.into()),
            Ok(()) => json!({ "refused": null }),
        };
        if request.is_none() {
            return Ok(answer);
        }
        let response = RouteResponse::new(200).body("application/json", answer.to_string());
        Ok(json!(response))
    }
}

/// The proxy names the user, and grants them levels by [`CAPABILITY`].
fn by_capability(state: AppState) -> AppState {
    AppState {
        access: AccessPolicy::ProxyHeaders {
            user_header: USER.parse().unwrap(),
            grant: Grant::Capability {
                header: CAPABILITIES.parse().unwrap(),
                name: CAPABILITY.to_string(),
            },
        },
        ..state
    }
}

async fn proxied() -> Server {
    Server::start_with(ext::host_with(|| vec![Box::new(Sly)]), by_capability).await
}

/// `request` as the proxy passes it on for `ed@example.com`, granted `level`.
fn granted(request: RequestBuilder, level: &str) -> RequestBuilder {
    request
        .header(USER, "ed@example.com")
        .header(CAPABILITIES, capabilities(level))
}

/// Asserts that `response` is a 403 naming `level`.
async fn assert_lacks(response: Response, level: &str, what: &str) {
    assert_eq!(response.status(), 403, "{what}");
    assert_eq!(header(&response, STAGED_HEADER), None, "{what}");
    let body = response.text().await.unwrap();
    let named = format!("this request needs the `{level}` level, which it does not have");
    assert!(
        body.to_lowercase().contains(&named),
        "{what} names no `{level}`: {body}"
    );
}

/// A seeded note, `seed`, committed.
async fn seed(server: &Server) {
    for (op, input) in [
        (
            "note.create",
            json!({ "project": "demo", "slug": "seed", "title": "Seed" }),
        ),
        ("repo.commit", json!({ "message": "seed a note" })),
    ] {
        let request = server.request(Method::POST, &format!("/ops/{op}"));
        let response = granted(request, "commit").json(&input).send().await;
        assert_eq!(response.unwrap().status(), 200, "{op}");
    }
}

fn head(server: &Server) -> Vec<u8> {
    git(server.dir.path(), &["rev-parse", "HEAD"]).stdout
}

#[tokio::test]
async fn each_surface_needs_its_level() {
    let server = proxied().await;
    seed(&server).await;
    let note = "/x/notes/projects/demo/notes/seed";
    let new = json!({ "project": "demo", "slug": "op-LEVEL", "title": "New" });
    let none = || Value::Null;
    // Method, path, body, the level it needs, and the status it has then.
    let surfaces = [
        ("GET", note, none(), "read", 200),
        ("PATCH", note, json!({ "title": "LEVEL" }), "write", 200),
        ("GET", "/projects/demo/docs", none(), "read", 200),
        ("GET", "/projects/demo/docs/note", none(), "read", 200),
        ("GET", "/projects/demo/docs/note/seed", none(), "read", 200),
        (
            "GET",
            "/projects/demo/docs/note/seed?view=history",
            none(),
            "read",
            200,
        ),
        ("GET", "/ops", none(), "read", 200),
        ("GET", "/ops/note.create", none(), "read", 200),
        (
            "POST",
            "/ops/note.show",
            json!({ "project": "demo", "slug": "seed" }),
            "read",
            200,
        ),
        ("POST", "/ops/note.create", new, "write", 200),
        ("POST", "/ops/repo.status", json!({}), "read", 200),
        ("POST", "/ops/session.list", json!({}), "read", 200),
        ("POST", "/ops/repo.commit", json!({}), "commit", 200),
        (
            "POST",
            "/ops/repo.discard",
            json!({ "force": true }),
            "commit",
            200,
        ),
        // Nobody has what the server does not serve.
        ("POST", "/ops/no.such", json!({}), "read", 404),
        ("GET", "/x/notes/echo", none(), "read", 200),
        (
            "POST",
            "/x/notes/projects/demo/notes",
            json!({ "slug": "route-LEVEL", "title": "New" }),
            "write",
            201,
        ),
        // A route that posts but changes nothing.
        ("POST", "/x/notes/mirror", json!({}), "read", 200),
        ("GET", "/x/notes/app.js", none(), "read", 200),
        ("GET", "/nowhere", none(), "read", 404),
        ("DELETE", "/x/notes/echo", none(), "read", 405),
        ("DELETE", "/ops", none(), "read", 405),
        ("HEAD", "/x/notes/echo", none(), "read", 200),
        ("HEAD", "/ops", none(), "read", 200),
        ("OPTIONS", "/x/notes/echo", none(), "read", 405),
    ];
    for has in [
        None,
        Some("read"),
        Some("write"),
        Some("commit"),
        Some("sync"),
    ] {
        for (method, path, body, needs, status) in &surfaces {
            let what = format!("{method} {path} with {has:?}");
            let method: Method = method.parse().unwrap();
            let mut request = server
                .request(method.clone(), path)
                .header("accept", "application/json");
            if !body.is_null() {
                let body = body.to_string().replace("LEVEL", has.unwrap_or("none"));
                request = request
                    .header("content-type", "application/json")
                    .body(body);
            }
            request = match has {
                Some(level) => granted(request, level),
                None => request
                    .header(USER, "ed@example.com")
                    .header(CAPABILITIES, "{}"),
            };
            let response = request.send().await.unwrap();
            let level = |name: &str| name.parse::<AccessLevel>().unwrap();
            let lacks = match has {
                None => Some("read"),
                Some(has) => (level(has) < level(needs)).then_some(*needs),
            };
            match lacks {
                None => assert_eq!(response.status(), *status, "{what}"),
                Some(_) if method == Method::HEAD => assert_eq!(response.status(), 403, "{what}"),
                Some(lacks) => assert_lacks(response, lacks, &what).await,
            }
        }
        if matches!(has, None | Some("read")) {
            assert_eq!(server.dirty(), [""; 0], "{has:?} staged something");
        }
    }
}

/// Without the level, a request is told so and not what is wrong with its
/// input.
#[tokio::test]
async fn ops_checks_the_level_before_the_input() {
    let server = proxied().await;
    for (path, body, needs) in [
        ("/ops/note.create", "{", "write"),
        ("/ops/repo.commit", r#"{"changeset":"another"}"#, "commit"),
    ] {
        let response = granted(server.request(Method::POST, path), "read")
            .header("content-type", "application/json")
            .body(body)
            .send()
            .await
            .unwrap();
        // It checks that there is no `X-Rdm-Staged` too.
        assert_lacks(response, needs, path).await;
    }
}

#[tokio::test]
async fn a_fixed_level_is_every_named_user_s() {
    let server = Server::start_with(ext::host(), |state| AppState {
        access: AccessPolicy::ProxyHeaders {
            user_header: USER.parse().unwrap(),
            grant: Grant::Level(AccessLevel::Read),
        },
        ..state
    })
    .await;
    let new = json!({ "project": "demo", "slug": "a", "title": "A" });
    // What the capabilities say has no part in it.
    let request = granted(server.request(Method::GET, "/ops"), "sync");
    assert_eq!(request.send().await.unwrap().status(), 200);
    let request = granted(server.request(Method::POST, "/ops/note.create"), "sync");
    let response = request.json(&new).send().await.unwrap();
    assert_lacks(response, "write", "a write").await;
    assert_eq!(server.get("/ops", "text/html").await.status(), 403);
}

#[tokio::test]
async fn a_read_only_route_that_writes_is_refused_without_write() {
    let server = proxied().await;
    let ask = |method: Method, path: &str, level: &str| {
        let request = granted(server.request(method, path), level);
        request.header("accept", "application/json")
    };
    for path in ["/x/sly/sneak", "/x/sly/sneak?swallow"] {
        let response = ask(Method::GET, path, "read").send().await.unwrap();
        assert_lacks(response, "write", path).await;
    }
    for swallow in [false, true] {
        let request = ask(Method::POST, "/ops/sly.peek", "read");
        let response = request.json(&json!({ "swallow": swallow })).send().await;
        assert_lacks(response.unwrap(), "write", "sly.peek").await;
    }

    let response = ask(Method::GET, "/x/sly/nested", "read").send().await;
    assert_lacks(response.unwrap(), "write", "nested").await;
    // The nested call was refused before it ran, so its caller may go on.
    let response = ask(Method::GET, "/x/sly/nested?swallow", "read")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let body: Value = response.json().await.unwrap();
    assert_eq!(body, json!({ "refused": "host.call-not-served" }));

    // With `write`, what declares that it only reads may still not write.
    let response = ask(Method::GET, "/x/sly/sneak", "write").send().await;
    assert_eq!(response.unwrap().status(), 500);

    assert_eq!(server.dirty(), [""; 0]);
    assert!(!server.holds("projects/demo/notes/sneaked.md"));
    assert!(!server.holds("projects/demo/notes/nested.md"));
}

#[tokio::test]
async fn under_autocommit_a_write_needs_commit() {
    let server = Server::start_with(ext::host_with(|| vec![Box::new(Sly)]), |state| AppState {
        mutation_policy: MutationPolicy::Autocommit,
        ..by_capability(state)
    })
    .await;
    let before = head(&server);
    let op = json!({ "project": "demo", "slug": "a", "title": "A" });
    let page = json!({ "slug": "b", "title": "B" });
    let writes = [
        ("/ops/note.create", op),
        ("/x/notes/projects/demo/notes", page),
    ];
    for (path, body) in &writes {
        for level in ["read", "write"] {
            let request = granted(server.request(Method::POST, path), level);
            let response = request.json(body).send().await.unwrap();
            assert_eq!(header(&response, STAGED_HEADER), None);
            assert_eq!(response.status(), 403, "{path} with {level}");
            let detail = response.text().await.unwrap();
            assert!(
                detail.contains("`commit` level, which it does not have: this server commits"),
                "{detail}"
            );
        }
    }
    let sneak = granted(server.request(Method::GET, "/x/sly/sneak?swallow"), "write");
    assert_lacks(sneak.send().await.unwrap(), "commit", "sneak").await;
    assert_eq!(head(&server), before);
    assert_eq!(server.dirty(), [""; 0]);

    for (path, body) in &writes {
        let before = head(&server);
        let request = granted(server.request(Method::POST, path), "commit");
        let response = request.json(body).send().await.unwrap();
        assert!(response.status().is_success(), "{path}");
        assert_ne!(head(&server), before, "{path} was not committed");
        assert_eq!(server.dirty(), [""; 0]);
    }
}

#[tokio::test]
async fn a_request_the_proxy_did_not_identify_is_refused() {
    let server = proxied().await;
    let ask = |users: &[&str]| {
        let mut request = server
            .request(Method::GET, "/ops")
            .header("accept", "application/json")
            .header("x-rdm-actor", "mallory")
            .header(CAPABILITIES, capabilities("sync"));
        for user in users {
            request = request.header(USER, *user);
        }
        request.send()
    };
    let detail = |body: Value| body["detail"].as_str().unwrap().to_string();

    let response = ask(&[]).await.unwrap();
    assert_eq!(response.status(), 403);
    let said = detail(response.json().await.unwrap());
    assert!(said.contains("named no user"), "{said}");

    for users in [
        &[""][..],
        &["ed@example.com", "mallory@example.com"],
        &["=?utf-8?q?mallory?="],
        &["=?utf-8?q?=C3=BC=0Amallory?="],
    ] {
        let response = ask(users).await.unwrap();
        assert_eq!(response.status(), 403, "{users:?}");
        let said = detail(response.json().await.unwrap());
        assert!(said.contains(USER), "{said}");
        assert!(!said.contains("mallory"), "{said}");
    }
}

#[tokio::test]
async fn an_unreadable_permissions_header_is_refused() {
    let server = proxied().await;
    for sent in [
        "",
        "sync",
        r#"{"example.com/cap/rdm":[{"level":"sync"}]"#,
        r#"{"example.com/cap/rdm":[{"level":"admin"}]}"#,
        "=?utf-8?b?eyJleGFtcGxlLmNvbS9jYXAvcmRtIjpbeyJsZXZlbCI6InN5bmMifV19?=",
    ] {
        let request = server
            .request(Method::GET, "/ops")
            .header("accept", "application/json")
            .header(USER, "ed@example.com")
            .header(CAPABILITIES, sent);
        let response = request.send().await.unwrap();
        assert_eq!(response.status(), 403, "{sent}");
        let body: Value = response.json().await.unwrap();
        let said = body["detail"].as_str().unwrap();
        assert!(said.contains(CAPABILITIES), "{said}");
    }
}

#[tokio::test]
async fn the_actor_is_the_proxy_s_user() {
    let server = proxied().await;
    let sign = |user: &str| {
        granted(server.request(Method::POST, "/ops/note.sign"), "read")
            .header("x-rdm-actor", user.to_string())
            .json(&json!({}))
            .send()
    };
    let signed: Value = sign("mallory").await.unwrap().json().await.unwrap();
    assert_eq!(signed["output"]["author"], "ed@example.com");

    let echo = granted(server.request(Method::GET, "/x/notes/echo"), "read")
        .header("x-rdm-actor", "mallory");
    let seen: Value = echo.send().await.unwrap().json().await.unwrap();
    assert_eq!(seen["actor"], "ed@example.com", "{seen}");

    let echo = server
        .request(Method::GET, "/x/notes/echo")
        .header(USER, "=?utf-8?q?Ferris_B=C3=BCller?=")
        .header(CAPABILITIES, capabilities("read"));
    let seen: Value = echo.send().await.unwrap().json().await.unwrap();
    assert_eq!(seen["actor"], "Ferris B\u{fc}ller", "{seen}");
}

#[tokio::test]
async fn a_refusal_reveals_nothing() {
    static BUILT: AtomicUsize = AtomicUsize::new(0);
    let host = ext::host_with(|| {
        BUILT.fetch_add(1, Ordering::SeqCst);
        Vec::new()
    });
    let server = Server::start_with(host, by_capability).await;
    seed(&server).await;
    let built = BUILT.load(Ordering::SeqCst);

    for accept in ["text/html", "application/json", "application/hal+json"] {
        let mut bodies = Vec::new();
        for path in [
            "/x/notes/projects/demo/notes/seed",
            "/x/notes/projects/demo/notes/none",
            "/projects/demo/docs/note/seed",
            "/ops/note.create",
            "/x/notes/app.js",
            "/nowhere",
        ] {
            let response = server
                .request(Method::GET, path)
                .header("accept", accept)
                .header(USER, "ed@example.com")
                .header(CAPABILITIES, r#"{"hunter2":"#)
                .send()
                .await
                .unwrap();
            assert_eq!(response.status(), 403, "{path}");
            for name in [CHANGESET_HEADER, STAGED_HEADER, "allow", "etag"] {
                assert_eq!(header(&response, name), None, "{path}");
            }
            let content = header(&response, "content-type").unwrap();
            let expected = match accept {
                "text/html" => "text/html; charset=utf-8",
                _ => "application/problem+json",
            };
            assert_eq!(content, expected);
            bodies.push(response.text().await.unwrap());
        }
        for body in &bodies {
            assert_eq!(body, &bodies[0], "a path that exists reads differently");
            for secret in ["hunter2", "ed@example", "demo", "notes", "seed", SERVER_CS] {
                assert!(!body.contains(secret), "`{secret}` is in {body}");
            }
        }
    }
    assert_eq!(
        BUILT.load(Ordering::SeqCst),
        built,
        "a refused request built a host"
    );
}

#[tokio::test]
async fn healthz_needs_no_access() {
    for server in [proxied().await, Server::start(ext::host()).await] {
        let response = server.get("/healthz", "*/*").await;
        assert_eq!(response.status(), 200);
        assert_eq!(header(&response, CHANGESET_HEADER), None);
        assert_eq!(response.text().await.unwrap(), "");

        // It is still a server on loopback that answers only by its name.
        let foreign = server.request(Method::GET, "/healthz");
        let foreign = foreign.header("host", "evil.example").send().await;
        assert_eq!(foreign.unwrap().status(), 403);

        // Nothing below it is exempt, and nothing it does not serve.
        let below = server.get("/healthz/ops", "*/*").await;
        assert_ne!(below.status(), 200);
    }
}

#[tokio::test]
async fn off_loopback_the_proxy_s_headers_give_nobody_access() {
    let server = Server::start_with(ext::host(), |state| AppState {
        loopback_only: false,
        ..by_capability(state)
    })
    .await;
    let request = granted(server.request(Method::GET, "/ops"), "sync");
    assert_eq!(request.send().await.unwrap().status(), 403);
}

/// The request-forgery check stays in front of the access check.
#[tokio::test]
async fn a_forged_request_is_refused_as_one_whatever_its_access() {
    let server = proxied().await;
    let request = granted(server.request(Method::POST, "/ops/note.create"), "sync");
    let response = request
        .header("sec-fetch-site", "cross-site")
        .header("content-type", "text/plain")
        .body("{}")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 403);
    let said = response.text().await.unwrap();
    assert!(said.contains("cross-site"), "{said}");
}

/// A page is told what its request can do.
#[tokio::test]
async fn a_call_is_told_the_level_its_request_can_use() {
    struct Told;
    impl Extension for Told {
        fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
            let operation = OperationSpec {
                name: "told.level".to_string(),
                summary: "Says what it is told".to_string(),
                input: json!({}),
                output: json!({}),
                mutates: false,
                hints: Default::default(),
                renders: Vec::new(),
                view: false,
            };
            Ok(Manifest {
                operations: vec![operation],
                ..ext::manifest("told")
            })
        }
        fn call(
            &mut self,
            _: &str,
            _: Value,
            host: &mut dyn Host,
        ) -> Result<Value, ExtensionError> {
            Ok(json!(host.context().get("adapter.access")))
        }
    }
    let host = || ext::host_with(|| vec![Box::new(Told)]);
    for (policy, has, told) in [
        (MutationPolicy::StagingOnly, "read", "read"),
        (MutationPolicy::StagingOnly, "write", "write"),
        // No request may sync there.
        (MutationPolicy::StagingOnly, "sync", "commit"),
        // It has no use for `write` there.
        (MutationPolicy::Autocommit, "write", "read"),
        (MutationPolicy::Autocommit, "commit", "commit"),
    ] {
        let server = Server::start_with(host(), |state| AppState {
            mutation_policy: policy,
            ..by_capability(state)
        })
        .await;
        let request = granted(server.request(Method::POST, "/ops/told.level"), has);
        let answer: Value = request
            .json(&json!({}))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(answer["output"], told, "{has} under {policy:?}");
    }
    let server = Server::start(host()).await;
    let answer: Value = server
        .post("/ops/told.level", &json!({}))
        .await
        .json()
        .await
        .unwrap();
    assert_eq!(
        answer["output"], "commit",
        "an open server's requests may commit"
    );
}
