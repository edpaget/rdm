//! The annotation views over what the links and reviews extensions answer.

use std::path::Path;

use axum::body::Body;
use axum::http::Request;
use rdm_host::{Extension, ExtensionError, ExtensionHost, Host, Manifest};
use rdm_kernel::link::Link;
use rdm_server::host::ServerHost;
use rdm_server::router::build_router;
use rdm_server::state::AppState;
use serde_json::{Value, json};
use tower::ServiceExt;

use rdm_core::item_ref::ItemRef;
use rdm_core::model::{AnchorState, ReviewTarget};
use rdm_ext_plans::model::{Plan, PlanStatus};
use rdm_ext_reviews::model::{
    Anchor, Review, ReviewComment, ReviewCommentStatus, ReviewState, Verdict,
};
use rdm_extkit::test_support::seed::{SeedTask, seed_task};
use rdm_store_fs::FsStore;

const HEAD: &str = "1111111111111111111111111111111111111111";

fn comment(id: u32, anchor: Option<Anchor>, state: Option<AnchorState>) -> ReviewComment {
    ReviewComment {
        id,
        doc: None,
        status: ReviewCommentStatus::Open,
        applied_commit: None,
        applied_commit_repo: None,
        anchor,
        anchor_state: state,
        intended_path: None,
        document: None,
        gating: false,
        body: "finding".to_string(),
        reply: None,
    }
}

/// The permalink AC at the view layer: with a forge `source.repo`, every
/// entry the contract returns renders a live href to that forge at its
/// pinned revision — with a `#L` fragment for a range, none for a file.
#[test]
fn every_annotation_links_out_to_the_forge_at_its_pinned_revision() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = FsStore::new(dir.path());
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "demo", "Demo").unwrap();
    let project = rdm_core::document::Document {
        frontmatter: rdm_core::model::Project {
            name: "demo".to_string(),
            title: "Demo".to_string(),
            source: Some(rdm_core::model::Source {
                repo: "https://github.com/acme/demo".to_string(),
                default_branch: None,
            }),
        },
        body: String::new(),
        unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
    };
    rdm_kernel::store::Store::write(
        &mut store,
        &rdm_kernel::store::RelPath::new("projects/demo/project.md").unwrap(),
        project.render().unwrap(),
    )
    .unwrap();
    seed_task(
        &mut store,
        SeedTask {
            project: "demo",
            slug: "linker",
            title: "Linker",
            priority: rdm_core::model::Priority::Medium,
            body: Some(&format!("See [l](rdm:src/src/lib.rs@{HEAD}#L2).")),
            ..Default::default()
        },
    )
    .unwrap();
    let today = jiff::Timestamp::now()
        .to_zoned_datetime(jiff::tz::TimeZone::UTC)
        .date();
    rdm_ext_plans::io::write_plan(
        &mut store,
        "demo",
        "p",
        &rdm_core::document::Document {
            frontmatter: Plan {
                project: "demo".to_string(),
                plan: "p".to_string(),
                title: "P".to_string(),
                implements: ItemRef::Task {
                    slug: "linker".to_string(),
                },
                supersedes: None,
                status: PlanStatus::Approved,
                created: today,
                updated: today,
            },
            body: String::new(),
            unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
        },
    )
    .unwrap();
    let mut file_comment = comment(2, None, Some(AnchorState::OutsideHunk));
    file_comment.intended_path = Some("src/lib.rs".to_string());
    rdm_ext_reviews::io::write_review(
        &mut store,
        "demo",
        "r1",
        &rdm_core::document::Document {
            frontmatter: Review {
                id: "r1".to_string(),
                author: "reviewer".to_string(),
                target: ReviewTarget::Change {
                    head: HEAD.to_string(),
                    base: None,
                },
                state: ReviewState::Submitted,
                verdict: Some(Verdict::Comment),
                created: rdm_kernel::Timestamp::now(),
                submitted: Some(rdm_kernel::Timestamp::now()),
                created_commit: None,
                implements: Some(ItemRef::Plan {
                    slug: "p".to_string(),
                }),
                change_branch: None,
                follows: None,
                rechecked: Vec::new(),
                guidance: None,
                comments: vec![
                    comment(
                        1,
                        Some(Anchor::FileQuote {
                            path: "src/lib.rs".to_string(),
                            quote: "fn two() {}".to_string(),
                            occurrence: 1,
                            start_line: 2,
                            end_line: 2,
                        }),
                        None,
                    ),
                    file_comment,
                ],
            },
            body: String::new(),
            unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
        },
    )
    .unwrap();
    rdm_kernel::store::Store::commit(&mut store).unwrap();

    // What `link.annotations` answers for `rdm:src/src/lib.rs` over a
    // source whose HEAD is `HEAD`: the task's body link, comment 1's
    // file-quote anchor, and comment 2's file-level fallback.
    let blob = format!("https://github.com/acme/demo/blob/{HEAD}/src/lib.rs");
    let annotations = vec![
        serde_json::json!({
            "kind": "task", "task": "linker", "document": "task/linker",
            "found_in": "body", "link": format!("rdm:src/src/lib.rs@{HEAD}#L2"),
            "level": "range", "web_url": format!("{blob}#L2"),
        }),
        serde_json::json!({
            "kind": "review", "id": "r1", "comment": 1, "document": "review/r1#comment-1",
            "found_in": "anchor", "link": format!("rdm:src/src/lib.rs@{HEAD}#L2"),
            "level": "range", "web_url": format!("{blob}#L2"),
        }),
        serde_json::json!({
            "kind": "review", "id": "r1", "comment": 2, "document": "review/r1#comment-2",
            "found_in": "anchor", "link": format!("rdm:src/src/lib.rs@{HEAD}"),
            "level": "file", "reason": "outside-hunk", "web_url": blob,
        }),
    ];

    let html = annotations_page(dir.path(), annotations.clone());
    let entries: Vec<&str> = html.split(r#"<li class="annotation">"#).skip(1).collect();
    assert_eq!(entries.len(), annotations.len(), "{html}");
    for (annotation, entry) in annotations.iter().zip(&entries) {
        let link = annotation["link"].as_str().unwrap();
        let expected_href = match &rdm_kernel::link::parse_in(crate::test_kinds(), link).unwrap() {
            Link::Code {
                lines: Some((a, None)),
                ..
            } => format!("{blob}#L{a}"),
            Link::Code {
                lines: Some((a, Some(b))),
                ..
            } => format!("{blob}#L{a}-L{b}"),
            _ => blob.clone(),
        };
        assert!(
            entry.contains(&format!(
                r#"class="rdm-link-code" target="_blank" rel="noopener" href="{expected_href}""#
            )),
            "{link}: {entry}"
        );
        assert!(entry.contains(&format!(r#"title="{link}""#)), "{entry}");
    }
    let provenance = |of: &str| {
        let shown = format!(r#"<span class="annotation-provenance">{of}</span>"#);
        entries.iter().find(|entry| entry.contains(&shown)).unwrap()
    };
    // The file-level entry is comment 2, degraded with its reason.
    let file = provenance("comment 2");
    assert!(file.contains(r#"<span class="badge badge-level-file">file</span>"#));
    assert!(
        file.contains(r#"<p class="anchor-label anchor-degraded">"#),
        "{file}"
    );
    // The review's annotator links to the implemented task's page.
    assert!(
        file.contains(r#"href="/projects/demo/tasks/linker#comment-r1-c2""#),
        "{file}"
    );
    let body = provenance("linked in body");
    assert!(
        body.contains(r#"<span class="badge badge-referenced-by-kind">Task</span>"#),
        "{body}"
    );
    assert!(!body.contains("anchor-label"), "{body}");
}

/// Stands in for the links extension: `link.annotations` answers the
/// annotations it is given.
struct Links(Vec<Value>);

impl Extension for Links {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        Ok(serde_json::from_value(json!({
            "name": "links",
            "version": "1.0.0",
            "api": "^0.1",
            "operations": [{
                "name": "link.annotations",
                "summary": "The annotations it is given",
                "input": { "type": "object" },
                "output": {},
                "mutates": false,
            }],
        }))
        .unwrap())
    }

    fn call(&mut self, _: &str, input: Value, _: &mut dyn Host) -> Result<Value, ExtensionError> {
        Ok(json!({ "target": input["reference"], "annotations": self.0 }))
    }
}

/// The annotations page of `src/lib.rs` over the plan repo at `root`, when
/// the links extension answers `annotations`.
fn annotations_page(root: &Path, annotations: Vec<Value>) -> String {
    let host = ServerHost::new(move || {
        ExtensionHost::builder(rdm_core::vocabulary::base_registry())
            .extension(Box::new(rdm_ext_roadmaps::RoadmapsExtension::new()))
            .extension(Box::new(rdm_ext_tasks::TasksExtension::new()))
            .extension(Box::new(rdm_ext_plans::PlansExtension::new()))
            .extension(Box::new(rdm_ext_reviews::ReviewsExtension::new()))
            .extension(Box::new(Links(annotations.clone())))
            .extension(Box::new(rdm_ext_web::WebExtension::new()))
    })
    .mount_at("web", "/");
    let state = AppState {
        host,
        plan_root: root.to_path_buf(),
        ..Default::default()
    };
    let request = Request::get("/projects/demo/annotations?target=src/src/lib.rs")
        .header("host", "localhost")
        .header("accept", "text/html")
        .body(Body::empty())
        .unwrap();
    tokio::runtime::Runtime::new().unwrap().block_on(async {
        let response = build_router(state).oneshot(request).await.unwrap();
        let status = response.status();
        let html = axum::body::to_bytes(response.into_body(), usize::MAX).await;
        let html = String::from_utf8(html.unwrap().to_vec()).unwrap();
        assert_eq!(status, 200, "{html}");
        html
    })
}
