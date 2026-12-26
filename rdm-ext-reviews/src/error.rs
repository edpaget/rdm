//! The reviews extension's errors: the refusals of review, anchor and
//! change-review logic, plus every `rdm_core` error that logic passes on.
//!
//! [`Error::Core`] is transparent: it prints as the core error prints and
//! hands on the core error's own source, so an error chain reads exactly as
//! it did when the review logic lived in `rdm-core`. Every refusal's text is
//! the text it had there, byte for byte, and
//! [`Error::into_extension_error`] gives it the code (`reviews.<variant>`)
//! and class it had as a core error.

use std::fmt;

use crate::model::ReviewState;
use rdm_extkit::{Kit, kebab};
use rdm_host::{ErrorClass, ExtensionError};

/// Errors the review, anchor and change-review logic returns.
#[derive(Debug)]
pub enum Error {
    /// An `rdm_core` error: a review, plan item or project that cannot be
    /// read or written, a source repository that fails.
    Core(rdm_core::error::Error),
    /// An item operation another extension serves (`task.get`, …) failed
    /// for a reason other than the item's absence: that operation's error,
    /// whose message this one prints and whose code and class it keeps.
    Host(ExtensionError),
    /// A review's `--implements` named a plan that does not exist.
    ReviewImplementsMissing(String),
    /// A review's `--implements` named a roadmap that does not exist.
    ReviewImplementsRoadmapMissing(String),
    /// A review's `--implements` named a reference kind other than
    /// `plan/<slug>` or `roadmap/<slug>`.
    ReviewImplementsInvalidKind(String),
    /// A review's `--implements` was given on a target kind that cannot
    /// implement a plan (everything but `change/<sha>`).
    ReviewImplementsNotApplicable(String),
    /// A review's `--implements` was left to inference, but the item it
    /// would have been inferred from has no `approved` plan.
    ReviewImplementsNoApprovedPlan(String),
    /// A review's `--implements` was left to inference, but the item it
    /// would have been inferred from has more than one `approved` plan.
    ReviewImplementsAmbiguous {
        /// Label of the item the inference ran against.
        item: String,
        /// Every approved plan, as a `rdm:plan/<slug>` reference.
        candidates: Vec<String>,
    },
    /// A review's `--implements` was left to inference, but the invoking
    /// checkout is not a worktree for a phase or task.
    ReviewImplementsNoWorktree,
    /// A review's `--implements` was left to inference, but the invoking
    /// checkout's plan item could not be read; the payload says why.
    ReviewImplementsUnreadableWorktree(String),
    /// A review's `--implements` was left to inference, but the invoking
    /// checkout is the worktree of a whole roadmap (its slug), which has no
    /// single plan.
    ReviewImplementsWholeRoadmap(String),
    /// `--base` was given on a review whose target is not a
    /// `change/<sha>`.
    ReviewBaseNotApplicable,
    /// `--follows` was given on a review whose target is not a
    /// `change/<sha>`; the payload is the target's label.
    ReviewFollowsNotApplicable(String),
    /// `--follows` named a review that does not review a change, so there is
    /// no head for a follow-up to start from.
    ReviewFollowsNotAChange {
        /// Id of the review that was to be followed.
        followed: String,
        /// Label of what that review targets.
        target: String,
    },
    /// A follow-up review was given an `--implements` that differs from the
    /// plan the followed review implements. A follow-up inherits that plan.
    ReviewFollowsImplementsMismatch {
        /// Id of the review that was to be followed.
        followed: String,
        /// What the caller passed, as a `plan/<slug>` or `roadmap/<slug>`
        /// label.
        given: String,
        /// What the followed review implements, as such a label, or `None` when it implements none.
        recorded: Option<String>,
    },
    /// `--rechecked` was given on a review that follows none: only a
    /// follow-up checks the comments of earlier reviews again.
    ReviewRecheckedWithoutFollows,
    /// `--rechecked` was given a value that is no link to a review comment;
    /// the payload is that value.
    ReviewRecheckedInvalidLink(String),
    /// `--gating` was given for a comment on a review whose target is not a
    /// `change/<sha>`; the payload is the target's label.
    CommentGatingNotApplicable(String),
    /// A follow-up review's head does not descend from the head of the
    /// review it would follow, so "the commits since that review" is not a
    /// range of this change.
    ChangeFollowUpNotAncestor {
        /// Id of the review that was to be followed.
        followed: String,
        /// The head that review was recorded at, as a full SHA.
        followed_head: String,
        /// The head the follow-up would review, as a full SHA.
        head: String,
    },
    /// A follow-up review's head is the head of the review it would follow,
    /// so the follow-up range holds no commits.
    ChangeFollowUpEmptyRange {
        /// Id of the review that was to be followed.
        followed: String,
        /// The shared head, as a full SHA.
        head: String,
    },
    /// The plan item a review would target does not exist.
    ReviewTargetMissing(String),
    /// Repeated review-id generation attempts all collided with existing
    /// review files.
    ReviewIdExhausted,
    /// The operation requires the review to be a draft (comment structure
    /// changes, submission, and un-forced deletion are draft-only).
    ReviewNotDraft(String),
    /// The operation requires the review to have been submitted at least
    /// once — a comment's `status`, `applied_commit`, or `reply` cannot
    /// change on a review still in `draft`. Once submitted, `applied_commit`
    /// and `reply` remain correctable through `addressed`/`dismissed`; only
    /// `status` freezes at that point (see [`Error::ReviewClosed`]).
    ReviewNotSubmitted(String),
    /// A comment's resolution `status` was changed on a review that has
    /// already closed (`addressed` or `dismissed`). `status` is fixed once
    /// a review closes; `applied_commit` and `reply` remain correctable.
    ReviewClosed {
        /// The review that is closed.
        review_id: String,
        /// The review's current (closed) state.
        state: ReviewState,
    },
    /// An `applied_commit` value is not exactly 40 lowercase ASCII
    /// hexadecimal characters.
    InvalidAppliedCommit(String),
    /// A comment's `doc` names a document outside the review's scope.
    CommentDocOutOfScope(String),
    /// A comment's `doc` was set on a review whose target kind does not
    /// support document scoping (only roadmap reviews do).
    CommentDocNotApplicable,
    /// No roadmap of the project has this slug; the text is the roadmaps
    /// extension's own.
    RoadmapNotFound(String),
    /// No phase of the roadmap has this stem or number; the text is the
    /// roadmaps extension's own.
    PhaseNotFound(String),
    /// No review of the project has this id.
    ReviewNotFound(String),
    /// The referenced comment does not exist within the review.
    CommentNotFound {
        /// The review the comment was looked up in.
        review_id: String,
        /// The comment id that was not found.
        comment_id: u32,
    },
    /// A review was submitted without a verdict.
    ReviewMissingVerdict(String),
    /// A review was submitted with no comments and no summary.
    ReviewEmpty(String),
    /// The requested review state transition is not allowed by the review
    /// lifecycle state machine.
    ReviewInvalidTransition {
        /// The review whose transition was rejected.
        review_id: String,
        /// The review's current state.
        from: ReviewState,
        /// The state the transition attempted to reach.
        to: ReviewState,
    },
    /// A review cannot be marked addressed while comments remain open.
    ReviewOpenComments {
        /// The review whose transition was rejected.
        review_id: String,
        /// How many comments are still open.
        open_count: usize,
    },
    /// A comment document reference did not match `phase/<stem-or-number>`.
    InvalidCommentDocRef(String),
    /// The quoted text for a new comment anchor was not found in the
    /// document body it was searched against.
    QuoteNotFound {
        /// The quote that was searched for.
        quote: String,
        /// The commit the searched body was read at (`None` when the
        /// current body was used).
        commit: Option<String>,
    },
    /// The quoted text for a new comment anchor occurred more than once and
    /// no occurrence selector was given.
    QuoteAmbiguous {
        /// The quote that was searched for.
        quote: String,
        /// The commit the searched body was read at (`None` when the
        /// current body was used).
        commit: Option<String>,
        /// Every occurrence of the quote, with surrounding context, so the
        /// caller can pick one by its 1-based position.
        occurrences: Vec<crate::anchor::QuoteOccurrence>,
    },
    /// The requested quote occurrence is outside the range of matches found.
    QuoteOccurrenceOutOfRange {
        /// The quote that was searched for.
        quote: String,
        /// The 1-based occurrence that was requested.
        occurrence: usize,
        /// How many occurrences actually exist.
        available: usize,
    },
    /// A `--line` range for a new line-range anchor runs past the last line
    /// of the document body it was checked against.
    LineRangeOutOfRange {
        /// 1-based first line requested.
        start: u32,
        /// 1-based last line requested (inclusive).
        end: u32,
        /// How many lines the checked body actually has.
        line_count: usize,
        /// The commit the checked body was read at (`None` when the current
        /// body was used).
        commit: Option<String>,
    },
    /// A line-range anchor was requested on a review whose target has no
    /// plan-repo document body (a `change/` review); the payload is the
    /// target's label.
    LineAnchorNotApplicable(String),
    /// A comment asked for both a line-range anchor and a text-quote
    /// anchor; a comment carries at most one anchor.
    LineAnchorWithQuote,
    /// A caller handed a ready-made [`Anchor::LineRange`] to a comment
    /// write. Its snippet is only trustworthy when rdm captures it, so line
    /// anchors are accepted only as a line range to derive from.
    ///
    /// [`Anchor::LineRange`]: crate::model::Anchor::LineRange
    LineAnchorMustBeDerived,
    /// A `--path --quote` comment on a `change/<sha>` review quoted text
    /// that lies outside every hunk the reviewed change touches in that
    /// file.
    QuoteOutsideChangedHunks {
        /// Repo-relative path the quote was located in.
        path: String,
        /// 1-based first line the quote spans.
        start_line: u32,
        /// 1-based last line the quote spans (inclusive).
        end_line: u32,
        /// The nearest touched hunk's 1-based inclusive line range, or
        /// `None` when the change touches no hunk in this file at all.
        nearest: Option<(u32, u32)>,
        /// The base..head range the hunks were computed from, for the
        /// message.
        range: String,
    },
    /// A `--path` named a directory or a submodule rather than a regular
    /// file — a comment can only anchor to a blob.
    ChangePathNotAFile {
        /// Repo-relative path that was looked up.
        path: String,
        /// The revision it was looked up at.
        rev: String,
        /// The object kind it actually named.
        found: rdm_kernel::source::SourceObjectKind,
    },
    /// The revision a `change/<rev>` review names does not resolve in the
    /// project's source repository.
    ChangeRevisionNotFound(String),
    /// The revision `--base` names does not resolve in the project's source
    /// repository.
    ChangeBaseNotFound(String),
    /// The source repository being read does not contain the commit a
    /// `change/<sha>` review names as its head, so nothing about the reviewed
    /// content can be verified there.
    ///
    /// Distinct from [`ChangePathNotInRevision`](rdm_core::error::Error::ChangePathNotInRevision) on purpose: the remedy
    /// is environmental (fetch the branch, or point `source.repo` at the right
    /// checkout), and reporting it as a missing *path* was a confidently false
    /// statement about a file the commit does contain.
    ChangeHeadNotInSource {
        /// The reviewed head, as a full SHA.
        head: String,
        /// Where the repository was read from, when the implementation can
        /// name it (see [`rdm_kernel::source::SourceRepo::location`]).
        location: Option<String>,
    },
    /// A `change/` review's derived reviewed range is empty: the merge base of
    /// its head and the project's default branch IS that head, so the range
    /// contains no commits and there is nothing to review.
    ///
    /// Raised only for a *derived* base. An explicit `--base` equal to the
    /// head is a supported shape (a deliberately code-free review), so the
    /// guard never fires on one.
    ChangeEmptyReviewedRange {
        /// The reviewed head, as a full SHA.
        head: String,
        /// The branch the merge base was derived against.
        branch: String,
    },
    /// A `change/` review's head and the project's default branch share no
    /// common ancestor, so the reviewed range cannot be derived.
    ChangeNoMergeBase {
        /// The reviewed head, as a full SHA.
        head: String,
        /// The branch the merge base was looked for against.
        branch: String,
    },
    /// The revision a change review's drift is measured against cannot be
    /// determined at all: the review's stamped branch (if any) no longer
    /// resolves and the source repository has no HEAD to fall back to — an
    /// unborn HEAD, or a directory that is not a usable repository.
    ///
    /// Produced by [`crate::change::resolve_drift_tip`].
    ChangeTipUnresolvable {
        /// The branch the review stamped at start time, when it stamped one.
        branch: Option<String>,
    },
    /// A `--quote` was given on a `change/` review without the `--path`
    /// that says which file to locate it in.
    ChangeQuoteNeedsPath,
    /// A `--path` was given on a `change/` review with no `--quote` to
    /// locate in it.
    ChangePathNeedsQuote,
    /// A comment was given an anchor together with an anchor state or an
    /// intended path. An anchored comment's anchor is authoritative, so
    /// neither field may accompany it.
    CommentAnchorStateWithAnchor,
    /// A source path (`--path` or an intended path) was given on a review
    /// whose target is not a `change/` review; the payload is the target's
    /// label (e.g. `task/fix-login`).
    CommentPathNotApplicable(String),
    /// A comment named the plan-repo document it is about (`--document`) on
    /// a review whose target is not a `change/` review; the payload is the
    /// target's label (e.g. `task/fix-login`).
    CommentDocumentNotApplicable(String),
    /// A comment named the plan-repo document it is about together with an
    /// anchor, an intended path, or a lost-anchor state. A document comment
    /// is a deliberate whole-document comment on that document, so none of
    /// them may accompany it.
    CommentDocumentWithAnchor,
    /// A comment's document named a `change/` reference; the payload is that
    /// reference's label. A document is a roadmap, phase, task or plan.
    CommentDocumentIsChange(String),
    /// A `--path`/`--quote` anchor was requested on a `change/` review, but
    /// no source repository was supplied to derive it against.
    ChangeAnchorNeedsSource,
}

/// A `Result` whose error is the reviews extension's [`Error`].
pub type Result<T> = std::result::Result<T, Error>;

/// The first 12 characters of `rev`, the abbreviation every operator-facing
/// message uses for a commit SHA.
fn short_rev(rev: &str) -> String {
    let mut at = rev.len().min(12);
    while at > 0 && !rev.is_char_boundary(at) {
        at -= 1;
    }
    rev[..at].to_string()
}

impl fmt::Display for Error {
    #[allow(clippy::too_many_lines)]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Core(err) => fmt::Display::fmt(err, f),
            Error::RoadmapNotFound(name) => write!(
                f,
                "roadmap not found: {name} — create it with `rdm roadmap create`"
            ),
            Error::PhaseNotFound(name) => write!(f, "phase not found: {name}"),
            Error::ReviewNotFound(id) => write!(f, "review not found: {id}"),
            Error::Host(err) => f.write_str(&err.message),
            Error::ReviewImplementsMissing(slug) => {
                write!(
                    f,
                    "plan '{slug}' not found — pass `implements` as `rdm:plan/<slug>` naming an existing plan (see `rdm plan list`)"
                )
            }
            Error::ReviewImplementsRoadmapMissing(slug) => {
                write!(
                    f,
                    "roadmap '{slug}' not found — pass `implements` as `rdm:roadmap/<slug>` naming an existing roadmap (see `rdm roadmap list`)"
                )
            }
            Error::ReviewImplementsInvalidKind(label) => {
                write!(
                    f,
                    "'{label}' is not an implementation plan or a roadmap — pass `implements` as `rdm:plan/<slug>`, or as `rdm:roadmap/<slug>` for a review of a roadmap's rebased commits"
                )
            }
            Error::ReviewImplementsNotApplicable(label) => {
                write!(
                    f,
                    "`implements` records which plan a reviewed *change* implements, so it does not apply to a review of '{label}' — start the review `on` a `change/<sha>` to use it"
                )
            }
            Error::ReviewImplementsNoApprovedPlan(item) => {
                write!(
                    f,
                    "no approved plan for {item} — pass `implements` as `rdm:plan/<slug>`, or approve one of the plans that implement {item}"
                )
            }
            Error::ReviewImplementsAmbiguous { item, candidates } => {
                write!(
                    f,
                    "{item} has {} approved plans, so the implemented plan is ambiguous — pass `implements` with one of: {}",
                    candidates.len(),
                    candidates.join(", ")
                )
            }
            Error::ReviewImplementsNoWorktree => write!(
                f,
                "not inside a recognized phase or task worktree, so the implemented plan cannot be inferred — pass `implements` as `rdm:plan/<slug>`"
            ),
            Error::ReviewImplementsUnreadableWorktree(why) => write!(
                f,
                "could not read this worktree's plan item ({why}) — pass `implements` as `rdm:plan/<slug>`"
            ),
            Error::ReviewImplementsWholeRoadmap(roadmap) => write!(
                f,
                "this worktree covers the whole roadmap '{roadmap}', which has no single plan to infer — pass `implements` as `rdm:plan/<slug>`, or as `rdm:roadmap/{roadmap}` for a review of its rebased commits"
            ),
            Error::ReviewBaseNotApplicable => write!(
                f,
                "`base` only applies to a change review — pass `on` as `change/<sha>` to use it"
            ),
            Error::ReviewFollowsNotApplicable(label) => {
                write!(
                    f,
                    "`follows` records which earlier *change* review a change review follows, so it does not apply to a review of '{label}' — start the review `on` a `change/<sha>` to use it"
                )
            }
            Error::ReviewFollowsNotAChange { followed, target } => {
                write!(
                    f,
                    "review {followed} reviews '{target}', not a change, so it cannot be followed — pass `follows` as the id of a `change/` review, or start a full review without `follows`"
                )
            }
            Error::ReviewFollowsImplementsMismatch {
                followed,
                given,
                recorded,
            } => {
                write!(
                    f,
                    "`implements` {given} differs from what review {followed} implements ({}) — a follow-up inherits what the followed review implements, so drop `implements`, or start a full review without `follows`",
                    recorded.as_deref().unwrap_or("nothing"),
                )
            }
            Error::ReviewRecheckedWithoutFollows => write!(
                f,
                "`rechecked` names the comments of earlier reviews that a follow-up checked again, so it does not apply to a review that follows none — pass `follows` too, or drop `rechecked`"
            ),
            Error::ReviewRecheckedInvalidLink(raw) => write!(
                f,
                "'{raw}' is no link to a review comment — pass `rechecked` as `rdm:review/<id>#c<n>`, the links `rdm review gating --on <item>` prints"
            ),
            Error::CommentGatingNotApplicable(label) => write!(
                f,
                "`gating` marks a comment that holds a change back until it is checked again, so it does not apply to a review of '{label}' — drop it, or comment on a review of a `change/<sha>`"
            ),
            Error::ChangeFollowUpNotAncestor {
                followed,
                followed_head,
                head,
            } => {
                write!(
                    f,
                    "review {followed} was recorded at HEAD {}, which is not an ancestor of {} — a follow-up covers only the commits after the review it follows, so start a full review without `follows`",
                    short_rev(followed_head),
                    short_rev(head),
                )
            }
            Error::ChangeFollowUpEmptyRange { followed, head } => {
                write!(
                    f,
                    "a follow-up of review {followed} at {} would cover no commits — that review was recorded at this same HEAD, so its verdict already stands there; commit the follow-up changes first, or drop `follows`",
                    short_rev(head),
                )
            }
            Error::ReviewTargetMissing(msg) => {
                write!(f, "review target not found: {msg}")
            }
            Error::ReviewIdExhausted => {
                write!(
                    f,
                    "failed to generate a unique review id after repeated attempts — try again"
                )
            }
            Error::ReviewNotDraft(id) => {
                write!(
                    f,
                    "review '{id}' is not a draft — comment structure, submission, and un-forced deletion all require the draft state"
                )
            }
            Error::ReviewNotSubmitted(id) => {
                write!(
                    f,
                    "review '{id}' has not been submitted — a comment's status, applied_commit, and reply can only change after submission"
                )
            }
            Error::ReviewClosed { review_id, state } => {
                write!(
                    f,
                    "review '{review_id}' is {state} — a comment's resolution status is fixed once a review closes; correct applied_commit or reply directly if the record itself was wrong"
                )
            }
            Error::InvalidAppliedCommit(sha) => {
                write!(
                    f,
                    "applied commit '{sha}' is not a 40-character lowercase hex commit SHA"
                )
            }
            Error::CommentDocOutOfScope(msg) => {
                write!(f, "comment doc out of scope: {msg}")
            }
            Error::CommentDocNotApplicable => {
                write!(
                    f,
                    "'doc' can only be set on a roadmap review, to scope a comment to one of the roadmap's phases"
                )
            }
            Error::CommentNotFound {
                review_id,
                comment_id,
            } => {
                write!(f, "comment {comment_id} not found in review '{review_id}'")
            }
            Error::ReviewMissingVerdict(id) => {
                write!(
                    f,
                    "review '{id}' cannot be submitted without a verdict — provide approve, request-changes, or comment"
                )
            }
            Error::ReviewEmpty(id) => {
                write!(
                    f,
                    "review '{id}' has no comments and no summary — add at least one before submitting"
                )
            }
            Error::ReviewInvalidTransition {
                review_id,
                from,
                to,
            } => {
                write!(f, "review '{review_id}' cannot move from {from} to {to}")
            }
            Error::ReviewOpenComments {
                review_id,
                open_count,
            } => {
                write!(
                    f,
                    "review '{review_id}' has {open_count} open comment(s) — resolve them (addressed or wont-fix) before marking the review addressed"
                )
            }
            Error::InvalidCommentDocRef(reference) => {
                write!(
                    f,
                    "invalid comment doc '{reference}' — expected phase/<stem-or-number>"
                )
            }
            Error::QuoteNotFound { quote, commit } => match commit {
                Some(sha) => write!(
                    f,
                    "quote {quote:?} not found in the document as of the review's created commit ({sha}) — the document may have changed since the review started; view that version by setting `at` to `{sha}`, or start a fresh review to comment on the current text"
                ),
                None => write!(
                    f,
                    "quote {quote:?} not found in the current document — check the exact text (including punctuation and whitespace), or omit `quote` for a whole-document comment"
                ),
            },
            Error::QuoteAmbiguous {
                quote,
                commit,
                occurrences,
            } => {
                let where_ = match commit {
                    Some(sha) => {
                        format!("the document as of the review's created commit ({sha})")
                    }
                    None => "the current document".to_string(),
                };
                writeln!(
                    f,
                    "quote {quote:?} occurs {} times in {where_} — pass `occurrence` (1-based) or `near_line` to pick one:",
                    occurrences.len()
                )?;
                for occ in occurrences {
                    writeln!(f, "  {}: {}", occ.occurrence, occ.context)?;
                }
                Ok(())
            }
            Error::QuoteOccurrenceOutOfRange {
                quote,
                occurrence,
                available,
            } => {
                write!(
                    f,
                    "`occurrence` {occurrence} is out of range for quote {quote:?} — only {available} occurrence(s) found (valid: 1..={available})"
                )
            }
            Error::LineRangeOutOfRange {
                start,
                end,
                line_count,
                commit,
            } => {
                let lines = if start == end {
                    format!("line {start}")
                } else {
                    format!("lines {start}-{end}")
                };
                match commit {
                    Some(sha) => write!(
                        f,
                        "{lines} out of range — the document has {line_count} line(s) as of the review's created commit ({sha}); count its lines in that version by setting `at` to `{sha}`, or omit `line` for a whole-document comment"
                    ),
                    None => write!(
                        f,
                        "{lines} out of range — the current document has {line_count} line(s); pick a line of its current body, or omit `line` for a whole-document comment"
                    ),
                }
            }
            Error::LineAnchorNotApplicable(label) => {
                write!(
                    f,
                    "`line` only applies to a review of a plan-repo document — {label} is a change review, whose comments anchor with `path`/`quote`"
                )
            }
            Error::LineAnchorWithQuote => {
                write!(
                    f,
                    "`line` and `quote` are mutually exclusive — anchor a comment by line range or by quote, not both"
                )
            }
            Error::LineAnchorMustBeDerived => {
                write!(
                    f,
                    "a line-range anchor is captured by rdm, never supplied — pass the line range (`line`, as `<start>[-<end>]`) and rdm derives its snippet from the document at the review's created commit"
                )
            }
            Error::QuoteOutsideChangedHunks {
                path,
                start_line,
                end_line,
                nearest,
                range,
            } => match nearest {
                Some((hs, he)) => write!(
                    f,
                    "the quote lands on {path} lines {start_line}-{end_line}, which {range} does not touch — quote text inside a changed hunk (nearest: lines {hs}-{he}), or omit `path`/`quote` for a whole-change comment"
                ),
                None => write!(
                    f,
                    "'{path}' is not touched by {range} — comment on a file the change modifies, or omit `path`/`quote` for a whole-change comment"
                ),
            },
            Error::ChangePathNotAFile { path, rev, found } => {
                let noun = match found {
                    rdm_kernel::source::SourceObjectKind::Tree => "a directory",
                    rdm_kernel::source::SourceObjectKind::Gitlink => "a submodule",
                    rdm_kernel::source::SourceObjectKind::Blob => "not a file",
                };
                write!(
                    f,
                    "'{path}' is {noun} at {rev} — anchor a comment to a file, or omit `path`/`quote` for a whole-change comment"
                )
            }
            Error::ChangeRevisionNotFound(rev) => {
                write!(
                    f,
                    "'{rev}' does not name a commit in the source repository — pass `on` as `change/<sha>`, a branch name, or `change/HEAD` from inside the checkout"
                )
            }
            Error::ChangeBaseNotFound(rev) => {
                write!(
                    f,
                    "`base` '{rev}' does not name a commit in the source repository"
                )
            }
            Error::ChangeHeadNotInSource { head, location } => match location {
                Some(location) => write!(
                    f,
                    "the source repository at {location} does not contain the reviewed commit {head} — anchor resolution skipped (fetch the branch, or point the project's `source.repo` at the right checkout)"
                ),
                None => write!(
                    f,
                    "the source repository does not contain the reviewed commit {head} — anchor resolution skipped (fetch the branch, or point the project's `source.repo` at the right checkout)"
                ),
            },
            Error::ChangeEmptyReviewedRange { head, branch } => {
                write!(
                    f,
                    "an empty reviewed range is never a reviewable change — the merge base of {head} and '{branch}' IS {head}, so nothing is under review; review a commit that changes something, or pass `base` naming the revision the change is diffed against"
                )
            }
            Error::ChangeNoMergeBase { head, branch } => {
                write!(
                    f,
                    "no merge base between {head} and '{branch}' — unrelated history, an orphan branch, or a shallow clone; pass `base` to name the revision the change is diffed against"
                )
            }
            Error::ChangeTipUnresolvable { branch } => match branch {
                Some(branch) => write!(
                    f,
                    "branch '{branch}' no longer resolves in the source repository and it has no HEAD to fall back to — restore the branch, or run this from a checkout with at least one commit"
                ),
                None => write!(
                    f,
                    "the source repository has no resolvable HEAD to measure drift against — run this from a checkout with at least one commit"
                ),
            },
            Error::ChangeQuoteNeedsPath => {
                write!(
                    f,
                    "`quote` on a change review needs `path`: the repo-relative path of the file the quote lives in"
                )
            }
            Error::ChangePathNeedsQuote => {
                write!(
                    f,
                    "`path` needs `quote` — pass both, or neither for a whole-change comment"
                )
            }
            Error::CommentAnchorStateWithAnchor => {
                write!(
                    f,
                    "an anchored comment cannot also carry an anchor state or an intended path — the anchor itself says where the comment points; pass `anchor_state`/`intended_path` only on a comment without `quote` or `line`"
                )
            }
            Error::CommentPathNotApplicable(label) => {
                write!(
                    f,
                    "`path` only applies to a change review — this review targets {label}, whose quotes are located in the plan-repo document itself"
                )
            }
            Error::CommentDocumentNotApplicable(label) => {
                write!(
                    f,
                    "`document` only applies to a change review — this review targets {label}, so its comments are already about that plan-repo document; on a roadmap review, point a comment at one of its phases with `doc` as `phase/<stem-or-number>`"
                )
            }
            Error::CommentDocumentWithAnchor => {
                write!(
                    f,
                    "a comment about a plan-repo document is a whole-document comment on that document — pass `document` without `quote`, `path`, `line`, `intended_path` or a lost-anchor `anchor_state`"
                )
            }
            Error::CommentDocumentIsChange(label) => {
                write!(
                    f,
                    "'{label}' names a change, not a plan-repo document — `document` takes phase/<roadmap>/<stem-or-number>, task/<slug>, plan/<slug> or roadmap/<slug>"
                )
            }
            Error::ChangeAnchorNeedsSource => {
                write!(
                    f,
                    "this build has no git support — `change/` reviews require the `git` feature"
                )
            }
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            // Transparent: the core error's own source, not the core error,
            // so a chain does not print its message twice.
            Error::Core(err) => std::error::Error::source(err),
            _ => None,
        }
    }
}

impl From<ExtensionError> for Error {
    fn from(err: ExtensionError) -> Self {
        Error::Host(err)
    }
}

impl From<rdm_core::error::Error> for Error {
    fn from(err: rdm_core::error::Error) -> Self {
        Error::Core(err)
    }
}

impl From<rdm_kernel::Error> for Error {
    fn from(err: rdm_kernel::Error) -> Self {
        Error::Core(err.into())
    }
}

impl From<std::io::Error> for Error {
    fn from(err: std::io::Error) -> Self {
        Error::Core(err.into())
    }
}

impl Error {
    /// The class this error had as an `rdm_core` error, from the one table
    /// `rdm_extkit::class_of` keeps for core errors: a missing thing is
    /// `not-found`, a state conflict `conflict`, a parse or validation
    /// failure of what the caller passed `invalid-input`.
    #[must_use]
    pub fn class(&self) -> ErrorClass {
        match self {
            Error::Core(err) => rdm_extkit::class_of(err),
            Error::Host(err) => err.class,
            Error::ReviewImplementsMissing(..)
            | Error::ReviewImplementsRoadmapMissing(..)
            | Error::ReviewTargetMissing(..)
            | Error::CommentNotFound { .. }
            | Error::RoadmapNotFound(..)
            | Error::PhaseNotFound(..)
            | Error::ReviewNotFound(..)
            | Error::ChangeRevisionNotFound(..)
            | Error::ChangeBaseNotFound(..) => ErrorClass::NotFound,
            Error::ReviewNotDraft(..)
            | Error::ReviewNotSubmitted(..)
            | Error::ReviewClosed { .. }
            | Error::ReviewInvalidTransition { .. }
            | Error::ReviewOpenComments { .. } => ErrorClass::Conflict,
            Error::ReviewImplementsInvalidKind(..)
            | Error::ReviewImplementsNotApplicable(..)
            | Error::ReviewImplementsNoApprovedPlan(..)
            | Error::ReviewImplementsAmbiguous { .. }
            | Error::ReviewImplementsNoWorktree
            | Error::ReviewImplementsUnreadableWorktree(..)
            | Error::ReviewImplementsWholeRoadmap(..)
            | Error::ReviewBaseNotApplicable
            | Error::ReviewFollowsNotApplicable(..)
            | Error::ReviewFollowsNotAChange { .. }
            | Error::ReviewFollowsImplementsMismatch { .. }
            | Error::ReviewRecheckedWithoutFollows
            | Error::ReviewRecheckedInvalidLink(..)
            | Error::CommentGatingNotApplicable(..)
            | Error::ChangeFollowUpNotAncestor { .. }
            | Error::ChangeFollowUpEmptyRange { .. }
            | Error::InvalidAppliedCommit(..)
            | Error::CommentDocOutOfScope(..)
            | Error::CommentDocNotApplicable
            | Error::ReviewMissingVerdict(..)
            | Error::ReviewEmpty(..)
            | Error::InvalidCommentDocRef(..)
            | Error::QuoteNotFound { .. }
            | Error::QuoteAmbiguous { .. }
            | Error::QuoteOccurrenceOutOfRange { .. }
            | Error::LineAnchorNotApplicable(..)
            | Error::LineAnchorWithQuote
            | Error::LineAnchorMustBeDerived
            | Error::QuoteOutsideChangedHunks { .. }
            | Error::ChangePathNotAFile { .. }
            | Error::ChangeHeadNotInSource { .. }
            | Error::ChangeEmptyReviewedRange { .. }
            | Error::ChangeNoMergeBase { .. }
            | Error::ChangeTipUnresolvable { .. }
            | Error::ChangeQuoteNeedsPath
            | Error::ChangePathNeedsQuote
            | Error::CommentAnchorStateWithAnchor
            | Error::CommentPathNotApplicable(..)
            | Error::CommentDocumentNotApplicable(..)
            | Error::CommentDocumentWithAnchor
            | Error::CommentDocumentIsChange(..)
            | Error::ChangeAnchorNeedsSource
            | Error::LineRangeOutOfRange { .. } => ErrorClass::InvalidInput,
            Error::ReviewIdExhausted => ErrorClass::Internal,
        }
    }

    /// The error as the reviews extension reports it from an operation.
    ///
    /// A core error goes through the `reviews` kit's core mapping. A review
    /// error keeps its message and gets the code `reviews.<variant in
    /// kebab-case>` (`reviews.quote-not-found`) and its [`class`](Self::class),
    /// so every `review.*` error code and class is the one it had when the
    /// logic lived in `rdm-core`.
    #[must_use]
    pub fn into_extension_error(self) -> ExtensionError {
        let kit = Kit::new(crate::ReviewsExtension::NAME);
        match self {
            Error::Core(err) => kit.core(err),
            Error::Host(err) => err,
            err => {
                let debug = format!("{err:?}");
                let variant: String = debug
                    .chars()
                    .take_while(char::is_ascii_alphanumeric)
                    .collect();
                let class = err.class();
                ExtensionError::new(
                    format!("{}.{}", kit.ns(), kebab(&variant)),
                    err.to_string(),
                    class,
                )
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every refusal that moved here from `rdm_core::error::Error` keeps the
    /// class `rdm_extkit::class_of` gave it there, and the code
    /// `reviews.<variant>` the `reviews` kit gave it.
    #[test]
    fn every_moved_refusal_keeps_its_class() {
        let cases = [
            (
                Error::ReviewImplementsMissing("x".to_string()),
                ErrorClass::NotFound,
            ),
            (
                Error::RoadmapNotFound("x".to_string()),
                ErrorClass::NotFound,
            ),
            (Error::PhaseNotFound("x".to_string()), ErrorClass::NotFound),
            (Error::ReviewNotFound("x".to_string()), ErrorClass::NotFound),
            (
                Error::ReviewImplementsInvalidKind("x".to_string()),
                ErrorClass::InvalidInput,
            ),
            (
                Error::ReviewImplementsNotApplicable("x".to_string()),
                ErrorClass::InvalidInput,
            ),
            (
                Error::ReviewImplementsNoApprovedPlan("x".to_string()),
                ErrorClass::InvalidInput,
            ),
            (
                Error::ReviewImplementsAmbiguous {
                    item: "x".to_string(),
                    candidates: vec!["rdm:plan/a".to_string()],
                },
                ErrorClass::InvalidInput,
            ),
            (Error::ReviewImplementsNoWorktree, ErrorClass::InvalidInput),
            (
                Error::ReviewImplementsUnreadableWorktree("x".to_string()),
                ErrorClass::InvalidInput,
            ),
            (
                Error::ReviewImplementsWholeRoadmap("x".to_string()),
                ErrorClass::InvalidInput,
            ),
            (Error::ReviewBaseNotApplicable, ErrorClass::InvalidInput),
            (
                Error::ReviewFollowsNotApplicable("x".to_string()),
                ErrorClass::InvalidInput,
            ),
            (
                Error::ReviewFollowsNotAChange {
                    followed: "x".to_string(),
                    target: "x".to_string(),
                },
                ErrorClass::InvalidInput,
            ),
            (
                Error::ReviewFollowsImplementsMismatch {
                    followed: "x".to_string(),
                    given: "x".to_string(),
                    recorded: None,
                },
                ErrorClass::InvalidInput,
            ),
            (
                Error::ReviewRecheckedWithoutFollows,
                ErrorClass::InvalidInput,
            ),
            (
                Error::ReviewRecheckedInvalidLink("x".to_string()),
                ErrorClass::InvalidInput,
            ),
            (
                Error::CommentGatingNotApplicable("x".to_string()),
                ErrorClass::InvalidInput,
            ),
            (
                Error::ChangeFollowUpNotAncestor {
                    followed: "x".to_string(),
                    followed_head: "x".to_string(),
                    head: "x".to_string(),
                },
                ErrorClass::InvalidInput,
            ),
            (
                Error::ChangeFollowUpEmptyRange {
                    followed: "x".to_string(),
                    head: "x".to_string(),
                },
                ErrorClass::InvalidInput,
            ),
            (
                Error::ReviewTargetMissing("x".to_string()),
                ErrorClass::NotFound,
            ),
            (Error::ReviewIdExhausted, ErrorClass::Internal),
            (Error::ReviewNotDraft("x".to_string()), ErrorClass::Conflict),
            (
                Error::ReviewNotSubmitted("x".to_string()),
                ErrorClass::Conflict,
            ),
            (
                Error::ReviewClosed {
                    review_id: "x".to_string(),
                    state: ReviewState::Addressed,
                },
                ErrorClass::Conflict,
            ),
            (
                Error::InvalidAppliedCommit("x".to_string()),
                ErrorClass::InvalidInput,
            ),
            (
                Error::CommentDocOutOfScope("x".to_string()),
                ErrorClass::InvalidInput,
            ),
            (Error::CommentDocNotApplicable, ErrorClass::InvalidInput),
            (
                Error::CommentNotFound {
                    review_id: "x".to_string(),
                    comment_id: 1,
                },
                ErrorClass::NotFound,
            ),
            (
                Error::ReviewMissingVerdict("x".to_string()),
                ErrorClass::InvalidInput,
            ),
            (
                Error::ReviewEmpty("x".to_string()),
                ErrorClass::InvalidInput,
            ),
            (
                Error::ReviewInvalidTransition {
                    review_id: "x".to_string(),
                    from: ReviewState::Draft,
                    to: ReviewState::Addressed,
                },
                ErrorClass::Conflict,
            ),
            (
                Error::ReviewOpenComments {
                    review_id: "x".to_string(),
                    open_count: 1,
                },
                ErrorClass::Conflict,
            ),
            (
                Error::InvalidCommentDocRef("x".to_string()),
                ErrorClass::InvalidInput,
            ),
            (
                Error::QuoteNotFound {
                    quote: "x".to_string(),
                    commit: None,
                },
                ErrorClass::InvalidInput,
            ),
            (
                Error::QuoteAmbiguous {
                    quote: "x".to_string(),
                    commit: None,
                    occurrences: Vec::new(),
                },
                ErrorClass::InvalidInput,
            ),
            (
                Error::QuoteOccurrenceOutOfRange {
                    quote: "x".to_string(),
                    occurrence: 2,
                    available: 1,
                },
                ErrorClass::InvalidInput,
            ),
            (
                Error::LineRangeOutOfRange {
                    start: 9,
                    end: 9,
                    line_count: 1,
                    commit: None,
                },
                ErrorClass::InvalidInput,
            ),
            (
                Error::LineAnchorNotApplicable("x".to_string()),
                ErrorClass::InvalidInput,
            ),
            (Error::LineAnchorWithQuote, ErrorClass::InvalidInput),
            (Error::LineAnchorMustBeDerived, ErrorClass::InvalidInput),
            (
                Error::QuoteOutsideChangedHunks {
                    path: "x".to_string(),
                    start_line: 1,
                    end_line: 1,
                    nearest: None,
                    range: "x".to_string(),
                },
                ErrorClass::InvalidInput,
            ),
            (
                Error::ChangePathNotAFile {
                    path: "x".to_string(),
                    rev: "x".to_string(),
                    found: rdm_kernel::source::SourceObjectKind::Tree,
                },
                ErrorClass::InvalidInput,
            ),
            (
                Error::ChangeRevisionNotFound("x".to_string()),
                ErrorClass::NotFound,
            ),
            (
                Error::ChangeBaseNotFound("x".to_string()),
                ErrorClass::NotFound,
            ),
            (
                Error::ChangeHeadNotInSource {
                    head: "x".to_string(),
                    location: None,
                },
                ErrorClass::InvalidInput,
            ),
            (
                Error::ChangeEmptyReviewedRange {
                    head: "x".to_string(),
                    branch: "x".to_string(),
                },
                ErrorClass::InvalidInput,
            ),
            (
                Error::ChangeNoMergeBase {
                    head: "x".to_string(),
                    branch: "x".to_string(),
                },
                ErrorClass::InvalidInput,
            ),
            (
                Error::ChangeTipUnresolvable { branch: None },
                ErrorClass::InvalidInput,
            ),
            (Error::ChangeQuoteNeedsPath, ErrorClass::InvalidInput),
            (Error::ChangePathNeedsQuote, ErrorClass::InvalidInput),
            (
                Error::CommentAnchorStateWithAnchor,
                ErrorClass::InvalidInput,
            ),
            (
                Error::CommentPathNotApplicable("x".to_string()),
                ErrorClass::InvalidInput,
            ),
            (
                Error::CommentDocumentNotApplicable("x".to_string()),
                ErrorClass::InvalidInput,
            ),
            (Error::CommentDocumentWithAnchor, ErrorClass::InvalidInput),
            (
                Error::CommentDocumentIsChange("x".to_string()),
                ErrorClass::InvalidInput,
            ),
            (Error::ChangeAnchorNeedsSource, ErrorClass::InvalidInput),
        ];
        for (err, class) in cases {
            let debug = format!("{err:?}");
            let variant: String = debug
                .chars()
                .take_while(char::is_ascii_alphanumeric)
                .collect();
            let message = err.to_string();
            assert_eq!(err.class(), class, "{variant}");
            let ext = err.into_extension_error();
            assert_eq!(
                ext.code,
                format!("reviews.{}", kebab(&variant)),
                "{variant}"
            );
            assert_eq!(ext.class, class, "{variant}");
            assert_eq!(ext.message, message, "{variant}");
        }
    }

    #[test]
    fn a_core_error_keeps_the_kit_code_and_class() {
        let core = rdm_core::error::Error::ProjectNotFound("r1".to_string());
        let expected =
            Kit::new("reviews").core(rdm_core::error::Error::ProjectNotFound("r1".to_string()));
        let got = Error::from(core).into_extension_error();
        assert_eq!(got.code, expected.code);
        assert_eq!(got.class, expected.class);
        assert_eq!(got.message, expected.message);
    }

    #[test]
    fn a_missing_review_is_a_not_found_review_refusal() {
        let ext = Error::ReviewNotFound("r1".to_string()).into_extension_error();
        assert_eq!(ext.code, "reviews.review-not-found");
        assert_eq!(ext.class, ErrorClass::NotFound);
        assert_eq!(ext.message, "review not found: r1");
    }

    /// Wrapping a long `write!` literal across source lines without a `\`
    /// continuation bakes the source indentation into the message. Every
    /// follow-up refusal and change-review refusal is operator-facing (CLI
    /// stderr, and the server's problem-detail body), so the rendering is
    /// gated here for all of them at once.
    #[test]
    fn operator_facing_gate_and_review_source_messages_render_without_space_runs() {
        let rendered: Vec<(&str, String)> = vec![
            (
                "ReviewFollowsNotApplicable",
                Error::ReviewFollowsNotApplicable("task/fix-bug".to_string()).to_string(),
            ),
            (
                "ReviewFollowsNotAChange",
                Error::ReviewFollowsNotAChange {
                    followed: "r1".to_string(),
                    target: "task/fix-bug".to_string(),
                }
                .to_string(),
            ),
            (
                "ReviewFollowsImplementsMismatch",
                Error::ReviewFollowsImplementsMismatch {
                    followed: "r1".to_string(),
                    given: "plan/other".to_string(),
                    recorded: Some("plan/fix-bug".to_string()),
                }
                .to_string(),
            ),
            (
                "ReviewFollowsImplementsMismatch (followed implements none)",
                Error::ReviewFollowsImplementsMismatch {
                    followed: "r1".to_string(),
                    given: "plan/other".to_string(),
                    recorded: None,
                }
                .to_string(),
            ),
            (
                "ReviewRecheckedWithoutFollows",
                Error::ReviewRecheckedWithoutFollows.to_string(),
            ),
            (
                "ReviewRecheckedInvalidLink",
                Error::ReviewRecheckedInvalidLink("r1#1".to_string()).to_string(),
            ),
            (
                "CommentGatingNotApplicable",
                Error::CommentGatingNotApplicable("task/fix-bug".to_string()).to_string(),
            ),
            (
                "ChangeFollowUpNotAncestor",
                Error::ChangeFollowUpNotAncestor {
                    followed: "r1".to_string(),
                    followed_head: "a".repeat(40),
                    head: "b".repeat(40),
                }
                .to_string(),
            ),
            (
                "ChangeFollowUpEmptyRange",
                Error::ChangeFollowUpEmptyRange {
                    followed: "r1".to_string(),
                    head: "a".repeat(40),
                }
                .to_string(),
            ),
            (
                "ChangeHeadNotInSource (named location)",
                Error::ChangeHeadNotInSource {
                    head: "a".repeat(40),
                    location: Some("/srv/source".to_string()),
                }
                .to_string(),
            ),
            (
                "ChangeHeadNotInSource (no location)",
                Error::ChangeHeadNotInSource {
                    head: "a".repeat(40),
                    location: None,
                }
                .to_string(),
            ),
            (
                "ChangeEmptyReviewedRange",
                Error::ChangeEmptyReviewedRange {
                    head: "a".repeat(40),
                    branch: "main".to_string(),
                }
                .to_string(),
            ),
        ];

        for (name, message) in &rendered {
            assert!(
                !message.contains("  "),
                "{name} renders a run of consecutive spaces — rejoin the write! literal or use a \\ \
                 line continuation: {message:?}"
            );
            assert!(
                !message.contains('\n'),
                "{name} renders an embedded newline, which breaks single-line CLI stderr and the \
                 server's problem-detail body: {message:?}"
            );
        }
    }
}
