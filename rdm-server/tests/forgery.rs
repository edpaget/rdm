//! The request-forgery layer, against a real bound listener: a loopback
//! server refuses a request whose `Host` is neither loopback nor allowed,
//! and every server refuses a cross-site form post.

mod support;

use std::net::SocketAddr;

use rdm_kernel::store::{RelPath, Store};
use rdm_server::router::CHANGESET_HEADER;
use rdm_server::state::AppState;
use rdm_store_fs::FsStore;
use reqwest::{Client, Method, StatusCode};
use serde_json::json;
use tempfile::TempDir;

/// The page of note `t`.
const NOTE: &str = "/x/notes/projects/demo/notes/t";

/// A plan repo with project `demo` and note `t`, served with
/// `loopback_only` as given, and a client that does not follow redirects.
async fn spawn(loopback_only: bool) -> (TempDir, SocketAddr, Client) {
    spawn_allowing(loopback_only, &[]).await
}

/// [`spawn`] with `allowed` as the allowed hosts.
async fn spawn_allowing(loopback_only: bool, allowed: &[&str]) -> (TempDir, SocketAddr, Client) {
    let dir = TempDir::new().unwrap();
    let mut store = FsStore::new(dir.path());
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "demo", "Demo Project").unwrap();
    let note = RelPath::new("projects/demo/notes/t.md").unwrap();
    let text = "---\ntitle: T\nstatus: open\n---\n".to_string();
    Store::write(&mut store, &note, text).unwrap();
    Store::commit(&mut store).unwrap();
    let state = AppState {
        host: support::host(),
        plan_root: dir.path().to_path_buf(),
        loopback_only,
        allowed_hosts: allowed.iter().map(|host| host.parse().unwrap()).collect(),
        changeset: Some("server-cs".to_string()),
        ..Default::default()
    };
    let app = rdm_server::router::build_router(state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    let client = Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();
    (dir, addr, client)
}

/// The status of a `method` of `path` with `Host: host`.
async fn ask(
    client: &Client,
    addr: SocketAddr,
    method: Method,
    path: &str,
    host: &str,
) -> StatusCode {
    let request = client
        .request(method, format!("http://{addr}{path}"))
        .header("host", host);
    request.send().await.unwrap().status()
}

/// `PATCH` of note `t` with `headers`.
async fn patch(client: &Client, addr: SocketAddr, headers: &[(&str, &str)]) -> StatusCode {
    let mut request = client
        .patch(format!("http://{addr}{NOTE}"))
        .header("accept", "application/hal+json")
        .json(&json!({ "title": "High" }));
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    request.send().await.unwrap().status()
}

/// A form that answers with a redirect, posted with `headers`.
async fn form(client: &Client, addr: SocketAddr, headers: &[(&str, &str)]) -> StatusCode {
    let mut request = client
        .post(format!("http://{addr}/x/notes/moved"))
        .header("content-type", "application/x-www-form-urlencoded")
        .body("target=note%2Ft&author=ed");
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    request.send().await.unwrap().status()
}

#[tokio::test]
async fn a_foreign_host_is_refused_while_bound_to_loopback() {
    let (_dir, addr, client) = spawn(true).await;
    assert_eq!(
        patch(&client, addr, &[("host", "evil.example")]).await,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        form(&client, addr, &[("host", "evil.example")]).await,
        StatusCode::FORBIDDEN
    );
}

#[tokio::test]
async fn a_foreign_host_reads_nothing_while_bound_to_loopback() {
    let (_dir, addr, client) = spawn(true).await;
    for path in [
        "/healthz",
        "/ops",
        "/ops/note.create",
        "/projects/demo/docs",
        "/projects/demo/docs/note",
        NOTE,
        "/x/notes/app.js",
        "/no/such/route",
    ] {
        for method in [Method::GET, Method::HEAD] {
            let request = client
                .request(method.clone(), format!("http://{addr}{path}"))
                .header("host", "evil.example")
                .header("accept", "text/html");
            let response = request.send().await.unwrap();
            assert_eq!(response.status(), StatusCode::FORBIDDEN, "{method} {path}");
            assert_eq!(response.headers().get(CHANGESET_HEADER), None, "{path}");
            if method == Method::GET {
                assert_eq!(
                    response.headers().get("content-type").unwrap(),
                    "application/problem+json",
                    "{path}"
                );
                let body = response.text().await.unwrap();
                assert!(!body.contains("Demo Project"), "{path}: {body}");
            }
        }
    }
}

#[tokio::test]
async fn every_method_is_answered_for_a_loopback_host_on_any_port() {
    let (_dir, addr, client) = spawn(true).await;
    for host in [
        "localhost",
        "localhost:4123",
        "127.0.0.1",
        "127.0.0.1:4123",
        "[::1]",
        "[::1]:4123",
    ] {
        for (method, status) in [
            (Method::GET, StatusCode::OK),
            (Method::HEAD, StatusCode::OK),
            (Method::OPTIONS, StatusCode::METHOD_NOT_ALLOWED),
        ] {
            let got = ask(&client, addr, method.clone(), NOTE, host).await;
            assert_eq!(got, status, "{method} {host}");
        }
        assert_eq!(
            form(&client, addr, &[("host", host)]).await,
            StatusCode::SEE_OTHER,
            "{host}"
        );
        assert_eq!(
            patch(&client, addr, &[("host", host)]).await,
            StatusCode::OK,
            "{host}"
        );
    }
}

#[tokio::test]
async fn an_allowed_host_reads_and_writes_and_others_do_not() {
    let (_dir, addr, client) = spawn_allowing(true, &["rdm.example"]).await;
    for host in ["rdm.example", "rdm.example:8443"] {
        let origin = format!("https://{host}");
        assert_eq!(
            ask(&client, addr, Method::GET, NOTE, host).await,
            StatusCode::OK,
            "{host}"
        );
        assert_eq!(
            patch(&client, addr, &[("host", host), ("origin", &origin)]).await,
            StatusCode::OK,
            "{host}"
        );
        assert_eq!(
            form(&client, addr, &[("host", host), ("origin", &origin)]).await,
            StatusCode::SEE_OTHER,
            "{host}"
        );
    }
    assert_eq!(
        ask(&client, addr, Method::GET, NOTE, "evil.example").await,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        patch(&client, addr, &[("host", "evil.example")]).await,
        StatusCode::FORBIDDEN
    );
}

#[tokio::test]
async fn a_cross_site_form_post_to_an_allowed_host_is_refused() {
    let (_dir, addr, client) = spawn_allowing(true, &["rdm.example", "other.example"]).await;
    for from in [
        ("origin", "http://evil.example"),
        ("sec-fetch-site", "cross-site"),
        // An allowed host is no trusted origin for another.
        ("origin", "http://other.example"),
    ] {
        assert_eq!(
            form(&client, addr, &[("host", "rdm.example"), from]).await,
            StatusCode::FORBIDDEN,
            "{from:?}"
        );
    }
}

#[tokio::test]
async fn a_cross_site_form_post_is_refused() {
    let (_dir, addr, client) = spawn(true).await;
    assert_eq!(
        form(&client, addr, &[("origin", "http://evil.example")]).await,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        form(&client, addr, &[("sec-fetch-site", "cross-site")]).await,
        StatusCode::FORBIDDEN
    );
}

#[tokio::test]
async fn the_same_requests_from_a_loopback_origin_succeed() {
    let (_dir, addr, client) = spawn(true).await;
    let host = format!("127.0.0.1:{}", addr.port());
    let origin = format!("http://{host}");
    assert_eq!(
        patch(&client, addr, &[("host", &host), ("origin", &origin)]).await,
        StatusCode::OK
    );
    assert_eq!(
        form(&client, addr, &[("host", &host), ("origin", &origin)]).await,
        StatusCode::SEE_OTHER
    );
    assert_eq!(
        form(
            &client,
            addr,
            &[("host", &host), ("sec-fetch-site", "same-origin")]
        )
        .await,
        StatusCode::SEE_OTHER
    );
}

#[tokio::test]
async fn off_loopback_a_foreign_host_passes_but_a_cross_site_form_does_not() {
    for allowed in [&[][..], &["rdm.example"]] {
        let (_dir, addr, client) = spawn_allowing(false, allowed).await;
        assert_eq!(
            ask(&client, addr, Method::GET, NOTE, "evil.example").await,
            StatusCode::OK,
            "{allowed:?}"
        );
        assert_eq!(
            patch(&client, addr, &[("host", "evil.example")]).await,
            StatusCode::OK,
            "{allowed:?}"
        );
        assert_eq!(
            form(
                &client,
                addr,
                &[("host", "rdm.example"), ("origin", "http://evil.example")]
            )
            .await,
            StatusCode::FORBIDDEN,
            "{allowed:?}"
        );
    }
}
