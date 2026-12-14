//! The **review-source pin**: the committed range a phase or task is
//! reviewed as, resolved from the registered checkout that serves it.
//!
//! [`resolve_review_source`] validates what the probe reports (the item,
//! the expected head and branch, an empty range); [`bind_source`] resolves
//! an explicit binding (`--source`, `--base`, …) over a source repository's
//! worktrees and returns the probe bound to it; [`resolve_target`] reads the
//! target a `review.source` call names. The base precedence — an explicit
//! `--base`, else the item's recorded `started_head` when it is an ancestor
//! of HEAD, else the merge-base with the default branch — is
//! [`RepoWorktreeProbe`]'s `review_source`.

use rdm_core::item_ref::ItemRef;
use rdm_core::model::ReviewTarget;
use rdm_core::ops::status_write::SourceBinding;
use rdm_core::source::WorktreeRepo;

use crate::error::{Error, Result};
use crate::items::{Calls, PlanItems};
use crate::probe::{DynWorktreeRepo, RepoWorktreeProbe, StatusGateProbe, WorktreeProbe};

/// Explicit inputs for a source-bound review. Resolution never creates a checkout.
#[derive(Debug, Clone, Default)]
pub struct ReviewSourceRequest {
    /// Optional registered checkout; tasks require an explicit base with this binding.
    pub path: Option<String>,
    /// Base revision. An explicit `base` always wins, with no ancestry check.
    /// Otherwise the item's recorded `started_head` is used if it is an
    /// ancestor of `head`. Otherwise the merge-base with the configured
    /// default branch is used, and that fallback is reported in
    /// [`ReviewSource::base_note`].
    pub base: Option<String>,
    /// Expected full HEAD; refusal on drift, unless
    /// [`report_moved_head`](Self::report_moved_head) is set.
    pub expected_head: Option<String>,
    /// Expected branch; refusal on drift.
    pub expected_branch: Option<String>,
    /// Configured source default branch.
    pub default_branch: String,
    /// Deliberate declaration that an empty committed diff is reviewable.
    pub no_code: bool,
    /// The item's recorded `started_head` (`rdm_core::model::Phase` /
    /// `rdm_core::model::Task`), when one has been recorded via an explicit
    /// `--start-commit`.
    ///
    /// When `base` is `None`, this is preferred over the merge-base with
    /// `default_branch`: a phase in a shared roadmap worktree is reviewed as
    /// its own diff, starting at the commit `--start-commit` recorded,
    /// rather than as every earlier phase's changes too. `base` still
    /// overrides both when the caller supplies it explicitly. A resolvable
    /// `started_head` that is no longer an ancestor of `head` (e.g. the
    /// branch was rebased) is not used as-is — the resolver falls back to
    /// the merge-base with `default_branch` and reports it via
    /// [`ReviewSource::base_note`].
    pub started_head: Option<String>,
    /// When `true`, an observed HEAD that differs from
    /// [`expected_head`](Self::expected_head) is reported on the result as
    /// [`ReviewSource::head_moved_from`] instead of refused.
    ///
    /// Only the read-only report command sets it, and only for a no-code
    /// run: no committed range is under review there, so a head that moved
    /// (a neighbouring phase committing in the shared roadmap worktree) is
    /// information, not a wrong range. Defaults to `false`, the strict
    /// behaviour every status write keeps.
    pub report_moved_head: bool,
}

/// Canonical committed source identity shared by every review stage.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewSource {
    /// Canonical reviewed item.
    pub item: String,
    /// Canonical common git directory identifying the source repository.
    pub repository: String,
    /// Canonical registered source checkout.
    pub path: String,
    /// Observed branch.
    pub branch: String,
    /// Full resolved base SHA.
    pub base: String,
    /// Full observed HEAD SHA.
    pub head: String,
    /// Committed changed paths relative to the repository root.
    pub changed_files: Vec<String>,
    /// Exact committed diff, with external diff drivers disabled.
    pub diff_text: String,
    /// Explicit empty-diff declaration.
    pub no_code: bool,
    /// Set only when `base` fell back to the merge-base with the default
    /// branch instead of a recorded `started_head` — either because no
    /// `started_head` was available, or because one was recorded but is no
    /// longer an ancestor of `head` (e.g. the branch was rebased onto an
    /// advanced default branch) — naming that fallback so a caller can
    /// surface it rather than silently reviewing a merge-base range. Never
    /// set when the caller supplied an explicit `--base`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_note: Option<String>,
    /// The pinned [`ReviewSourceRequest::expected_head`], set only when the
    /// observed [`head`](Self::head) differs from it and the request asked
    /// for a moved head to be reported rather than refused
    /// ([`ReviewSourceRequest::report_moved_head`]). Absent when the head
    /// did not move, so existing output is unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head_moved_from: Option<String>,
}

/// Resolves and validates a source identity through the read-only port.
///
/// A HEAD that differs from [`ReviewSourceRequest::expected_head`] is
/// refused, unless the request sets
/// [`ReviewSourceRequest::report_moved_head`]; then the pinned value is
/// reported as [`ReviewSource::head_moved_from`] and resolution continues.
/// The branch and empty-range checks run either way.
///
/// # Errors
///
/// Returns `rdm_core::error::Error::Git` (as [`Error::Core`]) for an
/// unavailable, mismatched, moved or unexpectedly empty source. The "moved" refusal applies only
/// when [`ReviewSourceRequest::report_moved_head`] is unset.
///
/// Returns [`Error::ReviewSourceDetached`], propagated from the probe, when the registered checkout is on no branch at all.
pub fn resolve_review_source(
    probe: &dyn WorktreeProbe,
    item: &ItemRef,
    request: &ReviewSourceRequest,
) -> Result<ReviewSource> {
    let fail = |message: &str| Error::git(format!("review source: {message}"));
    if !matches!(item, ItemRef::Phase { .. } | ItemRef::Task { .. }) {
        return Err(fail("requires a phase or task"));
    }
    if matches!(item, ItemRef::Task { .. }) && request.path.is_some() && request.base.is_none() {
        return Err(fail("explicit task checkout requires --base"));
    }
    let mut source = probe.review_source(item, request)?;
    if source.item != item.label() {
        return Err(fail("returned item differs from intended item"));
    }
    if let Some(expected) = request
        .expected_head
        .as_ref()
        .filter(|h| *h != &source.head)
    {
        if !request.report_moved_head {
            return Err(fail("HEAD moved; restart review at the new commit"));
        }
        source.head_moved_from = Some(expected.clone());
    }
    if request
        .expected_branch
        .as_ref()
        .is_some_and(|b| b != &source.branch)
    {
        return Err(fail("branch changed; restart review"));
    }
    if source.changed_files.is_empty() && !request.no_code {
        return Err(fail(
            "empty committed range; declare --no-code only for intentional no-code review",
        ));
    }
    Ok(source)
}

/// The explicit source binding resolved over `source_worktrees`: the probe
/// bound to it, and the identity it resolved. `started_head` is the item's
/// recorded `started_head`, which defaults the base when `binding` names
/// none; `report_moved_head` reports a moved head instead of refusing it
/// (only `review source --no-code` sets it).
///
/// # Errors
///
/// [`Error::Refused`] with `source_worktrees`' reason when there is no
/// source repository to bind; an error from [`resolve_review_source`].
pub fn bind_source<'a>(
    source_worktrees: &std::result::Result<&'a dyn WorktreeRepo, String>,
    item: &ItemRef,
    binding: &SourceBinding,
    default_branch: &str,
    started_head: Option<String>,
    report_moved_head: bool,
) -> Result<(StatusGateProbe<'a>, ReviewSource)> {
    let repo = source_worktrees
        .as_ref()
        .map_err(|reason| Error::Refused(reason.clone()))?;
    let request = ReviewSourceRequest {
        path: binding.path.clone(),
        base: binding.base.clone(),
        expected_head: binding.expected_head.clone(),
        expected_branch: binding.expected_branch.clone(),
        default_branch: default_branch.to_string(),
        no_code: binding.no_code,
        started_head,
        report_moved_head,
    };
    let probe = RepoWorktreeProbe::new(DynWorktreeRepo(*repo));
    let identity = resolve_review_source(&probe, item, &request)?;
    Ok((probe.with_source(item.clone(), request), identity))
}

/// The item `review source --on <on>` names in `project`, with its
/// recorded `started_head`, both read through `items`: a phase identifier
/// that is the phase kind's `stem` alias (a number) is resolved to its
/// stem.
///
/// # Errors
///
/// `rdm_core::error::Error::InvalidReviewTargetRef` for an `on` that does
/// not parse; the phase lookup's own error when a numbered phase does not
/// resolve; [`Error::Refused`] ("review source requires an item") for a
/// target that is not an item; [`Error::Lookup`] when the item cannot be
/// read for its `started_head` (see [`PlanItems::started_head`]).
pub fn resolve_target<C: Calls>(
    items: &mut PlanItems<C>,
    project: &str,
    on: &str,
) -> Result<(ItemRef, Option<String>)> {
    let target: ReviewTarget = on
        .parse()
        .map_err(|_| rdm_core::error::Error::InvalidReviewTargetRef(on.to_string()))?;
    let item = match target {
        ReviewTarget::Item(ItemRef::Phase { roadmap, stem }) => {
            let stem = if crate::items::is_stem_alias(&stem) {
                match items.phase_stem(project, &roadmap, &stem) {
                    Ok(resolved) => resolved,
                    // A legacy `phase-<n>-<slug>` stem naming no phase
                    // passes through as written, as any other stem does.
                    Err(err)
                        if crate::items::is_absent(&err)
                            && !crate::items::is_phase_number(&stem) =>
                    {
                        stem
                    }
                    Err(err) => return Err(Error::Lookup(err)),
                }
            } else {
                stem
            };
            ItemRef::Phase { roadmap, stem }
        }
        ReviewTarget::Item(item) => item,
        ReviewTarget::Change { .. } => {
            return Err(Error::Refused("review source requires an item".to_string()));
        }
    };
    let started_head = items.started_head(project, &item).map_err(Error::Lookup)?;
    Ok((item, started_head))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rdm_core::worktree::WorktreeCheck;

    /// A probe whose `review_source` reports a fixed head and branch.
    struct FixedSource;

    impl WorktreeProbe for FixedSource {
        fn worktree_for(&self, _item: &ItemRef) -> Result<Option<WorktreeCheck>> {
            Ok(None)
        }

        fn review_source(
            &self,
            item: &ItemRef,
            request: &ReviewSourceRequest,
        ) -> Result<ReviewSource> {
            Ok(ReviewSource {
                item: item.label(),
                repository: "/src/.git".to_string(),
                path: "/wt/x".to_string(),
                branch: "task/x".to_string(),
                base: "base".to_string(),
                head: "new-head".to_string(),
                changed_files: Vec::new(),
                diff_text: String::new(),
                no_code: request.no_code,
                base_note: None,
                head_moved_from: None,
            })
        }
    }

    fn task_x() -> ItemRef {
        ItemRef::Task {
            slug: "x".to_string(),
        }
    }

    #[test]
    fn a_moved_head_is_refused_unless_the_request_asks_for_a_report() {
        let strict = ReviewSourceRequest {
            expected_head: Some("old-head".to_string()),
            no_code: true,
            ..Default::default()
        };
        let err = resolve_review_source(&FixedSource, &task_x(), &strict).unwrap_err();
        assert!(err.to_string().contains("HEAD moved"), "{err}");

        let reporting = ReviewSourceRequest {
            report_moved_head: true,
            ..strict
        };
        let source = resolve_review_source(&FixedSource, &task_x(), &reporting).unwrap();
        assert_eq!(source.head, "new-head");
        assert_eq!(source.head_moved_from.as_deref(), Some("old-head"));
        let json = serde_json::to_value(&source).unwrap();
        assert_eq!(json["headMovedFrom"], "old-head");
    }

    #[test]
    fn an_unmoved_head_reports_nothing_and_serializes_no_key() {
        let request = ReviewSourceRequest {
            expected_head: Some("new-head".to_string()),
            no_code: true,
            report_moved_head: true,
            ..Default::default()
        };
        let source = resolve_review_source(&FixedSource, &task_x(), &request).unwrap();
        assert_eq!(source.head_moved_from, None);
        let json = serde_json::to_value(&source).unwrap();
        assert!(json.get("headMovedFrom").is_none(), "{json}");
    }

    #[test]
    fn reporting_a_moved_head_does_not_relax_the_branch_or_empty_range_checks() {
        let wrong_branch = ReviewSourceRequest {
            expected_head: Some("old-head".to_string()),
            expected_branch: Some("task/other".to_string()),
            no_code: true,
            report_moved_head: true,
            ..Default::default()
        };
        let err = resolve_review_source(&FixedSource, &task_x(), &wrong_branch).unwrap_err();
        assert!(err.to_string().contains("branch changed"), "{err}");

        let empty_range = ReviewSourceRequest {
            expected_head: Some("old-head".to_string()),
            report_moved_head: true,
            ..Default::default()
        };
        let err = resolve_review_source(&FixedSource, &task_x(), &empty_range).unwrap_err();
        assert!(err.to_string().contains("empty committed range"), "{err}");
    }
}
