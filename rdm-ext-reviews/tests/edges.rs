//! Edges from review comments carry the comment number as their locator.
//!
//! Every review here is written through this crate's own operations, so the
//! edges come from comments the extension wrote: a link in a comment's body
//! is an edge at that comment, a comment's source-repository
//! `applied_commit` is a reference of that comment, and a comment's anchor
//! annotates code as that comment. Each is labelled
//! `review/<id>#comment-<n>`.

use rdm_core::model::ReviewTarget;
use rdm_ext_links::ops::{BacklinkRef, BacklinkTarget};
use rdm_ext_reviews::change::MemoryChangeSource;
use rdm_ext_reviews::model::{CommitRepo, ReviewCommentStatus, Verdict};
use rdm_ext_reviews::ops::{
    AddComment, AnchorRequest, CreateReview, OnAnchorFailure, UpdateComment, add_comment,
    add_comment_with_anchor, create_review, submit_review, update_comment,
};
use rdm_extkit::test_support::seed::{SeedTask, seed_task};
use rdm_kernel::edge::{EdgeFilter, LINKS_TO, Locator};
use rdm_kernel::kind::DocRef;
use rdm_kernel::link::Link;
use rdm_kernel::source::MemorySourceRepo;
use rdm_kernel::store::MemoryStore;

/// Every document link and review comment annotating `target`: the
/// annotation query, then the review comments
/// [`rdm_ext_reviews::comment_annotations`] finds for it, then the links'
/// `code_annotations` over those parts, as the server composes them.
fn code_annotations(
    store: &MemoryStore,
    source: &MemorySourceRepo,
    project: &str,
    target: &BacklinkTarget,
) -> rdm_ext_links::Result<Vec<rdm_ext_links::ops::CodeAnnotation>> {
    let query = rdm_ext_links::ops::annotation_query(source, target)?;
    let parts = rdm_ext_reviews::comment_annotations(kinds(), store, source, project, &query)
        .expect("the reviews this crate wrote parse");
    let table = rdm_ext_links::ops::project_edges(kinds(), store, project)?;
    rdm_ext_links::ops::code_annotations(kinds(), store, &table, source, project, target, parts)
}

/// The registry of the kinds core and the extensions that own them
/// declare: what these tests read plan-repo files through.
fn kinds() -> &'static rdm_kernel::kind::KindRegistry {
    static KINDS: std::sync::LazyLock<rdm_kernel::kind::KindRegistry> =
        std::sync::LazyLock::new(|| {
            rdm_host::ExtensionHost::builder(rdm_core::vocabulary::base_registry())
                .extension(Box::new(rdm_ext_tasks::TasksExtension::new()))
                .extension(Box::new(rdm_ext_roadmaps::RoadmapsExtension::new()))
                .extension(Box::new(rdm_ext_plans::PlansExtension::new()))
                .extension(Box::new(rdm_ext_reviews::ReviewsExtension::new()))
                .build()
                .into_kinds()
        });
    &KINDS
}

const PROJECT: &str = "demo";
const HEAD: &str = "1111111111111111111111111111111111111111";
const BASE: &str = "2222222222222222222222222222222222222222";
const FIX: &str = "3333333333333333333333333333333333333333";
const PLAN_FIX: &str = "4444444444444444444444444444444444444444";

/// A project with task `fix-it`.
fn setup() -> MemoryStore {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, PROJECT, "Demo").unwrap();
    seed_task(
        &mut store,
        SeedTask {
            project: PROJECT,
            slug: "fix-it",
            title: "Fix it",
            ..Default::default()
        },
    )
    .unwrap();
    store
}

/// A draft review of `target`, by the extension's own `create_review`.
fn start(store: &mut MemoryStore, target: ReviewTarget) -> String {
    create_review(
        &mut rdm_extkit::test_support::StoreItems::new(store, kinds()),
        CreateReview {
            project: PROJECT,
            author: "tester",
            target,
            body: None,
            implements: None,
            change_branch: None,
            follows: None,
            guidance: None,
        },
    )
    .unwrap()
    .frontmatter
    .id
}

/// Adds an unanchored comment with `body` to draft review `id`.
fn comment(store: &mut MemoryStore, id: &str, body: &str) {
    add_comment(
        &mut rdm_extkit::test_support::StoreItems::new(store, kinds()),
        AddComment {
            project: PROJECT,
            review_id: id,
            body,
            ..Default::default()
        },
    )
    .unwrap();
}

fn task_fix_it() -> ReviewTarget {
    "task/fix-it".parse().unwrap()
}

/// A review of `task/fix-it` whose comment 2 links `rdm:task/fix-it`.
fn review_linking_the_task(store: &mut MemoryStore) -> String {
    let id = start(store, task_fix_it());
    comment(store, &id, "Overall fine.");
    comment(store, &id, "But see [the task](rdm:task/fix-it) again.");
    id
}

#[test]
fn a_link_in_a_comment_body_is_an_edge_at_that_comment() {
    let mut store = setup();
    let id = review_linking_the_task(&mut store);
    let table = rdm_ext_links::ops::project_edges(kinds(), &store, PROJECT).unwrap();
    let edges: Vec<_> = table
        .read(&EdgeFilter::new().source_kind("review").rel(LINKS_TO))
        .into_iter()
        .filter(|edge| edge.target == Link::Doc(DocRef::new("task", "fix-it")))
        .collect();
    assert_eq!(edges.len(), 1, "{edges:?}");
    assert_eq!(edges[0].source, DocRef::new("review", id.as_str()));
    assert!(
        matches!(edges[0].locator, Locator::Part { number: 2, .. }),
        "{:?}",
        edges[0].locator
    );
}

#[test]
fn backlinks_name_the_comment_a_link_sits_in() {
    let mut store = setup();
    let id = review_linking_the_task(&mut store);
    let entries = rdm_ext_links::ops::backlinks(
        kinds(),
        &store,
        &rdm_ext_links::ops::project_edges(kinds(), &store, PROJECT).unwrap(),
        PROJECT,
        &BacklinkTarget::Item(DocRef::new("task", "fix-it")),
    )
    .unwrap();
    let from_reviews: Vec<String> = entries
        .iter()
        .map(|entry| entry.document.label())
        .filter(|label| label.starts_with("review/"))
        .collect();
    // The review's own `target` names the task too, at the review itself;
    // the body link is at its comment.
    assert!(
        from_reviews.contains(&format!("review/{id}#comment-2")),
        "{from_reviews:?}"
    );
    assert!(
        !from_reviews.contains(&format!("review/{id}#comment-1")),
        "{from_reviews:?}"
    );
}

#[test]
fn a_source_applied_commit_is_a_reference_of_its_comment() {
    let mut store = setup();
    let id = start(&mut store, task_fix_it());
    for body in ["One.", "Two.", "Three."] {
        comment(&mut store, &id, body);
    }
    submit_review(
        &mut rdm_extkit::test_support::StoreItems::new(&mut store, kinds()),
        PROJECT,
        &id,
        Some(Verdict::RequestChanges),
    )
    .unwrap();
    for (comment_id, sha, repo) in [
        (3, FIX, CommitRepo::Source),
        (2, PLAN_FIX, CommitRepo::Plan),
    ] {
        update_comment(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, kinds()),
            UpdateComment {
                project: PROJECT,
                review_id: &id,
                comment_id,
                status: Some(ReviewCommentStatus::Addressed),
                applied_commit: Some(sha),
                applied_commit_repo: Some(repo),
                ..Default::default()
            },
        )
        .unwrap();
    }
    let backlinks = |rev: &str| {
        rdm_ext_links::ops::backlinks(
            kinds(),
            &store,
            &rdm_ext_links::ops::project_edges(kinds(), &store, PROJECT).unwrap(),
            PROJECT,
            &BacklinkTarget::Commit {
                rev: rev.to_string(),
            },
        )
        .unwrap()
    };
    let entries = backlinks(FIX);
    assert_eq!(entries.len(), 1, "{entries:?}");
    assert_eq!(
        entries[0].document.label(),
        format!("review/{id}#comment-3")
    );
    assert!(
        matches!(
            entries[0].reference,
            BacklinkRef::Field {
                field: "applied_commit",
                ..
            }
        ),
        "{:?}",
        entries[0].reference
    );
    assert!(
        backlinks(PLAN_FIX).is_empty(),
        "a plan-repo applied_commit is not a source commit reference"
    );
}

#[test]
fn a_comment_anchor_annotates_code_as_its_comment() {
    let mut store = setup();
    let id = start(
        &mut store,
        ReviewTarget::Change {
            head: HEAD.to_string(),
            base: Some(BASE.to_string()),
        },
    );
    let source = MemorySourceRepo::new()
        .with_rev(HEAD, HEAD)
        .with_file(HEAD, "src/lib.rs", "fn untouched() {}\nfn touched() {}\n")
        .with_diff(
            BASE,
            HEAD,
            "src/lib.rs",
            "@@ -2 +2 @@\n-old\n+fn touched() {}\n",
        )
        .with_head(HEAD);
    let changes = MemoryChangeSource::new(source.clone());
    add_comment_with_anchor(
        &mut rdm_extkit::test_support::StoreItems::new(&mut store, kinds()),
        Some(&changes),
        AddComment {
            project: PROJECT,
            review_id: &id,
            body: "Why touch it?",
            ..Default::default()
        },
        AnchorRequest {
            quote: Some("fn touched() {}"),
            path: Some("src/lib.rs"),
            ..Default::default()
        },
        OnAnchorFailure::Refuse,
    )
    .unwrap();
    let annotations = code_annotations(
        &store,
        &source,
        PROJECT,
        &BacklinkTarget::Code {
            path: "src/lib.rs".to_string(),
            rev: None,
            lines: None,
        },
    )
    .unwrap();
    assert_eq!(annotations.len(), 1, "{annotations:?}");
    assert_eq!(
        annotations[0].document.label(),
        format!("review/{id}#comment-1")
    );
    assert_eq!(annotations[0].reference, BacklinkRef::Anchor);
    assert_eq!(
        annotations[0].level,
        rdm_core::kind_links::TargetLevel::Range
    );
}
