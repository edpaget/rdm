//! RFC 9457 Problem Details for HTTP APIs.
//!
//! Provides a [`ProblemDetail`] type that serializes to the standard
//! `application/problem+json` format.

use serde::Serialize;

use rdm_core::error::Error;

/// An RFC 9457 Problem Details object.
#[derive(Debug, Clone, Serialize)]
pub struct ProblemDetail {
    /// A URI reference identifying the problem type.
    #[serde(rename = "type")]
    pub problem_type: String,
    /// A short human-readable summary of the problem.
    pub title: String,
    /// The HTTP status code.
    pub status: u16,
    /// A human-readable explanation specific to this occurrence.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// A URI reference identifying the specific occurrence.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub instance: Option<String>,
}

impl From<&Error> for ProblemDetail {
    fn from(err: &Error) -> Self {
        match err {
            Error::ProjectNotFound(name) => ProblemDetail {
                problem_type: "about:blank".to_string(),
                title: "Not Found".to_string(),
                status: 404,
                detail: Some(format!("project not found: {name}")),
                instance: None,
            },
            Error::RoadmapNotFound(name) => ProblemDetail {
                problem_type: "about:blank".to_string(),
                title: "Not Found".to_string(),
                status: 404,
                detail: Some(format!("roadmap not found: {name}")),
                instance: None,
            },
            Error::PhaseNotFound(name) => ProblemDetail {
                problem_type: "about:blank".to_string(),
                title: "Not Found".to_string(),
                status: 404,
                detail: Some(format!("phase not found: {name}")),
                instance: None,
            },
            Error::TaskNotFound(name) => ProblemDetail {
                problem_type: "about:blank".to_string(),
                title: "Not Found".to_string(),
                status: 404,
                detail: Some(format!("task not found: {name}")),
                instance: None,
            },
            Error::ExtensionNotTrusted { .. } => ProblemDetail {
                problem_type: "about:blank".to_string(),
                title: "Not Found".to_string(),
                status: 404,
                detail: Some(err.to_string()),
                instance: None,
            },
            Error::ReviewNotFound(id) => ProblemDetail {
                problem_type: "about:blank".to_string(),
                title: "Not Found".to_string(),
                status: 404,
                detail: Some(format!("review not found: {id}")),
                instance: None,
            },
            // Runs, like plans, are CLI-only for now — rdm-server exposes no
            // run routes — so these can only surface via a shared code path.
            // A missing run is 404; a write against a run whose state forbids
            // it is 409 (the `ReviewClosed` shape); a request the run can
            // never accept as given is 422.
            Error::RunNotFound(_) => ProblemDetail {
                problem_type: "about:blank".to_string(),
                title: "Not Found".to_string(),
                status: 404,
                detail: Some(err.to_string()),
                instance: None,
            },
            Error::RunNotOpen { .. } | Error::RunUnitAlreadyOpen { .. } | Error::RunNoOpenUnit(_) => {
                ProblemDetail {
                    problem_type: "about:blank".to_string(),
                    title: "Conflict".to_string(),
                    status: 409,
                    detail: Some(err.to_string()),
                    instance: None,
                }
            }
            Error::RunUnitMismatch { .. }
            | Error::RunOutcomeEmpty
            | Error::RunRoundModelEmpty
            | Error::RunStopReasonEmpty => ProblemDetail {
                problem_type: "about:blank".to_string(),
                title: "Unprocessable Content".to_string(),
                status: 422,
                detail: Some(err.to_string()),
                instance: None,
            },
            // Plans are a CLI-only document kind for now — rdm-server exposes
            // no plan routes, so these can only surface via a shared code
            // path. Map them to the same shapes their task/roadmap siblings
            // use: not-found for a missing document, 409 for a slug clash,
            // 400 for a rejected reference.
            Error::PlanNotFound(slug) => ProblemDetail {
                problem_type: "about:blank".to_string(),
                title: "Not Found".to_string(),
                status: 404,
                detail: Some(format!("plan not found: {slug}")),
                instance: None,
            },
            Error::PlanImplementsMissing(_)
            | Error::PlanSupersedesMissing(_)
            | Error::ReviewImplementsMissing(_) => ProblemDetail {
                problem_type: "about:blank".to_string(),
                title: "Not Found".to_string(),
                status: 404,
                detail: Some(err.to_string()),
                instance: None,
            },
            Error::PlanExists(_) => ProblemDetail {
                problem_type: "about:blank".to_string(),
                title: "Conflict".to_string(),
                status: 409,
                detail: Some(err.to_string()),
                instance: None,
            },
            // The `reviewed` transition gate refused: the request named a
            // legal transition, but a precondition of it does not hold yet.
            // 409 Conflict rather than 400 — nothing about the request is
            // malformed; the plan repo's state is what forbids it, and the
            // detail names the record that would fix it.
            Error::GateNoApprovedPlan(_)
            | Error::GateNoApprovedChangeReview { .. }
            | Error::GateStaleChangeReview { .. }
            // An approving follow-up review whose chain is broken: the
            // detail names the link to fix.
            | Error::GateFollowUpChain { .. }
            | Error::GateWorktreeDirty { .. }
            | Error::GateWorktreeUnobservable { .. }
            // A write a `pre-write` rule refused: also well-formed, and
            // refused by a rule over the plan repo's state.
            | Error::WriteRefused { .. }
            // Conflict-shaped for the same reason: the request is
            // well-formed, but the repository/probe state contradicts it.
            | Error::ReviewSourceItemMismatch { .. }
            | Error::ReviewSourceBranchChanged { .. }
            | Error::ReviewSourceDetached { .. } => ProblemDetail {
                problem_type: "about:blank".to_string(),
                title: "Conflict".to_string(),
                status: 409,
                detail: Some(err.to_string()),
                instance: None,
            },
            Error::GateOverrideEmptyReason
            | Error::GateOverrideGateDisabled
            | Error::PlanImplementsInvalidKind(_)
            | Error::PlanSupersedesInvalidKind(_)
            | Error::PlanSupersedesSelf(_)
            | Error::ReviewImplementsInvalidKind(_)
            | Error::ReviewImplementsNotApplicable(_)
            | Error::ReviewImplementsNoApprovedPlan(_)
            | Error::ReviewImplementsAmbiguous { .. }
            | Error::ReviewImplementsNoWorktree
            | Error::ReviewImplementsUnreadableWorktree(_)
            | Error::ReviewImplementsWholeRoadmap(_)
            | Error::ReviewBaseNotApplicable
            // Follow-up usage errors, the same class as the `implements`
            // rules above. No route creates a follow-up yet, so these can
            // only surface via a shared code path.
            | Error::ReviewFollowsNotApplicable(_)
            | Error::ReviewFollowsNotAChange { .. }
            | Error::ReviewFollowsImplementsMismatch { .. }
            | Error::ChangeFollowUpNotAncestor { .. }
            | Error::ChangeFollowUpEmptyRange { .. }
            | Error::ChangeTargetHasNoDocument(_)
            | Error::ChangePathNotInRevision { .. }
            | Error::ChangePathNotLinkable { .. }
            | Error::ChangePathNotAFile { .. }
            | Error::InvalidChangeRevisionInput(_)
            | Error::ChangeRevisionNotFound(_)
            | Error::ChangeBaseNotFound(_)
            | Error::ChangeNoMergeBase { .. }
            | Error::ChangeHeadNotInSource { .. }
            // No source repository was supplied to derive a change anchor
            // against — the same source-unavailable class as the head
            // missing from the checkout.
            | Error::ChangeAnchorNeedsSource
            | Error::ChangeEmptyReviewedRange { .. }
            | Error::ChangeQuoteNeedsPath
            | Error::ChangePathNeedsQuote
            // Comment-field usage errors, the same class as the
            // quote/path pairing rules above.
            | Error::CommentAnchorStateWithAnchor
            | Error::CommentPathNotApplicable(_)
            // A comment's `document` on a review that cannot carry one,
            // combined with an anchor, or naming a change.
            | Error::CommentDocumentNotApplicable(_)
            | Error::CommentDocumentWithAnchor
            | Error::CommentDocumentIsChange(_)
            // Line-anchor usage errors: `line` on a change review, `line`
            // alongside a quote, or a caller-built line-range anchor.
            | Error::LineAnchorNotApplicable(_)
            | Error::LineAnchorWithQuote
            | Error::LineAnchorMustBeDerived
            | Error::QuoteOutsideChangedHunks { .. } => ProblemDetail {
                problem_type: "about:blank".to_string(),
                title: "Bad Request".to_string(),
                status: 400,
                detail: Some(err.to_string()),
                instance: None,
            },
            // A reverse lookup from a code location named a revision or a
            // path the source repository does not have: not found. A
            // directory or submodule exists but is not a lookup target the
            // request could ever name as given: 422.
            Error::SourceRevisionNotFound { .. } | Error::SourcePathNotFound { .. } => {
                ProblemDetail {
                    problem_type: "about:blank".to_string(),
                    title: "Not Found".to_string(),
                    status: 404,
                    detail: Some(err.to_string()),
                    instance: None,
                }
            }
            // A well-formed line range the document at the review's
            // `created_commit` cannot satisfy: the request is valid, the
            // document is too short for it.
            Error::SourcePathNotAFile { .. } | Error::LineRangeOutOfRange { .. } => ProblemDetail {
                problem_type: "about:blank".to_string(),
                title: "Unprocessable Content".to_string(),
                status: 422,
                detail: Some(err.to_string()),
                instance: None,
            },
            Error::ReviewTargetMissing(msg) => ProblemDetail {
                problem_type: "about:blank".to_string(),
                title: "Not Found".to_string(),
                status: 404,
                detail: Some(format!("review target not found: {msg}")),
                instance: None,
            },
            Error::CommentNotFound {
                review_id,
                comment_id,
            } => ProblemDetail {
                problem_type: "about:blank".to_string(),
                title: "Not Found".to_string(),
                status: 404,
                detail: Some(format!(
                    "comment {comment_id} not found in review '{review_id}'"
                )),
                instance: None,
            },
            Error::ReviewNotDraft(id) => ProblemDetail {
                problem_type: "about:blank".to_string(),
                title: "Conflict".to_string(),
                status: 409,
                detail: Some(format!("review '{id}' is not a draft")),
                instance: None,
            },
            Error::ReviewNotSubmitted(id) => ProblemDetail {
                problem_type: "about:blank".to_string(),
                title: "Conflict".to_string(),
                status: 409,
                detail: Some(format!("review '{id}' has not been submitted")),
                instance: None,
            },
            Error::ReviewClosed { .. } => ProblemDetail {
                problem_type: "about:blank".to_string(),
                title: "Conflict".to_string(),
                status: 409,
                detail: Some(err.to_string()),
                instance: None,
            },
            Error::ReviewInvalidTransition {
                review_id,
                from,
                to,
            } => ProblemDetail {
                problem_type: "about:blank".to_string(),
                title: "Conflict".to_string(),
                status: 409,
                detail: Some(format!(
                    "review '{review_id}' cannot move from {from} to {to}"
                )),
                instance: None,
            },
            Error::ReviewOpenComments {
                review_id,
                open_count,
            } => ProblemDetail {
                problem_type: "about:blank".to_string(),
                title: "Conflict".to_string(),
                status: 409,
                detail: Some(format!(
                    "review '{review_id}' has {open_count} open comment(s)"
                )),
                instance: None,
            },
            Error::CommentDocOutOfScope(msg) => ProblemDetail {
                problem_type: "about:blank".to_string(),
                title: "Bad Request".to_string(),
                status: 400,
                detail: Some(format!("comment doc out of scope: {msg}")),
                instance: None,
            },
            Error::CommentDocNotApplicable => ProblemDetail {
                problem_type: "about:blank".to_string(),
                title: "Bad Request".to_string(),
                status: 400,
                detail: Some(
                    "'doc' can only be set on a roadmap review, to scope a comment to one of the roadmap's phases"
                        .to_string(),
                ),
                instance: None,
            },
            Error::ReviewMissingVerdict(id) => ProblemDetail {
                problem_type: "about:blank".to_string(),
                title: "Bad Request".to_string(),
                status: 400,
                detail: Some(format!(
                    "review '{id}' cannot be submitted without a verdict"
                )),
                instance: None,
            },
            Error::ReviewEmpty(id) => ProblemDetail {
                problem_type: "about:blank".to_string(),
                title: "Bad Request".to_string(),
                status: 400,
                detail: Some(format!("review '{id}' has no comments and no summary")),
                instance: None,
            },
            // Review target/doc reference and quote-anchor derivation errors
            // are caller mistakes; the core Display text is already
            // actionable (it names the searched commit and remediation).
            Error::InvalidReviewTargetRef(_)
            | Error::UnregisteredKind(_)
            | Error::InvalidBacklinkTarget { .. }
            | Error::InvalidCommentDocRef(_)
            | Error::QuoteNotFound { .. }
            | Error::QuoteAmbiguous { .. }
            | Error::QuoteOccurrenceOutOfRange { .. }
            | Error::ReservedRoadmapSlug(_) => ProblemDetail {
                problem_type: "about:blank".to_string(),
                title: "Bad Request".to_string(),
                status: 400,
                detail: Some(err.to_string()),
                instance: None,
            },
            Error::DuplicateSlug(slug) => ProblemDetail {
                problem_type: "about:blank".to_string(),
                title: "Conflict".to_string(),
                status: 409,
                detail: Some(format!("'{slug}' already exists")),
                instance: None,
            },
            // All three are lost-update refusals — two on the write side (a
            // write derived from content that has since changed, and a commit
            // of a path another session overwrote) and one on the delete side
            // (a commit of a deletion another session has since undone by
            // recreating the path). 409 is the answer in each case and
            // re-read-then-retry is the remedy. The `Display` text already
            // names the item and states that nothing was written or
            // committed, so it is carried through verbatim rather than
            // re-worded here.
            Error::PhaseEstimateConflict(_)
            | Error::StaleWrite { .. }
            | Error::ChangesetPathOverwritten { .. }
            | Error::ChangesetDeletePathRecreated { .. } => ProblemDetail {
                problem_type: "about:blank".to_string(),
                title: "Conflict".to_string(),
                status: 409,
                detail: Some(err.to_string()),
                instance: None,
            },
            // A `--start-commit`/`started_head` write-once conflict: the
            // request is well-formed, but the field is already recorded.
            // 409, same shape as the lost-update refusals above.
            Error::StartHeadAlreadyRecorded { .. } => ProblemDetail {
                problem_type: "about:blank".to_string(),
                title: "Conflict".to_string(),
                status: 409,
                detail: Some(err.to_string()),
                instance: None,
            },
            Error::TaskAlreadyConsolidated(slug) => ProblemDetail {
                problem_type: "about:blank".to_string(),
                title: "Conflict".to_string(),
                status: 409,
                detail: Some(format!(
                    "task '{slug}' is already terminal and cannot be consolidated into a roadmap"
                )),
                instance: None,
            },
            Error::CyclicDependency(msg) => ProblemDetail {
                problem_type: "about:blank".to_string(),
                title: "Conflict".to_string(),
                status: 409,
                detail: Some(format!("cyclic dependency: {msg}")),
                instance: None,
            },
            Error::TaskMergeIntoSelf(slug) => ProblemDetail {
                problem_type: "about:blank".to_string(),
                title: "Bad Request".to_string(),
                status: 400,
                detail: Some(format!("cannot merge task '{slug}' into itself")),
                instance: None,
            },
            Error::TaskMergeNoSources => ProblemDetail {
                problem_type: "about:blank".to_string(),
                title: "Bad Request".to_string(),
                status: 400,
                detail: Some("no source tasks to merge".to_string()),
                instance: None,
            },
            Error::AlreadyInitialized => ProblemDetail {
                problem_type: "about:blank".to_string(),
                title: "Conflict".to_string(),
                status: 409,
                detail: Some("plan repo is already initialized".to_string()),
                instance: None,
            },
            Error::ProjectNotSpecified => ProblemDetail {
                problem_type: "about:blank".to_string(),
                title: "Bad Request".to_string(),
                status: 400,
                detail: Some("no project specified — use the project query parameter".to_string()),
                instance: None,
            },
            Error::InvalidPhaseSelection(msg) => ProblemDetail {
                problem_type: "about:blank".to_string(),
                title: "Bad Request".to_string(),
                status: 400,
                detail: Some(format!("invalid phase selection: {msg}")),
                instance: None,
            },
            Error::RoadmapHasIncompletePhases(slug) => ProblemDetail {
                problem_type: "about:blank".to_string(),
                title: "Bad Request".to_string(),
                status: 400,
                detail: Some(format!(
                    "roadmap '{slug}' has incomplete phases — pass --force to archive anyway"
                )),
                instance: None,
            },
            Error::BodyAtRevisionMissing { path, sha } => ProblemDetail {
                problem_type: "about:blank".to_string(),
                title: "Not Found".to_string(),
                status: 404,
                detail: Some(format!("path '{path}' is not present at revision {sha}")),
                instance: None,
            },
            Error::RevisionUnknown { sha } => ProblemDetail {
                problem_type: "about:blank".to_string(),
                title: "Not Found".to_string(),
                status: 404,
                detail: Some(format!("revision '{sha}' is not known to the store")),
                instance: None,
            },
            Error::HistoryUnavailable => ProblemDetail {
                problem_type: "about:blank".to_string(),
                title: "Not Found".to_string(),
                status: 404,
                detail: Some("the store has no history available".to_string()),
                instance: None,
            },
            Error::BodyClobberRefused => ProblemDetail {
                problem_type: "about:blank".to_string(),
                title: "Bad Request".to_string(),
                status: 400,
                detail: Some(
                    "refusing to overwrite non-empty body with an empty value".to_string(),
                ),
                instance: None,
            },
            Error::EmptyTitle => ProblemDetail {
                problem_type: "about:blank".to_string(),
                title: "Bad Request".to_string(),
                status: 400,
                detail: Some("title cannot be empty or whitespace-only".to_string()),
                instance: None,
            },
            Error::InvalidTag(_) => ProblemDetail {
                problem_type: "about:blank".to_string(),
                title: "Bad Request".to_string(),
                status: 400,
                detail: Some(err.to_string()),
                instance: None,
            },
            Error::InvalidAppliedCommit(_) => ProblemDetail {
                problem_type: "about:blank".to_string(),
                title: "Bad Request".to_string(),
                status: 400,
                detail: Some(err.to_string()),
                instance: None,
            },
            Error::ConflictingUpdate { field } => ProblemDetail {
                problem_type: "about:blank".to_string(),
                title: "Unprocessable Content".to_string(),
                status: 422,
                detail: Some(format!("cannot set both '{field}' and 'clear_{field}'")),
                instance: None,
            },
            // An unknown preset is a caller-supplied name naming no preset; an
            // escalation on a non-escalating step, or an item tier on a step
            // other than review-verify, is a malformed resolve request. The
            // config-key refusals name a key or value the caller supplied.
            Error::KeyNotProjectScopable { .. }
            | Error::UnknownConfigKey { .. }
            | Error::RetiredConfigKey { .. }
            | Error::ConfigKeyGlobalOnly { .. }
            | Error::InvalidConfigBool { .. }
            | Error::EmptyVerifyCommand
            | Error::InvalidQuickFilters { .. }
            | Error::MinRdmVersionTooNew { .. }
            | Error::UnknownModelPreset { .. }
            | Error::StepDoesNotEscalate { .. }
            | Error::ItemTierNotApplicable { .. } => ProblemDetail {
                problem_type: "about:blank".to_string(),
                title: "Bad Request".to_string(),
                status: 400,
                detail: Some(err.to_string()),
                instance: None,
            },
            // Both are malformed source-update requests: the caller named no
            // change at all, or named a default branch with no repository for
            // it to belong to.
            Error::ProjectSourceUpdateEmpty(_) | Error::ProjectSourceRepoMissing(_) => {
                ProblemDetail {
                    problem_type: "about:blank".to_string(),
                    title: "Unprocessable Content".to_string(),
                    status: 422,
                    detail: Some(err.to_string()),
                    instance: None,
                }
            }
            // Internal errors: no detail leak
            Error::ReviewIdExhausted
            | Error::RunIdExhausted
            | Error::Io(_)
            | Error::InvalidStoredChangeRevision { .. }
            | Error::FrontmatterParse(_)
            | Error::FrontmatterMissing
            | Error::ConfigParse(_)
            | Error::LinksFloorConfigParse { .. }
            | Error::ConfigNotFound
            | Error::ConfigSerialize(_)
            | Error::InvalidPath(_)
            | Error::InvalidConfigValue { .. }
            | Error::RepoExtensionKeyNotAllowed { .. }
            | Error::RepoRequiresNewerRdm { .. }
            | Error::Git(_)
            // The source repository has no resolvable tip: an environment
            // problem the caller cannot fix, exactly like `Error::Git`.
            | Error::ChangeTipUnresolvable { .. }
            | Error::RootNotDetermined
            | Error::HomeNotSet { .. }
            | Error::PathResolutionFailed { .. } => ProblemDetail {
                problem_type: "about:blank".to_string(),
                title: "Internal Server Error".to_string(),
                status: 500,
                detail: None,
                instance: None,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn problem_detail_serializes_to_rfc9457() {
        let pd = ProblemDetail {
            problem_type: "about:blank".to_string(),
            title: "Not Found".to_string(),
            status: 404,
            detail: Some("thing not found".to_string()),
            instance: None,
        };
        let json = serde_json::to_value(&pd).unwrap();
        assert_eq!(json["type"], "about:blank");
        assert_eq!(json["title"], "Not Found");
        assert_eq!(json["status"], 404);
        assert_eq!(json["detail"], "thing not found");
    }

    #[test]
    fn problem_detail_optional_fields_omitted() {
        let pd = ProblemDetail {
            problem_type: "about:blank".to_string(),
            title: "Internal Server Error".to_string(),
            status: 500,
            detail: None,
            instance: None,
        };
        let json = serde_json::to_value(&pd).unwrap();
        let obj = json.as_object().unwrap();
        assert!(!obj.contains_key("detail"));
        assert!(!obj.contains_key("instance"));
    }

    #[test]
    fn problem_type_field_renamed() {
        let pd = ProblemDetail {
            problem_type: "urn:example:custom".to_string(),
            title: "Custom".to_string(),
            status: 422,
            detail: None,
            instance: None,
        };
        let json = serde_json::to_value(&pd).unwrap();
        let obj = json.as_object().unwrap();
        assert!(obj.contains_key("type"));
        assert!(!obj.contains_key("problem_type"));
    }

    #[test]
    fn from_project_not_found() {
        let err = Error::ProjectNotFound("foo".to_string());
        let pd = ProblemDetail::from(&err);
        assert_eq!(pd.status, 404);
        assert_eq!(pd.title, "Not Found");
        assert!(pd.detail.as_ref().unwrap().contains("foo"));
    }

    #[test]
    fn from_write_refused() {
        let err = Error::WriteRefused {
            path: "projects/p/tasks/t.md".to_string(),
            reason: "extension `guard` refused it".to_string(),
        };
        let pd = ProblemDetail::from(&err);
        assert_eq!(pd.status, 409);
        assert_eq!(pd.title, "Conflict");
        assert!(pd.detail.as_ref().unwrap().contains("guard"));
    }

    #[test]
    fn from_duplicate_slug() {
        let err = Error::DuplicateSlug("bar".to_string());
        let pd = ProblemDetail::from(&err);
        assert_eq!(pd.status, 409);
        assert_eq!(pd.title, "Conflict");
    }

    #[test]
    fn from_project_not_specified() {
        let err = Error::ProjectNotSpecified;
        let pd = ProblemDetail::from(&err);
        assert_eq!(pd.status, 400);
        assert_eq!(pd.title, "Bad Request");
    }

    #[test]
    fn from_io_error() {
        let err = Error::Io(std::io::Error::new(std::io::ErrorKind::NotFound, "oops"));
        let pd = ProblemDetail::from(&err);
        assert_eq!(pd.status, 500);
        assert!(pd.detail.is_none(), "should not leak internal details");
    }
    #[test]
    fn change_revision_errors_distinguish_stored_data_from_caller_input() {
        let stored = ProblemDetail::from(&Error::InvalidStoredChangeRevision {
            field: "base",
            value: "HEAD".into(),
        });
        assert_eq!(stored.status, 500);
        // Malformed persisted data follows FrontmatterParse's 500 policy:
        // internal details stay out of HTTP responses.
        assert!(stored.detail.is_none());
        let caller = ProblemDetail::from(&Error::InvalidChangeRevisionInput("--all".into()));
        assert_eq!(caller.status, 400);
        assert!(caller.detail.unwrap().contains("must not start"));
    }

    #[test]
    fn from_invalid_applied_commit() {
        let err = Error::InvalidAppliedCommit("abc123".to_string());
        let pd = ProblemDetail::from(&err);
        assert_eq!(pd.status, 400);
        assert_eq!(pd.title, "Bad Request");
        assert!(pd.detail.as_ref().unwrap().contains("abc123"));
    }

    #[test]
    fn from_run_not_found() {
        let pd = ProblemDetail::from(&Error::RunNotFound("2026-09-24-1530-a1b2".to_string()));
        assert_eq!(pd.status, 404);
        assert_eq!(pd.title, "Not Found");
        assert!(pd.detail.unwrap().contains("2026-09-24-1530-a1b2"));
    }

    #[test]
    fn from_run_state_conflicts() {
        for err in [
            Error::RunNotOpen {
                run_id: "r1".to_string(),
                status: rdm_core::model::RunStatus::Closed,
            },
            Error::RunUnitAlreadyOpen {
                run_id: "r1".to_string(),
                unit: "phase-1-one".to_string(),
                attempt: 1,
            },
            Error::RunNoOpenUnit("r1".to_string()),
        ] {
            let pd = ProblemDetail::from(&err);
            assert_eq!(pd.status, 409, "{err}");
            assert_eq!(pd.title, "Conflict");
            assert!(pd.detail.unwrap().contains("r1"));
        }
    }

    #[test]
    fn from_key_not_project_scopable() {
        let err = Error::KeyNotProjectScopable {
            key: "remote.default".to_string(),
        };
        let pd = ProblemDetail::from(&err);
        assert_eq!(pd.status, 400);
        assert_eq!(pd.title, "Bad Request");
        let detail = pd.detail.unwrap();
        assert!(detail.contains("remote.default"));
        for key in rdm_core::config::PROJECT_SCOPABLE_KEYS {
            assert!(detail.contains(key), "{key} missing from: {detail}");
        }
    }

    #[test]
    fn from_unknown_model_preset_is_bad_request() {
        let err = Error::UnknownModelPreset {
            name: "nope".to_string(),
            source: None,
            available: vec!["fable".to_string(), "fable-build".to_string()],
        };
        let pd = ProblemDetail::from(&err);
        assert_eq!(pd.status, 400);
        assert_eq!(pd.title, "Bad Request");
        let detail = pd.detail.unwrap();
        assert!(detail.contains("nope"), "{detail}");
        assert!(detail.contains("fable, fable-build"), "{detail}");
    }

    #[test]
    fn from_step_does_not_escalate_is_bad_request() {
        let err = Error::StepDoesNotEscalate {
            step: "plan".to_string(),
        };
        let pd = ProblemDetail::from(&err);
        assert_eq!(pd.status, 400);
        assert_eq!(pd.title, "Bad Request");
        let detail = pd.detail.unwrap();
        assert!(detail.contains("'plan' does not escalate"), "{detail}");
    }

    #[test]
    fn item_tier_not_applicable_maps_to_400() {
        let err = Error::ItemTierNotApplicable {
            step: "implement".to_string(),
        };
        let pd = ProblemDetail::from(&err);
        assert_eq!(pd.status, 400);
        assert_eq!(pd.title, "Bad Request");
        assert_eq!(
            pd.detail.as_deref(),
            Some("--item-tier applies only to review-verify, not 'implement'")
        );
    }

    #[test]
    fn from_run_unprocessable_requests() {
        for err in [
            Error::RunUnitMismatch {
                run_id: "r1".to_string(),
                unit: "other".to_string(),
                expected: "fix-bug".to_string(),
            },
            Error::RunOutcomeEmpty,
            Error::RunRoundModelEmpty,
            Error::RunStopReasonEmpty,
        ] {
            let pd = ProblemDetail::from(&err);
            assert_eq!(pd.status, 422, "{err}");
            assert_eq!(pd.title, "Unprocessable Content");
            assert!(pd.detail.is_some());
        }
    }

    #[test]
    fn from_source_lookup_errors() {
        for err in [
            Error::SourceRevisionNotFound {
                rev: "deadbeef".to_string(),
                location: None,
            },
            Error::SourcePathNotFound {
                path: "src/nope.rs".to_string(),
                rev: "a".repeat(40),
            },
        ] {
            let pd = ProblemDetail::from(&err);
            assert_eq!(pd.status, 404, "{err}");
            assert_eq!(pd.title, "Not Found");
            assert_eq!(pd.detail, Some(err.to_string()));
        }
        let err = Error::SourcePathNotAFile {
            path: "src".to_string(),
            rev: "a".repeat(40),
            found: rdm_core::source::SourceObjectKind::Tree,
        };
        let pd = ProblemDetail::from(&err);
        assert_eq!(pd.status, 422);
        assert_eq!(pd.title, "Unprocessable Content");
        assert_eq!(pd.detail, Some(err.to_string()));
    }

    #[test]
    fn from_run_id_exhausted_is_internal() {
        let pd = ProblemDetail::from(&Error::RunIdExhausted);
        assert_eq!(pd.status, 500);
        assert!(pd.detail.is_none());
    }

    #[test]
    fn from_review_closed() {
        let err = Error::ReviewClosed {
            review_id: "2026-09-23-1234-abcd".to_string(),
            state: rdm_core::model::ReviewState::Addressed,
        };
        let pd = ProblemDetail::from(&err);
        assert_eq!(pd.status, 409);
        assert_eq!(pd.title, "Conflict");
        let detail = pd.detail.unwrap();
        assert!(detail.contains("2026-09-23-1234-abcd"));
        assert!(detail.contains("addressed"));
    }
}
