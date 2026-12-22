//! The routes and assets extensions declare, served over a real listener and
//! a git-backed plan repo: where they are mounted, what a request to one
//! writes, what it can reach, and what a refusal looks like.

mod support;

use rdm_host::{EventName, Extension};
use rdm_server::router::{CHANGESET_HEADER, STAGED_HEADER};
use reqwest::header::HeaderValue;
use reqwest::{Method, Response};
use serde_json::{Value, json};
use support::ext;
use support::ext::{APP_JS, Guard, LOGO, OnePage};
use support::server::{SERVER_CS, Server, header};

/// The response's body as JSON, after checking its status.
async fn json_of(response: Response, status: u16) -> Value {
    assert_eq!(response.status(), status, "{:?}", response.url());
    response.json().await.unwrap()
}

#[tokio::test]
async fn a_route_and_an_asset_are_served_under_x() {
    let s = Server::start(ext::host()).await;
    let created = s
        .post(
            "/ops/note.create",
            &json!({ "project": "demo", "slug": "n1", "title": "Note One" }),
        )
        .await;
    assert_eq!(created.status(), 200);

    let page = s
        .get("/x/notes/projects/demo/notes/n1", "text/html,*/*;q=0.8")
        .await;
    assert_eq!(page.status(), 200);
    assert_eq!(
        header(&page, "content-type"),
        Some("text/html; charset=utf-8")
    );
    assert_eq!(header(&page, "x-content-type-options"), Some("nosniff"));
    assert_eq!(header(&page, CHANGESET_HEADER), Some(SERVER_CS));
    assert_eq!(header(&page, STAGED_HEADER), None);
    assert_eq!(
        page.text().await.unwrap(),
        "<h1>Note One</h1><script src=\"/x/notes/app.js\"></script>\
         <a href=\"/x/notes/projects/demo/notes/n1\">itself</a>"
    );
    let note = json_of(
        s.get("/x/notes/projects/demo/notes/n1", "application/json")
            .await,
        200,
    )
    .await;
    assert_eq!(note["title"], "Note One");

    let script = s.get("/x/notes/app.js", "*/*").await;
    assert_eq!(script.status(), 200);
    assert_eq!(
        header(&script, "content-type"),
        Some("text/javascript; charset=utf-8")
    );
    assert_eq!(
        header(&script, "cache-control"),
        Some("public, max-age=3600")
    );
    assert_eq!(script.text().await.unwrap(), APP_JS);
    let logo = s.get("/x/notes/logo.png", "*/*").await;
    assert_eq!(header(&logo, "content-type"), Some("image/png"));
    assert_eq!(header(&logo, "cache-control"), Some("no-cache"));
    assert_eq!(&logo.bytes().await.unwrap()[..], LOGO);
}

#[tokio::test]
async fn a_mutating_route_stages_one_changeset() {
    let s = Server::start(ext::host()).await;
    let created = s
        .post(
            "/x/notes/projects/demo/notes",
            &json!({ "slug": "n1", "title": "Note One" }),
        )
        .await;
    assert_eq!(header(&created, CHANGESET_HEADER), Some(SERVER_CS));
    assert!(header(&created, STAGED_HEADER).is_some());
    assert_eq!(
        header(&created, "location"),
        Some("/x/notes/projects/demo/notes/n1")
    );
    json_of(created, 201).await;
    // Both nested writes, and nothing else, are the server changeset's.
    let written = [
        "projects/demo/notes/n1.md",
        "projects/demo/sections/n1/intro.md",
    ];
    assert_eq!(s.staged(), written);
    assert_eq!(s.dirty(), written);
}

#[tokio::test]
async fn a_validate_refusal_of_a_route_is_a_409_and_writes_nothing() {
    for event in [EventName::PreWrite, EventName::Validate] {
        let host = ext::host_with(move || vec![Box::new(Guard(event)) as Box<dyn Extension>]);
        let s = Server::start(host).await;
        for (accept, content_type) in [
            ("application/json", "application/problem+json"),
            ("text/html", "text/html; charset=utf-8"),
        ] {
            let refused = s
                .request(Method::POST, "/x/notes/projects/demo/notes")
                .header("accept", accept)
                .json(&json!({ "slug": "n1", "title": "forbidden" }))
                .send()
                .await
                .unwrap();
            assert_eq!(refused.status(), 409, "{event:?}");
            assert_eq!(header(&refused, "content-type"), Some(content_type));
            assert_eq!(header(&refused, STAGED_HEADER), None);
            let body = refused.text().await.unwrap();
            assert!(body.contains("may not be titled"), "{event:?}: {body}");
        }
        assert_eq!(s.dirty(), Vec::<String>::new(), "{event:?}");
        assert!(!s.holds("projects/demo/notes/n1.md"), "{event:?}");
    }
}

#[tokio::test]
async fn an_error_response_discards_what_the_route_staged() {
    let s = Server::start(ext::host()).await;
    let refused = s
        .post(
            "/x/notes/projects/demo/notes",
            &json!({ "slug": "n1", "title": "Note One", "status_code": 422 }),
        )
        .await;
    assert_eq!(header(&refused, STAGED_HEADER), None);
    assert_eq!(json_of(refused, 422).await["slug"], "n1");
    assert_eq!(s.dirty(), Vec::<String>::new());
    assert!(!s.holds("projects/demo/notes/n1.md"));
}

#[tokio::test]
async fn a_colliding_route_refuses_its_extension_and_ops_lists_it() {
    let one_page = |name, path| Box::new(OnePage { name, path }) as Box<dyn Extension>;
    // A path of the server's own, then one another extension has.
    let host = ext::host_with(move || {
        vec![
            one_page("takes-ops", "/ops/mine"),
            one_page("first", "/page"),
            one_page("second", "/{any}"),
        ]
    })
    .mount_at("takes-ops", "/")
    .mount_at("first", "/shared")
    .mount_at("second", "/shared");
    let s = Server::start(host).await;

    let listing = json_of(s.get("/ops", "application/json").await, 200).await;
    let refused = listing["refused"].as_array().unwrap();
    assert_eq!(refused.len(), 2, "{refused:?}");
    for (refusal, (name, route, owner)) in refused.iter().zip([
        ("takes-ops", "/ops/mine", "the server"),
        ("second", "/shared/{any}", "first"),
    ]) {
        assert_eq!(refusal["extension"], name, "{refusal}");
        let message = refusal["message"].as_str().unwrap();
        assert!(message.contains(route), "{message}");
        assert!(message.contains(owner), "{message}");
    }
    // Refused whole: neither its operation nor its route is there.
    assert_eq!(s.get("/ops/second.page", "*/*").await.status(), 404);
    assert_eq!(s.get("/shared/other", "*/*").await.status(), 404);
    let page = s.get("/shared/page", "text/html").await;
    assert_eq!(page.text().await.unwrap(), "<h1>first</h1>");
    assert_eq!(s.get("/ops/mine", "*/*").await.status(), 404);
}

/// Points project `demo` at source repository `source`, as an operator at
/// the server's shell does.
fn configure_source(s: &Server, source: &str) {
    let path = s.dir.path().join("projects/demo/project.md");
    let text = std::fs::read_to_string(&path).unwrap();
    let text = text.replacen("---\n", &format!("---\nsource:\n  repo: \"{source}\"\n"), 1);
    std::fs::write(&path, text).unwrap();
}

#[tokio::test]
async fn a_route_sees_the_actor_the_project_source_and_its_context_entries() {
    let s = Server::start(ext::host()).await;
    let source = tempfile::TempDir::new().unwrap();
    let source = source.path().display().to_string();
    configure_source(&s, &source);
    // The server opens a source repository only when built with git.
    let opened = if cfg!(feature = "git") {
        json!(source)
    } else {
        Value::Null
    };

    let echo = |content_type: &str| {
        s.request(Method::POST, "/x/notes/projects/demo/echo")
            .header("accept", "application/json")
            .header("content-type", content_type.to_string())
            .header("x-rdm-actor", "ed")
            .body(r#"{"override_gate":"because","other":1}"#)
            .send()
    };
    let seen = json_of(echo("application/json").await.unwrap(), 200).await;
    assert_eq!(seen["actor"], "ed");
    assert_eq!(seen["override"], "because");
    assert_eq!(seen["source"], opened);
    // Only a JSON body sets a context entry.
    let seen = json_of(echo("application/octet-stream").await.unwrap(), 200).await;
    assert_eq!(seen["override"], Value::Null);
    // No parameter names the project: the query does.
    let seen = json_of(s.get("/x/notes/echo?project=demo", "*/*").await, 200).await;
    assert_eq!(seen["source"], opened);
    assert_eq!(seen["actor"], Value::Null);
    let seen = json_of(s.get("/x/notes/echo", "*/*").await, 200).await;
    assert_eq!(seen["source"], Value::Null);
}

#[tokio::test]
async fn a_route_cannot_reach_past_the_ops_policy() {
    let s = Server::start(ext::host()).await;
    let relay = |op: &str, input: Value| json!({ "op": op, "input": input });
    let source = |source: &str| json!({ "project": "demo", "source_repo": source });
    let here = s.dir.path().display().to_string();
    let refused = [
        relay("section.local", json!({})),
        relay("project.update", source(&here)),
        relay("project.update", source("/nowhere/yet")),
        relay("project.update", source("../sibling")),
        relay("hop.relay", relay("project.update", source(&here))),
        relay("hop.relay", relay("section.local", json!({}))),
    ];
    for asked in &refused {
        for path in ["/x/notes/projects/demo/relay", "/ops/note.relay"] {
            let answer = s.post(path, asked).await;
            assert_eq!(answer.status(), 403, "{path}: {asked}");
            let body: Value = answer.json().await.unwrap();
            let detail = body["detail"].as_str().unwrap();
            assert!(detail.contains("at the server's shell"), "{detail}");
        }
    }
    assert_eq!(s.dirty(), Vec::<String>::new(), "nothing was written");
    assert!(!s.holds("projects/demo/sections/demo/source.md"));
    // The host's own operations are no route's to call.
    #[cfg(feature = "git")]
    {
        let asked = relay("repo.discard", json!({ "force": true, "all": true }));
        let answer = s.post("/x/notes/projects/demo/relay", &asked).await;
        assert!(answer.status().is_client_error(), "{}", answer.status());
    }

    let remote = relay("project.update", source("https://example.org/r.git"));
    let answer = s.post("/x/notes/projects/demo/relay", &remote).await;
    assert_eq!(json_of(answer, 200).await["remote"], true);
    assert_eq!(s.staged(), ["projects/demo/sections/demo/source.md"]);
}

#[tokio::test]
async fn a_forged_request_to_a_route_is_refused() {
    let s = Server::start(ext::host()).await;
    let note = json!({ "slug": "n1", "title": "Note One" }).to_string();
    for forged in [
        ("host", "evil.example"),
        ("sec-fetch-site", "cross-site"),
        ("origin", "http://evil.example"),
    ] {
        let answer = s
            .request(Method::POST, "/x/notes/projects/demo/notes")
            .header("content-type", "text/plain")
            .header(forged.0, forged.1)
            .body(note.clone())
            .send()
            .await
            .unwrap();
        assert_eq!(answer.status(), 403, "{forged:?}");
    }
    assert_eq!(s.dirty(), Vec::<String>::new());
}

/// POSTs `body` to `path` with each of `content_types` as a `Content-Type`
/// of its own, and `headers`.
async fn post_typed(
    s: &Server,
    path: &str,
    content_types: &[&[u8]],
    headers: &[(&str, &str)],
    body: &Value,
) -> Response {
    let mut request = s.request(Method::POST, path).body(body.to_string());
    for given in content_types {
        request = request.header("content-type", HeaderValue::from_bytes(given).unwrap());
    }
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    request.send().await.unwrap()
}

/// Whatever `Content-Type` a page on another site has a browser send, only
/// JSON says that the browser asked first.
#[tokio::test]
async fn no_content_type_but_json_passes_a_request_from_another_site() {
    let s = Server::start(ext::host()).await;
    let note = json!({ "project": "demo", "slug": "n1", "title": "Note One" });
    let paths = ["/x/notes/projects/demo/notes", "/ops/note.create"];
    let from_elsewhere = [
        ("sec-fetch-site", "cross-site"),
        ("origin", "http://evil.example"),
    ];
    let sent: [&[&[u8]]; 10] = [
        // Not readable as text.
        &[b"text/plain;a=\xe9"],
        &[b"application/json;a=\xe9"],
        // None, an empty one, and one that is no media type.
        &[],
        &[b""],
        &[b"json"],
        // What a browser sends by itself, for a link's `ping` and a content
        // security policy's `report-uri`.
        &[b"text/ping"],
        &[b"application/csp-report"],
        // More than one, in one header or two.
        &[b"text/plain;a=b, application/json"],
        &[b"application/json", b"text/plain"],
        // A form's, written oddly.
        &[b" Text/Plain ; charset=utf-8"],
    ];
    for path in paths {
        for header in from_elsewhere {
            for types in sent {
                let answer = post_typed(&s, path, types, &[header], &note).await;
                let types: Vec<_> = types
                    .iter()
                    .map(|given| given.escape_ascii().to_string())
                    .collect();
                assert_eq!(answer.status(), 403, "{path} {header:?} {types:?}");
            }
        }
    }
    assert_eq!(s.dirty(), Vec::<String>::new(), "nothing was written");

    // The body was one either would have taken.
    for (path, slug) in paths.into_iter().zip(["n1", "n2"]) {
        let mut note = note.clone();
        note["slug"] = json!(slug);
        let json: &[&[u8]] = &[b"Application/JSON; charset=utf-8"];
        let answer = post_typed(&s, path, json, &from_elsewhere, &note).await;
        assert!(answer.status().is_success(), "{path}: {}", answer.status());
        assert!(s.holds(&format!("projects/demo/notes/{slug}.md")));
    }
}

/// An extension is told the `Content-Type` its client sent, or is not
/// called: never that there was none.
#[tokio::test]
async fn a_content_type_that_cannot_be_told_is_a_400() {
    let s = Server::start(ext::host()).await;
    let note = json!({ "slug": "n1", "title": "Note One" });
    let path = "/x/notes/projects/demo/notes";
    let sent: [&[&[u8]]; 2] = [
        &[b"application/json;a=\xe9"],
        &[b"application/json", b"application/json"],
    ];
    for types in sent {
        for (accept, content_type) in [
            ("application/json", "application/problem+json"),
            ("text/html", "text/html; charset=utf-8"),
        ] {
            let answer = post_typed(&s, path, types, &[("accept", accept)], &note).await;
            assert_eq!(answer.status(), 400);
            assert_eq!(header(&answer, "content-type"), Some(content_type));
            assert_eq!(header(&answer, STAGED_HEADER), None);
            let body = answer.text().await.unwrap();
            assert!(body.contains("Content-Type"), "{body}");
        }
    }
    assert_eq!(s.dirty(), Vec::<String>::new());

    // A client that sends none is one the extension hears that from.
    let answer = post_typed(&s, "/x/notes/mirror", &[], &[], &note).await;
    assert_eq!(answer.status(), 200);
    assert_eq!(
        header(&answer, "content-type"),
        Some("application/octet-stream")
    );
}

#[tokio::test]
async fn bodies_redirects_cookies_and_binary_content_round_trip() {
    let s = Server::start(ext::host()).await;
    for (content_type, body) in [
        ("text/plain; charset=utf-8", "caf\u{e9}\r\n".as_bytes()),
        ("image/png", LOGO),
    ] {
        let answer = s
            .request(Method::POST, "/x/notes/mirror")
            .header("content-type", content_type)
            .body(body.to_vec())
            .send()
            .await
            .unwrap();
        assert_eq!(answer.status(), 200);
        assert_eq!(header(&answer, "content-type"), Some(content_type));
        assert_eq!(&answer.bytes().await.unwrap()[..], body);
    }

    let moved = s
        .get("/x/notes/moved?to=/x/notes/echo%3Fa%3Db", "*/*")
        .await;
    assert_eq!(moved.status(), 303);
    assert_eq!(header(&moved, "location"), Some("/x/notes/echo?a=b"));
    assert_eq!(moved.text().await.unwrap(), "");

    let answer = s
        .request(Method::GET, "/x/notes/echo?tag=a&tag=b%20c&tag=")
        .header("cookie", "other=1; notes_seen=a%20b; notes_seen=late")
        .header("cookie", "third=3")
        .send()
        .await
        .unwrap();
    assert_eq!(
        header(&answer, "set-cookie"),
        Some("notes_seen=a%20b%3Bc; Path=/x/notes; Max-Age=60; SameSite=Lax; HttpOnly")
    );
    let request = json_of(answer, 200).await["request"].clone();
    assert_eq!(request["cookies"], json!({ "notes_seen": "a b" }));
    assert_eq!(
        request["query"],
        json!([["tag", "a"], ["tag", "b c"], ["tag", ""]])
    );
    assert_eq!(request["mount"], "/x/notes");
    assert_eq!(request["body"], Value::Null);

    // The limit is the one every other route has.
    let answer = s
        .request(Method::POST, "/x/notes/mirror")
        .header("content-type", "text/plain")
        .body(vec![b'a'; 2 * 1024 * 1024 + 1])
        .send()
        .await
        .unwrap();
    assert_eq!(answer.status(), 413);
}

#[tokio::test]
async fn head_wrong_methods_and_options() {
    let s = Server::start(ext::host()).await;
    for path in ["/x/notes/echo", "/x/notes/app.js"] {
        let got = s.get(path, "*/*").await;
        let headers = got.headers().clone();
        let length = got.bytes().await.unwrap().len();
        let head = s.request(Method::HEAD, path).header("accept", "*/*");
        let head = head.send().await.unwrap();
        assert_eq!(head.status(), 200, "{path}");
        assert_eq!(head.headers()["content-type"], headers["content-type"]);
        assert_eq!(
            header(&head, "content-length"),
            Some(length.to_string().as_str())
        );
        assert_eq!(head.bytes().await.unwrap().len(), 0, "{path}");
    }
    for (method, path, allowed) in [
        (Method::POST, "/x/notes/echo", "GET, HEAD"),
        (Method::DELETE, "/x/notes/app.js", "GET, HEAD"),
        (Method::GET, "/x/notes/mirror", "POST"),
        (Method::OPTIONS, "/x/notes/mirror", "POST"),
    ] {
        let answer = s
            .request(method.clone(), path)
            .header("origin", "http://evil.example")
            .header("access-control-request-method", "POST")
            .header("content-type", "application/json");
        let answer = answer.send().await.unwrap();
        assert_eq!(answer.status(), 405, "{method} {path}");
        assert_eq!(header(&answer, "allow"), Some(allowed), "{method} {path}");
        let cors = |name: &str| name.starts_with("access-control-");
        assert!(
            !answer.headers().keys().any(|name| cors(name.as_str())),
            "{method} {path}"
        );
    }
}

#[tokio::test]
async fn an_asset_revalidates_with_its_etag() {
    let s = Server::start(ext::host()).await;
    let tag = header(&s.get("/x/notes/app.js", "*/*").await, "etag")
        .unwrap()
        .to_string();
    let other = header(&s.get("/x/notes/logo.png", "*/*").await, "etag")
        .unwrap()
        .to_string();
    assert_ne!(tag, other);
    let ask = |given: String| {
        s.request(Method::GET, "/x/notes/app.js")
            .header("if-none-match", given)
            .send()
    };
    for given in [tag.clone(), format!("{other}, W/{tag}"), "*".to_string()] {
        let answer = ask(given.clone()).await.unwrap();
        assert_eq!(answer.status(), 304, "{given}");
        assert_eq!(header(&answer, "etag"), Some(tag.as_str()));
        assert_eq!(answer.text().await.unwrap(), "");
    }
    assert_eq!(ask(other).await.unwrap().status(), 200);
}

#[tokio::test]
async fn an_unknown_path_is_a_404_in_each_representation() {
    let s = Server::start(ext::host()).await;
    for path in ["/x/notes/nothing", "/x/nobody/page", "/nowhere"] {
        for accept in ["application/json", "application/hal+json"] {
            let answer = s.get(path, accept).await;
            assert_eq!(
                header(&answer, "content-type"),
                Some("application/problem+json")
            );
            let body = json_of(answer, 404).await;
            assert!(body["detail"].as_str().unwrap().contains(path), "{body}");
        }
        let answer = s.get(path, "text/html").await;
        assert_eq!(answer.status(), 404);
        assert_eq!(
            header(&answer, "content-type"),
            Some("text/html; charset=utf-8")
        );
        assert!(answer.text().await.unwrap().contains(path));
    }
    // An undecodable segment is no path at all.
    assert_eq!(s.get("/x/notes/%ff", "*/*").await.status(), 400);
}

/// A host without the `web` extension — or any other mounted at the root —
/// serves the generic routes, and nothing where the project pages would be.
#[tokio::test]
async fn without_web_the_generic_routes_answer_and_resource_routes_do_not() {
    let s = Server::start(ext::host()).await;
    for path in [
        "/healthz",
        "/ops",
        "/ops/note.create",
        "/projects/demo/docs",
        "/projects/demo/docs/note",
        "/x/notes/app.js",
    ] {
        assert_eq!(s.get(path, "*/*").await.status(), 200, "{path}");
    }
    for path in [
        "/",
        "/projects",
        "/projects/demo/tasks",
        "/projects/demo/roadmaps",
        "/projects/demo/reviews",
        "/static/styles.css",
        "/favicon.ico",
    ] {
        assert_eq!(s.get(path, "text/html").await.status(), 404, "{path}");
    }
    let created = json!({ "slug": "t", "title": "T" });
    let answer = s.post("/projects/demo/tasks", &created).await;
    assert_eq!(answer.status(), 404);
    assert_eq!(s.dirty(), Vec::<String>::new());
}

/// The paths `html` links or loads from the server itself.
fn same_origin(html: &str) -> Vec<String> {
    ["href=\"/", "src=\"/"]
        .into_iter()
        .flat_map(|attribute| html.split(attribute).skip(1))
        .map(|rest| format!("/{}", rest.split('"').next().unwrap()))
        .collect()
}

/// Every link of the pages the server renders itself is one it answers,
/// whether or not an extension serves a home page.
#[tokio::test]
async fn generic_pages_link_only_served_urls() {
    let home = || {
        vec![Box::new(OnePage {
            name: "home",
            path: "/",
        }) as Box<dyn Extension>]
    };
    for (host, linked_home) in [
        (ext::host(), "/ops"),
        (ext::host_with(home).mount_at("home", "/"), "/"),
    ] {
        let s = Server::start(host).await;
        for note in [
            json!({ "slug": "n1", "title": "One" }),
            json!({ "slug": "n2", "title": "Two", "follows": "n1" }),
        ] {
            let answer = s.post("/x/notes/projects/demo/notes", &note).await;
            assert_eq!(answer.status(), 201);
        }
        for (path, status) in [
            ("/ops", 200),
            ("/ops/note.create", 200),
            ("/projects/demo/docs", 200),
            ("/projects/demo/docs/note", 200),
            ("/projects/demo/docs/note/n1", 200),
            ("/projects/demo/docs/section/n1/intro", 200),
            ("/nowhere", 404),
        ] {
            let page = s.get(path, "text/html").await;
            assert_eq!(page.status(), status, "{path}");
            let links = same_origin(&page.text().await.unwrap());
            assert!(links.iter().any(|link| link == linked_home), "{links:?}");
            for link in links {
                let answer = s.get(&link, "text/html").await;
                assert_eq!(answer.status(), 200, "{path} links {link}");
            }
        }
    }
}
