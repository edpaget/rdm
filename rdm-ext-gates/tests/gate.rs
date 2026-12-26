//! Coverage of the write-time `reviewed` transition gate.
//!
//! Everything here runs against [`MemoryStore`] plus a local
//! [`MemoryWorktreeProbe`] that answers with [`WorktreeObservation`] values
//! built directly — no git, no filesystem, and no dependency on the
//! worktrees extension that produces observations in rdm: the three
//! preconditions, their fixed evaluation order, and the fail-closed branches
//! are all exercisable as pure logic over the observation as data.
//!
//! A test describes the gate as a [`Gate`]: enforcing over a probe, or
//! disabled, with an optional override. Each evaluation takes the probe's
//! answer once, as a writer does before its write, and hands the gate that
//! [`WorktreeObservation`]. The gated writes are [`decide`] plus one write
//! stamping its decision, the pair every surface runs.
//!
//! The gate reads plans and reviews through `plan.list` and
//! `review.records`, so every evaluation runs joined to a host of the real
//! plans and reviews extensions ([`gate_host`]) over the test's store.

use jiff::civil::{Date, date};
use rdm_core::document::Document;
use rdm_core::item_ref::ItemRef;
use rdm_core::model::*;
use rdm_core::ops::GateOverrideUpdate;
use rdm_core::worktree::{WorktreeCheck, WorktreeObservation};
use rdm_ext_gates::{Error, GateDecision, ReviewedGate};
use rdm_ext_plans::model::{Plan, PlanStatus};
use rdm_ext_reviews::model::*;
use rdm_ext_roadmaps::model::*;
use rdm_ext_tasks::model::{Task, TaskStatus};
use rdm_extkit::items::{Calls, Hosted};
use rdm_host::{CallContext, ExtensionError, ExtensionHost};
use rdm_kernel::Timestamp;
use rdm_kernel::store::{MemoryStore, Store};
use serde_json::json;

/// The worktree observations a test seeds, per item: what the worktrees
/// extension would answer, built as data. An item seeded with nothing is
/// the probe's benign miss.
#[derive(Debug, Default, Clone)]
struct MemoryWorktreeProbe {
    /// `item.label()` → the check to report.
    known: std::collections::HashMap<String, WorktreeCheck>,
    /// `item.label()`s whose probe fails outright.
    errors: Vec<String>,
}

impl MemoryWorktreeProbe {
    /// No worktrees: every observation is a benign miss.
    fn new() -> Self {
        Self::default()
    }

    /// Seeds `item` as having a worktree at `path` with these `dirty`
    /// paths (an empty slice = clean).
    fn with_worktree(mut self, item: &ItemRef, path: &str, dirty: &[&str]) -> Self {
        self.known.insert(
            item.label(),
            WorktreeCheck {
                path: path.to_string(),
                head: None,
                branch: None,
                dirty: dirty.iter().map(|s| (*s).to_string()).collect(),
                truncated: 0,
                observable: true,
            },
        );
        self
    }

    /// Sets the observed HEAD of a seeded worktree.
    fn with_head(mut self, item: &ItemRef, head: &str) -> Self {
        if let Some(check) = self.known.get_mut(&item.label()) {
            check.head = Some(head.to_string());
        }
        self
    }

    /// Seeds `item` as unobservable: the probe failed.
    fn with_error(mut self, item: &ItemRef) -> Self {
        self.errors.push(item.label());
        self
    }

    /// The observation of `item`, as a writer hands it to the gate.
    fn observe(&self, item: &ItemRef) -> WorktreeObservation {
        let label = item.label();
        if self.errors.contains(&label) {
            return WorktreeObservation::Error {
                message: format!("git error: simulated probe failure for {label}"),
            };
        }
        match self.known.get(&label) {
            Some(check) => WorktreeObservation::Check(check.clone()),
            None => WorktreeObservation::None,
        }
    }
}

/// The gate a test evaluates a write against.
struct Gate<'a> {
    enabled: bool,
    probe: Option<&'a MemoryWorktreeProbe>,
    over: Option<(&'a str, &'a str)>,
}

impl<'a> Gate<'a> {
    /// A gate enforcing over `probe`, observed at each evaluation.
    fn enforcing(probe: Option<&'a MemoryWorktreeProbe>) -> Self {
        Gate {
            enabled: true,
            probe,
            over: None,
        }
    }

    /// A gate that is not enforcing.
    fn disabled() -> Self {
        Gate {
            enabled: false,
            probe: None,
            over: None,
        }
    }

    /// The gate with an operator override of `reason` by `actor`.
    fn with_override(mut self, reason: &'a str, actor: &'a str) -> Self {
        self.over = Some((reason, actor));
        self
    }

    /// The [`ReviewedGate`] one write of `item` is evaluated against: the
    /// probe observed once, now.
    fn on(&self, item: &ItemRef) -> ReviewedGate {
        let observed = self.probe.map(|probe| probe.observe(item));
        let gate = if self.enabled {
            ReviewedGate::enforcing(observed)
        } else {
            ReviewedGate::disabled()
        };
        match self.over {
            Some((reason, actor)) => gate.with_override(reason, actor),
            None => gate,
        }
    }
}

/// A host of the built-in kinds, the tasks and roadmaps extensions
/// declaring the task, roadmap and phase kinds, and the real plans and
/// reviews extensions, whose `plan.list` and
/// `review.records` the gate reads.
fn gate_host() -> ExtensionHost<'static> {
    let host = ExtensionHost::builder(rdm_core::vocabulary::base_registry())
        .extension(Box::new(rdm_ext_tasks::TasksExtension::new()))
        .extension(Box::new(rdm_ext_roadmaps::RoadmapsExtension::new()))
        .extension(Box::new(rdm_ext_plans::PlansExtension::new()))
        .extension(Box::new(rdm_ext_reviews::ReviewsExtension::new()))
        .build();
    assert!(host.refusals().is_empty(), "{:?}", host.refusals());
    host
}

/// Runs `f` over `store` joined to [`gate_host`].
fn with_host<T>(
    store: &mut MemoryStore,
    f: impl FnOnce(&mut Hosted<'_, '_, MemoryStore>) -> T,
) -> T {
    let mut host = gate_host();
    f(&mut Hosted::new(store, &mut host, CallContext::new(None)))
}

/// [`rdm_ext_gates::decide`] over a copy of `store` joined to [`gate_host`].
fn decide(
    store: &MemoryStore,
    project: &str,
    item: &ItemRef,
    lands_on_reviewed: bool,
    gate: &ReviewedGate,
) -> rdm_ext_gates::Result<GateOverrideUpdate> {
    with_host(&mut store.clone(), |calls| {
        rdm_ext_gates::decide(calls, project, item, lands_on_reviewed, gate)
    })
}

/// [`rdm_ext_gates::check_reviewed_gate`] for `item` under `gate`, over a
/// copy of `store` joined to [`gate_host`].
fn check_reviewed_gate(
    store: &MemoryStore,
    project: &str,
    item: &ItemRef,
    gate: &Gate<'_>,
) -> rdm_ext_gates::Result<GateDecision> {
    check_reviewed_gate_with(store, project, item, &gate.on(item))
}

/// [`rdm_ext_gates::check_reviewed_gate`] under `gate` as built, over a copy
/// of `store` joined to [`gate_host`].
fn check_reviewed_gate_with(
    store: &MemoryStore,
    project: &str,
    item: &ItemRef,
    gate: &ReviewedGate,
) -> rdm_ext_gates::Result<GateDecision> {
    with_host(&mut store.clone(), |calls| {
        rdm_ext_gates::check_reviewed_gate(calls, project, item, gate)
    })
}

/// A phase status write under `gate`: the gate's decision, then one write
/// stamping it.
fn update_phase_gated(
    store: &mut MemoryStore,
    project: &str,
    roadmap: &str,
    stem: &str,
    status: Option<PhaseStatus>,
    gate: &Gate<'_>,
) -> rdm_ext_gates::Result<Document<Phase>> {
    let item = ItemRef::Phase {
        roadmap: roadmap.to_string(),
        stem: stem.to_string(),
    };
    let update = decide(
        &*store,
        project,
        &item,
        status == Some(PhaseStatus::Reviewed),
        &gate.on(&item),
    )?;
    Ok(
        write_phase_status(store, project, roadmap, stem, status, update)
            .expect("the gated phase write lands"),
    )
}

/// One phase write straight through the phase kind's typed view, the phase
/// operations living in the roadmaps extension: `status` as a phase status
/// write applies it (stamping `completed` on a terminal status it was not
/// already at, clearing `completed`, `commit` and the review stamps
/// otherwise), and `gate_override` in lockstep with it.
fn write_phase_status(
    store: &mut impl Store,
    project: &str,
    roadmap: &str,
    stem: &str,
    status: Option<PhaseStatus>,
    gate_override: GateOverrideUpdate,
) -> rdm_ext_roadmaps::Result<Document<Phase>> {
    let mut doc = rdm_ext_roadmaps::io::load_phase(store, project, roadmap, stem)?;
    let phase = &mut doc.frontmatter;
    gate_override.apply(
        &mut phase.gate_override,
        status.is_some(),
        status == Some(PhaseStatus::Reviewed),
    );
    if let Some(status) = status
        && !(status.is_terminal() && phase.status == status)
    {
        phase.status = status;
        phase.completed = status
            .is_terminal()
            .then(|| jiff::ZonedDateTime::now().date());
        phase.commit = None;
        phase.review_sha = None;
        phase.review_branch = None;
    }
    rdm_ext_roadmaps::io::write_phase(store, project, roadmap, stem, &doc)?;
    Ok(doc)
}

/// A task status write under `gate`: the gate's decision, then one write
/// stamping it.
fn update_task_gated(
    store: &mut MemoryStore,
    project: &str,
    slug: &str,
    status: Option<TaskStatus>,
    gate: &Gate<'_>,
) -> rdm_ext_gates::Result<Document<Task>> {
    let item = ItemRef::Task {
        slug: slug.to_string(),
    };
    let update = decide(
        &*store,
        project,
        &item,
        status == Some(TaskStatus::Reviewed),
        &gate.on(&item),
    )?;
    Ok(
        write_task_status(store, project, slug, status, None, update)
            .expect("the gated task write"),
    )
}

/// One task write straight through the task kind's typed view, the task
/// operations living in the tasks extension: `status` (stamping or clearing
/// `completed` with it), `tags` when given, and `gate_override` applied in
/// lockstep with the status as a task status write applies it — `Set` and
/// `Clear` unconditionally, `ClearOnLeavingReviewed` dropping the override
/// on a status change away from `reviewed`.
fn write_task_status(
    store: &mut impl Store,
    project: &str,
    slug: &str,
    status: Option<TaskStatus>,
    tags: Option<Vec<String>>,
    gate_override: GateOverrideUpdate,
) -> rdm_ext_tasks::Result<Document<Task>> {
    let mut doc = rdm_ext_tasks::io::load_task(store, project, slug)?;
    match gate_override {
        GateOverrideUpdate::Keep => {}
        GateOverrideUpdate::Set(o) => doc.frontmatter.gate_override = Some(o),
        GateOverrideUpdate::Clear => doc.frontmatter.gate_override = None,
        GateOverrideUpdate::ClearOnLeavingReviewed => {
            if status.is_some_and(|s| s != TaskStatus::Reviewed) {
                doc.frontmatter.gate_override = None;
            }
        }
    }
    if let Some(status) = status {
        doc.frontmatter.status = status;
        doc.frontmatter.completed = status
            .is_terminal()
            .then(|| jiff::ZonedDateTime::now().date());
    }
    if let Some(tags) = tags {
        doc.frontmatter.tags = Some(tags);
    }
    rdm_ext_tasks::io::write_task(store, project, slug, &doc)?;
    Ok(doc)
}

const PROJECT: &str = "demo";
const ROADMAP: &str = "gates";
const STEM: &str = "phase-1-enforce";

fn day() -> Date {
    date(2026, 9, 13)
}

fn phase_item() -> ItemRef {
    ItemRef::Phase {
        roadmap: ROADMAP.to_string(),
        stem: STEM.to_string(),
    }
}

fn task_item(slug: &str) -> ItemRef {
    ItemRef::Task {
        slug: slug.to_string(),
    }
}

/// A project with one roadmap, one phase, and one task.
fn seed() -> MemoryStore {
    let mut store = MemoryStore::new();
    rdm_core::ops::project::create_project(&mut store, PROJECT, "Demo").unwrap();
    rdm_ext_roadmaps::io::write_roadmap(
        &mut store,
        PROJECT,
        ROADMAP,
        &Document {
            frontmatter: Roadmap {
                project: PROJECT.to_string(),
                roadmap: ROADMAP.to_string(),
                title: "Gates".to_string(),
                phases: vec![STEM.to_string()],
                dependencies: None,
                priority: None,
                tags: None,
            },
            body: String::new(),
            unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
        },
    )
    .unwrap();
    rdm_ext_roadmaps::io::write_phase(
        &mut store,
        PROJECT,
        ROADMAP,
        STEM,
        &Document {
            frontmatter: Phase {
                phase: 1,
                title: "Enforce".to_string(),
                status: PhaseStatus::NeedsReview,
                tags: None,
                completed: None,
                commit: None,
                review_sha: None,
                review_branch: None,
                started_head: None,
                difficulty: None,
                model: None,
                blocked_reason: None,
                gate_override: None,
            },
            body: String::new(),
            unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
        },
    )
    .unwrap();
    rdm_ext_tasks::io::write_task(
        &mut store,
        PROJECT,
        "solo",
        &Document {
            frontmatter: Task {
                project: PROJECT.to_string(),
                title: "Solo".to_string(),
                status: TaskStatus::NeedsReview,
                priority: Priority::Medium,
                created: day(),
                tags: None,
                fingerprints: None,
                completed: None,
                commit: None,
                review_sha: None,
                review_branch: None,
                started_head: None,
                close_reason: None,
                gate_override: None,
            },
            body: String::new(),
            unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
        },
    )
    .unwrap();
    store
}

/// Writes a plan implementing `item` with the given status.
fn add_plan(store: &mut MemoryStore, slug: &str, item: &ItemRef, status: PlanStatus) {
    rdm_ext_plans::io::write_plan(
        store,
        PROJECT,
        slug,
        &Document {
            frontmatter: Plan {
                project: PROJECT.to_string(),
                plan: slug.to_string(),
                title: format!("Plan {slug}"),
                implements: item.clone(),
                supersedes: None,
                status,
                created: day(),
                updated: day(),
            },
            body: String::new(),
            unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
        },
    )
    .unwrap();
}

/// Writes a `change/<sha>` review whose `implements` names `plan_slug`.
fn add_change_review(
    store: &mut MemoryStore,
    id: &str,
    plan_slug: &str,
    verdict: Option<Verdict>,
    state: ReviewState,
) {
    rdm_ext_reviews::io::write_review(
        store,
        PROJECT,
        id,
        &Document {
            frontmatter: Review {
                id: id.to_string(),
                author: "reviewer".to_string(),
                target: ReviewTarget::Change {
                    head: "a".repeat(40),
                    base: None,
                },
                state,
                verdict,
                created: Timestamp::now(),
                submitted: None,
                created_commit: None,
                implements: Some(ItemRef::Plan {
                    slug: plan_slug.to_string(),
                }),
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

// ---------------------------------------------------------------------------
// AC1 — the three refusals, their order, and the success path
// ---------------------------------------------------------------------------

#[test]
fn a_disabled_gate_never_fires() {
    let store = seed();
    let d = check_reviewed_gate(&store, PROJECT, &phase_item(), &Gate::disabled()).unwrap();
    assert_eq!(d, GateDecision::NotApplicable);
}

#[test]
fn a_disabled_gate_refuses_an_override_rather_than_dropping_it() {
    // An override against a gate that is not enforcing has nothing to bypass.
    // Honoring it as a no-op would discard the reason and actor the operator
    // supplied and leave `phase show` silently disagreeing with the request,
    // so it is refused — the same reasoning that rejects an override on a
    // transition the gate never guards.
    let store = seed();
    let err = check_reviewed_gate(
        &store,
        PROJECT,
        &phase_item(),
        &Gate::disabled().with_override("operator: hotfix", "alice"),
    )
    .unwrap_err();
    assert!(matches!(err, Error::GateOverrideGateDisabled), "{err:?}");
    let msg = err.to_string();
    assert!(
        msg.contains("rdm config set gates.reviewed true"),
        "remediation missing: {msg}"
    );
    assert!(msg.contains("not enforcing"), "cause missing: {msg}");
}

#[test]
fn a_disabled_gate_refuses_an_override_before_validating_its_reason() {
    // Ordering: the disabled-gate refusal is the more fundamental condition,
    // so it is reported ahead of the empty-reason complaint. Telling an
    // operator to write a better reason for a bypass that would never be
    // recorded is the less actionable of the two.
    let store = seed();
    let err = check_reviewed_gate(
        &store,
        PROJECT,
        &phase_item(),
        &Gate::disabled().with_override("   ", "alice"),
    )
    .unwrap_err();
    assert!(matches!(err, Error::GateOverrideGateDisabled), "{err:?}");
}

#[test]
fn precondition_a_refuses_with_no_approved_plan() {
    let mut store = seed();
    // No plan at all.
    let err =
        check_reviewed_gate(&store, PROJECT, &phase_item(), &Gate::enforcing(None)).unwrap_err();
    assert!(matches!(err, Error::GateNoApprovedPlan(ref i) if i == "phase/gates/phase-1-enforce"));
    let msg = err.to_string();
    assert!(
        msg.contains("create a plan that `implements`"),
        "remediation missing: {msg}"
    );
    assert!(
        msg.contains("phase/gates/phase-1-enforce"),
        "item missing: {msg}"
    );

    // A plan that is merely a draft does not satisfy (a).
    add_plan(&mut store, "draft-plan", &phase_item(), PlanStatus::Draft);
    let err =
        check_reviewed_gate(&store, PROJECT, &phase_item(), &Gate::enforcing(None)).unwrap_err();
    assert!(matches!(err, Error::GateNoApprovedPlan(_)));

    // Nor does a superseded one — (a) fails first, so the operator is told to
    // create a new plan rather than chasing a change review on a dead one.
    add_plan(
        &mut store,
        "dead-plan",
        &phase_item(),
        PlanStatus::Superseded,
    );
    let err =
        check_reviewed_gate(&store, PROJECT, &phase_item(), &Gate::enforcing(None)).unwrap_err();
    assert!(matches!(err, Error::GateNoApprovedPlan(_)));
}

#[test]
fn precondition_b_refuses_with_no_approving_change_review_and_lists_every_plan() {
    let mut store = seed();
    add_plan(&mut store, "plan-one", &phase_item(), PlanStatus::Approved);
    add_plan(&mut store, "plan-two", &phase_item(), PlanStatus::Approved);

    // No change review at all.
    let err =
        check_reviewed_gate(&store, PROJECT, &phase_item(), &Gate::enforcing(None)).unwrap_err();
    let Error::GateNoApprovedChangeReview { ref plans, .. } = err else {
        panic!("expected GateNoApprovedChangeReview, got {err:?}");
    };
    assert_eq!(plans, &vec!["plan-one".to_string(), "plan-two".to_string()]);
    let msg = err.to_string();
    assert!(
        msg.contains("start a review `on` `change/"),
        "remediation missing: {msg}"
    );
    assert!(
        msg.contains("plan/plan-one") && msg.contains("plan/plan-two"),
        "candidates missing: {msg}"
    );

    // A change review with the WRONG verdict does not count.
    add_change_review(
        &mut store,
        "2026-09-13-1000-aaaa",
        "plan-one",
        Some(Verdict::RequestChanges),
        ReviewState::Submitted,
    );
    assert!(matches!(
        check_reviewed_gate(&store, PROJECT, &phase_item(), &Gate::enforcing(None)),
        Err(Error::GateNoApprovedChangeReview { .. })
    ));

    // Neither does a DRAFT that somehow carries a verdict.
    add_change_review(
        &mut store,
        "2026-09-13-1001-bbbb",
        "plan-one",
        Some(Verdict::Approve),
        ReviewState::Draft,
    );
    assert!(matches!(
        check_reviewed_gate(&store, PROJECT, &phase_item(), &Gate::enforcing(None)),
        Err(Error::GateNoApprovedChangeReview { .. })
    ));

    // Nor one whose `implements` names a DIFFERENT (unapproved) plan.
    add_plan(&mut store, "other-plan", &phase_item(), PlanStatus::Draft);
    add_change_review(
        &mut store,
        "2026-09-13-1002-cccc",
        "other-plan",
        Some(Verdict::Approve),
        ReviewState::Submitted,
    );
    assert!(matches!(
        check_reviewed_gate(&store, PROJECT, &phase_item(), &Gate::enforcing(None)),
        Err(Error::GateNoApprovedChangeReview { .. })
    ));
}

#[test]
fn an_addressed_review_submitted_with_approve_still_counts() {
    let mut store = seed();
    add_plan(&mut store, "plan-one", &phase_item(), PlanStatus::Approved);
    add_change_review(
        &mut store,
        "2026-09-13-1000-aaaa",
        "plan-one",
        Some(Verdict::Approve),
        ReviewState::Addressed,
    );
    let d = check_reviewed_gate(&store, PROJECT, &phase_item(), &Gate::enforcing(None)).unwrap();
    assert!(matches!(d, GateDecision::Satisfied { ref plan, .. } if plan == "plan-one"));
}

#[test]
fn precondition_c_refuses_a_dirty_worktree_and_names_the_paths() {
    let mut store = seed();
    add_plan(&mut store, "plan-one", &phase_item(), PlanStatus::Approved);
    add_change_review(
        &mut store,
        "2026-09-13-1000-aaaa",
        "plan-one",
        Some(Verdict::Approve),
        ReviewState::Submitted,
    );
    // The recorded head must match the observed one, or (b)'s HEAD rule —
    // which applies to every observed checkout, dirty or clean — would
    // refuse before (c) ever runs and this test would stop isolating (c).
    let probe = MemoryWorktreeProbe::new()
        .with_worktree(&phase_item(), "/wt/gates", &["src/leftover.rs", "notes.md"])
        .with_head(&phase_item(), &"a".repeat(40));
    let err = check_reviewed_gate(
        &store,
        PROJECT,
        &phase_item(),
        &Gate::enforcing(Some(&probe)),
    )
    .unwrap_err();
    let Error::GateWorktreeDirty {
        ref path,
        ref paths,
        ..
    } = err
    else {
        panic!("expected GateWorktreeDirty, got {err:?}");
    };
    assert_eq!(path, "/wt/gates");
    assert_eq!(
        paths,
        &vec!["src/leftover.rs".to_string(), "notes.md".to_string()]
    );
    let msg = err.to_string();
    assert!(msg.contains("/wt/gates"), "path missing: {msg}");
    assert!(msg.contains("src/leftover.rs"), "dirty path missing: {msg}");
    assert!(
        msg.contains("`override_gate` does NOT bypass"),
        "the message must say an override will not help: {msg}"
    );
}

#[test]
fn precondition_c_is_skipped_when_no_worktree_is_known() {
    let mut store = seed();
    add_plan(&mut store, "plan-one", &phase_item(), PlanStatus::Approved);
    add_change_review(
        &mut store,
        "2026-09-13-1000-aaaa",
        "plan-one",
        Some(Verdict::Approve),
        ReviewState::Submitted,
    );
    // A probe that knows nothing about this item: `Ok(None)` is a benign miss.
    let probe = MemoryWorktreeProbe::new();
    let d = check_reviewed_gate(
        &store,
        PROJECT,
        &phase_item(),
        &Gate::enforcing(Some(&probe)),
    )
    .unwrap();
    assert!(matches!(d, GateDecision::Satisfied { .. }));
}

#[test]
fn an_unobservable_worktree_refuses_rather_than_reading_as_clean() {
    let mut store = seed();
    add_plan(&mut store, "plan-one", &phase_item(), PlanStatus::Approved);
    add_change_review(
        &mut store,
        "2026-09-13-1000-aaaa",
        "plan-one",
        Some(Verdict::Approve),
        ReviewState::Submitted,
    );
    let probe = MemoryWorktreeProbe::new().with_error(&phase_item());
    let err = check_reviewed_gate(
        &store,
        PROJECT,
        &phase_item(),
        &Gate::enforcing(Some(&probe)),
    )
    .unwrap_err();
    assert!(
        matches!(err, Error::GateWorktreeUnobservable { .. }),
        "got {err:?}"
    );
}

#[test]
fn the_evaluation_order_is_fixed_a_then_b_then_c() {
    let mut store = seed();
    // Everything is wrong at once: no plan AND a dirty worktree. The most
    // specific, earliest failure must be the one reported.
    let probe = MemoryWorktreeProbe::new().with_worktree(&phase_item(), "/wt/gates", &["dirty.rs"]);
    let err = check_reviewed_gate(
        &store,
        PROJECT,
        &phase_item(),
        &Gate::enforcing(Some(&probe)),
    )
    .unwrap_err();
    assert!(
        matches!(err, Error::GateNoApprovedPlan(_)),
        "(a) must be reported first, got {err:?}"
    );

    // With (a) satisfied, (b) is reported before (c).
    add_plan(&mut store, "plan-one", &phase_item(), PlanStatus::Approved);
    let err = check_reviewed_gate(
        &store,
        PROJECT,
        &phase_item(),
        &Gate::enforcing(Some(&probe)),
    )
    .unwrap_err();
    assert!(
        matches!(err, Error::GateNoApprovedChangeReview { .. }),
        "(b) must be reported before (c), got {err:?}"
    );
}

#[test]
fn all_three_preconditions_holding_yields_satisfied() {
    let mut store = seed();
    add_plan(&mut store, "plan-one", &phase_item(), PlanStatus::Approved);
    add_change_review(
        &mut store,
        "2026-09-13-1000-aaaa",
        "plan-one",
        Some(Verdict::Approve),
        ReviewState::Submitted,
    );
    let probe = MemoryWorktreeProbe::new()
        .with_worktree(&phase_item(), "/wt/gates", &[])
        .with_head(&phase_item(), &"a".repeat(40));
    let d = check_reviewed_gate(
        &store,
        PROJECT,
        &phase_item(),
        &Gate::enforcing(Some(&probe)),
    )
    .unwrap();
    assert_eq!(
        d,
        GateDecision::Satisfied {
            plan: "plan-one".to_string(),
            review_id: "2026-09-13-1000-aaaa".to_string(),
        }
    );
}

#[test]
fn the_gate_reads_through_the_same_store_the_write_goes_through() {
    // An approved plan and its approving review created earlier in the SAME
    // uncommitted session must count — otherwise an agent has to `rdm commit`
    // mid-dispatch just to satisfy its own gate.
    let mut store = seed();
    add_plan(&mut store, "plan-one", &phase_item(), PlanStatus::Approved);
    add_change_review(
        &mut store,
        "2026-09-13-1000-aaaa",
        "plan-one",
        Some(Verdict::Approve),
        ReviewState::Submitted,
    );
    // Nothing committed; the reads still see it.
    let doc = update_phase_gated(
        &mut store,
        PROJECT,
        ROADMAP,
        STEM,
        Some(PhaseStatus::Reviewed),
        &Gate::enforcing(None),
    )
    .unwrap();
    assert_eq!(doc.frontmatter.status, PhaseStatus::Reviewed);
}

// ---------------------------------------------------------------------------
// AC1 (threading) — the gated entries refuse where the primitives still write
// ---------------------------------------------------------------------------

#[test]
fn gated_entry_refuses_where_ungated_primitive_writes() {
    let mut store = seed();

    // The gated phase entry refuses: no records exist.
    let err = update_phase_gated(
        &mut store,
        PROJECT,
        ROADMAP,
        STEM,
        Some(PhaseStatus::Reviewed),
        &Gate::enforcing(None),
    )
    .unwrap_err();
    assert!(matches!(err, Error::GateNoApprovedPlan(_)));
    // The refusal left the file untouched.
    let doc = rdm_ext_roadmaps::io::load_phase(&store, PROJECT, ROADMAP, STEM).unwrap();
    assert_eq!(doc.frontmatter.status, PhaseStatus::NeedsReview);

    // The UNGATED primitive is deliberately unchecked and still writes. Its
    // callers are bounded by convention and code review, not a runtime check.
    let doc = write_phase_status(
        &mut store,
        PROJECT,
        ROADMAP,
        STEM,
        Some(PhaseStatus::Reviewed),
        GateOverrideUpdate::ClearOnLeavingReviewed,
    )
    .unwrap();
    assert_eq!(doc.frontmatter.status, PhaseStatus::Reviewed);

    // Same for tasks.
    let err = update_task_gated(
        &mut store,
        PROJECT,
        "solo",
        Some(TaskStatus::Reviewed),
        &Gate::enforcing(None),
    )
    .unwrap_err();
    assert!(matches!(err, Error::GateNoApprovedPlan(_)));
    let doc = write_task_status(
        &mut store,
        PROJECT,
        "solo",
        Some(TaskStatus::Reviewed),
        None,
        GateOverrideUpdate::ClearOnLeavingReviewed,
    )
    .unwrap();
    assert_eq!(doc.frontmatter.status, TaskStatus::Reviewed);
}

#[test]
fn the_gate_only_fires_on_a_transition_to_reviewed() {
    let mut store = seed();
    // No records exist, but these transitions are not gated.
    for status in [
        PhaseStatus::InProgress,
        PhaseStatus::NeedsReview,
        PhaseStatus::Done,
        PhaseStatus::Blocked,
        PhaseStatus::WontFix,
    ] {
        update_phase_gated(
            &mut store,
            PROJECT,
            ROADMAP,
            STEM,
            Some(status),
            &Gate::enforcing(None),
        )
        .unwrap_or_else(|e| panic!("{status} must not be gated, got {e}"));
    }
}

/// Calls that offer no operation: a read through them fails the test, so
/// a caller handed them proves it read nothing.
struct NoCalls;

impl Calls for NoCalls {
    fn call(
        &mut self,
        op: &str,
        _input: serde_json::Value,
    ) -> Result<serde_json::Value, ExtensionError> {
        panic!("`{op}` was called, but a write the gate does not guard reads nothing");
    }

    fn kinds(&self) -> &rdm_kernel::kind::KindRegistry {
        static KINDS: std::sync::LazyLock<rdm_kernel::kind::KindRegistry> =
            std::sync::LazyLock::new(|| gate_host().into_kinds());
        &KINDS
    }
}

#[test]
fn ungated_gives_the_update_decide_stamps_on_a_write_that_reads_nothing() {
    // A write that does not land on `reviewed` is not gated: `ungated`
    // answers it with nothing to read, and `decide` stamps the same update
    // without calling an operation, enabled gate or not.
    assert_eq!(
        rdm_ext_gates::ungated(false),
        Some(GateOverrideUpdate::ClearOnLeavingReviewed)
    );
    for gate in [ReviewedGate::enforcing(None), ReviewedGate::disabled()] {
        assert_eq!(
            rdm_ext_gates::decide(&mut NoCalls, PROJECT, &phase_item(), false, &gate).unwrap(),
            GateOverrideUpdate::ClearOnLeavingReviewed
        );
    }
    // A write that lands on `reviewed` is the gate's to decide, over reads.
    assert_eq!(rdm_ext_gates::ungated(true), None);
}

#[test]
fn rewriting_reviewed_onto_an_already_reviewed_item_re_evaluates_the_gate() {
    // `reviewed` is non-terminal, so a phase status write's terminal-status
    // short-circuit does not apply here — but assert it, because that
    // short-circuit is the obvious place for a laundering hole.
    let mut store = seed();
    write_phase_status(
        &mut store,
        PROJECT,
        ROADMAP,
        STEM,
        Some(PhaseStatus::Reviewed),
        GateOverrideUpdate::ClearOnLeavingReviewed,
    )
    .unwrap();
    let err = update_phase_gated(
        &mut store,
        PROJECT,
        ROADMAP,
        STEM,
        Some(PhaseStatus::Reviewed),
        &Gate::enforcing(None),
    )
    .unwrap_err();
    assert!(matches!(err, Error::GateNoApprovedPlan(_)));
}

// ---------------------------------------------------------------------------
// AC2 — the operator override
// ---------------------------------------------------------------------------

#[test]
fn an_override_waives_a_and_b_but_never_c() {
    let store = seed();
    // No plan, no review, clean worktree → allowed, and recorded.
    let clean = MemoryWorktreeProbe::new()
        .with_worktree(&phase_item(), "/wt/gates", &[])
        .with_head(&phase_item(), &"a".repeat(40));
    let d = check_reviewed_gate(
        &store,
        PROJECT,
        &phase_item(),
        &Gate::enforcing(Some(&clean)).with_override("hotfix", "alice"),
    )
    .unwrap();
    let GateDecision::Overridden(o) = d else {
        panic!("expected Overridden, got {d:?}");
    };
    assert_eq!(o.reason, "hotfix");
    assert_eq!(o.actor, "alice");

    // Same override, DIRTY worktree → still refused. (c) survives an override.
    let dirty = MemoryWorktreeProbe::new().with_worktree(&phase_item(), "/wt/gates", &["oops.rs"]);
    let err = check_reviewed_gate(
        &store,
        PROJECT,
        &phase_item(),
        &Gate::enforcing(Some(&dirty)).with_override("hotfix", "alice"),
    )
    .unwrap_err();
    assert!(
        matches!(err, Error::GateWorktreeDirty { .. }),
        "got {err:?}"
    );
}

#[test]
fn an_empty_override_reason_is_refused() {
    let store = seed();
    for reason in ["", "   ", "\t\n"] {
        let err = check_reviewed_gate(
            &store,
            PROJECT,
            &phase_item(),
            &Gate::enforcing(None).with_override(reason, "alice"),
        )
        .unwrap_err();
        assert!(matches!(err, Error::GateOverrideEmptyReason), "got {err:?}");
    }
}

#[test]
fn an_override_is_recorded_then_cleared_on_leaving_reviewed() {
    let mut store = seed();
    let doc = update_phase_gated(
        &mut store,
        PROJECT,
        ROADMAP,
        STEM,
        Some(PhaseStatus::Reviewed),
        &Gate::enforcing(None).with_override("operator: hotfix", "alice"),
    )
    .unwrap();
    let o = doc.frontmatter.gate_override.as_ref().expect("recorded");
    assert_eq!(o.reason, "operator: hotfix");
    assert_eq!(o.actor, "alice");

    // Leaving `reviewed` drops it...
    let doc = update_phase_gated(
        &mut store,
        PROJECT,
        ROADMAP,
        STEM,
        Some(PhaseStatus::InProgress),
        &Gate::enforcing(None),
    )
    .unwrap();
    assert!(doc.frontmatter.gate_override.is_none());

    // ...so a later bare `reviewed` write is refused again: a stale override
    // can never authorize a second transition.
    let err = update_phase_gated(
        &mut store,
        PROJECT,
        ROADMAP,
        STEM,
        Some(PhaseStatus::Reviewed),
        &Gate::enforcing(None),
    )
    .unwrap_err();
    assert!(matches!(err, Error::GateNoApprovedPlan(_)));
}

#[test]
fn a_satisfied_gate_clears_a_previously_recorded_override() {
    let mut store = seed();
    update_phase_gated(
        &mut store,
        PROJECT,
        ROADMAP,
        STEM,
        Some(PhaseStatus::Reviewed),
        &Gate::enforcing(None).with_override("operator: hotfix", "alice"),
    )
    .unwrap();
    // Now the real records land; re-writing `reviewed` is authorized on its
    // own merits, so the stale bypass must stop claiming otherwise.
    add_plan(&mut store, "plan-one", &phase_item(), PlanStatus::Approved);
    add_change_review(
        &mut store,
        "2026-09-13-1000-aaaa",
        "plan-one",
        Some(Verdict::Approve),
        ReviewState::Submitted,
    );
    let doc = update_phase_gated(
        &mut store,
        PROJECT,
        ROADMAP,
        STEM,
        Some(PhaseStatus::Reviewed),
        &Gate::enforcing(None),
    )
    .unwrap();
    assert!(doc.frontmatter.gate_override.is_none());
}

#[test]
fn a_task_override_is_recorded_and_a_status_none_update_preserves_it() {
    let mut store = seed();
    let item = task_item("solo");
    let d = check_reviewed_gate(
        &store,
        PROJECT,
        &item,
        &Gate::enforcing(None).with_override("hotfix", "bob"),
    )
    .unwrap();
    assert!(matches!(d, GateDecision::Overridden(_)));

    let doc = update_task_gated(
        &mut store,
        PROJECT,
        "solo",
        Some(TaskStatus::Reviewed),
        &Gate::enforcing(None).with_override("hotfix", "bob"),
    )
    .unwrap();
    assert_eq!(doc.frontmatter.gate_override.as_ref().unwrap().actor, "bob");

    // A `status: None` update preserves it, like every other status-coupled
    // field.
    let doc = write_task_status(
        &mut store,
        PROJECT,
        "solo",
        None,
        Some(vec!["kept".to_string()]),
        GateOverrideUpdate::ClearOnLeavingReviewed,
    )
    .unwrap();
    assert!(doc.frontmatter.gate_override.is_some());

    // But a status change away from `reviewed` — even through the UNGATED
    // primitive — drops it.
    let doc = write_task_status(
        &mut store,
        PROJECT,
        "solo",
        Some(TaskStatus::InProgress),
        None,
        GateOverrideUpdate::ClearOnLeavingReviewed,
    )
    .unwrap();
    assert!(doc.frontmatter.gate_override.is_none());
}

#[test]
fn a_plan_implementing_a_different_item_does_not_satisfy_the_gate() {
    let mut store = seed();
    // The plan implements the TASK, not the phase.
    add_plan(
        &mut store,
        "task-plan",
        &task_item("solo"),
        PlanStatus::Approved,
    );
    add_change_review(
        &mut store,
        "2026-09-13-1000-aaaa",
        "task-plan",
        Some(Verdict::Approve),
        ReviewState::Submitted,
    );
    let err =
        check_reviewed_gate(&store, PROJECT, &phase_item(), &Gate::enforcing(None)).unwrap_err();
    assert!(matches!(err, Error::GateNoApprovedPlan(_)));
    // ...while the task itself passes.
    let d =
        check_reviewed_gate(&store, PROJECT, &task_item("solo"), &Gate::enforcing(None)).unwrap();
    assert!(matches!(d, GateDecision::Satisfied { .. }));
}

#[test]
fn a_superseded_plan_does_not_satisfy_precondition_a() {
    let mut store = seed();
    add_plan(
        &mut store,
        "dead-plan",
        &phase_item(),
        PlanStatus::Superseded,
    );
    // An approving change review on the superseded plan changes nothing:
    // (a) refuses before any review is read.
    add_change_review(
        &mut store,
        "2026-09-13-1000-aaaa",
        "dead-plan",
        Some(Verdict::Approve),
        ReviewState::Submitted,
    );
    let err =
        check_reviewed_gate(&store, PROJECT, &phase_item(), &Gate::enforcing(None)).unwrap_err();
    assert!(
        matches!(err, Error::GateNoApprovedPlan(ref item) if item == "phase/gates/phase-1-enforce"),
        "{err:?}"
    );
    assert_eq!(
        err.to_string(),
        "refusing to mark phase/gates/phase-1-enforce reviewed: no approved implementation plan \
         implements it — create a plan that `implements` `phase/gates/phase-1-enforce`, then \
         approve it: start a review `on` `plan/<slug>` and submit it with the `verdict` \
         `approve` (or bypass the record checks with an `override_gate` reason)"
    );
}

#[test]
fn a_plan_recorded_against_the_phase_number_satisfies_precondition_a() {
    // The plan names the phase by its number; the gate is asked about its
    // stem. Both fold to the same item.
    let mut store = seed();
    let by_number = ItemRef::Phase {
        roadmap: ROADMAP.to_string(),
        stem: "1".to_string(),
    };
    add_plan(&mut store, "plan-one", &by_number, PlanStatus::Approved);
    add_change_review(
        &mut store,
        "2026-09-13-1000-aaaa",
        "plan-one",
        Some(Verdict::Approve),
        ReviewState::Submitted,
    );
    let d = check_reviewed_gate(&store, PROJECT, &phase_item(), &Gate::enforcing(None)).unwrap();
    assert_eq!(
        d,
        GateDecision::Satisfied {
            plan: "plan-one".to_string(),
            review_id: "2026-09-13-1000-aaaa".to_string(),
        }
    );
}

/// Frontmatter that does not parse.
const MALFORMED: &str = "---\nplan: [unclosed\n---\n";

#[test]
fn a_plan_file_that_does_not_parse_fails_the_gate_with_the_read_error() {
    let mut store = seed();
    add_plan(&mut store, "plan-one", &phase_item(), PlanStatus::Approved);
    let path = rdm_ext_plans::kind::plan_path(PROJECT, "plan-broken");
    store.write(&path, MALFORMED.to_string()).unwrap();
    let expected = rdm_ext_plans::io::load_plan(&store, PROJECT, "plan-broken")
        .unwrap_err()
        .to_string();
    assert!(expected.contains("plan-broken"), "{expected}");
    let err =
        check_reviewed_gate(&store, PROJECT, &phase_item(), &Gate::enforcing(None)).unwrap_err();
    assert_eq!(
        err.to_string(),
        expected,
        "an unreadable plan fails the gate with its own read error: {err:?}"
    );
    // Read through `plan.list`, so the code is the plans extension's.
    let reported = err.into_extension_error();
    assert_eq!(reported.code, "plans.frontmatter-parse", "{reported:?}");
    assert_eq!(reported.message, expected);
}

#[test]
fn a_review_file_that_does_not_parse_fails_the_gate_with_the_read_error() {
    // A link that cannot be read fails closed: never as a satisfied gate and
    // never as a chain problem.
    let mut store = seed_two_link_chain();
    let path = rdm_ext_reviews::kind::review_path(PROJECT, ROOT);
    store.write(&path, MALFORMED.to_string()).unwrap();
    let expected = rdm_ext_reviews::io::load_review(&store, PROJECT, ROOT)
        .unwrap_err()
        .to_string();
    assert!(expected.contains(ROOT), "{expected}");
    let err = gate_at(&store, 'b').unwrap_err();
    assert_eq!(
        err.to_string(),
        expected,
        "an unreadable review fails the gate with its own read error: {err:?}"
    );
    // Read through `review.records`, so the code is the reviews extension's.
    let reported = err.into_extension_error();
    assert_eq!(reported.code, "reviews.frontmatter-parse", "{reported:?}");
    assert_eq!(reported.message, expected);
}

#[test]
fn gate_rejects_stale_head_and_accepts_matching_later_review() {
    let mut store = seed();
    let item = phase_item();
    add_plan(&mut store, "plan", &item, PlanStatus::Approved);
    add_change_review(
        &mut store,
        "old",
        "plan",
        Some(Verdict::Approve),
        ReviewState::Submitted,
    );
    let probe = MemoryWorktreeProbe::new()
        .with_worktree(&item, "/shared", &[])
        .with_head(&item, &"b".repeat(40));
    let gate = Gate::enforcing(Some(&probe));
    assert!(check_reviewed_gate(&store, PROJECT, &item, &gate).is_err());
    add_change_review(
        &mut store,
        "new",
        "plan",
        Some(Verdict::Approve),
        ReviewState::Submitted,
    );
    let mut review = rdm_ext_reviews::io::load_review(&store, PROJECT, "new").unwrap();
    review.frontmatter.target = ReviewTarget::Change {
        head: "b".repeat(40),
        base: None,
    };
    rdm_ext_reviews::io::write_review(&mut store, PROJECT, "new", &review).unwrap();
    assert!(
        matches!(check_reviewed_gate(&store, PROJECT, &item, &gate).unwrap(), GateDecision::Satisfied { review_id, .. } if review_id == "new")
    );
}

// ---------------------------------------------------------------------------
// AC5 — a dismissed approval is not gate evidence
// ---------------------------------------------------------------------------

#[test]
fn a_dismissed_approving_change_review_does_not_satisfy_precondition_b() {
    // Dismissal closes a review *without it being acted on*, which retracts
    // the approval as gate evidence. It is filtered out at the plan-helper
    // layer, so it is never even a stale candidate.
    let mut store = seed();
    add_plan(&mut store, "plan-one", &phase_item(), PlanStatus::Approved);
    add_change_review(
        &mut store,
        "2026-09-13-1000-aaaa",
        "plan-one",
        Some(Verdict::Approve),
        ReviewState::Dismissed,
    );
    let err =
        check_reviewed_gate(&store, PROJECT, &phase_item(), &Gate::enforcing(None)).unwrap_err();
    assert!(
        matches!(err, Error::GateNoApprovedChangeReview { .. }),
        "a dismissed approval must read as absent, got {err:?}"
    );
    assert!(
        !matches!(err, Error::GateStaleChangeReview { .. }),
        "a dismissed approval is excluded before the head comparison, got {err:?}"
    );

    // And the boundary: `addressed` deliberately still counts, so the rule
    // is a dismissal rule, not a terminal-state rule.
    add_change_review(
        &mut store,
        "2026-09-13-1001-bbbb",
        "plan-one",
        Some(Verdict::Approve),
        ReviewState::Addressed,
    );
    let d = check_reviewed_gate(&store, PROJECT, &phase_item(), &Gate::enforcing(None)).unwrap();
    assert!(
        matches!(d, GateDecision::Satisfied { ref review_id, .. } if review_id == "2026-09-13-1001-bbbb")
    );
}

#[test]
fn a_dismissed_request_changes_review_stays_excluded_too() {
    let mut store = seed();
    add_plan(&mut store, "plan-one", &phase_item(), PlanStatus::Approved);
    add_change_review(
        &mut store,
        "2026-09-13-1000-aaaa",
        "plan-one",
        Some(Verdict::RequestChanges),
        ReviewState::Dismissed,
    );
    // A draft carrying a hand-written verdict is likewise excluded.
    add_change_review(
        &mut store,
        "2026-09-13-1001-bbbb",
        "plan-one",
        Some(Verdict::Approve),
        ReviewState::Draft,
    );
    assert!(matches!(
        check_reviewed_gate(&store, PROJECT, &phase_item(), &Gate::enforcing(None)),
        Err(Error::GateNoApprovedChangeReview { .. })
    ));
}

// ---------------------------------------------------------------------------
// AC6 — a stale approval is named as stale, on dirty and clean checkouts alike
// ---------------------------------------------------------------------------

/// A store with one approved plan and one approving change review recorded
/// at `add_change_review`'s default head (40 × 'a').
fn seed_with_approval() -> MemoryStore {
    let mut store = seed();
    add_plan(&mut store, "plan-one", &phase_item(), PlanStatus::Approved);
    add_change_review(
        &mut store,
        "2026-09-13-1000-aaaa",
        "plan-one",
        Some(Verdict::Approve),
        ReviewState::Submitted,
    );
    store
}

#[test]
fn a_stale_approving_change_review_is_refused_as_stale_not_absent() {
    let store = seed_with_approval();
    let probe = MemoryWorktreeProbe::new()
        .with_worktree(&phase_item(), "/wt/gates", &[])
        .with_head(&phase_item(), &"b".repeat(40));
    let err = check_reviewed_gate(
        &store,
        PROJECT,
        &phase_item(),
        &Gate::enforcing(Some(&probe)),
    )
    .unwrap_err();
    let Error::GateStaleChangeReview {
        ref review_id,
        ref reviewed_head,
        ref observed_head,
        ..
    } = err
    else {
        panic!("expected GateStaleChangeReview, got {err:?}");
    };
    assert_eq!(review_id, "2026-09-13-1000-aaaa");
    assert_eq!(reviewed_head, &"a".repeat(40));
    assert_eq!(observed_head.as_deref(), Some("b".repeat(40).as_str()));
    assert!(
        !matches!(err, Error::GateNoApprovedChangeReview { .. }),
        "an existing approval must never be reported as absent"
    );
    let msg = err.to_string();
    assert!(msg.contains("aaaaaaaaaaaa"), "reviewed head missing: {msg}");
    assert!(msg.contains("bbbbbbbbbbbb"), "observed head missing: {msg}");
    assert!(
        msg.contains("start a review `on` `change/HEAD`"),
        "the re-review remedy is missing: {msg}"
    );
    assert!(
        msg.contains("`override_gate`"),
        "the bypass remedy is missing: {msg}"
    );
}

#[test]
fn a_dirty_worktree_with_a_stale_review_still_reports_the_stale_refusal() {
    // The (a) → (b) → (c) order the module documents only actually holds if
    // the HEAD match is decoupled from cleanliness. With the old
    // `if check.is_clean()` guard this returned GateWorktreeDirty, hiding
    // the real cause.
    let store = seed_with_approval();
    let probe = MemoryWorktreeProbe::new()
        .with_worktree(&phase_item(), "/wt/gates", &["oops.rs"])
        .with_head(&phase_item(), &"b".repeat(40));
    let err = check_reviewed_gate(
        &store,
        PROJECT,
        &phase_item(),
        &Gate::enforcing(Some(&probe)),
    )
    .unwrap_err();
    assert!(
        matches!(err, Error::GateStaleChangeReview { .. }),
        "got {err:?}"
    );
    assert!(
        !matches!(err, Error::GateWorktreeDirty { .. }),
        "the cleanliness complaint must not hide the stale approval: {err:?}"
    );
}

#[test]
fn an_observed_checkout_with_no_readable_head_cannot_match_an_approval() {
    let store = seed_with_approval();
    for dirty in [&[][..], &["oops.rs"][..]] {
        let probe = MemoryWorktreeProbe::new().with_worktree(&phase_item(), "/wt/gates", dirty);
        let err = check_reviewed_gate(
            &store,
            PROJECT,
            &phase_item(),
            &Gate::enforcing(Some(&probe)),
        )
        .unwrap_err();
        let Error::GateStaleChangeReview {
            ref observed_head, ..
        } = err
        else {
            panic!("expected GateStaleChangeReview for dirty={dirty:?}, got {err:?}");
        };
        assert_eq!(observed_head, &None);
        let msg = err.to_string();
        assert!(
            msg.contains("could not be observed"),
            "the message must say the HEAD could not be read: {msg}"
        );
        assert!(
            msg.contains("start a review `on` `change/HEAD`"),
            "the re-review remedy is missing: {msg}"
        );
    }
}

#[test]
fn the_decoupling_never_swallows_precondition_c() {
    let store = seed_with_approval();
    // Matching head, clean → satisfied.
    let clean = MemoryWorktreeProbe::new()
        .with_worktree(&phase_item(), "/wt/gates", &[])
        .with_head(&phase_item(), &"a".repeat(40));
    assert!(matches!(
        check_reviewed_gate(
            &store,
            PROJECT,
            &phase_item(),
            &Gate::enforcing(Some(&clean))
        )
        .unwrap(),
        GateDecision::Satisfied { .. }
    ));
    // Matching head, DIRTY → still the cleanliness refusal.
    let dirty = MemoryWorktreeProbe::new()
        .with_worktree(&phase_item(), "/wt/gates", &["oops.rs"])
        .with_head(&phase_item(), &"a".repeat(40));
    let err = check_reviewed_gate(
        &store,
        PROJECT,
        &phase_item(),
        &Gate::enforcing(Some(&dirty)),
    )
    .unwrap_err();
    assert!(
        matches!(err, Error::GateWorktreeDirty { .. }),
        "got {err:?}"
    );
}

#[test]
fn an_override_never_produces_a_stale_refusal() {
    // (b) is waived entirely, so a stale approval is unreachable — including
    // on a dirty checkout, where (c) still refuses.
    let store = seed_with_approval();
    let clean = MemoryWorktreeProbe::new()
        .with_worktree(&phase_item(), "/wt/gates", &[])
        .with_head(&phase_item(), &"b".repeat(40));
    assert!(matches!(
        check_reviewed_gate(
            &store,
            PROJECT,
            &phase_item(),
            &Gate::enforcing(Some(&clean)).with_override("hotfix", "alice"),
        )
        .unwrap(),
        GateDecision::Overridden(_)
    ));
    let dirty = MemoryWorktreeProbe::new()
        .with_worktree(&phase_item(), "/wt/gates", &["oops.rs"])
        .with_head(&phase_item(), &"b".repeat(40));
    let err = check_reviewed_gate(
        &store,
        PROJECT,
        &phase_item(),
        &Gate::enforcing(Some(&dirty)).with_override("hotfix", "alice"),
    )
    .unwrap_err();
    assert!(
        matches!(err, Error::GateWorktreeDirty { .. }),
        "got {err:?}"
    );
}

#[test]
fn a_probe_error_never_surfaces_as_a_stale_refusal() {
    // A probe `Err` observes nothing, so (b) compares no heads and (c)
    // reports the fail-closed unobservable refusal — AC3 and AC6 do not
    // interact.
    let store = seed_with_approval();
    let probe = MemoryWorktreeProbe::new().with_error(&phase_item());
    let err = check_reviewed_gate(
        &store,
        PROJECT,
        &phase_item(),
        &Gate::enforcing(Some(&probe)),
    )
    .unwrap_err();
    assert!(
        matches!(err, Error::GateWorktreeUnobservable { .. }),
        "got {err:?}"
    );
}

#[test]
fn a_fresh_approval_wins_over_a_stale_one_across_plans() {
    let mut store = seed();
    add_plan(&mut store, "plan-a", &phase_item(), PlanStatus::Approved);
    add_plan(&mut store, "plan-b", &phase_item(), PlanStatus::Approved);
    // Stale under plan-a.
    add_change_review(
        &mut store,
        "2026-09-13-1000-aaaa",
        "plan-a",
        Some(Verdict::Approve),
        ReviewState::Submitted,
    );
    // Fresh under plan-b.
    add_change_review(
        &mut store,
        "2026-09-13-1001-bbbb",
        "plan-b",
        Some(Verdict::Approve),
        ReviewState::Submitted,
    );
    let mut fresh =
        rdm_ext_reviews::io::load_review(&store, PROJECT, "2026-09-13-1001-bbbb").unwrap();
    fresh.frontmatter.target = ReviewTarget::Change {
        head: "b".repeat(40),
        base: None,
    };
    rdm_ext_reviews::io::write_review(&mut store, PROJECT, "2026-09-13-1001-bbbb", &fresh).unwrap();

    let probe = MemoryWorktreeProbe::new()
        .with_worktree(&phase_item(), "/wt/gates", &[])
        .with_head(&phase_item(), &"b".repeat(40));
    let d = check_reviewed_gate(
        &store,
        PROJECT,
        &phase_item(),
        &Gate::enforcing(Some(&probe)),
    )
    .unwrap();
    assert!(
        matches!(d, GateDecision::Satisfied { ref review_id, .. } if review_id == "2026-09-13-1001-bbbb"),
        "the fresh approval must win and raise no stale error: {d:?}"
    );
}

#[test]
fn a_task_stale_approval_reports_the_same_refusal() {
    let mut store = seed();
    let item = task_item("solo");
    add_plan(&mut store, "plan-task", &item, PlanStatus::Approved);
    add_change_review(
        &mut store,
        "2026-09-13-1000-aaaa",
        "plan-task",
        Some(Verdict::Approve),
        ReviewState::Submitted,
    );
    let probe = MemoryWorktreeProbe::new()
        .with_worktree(&item, "/wt/solo", &[])
        .with_head(&item, &"c".repeat(40));
    let err =
        check_reviewed_gate(&store, PROJECT, &item, &Gate::enforcing(Some(&probe))).unwrap_err();
    let Error::GateStaleChangeReview { ref item, .. } = err else {
        panic!("expected GateStaleChangeReview, got {err:?}");
    };
    assert!(
        item.contains("solo"),
        "the refusal must name the item: {err}"
    );
}

// ---------------------------------------------------------------------------
// Follow-up chains — an approving follow-up counts only through its chain
// ---------------------------------------------------------------------------

/// A 40-character SHA made of one hex digit.
fn sha(digit: char) -> String {
    digit.to_string().repeat(40)
}

/// An approving, `addressed` change review implementing `plan-one`, recorded
/// at `head` — the shape every link of a valid chain has. Tests mutate the
/// one field they are about before storing it with [`put`].
fn link(id: &str, head: char, base: Option<char>, follows: Option<&str>) -> Review {
    Review {
        id: id.to_string(),
        author: "reviewer".to_string(),
        target: ReviewTarget::Change {
            head: sha(head),
            base: base.map(sha),
        },
        state: ReviewState::Addressed,
        verdict: Some(Verdict::Approve),
        created: Timestamp::now(),
        submitted: None,
        created_commit: None,
        implements: Some(ItemRef::Plan {
            slug: "plan-one".to_string(),
        }),
        change_branch: None,
        follows: follows.map(str::to_string),
        rechecked: Vec::new(),
        guidance: None,
        comments: Vec::new(),
    }
}

fn put(store: &mut MemoryStore, review: Review) {
    let id = review.id.clone();
    rdm_ext_reviews::io::write_review(
        store,
        PROJECT,
        &id,
        &Document {
            frontmatter: review,
            body: "Looks right.".to_string(),
            unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
        },
    )
    .unwrap();
}

/// A store whose phase has the approved plan `plan-one` and no reviews.
fn seed_with_plan() -> MemoryStore {
    let mut store = seed();
    add_plan(&mut store, "plan-one", &phase_item(), PlanStatus::Approved);
    store
}

/// A clean worktree for the phase, checked out at `head`.
fn probe_at(head: char) -> MemoryWorktreeProbe {
    MemoryWorktreeProbe::new()
        .with_worktree(&phase_item(), "/wt/gates", &[])
        .with_head(&phase_item(), &sha(head))
}

/// Runs the gate for the phase against a checkout at `head`.
fn gate_at(store: &MemoryStore, head: char) -> rdm_ext_gates::Result<GateDecision> {
    let probe = probe_at(head);
    check_reviewed_gate(
        store,
        PROJECT,
        &phase_item(),
        &Gate::enforcing(Some(&probe)),
    )
}

/// Unwraps a [`Error::GateFollowUpChain`] into `(tip, link, problem)`.
fn chain_refusal(
    result: rdm_ext_gates::Result<GateDecision>,
) -> (String, String, rdm_ext_gates::FollowUpChainProblem, String) {
    let err = result.expect_err("the gate must refuse");
    let message = err.to_string();
    match err {
        Error::GateFollowUpChain {
            tip, link, problem, ..
        } => (tip, link, *problem, message),
        other => panic!("expected GateFollowUpChain, got {other:?}"),
    }
}

use rdm_ext_gates::FollowUpChainProblem as Problem;

const ROOT: &str = "2026-09-13-1000-root";
const MIDDLE: &str = "2026-09-13-1100-midl";
const TIP: &str = "2026-09-13-1200-tipp";

/// `ROOT` (full review at `a`) ← `TIP` (follow-up at `b`), both valid.
fn seed_two_link_chain() -> MemoryStore {
    let mut store = seed_with_plan();
    put(&mut store, link(ROOT, 'a', None, None));
    put(&mut store, link(TIP, 'b', Some('a'), Some(ROOT)));
    store
}

/// `ROOT` (at `a`) ← `MIDDLE` (at `b`) ← `TIP` (at `c`), all valid.
fn seed_three_link_chain() -> MemoryStore {
    let mut store = seed_with_plan();
    put(&mut store, link(ROOT, 'a', None, None));
    put(&mut store, link(MIDDLE, 'b', Some('a'), Some(ROOT)));
    put(&mut store, link(TIP, 'c', Some('b'), Some(MIDDLE)));
    store
}

/// Rewrites one stored review in place.
fn amend(store: &mut MemoryStore, id: &str, change: impl FnOnce(&mut Review)) {
    let mut doc = rdm_ext_reviews::io::load_review(store, PROJECT, id).unwrap();
    change(&mut doc.frontmatter);
    rdm_ext_reviews::io::write_review(store, PROJECT, id, &doc).unwrap();
}

#[test]
fn a_follow_up_over_an_approving_addressed_full_review_satisfies_the_gate() {
    let mut store = seed_two_link_chain();
    // Only followed links must be `addressed`: the tip keeps the ordinary
    // rule, so a `submitted` approve at HEAD still counts.
    amend(&mut store, TIP, |r| r.state = ReviewState::Submitted);
    let decision = gate_at(&store, 'b').unwrap();
    assert_eq!(
        decision,
        GateDecision::Satisfied {
            plan: "plan-one".to_string(),
            review_id: TIP.to_string(),
        },
        "the decision names the follow-up at HEAD, not the review it follows"
    );
}

#[test]
fn a_three_link_chain_satisfies_the_gate_and_names_the_tip() {
    let store = seed_three_link_chain();
    let decision = gate_at(&store, 'c').unwrap();
    assert!(
        matches!(decision, GateDecision::Satisfied { ref review_id, .. } if review_id == TIP),
        "{decision:?}"
    );
}

#[test]
fn a_followed_review_that_did_not_approve_breaks_the_chain() {
    for (verdict, expected) in [
        // Requested changes, but no comment says for what.
        (Some(Verdict::RequestChanges), Problem::NothingToRecheck),
        (
            Some(Verdict::Comment),
            Problem::NotApproving {
                verdict: Some(Verdict::Comment.to_string()),
            },
        ),
        (None, Problem::NotApproving { verdict: None }),
    ] {
        let mut store = seed_two_link_chain();
        amend(&mut store, ROOT, |r| r.verdict = verdict);
        let (tip, broken, problem, message) = chain_refusal(gate_at(&store, 'b'));
        assert_eq!(tip, TIP);
        assert_eq!(broken, ROOT);
        assert_eq!(problem, expected);
        assert!(message.contains(ROOT), "the link is not named: {message}");
        if let Some(verdict) = verdict {
            assert!(
                message.contains(&verdict.to_string()),
                "the verdict is not named: {message}"
            );
        }
        assert!(
            message.contains("start a review `on` `change/HEAD`"),
            "the full-review remedy is missing: {message}"
        );
        assert!(
            message.contains("`override_gate`"),
            "the bypass remedy is missing: {message}"
        );
    }
}

/// Makes the stored review `id` one that requested changes, with one
/// addressed comment for each entry of `gating`, which says whether it is
/// gating.
fn request_changes(store: &mut MemoryStore, id: &str, gating: &[bool]) {
    amend(store, id, |r| {
        r.verdict = Some(Verdict::RequestChanges);
        r.comments = (1..)
            .zip(gating)
            .map(|(id, &gating)| ReviewComment {
                anchor_state: None,
                intended_path: None,
                document: None,
                gating,
                id,
                doc: None,
                status: ReviewCommentStatus::Addressed,
                applied_commit: None,
                applied_commit_repo: None,
                anchor: None,
                body: "It fails.".to_string(),
                reply: None,
            })
            .collect();
    });
}

/// Records on the stored review `id` that it checked `comments`, each a
/// review and a comment number, again.
fn recheck(store: &mut MemoryStore, id: &str, comments: &[(&str, u32)]) {
    let links = comments
        .iter()
        .map(|(review, comment)| format!("rdm:review/{review}#c{comment}"))
        .collect();
    amend(store, id, |r| r.rechecked = links);
}

#[test]
fn a_follow_up_that_rechecked_every_gating_comment_satisfies_the_gate() {
    let mut store = seed_two_link_chain();
    request_changes(&mut store, ROOT, &[true, false, true]);
    recheck(&mut store, TIP, &[(ROOT, 1), (ROOT, 3)]);
    let decision = gate_at(&store, 'b').unwrap();
    assert!(
        matches!(decision, GateDecision::Satisfied { ref review_id, .. } if review_id == TIP),
        "{decision:?}"
    );

    // Two rounds of rework: the tip names the gating comments of both.
    let mut store = seed_three_link_chain();
    request_changes(&mut store, ROOT, &[true]);
    request_changes(&mut store, MIDDLE, &[false, true]);
    recheck(&mut store, MIDDLE, &[(ROOT, 1)]);
    recheck(&mut store, TIP, &[(ROOT, 1), (MIDDLE, 2)]);
    let decision = gate_at(&store, 'c').unwrap();
    assert!(
        matches!(decision, GateDecision::Satisfied { ref review_id, .. } if review_id == TIP),
        "{decision:?}"
    );
}

#[test]
fn a_gating_comment_the_tip_did_not_recheck_breaks_the_chain() {
    let mut store = seed_two_link_chain();
    request_changes(&mut store, ROOT, &[true, false, true]);
    recheck(&mut store, TIP, &[(ROOT, 1)]);
    let missing = format!("rdm:review/{ROOT}#c3");
    let (tip, broken, problem, message) = chain_refusal(gate_at(&store, 'b'));
    assert_eq!((tip.as_str(), broken.as_str()), (TIP, ROOT));
    assert_eq!(
        problem,
        Problem::NotRechecked {
            comments: vec![missing.clone()]
        }
    );
    assert!(message.contains(&missing), "{message}");
    assert!(message.contains("`rechecked`"), "{message}");

    // The same on a link that approved.
    amend(&mut store, ROOT, |r| r.verdict = Some(Verdict::Approve));
    let (_, _, problem, _) = chain_refusal(gate_at(&store, 'b'));
    assert_eq!(
        problem,
        Problem::NotRechecked {
            comments: vec![missing]
        }
    );
}

#[test]
fn a_gating_comment_only_an_earlier_follow_up_rechecked_breaks_the_chain() {
    let mut store = seed_three_link_chain();
    request_changes(&mut store, ROOT, &[true]);
    recheck(&mut store, MIDDLE, &[(ROOT, 1)]);
    let (tip, broken, problem, _) = chain_refusal(gate_at(&store, 'c'));
    assert_eq!((tip.as_str(), broken.as_str()), (TIP, ROOT));
    assert_eq!(
        problem,
        Problem::NotRechecked {
            comments: vec![format!("rdm:review/{ROOT}#c1")]
        }
    );
}

#[test]
fn a_rechecked_request_changes_review_left_open_breaks_the_chain() {
    let mut store = seed_two_link_chain();
    request_changes(&mut store, ROOT, &[true]);
    recheck(&mut store, TIP, &[(ROOT, 1)]);
    amend(&mut store, ROOT, |r| r.state = ReviewState::Submitted);
    let (_, broken, problem, _) = chain_refusal(gate_at(&store, 'b'));
    assert_eq!(broken, ROOT);
    assert_eq!(
        problem,
        Problem::NotAddressed {
            state: ReviewState::Submitted.to_string()
        }
    );
}

#[test]
fn a_followed_review_left_submitted_breaks_the_chain_and_names_the_fix() {
    let mut store = seed_two_link_chain();
    amend(&mut store, ROOT, |r| r.state = ReviewState::Submitted);
    let (tip, broken, problem, message) = chain_refusal(gate_at(&store, 'b'));
    assert_eq!(tip, TIP);
    assert_eq!(broken, ROOT);
    assert_eq!(
        problem,
        Problem::NotAddressed {
            state: ReviewState::Submitted.to_string()
        }
    );
    assert!(message.contains("`submitted`"), "{message}");
    assert!(
        message.contains(&format!("set the `state` of `{ROOT}` to `addressed`")),
        "the remedy must name the command that closes the link: {message}"
    );

    // Closing the link is all it takes.
    amend(&mut store, ROOT, |r| r.state = ReviewState::Addressed);
    assert!(matches!(
        gate_at(&store, 'b').unwrap(),
        GateDecision::Satisfied { .. }
    ));
}

#[test]
fn a_followed_review_that_was_dismissed_or_never_submitted_breaks_the_chain() {
    for state in [ReviewState::Dismissed, ReviewState::Draft] {
        let mut store = seed_two_link_chain();
        amend(&mut store, ROOT, |r| r.state = state);
        let (_, broken, problem, message) = chain_refusal(gate_at(&store, 'b'));
        assert_eq!(broken, ROOT);
        assert_eq!(
            problem,
            Problem::NotAddressed {
                state: state.to_string()
            }
        );
        assert!(message.contains(&format!("`{state}`")), "{message}");
        assert!(
            !message.contains("to `addressed`"),
            "a {state} link cannot be closed as addressed, so that remedy must not be offered: \
             {message}"
        );
    }
}

#[test]
fn a_broken_middle_link_is_the_one_named_not_the_root() {
    let mut store = seed_three_link_chain();
    amend(&mut store, MIDDLE, |r| r.state = ReviewState::Submitted);
    let (tip, broken, problem, _) = chain_refusal(gate_at(&store, 'c'));
    assert_eq!(tip, TIP);
    assert_eq!(broken, MIDDLE);
    assert_eq!(
        problem,
        Problem::NotAddressed {
            state: ReviewState::Submitted.to_string()
        }
    );
}

#[test]
fn a_broken_root_is_found_through_a_valid_middle_link() {
    // The walk does not stop at the first link that holds.
    let mut store = seed_three_link_chain();
    amend(&mut store, ROOT, |r| {
        r.verdict = Some(Verdict::RequestChanges);
    });
    let (tip, broken, problem, _) = chain_refusal(gate_at(&store, 'c'));
    assert_eq!(tip, TIP);
    assert_eq!(broken, ROOT);
    assert_eq!(problem, Problem::NothingToRecheck);
}

#[test]
fn a_follow_up_whose_followed_review_is_missing_is_refused() {
    let mut store = seed_with_plan();
    put(&mut store, link(TIP, 'b', Some('a'), Some(ROOT)));
    let (tip, broken, problem, message) = chain_refusal(gate_at(&store, 'b'));
    assert_eq!(tip, TIP);
    assert_eq!(broken, ROOT);
    assert_eq!(
        problem,
        Problem::Missing {
            follower: TIP.to_string()
        }
    );
    assert!(message.contains(ROOT) && message.contains(TIP), "{message}");
}

#[test]
fn a_follows_id_that_can_name_no_review_file_is_a_missing_link() {
    // A hand-written `follows` is untrusted text: one that is not a single
    // path component must refuse, never reach a path builder.
    for bogus in ["../escape", "a/b", "..", ""] {
        let mut store = seed_with_plan();
        put(&mut store, link(TIP, 'b', Some('a'), Some(bogus)));
        let (_, broken, problem, _) = chain_refusal(gate_at(&store, 'b'));
        assert_eq!(broken, bogus);
        assert_eq!(
            problem,
            Problem::Missing {
                follower: TIP.to_string()
            }
        );
    }
}

#[test]
fn a_review_that_follows_itself_terminates_and_is_refused() {
    let mut store = seed_with_plan();
    put(&mut store, link(TIP, 'b', Some('a'), Some(TIP)));
    let (tip, broken, problem, message) = chain_refusal(gate_at(&store, 'b'));
    assert_eq!(tip, TIP);
    assert_eq!(broken, TIP);
    assert_eq!(problem, Problem::Cycle);
    assert!(message.contains("cycle"), "{message}");
}

#[test]
fn a_hand_written_cycle_terminates_and_is_refused() {
    // TIP follows MIDDLE and MIDDLE follows TIP, with bases that line up, so
    // nothing but the cycle check can end the walk with this problem. TIP is
    // left `submitted` so a walk without that check would report TIP's state
    // rather than loop forever.
    let mut store = seed_with_plan();
    put(&mut store, link(MIDDLE, 'a', Some('b'), Some(TIP)));
    let mut tip = link(TIP, 'b', Some('a'), Some(MIDDLE));
    tip.state = ReviewState::Submitted;
    put(&mut store, tip);
    let (tip, broken, problem, _) = chain_refusal(gate_at(&store, 'b'));
    assert_eq!(tip, TIP);
    assert_eq!(broken, TIP, "the link that closes the cycle is named");
    assert_eq!(problem, Problem::Cycle);
}

#[test]
fn a_follow_up_that_does_not_start_where_the_followed_review_ended_is_refused() {
    // The follow-up's range starts at `c`, but the review it follows ended
    // at `a`: the commits between them were never reviewed.
    let mut store = seed_with_plan();
    put(&mut store, link(ROOT, 'a', None, None));
    put(&mut store, link(TIP, 'b', Some('c'), Some(ROOT)));
    let (tip, broken, problem, message) = chain_refusal(gate_at(&store, 'b'));
    assert_eq!(tip, TIP);
    assert_eq!(broken, ROOT);
    assert_eq!(
        problem,
        Problem::Discontinuous {
            follower: TIP.to_string(),
            follower_base: Some(sha('c')),
            link_head: sha('a'),
        }
    );
    assert!(
        message.contains("cccccccccccc") && message.contains("aaaaaaaaaaaa"),
        "both SHAs must be named: {message}"
    );
    assert!(
        message.contains(TIP),
        "the follower is not named: {message}"
    );

    // A follow-up with no recorded base at all is just as discontinuous.
    amend(&mut store, TIP, |r| {
        r.target = ReviewTarget::Change {
            head: sha('b'),
            base: None,
        };
    });
    let (_, _, problem, _) = chain_refusal(gate_at(&store, 'b'));
    assert_eq!(
        problem,
        Problem::Discontinuous {
            follower: TIP.to_string(),
            follower_base: None,
            link_head: sha('a'),
        }
    );
}

#[test]
fn a_discontinuity_between_middle_and_root_is_found_too() {
    let mut store = seed_three_link_chain();
    amend(&mut store, MIDDLE, |r| {
        r.target = ReviewTarget::Change {
            head: sha('b'),
            base: Some(sha('d')),
        };
    });
    let (_, broken, problem, _) = chain_refusal(gate_at(&store, 'c'));
    assert_eq!(broken, ROOT);
    assert_eq!(
        problem,
        Problem::Discontinuous {
            follower: MIDDLE.to_string(),
            follower_base: Some(sha('d')),
            link_head: sha('a'),
        }
    );
}

#[test]
fn a_chain_cannot_borrow_another_plans_full_review() {
    // The full review implements a DIFFERENT approved plan of the same item.
    let mut store = seed_two_link_chain();
    add_plan(&mut store, "plan-two", &phase_item(), PlanStatus::Approved);
    amend(&mut store, ROOT, |r| {
        r.implements = Some(ItemRef::Plan {
            slug: "plan-two".to_string(),
        });
    });
    // ROOT is itself an approving candidate under plan-two, but it is stale
    // at `b`; the follow-up's chain is what is at HEAD.
    let (tip, broken, problem, message) = chain_refusal(gate_at(&store, 'b'));
    assert_eq!(tip, TIP);
    assert_eq!(broken, ROOT);
    assert_eq!(
        problem,
        Problem::WrongPlan {
            expected: "plan-one".to_string(),
            target: format!("change/{}", sha('a')),
            implements: Some("plan/plan-two".to_string()),
        }
    );
    assert!(
        message.contains("plan/plan-one") && message.contains("plan/plan-two"),
        "{message}"
    );

    // A followed review that implements no plan at all is refused the same way.
    amend(&mut store, ROOT, |r| r.implements = None);
    let (_, broken, problem, _) = chain_refusal(gate_at(&store, 'b'));
    assert_eq!(broken, ROOT);
    assert_eq!(
        problem,
        Problem::WrongPlan {
            expected: "plan-one".to_string(),
            target: format!("change/{}", sha('a')),
            implements: None,
        }
    );
}

#[test]
fn a_followed_review_that_is_not_a_change_review_is_refused() {
    let mut store = seed_two_link_chain();
    amend(&mut store, ROOT, |r| {
        r.target = ReviewTarget::Item(ItemRef::Task {
            slug: "solo".to_string(),
        });
    });
    let (_, broken, problem, _) = chain_refusal(gate_at(&store, 'b'));
    assert_eq!(broken, ROOT);
    assert_eq!(
        problem,
        Problem::WrongPlan {
            expected: "plan-one".to_string(),
            target: "task/solo".to_string(),
            implements: Some("plan/plan-one".to_string()),
        }
    );
}

#[test]
fn a_full_approve_at_head_satisfies_the_gate_beside_a_broken_follow_up() {
    // The broken follow-up sorts FIRST, so the search must continue past it.
    let mut store = seed_with_plan();
    let mut root = link(ROOT, 'a', None, None);
    root.verdict = Some(Verdict::RequestChanges);
    put(&mut store, root);
    put(
        &mut store,
        link("2026-09-13-1200-aaaa", 'b', Some('a'), Some(ROOT)),
    );
    put(&mut store, link("2026-09-13-1300-full", 'b', None, None));
    let decision = gate_at(&store, 'b').unwrap();
    assert!(
        matches!(decision, GateDecision::Satisfied { ref review_id, .. } if review_id == "2026-09-13-1300-full"),
        "{decision:?}"
    );
}

#[test]
fn a_chain_failure_at_head_is_reported_in_preference_to_a_stale_review() {
    // A stale full approve sorts first and would be the stale refusal; the
    // follow-up that IS at HEAD has a broken chain, which is what to fix.
    let mut store = seed_with_plan();
    put(&mut store, link("2026-09-13-0900-olde", 'd', None, None));
    let mut root = link(ROOT, 'a', None, None);
    root.state = ReviewState::Submitted;
    put(&mut store, root);
    put(&mut store, link(TIP, 'b', Some('a'), Some(ROOT)));
    let (tip, broken, _, _) = chain_refusal(gate_at(&store, 'b'));
    assert_eq!(tip, TIP);
    assert_eq!(broken, ROOT);
}

#[test]
fn the_first_chain_failure_by_review_id_is_the_one_reported() {
    let mut store = seed_with_plan();
    let mut root = link(ROOT, 'a', None, None);
    root.verdict = Some(Verdict::RequestChanges);
    put(&mut store, root);
    put(
        &mut store,
        link("2026-09-13-1200-bbbb", 'b', Some('a'), Some("gone")),
    );
    put(
        &mut store,
        link("2026-09-13-1200-aaaa", 'b', Some('a'), Some(ROOT)),
    );
    let (tip, broken, _, _) = chain_refusal(gate_at(&store, 'b'));
    assert_eq!(tip, "2026-09-13-1200-aaaa");
    assert_eq!(broken, ROOT);
}

#[test]
fn with_no_probe_a_follow_up_still_needs_its_chain() {
    // The server and a cwd outside any checkout observe nothing. A follow-up
    // must not satisfy (b) on its own there either.
    let mut store = seed_with_plan();
    let mut root = link(ROOT, 'a', None, None);
    root.verdict = Some(Verdict::RequestChanges);
    put(&mut store, root);
    put(&mut store, link(TIP, 'b', Some('a'), Some(ROOT)));
    let unobserved = |store: &MemoryStore| {
        check_reviewed_gate(store, PROJECT, &phase_item(), &Gate::enforcing(None))
    };
    let (tip, broken, problem, _) = chain_refusal(unobserved(&store));
    assert_eq!(tip, TIP);
    assert_eq!(broken, ROOT);
    assert_eq!(problem, Problem::NothingToRecheck);

    // The same refusal when rdm manages no worktree for the item.
    let no_worktree = MemoryWorktreeProbe::new();
    assert!(matches!(
        check_reviewed_gate(
            &store,
            PROJECT,
            &phase_item(),
            &Gate::enforcing(Some(&no_worktree)),
        ),
        Err(Error::GateFollowUpChain { .. })
    ));
}

#[test]
fn with_no_probe_a_follow_up_over_a_valid_chain_satisfies_the_gate() {
    // The follow-up sorts first, so it — not the full review behind it — is
    // the candidate the unobserved search reaches.
    let mut store = seed_with_plan();
    put(&mut store, link("2026-09-13-1300-root", 'a', None, None));
    put(
        &mut store,
        link(
            "2026-09-13-1200-tipp",
            'b',
            Some('a'),
            Some("2026-09-13-1300-root"),
        ),
    );
    let decision =
        check_reviewed_gate(&store, PROJECT, &phase_item(), &Gate::enforcing(None)).unwrap();
    assert!(
        matches!(decision, GateDecision::Satisfied { ref review_id, .. } if review_id == "2026-09-13-1200-tipp"),
        "{decision:?}"
    );
}

#[test]
fn an_override_waives_a_chain_failure_but_never_a_dirty_worktree() {
    let mut store = seed_two_link_chain();
    amend(&mut store, ROOT, |r| {
        r.verdict = Some(Verdict::RequestChanges);
    });
    let clean = probe_at('b');
    assert!(matches!(
        check_reviewed_gate(
            &store,
            PROJECT,
            &phase_item(),
            &Gate::enforcing(Some(&clean)),
        ),
        Err(Error::GateFollowUpChain { .. })
    ));
    assert!(matches!(
        check_reviewed_gate(
            &store,
            PROJECT,
            &phase_item(),
            &Gate::enforcing(Some(&clean)).with_override("hotfix", "alice"),
        )
        .unwrap(),
        GateDecision::Overridden(_)
    ));
    let dirty = MemoryWorktreeProbe::new()
        .with_worktree(&phase_item(), "/wt/gates", &["oops.rs"])
        .with_head(&phase_item(), &sha('b'));
    let err = check_reviewed_gate(
        &store,
        PROJECT,
        &phase_item(),
        &Gate::enforcing(Some(&dirty)).with_override("hotfix", "alice"),
    )
    .unwrap_err();
    assert!(
        matches!(err, Error::GateWorktreeDirty { .. }),
        "got {err:?}"
    );
}

#[test]
fn a_dirty_worktree_still_refuses_behind_a_valid_chain() {
    let store = seed_two_link_chain();
    let dirty = MemoryWorktreeProbe::new()
        .with_worktree(&phase_item(), "/wt/gates", &["oops.rs"])
        .with_head(&phase_item(), &sha('b'));
    let err = check_reviewed_gate(
        &store,
        PROJECT,
        &phase_item(),
        &Gate::enforcing(Some(&dirty)),
    )
    .unwrap_err();
    assert!(
        matches!(err, Error::GateWorktreeDirty { .. }),
        "got {err:?}"
    );
}

#[test]
fn a_task_chain_gets_the_same_two_outcomes() {
    let item = task_item("solo");
    let mut store = seed();
    add_plan(&mut store, "plan-one", &item, PlanStatus::Approved);
    put(&mut store, link(ROOT, 'a', None, None));
    put(&mut store, link(TIP, 'b', Some('a'), Some(ROOT)));
    let probe = MemoryWorktreeProbe::new()
        .with_worktree(&item, "/wt/solo", &[])
        .with_head(&item, &sha('b'));
    let gate = Gate::enforcing(Some(&probe));
    assert!(matches!(
        check_reviewed_gate(&store, PROJECT, &item, &gate).unwrap(),
        GateDecision::Satisfied { ref review_id, .. } if review_id == TIP
    ));

    amend(&mut store, ROOT, |r| {
        r.verdict = Some(Verdict::RequestChanges);
    });
    let err = check_reviewed_gate(&store, PROJECT, &item, &gate).unwrap_err();
    let Error::GateFollowUpChain {
        ref item, ref link, ..
    } = err
    else {
        panic!("expected GateFollowUpChain, got {err:?}");
    };
    assert_eq!(item, "task/solo");
    assert_eq!(link, ROOT);
}

#[test]
fn the_gated_phase_write_refuses_a_broken_chain_and_accepts_a_valid_one() {
    let mut store = seed_two_link_chain();
    amend(&mut store, ROOT, |r| r.state = ReviewState::Submitted);
    let probe = probe_at('b');
    let write = |store: &mut MemoryStore| {
        update_phase_gated(
            store,
            PROJECT,
            ROADMAP,
            STEM,
            Some(PhaseStatus::Reviewed),
            &Gate::enforcing(Some(&probe)),
        )
    };
    let err = write(&mut store).unwrap_err();
    assert!(
        matches!(err, Error::GateFollowUpChain { .. }),
        "got {err:?}"
    );
    let phase = rdm_ext_roadmaps::io::load_phase(&store, PROJECT, ROADMAP, STEM).unwrap();
    assert_eq!(phase.frontmatter.status, PhaseStatus::NeedsReview);

    amend(&mut store, ROOT, |r| r.state = ReviewState::Addressed);
    let phase = write(&mut store).unwrap();
    assert_eq!(phase.frontmatter.status, PhaseStatus::Reviewed);
}

// ---------------------------------------------------------------------------
// Stale selection — the stale refusal names the chain tip
// ---------------------------------------------------------------------------

/// Unwraps a [`Error::GateStaleChangeReview`] into `(review_id, message)`.
fn stale_refusal(result: rdm_ext_gates::Result<GateDecision>) -> (String, String) {
    let err = result.expect_err("the gate must refuse");
    let message = err.to_string();
    match err {
        Error::GateStaleChangeReview { review_id, .. } => (review_id, message),
        other => panic!("expected GateStaleChangeReview, got {other:?}"),
    }
}

#[test]
fn a_stale_refusal_names_the_follow_up_whatever_order_the_ids_sort_in() {
    // After a commit past the follow-up's head BOTH the full review and the
    // follow-up are stale candidates. Review ids created in the same minute
    // order by a random suffix, so the follow-up is named by chain position,
    // never by id order.
    for (root_id, tip_id) in [
        ("2026-09-13-1000-aaaa", "2026-09-13-1000-bbbb"),
        ("2026-09-13-1000-bbbb", "2026-09-13-1000-aaaa"),
    ] {
        let mut store = seed_with_plan();
        put(&mut store, link(root_id, 'a', None, None));
        put(&mut store, link(tip_id, 'b', Some('a'), Some(root_id)));
        let (named, message) = stale_refusal(gate_at(&store, 'c'));
        assert_eq!(
            named, tip_id,
            "root {root_id} / follow-up {tip_id}: the chain tip must be named"
        );
        assert!(
            message.contains(&format!(
                "start a review `on` `change/HEAD` that `follows` `{tip_id}`"
            )),
            "the follow-up hint must name the same review: {message}"
        );
        assert!(
            message.contains("bbbbbbbbbbbb") && message.contains("cccccccccccc"),
            "the tip's head and the observed head must be named: {message}"
        );
        assert!(
            message.contains("`implements` `plan/<slug>`"),
            "the full re-review remedy must stay: {message}"
        );
    }
}

#[test]
fn a_stale_refusal_names_the_tip_of_a_three_link_chain() {
    // Ids chosen so the tip sorts in the MIDDLE: neither first nor last.
    let mut store = seed_with_plan();
    put(&mut store, link("2026-09-13-1000-cccc", 'a', None, None));
    put(
        &mut store,
        link(
            "2026-09-13-1000-aaaa",
            'b',
            Some('a'),
            Some("2026-09-13-1000-cccc"),
        ),
    );
    put(
        &mut store,
        link(
            "2026-09-13-1000-bbbb",
            'c',
            Some('b'),
            Some("2026-09-13-1000-aaaa"),
        ),
    );
    let (named, _) = stale_refusal(gate_at(&store, 'd'));
    assert_eq!(named, "2026-09-13-1000-bbbb");
}

#[test]
fn unrelated_stale_reviews_tie_break_by_review_id() {
    // Two full reviews, neither following the other: the existing
    // first-by-id rule decides.
    let mut store = seed_with_plan();
    put(&mut store, link("2026-09-13-1000-bbbb", 'b', None, None));
    put(&mut store, link("2026-09-13-1000-aaaa", 'a', None, None));
    let (named, _) = stale_refusal(gate_at(&store, 'c'));
    assert_eq!(named, "2026-09-13-1000-aaaa");
}

#[test]
fn stale_reviews_that_all_follow_each_other_still_name_one_deterministically() {
    // A hand-written cycle leaves no candidate un-followed; the refusal must
    // still be the stale one, naming the first by id.
    let mut store = seed_with_plan();
    put(
        &mut store,
        link(
            "2026-09-13-1000-aaaa",
            'a',
            Some('b'),
            Some("2026-09-13-1000-bbbb"),
        ),
    );
    put(
        &mut store,
        link(
            "2026-09-13-1000-bbbb",
            'b',
            Some('a'),
            Some("2026-09-13-1000-aaaa"),
        ),
    );
    let (named, _) = stale_refusal(gate_at(&store, 'c'));
    assert_eq!(named, "2026-09-13-1000-aaaa");
}

#[test]
fn a_stale_follow_up_is_never_reported_as_a_chain_failure() {
    // The chain is only walked for a follow-up that passed the HEAD match.
    let mut store = seed_two_link_chain();
    amend(&mut store, ROOT, |r| {
        r.verdict = Some(Verdict::RequestChanges);
    });
    let (named, _) = stale_refusal(gate_at(&store, 'c'));
    assert_eq!(named, TIP);
}

// ---------------------------------------------------------------------------
// The override reaches the gate through an operation's call context
// ---------------------------------------------------------------------------

/// A call context of `actor` carrying `gate.override = value`.
fn override_context(actor: Option<&str>, value: serde_json::Value) -> CallContext {
    CallContext::new(actor.map(str::to_string))
        .with_entry(rdm_ext_gates::GATE_OVERRIDE, value)
        .unwrap()
}

#[test]
fn an_override_reaches_the_gate_through_the_call_context() {
    let mut store = seed();
    let item = phase_item();
    let context = override_context(Some("alice"), json!("hotfix"));
    let gate = ReviewedGate::from_context(true, None, &context).unwrap();
    let update = decide(&store, PROJECT, &item, true, &gate).unwrap();
    assert!(
        matches!(update, rdm_core::ops::GateOverrideUpdate::Set(_)),
        "{update:?}"
    );
    let doc = write_phase_status(
        &mut store,
        PROJECT,
        ROADMAP,
        STEM,
        Some(PhaseStatus::Reviewed),
        update,
    )
    .unwrap();
    assert_eq!(
        doc.frontmatter.gate_override,
        Some(GateOverride {
            reason: "hotfix".to_string(),
            actor: "alice".to_string(),
            at: jiff::ZonedDateTime::now().date(),
        })
    );
}

#[test]
fn an_override_without_an_actor_is_refused() {
    let context = override_context(None, json!("hotfix"));
    let err = ReviewedGate::from_context(true, None, &context).unwrap_err();
    assert!(matches!(err, Error::GateOverrideNoActor), "{err:?}");
    assert_eq!(
        err.to_string(),
        "`gate.override` needs an actor in the call context"
    );
}

#[test]
fn a_non_string_override_is_refused() {
    let context = override_context(Some("alice"), json!(true));
    let err = ReviewedGate::from_context(true, None, &context).unwrap_err();
    assert!(matches!(err, Error::GateOverrideNotAString), "{err:?}");
    assert_eq!(
        err.to_string(),
        "the `gate.override` context entry must be a string"
    );
}

#[test]
fn a_context_without_an_override_reaches_the_gate_unbypassed() {
    let store = seed();
    let gate =
        ReviewedGate::from_context(true, None, &CallContext::new(Some("alice".into()))).unwrap();
    assert!(!gate.has_override());
    let err = check_reviewed_gate_with(&store, PROJECT, &phase_item(), &gate).unwrap_err();
    assert!(matches!(err, Error::GateNoApprovedPlan(_)), "{err:?}");
}

// ---------------------------------------------------------------------------
// `gate.approvals` — the approving change reviews of some items
// ---------------------------------------------------------------------------

/// `gate.approvals` for `items`, as the host answers it.
fn approvals(store: &mut MemoryStore, items: &[ItemRef]) -> serde_json::Value {
    let mut host = ExtensionHost::builder(rdm_core::vocabulary::base_registry())
        .extension(Box::new(rdm_ext_gates::GatesExtension::new()))
        .extension(Box::new(rdm_ext_tasks::TasksExtension::new()))
        .extension(Box::new(rdm_ext_roadmaps::RoadmapsExtension::new()))
        .extension(Box::new(rdm_ext_plans::PlansExtension::new()))
        .extension(Box::new(rdm_ext_reviews::ReviewsExtension::new()))
        .build();
    assert!(host.refusals().is_empty(), "{:?}", host.refusals());
    host.call(
        rdm_host::Ports::new(store, &CallContext::new(None)),
        "gate.approvals",
        json!({ "project": PROJECT, "items": items }),
    )
    .unwrap()
    .output
}

/// The approvals of the phase alone.
fn phase_approvals(store: &mut MemoryStore) -> serde_json::Value {
    approvals(store, &[phase_item()])[0].take()
}

/// `time` as a review's `submitted`.
fn at(time: &str) -> Option<Timestamp> {
    Some(time.parse().unwrap())
}

#[test]
fn a_full_review_and_a_whole_chain_are_approvals_from_the_full_reviews_base() {
    // The gate is off in this project, which changes nothing here.
    let mut store = seed_with_plan();
    put(&mut store, link(ROOT, 'a', Some('9'), None));
    put(&mut store, link(TIP, 'b', Some('a'), Some(ROOT)));
    assert_eq!(
        phase_approvals(&mut store),
        json!([
            { "review": ROOT, "head": sha('a'), "base": sha('9') },
            { "review": TIP, "head": sha('b'), "base": sha('9') },
        ])
    );
}

#[test]
fn an_approval_without_a_recorded_base_gives_none() {
    let mut store = seed_with_plan();
    put(&mut store, link(ROOT, 'a', None, None));
    assert_eq!(
        phase_approvals(&mut store),
        json!([{ "review": ROOT, "head": sha('a') }])
    );
}

#[test]
fn a_follow_up_whose_chain_is_broken_says_how_the_gate_would() {
    let mut store = seed_two_link_chain();
    amend(&mut store, ROOT, |r| r.state = ReviewState::Submitted);
    let found = phase_approvals(&mut store);
    let broken = found[1]["broken"].as_str().unwrap();
    assert!(found[1]["base"].is_null(), "{found}");
    let (_, _, _, refusal) = chain_refusal(gate_at(&store, 'b'));
    assert!(refusal.contains(broken), "{broken}\n{refusal}");
}

#[test]
fn only_an_approving_review_that_stands_is_an_approval() {
    let mut store = seed_with_plan();
    for (id, verdict, state) in [
        ("r1", Some(Verdict::Approve), ReviewState::Dismissed),
        ("r2", Some(Verdict::RequestChanges), ReviewState::Addressed),
        ("r3", None, ReviewState::Draft),
    ] {
        put(
            &mut store,
            Review {
                verdict,
                state,
                ..link(id, 'a', None, None)
            },
        );
    }
    assert_eq!(phase_approvals(&mut store), json!([]));
}

#[test]
fn the_approvals_of_every_plan_count_whatever_became_of_it_oldest_first() {
    let mut store = seed();
    add_plan(
        &mut store,
        "plan-one",
        &phase_item(),
        PlanStatus::Superseded,
    );
    add_plan(&mut store, "plan-two", &phase_item(), PlanStatus::Approved);
    // By when it was submitted, and only then by id.
    put(
        &mut store,
        Review {
            submitted: at("2026-09-13T12:00:00Z"),
            ..link("r1", 'c', None, None)
        },
    );
    put(
        &mut store,
        Review {
            submitted: at("2026-09-13T10:00:00Z"),
            implements: Some(ItemRef::Plan {
                slug: "plan-two".to_string(),
            }),
            ..link("r2", 'a', None, None)
        },
    );
    let found = phase_approvals(&mut store);
    let ids: Vec<&str> = found
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["review"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["r2", "r1"]);
}

#[test]
fn several_items_are_answered_in_their_order_and_a_roadmap_by_its_own_reviews() {
    let mut store = seed_with_plan();
    let roadmap = ItemRef::Roadmap {
        roadmap: "gates".to_string(),
    };
    let of_roadmap = |review: Review| Review {
        implements: Some(roadmap.clone()),
        ..review
    };
    put(&mut store, link("r1", 'a', None, None));
    put(&mut store, of_roadmap(link("r2", 'b', Some('9'), None)));
    put(
        &mut store,
        of_roadmap(link("r3", 'c', Some('b'), Some("r2"))),
    );
    // It follows a review of a plan, so it is no whole chain of the roadmap.
    put(
        &mut store,
        of_roadmap(link("r4", 'd', Some('a'), Some("r1"))),
    );
    let found = approvals(&mut store, &[roadmap, task_item("no-plan"), phase_item()]);
    assert_eq!(
        found,
        json!([
            [
                { "review": "r2", "head": sha('b'), "base": sha('9') },
                { "review": "r3", "head": sha('c'), "base": sha('9') },
                {
                    "review": "r4",
                    "head": sha('d'),
                    "broken": format!(
                        "its chain back to a full review is broken at review r1: it is not a \
                         change review of roadmap/gates (it reviews change/{} and implements \
                         plan/plan-one)",
                        sha('a')
                    )
                },
            ],
            [],
            [{ "review": "r1", "head": sha('a') }],
        ])
    );
}
