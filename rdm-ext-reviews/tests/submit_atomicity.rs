//! Submitting a plan review writes the review and the plan's
//! verdict-derived status in one changeset, and a plan write that is
//! refused or fails leaves both documents as they were — through the
//! `review.submit` operation, and through a direct caller joined to a host
//! ([`Hosted`]), as `rdm review submit` and rdm-server run it.
//!
//! The plan's status is written by the real plans extension
//! (`plan.apply-verdict`); a refusal comes from a `pre-write` subscriber on
//! the `plan` kind.

use rdm_core::document::Document;
use rdm_core::item_ref::ItemRef;
use rdm_core::model::ReviewTarget;
use rdm_ext_plans::PlansExtension;
use rdm_ext_plans::model::{Plan, PlanStatus};
use rdm_ext_reviews::ReviewsExtension;
use rdm_ext_reviews::model::{Review, ReviewState, Verdict};
use rdm_extkit::items::Hosted;
use rdm_host::{
    CallContext, Event, EventDetail, EventName, Extension, ExtensionError, ExtensionHost, Host,
    Manifest, Ports, Reason, Subscription, Verdict as EventVerdict,
};
use rdm_kernel::Timestamp;
use rdm_kernel::store::{MemoryStore, RelPath, Store, VersionedStore};
use serde_json::{Value, json};

const PROJECT: &str = "demo";
const PLAN: &str = "impl-login";
const REVIEW: &str = "2026-09-13-1000-plan";

/// A subscriber refusing every write of a plan, before it is staged.
struct FrozenPlans;

impl Extension for FrozenPlans {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        rdm_extkit::Kit::new("frozen-plans").manifest_with(
            "0.1.0",
            Vec::new(),
            vec![Subscription {
                event: EventName::PreWrite,
                kinds: vec![rdm_core::vocabulary::PLAN.to_string()],
                detail: EventDetail::Refs,
            }],
        )
    }

    fn call(
        &mut self,
        op: &str,
        _raw: Value,
        _host: &mut dyn Host,
    ) -> Result<Value, ExtensionError> {
        Err(rdm_extkit::Kit::new("frozen-plans").unknown_operation(op))
    }

    fn event(
        &mut self,
        _event: &Event,
        _host: &mut dyn Host,
    ) -> Result<EventVerdict, ExtensionError> {
        Ok(EventVerdict::Refuse(vec![Reason {
            doc: None,
            message: "plans are frozen".to_string(),
        }]))
    }
}

/// The plans and reviews extensions, and with `frozen` the subscriber
/// refusing every plan write.
fn host(frozen: bool) -> ExtensionHost<'static> {
    let mut builder = ExtensionHost::builder(rdm_core::vocabulary::base_registry())
        .extension(Box::new(ReviewsExtension::new()))
        .extension(Box::new(PlansExtension::new()));
    if frozen {
        builder = builder.extension(Box::new(FrozenPlans));
    }
    let host = builder.build();
    assert!(host.refusals().is_empty(), "{:?}", host.refusals());
    host
}

fn plan_path() -> RelPath {
    rdm_ext_plans::kind::plan_path(PROJECT, PLAN)
}

fn review_path() -> RelPath {
    rdm_ext_reviews::kind::review_path(PROJECT, REVIEW)
}

/// A committed project with a draft plan and a draft review of it.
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
            body: "## Approach\n".to_string(),
            unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
        },
    )
    .unwrap();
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
                created_commit: None,
                implements: None,
                change_branch: None,
                follows: None,
                rechecked: Vec::new(),
                guidance: None,
                comments: Vec::new(),
            },
            body: "Looks right.".to_string(),
            unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
        },
    )
    .unwrap();
    store.commit().unwrap();
    store
}

/// [`seeded`], with the plan's frontmatter garbage.
fn seeded_with_an_unreadable_plan() -> MemoryStore {
    let mut store = seeded();
    store
        .write(&plan_path(), "---\nplan: [unclosed\n---\n".to_string())
        .unwrap();
    store.commit().unwrap();
    store
}

/// The review and plan files as `store` holds them.
fn files(store: &MemoryStore) -> (String, String) {
    (
        store.read(&review_path()).unwrap(),
        store.read(&plan_path()).unwrap(),
    )
}

/// Whether `store` has anything staged: committing it would move HEAD.
fn has_staged(store: &mut MemoryStore) -> bool {
    let head = store.head_sha().unwrap();
    store.commit().unwrap();
    store.head_sha().unwrap() != head
}

/// `review.submit` of the review with `verdict`, as a top-level call.
fn submit_op(
    host: &mut ExtensionHost<'static>,
    store: &mut MemoryStore,
    verdict: Verdict,
) -> Result<Value, String> {
    let context = CallContext::new(Some("reviewer".to_string()));
    host.call(
        Ports::new(store, &context),
        "review.submit",
        json!({ "project": PROJECT, "review_id": REVIEW, "verdict": verdict.to_string() }),
    )
    .map(|outcome| outcome.output)
    .map_err(|err| err.to_string())
}

/// `submit_review` of the review with `verdict`, joined to `host` inside
/// the caller's own mutation, as `rdm review submit` and rdm-server run it.
fn submit_hosted(
    host: &mut ExtensionHost<'static>,
    store: &mut MemoryStore,
    verdict: Verdict,
) -> Result<Document<Review>, rdm_ext_reviews::Error> {
    rdm_core::ops::mutate_with(store, |s| {
        rdm_ext_reviews::ops::submit_review(
            &mut Hosted::new(s, host, CallContext::new(None)),
            PROJECT,
            REVIEW,
            Some(verdict),
        )
    })
}

fn plan_status(store: &MemoryStore) -> PlanStatus {
    rdm_ext_plans::io::load_plan(store, PROJECT, PLAN)
        .unwrap()
        .frontmatter
        .status
}

#[test]
fn a_refused_plan_write_fails_review_submit_and_writes_nothing() {
    let mut store = seeded();
    let before = files(&store);
    let head = store.head_sha().unwrap();
    let err = submit_op(&mut host(true), &mut store, Verdict::Approve).unwrap_err();
    assert!(err.contains("plans are frozen"), "{err}");
    assert_eq!(store.head_sha().unwrap(), head, "nothing was committed");
    assert_eq!(files(&store), before);
    assert!(!has_staged(&mut store), "nothing is left staged");

    // The same submit with nothing refusing it approves the plan.
    submit_op(&mut host(false), &mut store, Verdict::Approve).unwrap();
    assert_eq!(plan_status(&store), PlanStatus::Approved);
}

#[test]
fn a_refused_plan_write_fails_a_hosted_submit_and_nothing_is_committed() {
    let mut store = seeded();
    let before = files(&store);
    let head = store.head_sha().unwrap();
    let err = submit_hosted(&mut host(true), &mut store, Verdict::Approve).unwrap_err();
    assert!(err.to_string().contains("plans are frozen"), "{err}");
    assert_eq!(store.head_sha().unwrap(), head, "nothing was committed");
    store.discard();
    assert_eq!(files(&store), before);

    // The same submit with nothing refusing it approves the plan.
    submit_hosted(&mut host(false), &mut store, Verdict::Approve).unwrap();
    assert_eq!(plan_status(&store), PlanStatus::Approved);
}

#[test]
fn a_plan_that_cannot_be_read_fails_the_submit_and_writes_nothing() {
    // Through the operation.
    let mut store = seeded_with_an_unreadable_plan();
    let before = files(&store);
    let head = store.head_sha().unwrap();
    let err = submit_op(&mut host(false), &mut store, Verdict::Approve).unwrap_err();
    assert!(
        err.contains(PLAN),
        "the plan's read error is reported: {err}"
    );
    assert_eq!(store.head_sha().unwrap(), head);
    assert_eq!(files(&store), before);
    assert!(!has_staged(&mut store));

    // Joined to the caller's mutation.
    let mut store = seeded_with_an_unreadable_plan();
    let before = files(&store);
    let head = store.head_sha().unwrap();
    let err = submit_hosted(&mut host(false), &mut store, Verdict::Approve).unwrap_err();
    assert!(err.to_string().contains(PLAN), "{err}");
    assert_eq!(store.head_sha().unwrap(), head);
    store.discard();
    assert_eq!(files(&store), before);
}

/// A `comment` verdict leaves a plan's status alone, so submitting one
/// never reads the plan: a plan that does not parse is no reason to fail.
#[test]
fn a_comment_on_a_plan_that_cannot_be_read_submits_and_leaves_the_plan_alone() {
    // Through the operation.
    let mut store = seeded_with_an_unreadable_plan();
    let (_, plan_before) = files(&store);
    let head = store.head_sha().unwrap();
    let output = submit_op(&mut host(false), &mut store, Verdict::Comment).unwrap();
    assert_eq!(output["state"], "submitted");
    assert_eq!(output["verdict"], "comment");
    assert_ne!(store.head_sha().unwrap(), head, "the review was committed");
    assert_eq!(files(&store).1, plan_before, "the plan is untouched");
    assert!(!has_staged(&mut store));

    // Joined to the caller's mutation.
    let mut store = seeded_with_an_unreadable_plan();
    let (_, plan_before) = files(&store);
    let doc = submit_hosted(&mut host(false), &mut store, Verdict::Comment).unwrap();
    assert_eq!(doc.frontmatter.state, ReviewState::Submitted);
    assert_eq!(doc.frontmatter.verdict, Some(Verdict::Comment));
    assert_eq!(files(&store).1, plan_before, "the plan is untouched");
    assert!(!has_staged(&mut store));
}

#[test]
fn an_approving_submit_writes_the_review_and_the_plan_in_one_changeset() {
    let mut store = seeded();
    let commits_before = store.revisions_of(&review_path()).unwrap().len();
    let head = store.head_sha().unwrap();
    let output = submit_op(&mut host(false), &mut store, Verdict::Approve).unwrap();
    assert_eq!(output["state"], "submitted");
    let new_head = store.head_sha().unwrap();
    assert_ne!(new_head, head, "the submit committed");
    for path in [review_path(), plan_path()] {
        let revisions = store.revisions_of(&path).unwrap();
        assert_eq!(
            revisions.last().map(|r| r.sha.as_str()),
            Some(new_head.as_str()),
            "{path:?} was written by the submit's one commit"
        );
    }
    assert_eq!(
        store.revisions_of(&review_path()).unwrap().len(),
        commits_before + 1,
        "one commit"
    );
    assert_eq!(plan_status(&store), PlanStatus::Approved);
    assert!(!has_staged(&mut store));
}
