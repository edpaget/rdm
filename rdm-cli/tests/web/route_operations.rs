//! The HTML and HAL routes answer from the host's operations: a roadmap's
//! status is the one `roadmap.show` computes, and the list pages count
//! open reviews through `review.counts`.
//!
//! The server runs over a real git-backed plan repo, seeded through `/ops`.

use crate::support;

use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;

use rdm_kernel::session::SessionId;
use rdm_kernel::store::{Store, VersionedStore};
use rdm_server::state::AppState;
use rdm_store_git::GitStore;
use reqwest::Client;
use serde_json::{Value, json};
use tempfile::TempDir;

/// A committed git plan repo with project `demo`, and a server over it
/// pinned to its own changeset.
async fn spawn() -> (TempDir, SocketAddr, Client) {
    let dir = TempDir::new().unwrap();
    let mut store = GitStore::init(dir.path()).unwrap();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "demo", "Demo").unwrap();
    Store::commit(&mut store).unwrap();
    store.commit_whole_tree("seed").unwrap();

    let state = AppState {
        host: support::host(),
        plan_root: dir.path().to_path_buf(),
        loopback_only: false,
        ..Default::default()
    }
    .with_store_factory(Arc::new(
        |root: &Path,
         changeset: Option<&SessionId>,
         kinds: &'static rdm_kernel::kind::KindRegistry| {
            let store = GitStore::new(root)
                .expect("temp dir must be a git repo")
                .with_kinds(kinds);
            Box::new(match changeset {
                Some(id) => store.with_session_id(id.clone()),
                None => store,
            }) as Box<dyn VersionedStore + Send + Sync>
        },
    ))
    .with_resolved_changeset(Some("route-operations".to_string()));

    let app = rdm_server::router::build_router(state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    (dir, addr, Client::new())
}

/// `POST /ops/{op}` of `input`, as actor `ed`: the output, after asserting
/// success.
async fn op(client: &Client, addr: SocketAddr, op: &str, input: Value) -> Value {
    let resp = client
        .post(format!("http://{addr}/ops/{op}"))
        .header("x-rdm-actor", "ed")
        .json(&input)
        .send()
        .await
        .unwrap();
    let status = resp.status();
    let body: Value = resp.json().await.unwrap();
    assert_eq!(status, 200, "{op}: {body}");
    body["output"].clone()
}

/// `GET path` as `accept`: the body text, after asserting a 200.
async fn get(client: &Client, addr: SocketAddr, path: &str, accept: &str) -> String {
    let resp = client
        .get(format!("http://{addr}{path}"))
        .header("accept", accept)
        .send()
        .await
        .unwrap();
    let status = resp.status();
    let text = resp.text().await.unwrap();
    assert_eq!(status, 200, "{path}: {text}");
    text
}

/// `GET path` as HAL+JSON.
async fn get_hal(client: &Client, addr: SocketAddr, path: &str) -> Value {
    serde_json::from_str(&get(client, addr, path, "application/hal+json").await).unwrap()
}

#[tokio::test]
async fn roadmap_list_and_detail_report_the_computed_status() {
    let (_dir, addr, client) = spawn().await;
    op(
        &client,
        addr,
        "roadmap.create",
        json!({ "project": "demo", "slug": "r", "title": "R" }),
    )
    .await;
    for slug in ["one", "two"] {
        op(
            &client,
            addr,
            "phase.create",
            json!({ "project": "demo", "roadmap": "r", "slug": slug, "title": slug }),
        )
        .await;
    }
    op(
        &client,
        addr,
        "phase.update",
        json!({ "project": "demo", "roadmap": "r", "stem": "phase-1-one", "status": "done" }),
    )
    .await;

    let computed = op(
        &client,
        addr,
        "roadmap.show",
        json!({ "project": "demo", "slug": "r" }),
    )
    .await["status"]
        .clone();
    assert_eq!(computed, "in-progress");

    let list = get_hal(&client, addr, "/projects/demo/roadmaps").await;
    let listed = &list["_embedded"]["roadmaps"][0];
    assert_eq!(listed["slug"], "r", "{list}");
    assert_eq!(listed["status"], computed, "{list}");
    let detail = get_hal(&client, addr, "/projects/demo/roadmaps/r").await;
    assert_eq!(detail["status"], computed, "{detail}");

    let page = get(&client, addr, "/projects/demo/roadmaps/r", "text/html").await;
    assert!(page.contains("badge-in-progress"), "{page}");
    let page = get(&client, addr, "/projects/demo/roadmaps", "text/html").await;
    assert!(page.contains("badge-in-progress"), "{page}");
}

#[tokio::test]
async fn list_pages_show_open_review_counts() {
    let (_dir, addr, client) = spawn().await;
    op(
        &client,
        addr,
        "roadmap.create",
        json!({ "project": "demo", "slug": "r", "title": "R" }),
    )
    .await;
    op(
        &client,
        addr,
        "task.create",
        json!({ "project": "demo", "slug": "t", "title": "T" }),
    )
    .await;
    op(&client, addr, "repo.commit", json!({ "message": "items" })).await;
    for on in ["roadmap/r", "task/t"] {
        let review = op(
            &client,
            addr,
            "review.start",
            json!({ "project": "demo", "on": on }),
        )
        .await;
        let id = review["id"].as_str().unwrap().to_string();
        for body in ["First.", "Second."] {
            op(
                &client,
                addr,
                "review.comment",
                json!({ "project": "demo", "review_id": id, "body": body }),
            )
            .await;
        }
        op(
            &client,
            addr,
            "review.submit",
            json!({ "project": "demo", "review_id": id, "verdict": "request-changes" }),
        )
        .await;
    }

    let page = get(&client, addr, "/projects/demo/roadmaps", "text/html").await;
    assert!(
        page.contains(r#"<a href="/projects/demo/roadmaps/r#reviews">1 open (2 comments)</a>"#),
        "{page}"
    );
    let page = get(&client, addr, "/projects/demo/tasks", "text/html").await;
    assert!(
        page.contains(r#"<a href="/projects/demo/tasks/t#reviews">1 open (2 comments)</a>"#),
        "{page}"
    );
}

/// `POST path` of the url-encoded `form` as `accept`, following no
/// redirect: the response.
async fn post_form(addr: SocketAddr, path: &str, form: &str, accept: &str) -> reqwest::Response {
    Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap()
        .post(format!("http://{addr}{path}"))
        .header("accept", accept)
        .header("content-type", "application/x-www-form-urlencoded")
        .body(form.to_string())
        .send()
        .await
        .unwrap()
}

/// Task `t` with body `body`, committed, and a draft review of it by `ed`:
/// the review's id.
async fn draft_on_task(client: &Client, addr: SocketAddr, body: &str) -> String {
    op(
        client,
        addr,
        "task.create",
        json!({ "project": "demo", "slug": "t", "title": "T", "body": body }),
    )
    .await;
    op(client, addr, "repo.commit", json!({ "message": "task" })).await;
    let review = op(
        client,
        addr,
        "review.start",
        json!({ "project": "demo", "on": "task/t", "author": "ed" }),
    )
    .await;
    review["id"].as_str().unwrap().to_string()
}

/// Review `id`, as `review.show` gives it.
async fn show(client: &Client, addr: SocketAddr, id: &str) -> Value {
    op(
        client,
        addr,
        "review.show",
        json!({ "project": "demo", "review_id": id }),
    )
    .await
}

#[tokio::test]
async fn a_comment_posted_with_an_anchor_stores_it() {
    let (_dir, addr, client) = spawn().await;
    let id = draft_on_task(&client, addr, "Before the change.").await;
    let resp = client
        .post(format!("http://{addr}/projects/demo/reviews/{id}/comments"))
        .json(&json!({
            "body": "Why?",
            "anchor": {
                "anchor_type": "text-quote",
                "quote": "Before",
                "prefix": "",
                "suffix": " the change.",
            },
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 201);
    assert_eq!(
        resp.headers()["location"],
        format!("/projects/demo/reviews/{id}/comments/1").as_str()
    );
    let review = show(&client, addr, &id).await;
    let comment = &review["comments"][0];
    assert_eq!(comment["body"], "Why?", "{review}");
    assert_eq!(comment["anchor"]["quote"], "Before", "{review}");
    assert_eq!(comment["resolution"]["state"], "resolved", "{review}");
}

#[tokio::test]
async fn patching_a_draft_comment_edits_it_and_the_edit_form_keeps_an_unchanged_scope() {
    let (_dir, addr, client) = spawn().await;
    op(
        &client,
        addr,
        "roadmap.create",
        json!({ "project": "demo", "slug": "r", "title": "R" }),
    )
    .await;
    let phase = op(
        &client,
        addr,
        "phase.create",
        json!({ "project": "demo", "roadmap": "r", "slug": "one", "title": "One" }),
    )
    .await;
    let stem = phase["stem"].as_str().unwrap().to_string();
    op(
        &client,
        addr,
        "repo.commit",
        json!({ "message": "roadmap" }),
    )
    .await;
    let review = op(
        &client,
        addr,
        "review.start",
        json!({ "project": "demo", "on": "roadmap/r", "author": "ed" }),
    )
    .await;
    let id = review["id"].as_str().unwrap().to_string();
    let resp = client
        .post(format!("http://{addr}/projects/demo/reviews/{id}/comments"))
        .json(&json!({ "body": "Scoped.", "doc": { "kind": "phase", "stem": stem } }))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 201);

    let resp = client
        .patch(format!(
            "http://{addr}/projects/demo/reviews/{id}/comments/1"
        ))
        .json(&json!({ "body": "Edited." }))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let patched: Value = resp.json().await.unwrap();
    assert_eq!(patched["comments"][0]["body"], "Edited.", "{patched}");
    assert_eq!(
        patched["comments"][0]["doc"]["stem"],
        stem.as_str(),
        "{patched}"
    );

    let resp = post_form(
        addr,
        &format!("/projects/demo/reviews/{id}/form/comments/1/edit"),
        &format!("body=Again.&doc_stem={stem}"),
        "text/html",
    )
    .await;
    assert_eq!(resp.status(), 303);
    let location = resp.headers()["location"].to_str().unwrap().to_string();
    assert!(!location.contains("draft_error"), "{location}");
    let review = show(&client, addr, &id).await;
    assert_eq!(review["comments"][0]["body"], "Again.", "{review}");
    assert_eq!(
        review["comments"][0]["doc"]["stem"],
        stem.as_str(),
        "{review}"
    );

    let resp = post_form(
        addr,
        &format!("/projects/demo/reviews/{id}/form/comments/1/edit"),
        "body=Whole.&doc_stem=",
        "text/html",
    )
    .await;
    assert_eq!(resp.status(), 303);
    let review = show(&client, addr, &id).await;
    assert!(review["comments"][0]["doc"].is_null(), "{review}");
}

#[tokio::test]
async fn the_remove_form_removes_a_draft_comment() {
    let (_dir, addr, client) = spawn().await;
    let id = draft_on_task(&client, addr, "Body.").await;
    op(
        &client,
        addr,
        "review.add-comment",
        json!({ "project": "demo", "review_id": id, "body": "Gone soon." }),
    )
    .await;
    let resp = post_form(
        addr,
        &format!("/projects/demo/reviews/{id}/form/comments/1/remove"),
        "",
        "text/html",
    )
    .await;
    assert_eq!(resp.status(), 303);
    assert_eq!(
        resp.headers()["location"],
        "/projects/demo/tasks/t#review-draft"
    );
    assert_eq!(show(&client, addr, &id).await["comments"], json!([]));
}

#[tokio::test]
async fn the_anchor_form_anchors_a_verified_selection_and_quotes_an_unverified_one() {
    let (_dir, addr, client) = spawn().await;
    let id = draft_on_task(&client, addr, "Before the change.").await;
    let path = format!("/projects/demo/reviews/{id}/form/comments/anchor");

    let resp = post_form(
        addr,
        &path,
        "body=Why%3F&doc_stem=&sel_start=0&sel_end=6&rendered_text=Before",
        "application/json",
    )
    .await;
    assert_eq!(resp.status(), 200);
    let answer: Value = resp.json().await.unwrap();
    assert_eq!(answer["outcome"], "anchored", "{answer}");
    assert!(answer["panel_html"].is_string(), "{answer}");

    let resp = post_form(
        addr,
        &path,
        "body=And%3F&doc_stem=&sel_start=0&sel_end=6&rendered_text=Nothing+alike",
        "application/json",
    )
    .await;
    assert_eq!(resp.status(), 200);
    let answer: Value = resp.json().await.unwrap();
    assert_eq!(answer["outcome"], "fallback", "{answer}");

    let review = show(&client, addr, &id).await;
    let comments = review["comments"].as_array().unwrap();
    assert_eq!(comments[0]["anchor"]["quote"], "Before", "{review}");
    assert_eq!(comments[0]["body"], "Why?", "{review}");
    assert!(comments[1]["anchor"].is_null(), "{review}");
    let fallback = comments[1]["body"].as_str().unwrap();
    assert!(fallback.starts_with("> Nothing alike\n"), "{fallback}");
    assert!(fallback.ends_with("And?"), "{fallback}");
}

/// `git args` in `dir`, isolated from the caller's git environment: its
/// trimmed stdout, after asserting success.
fn git(dir: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .args(args)
        .current_dir(dir)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .env("GIT_AUTHOR_NAME", "Fixture")
        .env("GIT_AUTHOR_EMAIL", "fixture@example.com")
        .env("GIT_COMMITTER_NAME", "Fixture")
        .env("GIT_COMMITTER_EMAIL", "fixture@example.com")
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {out:?}");
    String::from_utf8(out.stdout).unwrap().trim().to_string()
}

/// A source repository whose `topic` branch carries one commit over
/// `main`, configured as project `demo`'s `source.repo` in the plan repo at
/// `plan`: the repository and the topic's head.
fn attach_source(plan: &Path) -> (TempDir, String) {
    let source = TempDir::new().unwrap();
    git(source.path(), &["init", "-b", "main"]);
    std::fs::write(source.path().join("lib.rs"), "fn one() {}\n").unwrap();
    git(source.path(), &["add", "."]);
    git(source.path(), &["commit", "-m", "base"]);
    git(source.path(), &["checkout", "-b", "topic"]);
    std::fs::write(source.path().join("lib.rs"), "fn two() {}\n").unwrap();
    git(source.path(), &["commit", "-am", "the change"]);
    let head = git(source.path(), &["rev-parse", "HEAD"]);
    let project = plan.join("projects/demo/project.md");
    let content = std::fs::read_to_string(&project).unwrap();
    let rest = content.strip_prefix("---\n").unwrap();
    let end = rest.find("\n---").unwrap();
    let (frontmatter, tail) = rest.split_at(end);
    std::fs::write(
        &project,
        format!(
            "---\n{frontmatter}\nsource:\n  repo: \"{}\"{tail}",
            source.path().display()
        ),
    )
    .unwrap();
    (source, head)
}

#[tokio::test]
async fn a_task_page_shows_a_change_review_of_its_plan() {
    let (dir, addr, client) = spawn().await;
    let (_source, head) = attach_source(dir.path());
    op(
        &client,
        addr,
        "task.create",
        json!({ "project": "demo", "slug": "t", "title": "T" }),
    )
    .await;
    op(
        &client,
        addr,
        "plan.create",
        json!({ "project": "demo", "slug": "p", "title": "P", "implements": "task/t" }),
    )
    .await;
    op(&client, addr, "repo.commit", json!({ "message": "plan" })).await;
    let review = op(
        &client,
        addr,
        "review.start",
        json!({
            "project": "demo",
            "on": format!("change/{head}"),
            "author": "ed",
            "implements": "plan/p",
            "body": "Change summary.",
        }),
    )
    .await;
    let id = review["id"].as_str().unwrap().to_string();
    op(
        &client,
        addr,
        "review.add-comment",
        json!({ "project": "demo", "review_id": id, "body": "A finding." }),
    )
    .await;
    op(
        &client,
        addr,
        "review.submit",
        json!({ "project": "demo", "review_id": id, "verdict": "comment" }),
    )
    .await;

    let page = get(&client, addr, "/projects/demo/tasks/t", "text/html").await;
    assert!(page.contains(&format!("id=\"review-{id}\"")), "{page}");
    assert!(page.contains("Change summary."), "{page}");
    assert!(page.contains("A finding."), "{page}");
}

#[tokio::test]
async fn a_task_page_links_an_rdm_link_with_its_targets_status() {
    let (_dir, addr, client) = spawn().await;
    op(
        &client,
        addr,
        "task.create",
        json!({ "project": "demo", "slug": "b", "title": "B" }),
    )
    .await;
    op(
        &client,
        addr,
        "task.update",
        json!({ "project": "demo", "slug": "b", "status": "in-progress" }),
    )
    .await;
    op(
        &client,
        addr,
        "task.create",
        json!({ "project": "demo", "slug": "a", "title": "A", "body": "See [b](rdm:task/b)." }),
    )
    .await;

    let page = get(&client, addr, "/projects/demo/tasks/a", "text/html").await;
    let anchor = page
        .split("<a ")
        .find(|a| a.contains("href=\"/projects/demo/tasks/b\""))
        .unwrap_or_else(|| panic!("no link to b: {page}"));
    assert!(
        anchor.contains("rdm-link-item rdm-status-in-progress"),
        "{anchor}"
    );

    // A relation holding one link is that link itself, HAL's shorthand.
    let hal = get_hal(&client, addr, "/projects/demo/tasks/a").await;
    assert_eq!(
        hal["_links"]["rdm:link"]["href"], "/projects/demo/tasks/b",
        "{hal}"
    );
    assert_eq!(hal["_embedded"]["links"][0]["uri"], "rdm:task/b", "{hal}");
    let backlinks = get_hal(&client, addr, "/projects/demo/tasks/b").await;
    assert_eq!(
        backlinks["_links"]["rdm:backlink"]["href"], "/projects/demo/tasks/a",
        "{backlinks}"
    );
}

#[tokio::test]
async fn annotations_without_a_source_report_the_note() {
    let (_dir, addr, client) = spawn().await;
    let hal = get_hal(
        &client,
        addr,
        "/projects/demo/annotations?target=rdm:src/src/lib.rs",
    )
    .await;
    assert_eq!(hal["target"], "src/src/lib.rs", "{hal}");
    assert!(hal["source_verification_skipped"].is_string(), "{hal}");
    assert!(hal["_embedded"]["annotations"].is_null(), "{hal}");

    let page = get(
        &client,
        addr,
        "/projects/demo/annotations?target=rdm:src/src/lib.rs",
        "text/html",
    )
    .await;
    let note = hal["source_verification_skipped"]
        .as_str()
        .unwrap()
        .replace('\'', "&#39;");
    assert!(page.contains(&note), "{page}");
}
