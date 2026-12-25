//! Pure derivation of an item's outcome from its history, its
//! implementation plans, the project's reviews and its run records.

use rdm_core::document::Document;
use rdm_core::item_ref::ItemRef;
use rdm_core::model::ReviewTarget;
use rdm_core::ops::history::HistoryEntry;
use rdm_ext_plans::model::{Plan, PlanStatus};
use rdm_ext_reviews::model::{Review, Verdict};
use rdm_ext_runs::model::Run;
use rdm_kernel::Timestamp;

use super::corpus::Outcome;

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

/// `(review bounces, parks)` over the parsed snapshots from index `from` on:
/// `needs-review` → `in-progress` transitions, and entries into `blocked`.
/// Unparseable revisions are skipped, so a transition across one still
/// counts.
#[must_use]
pub fn status_transitions(snapshots: &[Snapshot], from: usize) -> (u32, u32) {
    let mut prev: Option<&str> = snapshots[..from.min(snapshots.len())]
        .iter()
        .rev()
        .find_map(|s| s.status.as_deref());
    let (mut bounces, mut parks) = (0, 0);
    for s in snapshots.iter().skip(from) {
        let Some(status) = s.status.as_deref() else {
            continue;
        };
        if prev == Some(status) {
            continue;
        }
        if prev == Some("needs-review") && status == "in-progress" {
            bounces += 1;
        }
        if status == "blocked" {
            parks += 1;
        }
        prev = Some(status);
    }
    (bounces, parks)
}

/// Fills the review- and plan-derived outcome fields.
///
/// Plan rounds are submitted reviews of any plan implementing `item`; code
/// rounds are submitted change reviews whose `implements` is one of those
/// plans, or — for an item with no plan at all — submitted document reviews
/// of the item itself. "Submitted" means the review carries a verdict
/// (submitted, addressed or dismissed). Blocking findings are the comments
/// on the counted `request-changes` reviews.
pub fn review_outcome(
    item: &ItemRef,
    plans: &[(String, Document<Plan>)],
    reviews: &[(String, Document<Review>)],
    out: &mut Outcome,
) {
    let plan_refs: Vec<ItemRef> = plans
        .iter()
        .map(|(slug, _)| ItemRef::Plan { slug: slug.clone() })
        .collect();
    out.superseded_plans = count(
        plans
            .iter()
            .filter(|(_, p)| p.frontmatter.status == PlanStatus::Superseded),
    );
    for (_, doc) in reviews {
        let r = &doc.frontmatter;
        let Some(verdict) = r.verdict else {
            continue;
        };
        let changes = verdict == Verdict::RequestChanges;
        let is_plan_review = r.target.item().is_some_and(|t| plan_refs.contains(t));
        let is_code_review = matches!(r.target, ReviewTarget::Change { .. })
            && r.implements.as_ref().is_some_and(|p| plan_refs.contains(p));
        let is_doc_review = plans.is_empty() && r.target.item() == Some(item);
        if is_plan_review {
            out.plan_review_rounds += 1;
            out.plan_changes_requested += u32::from(changes);
        } else if is_code_review || is_doc_review {
            out.code_review_rounds += 1;
            out.code_changes_requested += u32::from(changes);
        } else {
            continue;
        }
        if changes {
            out.blocking_findings += count(r.comments.iter());
        }
    }
}

/// Fills the run-derived fields: units for the item (a roadmap run's unit
/// named by the phase stem, or any unit of a run targeting the task) with
/// outcome `escalated`, and the highest attempt.
pub fn run_outcome(item: &ItemRef, runs: &[Run], out: &mut Outcome) {
    let mut attempts: Option<u32> = None;
    for run in runs {
        let units = run.units.iter().filter(|u| match item {
            ItemRef::Phase { roadmap, stem } => {
                run.target.roadmap() == Some(roadmap.as_str()) && u.unit == *stem
            }
            ItemRef::Task { slug } => run.target.task() == Some(slug.as_str()),
            _ => false,
        });
        for u in units {
            if u.outcome.as_deref() == Some("escalated") {
                out.escalations += 1;
            }
            attempts = Some(attempts.map_or(u.attempt, |a| a.max(u.attempt)));
        }
    }
    out.dispatch_attempts = attempts;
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
        review_outcome(item, plans.implementing(item).unwrap(), &reviews, &mut out);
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

        let mut out = Outcome::default();
        run_outcome(&task("chore"), &runs, &mut out);
        assert_eq!(out.escalations, 1);
        assert_eq!(out.dispatch_attempts, Some(2));

        let mut other = Outcome::default();
        run_outcome(&task("other"), &runs, &mut other);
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
        assert_eq!(status_transitions(&s, 1), (2, 1));
    }

    #[test]
    fn a_park_at_the_dispatch_revision_counts() {
        let s: Vec<_> = [Some("not-started"), Some("blocked"), Some("done")]
            .into_iter()
            .map(snap)
            .collect();
        assert_eq!(status_transitions(&s, 1), (0, 1));
    }
}
