//! The reviews extension reaches roadmaps, phases and tasks only through
//! the host's item operations: each item here exists only in the
//! `test-support` stand-in, never in the store, so a review started on one,
//! a comment scoped to one, the needs-review and blocked queues listing one
//! and a restamp writing one each prove the read or write went through the
//! host.

use rdm_core::item_ref::ItemRef;
use rdm_core::model::ReviewTarget;
use rdm_ext_reviews::model::{CommentDoc, CommentDocKind};
use rdm_ext_reviews::ops::{
    AddComment, CreateReview, DocUpdate, UpdateComment, add_comment, create_review,
    parse_comment_doc_ref, update_comment,
};
use rdm_ext_reviews::pending::{
    PendingReviewKind, Restamp, blocked_phases, pending_review_items, restamp,
};
use rdm_extkit::items::Hosted;
use rdm_extkit::test_support::{Items, ItemsStub, Phase, Task};
use rdm_host::{CallContext, ExtensionHost};
use rdm_kernel::store::MemoryStore;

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

fn store() -> MemoryStore {
    let mut store = MemoryStore::new();
    rdm_core::ops::project::create_project(&mut store, PROJECT, "Demo").unwrap();
    store
}

type CallLog = std::sync::Arc<std::sync::Mutex<Vec<String>>>;

fn host(tasks: Vec<Task>) -> (ExtensionHost<'static>, CallLog) {
    host_over(Items::tasks(tasks))
}

fn host_over(items: Items) -> (ExtensionHost<'static>, CallLog) {
    let (stub, calls) = ItemsStub::new(items);
    let host = ExtensionHost::builder(kinds())
        .extension(Box::new(stub))
        .build();
    assert!(host.refusals().is_empty(), "{:?}", host.refusals());
    (host, calls)
}

fn review_on(slug: &str) -> CreateReview<'static> {
    CreateReview {
        project: PROJECT,
        author: "tester",
        target: ReviewTarget::Item(ItemRef::Task {
            slug: slug.to_string(),
        }),
        body: None,
        implements: None,
        change_branch: None,
        follows: None,
        rechecked: &[],
        guidance: None,
    }
}

#[test]
fn a_review_starts_on_a_task_only_the_host_knows() {
    let (mut host, calls) = host(vec![Task::new("hosted", "open")]);
    let mut store = store();
    let mut hosted = Hosted::new(&mut store, &mut host, CallContext::new(None));
    let doc = create_review(&mut hosted, review_on("hosted")).unwrap();
    assert_eq!(doc.frontmatter.target.label(), "task/hosted");
    let err = create_review(&mut hosted, review_on("gone")).unwrap_err();
    assert_eq!(err.to_string(), "review target not found: task 'gone'");
    let log = calls.lock().unwrap();
    assert!(log[0].starts_with("task.get "), "{log:?}");
}

#[test]
fn the_needs_review_queue_lists_a_task_only_the_host_knows() {
    let mut stamped = Task::new("stamped", "needs-review");
    stamped.review_sha = Some("a".repeat(40));
    stamped.review_branch = Some("task/stamped".to_string());
    let (mut host, calls) = host(vec![stamped, Task::new("idle", "open")]);
    let mut store = store();
    let mut hosted = Hosted::new(&mut store, &mut host, CallContext::new(None));
    let items = pending_review_items(&mut hosted, PROJECT).unwrap();
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0].kind, PendingReviewKind::Task);
    assert_eq!(items[0].identifier, "stamped");
    assert_eq!(
        items[0].review_sha.as_deref(),
        Some("a".repeat(40).as_str())
    );
    assert_eq!(items[0].review_branch.as_deref(), Some("task/stamped"));
    assert_eq!(
        *calls.lock().unwrap(),
        [
            r#"roadmap.records {"project":"demo"}"#,
            r#"task.records {"project":"demo"}"#
        ]
    );
}

#[test]
fn a_restamp_writes_the_task_through_task_stamp_review() {
    let (mut host, calls) = host(vec![Task::new("stamped", "needs-review")]);
    let mut store = store();
    let mut hosted = Hosted::new(&mut store, &mut host, CallContext::new(None));
    let head = "b".repeat(40);
    restamp(
        &mut hosted,
        PROJECT,
        &Restamp {
            kind: PendingReviewKind::Task,
            identifier: "stamped".to_string(),
            branch: Some("task/stamped".to_string()),
        },
        &head,
    )
    .unwrap();
    assert_eq!(
        *calls.lock().unwrap(),
        [format!(
            r#"task.stamp-review {{"branch":"task/stamped","project":"demo","sha":"{head}","slug":"stamped"}}"#
        )]
    );
}

/// What every failure below reports: the host's own `host.unknown-operation`
/// for `op`, passed through unchanged as `Error::Host`.
fn assert_unoffered(err: rdm_ext_reviews::Error, op: &str) {
    assert!(matches!(err, rdm_ext_reviews::Error::Host(_)), "{err:?}");
    assert_eq!(err.class(), rdm_host::ErrorClass::NotFound);
    let message = err.to_string();
    let reported = err.into_extension_error();
    assert_eq!(reported.code, "host.unknown-operation");
    assert_eq!(reported.class, rdm_host::ErrorClass::NotFound);
    assert_eq!(reported.message, message);
    assert!(
        reported.message.contains(&format!("`{op}`")),
        "{reported:?}"
    );
}

#[test]
fn a_review_on_a_task_fails_in_a_host_without_task_operations() {
    let mut host = ExtensionHost::builder(kinds()).build();
    let mut store = store();
    let mut hosted = Hosted::new(&mut store, &mut host, CallContext::new(None));
    let err = create_review(&mut hosted, review_on("hosted")).unwrap_err();
    assert_unoffered(err, "task.get");
}

#[test]
fn the_needs_review_queue_fails_in_a_host_without_item_operations() {
    let mut host = ExtensionHost::builder(kinds()).build();
    let mut store = store();
    let mut hosted = Hosted::new(&mut store, &mut host, CallContext::new(None));
    let err = pending_review_items(&mut hosted, PROJECT).unwrap_err();
    assert_unoffered(err, "roadmap.records");
}

/// Roadmap `rm`: phase 1 `phase-1-review` in `needs-review`, phase 2
/// `phase-2-stuck` `blocked`, phase 3 `phase-3-open` `in-progress`.
fn phases() -> Items {
    let phase = |number, stem, status| Phase {
        roadmap: "rm",
        number,
        stem,
        status,
        started_head: None,
    };
    Items {
        phases: vec![
            phase(1, "phase-1-review", "needs-review"),
            phase(2, "phase-2-stuck", "blocked"),
            phase(3, "phase-3-open", "in-progress"),
        ],
        ..Items::default()
    }
}

fn review_of(target: ItemRef) -> CreateReview<'static> {
    CreateReview {
        target: ReviewTarget::Item(target),
        ..review_on("unused")
    }
}

fn roadmap(slug: &str) -> ItemRef {
    ItemRef::Roadmap {
        roadmap: slug.to_string(),
    }
}

fn phase(roadmap: &str, stem: &str) -> ItemRef {
    ItemRef::Phase {
        roadmap: roadmap.to_string(),
        stem: stem.to_string(),
    }
}

#[test]
fn a_review_starts_on_a_phase_only_the_host_knows() {
    let (mut host, calls) = host_over(phases());
    let mut store = store();
    let mut hosted = Hosted::new(&mut store, &mut host, CallContext::new(None));
    let doc = create_review(&mut hosted, review_of(phase("rm", "phase-1-review"))).unwrap();
    assert_eq!(doc.frontmatter.target.label(), "phase/rm/phase-1-review");
    let err = create_review(&mut hosted, review_of(phase("rm", "phase-9-gone"))).unwrap_err();
    assert_eq!(
        err.to_string(),
        "review target not found: phase 'phase-9-gone' in roadmap 'rm'"
    );
    let err = create_review(&mut hosted, review_of(phase("gone", "phase-1-review"))).unwrap_err();
    assert!(
        matches!(err, rdm_ext_reviews::Error::ReviewTargetMissing(_)),
        "{err:?}"
    );
    let log = calls.lock().unwrap();
    assert!(log[0].starts_with("phase.get "), "{log:?}");
}

#[test]
fn a_review_starts_on_a_roadmap_only_the_host_knows() {
    let (mut host, calls) = host_over(phases());
    let mut store = store();
    let mut hosted = Hosted::new(&mut store, &mut host, CallContext::new(None));
    let doc = create_review(&mut hosted, review_of(roadmap("rm"))).unwrap();
    assert_eq!(doc.frontmatter.target.label(), "roadmap/rm");
    let err = create_review(&mut hosted, review_of(roadmap("gone"))).unwrap_err();
    assert_eq!(err.to_string(), "review target not found: roadmap 'gone'");
    let log = calls.lock().unwrap();
    assert!(log[0].starts_with("roadmap.get "), "{log:?}");
}

#[test]
fn a_comment_is_scoped_to_a_phase_only_the_host_knows() {
    let (mut host, calls) = host_over(phases());
    let mut store = store();
    let mut hosted = Hosted::new(&mut store, &mut host, CallContext::new(None));
    let review = create_review(&mut hosted, review_of(roadmap("rm"))).unwrap();
    let id = review.frontmatter.id.clone();

    let scoped = parse_comment_doc_ref(&mut hosted, PROJECT, "rm", "phase/2").unwrap();
    assert_eq!(scoped.stem, "phase-2-stuck");
    let err = parse_comment_doc_ref(&mut hosted, PROJECT, "rm", "phase/9").unwrap_err();
    assert!(
        matches!(
            err,
            rdm_ext_reviews::Error::PhaseNotFound(ref n) if n == "9"
        ),
        "{err:?}"
    );
    let err = parse_comment_doc_ref(&mut hosted, PROJECT, "gone", "phase/1").unwrap_err();
    assert!(
        matches!(
            err,
            rdm_ext_reviews::Error::RoadmapNotFound(ref r) if r == "gone"
        ),
        "{err:?}"
    );

    let comment = |doc: CommentDoc| AddComment {
        project: PROJECT,
        review_id: &id,
        body: "Scoped.",
        doc: Some(doc),
        ..Default::default()
    };
    let doc = add_comment(&mut hosted, comment(scoped)).unwrap();
    assert_eq!(
        doc.frontmatter.comments[0].doc.as_ref().unwrap().stem,
        "phase-2-stuck"
    );
    let elsewhere = CommentDoc {
        kind: CommentDocKind::Phase,
        stem: "phase-9-gone".to_string(),
    };
    let err = add_comment(&mut hosted, comment(elsewhere.clone())).unwrap_err();
    assert_eq!(
        err.to_string(),
        "comment doc out of scope: phase 'phase-9-gone' is not part of roadmap 'rm'"
    );

    let rescoped = update_comment(
        &mut hosted,
        UpdateComment {
            project: PROJECT,
            review_id: &id,
            comment_id: 1,
            doc: DocUpdate::Set(CommentDoc {
                kind: CommentDocKind::Phase,
                stem: "phase-3-open".to_string(),
            }),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(
        rescoped.frontmatter.comments[0].doc.as_ref().unwrap().stem,
        "phase-3-open"
    );
    let err = update_comment(
        &mut hosted,
        UpdateComment {
            project: PROJECT,
            review_id: &id,
            comment_id: 1,
            doc: DocUpdate::Set(elsewhere),
            ..Default::default()
        },
    )
    .unwrap_err();
    assert!(
        matches!(err, rdm_ext_reviews::Error::CommentDocOutOfScope(_)),
        "{err:?}"
    );
    let log = calls.lock().unwrap();
    assert!(
        log.iter().any(|call| call.starts_with("phase.get ")),
        "{log:?}"
    );
}

#[test]
fn the_needs_review_queue_lists_a_phase_only_the_host_knows() {
    let (mut host, _calls) = host_over(phases());
    let mut store = store();
    let mut hosted = Hosted::new(&mut store, &mut host, CallContext::new(None));
    let items = pending_review_items(&mut hosted, PROJECT).unwrap();
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0].kind, PendingReviewKind::Phase);
    assert_eq!(items[0].identifier, "rm/phase-1-review");
    assert_eq!(items[0].title, "phase-1-review");
}

#[test]
fn a_restamp_writes_the_phase_through_phase_stamp_review() {
    let (mut host, calls) = host_over(phases());
    let mut store = store();
    let mut hosted = Hosted::new(&mut store, &mut host, CallContext::new(None));
    let head = "c".repeat(40);
    restamp(
        &mut hosted,
        PROJECT,
        &Restamp {
            kind: PendingReviewKind::Phase,
            identifier: "rm/phase-1-review".to_string(),
            branch: Some("roadmap/rm".to_string()),
        },
        &head,
    )
    .unwrap();
    assert_eq!(
        *calls.lock().unwrap(),
        [format!(
            r#"phase.stamp-review {{"branch":"roadmap/rm","project":"demo","roadmap":"rm","sha":"{head}","stem":"phase-1-review"}}"#
        )]
    );
}

#[test]
fn the_blocked_queue_lists_a_phase_only_the_host_knows() {
    let (mut host, calls) = host_over(phases());
    let mut store = store();
    let mut hosted = Hosted::new(&mut store, &mut host, CallContext::new(None));
    let items = blocked_phases(&mut hosted, PROJECT).unwrap();
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0].identifier, "rm/phase-2-stuck");
    assert_eq!(items[0].title, "phase-2-stuck");
    assert_eq!(items[0].reason, None);
    assert_eq!(
        *calls.lock().unwrap(),
        [r#"roadmap.records {"project":"demo"}"#]
    );
}

// ---------------------------------------------------------------------------
// Plans: the plan an omitted `--implements` names, and a plan review's
// verdict, go through the host's `plan.*` operations.
// ---------------------------------------------------------------------------

/// A host whose plan operations a stand-in serves for `plans`, which
/// exist only there.
fn plans_host(plans: Vec<rdm_extkit::test_support::StubPlan>) -> (ExtensionHost<'static>, CallLog) {
    let (stub, calls) = rdm_extkit::test_support::PlanReviewStub::new(plans, Vec::new());
    let host = ExtensionHost::builder(kinds())
        .extension(Box::new(stub))
        .build();
    assert!(host.refusals().is_empty(), "{:?}", host.refusals());
    (host, calls)
}

fn stub_plan(slug: &'static str, status: &'static str) -> rdm_extkit::test_support::StubPlan {
    rdm_extkit::test_support::StubPlan {
        slug,
        title: slug,
        status,
        implements: ItemRef::Task {
            slug: "hosted".to_string(),
        },
    }
}

#[test]
fn the_implemented_plan_is_inferred_from_a_plan_only_the_host_knows() {
    let (mut host, calls) = plans_host(vec![stub_plan("hosted-plan", "approved")]);
    let mut store = store();
    let mut hosted = Hosted::new(&mut store, &mut host, CallContext::new(None));
    let item = ItemRef::Task {
        slug: "hosted".to_string(),
    };
    let plan = rdm_ext_reviews::ops::infer_implemented_plan(&mut hosted, PROJECT, &item).unwrap();
    assert_eq!(
        plan,
        ItemRef::Plan {
            slug: "hosted-plan".to_string()
        }
    );
    assert!(
        !rdm_kernel::store::Store::exists(
            &store,
            &rdm_ext_plans::kind::plan_path(PROJECT, "hosted-plan")
        ),
        "the plan exists only in the stand-in"
    );
    assert_eq!(
        *calls.lock().unwrap(),
        [r#"plan.list {"implements":"task/hosted","project":"demo","status":"approved"}"#]
    );
}

/// Writes draft review `id` of plan `slug`, with a summary, straight to
/// the store: starting one checks that the plan's file exists, and a plan
/// here may exist only in a stand-in.
fn write_draft_plan_review(store: &mut MemoryStore, id: &str, slug: &str) {
    rdm_ext_reviews::io::write_review(
        store,
        PROJECT,
        id,
        &rdm_core::document::Document {
            frontmatter: rdm_ext_reviews::model::Review {
                id: id.to_string(),
                author: "tester".to_string(),
                target: ReviewTarget::Item(ItemRef::Plan {
                    slug: slug.to_string(),
                }),
                state: rdm_ext_reviews::model::ReviewState::Draft,
                verdict: None,
                created: rdm_kernel::Timestamp::now(),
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
}

#[test]
fn submitting_a_plan_review_applies_its_verdict_through_the_host() {
    let (mut host, calls) = plans_host(vec![stub_plan("hosted-plan", "draft")]);
    let mut store = store();
    let id = "2026-09-13-1000-plan";
    write_draft_plan_review(&mut store, id, "hosted-plan");
    let mut hosted = Hosted::new(&mut store, &mut host, CallContext::new(None));
    let doc = rdm_ext_reviews::ops::submit_review(
        &mut hosted,
        PROJECT,
        id,
        Some(rdm_ext_reviews::model::Verdict::Approve),
    )
    .unwrap();
    assert_eq!(
        doc.frontmatter.state,
        rdm_ext_reviews::model::ReviewState::Submitted
    );
    assert_eq!(
        *calls.lock().unwrap(),
        [r#"plan.apply-verdict {"project":"demo","slug":"hosted-plan","verdict":"approve"}"#]
    );
    assert!(
        !rdm_kernel::store::Store::exists(
            &store,
            &rdm_ext_plans::kind::plan_path(PROJECT, "hosted-plan")
        ),
        "the plan exists only in the stand-in"
    );
}

/// A build with the reviews extension and not the plans extension: with
/// no extension offering `plan.apply-verdict`, a plan review submits as a
/// review of a plan that no longer exists does — the review lands alone,
/// and the plan file, which nothing here applies a verdict to, is left as
/// it is.
#[test]
fn a_plan_review_submits_in_a_host_without_plan_operations() {
    use rdm_ext_plans::model::PlanStatus;
    use rdm_ext_reviews::model::{ReviewState, Verdict};
    for verdict in [Verdict::Approve, Verdict::RequestChanges, Verdict::Comment] {
        let mut host = ExtensionHost::builder(kinds()).build();
        let mut store = store();
        let day = jiff::civil::date(2026, 9, 13);
        rdm_ext_plans::io::write_plan(
            &mut store,
            PROJECT,
            "the-plan",
            &rdm_core::document::Document {
                frontmatter: rdm_ext_plans::model::Plan {
                    project: PROJECT.to_string(),
                    plan: "the-plan".to_string(),
                    title: "The plan".to_string(),
                    implements: ItemRef::Task {
                        slug: "hosted".to_string(),
                    },
                    supersedes: None,
                    status: PlanStatus::Draft,
                    created: day,
                    updated: day,
                },
                body: String::new(),
                unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
            },
        )
        .unwrap();
        let plan_path = rdm_ext_plans::kind::plan_path(PROJECT, "the-plan");
        let plan_before = rdm_kernel::store::Store::read(&store, &plan_path).unwrap();
        let id = "2026-09-13-1000-plan";
        write_draft_plan_review(&mut store, id, "the-plan");
        let mut hosted = Hosted::new(&mut store, &mut host, CallContext::new(None));
        let doc = rdm_ext_reviews::ops::submit_review(&mut hosted, PROJECT, id, Some(verdict))
            .unwrap_or_else(|err| panic!("{verdict}: {err:?}"));
        assert_eq!(doc.frontmatter.state, ReviewState::Submitted, "{verdict}");
        assert_eq!(doc.frontmatter.verdict, Some(verdict));
        assert_eq!(
            rdm_kernel::store::Store::read(&store, &plan_path).unwrap(),
            plan_before,
            "{verdict}: the plan is left as it is"
        );
    }
}
