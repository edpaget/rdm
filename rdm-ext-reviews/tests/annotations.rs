//! The `review.annotations` operation answers through the host exactly what
//! [`rdm_ext_reviews::comment_annotations`] computes over the same store and
//! source: the review comments anchored on a code location, each named by
//! its review and comment number.

use rdm_core::document::Document;
use rdm_core::kind_links::{AnnotationQuery, PartAnnotation};
use rdm_core::model::{AnchorState, ReviewTarget};
use rdm_ext_reviews::ReviewsExtension;
use rdm_ext_reviews::change::MemoryChangeSource;
use rdm_ext_reviews::model::{Anchor, Review, ReviewComment, ReviewCommentStatus, ReviewState};
use rdm_host::{CallContext, ExtensionHost, Ports, RepoPorts, Workspace};
use rdm_kernel::source::MemorySourceRepo;
use rdm_kernel::store::{MemoryStore, Store};
use serde_json::{Value, json};

/// The registry of the kinds the other owning extensions declare: what
/// [`through_the_host`] registers [`ReviewsExtension`] over.
fn others() -> &'static rdm_kernel::kind::KindRegistry {
    static KINDS: std::sync::LazyLock<rdm_kernel::kind::KindRegistry> =
        std::sync::LazyLock::new(|| {
            rdm_host::ExtensionHost::builder(rdm_core::vocabulary::base_registry())
                .extension(Box::new(rdm_ext_tasks::TasksExtension::new()))
                .extension(Box::new(rdm_ext_roadmaps::RoadmapsExtension::new()))
                .extension(Box::new(rdm_ext_plans::PlansExtension::new()))
                .build()
                .into_kinds()
        });
    &KINDS
}

/// [`others`] with the review kind: what these tests read plan-repo files
/// through.
fn kinds() -> &'static rdm_kernel::kind::KindRegistry {
    static KINDS: std::sync::LazyLock<rdm_kernel::kind::KindRegistry> =
        std::sync::LazyLock::new(|| {
            ExtensionHost::builder(others())
                .extension(Box::new(ReviewsExtension::new()))
                .build()
                .into_kinds()
        });
    &KINDS
}

const PROJECT: &str = "demo";
const HEAD: &str = "1111111111111111111111111111111111111111";
const LIB: &str = "src/lib.rs";
const REVIEW: &str = "2026-07-02-1000-rvw1";

fn comment(id: u32, anchor: Option<Anchor>, intended_path: Option<&str>) -> ReviewComment {
    ReviewComment {
        id,
        doc: None,
        status: ReviewCommentStatus::Open,
        applied_commit: None,
        applied_commit_repo: None,
        anchor_state: anchor.is_none().then_some(AnchorState::WholeDocument),
        anchor,
        intended_path: intended_path.map(str::to_string),
        document: None,
        gating: false,
        body: "A finding.".to_string(),
        reply: None,
    }
}

/// A change review at [`HEAD`] with a file-quote comment on `src/lib.rs`
/// (1), a whole-document comment on that file (2) and a whole-document
/// comment on the change (3).
fn seed() -> MemoryStore {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, PROJECT, "Demo").unwrap();
    let review = Document {
        frontmatter: Review {
            id: REVIEW.to_string(),
            author: "tester".to_string(),
            target: ReviewTarget::Change {
                head: HEAD.to_string(),
                base: None,
            },
            state: ReviewState::Submitted,
            verdict: None,
            created: "2026-07-02T10:00:00Z".parse().unwrap(),
            submitted: None,
            created_commit: None,
            implements: None,
            change_branch: None,
            follows: None,
            rechecked: Vec::new(),
            guidance: None,
            comments: vec![
                comment(
                    1,
                    Some(Anchor::FileQuote {
                        path: LIB.to_string(),
                        quote: "fn main() {}".to_string(),
                        occurrence: 1,
                        start_line: 1,
                        end_line: 1,
                    }),
                    None,
                ),
                comment(2, None, Some(LIB)),
                comment(3, None, None),
            ],
        },
        body: String::new(),
        unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
    };
    rdm_ext_reviews::io::write_review(&mut store, PROJECT, REVIEW, &review).unwrap();
    store.commit().unwrap();
    store
}

fn source() -> MemorySourceRepo {
    MemorySourceRepo::new()
        .with_file(HEAD, LIB, "fn main() {}\n")
        .with_head(HEAD)
}

/// The parts `review.annotations` answers for `query`, through a host over
/// [`ReviewsExtension`] with [`source`] attached as the source repository.
fn through_the_host(store: &mut MemoryStore, query: &AnnotationQuery) -> Value {
    let mut host = ExtensionHost::builder(others())
        .extension(Box::new(ReviewsExtension::new()))
        .build();
    assert!(host.refusals().is_empty(), "{:?}", host.refusals());
    let changes = MemoryChangeSource::new(source());
    let context = CallContext::new(None);
    let workspace = Workspace {
        source: RepoPorts {
            changes: Some(&changes),
            ..RepoPorts::default()
        },
        ..Workspace::default()
    };
    host.call(
        Ports::new(store, &context).with_workspace(workspace),
        "review.annotations",
        json!({ "project": PROJECT, "query": query }),
    )
    .unwrap()
    .output
}

/// [`PartAnnotation`]s as the operation prints them.
fn as_output(parts: &[PartAnnotation]) -> Value {
    json!({
        "parts": parts
            .iter()
            .map(|found| json!({
                "document": found.document.label(),
                "part": found.part,
                "target": found.target,
            }))
            .collect::<Vec<_>>()
    })
}

#[test]
fn the_annotations_operation_answers_what_comment_annotations_computes() {
    for query in [
        AnnotationQuery::Commit {
            rev: HEAD.to_string(),
        },
        AnnotationQuery::Path {
            path: LIB.to_string(),
            pinned: Some(HEAD.to_string()),
        },
    ] {
        let mut store = seed();
        let computed =
            rdm_ext_reviews::comment_annotations(kinds(), &store, &source(), PROJECT, &query)
                .unwrap();
        assert!(!computed.is_empty(), "{query:?} finds parts");
        let answered = through_the_host(&mut store, &query);
        assert_eq!(answered, as_output(&computed), "{query:?}");
    }
}

#[test]
fn the_annotations_operation_names_each_comment_by_its_review() {
    let mut store = seed();
    let answered = through_the_host(
        &mut store,
        &AnnotationQuery::Path {
            path: LIB.to_string(),
            pinned: None,
        },
    );
    let parts = answered["parts"].as_array().unwrap();
    let named: Vec<(&str, u64, &str)> = parts
        .iter()
        .map(|part| {
            (
                part["document"].as_str().unwrap(),
                part["part"].as_u64().unwrap(),
                part["target"]["level"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        named,
        [
            ("review/2026-07-02-1000-rvw1", 1, "range"),
            ("review/2026-07-02-1000-rvw1", 2, "file"),
        ]
    );
    assert_eq!(
        parts[0]["target"]["link"],
        format!("rdm:src/{LIB}@{HEAD}#L1")
    );
}
