//! `rdm-extkit`'s `test-support` stand-in reads review files generically,
//! through no typed view: this pins that what its `review.records` answers
//! is what the reviews extension itself answers.

use rdm_core::document::Document;
use rdm_core::item_ref::ItemRef;
use rdm_core::model::{ReviewGuidance, ReviewTarget};
use rdm_ext_reviews::ReviewsExtension;
use rdm_ext_reviews::model::{Review, ReviewComment, ReviewCommentStatus, ReviewState, Verdict};
use rdm_extkit::items::{Calls, TopLevel};
use rdm_extkit::test_support::StoreItems;
use rdm_host::{CallContext, ExtensionHost};
use rdm_kernel::frontmatter::UnknownKeys;
use rdm_kernel::store::{MemoryStore, Store};
use serde_json::json;

const PROJECT: &str = "demo";

/// The registry of the kinds core and the extensions that own them
/// declare: what the stand-in reads review files through.
fn kinds() -> &'static rdm_kernel::kind::KindRegistry {
    static KINDS: std::sync::LazyLock<rdm_kernel::kind::KindRegistry> =
        std::sync::LazyLock::new(|| host().into_kinds());
    &KINDS
}

fn host() -> ExtensionHost<'static> {
    let host = ExtensionHost::builder(rdm_core::vocabulary::base_registry())
        .extension(Box::new(ReviewsExtension::new()))
        .build();
    assert!(host.refusals().is_empty(), "{:?}", host.refusals());
    host
}

fn comment(id: u32, body: &str) -> ReviewComment {
    ReviewComment {
        anchor_state: None,
        intended_path: None,
        document: None,
        gating: false,
        id,
        doc: None,
        status: ReviewCommentStatus::Open,
        applied_commit: None,
        applied_commit_repo: None,
        anchor: None,
        body: body.to_string(),
        reply: None,
    }
}

/// A submitted follow-up change review implementing `plan-one`, with two
/// comments, beside a draft phase review whose id sorts first, committed.
fn store() -> MemoryStore {
    let mut store = MemoryStore::new();
    rdm_core::ops::project::create_project(&mut store, PROJECT, "Demo").unwrap();
    let review = |id: &str, target, state, verdict, follows: Option<&str>, comments| Review {
        id: id.to_string(),
        author: "reviewer".to_string(),
        target,
        state,
        verdict,
        created: "2026-09-13T12:00:00Z".parse().unwrap(),
        submitted: verdict.map(|_| "2026-09-13T12:30:00Z".parse().unwrap()),
        created_commit: None,
        implements: follows.map(|_| ItemRef::Plan {
            slug: "plan-one".to_string(),
        }),
        change_branch: None,
        follows: follows.map(str::to_string),
        rechecked: follows
            .map(|id| format!("rdm:review/{id}#c1"))
            .into_iter()
            .collect(),
        guidance: follows.map(|_| ReviewGuidance {
            revision: "a".repeat(40),
            documents: vec!["docs/guidance/testing.md".to_string()],
        }),
        comments,
    };
    for (doc, body) in [
        (
            review(
                "2026-09-13-1200-tipp",
                ReviewTarget::Change {
                    head: "b".repeat(40),
                    base: Some("a".repeat(40)),
                },
                ReviewState::Submitted,
                Some(Verdict::RequestChanges),
                Some("2026-09-13-1000-root"),
                vec![
                    comment(1, "First finding."),
                    ReviewComment {
                        gating: true,
                        ..comment(2, "Second finding.")
                    },
                ],
            ),
            "Looks close.",
        ),
        (
            review(
                "2026-09-13-0900-phse",
                ReviewTarget::Item(ItemRef::Phase {
                    roadmap: "rm".to_string(),
                    stem: "phase-1-core".to_string(),
                }),
                ReviewState::Draft,
                None,
                None,
                Vec::new(),
            ),
            "",
        ),
    ] {
        let id = doc.id.clone();
        rdm_ext_reviews::io::write_review(
            &mut store,
            PROJECT,
            &id,
            &Document {
                frontmatter: doc,
                body: body.to_string(),
                unknown: UnknownKeys::default(),
            },
        )
        .unwrap();
    }
    store.commit().unwrap();
    store
}

#[test]
fn review_records_answer_what_the_reviews_extension_answers() {
    for no_body in [false, true] {
        let input = json!({ "project": PROJECT, "no_body": no_body });
        let mut stand_in = store();
        let by_stand_in = StoreItems::new(&mut stand_in, kinds())
            .call("review.records", input.clone())
            .unwrap();
        let mut real = store();
        let mut host = host();
        let by_extension = TopLevel::new(&mut host, &mut real, CallContext::new(None))
            .call("review.records", input)
            .unwrap();
        assert_eq!(by_stand_in, by_extension, "no_body: {no_body}");
    }
}
