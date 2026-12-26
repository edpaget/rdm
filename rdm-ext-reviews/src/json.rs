//! Review JSON: the shapes `rdm review show`, `review list`, `review
//! comment` and the `review.*` operations print, built from a review and
//! its anchor resolutions.
//!
//! Pure mappers, like every `*_to_json` in [`rdm_core::json`]; the shared
//! code-annotation vocabulary ([`rdm_core::json::target_reason_json`]) stays
//! there.

use rdm_kernel::Timestamp;
use serde::Serialize;

use crate::anchor::{Resolution, ResolvedComment};
use crate::model::{
    Anchor, CommentDoc, CommitRepo, Review, ReviewComment, ReviewCommentStatus, ReviewState,
    Verdict,
};
use rdm_core::document::Document;
use rdm_core::json::{ANCHOR_STATE_NOT_RECORDED, target_reason_json};
use rdm_core::model::{AnchorState, ReviewGuidance, ReviewTarget};

/// Which body a resolved anchor range indexes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ResolvedBodyJson {
    /// The target's body as it existed at the review's `created_commit` —
    /// re-read it with `--at <created_commit>` (or
    /// [`VersionedStore::fetch_body_at`](rdm_kernel::store::VersionedStore::fetch_body_at)).
    Original,
    /// The target's current body.
    Current,
}

/// Where a comment's anchor sits in the target's *current* body.
///
/// Byte offsets into the current body (the one `show --format json`
/// returns as `body`), in the same units as [`ResolutionJson`]'s
/// `range_start`/`range_end`. Serialized as the `current` field of every
/// resolution; a client slices the current body with it instead of
/// re-resolving the anchor itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct CurrentPlacementJson {
    /// Byte offset of the span start within the current body.
    pub range_start: usize,
    /// Byte offset of the span end within the current body.
    pub range_end: usize,
}

impl From<std::ops::Range<usize>> for CurrentPlacementJson {
    fn from(range: std::ops::Range<usize>) -> Self {
        Self {
            range_start: range.start,
            range_end: range.end,
        }
    }
}

/// A comment anchor's resolution outcome, for JSON output.
///
/// Every variant carries `current` — the anchor's placement in the
/// target's current body ([`CurrentPlacementJson`]), always serialized so a
/// client does one null check regardless of `state`. It is `null` when the
/// anchor does not resolve in the current body: the target was deleted or
/// renamed, the span and its context are gone, the comment is
/// whole-document, the anchor is unresolved, a line-range anchor's lines
/// changed (line anchors are never remapped), or the comment belongs to a
/// `change/<sha>` review (its anchors index source-repo content, not a
/// document body).
///
/// Tagged on `state`:
///
/// - `resolved` — the anchor located its span; `quote` is the text at the
///   span and `body` says which version of the document
///   (`original`/`current`) the byte range indexes.
/// - `drifted` — the anchor resolved in the body the reviewer saw, but the
///   current body no longer matches. `quote` is the text the reviewer saw;
///   `body` is always `original` (the range indexes the `created_commit`
///   body, never the current one).
/// - `unresolved` — the span could not be located in any available body (or
///   the comment has no anchor).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "kebab-case")]
pub enum ResolutionJson {
    /// The anchor resolved and still matches.
    Resolved {
        /// The text at the resolved range.
        quote: String,
        /// Byte offset of the span start within the indexed body.
        range_start: usize,
        /// Byte offset of the span end within the indexed body.
        range_end: usize,
        /// Which body the range indexes.
        body: ResolvedBodyJson,
        /// The anchor's placement in the current body, or `null` (see
        /// [`ResolutionJson`]).
        current: Option<CurrentPlacementJson>,
    },
    /// The anchor resolved in the reviewer's body but the current body has
    /// drifted from it.
    Drifted {
        /// The text the reviewer saw (from the `created_commit` body).
        quote: String,
        /// Byte offset of the span start within the *original* body.
        range_start: usize,
        /// Byte offset of the span end within the *original* body.
        range_end: usize,
        /// Which body the range indexes — always
        /// [`ResolvedBodyJson::Original`] for drifted anchors.
        body: ResolvedBodyJson,
        /// The anchor's placement in the current body, or `null` (see
        /// [`ResolutionJson`]).
        current: Option<CurrentPlacementJson>,
    },
    /// The anchor (or a whole-document comment) has no locatable span.
    Unresolved {
        /// Always `null` for an unresolved anchor; present so every
        /// resolution carries the field.
        current: Option<CurrentPlacementJson>,
    },
}

/// A single review comment with its anchor and resolution state.
#[derive(Debug, Clone, Serialize)]
pub struct ReviewCommentJson {
    /// Ordinal identifier, unique within the review.
    pub id: u32,
    /// Document scope (roadmap reviews only), if the comment points at one
    /// of the roadmap's phases.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub doc: Option<CommentDoc>,
    /// Resolution status of the comment.
    pub status: ReviewCommentStatus,
    /// Whether `status` is terminal (`addressed` or `wont-fix`), from
    /// [`ReviewCommentStatus::is_terminal`] — so a client never hard-codes
    /// which statuses close a comment.
    pub closed: bool,
    /// Commit SHA recorded when the comment was addressed, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub applied_commit: Option<String>,
    /// The repository `applied_commit` lives in (`source` or `plan`),
    /// present whenever `applied_commit` is. A record written before the
    /// repository was stored reports the one its review's target kind
    /// implies (see
    /// [`ReviewComment::effective_applied_commit_repo`](crate::model::ReviewComment::effective_applied_commit_repo)).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub applied_commit_repo: Option<CommitRepo>,
    /// `applied_commit` as an `rdm:src@<sha>` commit link, derived on read
    /// (see [`Review::commit_refs`](crate::model::Review::commit_refs)), when
    /// `applied_commit_repo` is `source` — on a review of any kind. Absent
    /// when it is `plan` (there is no link form for a plan-repo commit) and
    /// for a legacy `applied_commit` that is not commit-shaped.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub applied_commit_link: Option<String>,
    /// The stored anchor (tagged on `anchor_type`), if the comment is
    /// anchored.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub anchor: Option<Anchor>,
    /// Why an anchorless comment has no anchor: the stored
    /// [`AnchorState`](rdm_core::model::AnchorState) value (`whole-document`
    /// for a deliberate whole-document comment, otherwise the degradation
    /// reason), or the literal `"not-recorded"` when the review predates the
    /// field. Always present on an anchorless comment; absent on an anchored
    /// one, whose anchor is authoritative.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub anchor_state: Option<String>,
    /// The repo-relative source path an anchorless `change/` review comment
    /// was about, as stored. Absent when none was recorded.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub intended_path: Option<String>,
    /// The plan-repo document an anchorless `change/` review comment is
    /// about, as the canonical `rdm:<kind>/<id>` URI. Absent when none was
    /// recorded; when present, [`Self::target`] links the same document at
    /// the `plan-item` level.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub document: Option<String>,
    /// Whether the comment holds the reviewed change back until a later
    /// review checks it again. Absent when it does not.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub gating: bool,
    /// The comment text (Markdown).
    pub body: String,
    /// Agent reply note, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reply: Option<String>,
    /// Where the anchor currently resolves (see [`ResolutionJson`]).
    pub resolution: ResolutionJson,
    /// For a `change/<sha>` review's anchored comment: the head-pinned
    /// `rdm:src/<path>@<head>#L<start>[-L<end>]` permalink, exactly as
    /// [`rdm_kernel::link::parse_in`] accepts it. Absent on every other comment, and
    /// on a comment whose anchor is not (or no longer) eligible to anchor at
    /// all (see [`Self::unresolved_reason`]). For every comment's link,
    /// including whole-document and degraded ones, see [`Self::target`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_link: Option<String>,
    /// Why a `change/<sha>` review's anchor cannot resolve, when the reason
    /// is more specific than "drifted" or "not found" — currently, a stored
    /// [`Anchor::FileQuote`](crate::model::Anchor::FileQuote) whose path
    /// names a directory or a submodule rather than a file at the review's
    /// head. Absent whenever there is nothing more specific to say (Unlike
    /// [`ReviewJson::source_verification_skipped`], this is per-comment: it
    /// explains why *this* anchor itself is invalid, not why verification
    /// could not run at all).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unresolved_reason: Option<String>,
    /// The comment's coarsest true target — present on **every** comment of
    /// every review kind, so a deliberate whole-document comment and a lost
    /// anchor differ by [`CommentTargetJson::reason`], never by a null.
    pub target: CommentTargetJson,
}

/// A review comment's coarsest true target, in JSON — the per-comment link
/// every review comment carries (see [`crate::comment_target`]).
///
/// Its fields use `rdm backlinks`' vocabulary (`rdm_ext_links::json::CodeAnnotationJson`), so
/// one reader handles both.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CommentTargetJson {
    /// The target as an `rdm:` link: `rdm:src/<path>@<head>#L…` (range),
    /// `rdm:src/<path>@<head>` (file), `rdm:src@<head>` (commit), or the
    /// plan item's `rdm:<kind>/…` URI. Always present.
    pub link: String,
    /// `range`, `file`, `commit` or `plan-item`. Always present.
    /// `plan-item` is the level of every comment of a plan-document review,
    /// and of a `change/` review comment about a plan-repo document (its
    /// stored `document`).
    pub level: &'static str,
    /// Why the target is coarser than an intact anchor: the stored
    /// `anchor_state` (e.g. `whole-document`, `outside-hunk`,
    /// `path-missing`), `not-recorded`, or `ineligible`. Absent when intact.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// The read-time ineligibility note. Only with `reason: "ineligible"`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason_note: Option<String>,
    /// Whether the rung was chosen fail-open because the source repository
    /// could not say whether its path exists at the head. Always present.
    pub unverified: bool,
}

/// Builds a [`CommentTargetJson`] from a
/// [`CommentTarget`](rdm_core::kind_links::CommentTarget).
///
/// ```
/// use rdm_core::kind_links::{CommentTarget, TargetLevel, TargetReason};
/// use rdm_ext_reviews::json::comment_target_to_json;
/// use rdm_kernel::link::Link;
/// use rdm_core::model::AnchorState;
///
/// let target = CommentTarget {
///     link: Link::Commit { rev: "a".repeat(40) },
///     level: TargetLevel::Commit,
///     reason: Some(TargetReason::Stored(AnchorState::WholeDocument)),
///     unverified: false,
/// };
/// let json = comment_target_to_json(&target);
/// assert_eq!(json.level, "commit");
/// assert_eq!(json.reason.as_deref(), Some("whole-document"));
/// ```
#[must_use]
pub fn comment_target_to_json(target: &rdm_core::kind_links::CommentTarget) -> CommentTargetJson {
    let (reason, reason_note) = target_reason_json(target.reason.as_ref());
    CommentTargetJson {
        link: target.link.to_string(),
        level: target.level.as_str(),
        reason,
        reason_note,
        unverified: target.unverified,
    }
}

/// A review target in JSON: the stored target's fields (tagged on `kind`)
/// plus its canonical reference string and, for an item target, the item
/// reference.
///
/// `ref` is [`ReviewTarget::label`] — the `--on` grammar (`roadmap/<slug>`,
/// `phase/<roadmap>/<stem>`, `task/<slug>`, `plan/<slug>`,
/// `change/<head>`) — so a client passes it straight back to `rdm review
/// start --on` / `review list --on` without rebuilding it.
///
/// ```
/// use rdm_core::item_ref::ItemRef;
/// use rdm_ext_reviews::json::ReviewTargetJson;
/// use rdm_core::model::ReviewTarget;
///
/// let json = ReviewTargetJson::from(ReviewTarget::Item(ItemRef::Task { slug: "fix".into() }));
/// let value = serde_json::to_value(&json).unwrap();
/// assert_eq!(value["kind"], "task");
/// assert_eq!(value["slug"], "fix");
/// assert_eq!(value["ref"], "task/fix");
/// assert_eq!(value["item_ref"], "task/fix");
///
/// let plan = ReviewTargetJson::from(ReviewTarget::Item(ItemRef::Plan { slug: "p".into() }));
/// let value = serde_json::to_value(&plan).unwrap();
/// assert!(value.get("item_ref").is_none());
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReviewTargetJson {
    /// The stored target, flattened into this object.
    #[serde(flatten)]
    pub target: ReviewTarget,
    /// The target's canonical reference string ([`ReviewTarget::label`]).
    #[serde(rename = "ref")]
    pub reference: String,
    /// The target's item reference ([`ReviewTarget::item_ref`]) — the
    /// grammar item JSON's own `ref` carries (`<roadmap>`,
    /// `<roadmap>/<stem>`, `task/<slug>`). Omitted for plan and change
    /// targets, which are not items.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item_ref: Option<String>,
}

impl From<ReviewTarget> for ReviewTargetJson {
    fn from(target: ReviewTarget) -> Self {
        let reference = target.label();
        let item_ref = target.item_ref();
        Self {
            target,
            reference,
            item_ref,
        }
    }
}

/// Full review detail: metadata, summary body, and every comment with its
/// anchor and resolution — everything an agent needs in one call.
#[derive(Debug, Clone, Serialize)]
pub struct ReviewJson {
    /// Review id (also the file stem under `reviews/`).
    pub id: String,
    /// Who authored the review.
    pub author: String,
    /// The plan item under review (tagged on `kind`), with its canonical
    /// `ref` string.
    pub target: ReviewTargetJson,
    /// For a `change/<sha>` review: the target's `head` as an
    /// `rdm:src@<sha>` commit link, exactly as [`rdm_kernel::link::parse_in`]
    /// accepts it. Derived on read from the stored SHA (see
    /// [`Review::commit_refs`](crate::model::Review::commit_refs)); absent on every other
    /// review kind.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub head_link: Option<String>,
    /// For a `change/<sha>` review with a recorded `base`: that base as an
    /// `rdm:src@<sha>` commit link. Absent otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base_link: Option<String>,
    /// Lifecycle state.
    pub state: ReviewState,
    /// Verdict stamped on submit; absent on drafts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub verdict: Option<Verdict>,
    /// When the review was started.
    pub created: Timestamp,
    /// When the review was submitted; absent on drafts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub submitted: Option<Timestamp>,
    /// Plan-repo HEAD when the review started, if recorded.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created_commit: Option<String>,
    /// The implementation plan a reviewed change implements, as the
    /// canonical `rdm:plan/<slug>` URI, or the roadmap whose rebased commits
    /// it reviews, as `rdm:roadmap/<slug>`. Absent on every other review kind.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub implements: Option<String>,
    /// Source-repository branch the reviewed change was on, if recorded.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub change_branch: Option<String>,
    /// Id of the change review this one follows, when it is a follow-up. A
    /// follow-up covers the commits from that review's head — reported here
    /// as `target.base` and `base_link` — to its own head. Absent on a
    /// review that follows nothing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub follows: Option<String>,
    /// The gating comments of earlier reviews this follow-up checked again,
    /// each as `rdm:review/<id>#c<n>`. Absent when there is none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rechecked: Vec<String>,
    /// The project guidance the review was judged by. Absent when none was
    /// recorded.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub guidance: Option<ReviewGuidance>,
    /// Why source-repository anchor verification was skipped, when it was
    /// (no checkout reachable, no resolvable HEAD, a build without git).
    /// Absent when resolution really ran — the same degrade-with-a-reason
    /// contract as `link check`'s `path_verification_skipped`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_verification_skipped: Option<String>,
    /// How many comments lost their anchor
    /// ([`Review::degraded_anchor_count`]): anchorless comments whose stored
    /// `anchor_state` is anything but `whole-document`. Always present, `0`
    /// when none did.
    pub anchors_degraded: usize,
    /// The overall review summary (Markdown body).
    pub body: String,
    /// The inline comments with their resolution states.
    pub comments: Vec<ReviewCommentJson>,
}

impl ReviewJson {
    /// Attaches the "source verification skipped" note.
    ///
    /// A builder rather than a [`review_to_json`] parameter so every
    /// existing caller stays untouched and a review with nothing skipped
    /// keeps the exact bytes it had — the same pattern the tasks
    /// extension's `rdm_ext_tasks::json::TaskJson::with_plans` uses.
    #[must_use]
    pub fn with_source_note(mut self, note: Option<String>) -> Self {
        self.source_verification_skipped = note;
        self
    }
}

/// Maps one [`ResolvedComment`] into its JSON shape.
fn resolution_to_json(resolved: &ResolvedComment) -> ResolutionJson {
    let current = resolved
        .resolution
        .current_range()
        .map(CurrentPlacementJson::from);
    match (&resolved.resolution, &resolved.quote) {
        (Resolution::Original { range, drifted, .. }, Some(quote)) => {
            if *drifted {
                ResolutionJson::Drifted {
                    quote: quote.clone(),
                    range_start: range.start,
                    range_end: range.end,
                    body: ResolvedBodyJson::Original,
                    current,
                }
            } else {
                ResolutionJson::Resolved {
                    quote: quote.clone(),
                    range_start: range.start,
                    range_end: range.end,
                    body: ResolvedBodyJson::Original,
                    current,
                }
            }
        }
        (Resolution::Current { range }, Some(quote)) => ResolutionJson::Resolved {
            quote: quote.clone(),
            range_start: range.start,
            range_end: range.end,
            body: ResolvedBodyJson::Current,
            current,
        },
        _ => ResolutionJson::Unresolved { current: None },
    }
}

/// A comment's `anchor_state` as review JSON reports it: `None` for an
/// anchored comment, otherwise the stored value or
/// [`ANCHOR_STATE_NOT_RECORDED`].
fn comment_anchor_state(comment: &ReviewComment) -> Option<String> {
    if comment.anchor.is_some() {
        return None;
    }
    Some(comment.anchor_state.as_ref().map_or_else(
        || ANCHOR_STATE_NOT_RECORDED.to_string(),
        |s| s.as_str().to_string(),
    ))
}

/// The one machine-readable line `rdm review comment --on-anchor-failure
/// whole-document` prints on stdout: which comment was added and whether it
/// kept its anchor.
///
/// Built only from stored values, so the refusal text (which may echo a
/// caller-supplied quote) never appears in it.
#[derive(Debug, Clone, Serialize)]
pub struct CommentAddedJson {
    /// Id of the review the comment was added to.
    pub review_id: String,
    /// Id of the comment just added.
    pub comment_id: u32,
    /// Whether the comment was stored with an anchor.
    pub anchored: bool,
    /// The stored anchor state of an anchorless comment; absent when
    /// anchored.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub anchor_state: Option<AnchorState>,
    /// The stored intended path, when one was recorded.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub intended_path: Option<String>,
}

/// Builds the [`CommentAddedJson`] line for comment `comment_id` of `doc`.
///
/// A comment id not present in `doc` reports `anchored: false` with no
/// state — callers pass the id they just added.
#[must_use]
pub fn comment_added_to_json(
    review_id: &str,
    doc: &Document<Review>,
    comment_id: u32,
) -> CommentAddedJson {
    let comment = doc.frontmatter.comments.iter().find(|c| c.id == comment_id);
    CommentAddedJson {
        review_id: review_id.to_string(),
        comment_id,
        anchored: comment.is_some_and(|c| c.anchor.is_some()),
        anchor_state: comment.and_then(|c| c.anchor_state.clone()),
        intended_path: comment.and_then(|c| c.intended_path.clone()),
    }
}

/// Build a [`ReviewJson`] from a review document and its comments'
/// pre-computed resolutions.
///
/// A pure mapper, like every other `*_to_json` here: the caller performs the
/// single resolution pass (one
/// [`resolve_comment`](crate::anchor::resolve_comment) per comment, in
/// comment order) and feeds the same `resolutions` slice to the JSON, human,
/// and markdown renderers. `resolutions` is parallel to
/// `doc.frontmatter.comments`; a comment without a corresponding entry
/// renders as unresolved.
///
/// `comment_notes` is likewise parallel to `doc.frontmatter.comments`: a
/// per-comment ineligibility explanation (from
/// [`crate::change::change_anchor_ineligibility`]), non-empty only for a
/// `change/<sha>` review. A shorter or empty slice — every non-change caller
/// passes `&[]` — degrades every comment to `None`. A comment with a note
/// emits no `source_link`: an anchor that cannot even name a valid object
/// has no line to permalink to.
///
/// `targets` is parallel to `doc.frontmatter.comments` too — each comment's
/// coarsest true target, from
/// [`crate::ops::resolve_review`] — and becomes every comment's
/// `target`. A comment with no entry (a shorter slice) gets its no-source
/// target (unverified where existence would have been checked), so a
/// mis-sized slice still yields a link and the mapper stays I/O-free.
///
/// A `change/<sha>` review also carries `head_link` and `base_link`, and a
/// comment of any review whose applied commit lives in the source repository
/// carries `applied_commit_link` — all taken from one
/// [`Review::commit_refs`](crate::model::Review::commit_refs) call, so the rules for which
/// stored values become links live in one place.
pub fn review_to_json(
    id: &str,
    doc: &Document<Review>,
    resolutions: &[ResolvedComment],
    comment_notes: &[Option<String>],
    targets: &[rdm_core::kind_links::CommentTarget],
) -> ReviewJson {
    let fm = &doc.frontmatter;
    // Only computed when a comment lacks a supplied target.
    let fallback_targets = if targets.len() < fm.comments.len() {
        crate::comment_target::comment_targets(None::<&rdm_kernel::source::MemorySourceRepo>, fm)
    } else {
        Vec::new()
    };
    let unresolved = ResolvedComment {
        resolution: Resolution::Unresolved,
        quote: None,
    };
    // Permalinks are head-pinned, so they only exist for a change target.
    let change_head = match &fm.target {
        ReviewTarget::Change { head, .. } => Some(head.as_str()),
        _ => None,
    };
    let commit_refs = fm.commit_refs();
    let commit_link = |comment: Option<u32>, field: &str| {
        commit_refs
            .iter()
            .find(|r| r.comment == comment && r.field == field)
            .map(|r| r.link().to_string())
    };
    ReviewJson {
        id: id.to_string(),
        author: fm.author.clone(),
        target: fm.target.clone().into(),
        head_link: commit_link(None, "head"),
        base_link: commit_link(None, "base"),
        state: fm.state,
        verdict: fm.verdict,
        created: fm.created,
        submitted: fm.submitted,
        created_commit: fm.created_commit.clone(),
        implements: fm.implements.as_ref().map(|r| format!("rdm:{}", r.label())),
        change_branch: fm.change_branch.clone(),
        follows: fm.follows.clone(),
        rechecked: fm.rechecked.clone(),
        guidance: fm.guidance.clone(),
        source_verification_skipped: None,
        anchors_degraded: fm.degraded_anchor_count(),
        body: doc.body.clone(),
        comments: fm
            .comments
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let note = comment_notes.get(i).cloned().flatten();
                ReviewCommentJson {
                    id: c.id,
                    doc: c.doc.clone(),
                    status: c.status,
                    closed: c.status.is_terminal(),
                    applied_commit: c.applied_commit.clone(),
                    applied_commit_repo: c.effective_applied_commit_repo(&fm.target),
                    applied_commit_link: commit_link(Some(c.id), "applied_commit"),
                    anchor: c.anchor.clone(),
                    anchor_state: comment_anchor_state(c),
                    intended_path: c.intended_path.clone(),
                    document: c.document.as_ref().map(|d| format!("rdm:{}", d.label())),
                    gating: c.gating,
                    body: c.body.clone(),
                    reply: c.reply.clone(),
                    resolution: resolution_to_json(resolutions.get(i).unwrap_or(&unresolved)),
                    source_link: if note.is_some() {
                        None
                    } else {
                        change_head.and_then(|head| {
                            c.anchor
                                .as_ref()
                                .and_then(|a| crate::change::permalink_for(head, a))
                                .map(|link| link.to_string())
                        })
                    },
                    unresolved_reason: note,
                    target: comment_target_to_json(
                        targets.get(i).unwrap_or_else(|| &fallback_targets[i]),
                    ),
                }
            })
            .collect(),
    }
}

/// The JSON `review show` and `review list` print for one review: the
/// review with the resolutions, notes and targets of
/// [`crate::ops::read_review`], and its source note.
#[must_use]
pub fn review_reading_to_json(
    review_id: &str,
    doc: &Document<Review>,
    reading: crate::ops::ReviewResolution,
) -> ReviewJson {
    review_to_json(
        review_id,
        doc,
        &reading.resolutions,
        &reading.comment_notes,
        &reading.targets,
    )
    .with_source_note(reading.source_note)
}

/// One review as another extension reads it (`review.records`): what its
/// document records, without resolving any anchor.
///
/// `target` is [`ReviewTarget`]'s stored mapping and `implements`
/// [`ItemRef`](rdm_core::item_ref::ItemRef)'s tagged mapping, so a reader
/// deserialises both with their plain derives. Without bodies, `body` is
/// empty and `comments` lists none.
#[derive(Debug, Clone, Serialize)]
pub struct ReviewRecordJson {
    /// The review's id.
    pub id: String,
    /// Who authored it.
    pub author: String,
    /// What it reviews.
    pub target: ReviewTarget,
    /// Its lifecycle state.
    pub state: ReviewState,
    /// Its verdict, once submitted.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub verdict: Option<Verdict>,
    /// When it was submitted.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub submitted: Option<Timestamp>,
    /// The plan a `change/` review's change implements, or the roadmap whose
    /// rebased commits it reviews.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub implements: Option<rdm_core::item_ref::ItemRef>,
    /// The id of the change review this one follows.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub follows: Option<String>,
    /// The ids of its gating comments, listed without bodies too. Absent
    /// when there is none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub gating: Vec<u32>,
    /// The gating comments of earlier reviews it checked again, each as
    /// `rdm:review/<id>#c<n>`. Absent when there is none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rechecked: Vec<String>,
    /// The project guidance it was judged by.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub guidance: Option<ReviewGuidance>,
    /// Its summary body.
    pub body: String,
    /// Each comment's body, in comment order.
    pub comments: Vec<String>,
}

/// The record of review `id`; with `with_bodies` false, its body is empty
/// and its comments are not listed.
#[must_use]
pub fn review_record_to_json(
    id: &str,
    doc: &Document<Review>,
    with_bodies: bool,
) -> ReviewRecordJson {
    let fm = &doc.frontmatter;
    ReviewRecordJson {
        id: id.to_string(),
        author: fm.author.clone(),
        target: fm.target.clone(),
        state: fm.state,
        verdict: fm.verdict,
        submitted: fm.submitted,
        implements: fm.implements.clone(),
        follows: fm.follows.clone(),
        gating: fm
            .comments
            .iter()
            .filter(|c| c.gating)
            .map(|c| c.id)
            .collect(),
        rechecked: fm.rechecked.clone(),
        guidance: fm.guidance.clone(),
        body: if with_bodies {
            doc.body.clone()
        } else {
            String::new()
        },
        comments: if with_bodies {
            fm.comments.iter().map(|c| c.body.clone()).collect()
        } else {
            Vec::new()
        },
    }
}

/// One finding settled on an item, as `rdm review settled --format json`
/// prints it.
#[derive(Debug, Clone, Serialize)]
pub struct SettledCommentJson {
    /// The comment's link: `rdm:review/<id>#c<n>`.
    pub comment: String,
    /// The change its review reviewed: `change/<sha>`.
    pub change: String,
    /// The comment's text; absent when bodies were not asked for.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    /// The reply that settled it; absent when bodies were not asked for.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reply: Option<String>,
}

/// The link of comment `comment` of review `review`.
fn comment_link(review: &str, comment: u32) -> String {
    format!("rdm:review/{review}#c{comment}")
}

/// `settled` as JSON; with `with_bodies` false, without its body and reply.
#[must_use]
pub fn settled_comment_to_json(
    settled: crate::ops::SettledComment,
    with_bodies: bool,
) -> SettledCommentJson {
    SettledCommentJson {
        comment: comment_link(&settled.review, settled.comment),
        change: format!("change/{}", settled.head),
        body: with_bodies.then_some(settled.body),
        reply: settled.reply.filter(|_| with_bodies),
    }
}

/// One comment that held an item's change back, as `rdm review gating
/// --format json` prints it.
#[derive(Debug, Clone, Serialize)]
pub struct GatingCommentJson {
    /// The comment's link: `rdm:review/<id>#c<n>`.
    pub comment: String,
    /// The change its review reviewed: `change/<sha>`.
    pub change: String,
    /// The comment's resolution status.
    pub status: ReviewCommentStatus,
    /// The comment's text; absent when bodies were not asked for.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    /// The reply it was resolved with; absent when it has none, and when
    /// bodies were not asked for.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reply: Option<String>,
}

/// `gating` as JSON; with `with_bodies` false, without its body and reply.
#[must_use]
pub fn gating_comment_to_json(
    gating: crate::ops::GatingComment,
    with_bodies: bool,
) -> GatingCommentJson {
    GatingCommentJson {
        comment: comment_link(&gating.review, gating.comment),
        change: format!("change/{}", gating.head),
        status: gating.status,
        body: with_bodies.then_some(gating.body),
        reply: gating.reply.filter(|_| with_bodies),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rdm_core::item_ref::ItemRef;

    use crate::model::{ReviewComment, ReviewState};

    fn make_review_doc() -> Document<Review> {
        Document {
            frontmatter: Review {
                id: "2026-07-01-1430-a1b2".to_string(),
                author: "ed".to_string(),
                target: ReviewTarget::Item(ItemRef::Task {
                    slug: "fix-login".to_string(),
                }),
                state: ReviewState::Submitted,
                verdict: Some(Verdict::RequestChanges),
                created: "2026-07-01T14:30:00Z".parse().unwrap(),
                submitted: Some("2026-07-01T14:55:00Z".parse().unwrap()),
                created_commit: Some("abc123".to_string()),
                comments: vec![ReviewComment {
                    anchor_state: None,
                    intended_path: None,
                    document: None,
                    gating: false,
                    id: 1,
                    doc: None,
                    status: ReviewCommentStatus::Open,
                    applied_commit: None,
                    applied_commit_repo: None,
                    anchor: Some(Anchor::TextQuote {
                        quote: "the span".to_string(),
                        prefix: "before ".to_string(),
                        suffix: " after".to_string(),
                    }),
                    body: "Tighten this.".to_string(),
                    reply: None,
                }],
                implements: None,
                change_branch: None,
                follows: None,
                rechecked: Vec::new(),
                guidance: None,
            },
            body: "Overall summary.".to_string(),
            unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
        }
    }

    #[test]
    fn review_json_includes_metadata_anchor_and_resolution() {
        let doc = make_review_doc();
        let resolutions = vec![ResolvedComment {
            resolution: Resolution::Original {
                range: 7..15,
                drifted: false,
                current: Some(3..11),
            },
            quote: Some("the span".to_string()),
        }];
        let json = review_to_json("2026-07-01-1430-a1b2", &doc, &resolutions, &[], &[]);
        let v: serde_json::Value = serde_json::to_value(&json).unwrap();
        assert_eq!(v["id"], "2026-07-01-1430-a1b2");
        assert_eq!(v["target"]["kind"], "task");
        assert_eq!(v["target"]["slug"], "fix-login");
        assert_eq!(v["target"]["ref"], "task/fix-login");
        assert_eq!(v["state"], "submitted");
        assert_eq!(v["verdict"], "request-changes");
        assert_eq!(v["created_commit"], "abc123");
        assert_eq!(v["body"], "Overall summary.");
        let c = &v["comments"][0];
        assert_eq!(c["id"], 1);
        assert_eq!(c["status"], "open");
        assert_eq!(c["anchor"]["anchor_type"], "text-quote");
        assert_eq!(c["anchor"]["quote"], "the span");
        assert_eq!(c["anchor"]["prefix"], "before ");
        assert_eq!(c["resolution"]["state"], "resolved");
        assert_eq!(c["resolution"]["quote"], "the span");
        assert_eq!(c["resolution"]["range_start"], 7);
        assert_eq!(c["resolution"]["range_end"], 15);
        assert_eq!(c["resolution"]["body"], "original");
        assert_eq!(c["resolution"]["current"]["range_start"], 3);
        assert_eq!(c["resolution"]["current"]["range_end"], 11);
    }

    /// A time keeps its trailing zeros in JSON, as it does in the file.
    #[test]
    fn review_json_writes_each_time_with_every_digit_it_had() {
        let mut doc = make_review_doc();
        doc.frontmatter.created = "2026-07-01T14:30:05.120Z".parse().unwrap();
        doc.frontmatter.submitted = Some("2026-07-01T14:55:05.123400Z".parse().unwrap());
        let v = serde_json::to_value(review_to_json("id", &doc, &[], &[], &[])).unwrap();
        assert_eq!(v["created"], "2026-07-01T14:30:05.120Z");
        assert_eq!(v["submitted"], "2026-07-01T14:55:05.123400Z");
    }

    #[test]
    fn review_json_reports_follows_only_on_a_follow_up() {
        let mut doc = make_review_doc();
        let plain = serde_json::to_value(review_to_json("id", &doc, &[], &[], &[])).unwrap();
        assert!(
            plain.get("follows").is_none(),
            "a review that follows nothing carries no `follows` key: {plain}"
        );

        doc.frontmatter.target = ReviewTarget::Change {
            head: "b".repeat(40),
            base: Some("a".repeat(40)),
        };
        doc.frontmatter.follows = Some("2026-06-30-0900-c3d4".to_string());
        let follow_up = serde_json::to_value(review_to_json("id", &doc, &[], &[], &[])).unwrap();
        assert_eq!(follow_up["follows"], "2026-06-30-0900-c3d4");
        // The base it covers from is the ordinary target base.
        assert_eq!(follow_up["target"]["base"], "a".repeat(40));
    }

    #[test]
    fn review_json_drifted_resolution_marks_original_body() {
        let doc = make_review_doc();
        let resolutions = vec![ResolvedComment {
            resolution: Resolution::Original {
                range: 7..15,
                drifted: true,
                current: None,
            },
            quote: Some("the span".to_string()),
        }];
        let json = review_to_json("id", &doc, &resolutions, &[], &[]);
        let v: serde_json::Value = serde_json::to_value(&json).unwrap();
        let r = &v["comments"][0]["resolution"];
        assert_eq!(r["state"], "drifted");
        assert_eq!(r["quote"], "the span");
        // Drifted ranges always index the created_commit body — spelled out.
        assert_eq!(r["body"], "original");
        assert!(r["current"].is_null());
    }

    #[test]
    fn review_json_current_resolution_marks_current_body() {
        let doc = make_review_doc();
        let resolutions = vec![ResolvedComment {
            resolution: Resolution::Current { range: 3..11 },
            quote: Some("the span".to_string()),
        }];
        let json = review_to_json("id", &doc, &resolutions, &[], &[]);
        let v: serde_json::Value = serde_json::to_value(&json).unwrap();
        let r = &v["comments"][0]["resolution"];
        assert_eq!(r["state"], "resolved");
        assert_eq!(r["body"], "current");
        // A current-body resolution's range is its current placement.
        assert_eq!(r["current"]["range_start"], 3);
        assert_eq!(r["current"]["range_end"], 11);
    }

    #[test]
    fn review_json_missing_resolution_defaults_to_unresolved() {
        let doc = make_review_doc();
        let json = review_to_json("id", &doc, &[], &[], &[]);
        let v: serde_json::Value = serde_json::to_value(&json).unwrap();
        let r = &v["comments"][0]["resolution"];
        assert_eq!(r["state"], "unresolved");
        assert!(r.get("quote").is_none());
        // Always present, null for an unresolved anchor.
        assert!(r.get("current").is_some_and(serde_json::Value::is_null));
    }

    #[test]
    fn review_json_draft_omits_absent_optionals() {
        let mut doc = make_review_doc();
        doc.frontmatter.state = ReviewState::Draft;
        doc.frontmatter.verdict = None;
        doc.frontmatter.submitted = None;
        doc.frontmatter.created_commit = None;
        doc.frontmatter.comments.clear();
        let json = review_to_json("id", &doc, &[], &[], &[]);
        let v: serde_json::Value = serde_json::to_value(&json).unwrap();
        assert!(v.get("verdict").is_none());
        assert!(v.get("submitted").is_none());
        assert!(v.get("created_commit").is_none());
        assert_eq!(v["state"], "draft");
    }

    #[test]
    fn review_json_reports_a_comment_document_and_its_plan_item_target() {
        let mut doc = make_review_doc();
        doc.frontmatter.target = ReviewTarget::Change {
            head: "a".repeat(40),
            base: Some("b".repeat(40)),
        };
        let comment = &mut doc.frontmatter.comments[0];
        comment.anchor = None;
        comment.anchor_state = Some(rdm_core::model::AnchorState::WholeDocument);
        comment.document = Some(ItemRef::Phase {
            roadmap: "auth".to_string(),
            stem: "phase-2-login".to_string(),
        });
        let json = review_to_json("id", &doc, &[], &[], &[]);
        let v: serde_json::Value = serde_json::to_value(&json).unwrap();
        let c = &v["comments"][0];
        assert_eq!(c["document"], "rdm:phase/auth/phase-2-login");
        assert_eq!(c["target"]["level"], "plan-item");
        assert_eq!(c["target"]["link"], "rdm:phase/auth/phase-2-login");
        assert_eq!(c["target"]["reason"], "whole-document");
        assert_eq!(c["target"]["unverified"], false);
        assert_eq!(c["anchor_state"], "whole-document");
        assert_eq!(v["anchors_degraded"], 0);
    }

    #[test]
    fn review_json_omits_document_when_none_is_stored() {
        let doc = make_review_doc();
        let json = review_to_json("id", &doc, &[], &[], &[]);
        let v: serde_json::Value = serde_json::to_value(&json).unwrap();
        assert!(v["comments"][0].get("document").is_none(), "{v}");
    }

    #[test]
    fn review_json_counts_degraded_anchors_at_the_review_level() {
        let mut doc = make_review_doc();
        // Always present, zero for a review whose anchors are intact.
        let json = review_to_json("id", &doc, &[], &[], &[]);
        let v: serde_json::Value = serde_json::to_value(&json).unwrap();
        assert_eq!(v["anchors_degraded"], 0);

        let mut degraded = doc.frontmatter.comments[0].clone();
        degraded.id = 2;
        degraded.anchor = None;
        degraded.anchor_state = Some(rdm_core::model::AnchorState::QuoteNotFound);
        let mut whole = degraded.clone();
        whole.id = 3;
        whole.anchor_state = Some(rdm_core::model::AnchorState::WholeDocument);
        doc.frontmatter.comments.push(degraded);
        doc.frontmatter.comments.push(whole);
        let json = review_to_json("id", &doc, &[], &[], &[]);
        let v: serde_json::Value = serde_json::to_value(&json).unwrap();
        assert_eq!(v["anchors_degraded"], 1);
    }

    /// A comment whose `comment_notes` entry is `Some` (a stored anchor
    /// naming a directory or submodule, per
    /// [`crate::change::change_anchor_ineligibility`]) must surface that
    /// reason and emit no `source_link` — even though a permalink could
    /// otherwise be built from the anchor's path and recorded line range.
    #[test]
    fn review_json_suppresses_the_permalink_and_names_the_reason_when_a_note_is_present() {
        let mut doc = make_review_doc();
        doc.frontmatter.target = ReviewTarget::Change {
            head: "a".repeat(40),
            base: Some("b".repeat(40)),
        };
        doc.frontmatter.comments[0].anchor = Some(Anchor::FileQuote {
            path: "sub".to_string(),
            quote: "a.txt".to_string(),
            occurrence: 1,
            start_line: 1,
            end_line: 1,
        });
        let resolutions = vec![ResolvedComment {
            resolution: Resolution::Unresolved,
            quote: None,
        }];
        let notes = vec![Some("'sub' is a directory, not a file".to_string())];
        let json = review_to_json("id", &doc, &resolutions, &notes, &[]);
        let v: serde_json::Value = serde_json::to_value(&json).unwrap();
        let c = &v["comments"][0];
        assert_eq!(c["unresolved_reason"], "'sub' is a directory, not a file");
        assert!(c.get("source_link").is_none(), "{c}");
    }

    /// The pre-existing behavior this suite must not regress: with no note
    /// (the common case — including a source repo that could not be reached
    /// at all, which is a *verification* skip, not an anchor defect), the
    /// permalink still renders from the anchor alone, independent of
    /// resolution state.
    #[test]
    fn review_json_still_emits_the_permalink_with_no_note_even_when_unresolved() {
        let mut doc = make_review_doc();
        doc.frontmatter.target = ReviewTarget::Change {
            head: "a".repeat(40),
            base: Some("b".repeat(40)),
        };
        doc.frontmatter.comments[0].anchor = Some(Anchor::FileQuote {
            path: "src/lib.rs".to_string(),
            quote: "fn touched".to_string(),
            occurrence: 1,
            start_line: 2,
            end_line: 2,
        });
        let resolutions = vec![ResolvedComment {
            resolution: Resolution::Unresolved,
            quote: None,
        }];
        let json = review_to_json("id", &doc, &resolutions, &[], &[]);
        let v: serde_json::Value = serde_json::to_value(&json).unwrap();
        let c = &v["comments"][0];
        assert!(c.get("unresolved_reason").is_none(), "{c}");
        assert_eq!(
            c["source_link"],
            format!("rdm:src/src/lib.rs@{}#L2", "a".repeat(40))
        );
    }

    #[test]
    fn review_json_emits_commit_links_for_a_change_review() {
        let mut doc = make_review_doc();
        doc.frontmatter.target = ReviewTarget::Change {
            head: "a".repeat(40),
            base: Some("b".repeat(40)),
        };
        doc.frontmatter.comments[0].status = ReviewCommentStatus::Addressed;
        doc.frontmatter.comments[0].applied_commit = Some("c".repeat(40));
        let v = serde_json::to_value(review_to_json("id", &doc, &[], &[], &[])).unwrap();
        assert_eq!(v["head_link"], format!("rdm:src@{}", "a".repeat(40)));
        assert_eq!(v["base_link"], format!("rdm:src@{}", "b".repeat(40)));
        // `ref` is head-only: `base` is provenance, not identity.
        assert_eq!(v["target"]["ref"], format!("change/{}", "a".repeat(40)));
        assert_eq!(v["target"]["base"], "b".repeat(40));
        let c = &v["comments"][0];
        assert_eq!(c["applied_commit"], "c".repeat(40));
        // No stored repository: a change review's record reads as `source`.
        assert_eq!(c["applied_commit_repo"], "source");
        assert_eq!(
            c["applied_commit_link"],
            format!("rdm:src@{}", "c".repeat(40))
        );
    }

    #[test]
    fn review_json_reports_a_plan_applied_commit_on_a_change_review_without_a_link() {
        let mut doc = make_review_doc();
        doc.frontmatter.target = ReviewTarget::Change {
            head: "a".repeat(40),
            base: None,
        };
        doc.frontmatter.comments[0].status = ReviewCommentStatus::Addressed;
        doc.frontmatter.comments[0].applied_commit = Some("c".repeat(40));
        doc.frontmatter.comments[0].applied_commit_repo = Some(CommitRepo::Plan);
        let v = serde_json::to_value(review_to_json("id", &doc, &[], &[], &[])).unwrap();
        let c = &v["comments"][0];
        assert_eq!(c["applied_commit"], "c".repeat(40));
        assert_eq!(c["applied_commit_repo"], "plan");
        assert!(c.get("applied_commit_link").is_none(), "{c}");
    }

    #[test]
    fn review_json_links_a_source_applied_commit_on_a_plan_document_review() {
        let mut doc = make_review_doc();
        doc.frontmatter.comments[0].status = ReviewCommentStatus::Addressed;
        doc.frontmatter.comments[0].applied_commit = Some("c".repeat(40));
        doc.frontmatter.comments[0].applied_commit_repo = Some(CommitRepo::Source);
        let v = serde_json::to_value(review_to_json("id", &doc, &[], &[], &[])).unwrap();
        let c = &v["comments"][0];
        assert_eq!(c["applied_commit_repo"], "source");
        assert_eq!(
            c["applied_commit_link"],
            format!("rdm:src@{}", "c".repeat(40))
        );
    }

    #[test]
    fn review_json_omits_the_repo_of_a_comment_with_no_applied_commit() {
        let doc = make_review_doc();
        let v = serde_json::to_value(review_to_json("id", &doc, &[], &[], &[])).unwrap();
        assert!(v["comments"][0].get("applied_commit_repo").is_none());
    }

    #[test]
    fn review_json_target_ref_for_a_phase() {
        let mut doc = make_review_doc();
        doc.frontmatter.target = ReviewTarget::Item(ItemRef::Phase {
            roadmap: "alpha".to_string(),
            stem: "phase-1-setup".to_string(),
        });
        let v = serde_json::to_value(review_to_json("id", &doc, &[], &[], &[])).unwrap();
        assert_eq!(v["target"]["kind"], "phase");
        assert_eq!(v["target"]["roadmap"], "alpha");
        assert_eq!(v["target"]["stem"], "phase-1-setup");
        assert_eq!(v["target"]["ref"], "phase/alpha/phase-1-setup");
    }

    #[test]
    fn review_json_comment_closed_follows_terminal_status() {
        let mut doc = make_review_doc();
        let template = doc.frontmatter.comments[0].clone();
        doc.frontmatter.comments = [
            ReviewCommentStatus::Open,
            ReviewCommentStatus::Addressed,
            ReviewCommentStatus::WontFix,
        ]
        .into_iter()
        .zip(1..)
        .map(|(status, id)| ReviewComment {
            id,
            status,
            ..template.clone()
        })
        .collect();
        let v = serde_json::to_value(review_to_json("id", &doc, &[], &[], &[])).unwrap();
        let closed: Vec<(&str, bool)> = v["comments"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| {
                (
                    c["status"].as_str().unwrap(),
                    c["closed"].as_bool().unwrap(),
                )
            })
            .collect();
        assert_eq!(
            closed,
            vec![("open", false), ("addressed", true), ("wont-fix", true)]
        );
    }

    #[test]
    fn review_json_emits_no_commit_links_for_a_plan_document_review() {
        let mut doc = make_review_doc();
        doc.frontmatter.comments[0].status = ReviewCommentStatus::Addressed;
        doc.frontmatter.comments[0].applied_commit = Some("c".repeat(40));
        let v = serde_json::to_value(review_to_json("id", &doc, &[], &[], &[])).unwrap();
        assert!(v.get("head_link").is_none(), "{v}");
        assert!(v.get("base_link").is_none(), "{v}");
        let c = &v["comments"][0];
        assert_eq!(c["applied_commit"], "c".repeat(40));
        // No stored repository: a plan-document record reads as `plan`.
        assert_eq!(c["applied_commit_repo"], "plan");
        assert!(c.get("applied_commit_link").is_none(), "{c}");
    }

    /// A change review with one whole-document comment and one `FileQuote`
    /// comment on `src/lib.rs`.
    fn change_review_doc() -> Document<Review> {
        let mut doc = make_review_doc();
        doc.frontmatter.target = ReviewTarget::Change {
            head: "a".repeat(40),
            base: Some("b".repeat(40)),
        };
        let mut whole = doc.frontmatter.comments[0].clone();
        whole.anchor = None;
        whole.anchor_state = Some(rdm_core::model::AnchorState::WholeDocument);
        let mut quoted = whole.clone();
        quoted.id = 2;
        quoted.anchor_state = None;
        quoted.anchor = Some(Anchor::FileQuote {
            path: "src/lib.rs".to_string(),
            quote: "fn touched".to_string(),
            occurrence: 1,
            start_line: 2,
            end_line: 2,
        });
        doc.frontmatter.comments = vec![whole, quoted];
        doc
    }

    #[test]
    fn review_json_maps_each_supplied_target_onto_its_comment() {
        use rdm_core::kind_links::{CommentTarget, TargetLevel, TargetReason};
        let doc = change_review_doc();
        let head = "a".repeat(40);
        let targets = vec![
            CommentTarget {
                link: rdm_kernel::link::Link::Commit { rev: head.clone() },
                level: TargetLevel::Commit,
                reason: Some(TargetReason::Stored(
                    rdm_core::model::AnchorState::WholeDocument,
                )),
                unverified: false,
            },
            CommentTarget {
                link: rdm_kernel::link::Link::Code {
                    path: "src/lib.rs".to_string(),
                    rev: Some(head.clone()),
                    fragment: Some(rdm_kernel::link::CodeFragment::Lines(2, None)),
                },
                level: TargetLevel::Range,
                reason: None,
                unverified: true,
            },
        ];
        let v = serde_json::to_value(review_to_json("id", &doc, &[], &[], &targets)).unwrap();
        let whole = &v["comments"][0];
        assert_eq!(
            whole["target"],
            serde_json::json!({
                "link": format!("rdm:src@{head}"),
                "level": "commit",
                "reason": "whole-document",
                "unverified": false,
            })
        );
        assert!(whole.get("source_link").is_none(), "{whole}");
        let quoted = &v["comments"][1];
        assert_eq!(
            quoted["target"],
            serde_json::json!({
                "link": format!("rdm:src/src/lib.rs@{head}#L2"),
                "level": "range",
                "unverified": true,
            })
        );
        assert_eq!(
            quoted["source_link"],
            format!("rdm:src/src/lib.rs@{head}#L2")
        );
    }

    #[test]
    fn review_json_spells_an_ineligible_target_with_its_note() {
        use rdm_core::kind_links::{CommentTarget, TargetLevel, TargetReason};
        let doc = make_review_doc();
        let targets = vec![CommentTarget {
            link: rdm_kernel::link::Link::Commit {
                rev: "a".repeat(40),
            },
            level: TargetLevel::Commit,
            reason: Some(TargetReason::Ineligible(
                "'sub' is a directory, not a file".to_string(),
            )),
            unverified: false,
        }];
        let v = serde_json::to_value(review_to_json("id", &doc, &[], &[], &targets)).unwrap();
        let t = &v["comments"][0]["target"];
        assert_eq!(t["reason"], "ineligible");
        assert_eq!(t["reason_note"], "'sub' is a directory, not a file");
    }

    #[test]
    fn review_json_gives_every_comment_a_target_even_with_no_targets_supplied() {
        let doc = change_review_doc();
        let expected: Vec<CommentTargetJson> = crate::comment_target::comment_targets(
            None::<&rdm_kernel::source::MemorySourceRepo>,
            &doc.frontmatter,
        )
        .iter()
        .map(comment_target_to_json)
        .collect();
        let json = review_to_json("id", &doc, &[], &[], &[]);
        let got: Vec<CommentTargetJson> = json.comments.iter().map(|c| c.target.clone()).collect();
        assert_eq!(got, expected);
        assert_eq!(got[0].level, "commit");
        assert_eq!(got[0].reason.as_deref(), Some("whole-document"));
        assert_eq!(got[1].level, "range");
        assert!(got[1].unverified);
        assert_eq!(
            json.comments[1].source_link.as_deref(),
            Some(got[1].link.as_str())
        );
    }
}
