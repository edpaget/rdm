//! The annotation views over what the links and reviews extensions answer.

use rdm_host::ExtensionError;
use rdm_kernel::link::Link;
use rdm_server::annotation_views::{self, AnnotationView};
use serde_json::Value;

use crate::support::TestSession;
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
    let today = chrono::Utc::now().date_naive();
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
                created: chrono::Utc::now(),
                submitted: Some(chrono::Utc::now()),
                created_commit: None,
                implements: Some(ItemRef::Plan {
                    slug: "p".to_string(),
                }),
                change_branch: None,
                follows: None,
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

    let views = annotation_page(
        &mut crate::test_session_at(dir.path()),
        "demo",
        &annotations,
    )
    .unwrap();
    for (annotation, view) in annotations.iter().zip(&views) {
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
            view.permalink_html.contains(&format!(
                r#"class="rdm-link-code" target="_blank" rel="noopener" href="{expected_href}""#
            )),
            "{}: {}",
            link,
            view.permalink_html
        );
        assert!(
            view.permalink_html.contains(&format!(r#"title="{link}""#)),
            "{}",
            view.permalink_html
        );
    }
    // The file-level entry is comment 2, degraded with its reason.
    let file = views.iter().find(|v| v.level == "file").unwrap();
    assert_eq!(file.provenance, "comment 2");
    assert_eq!(
        file.degradation.as_ref().map(|d| d.class),
        Some("anchor-degraded")
    );
    // The review's annotator links to the implemented task's page.
    assert_eq!(
        file.annotator.as_ref().unwrap().href,
        "/projects/demo/tasks/linker#comment-r1-c2"
    );
    let body = views
        .iter()
        .find(|v| v.provenance == "linked in body")
        .unwrap();
    assert_eq!(body.annotator.as_ref().unwrap().kind_label, "Task");
    assert!(body.degradation.is_none());
}

/// [`annotation_views::annotation_page`] in `session`.
fn annotation_page(
    session: &mut TestSession,
    project: &str,
    annotations: &[Value],
) -> Result<Vec<AnnotationView>, ExtensionError> {
    let (project, annotations) = (project.to_string(), annotations.to_vec());
    session.run(move |session| annotation_views::annotation_page(session, &project, &annotations))
}
