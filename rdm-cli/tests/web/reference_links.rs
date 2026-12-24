//! The roadmap API reports the same document whether the roadmap's
//! `phases` and `dependencies` are spelled as `rdm:` links (as rdm writes
//! them) or as bare stems and slugs (as older rdm wrote them), and a body
//! renders every `rdm:` link form as it always has.

use crate::support;

use rdm_extkit::test_support::seed::{SeedTask, seed_task};
use rdm_kernel::store::Store;
use rdm_store_fs::FsStore;
use reqwest::Client;
use serde_json::Value;
use tempfile::TempDir;

fn seed() -> TempDir {
    let dir = TempDir::new().unwrap();
    let mut store = FsStore::new(dir.path());
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "demo", "Demo").unwrap();
    for (slug, title) in [("api", "API"), ("base", "Base")] {
        rdm_extkit::test_support::seed::seed_roadmap(
            &mut store,
            rdm_extkit::test_support::seed::SeedRoadmap {
                project: "demo",
                slug,
                title,
                ..Default::default()
            },
        )
        .unwrap();
    }
    for (number, slug) in [(1, "design"), (2, "build")] {
        rdm_extkit::test_support::seed::seed_phase(
            &mut store,
            rdm_extkit::test_support::seed::SeedPhase {
                project: "demo",
                roadmap: "api",
                slug,
                title: slug,
                number: Some(number),
                ..Default::default()
            },
        )
        .unwrap();
    }
    let mut api = rdm_ext_roadmaps::io::load_roadmap(&store, "demo", "api").unwrap();
    api.frontmatter.dependencies = Some(vec!["base".to_string()]);
    rdm_ext_roadmaps::io::write_roadmap(&mut store, "demo", "api", &api).unwrap();
    store.commit().unwrap();
    dir
}

async fn roadmap_json(dir: &TempDir) -> Value {
    let state = rdm_server::state::AppState {
        host: support::host(),
        plan_root: dir.path().to_path_buf(),
        ..Default::default()
    };
    let app = rdm_server::router::build_router(state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    let resp = Client::new()
        .get(format!("http://{addr}/projects/demo/roadmaps/api"))
        .header("accept", "application/hal+json")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    resp.json().await.unwrap()
}

#[tokio::test]
async fn roadmap_json_is_the_same_for_link_and_bare_spellings() {
    let dir = seed();
    let path = dir.path().join("projects/demo/roadmaps/api/roadmap.md");
    let linked = std::fs::read_to_string(&path).unwrap();
    assert!(linked.contains("- rdm:roadmap/base\n"), "{linked}");

    let expected = roadmap_json(&dir).await;
    assert_eq!(expected["dependencies"], serde_json::json!(["base"]));
    assert_eq!(expected["_embedded"]["phases"].as_array().unwrap().len(), 2);

    let bare = linked
        .replace("- rdm:phase/api/", "- ")
        .replace("- rdm:roadmap/", "- ");
    assert_ne!(bare, linked);
    std::fs::write(&path, bare).unwrap();
    assert_eq!(roadmap_json(&dir).await, expected);
}

// --- Pin: every link form renders in a body exactly as it did before links
// were parsed over the kind registry ---

/// The link forms whose rendering does not change, in body order.
fn link_corpus() -> Vec<String> {
    let mut uris: Vec<String> = [
        "rdm:roadmap/auth",
        "rdm:roadmap/nope",
        "rdm:roadmap/old",
        "rdm:phase/auth/phase-2-build",
        "rdm:phase/auth/2",
        "rdm:phase/auth/9",
        "rdm:phase/nope/1",
        "rdm:task/t",
        "rdm:task/nope",
        "rdm:plan/p",
        "rdm:src/a/b.rs",
        "rdm:src/a/b.rs@abc1234#L3-L9",
        "rdm:src/a/b.rs#L4",
        "rdm:src/docs/guide.md#some-heading",
        "rdm:src@abc1234",
        "rdm:src",
        "rdm:src/",
        "rdm:src@main",
        "rdm:src@abc1234#L1",
        "rdm:src/a#Lx",
        "rdm:src/a#L5-L2",
        "rdm:src/docs/guide.md#Some-Heading",
    ]
    .map(String::from)
    .to_vec();
    uris.push(format!("rdm:change/{}", "a".repeat(40)));
    uris
}

/// A plan repo holding roadmap `auth` (phases `phase-1-design` and
/// `phase-2-build`), an archived roadmap `old`, plan `p`, and task `t`,
/// whose project's source is `https://example.com/org/repo`, plus a task
/// `linker` whose body is `body`.
fn seed_corpus(body: &str) -> TempDir {
    let dir = TempDir::new().unwrap();
    let mut store = FsStore::new(dir.path());
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "demo", "Demo").unwrap();
    for slug in ["auth", "old"] {
        rdm_extkit::test_support::seed::seed_roadmap(
            &mut store,
            rdm_extkit::test_support::seed::SeedRoadmap {
                project: "demo",
                slug,
                title: slug,
                ..Default::default()
            },
        )
        .unwrap();
    }
    // "old" has no phases yet, so archiving it moves only its roadmap file.
    rdm_kernel::relocate::relocate(
        support::host().kinds(),
        &mut store,
        "demo",
        &rdm_kernel::kind::DocRef::new(rdm_core::vocabulary::ROADMAP, "old"),
        rdm_core::vocabulary::ARCHIVE,
    )
    .unwrap();
    for (number, slug) in [(1, "design"), (2, "build")] {
        rdm_extkit::test_support::seed::seed_phase(
            &mut store,
            rdm_extkit::test_support::seed::SeedPhase {
                project: "demo",
                roadmap: "auth",
                slug,
                title: slug,
                number: Some(number),
                ..Default::default()
            },
        )
        .unwrap();
    }
    for (slug, body) in [("t", "Body."), ("linker", body)] {
        seed_task(
            &mut store,
            SeedTask {
                project: "demo",
                slug,
                title: slug,
                priority: rdm_core::model::Priority::Medium,
                tags: None,
                body: Some(body),
                close_reason: None,
            },
        )
        .unwrap();
    }
    rdm_ext_plans::ops::create_plan(
        &mut support::hosted(&mut store, &mut support::host().host()),
        rdm_ext_plans::ops::CreatePlan {
            project: "demo",
            slug: "p",
            title: "P",
            implements: "phase/auth/1".parse().unwrap(),
            supersedes: None,
            body: Some("Plan."),
        },
    )
    .unwrap();
    store.commit().unwrap();
    let path = dir.path().join("projects/demo/project.md");
    let text = std::fs::read_to_string(&path).unwrap();
    let text = text.replacen(
        "\n---\n",
        "\nsource:\n  repo: \"https://example.com/org/repo\"\n---\n",
        1,
    );
    std::fs::write(&path, text).unwrap();
    dir
}

/// `GET {path}` against a server over `dir`, with `accept`.
async fn get(dir: &TempDir, path: &str, accept: &str) -> String {
    let state = rdm_server::state::AppState {
        host: support::host(),
        plan_root: dir.path().to_path_buf(),
        ..Default::default()
    };
    let app = rdm_server::router::build_router(state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    let resp = Client::new()
        .get(format!("http://{addr}{path}"))
        .header("accept", accept)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    resp.text().await.unwrap()
}

/// The opening tag of the element whose text is `text` in `html`.
fn opening_tag<'a>(html: &'a str, text: &str) -> &'a str {
    let end = html
        .find(&format!(">{text}<"))
        .unwrap_or_else(|| panic!("no element with text {text}"));
    let start = html[..end].rfind('<').unwrap();
    &html[start..=end]
}

#[tokio::test]
async fn a_body_renders_every_link_form_as_before() {
    use serde_json::json;
    let corpus = link_corpus();
    let mut body = String::from("Links:\n");
    for (i, uri) in corpus.iter().enumerate() {
        body.push_str(&format!("- [L{i}]({uri})\n"));
    }
    let dir = seed_corpus(&body);

    let json: Value = serde_json::from_str(
        &get(&dir, "/projects/demo/tasks/linker", "application/hal+json").await,
    )
    .unwrap();
    let expected_links = vec![
        json!({"exists": true, "kind": "item", "path": "projects/demo/roadmaps/auth/roadmap.md", "uri": "rdm:roadmap/auth"}),
        json!({"exists": false, "kind": "item", "path": "projects/demo/roadmaps/nope/roadmap.md", "uri": "rdm:roadmap/nope"}),
        json!({"exists": false, "kind": "item", "path": "projects/demo/roadmaps/old/roadmap.md", "uri": "rdm:roadmap/old"}),
        json!({"exists": true, "kind": "item", "path": "projects/demo/roadmaps/auth/phase-2-build.md", "uri": "rdm:phase/auth/phase-2-build"}),
        json!({"exists": true, "kind": "item", "path": "projects/demo/roadmaps/auth/phase-2-build.md", "uri": "rdm:phase/auth/2"}),
        json!({"exists": false, "kind": "item", "path": "projects/demo/roadmaps/auth/9.md", "uri": "rdm:phase/auth/9"}),
        json!({"exists": false, "kind": "item", "path": "projects/demo/roadmaps/nope/1.md", "uri": "rdm:phase/nope/1"}),
        json!({"exists": true, "kind": "item", "path": "projects/demo/tasks/t.md", "uri": "rdm:task/t"}),
        json!({"exists": false, "kind": "item", "path": "projects/demo/tasks/nope.md", "uri": "rdm:task/nope"}),
        json!({"exists": true, "kind": "item", "path": "projects/demo/plans/p.md", "uri": "rdm:plan/p"}),
        json!({"kind": "code", "path": "a/b.rs", "uri": "rdm:src/a/b.rs", "web_url": "https://example.com/org/repo/blob/main/a/b.rs"}),
        json!({"end_line": 9, "kind": "code", "line": 3, "path": "a/b.rs", "rev": "abc1234", "uri": "rdm:src/a/b.rs@abc1234#L3-L9", "web_url": "https://example.com/org/repo/blob/abc1234/a/b.rs#L3-L9"}),
        json!({"kind": "code", "line": 4, "path": "a/b.rs", "uri": "rdm:src/a/b.rs#L4", "web_url": "https://example.com/org/repo/blob/main/a/b.rs#L4"}),
        json!({"kind": "code", "heading": "some-heading", "path": "docs/guide.md", "uri": "rdm:src/docs/guide.md#some-heading", "web_url": "https://example.com/org/repo/blob/main/docs/guide.md#some-heading"}),
        json!({"kind": "commit", "rev": "abc1234", "uri": "rdm:src@abc1234", "web_url": "https://example.com/org/repo/commit/abc1234"}),
        json!({"kind": "broken", "reason": "'rdm:src' has an empty src path", "uri": "rdm:src"}),
        json!({"kind": "broken", "reason": "'rdm:src/' has an empty src path", "uri": "rdm:src/"}),
        json!({"kind": "broken", "reason": "'rdm:src@main' is not a commit link — rdm:src@<rev> takes a 7–64 character hex commit SHA, got 'main' (git rev-parse <rev>); to link a branch or tag tip, link a file with rdm:src/<path>@<rev>", "uri": "rdm:src@main"}),
        json!({"kind": "broken", "reason": "'rdm:src@abc1234#L1' puts '#L1' on a commit link — a line range or a heading needs a file: rdm:src/<path>@<rev>#L<n>[-L<n>] or rdm:src/<path>.md@<rev>#<heading>", "uri": "rdm:src@abc1234#L1"}),
        json!({"kind": "broken", "reason": "invalid line range 'Lx' in 'rdm:src/a#Lx' — expected L<n> or L<n>-L<n>; a heading can be named only in a .md or .markdown file", "uri": "rdm:src/a#Lx"}),
        json!({"kind": "broken", "reason": "line range 5-2 in 'rdm:src/a#L5-L2' is inverted — end must be >= start", "uri": "rdm:src/a#L5-L2"}),
        json!({"kind": "broken", "reason": "invalid fragment '#Some-Heading' in 'rdm:src/docs/guide.md#Some-Heading' — expected #L<n>, #L<n>-L<n>, or a heading as its slug (lowercase, spaces as '-', punctuation dropped), such as #some-heading", "uri": "rdm:src/docs/guide.md#Some-Heading"}),
        json!({"kind": "broken", "reason": "'rdm:change/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa' names a change/<sha> review target, not a linkable document — link the commit with rdm:src@<sha>, or code at it with rdm:src/<path>@<sha>", "uri": "rdm:change/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}),
    ];
    assert_eq!(json["_embedded"]["links"], Value::Array(expected_links));

    let html = get(&dir, "/projects/demo/tasks/linker", "text/html").await;
    let expected_tags = [
        r#"<a class="rdm-link-item" href="/projects/demo/roadmaps/auth">"#,
        r#"<span class="rdm-link-broken" title="target not found: roadmap/nope">"#,
        r#"<span class="rdm-link-broken" title="target not found: roadmap/old">"#,
        r#"<a class="rdm-link-item rdm-status-not-started" href="/projects/demo/roadmaps/auth/phases/phase-2-build">"#,
        r#"<a class="rdm-link-item rdm-status-not-started" href="/projects/demo/roadmaps/auth/phases/2">"#,
        r#"<span class="rdm-link-broken" title="target not found: phase/auth/9">"#,
        r#"<span class="rdm-link-broken" title="target not found: phase/nope/1">"#,
        r#"<a class="rdm-link-item rdm-status-open" href="/projects/demo/tasks/t">"#,
        r#"<span class="rdm-link-broken" title="target not found: task/nope">"#,
        r#"<a class="rdm-link-item" href="/projects/demo/docs/plan/p">"#,
        r#"<a class="rdm-link-code" target="_blank" rel="noopener" href="https://example.com/org/repo/blob/main/a/b.rs">"#,
        r#"<a class="rdm-link-code" target="_blank" rel="noopener" href="https://example.com/org/repo/blob/abc1234/a/b.rs#L3-L9">"#,
        r#"<a class="rdm-link-code" target="_blank" rel="noopener" href="https://example.com/org/repo/blob/main/a/b.rs#L4">"#,
        r#"<a class="rdm-link-code" target="_blank" rel="noopener" href="https://example.com/org/repo/blob/main/docs/guide.md#some-heading">"#,
        r#"<a class="rdm-link-code" target="_blank" rel="noopener" href="https://example.com/org/repo/commit/abc1234">"#,
        r#"<span class="rdm-link-broken" title="&#39;rdm:src&#39; has an empty src path">"#,
        r#"<span class="rdm-link-broken" title="&#39;rdm:src/&#39; has an empty src path">"#,
        r#"<span class="rdm-link-broken" title="&#39;rdm:src@main&#39; is not a commit link — rdm:src@&lt;rev&gt; takes a 7–64 character hex commit SHA, got &#39;main&#39; (git rev-parse &lt;rev&gt;); to link a branch or tag tip, link a file with rdm:src/&lt;path&gt;@&lt;rev&gt;">"#,
        r#"<span class="rdm-link-broken" title="&#39;rdm:src@abc1234#L1&#39; puts &#39;#L1&#39; on a commit link — a line range or a heading needs a file: rdm:src/&lt;path&gt;@&lt;rev&gt;#L&lt;n&gt;[-L&lt;n&gt;] or rdm:src/&lt;path&gt;.md@&lt;rev&gt;#&lt;heading&gt;">"#,
        r#"<span class="rdm-link-broken" title="invalid line range &#39;Lx&#39; in &#39;rdm:src/a#Lx&#39; — expected L&lt;n&gt; or L&lt;n&gt;-L&lt;n&gt;; a heading can be named only in a .md or .markdown file">"#,
        r#"<span class="rdm-link-broken" title="line range 5-2 in &#39;rdm:src/a#L5-L2&#39; is inverted — end must be &gt;= start">"#,
        r#"<span class="rdm-link-broken" title="invalid fragment &#39;#Some-Heading&#39; in &#39;rdm:src/docs/guide.md#Some-Heading&#39; — expected #L&lt;n&gt;, #L&lt;n&gt;-L&lt;n&gt;, or a heading as its slug (lowercase, spaces as &#39;-&#39;, punctuation dropped), such as #some-heading">"#,
        r#"<span class="rdm-link-broken" title="&#39;rdm:change/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa&#39; names a change/&lt;sha&gt; review target, not a linkable document — link the commit with rdm:src@&lt;sha&gt;, or code at it with rdm:src/&lt;path&gt;@&lt;sha&gt;">"#,
    ];
    assert_eq!(expected_tags.len(), corpus.len());
    for (i, expected) in expected_tags.iter().enumerate() {
        assert_eq!(
            opening_tag(&html, &format!("L{i}")),
            *expected,
            "{}",
            corpus[i]
        );
    }
}

#[tokio::test]
async fn a_review_link_renders_as_an_item_link() {
    use serde_json::json;
    let dir = seed_corpus("Links:\n- [R0](rdm:review/REVIEW)\n- [R1](rdm:review/nope)\n");
    let mut store = FsStore::new(dir.path());
    let review = rdm_ext_reviews::ops::create_review(
        &mut support::hosted(&mut store, &mut support::host().host()),
        rdm_ext_reviews::ops::CreateReview {
            project: "demo",
            author: "tester",
            target: "task/t".parse().unwrap(),
            body: Some("Summary."),
            implements: None,
            change_branch: None,
            follows: None,
            rechecked: &[],
            guidance: None,
        },
    )
    .unwrap();
    store.commit().unwrap();
    let id = review.frontmatter.id;
    let path = dir.path().join("projects/demo/tasks/linker.md");
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, text.replace("REVIEW", &id)).unwrap();

    let json: Value = serde_json::from_str(
        &get(&dir, "/projects/demo/tasks/linker", "application/hal+json").await,
    )
    .unwrap();
    assert_eq!(
        json["_embedded"]["links"],
        json!([
            {"exists": true, "kind": "item", "path": format!("projects/demo/reviews/{id}.md"), "uri": format!("rdm:review/{id}")},
            {"exists": false, "kind": "item", "path": "projects/demo/reviews/nope.md", "uri": "rdm:review/nope"},
        ])
    );

    let html = get(&dir, "/projects/demo/tasks/linker", "text/html").await;
    assert_eq!(
        opening_tag(&html, "R0"),
        format!(r#"<a class="rdm-link-item" href="/projects/demo/docs/review/{id}">"#)
    );
    assert_eq!(
        opening_tag(&html, "R1"),
        r#"<span class="rdm-link-broken" title="target not found: review/nope">"#
    );
}

// --- Pin: backlink views render as they did before the edge table ---

/// A plan repo shaped like `rdm-cli`'s `edge_corpus_repo`: roadmap `auth`
/// (body links `rdm:task/t`) with phases `phase-1-design` (links
/// `rdm:task/t` twice and `rdm:phase/auth/2`) and `phase-2-build` (links
/// `rdm:phase/auth/1`); roadmap `infra` depending on `auth`; task `t`
/// (links `rdm:phase/auth/phase-1-design` and the malformed
/// `rdm:phase/auth`); task `u` with undeclared `see_also`/`extra` links,
/// each a backlink;
/// plans `q` (implements `task/t`) and `p` (implements `phase/auth/1`,
/// supersedes `q`, links `rdm:task/t`); a review on `task/t` whose summary
/// links `rdm:phase/auth/1` and whose comments 1 and 2 link
/// `rdm:phase/auth/phase-1-design` and `rdm:task/t`; and a run record
/// linking `rdm:task/t`, a backlink with no page. Returns the repo and the
/// review id.
fn seed_edge_corpus() -> (TempDir, String) {
    use rdm_core::ops;
    let dir = TempDir::new().unwrap();
    let mut store = FsStore::new(dir.path());
    ops::init::init(&mut store).unwrap();
    ops::project::create_project(&mut store, "demo", "Demo").unwrap();
    for (slug, body) in [("auth", "Needs [t](rdm:task/t)."), ("infra", "Infra.")] {
        rdm_extkit::test_support::seed::seed_roadmap(
            &mut store,
            rdm_extkit::test_support::seed::SeedRoadmap {
                project: "demo",
                slug,
                title: slug,
                body: Some(body),
                ..Default::default()
            },
        )
        .unwrap();
    }
    for (number, slug, body) in [
        (
            1,
            "design",
            "Do [t](rdm:task/t), then [t again](rdm:task/t), before [build](rdm:phase/auth/2).",
        ),
        (2, "build", "After [design](rdm:phase/auth/1)."),
    ] {
        rdm_extkit::test_support::seed::seed_phase(
            &mut store,
            rdm_extkit::test_support::seed::SeedPhase {
                project: "demo",
                roadmap: "auth",
                slug,
                title: slug,
                number: Some(number),
                body: Some(body),
                ..Default::default()
            },
        )
        .unwrap();
    }
    let mut infra = rdm_ext_roadmaps::io::load_roadmap(&store, "demo", "infra").unwrap();
    infra.frontmatter.dependencies = Some(vec!["auth".to_string()]);
    rdm_ext_roadmaps::io::write_roadmap(&mut store, "demo", "infra", &infra).unwrap();
    for (slug, body) in [
        (
            "t",
            "See [design](rdm:phase/auth/phase-1-design) and [bad](rdm:phase/auth).",
        ),
        ("u", "No links."),
    ] {
        seed_task(
            &mut store,
            SeedTask {
                project: "demo",
                slug,
                title: slug,
                priority: rdm_core::model::Priority::Medium,
                tags: None,
                body: Some(body),
                close_reason: None,
            },
        )
        .unwrap();
    }
    for (slug, implements, supersedes, body) in [
        ("q", "task/t", None, "Older."),
        (
            "p",
            "phase/auth/1",
            Some("plan/q"),
            "Covers [t](rdm:task/t).",
        ),
    ] {
        rdm_ext_plans::ops::create_plan(
            &mut support::hosted(&mut store, &mut support::host().host()),
            rdm_ext_plans::ops::CreatePlan {
                project: "demo",
                slug,
                title: slug,
                implements: implements.parse().unwrap(),
                supersedes: supersedes.map(|s| s.parse().unwrap()),
                body: Some(body),
            },
        )
        .unwrap();
    }
    let review = rdm_ext_reviews::ops::create_review(
        &mut support::hosted(&mut store, &mut support::host().host()),
        rdm_ext_reviews::ops::CreateReview {
            project: "demo",
            author: "tester",
            target: "task/t".parse().unwrap(),
            body: Some("Summary: [design](rdm:phase/auth/1)."),
            implements: None,
            change_branch: None,
            follows: None,
            rechecked: &[],
            guidance: None,
        },
    )
    .unwrap();
    let id = review.frontmatter.id;
    for body in [
        "First: [design](rdm:phase/auth/phase-1-design).",
        "Second: [t](rdm:task/t).",
    ] {
        rdm_ext_reviews::ops::add_comment(
            &mut support::hosted(&mut store, &mut support::host().host()),
            rdm_ext_reviews::ops::AddComment {
                project: "demo",
                review_id: &id,
                body,
                ..Default::default()
            },
        )
        .unwrap();
    }
    store.commit().unwrap();
    let task_u = dir.path().join("projects/demo/tasks/u.md");
    let text = std::fs::read_to_string(&task_u).unwrap();
    std::fs::write(
        &task_u,
        text.replacen(
            "\n---\n",
            "\nsee_also: rdm:phase/auth/1\nextra:\n  refs:\n  - rdm:task/t\n---\n",
            1,
        ),
    )
    .unwrap();
    let runs = dir.path().join("projects/demo/runs");
    std::fs::create_dir_all(&runs).unwrap();
    std::fs::write(
        runs.join("2026-01-01-0000-abcd.md"),
        "---\nid: 2026-01-01-0000-abcd\nproject: demo\ndriver: dispatch-phase\ntask: t\nstatus: closed\nstarted: 2026-01-01T00:00:00Z\n---\nFor [t](rdm:task/t).\n",
    )
    .unwrap();
    (dir, id)
}

/// The `<li>` items of `html`'s "Referenced by" section, in order.
fn referenced_by_items(html: &str) -> Vec<&str> {
    let Some(start) = html.find(r#"<section id="referenced-by""#) else {
        return Vec::new();
    };
    let section = &html[start..];
    let section = &section[..section.find("</section>").unwrap()];
    section
        .split("<li>")
        .skip(1)
        .map(|item| &item[..item.find("</li>").unwrap()])
        .collect()
}

/// The entries are in the order of the kinds, which is the order `rdm`
/// registers their extensions in: roadmaps, tasks, plans, reviews, runs.
#[tokio::test]
async fn backlinks_embed_and_referenced_by_render_as_before() {
    use serde_json::json;
    let (dir, id) = seed_edge_corpus();
    let badge = |kind: &str, href: &str, title: &str| {
        format!(
            r#"<span class="badge badge-referenced-by-kind">{kind}</span> <a href="{href}">{title}</a>"#
        )
    };
    let review_hash = format!("/projects/demo/tasks/t#review-{id}");
    let comment = |n: u32| format!("/projects/demo/tasks/t#comment-{id}-c{n}");
    let cases = [
        (
            "/projects/demo/roadmaps/auth",
            json!([]),
            Value::Null,
            Vec::new(),
        ),
        (
            "/projects/demo/roadmaps/auth/phases/phase-1-design",
            json!([
                {"kind": "phase", "roadmap": "auth", "stem": "phase-2-build",
                 "document": "phase/auth/phase-2-build", "range_start": 6, "range_end": 32},
                {"kind": "task", "slug": "t", "document": "task/t", "range_start": 4, "range_end": 43},
                {"kind": "task", "slug": "u", "document": "task/u", "field": "see_also"},
                {"kind": "plan", "slug": "p", "document": "plan/p", "field": "implements"},
                {"kind": "review", "id": id, "comment": null, "document": format!("review/{id}"),
                 "range_start": 9, "range_end": 35},
                {"kind": "review", "id": id, "comment": 1, "document": format!("review/{id}#comment-1"),
                 "range_start": 7, "range_end": 46},
            ]),
            json!([
                {"href": "/projects/demo/roadmaps/auth/phases/phase-2-build", "title": "Phase 2: build"},
                {"href": "/projects/demo/tasks/t", "title": "t"},
                {"href": "/projects/demo/tasks/u", "title": "u"},
                {"href": "/projects/demo/docs/plan/p", "title": "p"},
                {"href": review_hash, "title": "Review by tester"},
                {"href": comment(1), "title": "Review by tester"},
            ]),
            vec![
                badge(
                    "Phase",
                    "/projects/demo/roadmaps/auth/phases/phase-2-build",
                    "Phase 2: build",
                ),
                badge("Task", "/projects/demo/tasks/t", "t"),
                badge("Task", "/projects/demo/tasks/u", "u"),
                badge("Plan", "/projects/demo/docs/plan/p", "p"),
                badge("Review", &review_hash, "Review by tester"),
                badge("Review", &comment(1), "Review by tester"),
            ],
        ),
        (
            "/projects/demo/tasks/t",
            json!([
                {"kind": "roadmap", "roadmap": "auth", "document": "roadmap/auth", "range_start": 6, "range_end": 21},
                {"kind": "phase", "roadmap": "auth", "stem": "phase-1-design",
                 "document": "phase/auth/phase-1-design", "range_start": 3, "range_end": 18},
                {"kind": "phase", "roadmap": "auth", "stem": "phase-1-design",
                 "document": "phase/auth/phase-1-design", "range_start": 25, "range_end": 46},
                {"kind": "task", "slug": "u", "document": "task/u", "field": "extra"},
                {"kind": "plan", "slug": "p", "document": "plan/p", "range_start": 7, "range_end": 22},
                {"kind": "plan", "slug": "q", "document": "plan/q", "field": "implements"},
                {"kind": "review", "id": id, "comment": 2, "document": format!("review/{id}#comment-2"),
                 "range_start": 8, "range_end": 23},
                {"kind": "run", "run": "2026-01-01-0000-abcd",
                 "document": "run/2026-01-01-0000-abcd", "range_start": 4, "range_end": 19},
            ]),
            // A run has no page to link to.
            json!([
                {"href": "/projects/demo/roadmaps/auth", "title": "auth"},
                {"href": "/projects/demo/roadmaps/auth/phases/phase-1-design", "title": "Phase 1: design"},
                {"href": "/projects/demo/tasks/u", "title": "u"},
                {"href": "/projects/demo/docs/plan/p", "title": "p"},
                {"href": "/projects/demo/docs/plan/q", "title": "q"},
                {"href": comment(2), "title": "Review by tester"},
            ]),
            vec![
                badge("Roadmap", "/projects/demo/roadmaps/auth", "auth"),
                badge(
                    "Phase",
                    "/projects/demo/roadmaps/auth/phases/phase-1-design",
                    "Phase 1: design",
                ),
                badge("Task", "/projects/demo/tasks/u", "u"),
                badge("Plan", "/projects/demo/docs/plan/p", "p"),
                badge("Plan", "/projects/demo/docs/plan/q", "q"),
                badge("Review", &comment(2), "Review by tester"),
            ],
        ),
    ];
    for (path, embedded, links, items) in cases {
        let json: Value =
            serde_json::from_str(&get(&dir, path, "application/hal+json").await).unwrap();
        assert_eq!(json["_embedded"]["backlinks"], embedded, "{path}");
        assert_eq!(json["_links"]["rdm:backlink"], links, "{path}");
        let html = get(&dir, path, "text/html").await;
        assert_eq!(referenced_by_items(&html), items, "{path}");
    }
}
