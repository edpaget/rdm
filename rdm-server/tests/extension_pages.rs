//! The pages extensions declare with a title, put in the layout the server's
//! embedder names, over a real listener. The layout here is a stand-in; the
//! project pages' own is tested with them.

mod support;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use rdm_host::ui::{LayoutAnswer, layout_answer_schema, layout_request_schema};
use rdm_host::{
    AdapterHints, ErrorClass, Extension, ExtensionError, Host, HttpBody, Manifest, OperationSpec,
    RouteMethod, RouteRequest, RouteResponse, RouteSpec, SetCookie,
};
use rdm_server::host::ServerHost;
use reqwest::Method;
use serde_json::{Value, json};
use support::ext;
use support::server::{Server, header};

/// What `ui.frame`, the stand-in layout, was asked for, and whether it
/// fails.
#[derive(Clone, Default)]
struct Frame {
    asked: Arc<Mutex<Vec<Value>>>,
    fails: bool,
}

impl Extension for Frame {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        Ok(Manifest {
            operations: vec![OperationSpec {
                name: "ui.frame".to_string(),
                summary: "Puts a page in a frame".to_string(),
                input: layout_request_schema(),
                output: layout_answer_schema(),
                mutates: false,
                hints: AdapterHints::default(),
                renders: Vec::new(),
                view: false,
            }],
            ..ext::manifest("ui")
        })
    }

    fn call(&mut self, _: &str, input: Value, _: &mut dyn Host) -> Result<Value, ExtensionError> {
        if self.fails {
            return Err(ExtensionError::new(
                "ui.broken",
                "no frame today",
                ErrorClass::Internal,
            ));
        }
        let html = format!("[{}]", input["content"].as_str().unwrap());
        self.asked.lock().unwrap().push(input);
        Ok(json!(LayoutAnswer { html }))
    }
}

/// An extension whose page at `/<name>` is titled and answers `answers`'
/// response of that name; `/plain` has the same answer as `/page` and no
/// title.
#[derive(Clone)]
struct Pages(BTreeMap<&'static str, RouteResponse>);

impl Extension for Pages {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        let route = |path: &str| {
            RouteSpec::new(RouteMethod::Get, path, "docs.page")
                .produces(&["text/html", "application/json"])
                .cookie("seen")
        };
        let titled = |path: &str| route(path).titled("A <page>");
        let mut routes: Vec<RouteSpec> = self
            .0
            .keys()
            .map(|name| titled(&format!("/{name}")))
            .collect();
        routes.push(titled("/projects/{project}/page"));
        routes.push(titled("/fails"));
        routes.push(route("/plain"));
        Ok(Manifest {
            operations: vec![OperationSpec {
                name: "docs.page".to_string(),
                summary: "A page".to_string(),
                input: rdm_host::http::request_schema(),
                output: rdm_host::http::response_schema(),
                mutates: false,
                hints: AdapterHints::default(),
                renders: Vec::new(),
                view: false,
            }],
            routes,
            ..ext::manifest("docs")
        })
    }

    fn call(&mut self, _: &str, input: Value, _: &mut dyn Host) -> Result<Value, ExtensionError> {
        let request: RouteRequest = serde_json::from_value(input).unwrap();
        let name = request.path.rsplit('/').next().unwrap();
        if name == "fails" {
            return Err(ExtensionError::new(
                "docs.broken",
                "no page today",
                ErrorClass::Conflict,
            ));
        }
        if request.media_type == "application/json" {
            return Ok(json!(
                RouteResponse::new(200).body("application/json", "{\"page\":1}")
            ));
        }
        let name = if name == "plain" { "page" } else { name };
        Ok(json!(self.0[name]))
    }
}

/// An HTML answer of `status` saying `text`.
fn html(status: u16, text: &str) -> RouteResponse {
    RouteResponse::new(status).body("text/html; charset=utf-8", text)
}

fn pages() -> Pages {
    let mut page = html(200, "<h1>Page é</h1>");
    for (name, value) in [
        ("cache-control", "max-age=5"),
        ("ETag", "\"1\""),
        ("last-modified", "Wed, 23 Dec 2026 00:00:00 GMT"),
        ("vary", "cookie"),
    ] {
        page.headers.insert(name.to_string(), value.to_string());
    }
    page.cookies.push(SetCookie {
        name: "seen".to_string(),
        value: "1".to_string(),
        max_age: None,
    });
    let mut redirect = html(302, "<p>moved</p>");
    redirect
        .headers
        .insert("location".to_string(), "/x/docs/page".to_string());
    let bytes = HttpBody::from_bytes(Some("text/html"), &[b'<', 0xff, b'>']);
    Pages(BTreeMap::from([
        ("page", page),
        ("missing", html(404, "<h1>No such page</h1>")),
        ("empty", RouteResponse::new(204)),
        ("moved", redirect),
        ("text", RouteResponse::new(200).body("text/plain", "plain")),
        (
            "bytes",
            RouteResponse {
                body: Some(bytes),
                ..RouteResponse::new(200)
            },
        ),
    ]))
}

/// The server's host of [`pages`] and `frame`, which is its layout.
fn host(frame: &Frame) -> ServerHost {
    let frame = frame.clone();
    ext::host_with(move || {
        vec![
            Box::new(pages()) as Box<dyn Extension>,
            Box::new(frame.clone()),
        ]
    })
    .layout("ui.frame")
}

#[tokio::test]
async fn a_titled_page_is_put_in_the_layout_whatever_its_status() {
    let frame = Frame::default();
    let s = Server::start(host(&frame)).await;
    for (path, status, content) in [
        ("/x/docs/page?q=1", 200, "<h1>Page é</h1>"),
        ("/x/docs/missing", 404, "<h1>No such page</h1>"),
        ("/x/docs/projects/demo/page", 200, "<h1>Page é</h1>"),
    ] {
        let page = s.get(path, "text/html").await;
        assert_eq!(page.status(), status, "{path}");
        assert_eq!(
            header(&page, "content-type"),
            Some("text/html; charset=utf-8")
        );
        assert_eq!(page.text().await.unwrap(), format!("[{content}]"));
    }
    let mut asked = std::mem::take(&mut *frame.asked.lock().unwrap());
    for request in &mut asked {
        let pages = request.as_object_mut().unwrap().remove("pages").unwrap();
        assert!(!pages["navigation"].as_array().unwrap().is_empty());
    }
    assert_eq!(
        asked,
        [
            json!({
                "title": "A <page>", "extension": "docs", "path": "/x/docs/page",
                "content": "<h1>Page é</h1>",
            }),
            json!({
                "title": "A <page>", "extension": "docs", "path": "/x/docs/missing",
                "content": "<h1>No such page</h1>",
            }),
            json!({
                "title": "A <page>", "extension": "docs", "path": "/x/docs/projects/demo/page",
                "content": "<h1>Page é</h1>", "project": "demo",
            }),
        ]
    );
}

#[tokio::test]
async fn what_is_no_html_page_passes_through() {
    let frame = Frame::default();
    let s = Server::start(host(&frame)).await;
    let get = |path: &'static str, accept: &'static str| s.get(path, accept);

    let data = get("/x/docs/page", "application/json").await;
    assert_eq!(data.status(), 200);
    assert_eq!(header(&data, "content-type"), Some("application/json"));
    assert_eq!(data.text().await.unwrap(), "{\"page\":1}");

    let moved = get("/x/docs/moved", "text/html").await;
    assert_eq!(moved.status(), 302);
    assert_eq!(header(&moved, "location"), Some("/x/docs/page"));
    assert_eq!(moved.text().await.unwrap(), "<p>moved</p>");

    let empty = get("/x/docs/empty", "text/html").await;
    assert_eq!(empty.status(), 204);
    assert_eq!(empty.text().await.unwrap(), "");

    let text = get("/x/docs/text", "text/html").await;
    assert_eq!(header(&text, "content-type"), Some("text/plain"));
    assert_eq!(text.text().await.unwrap(), "plain");

    let bytes = get("/x/docs/bytes", "text/html").await;
    assert_eq!(&bytes.bytes().await.unwrap()[..], [b'<', 0xff, b'>']);

    let plain = get("/x/docs/plain", "text/html").await;
    assert_eq!(header(&plain, "etag"), Some("\"1\""));
    assert_eq!(plain.text().await.unwrap(), "<h1>Page é</h1>");

    let failed = get("/x/docs/fails", "text/html").await;
    assert_eq!(failed.status(), 409);
    let failed = failed.text().await.unwrap();
    assert!(failed.contains("no page today"), "{failed}");

    assert_eq!(*frame.asked.lock().unwrap(), [] as [Value; 0]);
}

#[tokio::test]
async fn a_page_keeps_its_headers_but_not_its_validators() {
    let s = Server::start(host(&Frame::default())).await;
    let page = s.get("/x/docs/page", "text/html").await;
    assert_eq!(header(&page, "cache-control"), Some("max-age=5"));
    assert_eq!(header(&page, "vary"), Some("cookie"));
    assert_eq!(
        header(&page, "set-cookie"),
        Some("seen=1; Path=/x/docs; SameSite=Lax; HttpOnly")
    );
    assert_eq!(header(&page, "x-content-type-options"), Some("nosniff"));
    assert_eq!(header(&page, "etag"), None);
    assert_eq!(header(&page, "last-modified"), None);
    let length = page.bytes().await.unwrap().len().to_string();

    let head = s.request(Method::HEAD, "/x/docs/page");
    let head = head.header("accept", "text/html").send().await.unwrap();
    assert_eq!(head.status(), 200);
    assert_eq!(header(&head, "content-length"), Some(length.as_str()));
}

#[tokio::test]
async fn without_a_layout_that_answers_a_page_is_in_the_server_s_own_frame() {
    let failing = Frame {
        fails: true,
        ..Frame::default()
    };
    let none = ext::host_with(|| vec![Box::new(pages()) as Box<dyn Extension>]);
    let unknown = none.clone().layout("ui.frame");
    for host in [none, unknown, host(&failing)] {
        let s = Server::start(host).await;
        for (path, status, content) in [
            ("/x/docs/page", 200, "<h1>Page é</h1>"),
            ("/x/docs/missing", 404, "<h1>No such page</h1>"),
        ] {
            let page = s.get(path, "text/html").await;
            assert_eq!(page.status(), status, "{path}");
            assert_eq!(
                header(&page, "content-type"),
                Some("text/html; charset=utf-8")
            );
            let page = page.text().await.unwrap();
            assert!(page.contains(content), "{page}");
            assert!(
                page.contains("<title>A &#60;page&#62; - rdm</title>"),
                "{page}"
            );
            // Home is the operations page, on a server with none of its own.
            assert!(page.contains("<a href=\"/ops\">Home</a>"), "{page}");
            assert!(!page.contains("no frame today"), "{page}");
        }
    }
}
