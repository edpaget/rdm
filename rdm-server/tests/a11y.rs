use std::net::SocketAddr;

use rdm_core::model::{PhaseStatus, Priority};
use rdm_store_fs::FsStore;
use reqwest::Client;
use tempfile::TempDir;

/// Spawn a real TCP server with seeded data for a11y tests.
async fn spawn_server() -> (TempDir, SocketAddr, Client) {
    let dir = TempDir::new().unwrap();
    let mut store = FsStore::new(dir.path());
    rdm_core::ops::init::init(&mut store).unwrap();

    rdm_core::ops::project::create_project(&mut store, "demo", "Demo Project").unwrap();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "demo",
            slug: "api",
            title: "API Roadmap",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
            project: "demo",
            roadmap: "api",
            slug: "design",
            title: "Design Phase",
            number: Some(1),
            body: Some("Details."),
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
            project: "demo",
            roadmap: "api",
            slug: "build",
            title: "Build Phase",
            number: Some(2),
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::phase::update_phase(
        &mut store,
        "demo",
        "api",
        "phase-1-design",
        Some(PhaseStatus::Done),
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    seed_task(
        &mut store,
        SeedTask {
            project: "demo",
            slug: "bug-1",
            title: "Fix Bug One",
            priority: Priority::High,
            tags: Some(vec!["bug".to_string()]),
            body: Some("Bug body."),
        },
    )
    .unwrap();

    let state = rdm_server::state::AppState {
        plan_root: dir.path().to_path_buf(),
        quick_filters: Vec::new(),
        ..Default::default()
    };
    let app = rdm_server::router::build_router(state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();

    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    let client = Client::new();
    (dir, addr, client)
}

fn url(addr: SocketAddr, path: &str) -> String {
    format!("http://{addr}{path}")
}

/// Fetch an HTML page and return its body text.
async fn fetch_html(client: &Client, addr: SocketAddr, path: &str) -> String {
    let resp = client
        .get(url(addr, path))
        .header("accept", "text/html")
        .send()
        .await
        .unwrap();
    resp.text().await.unwrap()
}

/// Assert common structural a11y properties on an HTML page.
fn assert_a11y_structure(html: &str, page_label: &str) {
    // DOCTYPE and lang attribute
    assert!(
        html.contains("<!DOCTYPE html>"),
        "{page_label}: missing <!DOCTYPE html>"
    );
    assert!(
        html.contains("<html lang=\"en\">"),
        "{page_label}: missing <html lang=\"en\">"
    );

    // Exactly one <main with id="main-content"
    let main_count = html.matches("<main").count();
    assert_eq!(
        main_count, 1,
        "{page_label}: expected exactly one <main>, found {main_count}"
    );
    assert!(
        html.contains("id=\"main-content\""),
        "{page_label}: <main> missing id=\"main-content\""
    );

    // Skip link near the top
    assert!(
        html.contains("<a href=\"#main-content\""),
        "{page_label}: missing skip link to #main-content"
    );
    // Skip link should appear before <main
    let skip_pos = html
        .find("<a href=\"#main-content\"")
        .expect("{page_label}: no skip link");
    let main_pos = html.find("<main").expect("{page_label}: no <main>");
    assert!(
        skip_pos < main_pos,
        "{page_label}: skip link should appear before <main>"
    );

    // Breadcrumb nav with <ol>
    assert!(
        html.contains("<nav aria-label=\"Breadcrumb\">"),
        "{page_label}: missing <nav aria-label=\"Breadcrumb\">"
    );
    assert!(
        html.contains("<ol"),
        "{page_label}: breadcrumb nav missing <ol>"
    );

    // Exactly one <h1
    let h1_count = html.matches("<h1").count();
    assert_eq!(
        h1_count, 1,
        "{page_label}: expected exactly one <h1>, found {h1_count}"
    );

    // All <th> have scope= (skip <thead> which also starts with "<th")
    for (i, _) in html.match_indices("<th") {
        // Find the end of this opening tag
        let tag_end = html[i..].find('>').map(|j| i + j).unwrap();
        let tag = &html[i..=tag_end];
        // Skip non-<th> tags like <thead>
        if tag.starts_with("<thead") {
            continue;
        }
        assert!(
            tag.contains("scope="),
            "{page_label}: <th> without scope= attribute: {tag}"
        );
    }

    // aria-current="page" present in breadcrumb
    assert!(
        html.contains("aria-current=\"page\""),
        "{page_label}: missing aria-current=\"page\" in breadcrumb"
    );
}

/// Pages to test for a11y structure.
const A11Y_PAGES: &[(&str, &str)] = &[
    ("/", "root"),
    ("/projects", "projects"),
    ("/projects/demo/roadmaps", "roadmaps"),
    ("/projects/demo/roadmaps/api", "roadmap detail"),
    (
        "/projects/demo/roadmaps/api/phases/phase-1-design",
        "phase detail",
    ),
    ("/projects/demo/tasks", "task list"),
    ("/projects/demo/tasks/bug-1", "task detail"),
];

#[tokio::test]
async fn all_pages_have_correct_a11y_structure() {
    let (_dir, addr, client) = spawn_server().await;

    for (path, label) in A11Y_PAGES {
        let html = fetch_html(&client, addr, path).await;
        assert_a11y_structure(&html, label);
    }
}

#[tokio::test]
async fn error_page_has_a11y_structure() {
    let (_dir, addr, client) = spawn_server().await;
    let html = fetch_html(&client, addr, "/projects/nonexistent/roadmaps").await;
    assert_a11y_structure(&html, "error page (404)");
}

/// A task [`seed_task`] writes. `priority` defaults to medium, `tags` to
/// none and `body` to empty.
#[derive(Debug, Clone)]
struct SeedTask<'a> {
    project: &'a str,
    slug: &'a str,
    title: &'a str,
    priority: rdm_core::model::Priority,
    tags: Option<Vec<String>>,
    body: Option<&'a str>,
}

impl Default for SeedTask<'_> {
    fn default() -> Self {
        SeedTask {
            project: "",
            slug: "",
            title: "",
            priority: rdm_core::model::Priority::Medium,
            tags: None,
            body: None,
        }
    }
}

/// Writes `req` as an open task created today, straight through the task
/// kind's typed view: the task operations live in the tasks extension.
fn seed_task(
    store: &mut impl rdm_core::store::Store,
    req: SeedTask<'_>,
) -> rdm_core::error::Result<rdm_core::document::Document<rdm_core::model::Task>> {
    let doc = rdm_core::document::Document {
        frontmatter: rdm_core::model::Task {
            project: req.project.to_string(),
            title: req.title.to_string(),
            status: rdm_core::model::TaskStatus::Open,
            priority: req.priority,
            created: chrono::Local::now().date_naive(),
            tags: rdm_core::tags::normalize_optional_tags(req.tags),
            completed: None,
            commit: None,
            review_sha: None,
            review_branch: None,
            started_head: None,
            close_reason: None,
            gate_override: None,
        },
        body: req.body.unwrap_or_default().to_string(),
        unknown: rdm_core::document::UnknownKeys::default(),
    };
    rdm_core::io::write_task(store, req.project, req.slug, &doc)?;
    Ok(doc)
}
