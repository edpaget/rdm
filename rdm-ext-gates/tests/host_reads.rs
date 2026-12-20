//! The `reviewed` gate reads its plans and reviews through the host
//! (`plan.list`, `review.records`), never through the plan or review kind's
//! typed view: every plan and review here exists only in a stand-in
//! ([`PlanReviewStub`]), never in the store, so a gate that read the store
//! would find none.

use rdm_core::item_ref::ItemRef;
use rdm_core::model::ReviewTarget;
use rdm_ext_gates::{Error, GateDecision, ReviewedGate, check_reviewed_gate};
use rdm_extkit::items::Hosted;
use rdm_extkit::test_support::{PlanReviewStub, StubPlan, StubReview};
use rdm_host::{CallContext, Extension, ExtensionError, ExtensionHost, Host, Manifest};
use rdm_kernel::store::MemoryStore;
use serde_json::Value;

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

fn item() -> ItemRef {
    ItemRef::Task {
        slug: "hosted".to_string(),
    }
}

/// A committed project, and nothing else: no plan, no review.
fn store() -> MemoryStore {
    let mut store = MemoryStore::new();
    rdm_core::ops::project::create_project(&mut store, PROJECT, "Demo").unwrap();
    rdm_kernel::store::Store::commit(&mut store).unwrap();
    store
}

/// A host of the built-in kinds and, when `plans` and `reviews` are given,
/// a stand-in answering for them; with its call log.
fn host(
    stand_in: Option<(Vec<StubPlan>, Vec<StubReview>)>,
) -> (
    ExtensionHost<'static>,
    std::sync::Arc<std::sync::Mutex<Vec<String>>>,
) {
    let mut builder = ExtensionHost::builder(kinds());
    let calls = match stand_in {
        Some((plans, reviews)) => {
            let (stub, calls) = PlanReviewStub::new(plans, reviews);
            builder = builder.extension(Box::new(stub));
            calls
        }
        None => std::sync::Arc::default(),
    };
    let host = builder.build();
    assert!(host.refusals().is_empty(), "{:?}", host.refusals());
    (host, calls)
}

/// [`PlanReviewStub`] without `review.records`: it answers for the plans
/// extension and not the reviews extension.
struct PlansOnly(PlanReviewStub);

impl Extension for PlansOnly {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        let mut manifest = self.0.manifest()?;
        manifest.operations.retain(|op| op.name != "review.records");
        Ok(manifest)
    }

    fn call(&mut self, op: &str, raw: Value, host: &mut dyn Host) -> Result<Value, ExtensionError> {
        self.0.call(op, raw, host)
    }
}

/// A host of the built-in kinds and a stand-in offering `plan.list` over
/// `plans` but no `review.records`; with its call log.
fn plans_only_host(
    plans: Vec<StubPlan>,
) -> (
    ExtensionHost<'static>,
    std::sync::Arc<std::sync::Mutex<Vec<String>>>,
) {
    let (stub, calls) = PlanReviewStub::new(plans, Vec::new());
    let host = ExtensionHost::builder(kinds())
        .extension(Box::new(PlansOnly(stub)))
        .build();
    assert!(host.refusals().is_empty(), "{:?}", host.refusals());
    (host, calls)
}

/// The gate for [`item`], enforcing with no worktree observation.
fn gate(host: &mut ExtensionHost<'static>) -> rdm_ext_gates::Result<GateDecision> {
    let mut store = store();
    check_reviewed_gate(
        &mut Hosted::new(&mut store, host, CallContext::new(None)),
        PROJECT,
        &item(),
        &ReviewedGate::enforcing(None),
    )
}

fn approved_plan() -> StubPlan {
    StubPlan {
        slug: "hosted-plan",
        title: "Hosted plan",
        status: "approved",
        implements: item(),
    }
}

fn approving_change_review() -> StubReview {
    StubReview {
        state: "submitted",
        verdict: Some("approve"),
        implements: Some(ItemRef::Plan {
            slug: "hosted-plan".to_string(),
        }),
        ..StubReview::new(
            "2026-09-13-1000-host",
            ReviewTarget::Change {
                head: "a".repeat(40),
                base: None,
            },
        )
    }
}

#[test]
fn the_gate_is_satisfied_by_a_plan_and_review_only_the_host_knows() {
    let (mut host, calls) = host(Some((
        vec![approved_plan()],
        vec![approving_change_review()],
    )));
    assert_eq!(
        gate(&mut host).unwrap(),
        GateDecision::Satisfied {
            plan: "hosted-plan".to_string(),
            review_id: "2026-09-13-1000-host".to_string(),
        }
    );
    assert_eq!(
        *calls.lock().unwrap(),
        [
            r#"plan.list {"implements":"task/hosted","project":"demo","status":"approved"}"#,
            r#"review.records {"no_body":true,"project":"demo"}"#,
        ]
    );
}

#[test]
fn with_no_approved_plan_no_review_is_read() {
    let (mut host, calls) = host(Some((Vec::new(), vec![approving_change_review()])));
    let err = gate(&mut host).unwrap_err();
    assert!(matches!(err, Error::GateNoApprovedPlan(_)), "{err:?}");
    assert_eq!(
        *calls.lock().unwrap(),
        [r#"plan.list {"implements":"task/hosted","project":"demo","status":"approved"}"#]
    );
}

#[test]
fn a_host_without_plan_operations_fails_the_gate_closed() {
    let (mut host, _) = host(None);
    let err = gate(&mut host).unwrap_err();
    let Error::Host(err) = err else {
        panic!("the gate must fail with the host's error: {err:?}");
    };
    assert_eq!(err.code, "host.unknown-operation", "{err:?}");
}

#[test]
fn a_host_with_plan_list_but_no_review_records_fails_the_gate_closed() {
    let (mut host, calls) = plans_only_host(vec![approved_plan()]);
    let err = gate(&mut host).unwrap_err();
    let Error::Host(err) = err else {
        panic!("the gate must fail with the host's error: {err:?}");
    };
    assert_eq!(err.code, "host.unknown-operation", "{err:?}");
    assert!(err.message.contains("review.records"), "{err:?}");
    // The approved plan was found first: the gate refused for want of the
    // reviews, not of the plan.
    assert_eq!(
        *calls.lock().unwrap(),
        [r#"plan.list {"implements":"task/hosted","project":"demo","status":"approved"}"#]
    );
}
