//! Pure derivation of an item's outcome from its history, its
//! implementation plans, the project's reviews and its run records.

use rdm_core::document::Document;
use rdm_core::item_ref::ItemRef;
use rdm_core::model::ReviewTarget;
use rdm_core::ops::history::HistoryEntry;
use rdm_ext_plans::model::{Plan, PlanStatus};
use rdm_ext_reviews::model::{Review, Verdict};
use rdm_ext_runs::model::{Run, RunUnit};
use rdm_kernel::Timestamp;

use super::corpus::{
    ImplementationStart, Outcome, PlanAbsent, PlanRound, PlanSnapshot, StageOutcome, StartSource,
};
use super::dispatch_index::DispatchRecord;
use super::score::stage_burden;

/// One revision of an item, reduced to what the miner reads. Fields are
/// `None` for a revision that did not parse or removed the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    /// The revision id.
    pub sha: String,
    /// When it was committed.
    pub committed_at: Timestamp,
    /// The status at that revision (`not-started`, `in-progress`, ...).
    pub status: Option<String>,
    /// The difficulty at that revision (phases only).
    pub difficulty: Option<String>,
    /// The body at that revision.
    pub body: Option<String>,
    /// The title at that revision.
    pub title: Option<String>,
}

impl Snapshot {
    /// Reduces a history entry, reading status/difficulty/title through `view`.
    pub fn from_entry<T>(
        entry: &HistoryEntry<T>,
        view: impl Fn(&T) -> (String, Option<String>, String),
    ) -> Self {
        let rev = entry.revision();
        let (status, difficulty, body, title) = match entry.document() {
            Some(doc) => {
                let (s, d, t) = view(&doc.frontmatter);
                (Some(s), d, Some(doc.body.clone()), Some(t))
            }
            None => (None, None, None, None),
        };
        Self {
            sha: rev.sha.clone(),
            committed_at: rev.committed_at,
            status,
            difficulty,
            body,
            title,
        }
    }
}

/// The status changes an outcome counts.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Transitions {
    /// How many were from `needs-review` to `in-progress`.
    pub review_bounces: u32,
    /// When each entry into `blocked` was committed.
    pub parks: Vec<Timestamp>,
}

/// The [`Transitions`] over the parsed snapshots from index `from` on.
/// Unparseable revisions are skipped, so a transition across one still
/// counts.
#[must_use]
pub fn status_transitions(snapshots: &[Snapshot], from: usize) -> Transitions {
    let mut prev: Option<&str> = snapshots[..from.min(snapshots.len())]
        .iter()
        .rev()
        .find_map(|s| s.status.as_deref());
    let mut out = Transitions::default();
    for s in snapshots.iter().skip(from) {
        let Some(status) = s.status.as_deref() else {
            continue;
        };
        if prev == Some(status) {
            continue;
        }
        if prev == Some("needs-review") && status == "in-progress" {
            out.review_bounces += 1;
        }
        if status == "blocked" {
            out.parks.push(s.committed_at);
        }
        prev = Some(status);
    }
    out
}

/// The submitted reviews that bear on one item. "Submitted" means the review
/// carries a verdict (submitted, addressed or dismissed).
pub struct ItemReviews<'a> {
    /// Reviews of a plan implementing the item, each with the plan's slug.
    pub plan: Vec<(&'a str, &'a Document<Review>)>,
    /// Change reviews whose `implements` is one of those plans.
    pub code: Vec<&'a Document<Review>>,
    /// Document reviews of the item itself, for an item with no plan at all.
    pub document: Vec<&'a Document<Review>>,
}

impl<'a> ItemReviews<'a> {
    /// The reviews among `reviews` that bear on `item`, whose plans are
    /// `plans`.
    #[must_use]
    pub fn of(
        item: &ItemRef,
        plans: &'a [(String, Document<Plan>)],
        reviews: &'a [(String, Document<Review>)],
    ) -> Self {
        let plan_of = |target: Option<&ItemRef>| match target {
            Some(ItemRef::Plan { slug }) => plans
                .iter()
                .map(|(s, _)| s.as_str())
                .find(|s| *s == slug.as_str()),
            _ => None,
        };
        let mut out = Self {
            plan: Vec::new(),
            code: Vec::new(),
            document: Vec::new(),
        };
        for (_, doc) in reviews {
            let r = &doc.frontmatter;
            if r.verdict.is_none() {
                continue;
            }
            if let Some(slug) = plan_of(r.target.item()) {
                out.plan.push((slug, doc));
            } else if matches!(r.target, ReviewTarget::Change { .. })
                && plan_of(r.implements.as_ref()).is_some()
            {
                out.code.push(doc);
            } else if plans.is_empty() && r.target.item() == Some(item) {
                out.document.push(doc);
            }
        }
        out
    }
}

/// How many reviews there are, how many asked for changes, and how many
/// comments those hold.
fn tally<'a>(reviews: impl IntoIterator<Item = &'a Document<Review>>) -> (u32, u32, u32) {
    let (mut rounds, mut changes, mut findings) = (0, 0, 0);
    for doc in reviews {
        rounds += 1;
        if doc.frontmatter.verdict == Some(Verdict::RequestChanges) {
            changes += 1;
            findings += count(doc.frontmatter.comments.iter());
        }
    }
    (rounds, changes, findings)
}

/// Fills the review- and plan-derived outcome fields.
///
/// Plan rounds are the item's plan reviews; code rounds are its change
/// reviews, or — for an item with no plan at all — the document reviews of
/// the item itself. Blocking findings are the comments on the counted
/// `request-changes` reviews.
pub fn review_outcome(
    plans: &[(String, Document<Plan>)],
    reviews: &ItemReviews<'_>,
    out: &mut Outcome,
) {
    out.superseded_plans = count(
        plans
            .iter()
            .filter(|(_, p)| p.frontmatter.status == PlanStatus::Superseded),
    );
    let (plan_rounds, plan_changes, plan_findings) = tally(reviews.plan.iter().map(|(_, r)| *r));
    let (code_rounds, code_changes, code_findings) =
        tally(reviews.code.iter().chain(&reviews.document).copied());
    out.plan_review_rounds = plan_rounds;
    out.plan_changes_requested = plan_changes;
    out.code_review_rounds = code_rounds;
    out.code_changes_requested = code_changes;
    out.blocking_findings = plan_findings + code_findings;
}

/// The run-unit entries recorded for `item`: a roadmap run's units named by
/// the phase's stem, or every unit of a run targeting the task.
pub fn units_of<'a>(
    item: &'a ItemRef,
    runs: &'a [Run],
) -> impl Iterator<Item = (&'a Run, &'a RunUnit)> {
    runs.iter()
        .flat_map(|run| run.units.iter().map(move |unit| (run, unit)))
        .filter(move |(run, unit)| match item {
            ItemRef::Phase { roadmap, stem } => {
                run.target.roadmap() == Some(roadmap.as_str()) && unit.unit == *stem
            }
            ItemRef::Task { slug } => run.target.task() == Some(slug.as_str()),
            _ => false,
        })
}

fn escalated(unit: &RunUnit) -> bool {
    unit.outcome.as_deref() == Some("escalated")
}

/// Fills the run-derived fields from the item's `units`: how many ended
/// `escalated`, and the highest attempt.
pub fn run_outcome(units: &[(&Run, &RunUnit)], out: &mut Outcome) {
    out.escalations = count(units.iter().filter(|(_, u)| escalated(u)));
    out.dispatch_attempts = units.iter().map(|(_, u)| u.attempt).max();
}

/// When the item's implementation began, by the first of these that is known:
/// the first implementer of the item's earliest unit, whose index record is
/// `first_unit`; the first approval of one of its plans; or, for an item with
/// no plan, its dispatch.
#[must_use]
pub fn implementation_start(
    first_unit: Option<&DispatchRecord>,
    has_plan: bool,
    reviews: &ItemReviews<'_>,
    dispatched_at: Timestamp,
) -> Option<ImplementationStart> {
    // docs/estimator-history-eval.md#when-implementation-began: a time that
    // is too late would show the estimator the future. So a unit that launched
    // no implementer does not hand over to a later one, and the first approval
    // is taken, not the last.
    if let Some(at) = first_unit.and_then(|r| r.implementation_started_at) {
        return Some(ImplementationStart {
            at,
            source: StartSource::DispatchIndex,
        });
    }
    if !has_plan {
        return Some(ImplementationStart {
            at: dispatched_at,
            source: StartSource::Dispatch,
        });
    }
    let at = approvals(reviews).map(|(at, _)| at).min()?;
    Some(ImplementationStart {
        at,
        source: StartSource::PlanApproval,
    })
}

/// When each of the item's plans was approved, with its slug.
fn approvals<'a>(reviews: &ItemReviews<'a>) -> impl Iterator<Item = (Timestamp, &'a str)> {
    reviews
        .plan
        .iter()
        .filter(|(_, r)| r.frontmatter.verdict == Some(Verdict::Approve))
        .filter_map(|(slug, r)| Some((r.frontmatter.submitted?, *slug)))
}

/// The plan approved last by `at`, and when.
#[must_use]
pub fn approved_plan<'a>(reviews: &ItemReviews<'a>, at: Timestamp) -> Option<(Timestamp, &'a str)> {
    approvals(reviews)
        .filter(|(approved, _)| *approved <= at)
        .max()
}

/// One committed revision of a plan's text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanRevision {
    /// The revision id.
    pub sha: String,
    /// When it was committed.
    pub committed_at: Timestamp,
    /// The text then.
    pub body: String,
}

/// The approved plan as the last of its `revisions` (oldest first) committed
/// by `at` holds it.
///
/// # Errors
///
/// [`PlanAbsent::NotCommitted`] when none was committed by then.
pub fn plan_snapshot(
    slug: &str,
    approved_at: Timestamp,
    revisions: &[PlanRevision],
    at: Timestamp,
) -> Result<PlanSnapshot, PlanAbsent> {
    // docs/estimator-history-eval.md#when-implementation-began
    let revision = revisions
        .iter()
        .rfind(|r| r.committed_at <= at)
        .ok_or(PlanAbsent::NotCommitted)?;
    Ok(PlanSnapshot {
        slug: slug.to_owned(),
        approved_at,
        sha: revision.sha.clone(),
        body: revision.body.clone(),
    })
}

/// The plan reviews submitted by `at`, oldest first.
#[must_use]
pub fn plan_rounds(reviews: &ItemReviews<'_>, at: Timestamp) -> Vec<PlanRound> {
    let mut rounds: Vec<PlanRound> = reviews
        .plan
        .iter()
        .filter_map(|(slug, doc)| {
            let r = &doc.frontmatter;
            Some(PlanRound {
                review: r.id.clone(),
                plan: (*slug).to_owned(),
                submitted: r.submitted.filter(|s| *s <= at)?,
                verdict: r.verdict?,
                summary: doc.body.clone(),
                comments: r.comments.iter().map(|c| c.body.clone()).collect(),
            })
        })
        .collect();
    rounds.sort_by(|a, b| (a.submitted, &a.review).cmp(&(b.submitted, &b.review)));
    rounds
}

/// The planning and the implementation outcome of an item dispatched at
/// `dispatched_at`, whose implementation began at `start`.
#[must_use]
pub fn stage_outcomes(
    reviews: &ItemReviews<'_>,
    transitions: &Transitions,
    units: &[(&Run, &RunUnit)],
    dispatched_at: Timestamp,
    start: Option<Timestamp>,
) -> (StageOutcome, StageOutcome) {
    // docs/estimator-history-eval.md#planning-and-implementation-outcomes
    let submitted = |doc: &Document<Review>| doc.frontmatter.submitted;
    let planned = reviews
        .plan
        .iter()
        .map(|(_, r)| *r)
        .filter(|r| start.is_none_or(|at| submitted(r).is_some_and(|s| s <= at)));
    // A review of an item's document from before its dispatch is no review of
    // code.
    let documented = reviews
        .document
        .iter()
        .copied()
        .filter(|r| submitted(r).is_some_and(|s| s > dispatched_at));
    let escalations: Vec<Timestamp> = units
        .iter()
        .filter(|(_, u)| escalated(u))
        .filter_map(|(_, u)| u.ended)
        .collect();
    // With no known start, an event is in neither stage.
    let split = |events: &[Timestamp]| {
        let Some(start) = start else { return (0, 0) };
        let before = count(events.iter().filter(|e| **e < start));
        (before, count(events.iter()) - before)
    };
    let (parks_before, parks_after) = split(&transitions.parks);
    let (escalations_before, escalations_after) = split(&escalations);
    let planning = stage(tally(planned), 0, parks_before, escalations_before);
    let implementation = stage(
        tally(reviews.code.iter().copied().chain(documented)),
        transitions.review_bounces,
        parks_after,
        escalations_after,
    );
    (planning, implementation)
}

fn stage(
    (review_rounds, changes_requested, blocking_findings): (u32, u32, u32),
    review_bounces: u32,
    parks: u32,
    escalations: u32,
) -> StageOutcome {
    let mut s = StageOutcome {
        observed: review_rounds > 0,
        review_rounds,
        changes_requested,
        blocking_findings,
        review_bounces,
        parks,
        escalations,
        burden: None,
    };
    s.burden = stage_burden(&s);
    s
}

fn count<I: Iterator>(it: I) -> u32 {
    u32::try_from(it.count()).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rdm_core::ops;
    use rdm_ext_tasks::model::TaskStatus;
    use rdm_extkit::test_support::seed::{SeedRoadmap, seed_roadmap};
    use rdm_kernel::store::{MemoryStore, Store};

    /// Writes open task `slug` of project `p` (low priority, body `b`),
    /// created today, straight through the task kind's typed view: the task
    /// operations live in the tasks extension.
    fn seed_task(s: &mut impl Store, slug: &str) {
        let doc = rdm_core::document::Document {
            frontmatter: rdm_ext_tasks::model::Task {
                project: "p".to_string(),
                title: slug.to_string(),
                status: TaskStatus::Open,
                priority: rdm_core::model::Priority::Low,
                created: jiff::ZonedDateTime::now().date(),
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
            body: "b".to_string(),
            unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
        };
        rdm_ext_tasks::io::write_task(s, "p", slug, &doc).unwrap();
    }
    use rdm_ext_plans::ops::CreatePlan;
    use rdm_ext_runs::model::{RunDriver, RunTarget};
    use rdm_ext_runs::ops::CreateRun;

    /// A store with project `p`, roadmap `r` and tasks `chore` and `other`.
    fn store() -> MemoryStore {
        let mut s = MemoryStore::new();
        ops::init::init(&mut s).unwrap();
        ops::project::create_project(&mut s, "p", "P").unwrap();
        seed_roadmap(
            &mut s,
            SeedRoadmap {
                project: "p",
                slug: "r",
                title: "R",
                ..Default::default()
            },
        )
        .unwrap();
        for slug in ["chore", "other"] {
            seed_task(&mut s, slug);
        }
        s
    }

    fn task(slug: &str) -> ItemRef {
        ItemRef::Task {
            slug: slug.to_owned(),
        }
    }

    /// Starts a review of `target` with `comments` comments, submitting it
    /// with `verdict` when one is given.
    fn review(s: &mut MemoryStore, target: ItemRef, comments: usize, verdict: Option<Verdict>) {
        let id = rdm_ext_reviews::ops::create_review(
            &mut rdm_extkit::test_support::StoreItems::new(s, crate::kinds()),
            rdm_ext_reviews::ops::CreateReview {
                project: "p",
                author: "t",
                target: ReviewTarget::from(target),
                body: Some("summary"),
                implements: None,
                change_branch: None,
                follows: None,
                rechecked: &[],
                guidance: None,
            },
        )
        .unwrap()
        .frontmatter
        .id;
        for _ in 0..comments {
            rdm_ext_reviews::ops::add_comment(
                &mut rdm_extkit::test_support::StoreItems::new(s, crate::kinds()),
                rdm_ext_reviews::ops::AddComment {
                    project: "p",
                    review_id: &id,
                    body: "fix this",
                    doc: None,
                    anchor: None,
                    anchor_state: None,
                    intended_path: None,
                    document: None,
                    gating: false,
                },
            )
            .unwrap();
        }
        if verdict.is_some() {
            // A plan review's verdict is applied through the plans
            // extension, as every surface applies it.
            let mut host = rdm_host::ExtensionHost::builder(rdm_core::vocabulary::base_registry())
                .extension(Box::new(rdm_ext_plans::PlansExtension::new()))
                .build();
            rdm_ext_reviews::ops::submit_review(
                &mut rdm_extkit::items::Hosted::new(s, &mut host, rdm_host::CallContext::new(None)),
                "p",
                &id,
                verdict,
            )
            .unwrap();
        }
    }

    fn outcome_of(s: &MemoryStore, item: &ItemRef) -> Outcome {
        let plans = rdm_ext_plans::io::PlansByItem::read(crate::kinds(), s, "p").unwrap();
        let reviews = rdm_ext_reviews::io::list_reviews(s, "p").unwrap();
        let mut out = Outcome::default();
        let plans = plans.implementing(item).unwrap();
        review_outcome(plans, &ItemReviews::of(item, plans, &reviews), &mut out);
        out
    }

    #[test]
    fn a_planless_item_is_scored_from_its_own_document_reviews() {
        let mut s = store();
        review(&mut s, task("chore"), 3, Some(Verdict::RequestChanges));
        review(&mut s, task("chore"), 1, Some(Verdict::Approve));
        // A draft carries no verdict and is not a round.
        review(&mut s, task("chore"), 5, None);
        // Another item's review is not this item's.
        review(&mut s, task("other"), 7, Some(Verdict::RequestChanges));

        let out = outcome_of(&s, &task("chore"));
        assert_eq!(out.code_review_rounds, 2);
        assert_eq!(out.code_changes_requested, 1);
        assert_eq!(out.blocking_findings, 3);
        assert_eq!(out.plan_review_rounds, 0);
    }

    #[test]
    fn document_reviews_do_not_count_once_the_item_has_a_plan() {
        let mut s = store();
        rdm_ext_plans::ops::create_plan(
            &mut rdm_extkit::test_support::StoreItems::new(&mut s, crate::kinds()),
            CreatePlan {
                project: "p",
                slug: "chore-plan",
                title: "Plan",
                implements: ReviewTarget::from(task("chore")),
                supersedes: None,
                body: Some("plan"),
            },
        )
        .unwrap();
        review(&mut s, task("chore"), 2, Some(Verdict::RequestChanges));

        let out = outcome_of(&s, &task("chore"));
        assert_eq!(out.code_review_rounds, 0);
        assert_eq!(out.blocking_findings, 0);
    }

    #[test]
    fn a_planless_items_review_from_before_its_dispatch_is_no_code_review() {
        let mut s = store();
        review(&mut s, task("chore"), 2, Some(Verdict::RequestChanges));
        let reviews = rdm_ext_reviews::io::list_reviews(&s, "p").unwrap();
        let submitted = reviews[0].1.frontmatter.submitted.unwrap();
        let item = task("chore");
        let implementation = |dispatched_at: Timestamp| {
            stage_outcomes(
                &ItemReviews::of(&item, &[], &reviews),
                &Transitions::default(),
                &[],
                dispatched_at,
                Some(dispatched_at),
            )
            .1
        };
        let second = jiff::SignedDuration::from_secs(1);
        assert_eq!(implementation(submitted + second), StageOutcome::default());
        let reviewed = implementation(submitted - second);
        assert_eq!((reviewed.observed, reviewed.blocking_findings), (true, 2));
    }

    #[test]
    fn superseded_plans_are_counted() {
        let mut s = store();
        let plan = |s: &mut MemoryStore, slug: &str, supersedes: Option<&str>| {
            rdm_ext_plans::ops::create_plan(
                &mut rdm_extkit::test_support::StoreItems::new(s, crate::kinds()),
                CreatePlan {
                    project: "p",
                    slug,
                    title: slug,
                    implements: ReviewTarget::from(task("chore")),
                    supersedes: supersedes.map(|slug| {
                        ReviewTarget::from(ItemRef::Plan {
                            slug: slug.to_owned(),
                        })
                    }),
                    body: Some("plan"),
                },
            )
            .unwrap();
        };
        plan(&mut s, "v1", None);
        plan(&mut s, "v2", Some("v1"));
        plan(&mut s, "v3", Some("v2"));

        assert_eq!(outcome_of(&s, &task("chore")).superseded_plans, 2);
    }

    #[test]
    fn a_task_run_escalation_counts_for_its_task_only() {
        let mut s = store();
        let at = Timestamp::default();
        let run = rdm_ext_runs::ops::create_run(
            &mut rdm_extkit::test_support::StoreItems::new(&mut s, crate::kinds()),
            CreateRun {
                project: "p",
                driver: RunDriver::Autopilot,
                target: RunTarget::Task("chore".to_owned()),
                session_uuid: None,
                args: None,
                now: at,
            },
        )
        .unwrap()
        .frontmatter
        .id;
        for outcome in ["rework", "escalated"] {
            rdm_ext_runs::ops::start_unit(
                &mut rdm_extkit::test_support::StoreItems::new(&mut s, crate::kinds()),
                "p",
                &run,
                "chore",
                at,
            )
            .unwrap();
            rdm_ext_runs::ops::end_unit(&mut s, "p", &run, outcome, at).unwrap();
        }
        let runs: Vec<Run> = rdm_ext_runs::ops::list_runs(&s, "p")
            .unwrap()
            .into_iter()
            .map(|(_, d)| d.frontmatter)
            .collect();

        let of = |slug: &str| {
            let item = task(slug);
            let mut out = Outcome::default();
            run_outcome(&units_of(&item, &runs).collect::<Vec<_>>(), &mut out);
            out
        };
        let out = of("chore");
        assert_eq!(out.escalations, 1);
        assert_eq!(out.dispatch_attempts, Some(2));

        let other = of("other");
        assert_eq!(other.escalations, 0);
        assert_eq!(other.dispatch_attempts, None);
    }

    fn snap(status: Option<&str>) -> Snapshot {
        Snapshot {
            sha: String::new(),
            committed_at: Timestamp::default(),
            status: status.map(str::to_owned),
            difficulty: None,
            body: None,
            title: None,
        }
    }

    #[test]
    fn bounces_and_parks_are_counted_from_dispatch_on() {
        let s: Vec<_> = [
            Some("not-started"),
            Some("in-progress"),
            Some("needs-review"),
            None,
            Some("in-progress"),
            Some("in-progress"),
            Some("blocked"),
            Some("blocked"),
            Some("in-progress"),
            Some("needs-review"),
            Some("in-progress"),
            Some("done"),
        ]
        .into_iter()
        .map(snap)
        .collect();
        let got = status_transitions(&s, 1);
        assert_eq!((got.review_bounces, got.parks.len()), (2, 1));
    }

    #[test]
    fn a_park_at_the_dispatch_revision_counts() {
        let s: Vec<_> = [Some("not-started"), Some("blocked"), Some("done")]
            .into_iter()
            .map(snap)
            .collect();
        let got = status_transitions(&s, 1);
        assert_eq!((got.review_bounces, got.parks.len()), (0, 1));
    }
}
