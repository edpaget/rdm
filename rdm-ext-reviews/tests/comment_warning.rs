//! `review.comment` warns when the anchor it was asked for is refused and
//! the comment is stored whole-document instead, and only then.

use rdm_core::document::Document;
use rdm_core::item_ref::ItemRef;
use rdm_core::model::ReviewTarget;
use rdm_ext_plans::PlansExtension;
use rdm_ext_plans::model::{Plan, PlanStatus};
use rdm_ext_reviews::ReviewsExtension;
use rdm_ext_reviews::model::{Review, ReviewState};
use rdm_host::{CallContext, CallOutcome, ExtensionHost, Ports};
use rdm_kernel::Timestamp;
use rdm_kernel::store::{MemoryStore, Store, VersionedStore};
use serde_json::{Value, json};

const PROJECT: &str = "demo";
const PLAN: &str = "impl-login";
const REVIEW: &str = "2026-09-13-1000-plan";

fn host() -> ExtensionHost<'static> {
    let host = ExtensionHost::builder(rdm_core::vocabulary::base_registry())
        .extension(Box::new(ReviewsExtension::new()))
        .extension(Box::new(PlansExtension::new()))
        .build();
    assert!(host.refusals().is_empty(), "{:?}", host.refusals());
    host
}

/// A committed project with a plan and a draft review of it.
fn seeded() -> MemoryStore {
    let mut store = MemoryStore::new();
    rdm_core::ops::project::create_project(&mut store, PROJECT, "Demo").unwrap();
    let day = jiff::civil::date(2026, 9, 13);
    rdm_ext_plans::io::write_plan(
        &mut store,
        PROJECT,
        PLAN,
        &Document {
            frontmatter: Plan {
                project: PROJECT.to_string(),
                plan: PLAN.to_string(),
                title: "Implement login".to_string(),
                implements: ItemRef::Task {
                    slug: "fix-login".to_string(),
                },
                supersedes: None,
                status: PlanStatus::Draft,
                created: day,
                updated: day,
            },
            body: "## Approach\n\nHash the password.\n".to_string(),
            unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
        },
    )
    .unwrap();
    store.commit().unwrap();
    let created_commit = Some(store.head_sha().unwrap());
    rdm_ext_reviews::io::write_review(
        &mut store,
        PROJECT,
        REVIEW,
        &Document {
            frontmatter: Review {
                id: REVIEW.to_string(),
                author: "reviewer".to_string(),
                target: ReviewTarget::Item(ItemRef::Plan {
                    slug: PLAN.to_string(),
                }),
                state: ReviewState::Draft,
                verdict: None,
                created: Timestamp::now(),
                submitted: None,
                created_commit,
                implements: None,
                change_branch: None,
                follows: None,
                rechecked: Vec::new(),
                guidance: None,
                comments: Vec::new(),
            },
            body: String::new(),
            unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
        },
    )
    .unwrap();
    store.commit().unwrap();
    store
}

/// `review.comment` of the review with `extra` input, as a top-level call.
fn comment(store: &mut MemoryStore, extra: Value) -> Result<CallOutcome, String> {
    let mut input = json!({ "project": PROJECT, "review_id": REVIEW, "body": "Why?" });
    input
        .as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    let context = CallContext::new(Some("reviewer".to_string()));
    host()
        .call(Ports::new(store, &context), "review.comment", input)
        .map_err(|err| err.to_string())
}

#[test]
fn a_refused_anchor_stored_whole_document_is_warned_about() {
    let mut store = seeded();
    let outcome = comment(
        &mut store,
        json!({ "quote": "not in the plan", "on_anchor_failure": "whole-document" }),
    )
    .unwrap();
    assert_eq!(outcome.output["anchored"], false, "{}", outcome.output);
    assert_eq!(outcome.warnings.len(), 1, "{:?}", outcome.warnings);
    assert_eq!(outcome.warnings[0].code, "reviews.anchor-refused");
    assert!(
        outcome.warnings[0].message.starts_with("anchor refused (")
            && outcome.warnings[0]
                .message
                .ends_with("); stored whole-document"),
        "{}",
        outcome.warnings[0].message
    );
}

#[test]
fn an_anchor_kept_or_refused_outright_is_not_warned_about() {
    let mut store = seeded();
    let outcome = comment(
        &mut store,
        json!({ "quote": "Hash the password.", "on_anchor_failure": "whole-document" }),
    )
    .unwrap();
    assert_eq!(outcome.output["anchored"], true, "{}", outcome.output);
    assert!(outcome.warnings.is_empty(), "{:?}", outcome.warnings);

    let outcome = comment(&mut store, json!({})).unwrap();
    assert!(outcome.warnings.is_empty(), "{:?}", outcome.warnings);

    assert!(comment(&mut store, json!({ "quote": "not in the plan" })).is_err());
}
