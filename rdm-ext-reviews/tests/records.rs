//! `review.records`: every review of a project as its document records it,
//! read through the host the way another extension reads it
//! (`rdm_extkit::items::PlanItems::reviews`).

use rdm_core::document::Document;
use rdm_core::item_ref::ItemRef;
use rdm_core::model::ReviewTarget;
use rdm_ext_reviews::ReviewsExtension;
use rdm_ext_reviews::model::{Review, ReviewComment, ReviewCommentStatus, ReviewState, Verdict};
use rdm_extkit::items::{Calls, PlanItems, ReviewRecord, TopLevel};
use rdm_host::{CallContext, ExtensionHost};
use rdm_kernel::store::{MemoryStore, RelPath, Store};
use serde_json::json;

/// The registry of the kinds core and the extensions that own them
/// declare: what these tests read plan-repo files through.
fn kinds() -> &'static rdm_kernel::kind::KindRegistry {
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

const PROJECT: &str = "demo";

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
/// comments, beside a task review whose id sorts first.
fn store() -> MemoryStore {
    let mut store = MemoryStore::new();
    rdm_core::ops::project::create_project(&mut store, PROJECT, "Demo").unwrap();
    let review = |id: &str, target, follows: Option<&str>, comments| Review {
        id: id.to_string(),
        author: "reviewer".to_string(),
        target,
        state: ReviewState::Submitted,
        verdict: Some(Verdict::Approve),
        created: "2026-09-13T12:00:00Z".parse().unwrap(),
        submitted: Some("2026-09-13T12:30:00Z".parse().unwrap()),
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
        guidance: None,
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
                Some("2026-09-13-1000-root"),
                vec![
                    comment(1, "First finding."),
                    ReviewComment {
                        gating: true,
                        ..comment(2, "Second finding.")
                    },
                ],
            ),
            "Looks right.",
        ),
        (
            review(
                "2026-09-13-0900-task",
                ReviewTarget::Item(ItemRef::Task {
                    slug: "solo".to_string(),
                }),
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
                unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
            },
        )
        .unwrap();
    }
    store
}

fn records(store: &mut MemoryStore, with_bodies: bool) -> Vec<ReviewRecord> {
    let mut host = ExtensionHost::builder(kinds())
        .extension(Box::new(ReviewsExtension::new()))
        .build();
    assert!(host.refusals().is_empty(), "{:?}", host.refusals());
    PlanItems::new(TopLevel::new(&mut host, store, CallContext::new(None)))
        .reviews(PROJECT, with_bodies)
        .unwrap()
}

#[test]
fn a_follow_up_change_review_round_trips_through_review_records() {
    let mut store = store();
    let records = records(&mut store, true);
    assert_eq!(
        records.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
        ["2026-09-13-0900-task", "2026-09-13-1200-tipp"],
        "records are sorted by id"
    );
    assert_eq!(
        records[1],
        ReviewRecord {
            id: "2026-09-13-1200-tipp".to_string(),
            author: "reviewer".to_string(),
            target: ReviewTarget::Change {
                head: "b".repeat(40),
                base: Some("a".repeat(40)),
            },
            state: ReviewState::Submitted.to_string(),
            verdict: Some(Verdict::Approve.to_string()),
            submitted: Some("2026-09-13T12:30:00Z".parse().unwrap()),
            implements: Some(ItemRef::Plan {
                slug: "plan-one".to_string(),
            }),
            follows: Some("2026-09-13-1000-root".to_string()),
            gating: vec![2],
            rechecked: vec!["rdm:review/2026-09-13-1000-root#c1".to_string()],
            guidance: None,
            body: "Looks right.\n".to_string(),
            comments: vec!["First finding.".to_string(), "Second finding.".to_string()],
        }
    );
    assert_eq!(
        records[0].target,
        ReviewTarget::Item(ItemRef::Task {
            slug: "solo".to_string()
        })
    );
    assert_eq!(records[0].implements, None);
    assert_eq!(records[0].follows, None);
}

#[test]
fn without_bodies_a_record_carries_no_body_and_no_comments() {
    let mut store = store();
    let records = records(&mut store, false);
    let tip = &records[1];
    assert_eq!(tip.body, "");
    assert!(tip.comments.is_empty(), "{:?}", tip.comments);
    assert_eq!(tip.gating, [2], "what the gate reads needs no bodies");
    assert_eq!(tip.rechecked, ["rdm:review/2026-09-13-1000-root#c1"]);
    assert_eq!(tip.follows.as_deref(), Some("2026-09-13-1000-root"));
    assert_eq!(
        tip.implements,
        Some(ItemRef::Plan {
            slug: "plan-one".to_string()
        })
    );
}

/// The JSON of `review.records`, and of the two review lists `plan.show`
/// builds from it, keeps a time's trailing zeros.
#[test]
fn a_submitted_time_reaches_review_records_and_plan_show_with_every_digit_it_had() {
    let mut store = MemoryStore::new();
    rdm_core::ops::project::create_project(&mut store, PROJECT, "Demo").unwrap();
    let head = "b".repeat(40);
    for (path, text) in [
        (
            "projects/demo/plans/plan-one.md",
            "---\nproject: demo\nplan: plan-one\ntitle: Plan one\nimplements: rdm:task/solo\nstatus: draft\ncreated: 2026-09-13\nupdated: 2026-09-13\n---\n\nThe plan.\n".to_string(),
        ),
        (
            "projects/demo/reviews/2026-09-13-1000-plan.md",
            "---\nid: 2026-09-13-1000-plan\nauthor: ed\ntarget:\n  kind: plan\n  slug: plan-one\nstate: submitted\nverdict: approve\ncreated: 2026-09-13T10:00:00Z\nsubmitted: 2026-09-13T10:00:05.120Z\ncomments: []\n---\n".to_string(),
        ),
        (
            "projects/demo/reviews/2026-09-13-1100-chng.md",
            format!(
                "---\nid: 2026-09-13-1100-chng\nauthor: ed\ntarget:\n  kind: change\n  head: {head}\nstate: submitted\nverdict: comment\ncreated: 2026-09-13T11:00:00Z\nsubmitted: 2026-09-13T11:00:05.123400Z\ncomments: []\nimplements: rdm:plan/plan-one\n---\n"
            ),
        ),
    ] {
        store
            .write(&RelPath::new(path).unwrap(), text)
            .unwrap();
    }
    store.commit().unwrap();

    let mut host = ExtensionHost::builder(rdm_core::vocabulary::base_registry())
        .extension(Box::new(rdm_ext_tasks::TasksExtension::new()))
        .extension(Box::new(rdm_ext_roadmaps::RoadmapsExtension::new()))
        .extension(Box::new(rdm_ext_plans::PlansExtension::new()))
        .extension(Box::new(ReviewsExtension::new()))
        .build();
    assert!(host.refusals().is_empty(), "{:?}", host.refusals());
    let mut calls = TopLevel::new(&mut host, &mut store, CallContext::new(None));

    let records = calls
        .call("review.records", json!({ "project": PROJECT }))
        .unwrap();
    assert_eq!(records[0]["submitted"], "2026-09-13T10:00:05.120Z");
    assert_eq!(records[1]["submitted"], "2026-09-13T11:00:05.123400Z");

    let plan = calls
        .call(
            "plan.show",
            json!({ "project": PROJECT, "slug": "plan-one" }),
        )
        .unwrap();
    assert_eq!(plan["reviews"][0]["id"], "2026-09-13-1000-plan", "{plan}");
    assert_eq!(plan["reviews"][0]["submitted"], "2026-09-13T10:00:05.120Z");
    assert_eq!(plan["change_reviews"][0]["head"], head, "{plan}");
    assert_eq!(
        plan["change_reviews"][0]["submitted"],
        "2026-09-13T11:00:05.123400Z"
    );
}
