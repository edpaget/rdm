//! A text's links and the documents linking to one, as the pages show them,
//! over what the links extension answers.

use rdm_host::ExtensionError;
use rdm_html::markdown::BodyLink;

use crate::support::TestSession;

/// The links of `body`, a text of `project` stamped with `commit`, to the
/// pages of the session's host.
fn resolve_body_links(
    session: &mut TestSession,
    project: &str,
    commit: Option<&str>,
    body: &str,
) -> Result<Vec<BodyLink>, ExtensionError> {
    let (project, body) = (project.to_string(), body.to_string());
    let commit = commit.map(str::to_string);
    session.run(move |session| {
        let pages = session.host().pages().clone();
        rdm_html::links::resolve_text(session, &project, &body, commit.as_deref(), &pages)
    })
}

/// One entry of a page's "Referenced by" section.
struct ReferencedByEntry {
    href: String,
    title: String,
    kind_label: String,
}

use rdm_core::model::Priority;
use rdm_extkit::test_support::seed::SeedTask;
use rdm_html::links::{annotations_links, outgoing_link_views};
use rdm_html::markdown::RenderAction;
use rdm_store_fs::FsStore;
use tower::ServiceExt;

/// A session over `store`'s plan repo.
fn session(store: &FsStore) -> TestSession {
    crate::test_session_at(store.root())
}

/// Starts a review of `task/reviewed-task` holding one comment, `body`:
/// the review's id.
fn review_with_comment(store: &FsStore, body: &str) -> String {
    let review = crate::test_call(
        store.root(),
        "review.start",
        serde_json::json!({ "project": "demo", "on": "task/reviewed-task", "author": "ed" }),
    );
    let id = review["id"].as_str().unwrap().to_string();
    crate::test_call(
        store.root(),
        "review.add-comment",
        serde_json::json!({ "project": "demo", "review_id": id, "body": body }),
    );
    id
}

/// One entry of the section, as `_referenced_by.html` renders it.
const REFERENCED_BY: &str = concat!(
    r#"badge-referenced-by-kind">(?<kind>[^<]*)</span> "#,
    r#"<a href="(?<href>[^"]*)">(?<title>[^<]*)</a>"#
);

/// The "Referenced by" entries of the page of task `slug`.
fn referencing(store: &FsStore, slug: &str) -> Vec<ReferencedByEntry> {
    let state = rdm_server::state::AppState {
        host: crate::test_host(),
        plan_root: store.root().to_path_buf(),
        ..Default::default()
    };
    let request = axum::http::Request::get(format!("/projects/demo/tasks/{slug}"))
        .header("host", "localhost")
        .header("accept", "text/html")
        .body(axum::body::Body::empty())
        .unwrap();
    let html = tokio::runtime::Runtime::new().unwrap().block_on(async {
        let router = rdm_server::router::build_router(state);
        let response = router.oneshot(request).await.unwrap();
        assert_eq!(response.status(), 200);
        let html = axum::body::to_bytes(response.into_body(), usize::MAX).await;
        String::from_utf8(html.unwrap().to_vec()).unwrap()
    });
    let Some((_, list)) = html.split_once(r#"<ul class="referenced-by-list">"#) else {
        return Vec::new();
    };
    let list = list.split_once("</ul>").unwrap().0;
    let entry = regex::Regex::new(REFERENCED_BY).unwrap();
    entry
        .captures_iter(list)
        .map(|found| ReferencedByEntry {
            href: found["href"].to_string(),
            title: found["title"].to_string(),
            kind_label: found["kind"].to_string(),
        })
        .collect()
}

fn tmp_store() -> (tempfile::TempDir, FsStore) {
    let dir = tempfile::tempdir().unwrap();
    let mut store = FsStore::new(dir.path());
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "demo", "Demo").unwrap();
    rdm_kernel::store::Store::commit(&mut store).unwrap();
    (dir, store)
}

fn seed_task(store: &mut FsStore, slug: &str, title: &str) {
    rdm_extkit::test_support::seed::seed_task(
        store,
        SeedTask {
            project: "demo",
            slug,
            title,
            priority: Priority::Medium,
            ..Default::default()
        },
    )
    .unwrap();
    rdm_kernel::store::Store::commit(store).unwrap();
}

fn seed_roadmap_with_phase(store: &mut FsStore, roadmap: &str, stem_title: &str, body: &str) {
    rdm_extkit::test_support::seed::seed_roadmap(
        store,
        rdm_extkit::test_support::seed::SeedRoadmap {
            project: "demo",
            slug: roadmap,
            title: "Roadmap",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_extkit::test_support::seed::seed_phase(
        store,
        rdm_extkit::test_support::seed::SeedPhase {
            project: "demo",
            roadmap,
            slug: "design",
            title: stem_title,
            number: Some(1),
            body: Some(body),
            ..Default::default()
        },
    )
    .unwrap();
    rdm_kernel::store::Store::commit(store).unwrap();
}

/// Seeds a plan implementing `task/<implements_task>` with `body`. Plans
/// have no page of their own, only a generic document page, so this
/// exists to exercise the `Plan` arms of `classify_item` and
/// `doc_ref_view`, which the shared rendering module reaches today
/// through any body that links to a plan and through `referenced_by` on
/// anything a plan body links to.
fn seed_plan(store: &mut FsStore, slug: &str, title: &str, implements_task: &str, body: &str) {
    crate::test_call(
        store.root(),
        "plan.create",
        serde_json::json!({
            "project": "demo",
            "slug": slug,
            "title": title,
            "implements": format!("task/{implements_task}"),
            "body": body,
        }),
    );
}

#[test]
fn item_link_to_existing_task_gets_status_class() {
    let (_dir, mut store) = tmp_store();
    seed_task(&mut store, "fix-bug", "Fix bug");
    let body = "See [the task](rdm:task/fix-bug) for details.";
    let links = resolve_body_links(&mut session(&store), "demo", None, body).unwrap();
    assert_eq!(links.len(), 1);
    assert_eq!(
        links[0].action,
        RenderAction::ItemLink {
            href: "/projects/demo/tasks/fix-bug".to_string(),
            class: "rdm-link-item rdm-status-open".to_string(),
        }
    );
}

#[test]
fn item_link_to_dangling_task_is_broken() {
    let (_dir, store) = tmp_store();
    let body = "See [gone](rdm:task/does-not-exist).";
    let links = resolve_body_links(&mut session(&store), "demo", None, body).unwrap();
    assert_eq!(links.len(), 1);
    assert!(
        matches!(&links[0].action, RenderAction::Broken { reason } if reason.contains("does-not-exist"))
    );
}

#[test]
fn malformed_link_is_broken() {
    let (_dir, store) = tmp_store();
    let body = "See [bad](rdm:foo/bar).";
    let links = resolve_body_links(&mut session(&store), "demo", None, body).unwrap();
    assert_eq!(links.len(), 1);
    assert!(matches!(&links[0].action, RenderAction::Broken { .. }));
}

#[test]
fn code_link_without_source_has_no_web_url() {
    let (_dir, store) = tmp_store();
    let body = "See [src](rdm:src/a/b.rs#L5).";
    let links = resolve_body_links(&mut session(&store), "demo", None, body).unwrap();
    assert_eq!(links.len(), 1);
    let RenderAction::CodeLink {
        web_url,
        no_link_display,
        annotations_href,
    } = &links[0].action
    else {
        panic!("expected a code link: {:?}", links[0].action);
    };
    assert_eq!(web_url, &None);
    assert_eq!(no_link_display, "a/b.rs");
    assert_eq!(
        decoded_target(annotations_href.as_deref().unwrap()),
        "rdm:src/a/b.rs#L5"
    );
}

/// The `target` a rendered annotations href carries, decoded the way the
/// handler's `Query` extractor decodes it.
fn decoded_target(href: &str) -> String {
    let (path, query) = href.split_once("?target=").expect("a target query");
    assert_eq!(path, "/projects/demo/annotations");
    assert!(
        !query.contains(['#', '&', ' ', '+']),
        "the query value must be fully encoded: {query}"
    );
    percent_encoding::percent_decode_str(query)
        .decode_utf8()
        .unwrap()
        .into_owned()
}

fn annotations_href_of(action: &RenderAction) -> Option<String> {
    match action {
        RenderAction::CodeLink {
            annotations_href, ..
        } => annotations_href.clone(),
        _ => None,
    }
}

#[test]
fn code_link_annotations_href_folds_in_the_containing_commit() {
    let (_dir, store) = tmp_store();
    let sha = "c".repeat(40);
    let body = "See [src](rdm:src/src/lib.rs#L2-L4).";
    let links = resolve_body_links(&mut session(&store), "demo", Some(&sha), body).unwrap();
    let href = annotations_href_of(&links[0].action).expect("an annotations href");
    assert_eq!(
        decoded_target(&href),
        format!("rdm:src/src/lib.rs@{sha}#L2-L4")
    );
}

#[test]
fn code_link_annotations_href_keeps_an_explicit_rev_over_the_containing_commit() {
    let (_dir, store) = tmp_store();
    let body = "See [src](rdm:src/a+b/c.rs@v1.0).";
    let links =
        resolve_body_links(&mut session(&store), "demo", Some(&"c".repeat(40)), body).unwrap();
    let href = annotations_href_of(&links[0].action).expect("an annotations href");
    assert_eq!(decoded_target(&href), "rdm:src/a+b/c.rs@v1.0");
}

#[test]
fn commit_link_gets_an_annotations_href() {
    let (_dir, store) = tmp_store();
    let body = "Landed in [c](rdm:src@a1b2c3d).";
    let links = resolve_body_links(&mut session(&store), "demo", None, body).unwrap();
    let href = annotations_href_of(&links[0].action).expect("an annotations href");
    assert_eq!(decoded_target(&href), "rdm:src@a1b2c3d");
}

#[test]
fn broken_link_gets_no_annotations_href() {
    let (_dir, store) = tmp_store();
    let body = "Landed in [c](rdm:src@).";
    let links = resolve_body_links(&mut session(&store), "demo", None, body).unwrap();
    assert!(matches!(links[0].action, RenderAction::Broken { .. }));
    assert_eq!(annotations_href_of(&links[0].action), None);
}

/// A local-directory `source.repo` is the only kind this server can read,
/// and core's permalink for it is a filesystem path: rendering it as an
/// `href` would 404 against the server's own origin, so it is the
/// non-navigable span instead — for code and commit links alike.
#[test]
fn local_path_source_yields_no_live_permalink() {
    let (_dir, mut store) = tmp_store();
    seed_project_source(&mut store, "demo", "/srv/checkouts/demo");
    let body = "[a](rdm:src/a.rs@abc1234#L1) [b](rdm:src@abc1234)";
    let links = resolve_body_links(&mut session(&store), "demo", None, body).unwrap();
    assert_eq!(links.len(), 2);
    for link in &links {
        assert!(
            matches!(&link.action, RenderAction::CodeLink { web_url: None, .. }),
            "{:?}",
            link.action
        );
        // The raw resolution keeps the extension's value untouched.
        assert!(link.resolved["web_url"].is_string(), "{}", link.resolved);
    }
}

#[test]
fn annotations_links_dedupe_by_href() {
    let (_dir, store) = tmp_store();
    let body = "[a](rdm:src@a1b2c3d) [b](rdm:src@a1b2c3d) [c](rdm:src/x.rs) [d](rdm:task/nope)";
    let links = resolve_body_links(&mut session(&store), "demo", None, body).unwrap();
    let hal = annotations_links(&links);
    assert_eq!(hal.len(), 2);
    assert_eq!(decoded_target(&hal[0].href), "rdm:src@a1b2c3d");
    assert_eq!(hal[0].title.as_deref(), Some("rdm:src@a1b2c3d"));
    assert_eq!(decoded_target(&hal[1].href), "rdm:src/x.rs");
}

/// Configures `project`'s `source` field directly on disk (there is no
/// public ops-level setter for it yet -- `Project::source` is written
/// only by `rdm project create`'s hardcoded `None`), so this end-to-end
/// test can drive a real `rdm:src/...@rev#L5-L12` link through the full
/// store-config -> resolve -> render pipeline the AC requires, rather
/// than a fabricated `RenderAction::CodeLink`.
fn seed_project_source(store: &mut FsStore, project: &str, repo: &str) {
    let doc = rdm_core::document::Document {
        frontmatter: rdm_core::model::Project {
            name: project.to_string(),
            title: "Demo".to_string(),
            source: Some(rdm_core::model::Source {
                repo: repo.to_string(),
                default_branch: None,
            }),
        },
        body: String::new(),
        unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
    };
    let content = doc.render().unwrap();
    let path = rdm_kernel::store::RelPath::new(&format!("projects/{project}/project.md")).unwrap();
    rdm_kernel::store::Store::write(store, &path, content).unwrap();
    rdm_kernel::store::Store::commit(store).unwrap();
}

#[test]
fn code_link_with_source_resolves_to_live_github_permalink_html() {
    let (_dir, mut store) = tmp_store();
    seed_project_source(&mut store, "demo", "https://github.com/acme/demo");

    let body = "See [src](rdm:src/a/b.rs@abc123#L5-L12) for details.";
    let links = resolve_body_links(&mut session(&store), "demo", None, body).unwrap();
    assert_eq!(links.len(), 1);
    assert!(matches!(
        &links[0].action,
        RenderAction::CodeLink { web_url: Some(url), no_link_display, annotations_href: Some(_) }
            if url == "https://github.com/acme/demo/blob/abc123/a/b.rs#L5-L12"
                && no_link_display == "a/b.rs@abc123"
    ));

    // Drive the resolved action through the actual render pipeline, so
    // the whole chain -- store config, resolution, and the rendered
    // `<a>` markup a browser would follow -- is proven live, not
    // asserted piecemeal.
    let html = rdm_html::markdown::render_markdown_with_links(body, &links);
    assert!(
            html.contains(
                r#"<a class="rdm-link-code" target="_blank" rel="noopener" href="https://github.com/acme/demo/blob/abc123/a/b.rs#L5-L12">src</a>"#
            ),
            "got: {html}"
        );
}

#[test]
fn heading_link_with_source_renders_a_permalink_to_the_heading() {
    let (_dir, mut store) = tmp_store();
    seed_project_source(&mut store, "demo", "https://github.com/acme/demo");

    let body = "See [how](rdm:src/docs/guide.md@abc123#getting-started).";
    let links = resolve_body_links(&mut session(&store), "demo", None, body).unwrap();
    let html = rdm_html::markdown::render_markdown_with_links(body, &links);
    assert!(
        html.contains(
            r#"href="https://github.com/acme/demo/blob/abc123/docs/guide.md#getting-started""#
        ),
        "got: {html}"
    );
}

#[test]
fn commit_link_with_source_renders_commit_permalink() {
    let (_dir, mut store) = tmp_store();
    seed_project_source(&mut store, "demo", "https://github.com/acme/demo");

    let body = "Landed in [landed](rdm:src@a1b2c3d).";
    let links = resolve_body_links(&mut session(&store), "demo", None, body).unwrap();
    assert_eq!(links.len(), 1);
    assert!(matches!(
        &links[0].action,
        RenderAction::CodeLink { web_url: Some(url), no_link_display, annotations_href: Some(_) }
            if url == "https://github.com/acme/demo/commit/a1b2c3d"
                && no_link_display == "commit a1b2c3d"
    ));
    let html = rdm_html::markdown::render_markdown_with_links(body, &links);
    assert!(
        html.contains(r#"href="https://github.com/acme/demo/commit/a1b2c3d""#),
        "got: {html}"
    );
}

#[test]
fn repeated_item_link_is_memoized() {
    let (_dir, mut store) = tmp_store();
    seed_task(&mut store, "fix-bug", "Fix bug");
    let body = "[a](rdm:task/fix-bug) and [b](rdm:task/fix-bug)";
    let links = resolve_body_links(&mut session(&store), "demo", None, body).unwrap();
    assert_eq!(links.len(), 2);
    assert_eq!(links[0].action, links[1].action);
}

#[test]
fn a_review_and_each_of_its_comments_are_resolved_apart() {
    let (_dir, mut store) = tmp_store();
    seed_task(&mut store, "reviewed-task", "Reviewed task");
    let id = review_with_comment(&store, "A comment.");

    let found = RenderAction::ItemLink {
        href: format!("/projects/demo/docs/review/{id}"),
        class: "rdm-link-item".to_string(),
    };
    let missing = RenderAction::Broken {
        reason: format!("target not found: review/{id}#c9"),
    };
    // In either order: the first answer must not stand for the others.
    for (order, expected) in [
        (
            ["", "#c1", "#c9"],
            [found.clone(), found.clone(), missing.clone()],
        ),
        (["#c9", "#c1", ""], [missing, found.clone(), found]),
    ] {
        let body: String = order
            .iter()
            .map(|fragment| format!("[x](rdm:review/{id}{fragment}) "))
            .collect();
        let links = resolve_body_links(&mut session(&store), "demo", None, &body).unwrap();
        let actions: Vec<RenderAction> = links.into_iter().map(|l| l.action).collect();
        assert_eq!(actions, expected, "{body}");
    }
}

#[test]
fn referenced_by_finds_phase_linking_task() {
    let (_dir, mut store) = tmp_store();
    seed_task(&mut store, "fix-bug", "Fix bug");
    seed_roadmap_with_phase(
        &mut store,
        "auth",
        "Design",
        "See [the task](rdm:task/fix-bug).",
    );
    let entries = referencing(&store, "fix-bug");
    assert_eq!(entries.len(), 1);
    assert_eq!(
        entries[0].href,
        "/projects/demo/roadmaps/auth/phases/phase-1-design"
    );
    assert!(entries[0].title.contains("Design"));
}

#[test]
fn referenced_by_finds_review_comment_link_with_working_html_href() {
    let (_dir, mut store) = tmp_store();
    seed_task(&mut store, "fix-bug", "Fix bug");
    seed_task(&mut store, "reviewed-task", "Reviewed task");

    let review_id = review_with_comment(&store, "See [the other task](rdm:task/fix-bug).");

    // The review targets `reviewed-task`, so its comment must show up
    // as a "Referenced by" entry on `fix-bug`'s page, pointing at a
    // real HTML anchor on the REVIEW'S TARGET's detail page -- never
    // the JSON-only `/reviews/{id}` route.
    let entries = referencing(&store, "fix-bug");
    assert_eq!(entries.len(), 1);
    assert_eq!(
        entries[0].href,
        format!("/projects/demo/tasks/reviewed-task#comment-{review_id}-c1")
    );
    assert!(entries[0].title.contains("Review by"));
}

#[test]
fn referenced_by_empty_when_no_backlinks() {
    let (_dir, mut store) = tmp_store();
    seed_task(&mut store, "lonely", "Lonely");
    let entries = referencing(&store, "lonely");
    assert!(entries.is_empty());
}

/// A roadmap target has no status field, so unlike the phase/task arms
/// of `classify_item`, it must get the bare `rdm-link-item` class with
/// no `rdm-status-*` suffix -- proven end to end through resolve AND
/// render, since a roadmap-target `rdm:` link is never actually
/// rendered on any page in the rest of the test suite (every occurrence
/// elsewhere is used only as a backlink *source*, never fetched via
/// `get_html`/a HAL request).
#[test]
fn item_link_to_roadmap_gets_bare_item_class() {
    let (_dir, mut store) = tmp_store();
    seed_roadmap_with_phase(&mut store, "auth", "Design", "Phase body.");
    let body = "See [the roadmap](rdm:roadmap/auth) for details.";
    let links = resolve_body_links(&mut session(&store), "demo", None, body).unwrap();
    assert_eq!(links.len(), 1);
    assert_eq!(
        links[0].action,
        RenderAction::ItemLink {
            href: "/projects/demo/roadmaps/auth".to_string(),
            class: "rdm-link-item".to_string(),
        }
    );

    let html = rdm_html::markdown::render_markdown_with_links(body, &links);
    assert!(
        html.contains(
            r#"<a class="rdm-link-item" href="/projects/demo/roadmaps/auth">the roadmap</a>"#
        ),
        "got: {html}"
    );
}

/// [`outgoing_link_views`]'s doc comment promises a broken link and a
/// no-`source` code link are omitted from the HAL array while still
/// appearing in the raw per-occurrence JSON -- pin both halves of that
/// contract, since neither was covered anywhere else (every handler
/// test that inspects `_links["rdm:link"]`/`_embedded["links"]` uses
/// exactly one, always-navigable item link).
#[test]
fn outgoing_link_views_omits_broken_and_no_url_links_from_hal_but_keeps_them_in_json() {
    let (_dir, mut store) = tmp_store();
    seed_task(&mut store, "fix-bug", "Fix bug");
    let body = "[ok](rdm:task/fix-bug) [gone](rdm:task/does-not-exist) [src](rdm:src/a/b.rs)";
    let links = resolve_body_links(&mut session(&store), "demo", None, body).unwrap();
    assert_eq!(links.len(), 3);
    assert!(matches!(links[0].action, RenderAction::ItemLink { .. }));
    assert!(matches!(links[1].action, RenderAction::Broken { .. }));
    assert!(matches!(
        &links[2].action,
        RenderAction::CodeLink { web_url: None, no_link_display, .. } if no_link_display == "a/b.rs"
    ));

    let (hal, json) = outgoing_link_views(&links);
    // Every occurrence, navigable or not, gets a raw JSON entry.
    assert_eq!(json.len(), 3);
    // Only the navigable item link makes it into the HAL array.
    assert_eq!(hal.len(), 1);
    assert_eq!(hal[0].href, "/projects/demo/tasks/fix-bug");
}

#[test]
fn item_link_to_plan_gets_bare_item_class() {
    let (_dir, mut store) = tmp_store();
    seed_task(&mut store, "fix-bug", "Fix bug");
    seed_plan(
        &mut store,
        "impl-fix-bug",
        "Implement fix",
        "fix-bug",
        "Plan body.",
    );
    let body = "See [the plan](rdm:plan/impl-fix-bug) for details.";
    let links = resolve_body_links(&mut session(&store), "demo", None, body).unwrap();
    assert_eq!(links.len(), 1);
    assert_eq!(
        links[0].action,
        RenderAction::ItemLink {
            // A plan has no page of its own: its generic document page.
            href: "/projects/demo/docs/plan/impl-fix-bug".to_string(),
            class: "rdm-link-item".to_string(),
        }
    );

    let html = rdm_html::markdown::render_markdown_with_links(body, &links);
    assert!(
        html.contains(
            r#"<a class="rdm-link-item" href="/projects/demo/docs/plan/impl-fix-bug">the plan</a>"#
        ),
        "got: {html}"
    );
}

#[test]
fn item_link_to_dangling_plan_is_broken() {
    let (_dir, store) = tmp_store();
    let body = "See [gone](rdm:plan/does-not-exist).";
    let links = resolve_body_links(&mut session(&store), "demo", None, body).unwrap();
    assert_eq!(links.len(), 1);
    assert!(
        matches!(&links[0].action, RenderAction::Broken { reason } if reason.contains("does-not-exist"))
    );
}

#[test]
fn referenced_by_finds_plan_linking_task() {
    let (_dir, mut store) = tmp_store();
    seed_task(&mut store, "fix-bug", "Fix bug");
    seed_task(&mut store, "other-task", "Other task");
    seed_plan(
        &mut store,
        "impl-fix-bug",
        "Implement fix",
        "other-task",
        "Depends on [the task](rdm:task/fix-bug).",
    );
    let entries = referencing(&store, "fix-bug");
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].kind_label, "Plan");
    assert_eq!(entries[0].title, "Implement fix");
    assert_eq!(entries[0].href, "/projects/demo/docs/plan/impl-fix-bug");
}
