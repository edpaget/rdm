//! Review operations: enumerate items awaiting review.

use serde::Serialize;

use crate::error::Result;
use rdm_core::model::{PhaseStatus, TaskStatus};
use rdm_core::store::Store;
use rdm_extkit::items::{Calls, PlanItems};

/// The kind of plan item awaiting review.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PendingReviewKind {
    /// A roadmap phase.
    Phase,
    /// A standalone task.
    Task,
}

/// A single plan item in the `needs-review` state.
///
/// `identifier` is the canonical reference used by other rdm commands:
/// `roadmap/stem` for a phase, or the task slug for a task. `review_sha` is the
/// source-repo HEAD SHA stamped when the item entered `needs-review`, or `None`
/// for legacy / pre-stamp items (which callers should treat as "always in
/// scope").
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PendingReviewItem {
    /// Whether this item is a phase or a task.
    pub kind: PendingReviewKind,
    /// Canonical reference: `roadmap/stem` for phases, slug for tasks.
    pub identifier: String,
    /// Project the item belongs to.
    pub project: String,
    /// Human-readable title.
    pub title: String,
    /// Source-repo HEAD SHA stamped at the `needs-review` transition, if any.
    pub review_sha: Option<String>,
    /// Branch name of the checkout that produced the review, stamped at the
    /// `needs-review` transition, or `None` for legacy / pre-stamp items.
    /// Callers scope by identity (matching this against the firing checkout's
    /// current branch); legacy items fall back to `review_sha` reachability.
    pub review_branch: Option<String>,
}

impl PendingReviewKind {
    /// The kind's lowercase name: `phase` or `task`.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            PendingReviewKind::Phase => "phase",
            PendingReviewKind::Task => "task",
        }
    }
}

/// The pending items whose review stamp is in scope of the invoking
/// checkout: an item stamped with a branch is in scope on that branch;
/// one with no branch (or seen from a detached checkout) is in scope when
/// its `review_sha` is an ancestor of the checkout's `HEAD`
/// (`sha_reachable`, which decides how to fail) or it has none.
#[must_use]
pub fn filter_in_scope(
    items: Vec<PendingReviewItem>,
    current_branch: Option<&str>,
    sha_reachable: &dyn Fn(&str) -> bool,
) -> Vec<PendingReviewItem> {
    let reachable = |item: &PendingReviewItem| item.review_sha.as_deref().is_none_or(sha_reachable);
    items
        .into_iter()
        .filter(|item| match (&item.review_branch, current_branch) {
            (Some(branch), Some(cur)) => cur == branch.as_str(),
            (Some(_), None) | (None, _) => reachable(item),
        })
        .collect()
}

/// One pending item as `review pending --format json` prints it.
#[must_use]
pub fn pending_item_json(item: &PendingReviewItem) -> serde_json::Value {
    serde_json::json!({
        "kind": item.kind.as_str(),
        "identifier": item.identifier,
        "project": item.project,
        "title": item.title,
        "branch": item.review_branch,
        "review_sha": item.review_sha,
    })
}

/// An in-scope item `review restamp` restamps, with the branch it is
/// stamped with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Restamp {
    /// The item's kind.
    pub kind: PendingReviewKind,
    /// Its identifier (`roadmap/stem` or the task slug).
    pub identifier: String,
    /// The branch to stamp: the checkout's, else the item's own.
    pub branch: Option<String>,
}

/// Which in-scope items `review restamp` restamps to `head` on `branch`:
/// every one not already stamped with exactly that. Nothing without a
/// `head`.
#[must_use]
pub fn restamps(
    in_scope: Vec<PendingReviewItem>,
    head: Option<&str>,
    branch: Option<&str>,
) -> Vec<Restamp> {
    let Some(head) = head else {
        return Vec::new();
    };
    in_scope
        .into_iter()
        .filter_map(|item| {
            let target_branch = branch
                .map(str::to_string)
                .or_else(|| item.review_branch.clone());
            if item.review_sha.as_deref() == Some(head) && item.review_branch == target_branch {
                return None;
            }
            // A phase identifier without its roadmap cannot be restamped.
            if item.kind == PendingReviewKind::Phase && !item.identifier.contains('/') {
                return None;
            }
            Some(Restamp {
                kind: item.kind,
                identifier: item.identifier,
                branch: target_branch,
            })
        })
        .collect()
}

/// Restamps one item: status `needs-review` again, stamped `head` on its
/// branch.
///
/// # Errors
///
/// As [`rdm_core::ops::phase::update_phase`] for a phase; for a task,
/// the host's `task.stamp-review` error.
pub fn restamp<S: Store + Calls>(
    store: &mut S,
    project: &str,
    item: &Restamp,
    head: &str,
) -> Result<()> {
    use rdm_core::ops::{BodyUpdate, TagsUpdate, TitleUpdate};
    match item.kind {
        PendingReviewKind::Phase => {
            let Some((roadmap, stem)) = item.identifier.split_once('/') else {
                return Ok(());
            };
            rdm_core::ops::phase::update_phase(
                store,
                project,
                roadmap,
                stem,
                Some(PhaseStatus::NeedsReview),
                TagsUpdate::Keep,
                BodyUpdate::Keep,
                None,
                Some(head.to_string()),
                item.branch.clone(),
                None,
                TitleUpdate::Keep,
            )?;
        }
        PendingReviewKind::Task => {
            PlanItems::new(&mut *store).stamp_review(
                project,
                &item.identifier,
                head,
                item.branch.as_deref(),
            )?;
        }
    }
    Ok(())
}

/// The restamped items as `review restamp --format json` prints them.
#[must_use]
pub fn restamps_json(
    project: &str,
    head: Option<&str>,
    restamped: &[Restamp],
) -> serde_json::Value {
    serde_json::Value::Array(
        restamped
            .iter()
            .map(|item| {
                serde_json::json!({
                    "kind": item.kind.as_str(),
                    "identifier": item.identifier,
                    "project": project,
                    "sha": head,
                    "branch": item.branch,
                })
            })
            .collect(),
    )
}

/// Lists every phase and task in `project` whose status is `needs-review`.
/// Tasks are read through the host's `task.records`, whoever serves them.
///
/// Phases are reported with identifier `roadmap/stem`; tasks with their slug.
/// Each item carries its stamped `review_branch` and `review_sha` (if any) so
/// callers can scope the list to the checkout that produced it — by branch
/// identity, falling back to SHA reachability for legacy items. Git is
/// intentionally not consulted here — that filtering belongs to the caller
/// (the CLI).
///
/// # Errors
///
/// Returns [`CoreError::ProjectNotFound`](rdm_core::error::Error::ProjectNotFound) if
/// the project doesn't exist, [`CoreError::Io`](rdm_core::error::Error::Io) if a
/// directory cannot be read, or
/// [`CoreError::FrontmatterMissing`](rdm_core::error::Error::FrontmatterMissing) /
/// [`CoreError::FrontmatterParse`](rdm_core::error::Error::FrontmatterParse) if any
/// item file has invalid frontmatter, or [`Error::Host`](crate::Error::Host)
/// carrying `task.records`' own error — `host.unknown-operation` in a host
/// without the tasks extension, so the queue never passes for empty of tasks.
pub fn pending_review_items<S: Store + Calls>(
    store: &mut S,
    project: &str,
) -> Result<Vec<PendingReviewItem>> {
    let mut items = Vec::new();

    let roadmaps = rdm_core::ops::roadmap::list_roadmaps(&*store, project, None, None)?;
    for roadmap_doc in roadmaps {
        let roadmap = &roadmap_doc.frontmatter.roadmap;
        let phases = rdm_core::ops::phase::list_phases(&*store, project, roadmap)?;
        for (stem, doc) in phases {
            if doc.frontmatter.status == PhaseStatus::NeedsReview {
                items.push(PendingReviewItem {
                    kind: PendingReviewKind::Phase,
                    identifier: format!("{roadmap}/{stem}"),
                    project: project.to_string(),
                    title: doc.frontmatter.title,
                    review_sha: doc.frontmatter.review_sha,
                    review_branch: doc.frontmatter.review_branch,
                });
            }
        }
    }

    for task in PlanItems::new(&mut *store).tasks(project)? {
        if task.status == TaskStatus::NeedsReview {
            items.push(PendingReviewItem {
                kind: PendingReviewKind::Task,
                identifier: task.slug,
                project: project.to_string(),
                title: task.title,
                review_sha: task.review_sha,
                review_branch: task.review_branch,
            });
        }
    }

    Ok(items)
}

/// A phase parked as `blocked` — an escalation awaiting a human decision.
///
/// `identifier` is the canonical `roadmap/stem` reference used by other rdm
/// commands. `reason` is the escalation note recorded when the phase was
/// blocked, or `None` if it was blocked without one (e.g. a legacy item or a
/// status set directly).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BlockedPhaseItem {
    /// Canonical reference: `roadmap/stem`.
    pub identifier: String,
    /// Project the phase belongs to.
    pub project: String,
    /// Human-readable title.
    pub title: String,
    /// The recorded escalation reason, if any.
    pub reason: Option<String>,
}

/// Lists every phase in `project` whose status is `blocked`, with its recorded
/// escalation reason.
///
/// This is the batch escalation queue: a single command surfaces every parked
/// decision/blocker so a human can answer them together rather than being
/// interrupted mid-run. Tasks are excluded — only phases (the unit of dispatch)
/// carry a `blocked` status.
///
/// # Errors
///
/// Returns [`CoreError::ProjectNotFound`](rdm_core::error::Error::ProjectNotFound) if
/// the project doesn't exist, [`CoreError::Io`](rdm_core::error::Error::Io) if a
/// directory cannot be read, or
/// [`CoreError::FrontmatterMissing`](rdm_core::error::Error::FrontmatterMissing) /
/// [`CoreError::FrontmatterParse`](rdm_core::error::Error::FrontmatterParse) if any
/// phase file has invalid frontmatter.
pub fn blocked_phases(store: &impl Store, project: &str) -> Result<Vec<BlockedPhaseItem>> {
    let mut items = Vec::new();

    let roadmaps = rdm_core::ops::roadmap::list_roadmaps(store, project, None, None)?;
    for roadmap_doc in roadmaps {
        let roadmap = &roadmap_doc.frontmatter.roadmap;
        let phases = rdm_core::ops::phase::list_phases(store, project, roadmap)?;
        for (stem, doc) in phases {
            if doc.frontmatter.status == PhaseStatus::Blocked {
                items.push(BlockedPhaseItem {
                    identifier: format!("{roadmap}/{stem}"),
                    project: project.to_string(),
                    title: doc.frontmatter.title,
                    reason: doc.frontmatter.blocked_reason,
                });
            }
        }
    }

    Ok(items)
}
