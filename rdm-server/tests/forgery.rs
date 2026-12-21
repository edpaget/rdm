//! The request-forgery layer, against a real bound listener: a loopback
//! server refuses an unsafe request whose `Host` is not loopback, and every
//! server refuses a cross-site form post.

mod support;

use std::net::SocketAddr;

use rdm_extkit::test_support::seed::{SeedTask, seed_task};
use rdm_server::state::AppState;
use rdm_store_fs::FsStore;
use reqwest::{Client, StatusCode};
use serde_json::json;
use tempfile::TempDir;

/// A plan repo with project `demo` and task `t`, served with
/// `loopback_only` as given, and a client that does not follow redirects.
async fn spawn(loopback_only: bool) -> (TempDir, SocketAddr, Client) {
    let dir = TempDir::new().unwrap();
    let mut store = FsStore::new(dir.path());
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "demo", "Demo Project").unwrap();
    seed_task(
        &mut store,
        SeedTask {
            project: "demo",
            slug: "t",
            title: "T",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_kernel::store::Store::commit(&mut store).unwrap();
    let state = AppState {
        host: support::host(),
        plan_root: dir.path().to_path_buf(),
        loopback_only,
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

/// `PATCH /projects/demo/tasks/t` with `headers`.
async fn patch(client: &Client, addr: SocketAddr, headers: &[(&str, &str)]) -> StatusCode {
    let mut request = client
        .patch(format!("http://{addr}/projects/demo/tasks/t"))
        .header("accept", "application/hal+json")
        .json(&json!({ "priority": "high" }));
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    request.send().await.unwrap().status()
}

/// The review-start form, posted with `headers`.
async fn form(client: &Client, addr: SocketAddr, headers: &[(&str, &str)]) -> StatusCode {
    let mut request = client
        .post(format!("http://{addr}/projects/demo/reviews/form"))
        .header("content-type", "application/x-www-form-urlencoded")
        .body("target=task%2Ft&author=ed");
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
    let (_dir, addr, client) = spawn(false).await;
    assert_eq!(
        patch(&client, addr, &[("host", "evil.example")]).await,
        StatusCode::OK
    );
    assert_eq!(
        form(
            &client,
            addr,
            &[("host", "rdm.example"), ("origin", "http://evil.example")]
        )
        .await,
        StatusCode::FORBIDDEN
    );
}
