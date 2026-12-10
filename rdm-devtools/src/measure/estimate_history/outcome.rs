//! Pure derivation of an item's outcome from its history, its
//! implementation plans, the project's reviews and its run records.

use chrono::{DateTime, Utc};
use rdm_core::document::Document;
use rdm_core::link::ItemRef;
use rdm_core::model::{Plan, PlanStatus, Review, ReviewTarget, Run, Verdict};
use rdm_core::ops::history::HistoryEntry;

use super::corpus::Outcome;

/// One revision of an item, reduced to what the miner reads. Fields are
/// `None` for a revision that did not parse or removed the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    /// The revision id.
    pub sha: String,
    /// When it was committed.
    pub committed_at: DateTime<Utc>,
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
    let plan_refs: Vec<ReviewTarget> = plans
        .iter()
        .map(|(slug, _)| ReviewTarget::Plan { slug: slug.clone() })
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
        let is_plan_review = plan_refs.contains(&r.target);
        let is_code_review = matches!(r.target, ReviewTarget::Change { .. })
            && r.implements.as_ref().is_some_and(|p| plan_refs.contains(p));
        let is_doc_review = plans.is_empty() && r.target == *item;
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

    fn snap(status: Option<&str>) -> Snapshot {
        Snapshot {
            sha: String::new(),
            committed_at: DateTime::<Utc>::UNIX_EPOCH,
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
