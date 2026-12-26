//! Review-document operations: create, comment on, submit, transition,
//! list, and delete stored reviews, enforcing the review lifecycle
//! (`draft` → `submitted` → `addressed` | `dismissed`).
//!
//! Not to be confused with [`crate::pending`], which enumerates plan
//! items awaiting review (the needs-review queue). This module operates on
//! the [`Review`] documents stored under a project's `reviews/` directory.

use rdm_kernel::Timestamp;

use crate::anchor::LineRange;
use crate::error::{Error, Result};
use crate::model::{
    Anchor, CommentDoc, CommentDocKind, CommitRepo, Review, ReviewComment, ReviewCommentStatus,
    ReviewState, Verdict,
};
use rdm_core::document::Document;
use rdm_core::error::Error as CoreError;
use rdm_core::item_ref::ItemRef;
use rdm_core::model::{AnchorState, ParseError, ReviewGuidance, ReviewTarget, ReviewTargetKind};
use rdm_core::vocabulary::{ACTIVE, REVIEW};
use rdm_extkit::items::{Calls, PlanItems, is_absent, is_unoffered};
use rdm_kernel::link::Link;
use rdm_kernel::source::SourceRepo;
use rdm_kernel::store::{Store, VersionedStore};

/// The status an approved plan stores, as `plan.list` filters on it.
const APPROVED_PLAN: &str = "approved";

/// Parses a comment document reference (`phase/<stem-or-number>`) into a
/// [`CommentDoc`] scoped to `roadmap`.
///
/// The phase may be named by stem or number; a number, or a legacy
/// `phase-<n>-<slug>` stem, is resolved to its stem through the host's
/// `phase.get` ([`PlanItems::resolve_phase_stem`]), whoever serves phases,
/// and any other stem passes through unread, as does a legacy one naming
/// no phase. Scope validity (the phase belonging to the reviewed roadmap)
/// is enforced by [`add_comment`]/[`update_comment`], not here.
///
/// # Errors
///
/// Returns [`Error::InvalidCommentDocRef`] when `reference` is not of the
/// form `phase/<stem-or-number>`; for a phase number,
/// [`Error::RoadmapNotFound`] when `roadmap` does not exist,
/// [`Error::PhaseNotFound`] when no phase of it holds the number, or
/// [`Error::Host`] carrying `phase.get`'s (or `roadmap.get`'s) own error
/// when it fails for any other reason.
pub fn parse_comment_doc_ref<S: Store + Calls>(
    store: &mut S,
    project: &str,
    roadmap: &str,
    reference: &str,
) -> Result<CommentDoc> {
    let invalid = || Error::InvalidCommentDocRef(reference.to_string());
    let (kind, phase) = reference.split_once('/').ok_or_else(invalid)?;
    if kind != "phase" || phase.is_empty() || phase.contains('/') {
        return Err(invalid());
    }
    let mut items = PlanItems::new(&mut *store);
    let stem = match items.resolve_phase_stem(project, roadmap, phase) {
        Ok(stem) => stem,
        Err(err) if is_absent(&err) => {
            return Err(if items.roadmap_exists(project, roadmap)? {
                Error::PhaseNotFound(phase.to_string())
            } else {
                Error::RoadmapNotFound(roadmap.to_string())
            });
        }
        Err(err) => return Err(err.into()),
    };
    Ok(CommentDoc {
        kind: CommentDocKind::Phase,
        stem,
    })
}

/// Generates a timestamp-based review id (`YYYY-MM-DD-HHMM-xxxx`) through
/// the shared [`generate_timestamp_id`](rdm_core::ops::id::generate_timestamp_id).
fn generate_review_id(now: Timestamp) -> String {
    rdm_core::ops::id::generate_timestamp_id(now)
}

/// Returns the first candidate id that does not collide with an existing
/// review file, retrying up to
/// [`MAX_ID_ATTEMPTS`](rdm_core::ops::id::MAX_ID_ATTEMPTS) times.
fn next_available_review_id(
    store: &impl Store,
    project: &str,
    candidate: impl FnMut() -> String,
) -> Result<String> {
    rdm_core::ops::id::next_available_id(
        |id| store.exists(&crate::kind::review_path(project, id)),
        candidate,
        Error::ReviewIdExhausted,
    )
}

/// Whether phase `stem` of `roadmap` exists, read alone through the host's
/// `phase.get`. A phase number is not a stem: until resolved it names no
/// phase document, so it is never found here.
fn phase_stem_exists<S: Store + Calls>(
    store: &mut S,
    project: &str,
    roadmap: &str,
    stem: &str,
) -> Result<bool> {
    Ok(!rdm_extkit::items::is_phase_number(stem)
        && PlanItems::new(&mut *store).phase_exists(project, roadmap, stem)?)
}

/// Validates that a review target currently exists in the plan repo. A
/// roadmap, phase or task is read through the host's `roadmap.get`,
/// `phase.get` or `task.get`, whoever serves it; a plan by its path.
/// Whether `item`'s document is stored in `project`, at the path the
/// host's kind registry gives it ([`Calls::kinds`]): how this extension
/// finds a document of a kind it does not own.
fn item_exists(store: &(impl Store + Calls), project: &str, item: &ItemRef) -> bool {
    store
        .kinds()
        .doc_path(&item.doc_ref(), project)
        .is_some_and(|path| store.exists(&path))
}

fn validate_target_exists<S: Store + Calls>(
    store: &mut S,
    project: &str,
    target: &ReviewTarget,
) -> Result<()> {
    match target {
        ReviewTarget::Item(ItemRef::Roadmap { roadmap }) => {
            if !PlanItems::new(&mut *store).roadmap_exists(project, roadmap)? {
                return Err(Error::ReviewTargetMissing(format!("roadmap '{roadmap}'")));
            }
        }
        ReviewTarget::Item(ItemRef::Phase { roadmap, stem }) => {
            if !phase_stem_exists(store, project, roadmap, stem)? {
                return Err(Error::ReviewTargetMissing(format!(
                    "phase '{stem}' in roadmap '{roadmap}'"
                )));
            }
        }
        ReviewTarget::Item(ItemRef::Task { slug }) => {
            if !PlanItems::new(&mut *store).task_exists(project, slug)? {
                return Err(Error::ReviewTargetMissing(format!("task '{slug}'")));
            }
        }
        ReviewTarget::Item(item @ ItemRef::Plan { slug }) => {
            if !item_exists(store, project, item) {
                return Err(Error::ReviewTargetMissing(format!("plan '{slug}'")));
            }
        }
        // A change target names commits in the project's *source*
        // repository; the plan repo holds nothing to check. The head/base
        // pair is resolved and proven against the real repository by the
        // caller (the CLI's `resolve_change_target`) before `create_review`
        // ever runs, so re-validating it here would need a source-repo
        // dependency rdm-core deliberately does not have.
        ReviewTarget::Change { .. } => {}
    }
    Ok(())
}

/// Validates a comment's `doc` scope against the review's target.
///
/// Only roadmap reviews may scope a comment to a document, and that
/// document must be a phase of the reviewed roadmap, read through the
/// host's `phase.get`.
fn validate_comment_doc<S: Store + Calls>(
    store: &mut S,
    project: &str,
    target: &ReviewTarget,
    doc: &CommentDoc,
) -> Result<()> {
    match target {
        ReviewTarget::Item(ItemRef::Roadmap { roadmap }) => match doc.kind {
            CommentDocKind::Phase => {
                if !phase_stem_exists(store, project, roadmap, &doc.stem)? {
                    return Err(Error::CommentDocOutOfScope(format!(
                        "phase '{}' is not part of roadmap '{roadmap}'",
                        doc.stem
                    )));
                }
                Ok(())
            }
        },
        ReviewTarget::Item(ItemRef::Phase { .. })
        | ReviewTarget::Item(ItemRef::Task { .. })
        | ReviewTarget::Item(ItemRef::Plan { .. })
        | ReviewTarget::Change { .. } => Err(Error::CommentDocNotApplicable),
    }
}

/// Request describing a new review to create.
///
/// There is no [`Default`] impl: unlike the tasks extension's
/// `rdm_ext_tasks::ops::CreateTask`, the `target` has no sensible default,
/// so every field is supplied explicitly.
#[derive(Debug, Clone)]
pub struct CreateReview<'a> {
    /// Project the review belongs to.
    pub project: &'a str,
    /// Who is authoring the review (free-form: email, agent name, etc.).
    pub author: &'a str,
    /// The plan item under review. Must exist at creation time.
    pub target: ReviewTarget,
    /// Markdown summary body below the frontmatter. `None` yields an empty
    /// body (fine for a draft; a review with no comments must have a
    /// non-empty summary by submit time).
    pub body: Option<&'a str>,
    /// The implementation plan the reviewed change implements, as a
    /// `plan/<slug>` reference ([`ItemRef::Plan`]), or the roadmap whose
    /// rebased commits are reviewed, as `roadmap/<slug>`
    /// ([`ItemRef::Roadmap`]).
    ///
    /// Only accepted on a [`ReviewTarget::Change`] review, and only when
    /// the named plan or roadmap exists. Restricting it to change targets keeps the
    /// field from accumulating meanings: on a document review the target
    /// *is* the thing under review, so "which plan does this implement"
    /// has no answer.
    pub implements: Option<ReviewTarget>,
    /// Source-repository branch the reviewed change was on, when the
    /// checkout had one. Stamped by the caller; used only to pick the tip
    /// drift is measured against.
    pub change_branch: Option<String>,
    /// Id of the earlier change review this review follows, making it a
    /// follow-up that covers only the commits after that review's head.
    ///
    /// Only accepted on a [`ReviewTarget::Change`] review, and only when the
    /// named review exists and itself reviews a change. [`create_review`]
    /// then stamps the new review's base from the followed review's head —
    /// whatever base `target` carries is overwritten — and inherits its
    /// `implements`.
    ///
    /// [`create_review`] has no source-repository access, so it cannot prove
    /// that the followed head is an ancestor of this review's head. A caller
    /// setting this field must have resolved `target` through
    /// [`crate::change::resolve_follow_up_target`], which does.
    pub follows: Option<&'a str>,
    /// The gating comments of earlier reviews this follow-up checked again,
    /// each as an `rdm:review/<id>#c<n>` link of a comment that exists.
    ///
    /// Only accepted together with `follows`. Stored as given, whichever
    /// reviews they are on: a chain's last review names the comments of
    /// every review behind it.
    pub rechecked: &'a [String],
    /// The project guidance the review is judged by, stored as given on any
    /// kind of target.
    pub guidance: Option<ReviewGuidance>,
}

/// Loads the review a follow-up names in `follows`, returning its
/// frontmatter and the head it was recorded at.
fn load_followed_review(
    store: &impl Store,
    project: &str,
    followed_id: &str,
) -> Result<(Review, String)> {
    // An id that is not a single path component can name no review file.
    if !rdm_core::paths::is_single_component(followed_id) {
        return Err(Error::ReviewNotFound(followed_id.to_string()));
    }
    let followed = crate::io::load_review(store, project, followed_id)?.frontmatter;
    let ReviewTarget::Change { head, .. } = &followed.target else {
        return Err(Error::ReviewFollowsNotAChange {
            followed: followed_id.to_string(),
            target: followed.target.label(),
        });
    };
    let head = head.clone();
    Ok((followed, head))
}

/// The head the change review `followed_id` was recorded at — the base of
/// any review that follows it.
///
/// A caller starting a follow-up hands this to
/// [`crate::change::resolve_follow_up_target`].
///
/// # Errors
///
/// Returns [`Error::ReviewNotFound`] if no such review exists,
/// [`Error::ReviewFollowsNotAChange`] if it does not review a change, or
/// whatever [`get_review`] returns for a review file that cannot be read.
pub fn followed_review_head(
    store: &impl Store,
    project: &str,
    followed_id: &str,
) -> Result<String> {
    load_followed_review(store, project, followed_id).map(|(_, head)| head)
}

/// Checks each link of `rechecked` and returns it in its canonical spelling.
fn validate_rechecked(
    store: &(impl Store + Calls),
    project: &str,
    rechecked: &[String],
) -> Result<Vec<String>> {
    rechecked
        .iter()
        .map(|raw| {
            let invalid = || Error::ReviewRecheckedInvalidLink(raw.clone());
            let link = rdm_kernel::link::parse_in(store.kinds(), raw).map_err(|_| invalid())?;
            let Link::Part { doc, part, .. } = &link else {
                return Err(invalid());
            };
            if doc.kind() != REVIEW {
                return Err(invalid());
            }
            let review = crate::io::load_review(store, project, doc.id())?.frontmatter;
            if !review.comments.iter().any(|c| c.id == *part) {
                return Err(Error::CommentNotFound {
                    review_id: review.id,
                    comment_id: *part,
                });
            }
            Ok(link.to_string())
        })
        .collect()
}

/// Creates a new draft review of an existing plan item.
///
/// With [`CreateReview::follows`] set the review is a **follow-up** of an
/// earlier change review: its base is that review's head and it implements
/// the same plan. Only structure is judged here — the followed review's
/// verdict and state are recorded as they are and judged later, by the
/// `reviewed` gate (`rdm_ext_gates::check_reviewed_gate`).
///
/// The review id is generated from the current UTC time plus a short
/// collision-resistant suffix (e.g. `2026-07-01-1430-a1b2`) and is unique
/// within the project. `created_commit` is stamped from
/// [`VersionedStore::head_sha`] **before** any write, so it always points at
/// the committed version of the target the reviewer saw — including under
/// staging mode, where the review file itself is not yet committed. A store
/// with no history yet (unborn HEAD) yields `created_commit: None`.
///
/// # Errors
///
/// Returns [`CoreError::InvalidStoredChangeRevision`] for malformed resolved change
/// identities (head or present base must be 40 lowercase ASCII hex characters).
///
/// Returns [`CoreError::ProjectNotFound`] if the project doesn't exist,
/// [`Error::ReviewTargetMissing`] if the target roadmap/phase/task doesn't
/// exist, [`Error::ReviewImplementsNotApplicable`] if `implements` is set on
/// anything but a change review, [`Error::ReviewImplementsInvalidKind`] if
/// it names something other than `plan/<slug>` or `roadmap/<slug>`,
/// [`Error::ReviewImplementsMissing`] or
/// [`Error::ReviewImplementsRoadmapMissing`] if that plan or roadmap doesn't
/// exist,
/// [`Error::ReviewFollowsNotApplicable`] if `follows` is set on anything but
/// a change review, [`Error::ReviewNotFound`] if the followed review doesn't
/// exist, [`Error::ReviewFollowsNotAChange`] if it does not review a change,
/// [`Error::ReviewFollowsImplementsMismatch`] if `implements` is set and
/// differs from what the followed review implements,
/// [`Error::ReviewRecheckedWithoutFollows`] if `rechecked` is not empty and
/// `follows` is unset, [`Error::ReviewRecheckedInvalidLink`],
/// [`Error::ReviewNotFound`] or [`Error::CommentNotFound`] if one of its
/// entries is no review comment link, or names a review or a comment that
/// doesn't exist,
/// [`Error::ReviewIdExhausted`] if repeated id-generation attempts all
/// collided, [`CoreError::Git`] if the store's git state cannot be read (a
/// `head_sha` failure other than an unborn HEAD), [`CoreError::Io`] if file
/// creation fails, or [`CoreError::FrontmatterParse`] if frontmatter
/// serialization fails.
pub fn create_review<S: VersionedStore + Calls>(
    store: &mut S,
    req: CreateReview<'_>,
) -> Result<Document<Review>> {
    let CreateReview {
        project,
        author,
        target,
        body,
        implements,
        change_branch,
        follows,
        rechecked,
        guidance,
    } = req;
    target.validate_stored_identity()?;
    if !store.exists(&rdm_core::paths::project_md_path(project)) {
        return Err(CoreError::ProjectNotFound(project.to_string()).into());
    }
    validate_target_exists(store, project, &target)?;
    let implements = match implements {
        None => None,
        // docs/specs/review/change-reviews.md#the-plan-it-implements
        // The one place that decides what a change review can stand for.
        Some(named) => {
            if !matches!(target, ReviewTarget::Change { .. }) {
                return Err(Error::ReviewImplementsNotApplicable(target.label()));
            }
            let (item, missing) = match named {
                ReviewTarget::Item(ItemRef::Plan { slug }) => (
                    ItemRef::Plan { slug: slug.clone() },
                    Error::ReviewImplementsMissing(slug),
                ),
                ReviewTarget::Item(ItemRef::Roadmap { roadmap }) => (
                    ItemRef::Roadmap {
                        roadmap: roadmap.clone(),
                    },
                    Error::ReviewImplementsRoadmapMissing(roadmap),
                ),
                other => return Err(Error::ReviewImplementsInvalidKind(other.label())),
            };
            if !item_exists(store, project, &item) {
                return Err(missing);
            }
            Some(item)
        }
    };
    // A follow-up's base and plan are not the caller's to choose: both come
    // from the review it follows, so no caller can record a follow-up that
    // starts anywhere else or approves on behalf of another plan.
    let (target, implements) = match follows {
        None => (target, implements),
        Some(followed_id) => {
            let ReviewTarget::Change { head, .. } = target else {
                return Err(Error::ReviewFollowsNotApplicable(target.label()));
            };
            let (followed, followed_head) = load_followed_review(store, project, followed_id)?;
            if let Some(given) = &implements
                && followed.implements.as_ref() != Some(given)
            {
                return Err(Error::ReviewFollowsImplementsMismatch {
                    followed: followed_id.to_string(),
                    given: given.label(),
                    recorded: followed.implements.as_ref().map(ItemRef::label),
                });
            }
            (
                ReviewTarget::Change {
                    head,
                    base: Some(followed_head),
                },
                followed.implements,
            )
        }
    };
    if follows.is_none() && !rechecked.is_empty() {
        return Err(Error::ReviewRecheckedWithoutFollows);
    }
    let rechecked = validate_rechecked(store, project, rechecked)?;

    let created_commit = match store.head_sha() {
        Ok(sha) => Some(sha),
        Err(rdm_kernel::Error::HistoryUnavailable) => None,
        Err(e) => return Err(e.into()),
    };
    let now = Timestamp::now();
    let id = next_available_review_id(store, project, || generate_review_id(now))?;

    let doc = Document {
        frontmatter: Review {
            id: id.clone(),
            author: author.to_string(),
            target,
            state: ReviewState::Draft,
            verdict: None,
            created: now,
            submitted: None,
            created_commit,
            implements,
            change_branch,
            follows: follows.map(str::to_string),
            rechecked,
            guidance,
            comments: Vec::new(),
        },
        body: body.unwrap_or_default().to_string(),
        unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
    };
    crate::io::write_review(store, project, &id, &doc)?;
    Ok(doc)
}

/// Request describing a new comment to add to a draft review.
///
/// [`Default`] yields empty identifiers and every optional field unset, so a
/// caller names only what it supplies (`..Default::default()`).
#[derive(Debug, Clone, Default)]
pub struct AddComment<'a> {
    /// Project the review belongs to.
    pub project: &'a str,
    /// Id of the review to add the comment to.
    pub review_id: &'a str,
    /// The comment text (Markdown).
    pub body: &'a str,
    /// Optional document scope (roadmap reviews only): points the comment
    /// at one of the roadmap's phases.
    pub doc: Option<CommentDoc>,
    /// Optional anchor into the target's body. Anchors are stored verbatim
    /// and are **not** resolved here — an anchor that no longer matches the
    /// target's body (drift) is expected and surfaced later. An
    /// [`Anchor::LineRange`] is refused: its snippet is captured by rdm, so
    /// request one through [`add_comment_with_anchor`]'s
    /// [`AnchorRequest::lines`] instead.
    pub anchor: Option<Anchor>,
    /// Why the comment has no anchor. Only legal when `anchor` is `None`;
    /// left `None` there, [`add_comment`] stamps
    /// [`AnchorState::WholeDocument`].
    pub anchor_state: Option<AnchorState>,
    /// The source path an anchorless `change/` review comment is about.
    /// Only legal when `anchor` is `None` and the review targets a change;
    /// normalized through [`rdm_core::paths::normalize_source_path`] before it
    /// is stored.
    pub intended_path: Option<&'a str>,
    /// The plan-repo document an anchorless `change/` review comment is
    /// about: a roadmap, phase, task or plan that exists in the plan repo.
    /// Only legal on a change review, without `anchor` or `intended_path`,
    /// and with no `anchor_state` other than
    /// [`AnchorState::WholeDocument`].
    pub document: Option<ReviewTarget>,
    /// Whether the comment holds the reviewed change back until a later
    /// review checks it again ([`ReviewComment::gating`]). Only legal on a
    /// change review.
    pub gating: bool,
}

/// Adds a comment to a draft review.
///
/// The comment id is `max(existing ids) + 1` — removing a comment never
/// renumbers the survivors, though the freed *highest* id may be reused by
/// a subsequent add.
///
/// An anchorless comment always records an [`AnchorState`]: the caller's
/// `anchor_state` when it supplied one, otherwise
/// [`AnchorState::WholeDocument`] — a comment written without an anchor and
/// without a reason is whole-document on purpose. An `intended_path` alone
/// is therefore a deliberate whole-file comment. An anchored comment never
/// carries either field.
///
/// A `document` records which plan-repo document a change-review comment is
/// about. Such a comment is always whole-document
/// ([`AnchorState::WholeDocument`]): it is about that document on purpose,
/// not a lost anchor.
///
/// # Errors
///
/// Returns [`CoreError::InvalidStoredChangeRevision`] for malformed resolved change
/// identities (head or present base must be 40 lowercase ASCII hex characters).
///
/// Returns [`Error::ReviewNotFound`] if the review doesn't exist,
/// [`Error::ReviewNotDraft`] if the review has been submitted (comment
/// structure is immutable after submit), [`Error::CommentDocNotApplicable`]
/// if `doc` is set on a phase or task review, [`Error::CommentDocOutOfScope`]
/// if `doc` names a phase outside the reviewed roadmap,
/// [`Error::LineAnchorMustBeDerived`] if `anchor` is a caller-built
/// [`Anchor::LineRange`],
/// [`Error::CommentAnchorStateWithAnchor`] if `anchor` is set together with
/// `anchor_state` or `intended_path`, [`Error::CommentPathNotApplicable`] if
/// `intended_path` is set on a review that does not target a change,
/// whatever [`rdm_core::paths::normalize_source_path`] returns for an
/// unusable `intended_path`, [`Error::CommentDocumentWithAnchor`] if
/// `document` is set together with `anchor`, `intended_path` or an
/// `anchor_state` other than [`AnchorState::WholeDocument`],
/// [`Error::CommentDocumentNotApplicable`] if `document` is set on a review
/// that does not target a change, [`Error::CommentDocumentIsChange`] if
/// `document` is itself a `change/` reference,
/// [`Error::ReviewTargetMissing`] if `document` names a roadmap, phase, task
/// or plan that does not exist, [`Error::CommentGatingNotApplicable`] if
/// `gating` is set on a review that does not target a change,
/// [`CoreError::Io`] on read/write failure, or
/// [`CoreError::FrontmatterMissing`]/[`CoreError::FrontmatterParse`] on a malformed
/// review file.
pub fn add_comment<S: Store + Calls>(
    store: &mut S,
    req: AddComment<'_>,
) -> Result<Document<Review>> {
    if matches!(req.anchor, Some(Anchor::LineRange { .. })) {
        return Err(Error::LineAnchorMustBeDerived);
    }
    insert_comment(store, req)
}

/// [`add_comment`] without the refusal of a caller-built
/// [`Anchor::LineRange`]: the write path for an anchor rdm derived itself.
fn insert_comment<S: Store + Calls>(
    store: &mut S,
    req: AddComment<'_>,
) -> Result<Document<Review>> {
    let AddComment {
        project,
        review_id,
        body,
        doc,
        anchor,
        anchor_state,
        intended_path,
        document,
        gating,
    } = req;
    if anchor.is_some() && (anchor_state.is_some() || intended_path.is_some()) {
        return Err(Error::CommentAnchorStateWithAnchor);
    }
    if document.is_some()
        && (anchor.is_some()
            || intended_path.is_some()
            || anchor_state
                .as_ref()
                .is_some_and(AnchorState::is_degradation))
    {
        return Err(Error::CommentDocumentWithAnchor);
    }
    let mut review_doc = crate::io::load_review(store, project, review_id)?;
    if review_doc.frontmatter.state != ReviewState::Draft {
        return Err(Error::ReviewNotDraft(review_id.to_string()));
    }
    if gating && !matches!(review_doc.frontmatter.target, ReviewTarget::Change { .. }) {
        return Err(Error::CommentGatingNotApplicable(
            review_doc.frontmatter.target.label(),
        ));
    }
    if let Some(ref d) = doc {
        validate_comment_doc(store, project, &review_doc.frontmatter.target, d)?;
    }
    let document = match document {
        None => None,
        Some(document) => {
            if !matches!(review_doc.frontmatter.target, ReviewTarget::Change { .. }) {
                return Err(Error::CommentDocumentNotApplicable(
                    review_doc.frontmatter.target.label(),
                ));
            }
            let ReviewTarget::Item(item) = &document else {
                return Err(Error::CommentDocumentIsChange(document.label()));
            };
            validate_target_exists(store, project, &document)?;
            Some(item.clone())
        }
    };
    let intended_path = match intended_path {
        None => None,
        Some(p) => {
            if !matches!(review_doc.frontmatter.target, ReviewTarget::Change { .. }) {
                return Err(Error::CommentPathNotApplicable(
                    review_doc.frontmatter.target.label(),
                ));
            }
            Some(rdm_core::paths::normalize_source_path(p)?)
        }
    };
    let anchor_state = match anchor {
        Some(_) => None,
        None => Some(anchor_state.unwrap_or(AnchorState::WholeDocument)),
    };
    let next_id = review_doc
        .frontmatter
        .comments
        .iter()
        .map(|c| c.id)
        .max()
        .map_or(1, |m| m + 1);
    review_doc.frontmatter.comments.push(ReviewComment {
        id: next_id,
        doc,
        status: ReviewCommentStatus::Open,
        applied_commit: None,
        applied_commit_repo: None,
        anchor,
        anchor_state,
        intended_path,
        document,
        gating,
        body: body.to_string(),
        reply: None,
    });
    crate::io::write_review(store, project, review_id, &review_doc)?;
    Ok(review_doc)
}

/// What [`add_comment_with_anchor`] does when core refuses the requested
/// anchor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OnAnchorFailure {
    /// Fail the add with core's refusal (the historical behavior).
    #[default]
    Refuse,
    /// Store the comment without an anchor, recording the refusal's
    /// [`AnchorState`] reason (and, on a change review, the requested path
    /// as the intended path).
    WholeDocument,
}

impl OnAnchorFailure {
    /// The flag spelling: `refuse` or `whole-document`.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            OnAnchorFailure::Refuse => "refuse",
            OnAnchorFailure::WholeDocument => "whole-document",
        }
    }
}

impl std::fmt::Display for OnAnchorFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::str::FromStr for OnAnchorFailure {
    type Err = ParseError;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        match s {
            "refuse" => Ok(OnAnchorFailure::Refuse),
            "whole-document" => Ok(OnAnchorFailure::WholeDocument),
            other => Err(ParseError::new(
                "anchor-failure mode",
                other,
                "refuse or whole-document",
            )),
        }
    }
}

/// The anchor a caller asks [`add_comment_with_anchor`] to derive: the raw
/// `--quote`/`--path`/`--occurrence`/`--near-line`/`--line` inputs, before any
/// derivation.
#[derive(Debug, Clone, Copy, Default)]
pub struct AnchorRequest<'a> {
    /// A range of 1-based body lines to anchor to (a line-range anchor).
    /// Plan-repo document reviews only, and exclusive with `quote`.
    pub lines: Option<LineRange>,
    /// The exact text to anchor to.
    pub quote: Option<&'a str>,
    /// On a `change/` review: the source-repo-relative file the quote lives
    /// in. Refused on every other review kind.
    pub path: Option<&'a str>,
    /// Which occurrence of a repeated `quote` to anchor to: by 1-based index
    /// (`--occurrence`) or by the start line nearest a given line
    /// (`--near-line`). `None` refuses a repeated quote as ambiguous.
    pub selector: Option<crate::anchor::QuoteSelector>,
}

/// The outcome of [`add_comment_with_anchor`].
#[derive(Debug, Clone)]
pub struct AddedComment {
    /// The review as written, including the new comment.
    pub doc: Document<Review>,
    /// Id of the comment just added.
    pub comment_id: u32,
    /// Core's refusal text when the requested anchor was refused and the
    /// comment was stored whole-document instead; `None` when it anchored
    /// (or no anchor was requested).
    pub refusal: Option<String>,
}

/// Maps an anchor refusal to the [`AnchorState`] reason it records.
///
/// Returns `None` for every error that is not an anchor refusal — usage
/// errors (a quote without a path and the like), store and IO failures, a
/// source repository that cannot be queried — so the fall-back mode of
/// [`add_comment_with_anchor`] never turns them into a stored comment.
///
/// # Examples
///
/// ```
/// use rdm_core::model::AnchorState;
/// use rdm_ext_reviews::Error;
/// use rdm_ext_reviews::ops::anchor_refusal_reason;
///
/// let refusal = Error::QuoteNotFound { quote: "x".to_string(), commit: None };
/// assert_eq!(anchor_refusal_reason(&refusal), Some(AnchorState::QuoteNotFound));
/// assert_eq!(anchor_refusal_reason(&Error::ChangeQuoteNeedsPath), None);
/// ```
#[must_use]
pub fn anchor_refusal_reason(err: &Error) -> Option<AnchorState> {
    match err {
        Error::QuoteNotFound { .. } => Some(AnchorState::QuoteNotFound),
        Error::QuoteAmbiguous { .. } => Some(AnchorState::Ambiguous),
        Error::QuoteOccurrenceOutOfRange { .. } => Some(AnchorState::OccurrenceOutOfRange),
        Error::QuoteOutsideChangedHunks { .. } => Some(AnchorState::OutsideHunk),
        Error::Core(CoreError::ChangePathNotInRevision { .. }) => Some(AnchorState::PathMissing),
        Error::ChangePathNotAFile { .. } => Some(AnchorState::PathNotAFile),
        Error::Core(CoreError::ChangePathNotLinkable { .. }) => Some(AnchorState::PathNotLinkable),
        Error::ChangeHeadNotInSource { .. } => Some(AnchorState::HeadNotInSource),
        Error::LineRangeOutOfRange { .. } => Some(AnchorState::LineOutOfRange),
        _ => None,
    }
}

/// Adds a comment to a draft review, deriving its anchor from `anchor` —
/// and, under [`OnAnchorFailure::WholeDocument`], storing it whole-document
/// with the refusal's reason when core refuses that anchor.
///
/// Derivation follows the review's target:
///
/// - a `change/` review derives an [`Anchor::FileQuote`] through
///   [`crate::change::derive_change_anchor`] against `source`;
/// - any other review derives an [`Anchor::TextQuote`] (for `quote`) or an
///   [`Anchor::LineRange`] (for `lines`) from the comment's document as of
///   the review's `created_commit` ([`crate::anchor::body_for_comment`]
///   then [`crate::anchor::derive_text_quote`] or
///   [`crate::anchor::derive_line_range`]).
///
/// With none of `quote`, `path` or `lines` requested, this is exactly
/// [`add_comment`] with `req` unchanged (so `req.anchor_state`,
/// `req.intended_path` and `req.document` pass through). When an anchor *is*
/// requested, `req.anchor`, `req.anchor_state`, `req.intended_path` and
/// `req.document` must all be unset.
///
/// Under [`OnAnchorFailure::WholeDocument`], a refusal that
/// [`anchor_refusal_reason`] maps is stored as an anchorless comment with
/// that reason, plus — on a change review — the requested `path` as its
/// intended path, when that path normalizes (a path refused as unlinkable or
/// not repo-relative is not stored). The refusal text is returned in
/// [`AddedComment::refusal`]. Every other error propagates in either mode.
///
/// `source` is only consulted for a change review that requests an anchor;
/// every other caller may pass `None`.
///
/// # Errors
///
/// Returns [`Error::LineAnchorWithQuote`] when both `lines` and `quote` are
/// requested, [`Error::CommentAnchorStateWithAnchor`] when an anchor is
/// requested alongside `req.anchor`, `req.anchor_state` or
/// `req.intended_path`, [`Error::CommentDocumentWithAnchor`] when an anchor
/// is requested alongside `req.document`, [`Error::ReviewNotDraft`] for a
/// submitted review,
/// [`Error::LineAnchorNotApplicable`] when a change review requests
/// `lines` (checked before any source is needed),
/// [`Error::ChangeAnchorNeedsSource`] when a change review requests an
/// anchor and `source` is `None`, [`Error::CommentPathNotApplicable`] when
/// `path` is set on a non-change review, the anchor refusal itself under
/// [`OnAnchorFailure::Refuse`], any non-refusal error from derivation
/// (usage errors such as [`Error::ChangeQuoteNeedsPath`], a source
/// repository that cannot be queried, [`CoreError::Git`] for a change-review
/// file whose content is not valid UTF-8, a document that cannot be loaded), or
/// anything [`add_comment`] returns.
pub fn add_comment_with_anchor<S: SourceRepo>(
    store: &mut (impl VersionedStore + Calls),
    source: Option<&S>,
    req: AddComment<'_>,
    anchor: AnchorRequest<'_>,
    on_failure: OnAnchorFailure,
) -> Result<AddedComment> {
    let added = |doc: Document<Review>, refusal: Option<String>| {
        let comment_id = doc
            .frontmatter
            .comments
            .last()
            .map(|c| c.id)
            .unwrap_or_default();
        AddedComment {
            doc,
            comment_id,
            refusal,
        }
    };
    if anchor.quote.is_none() && anchor.path.is_none() && anchor.lines.is_none() {
        return Ok(added(add_comment(store, req)?, None));
    }
    if anchor.lines.is_some() && anchor.quote.is_some() {
        return Err(Error::LineAnchorWithQuote);
    }
    if req.anchor.is_some() || req.anchor_state.is_some() || req.intended_path.is_some() {
        return Err(Error::CommentAnchorStateWithAnchor);
    }
    if req.document.is_some() {
        return Err(Error::CommentDocumentWithAnchor);
    }
    let review = crate::io::load_review(store, req.project, req.review_id)?;
    if review.frontmatter.state != ReviewState::Draft {
        return Err(Error::ReviewNotDraft(req.review_id.to_string()));
    }
    let is_change = matches!(review.frontmatter.target, ReviewTarget::Change { .. });
    if is_change && anchor.lines.is_some() {
        return Err(Error::LineAnchorNotApplicable(
            review.frontmatter.target.label(),
        ));
    }
    let derived = match &review.frontmatter.target {
        ReviewTarget::Change { head, base } => {
            let Some(source) = source else {
                return Err(Error::ChangeAnchorNeedsSource);
            };
            crate::change::derive_change_anchor(
                source,
                head,
                base.as_deref(),
                anchor.quote,
                anchor.path,
                anchor.selector,
            )
        }
        other => {
            if anchor.path.is_some() {
                return Err(Error::CommentPathNotApplicable(other.label()));
            }
            if anchor.quote.is_none() && anchor.lines.is_none() {
                Ok(None)
            } else {
                let (body, at) = crate::anchor::body_for_comment(
                    store.kinds(),
                    store,
                    req.project,
                    &review.frontmatter,
                    req.doc.as_ref(),
                )?;
                match (anchor.lines, anchor.quote) {
                    (Some(lines), _) => {
                        crate::anchor::derive_line_range(&body, lines, at.as_deref())
                    }
                    (None, quote) => crate::anchor::derive_text_quote(
                        &body,
                        quote.unwrap_or_default(),
                        anchor.selector,
                        at.as_deref(),
                    ),
                }
                .map(Some)
            }
        }
    };
    match derived {
        Ok(derived) => {
            // Derived here, so a line-range anchor's snippet is rdm's own.
            let doc = insert_comment(
                store,
                AddComment {
                    anchor: derived,
                    ..req
                },
            )?;
            Ok(added(doc, None))
        }
        Err(e) => {
            let reason = match on_failure {
                OnAnchorFailure::Refuse => None,
                OnAnchorFailure::WholeDocument => anchor_refusal_reason(&e),
            };
            let Some(reason) = reason else {
                return Err(e);
            };
            let intended_path = if is_change {
                anchor
                    .path
                    .and_then(|p| rdm_core::paths::normalize_source_path(p).ok())
            } else {
                None
            };
            let doc = add_comment(
                store,
                AddComment {
                    anchor: None,
                    anchor_state: Some(reason),
                    intended_path: intended_path.as_deref(),
                    ..req
                },
            )?;
            Ok(added(doc, Some(e.to_string())))
        }
    }
}

/// How an update should treat a comment's optional anchor.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum AnchorUpdate {
    /// Leave the existing anchor unchanged.
    #[default]
    Keep,
    /// Replace the anchor with this value.
    Set(Anchor),
    /// Clear the anchor (make the comment whole-document).
    Clear,
}

/// How an update should treat a comment's optional document scope.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum DocUpdate {
    /// Leave the existing doc scope unchanged.
    #[default]
    Keep,
    /// Replace the doc scope with this value (validated against the
    /// review's target).
    Set(CommentDoc),
    /// Clear the doc scope (point the comment back at the review's own
    /// target document).
    Clear,
}

/// Request describing an update to a single review comment.
///
/// Structural fields (`body`, `anchor`, `doc`) are mutable only while the
/// review is a draft; resolution fields (`status`, `applied_commit`,
/// `reply`) are mutable only after submission.
#[derive(Debug, Clone, Default)]
pub struct UpdateComment<'a> {
    /// Project the review belongs to.
    pub project: &'a str,
    /// Id of the review containing the comment.
    pub review_id: &'a str,
    /// Id of the comment to update.
    pub comment_id: u32,
    /// New comment text; `None` keeps the existing body. Draft-only.
    pub body: Option<&'a str>,
    /// Anchor update. Draft-only.
    pub anchor: AnchorUpdate,
    /// Document-scope update. Draft-only.
    pub doc: DocUpdate,
    /// New resolution status; `None` keeps the existing one. Submitted-only.
    pub status: Option<ReviewCommentStatus>,
    /// Commit SHA recorded when the comment was addressed; `None` keeps the
    /// existing value. Submitted-only.
    pub applied_commit: Option<&'a str>,
    /// The repository `applied_commit` was resolved in. It travels with
    /// `applied_commit`: when that is `Some`, this value replaces the stored
    /// repository (so a corrected commit never keeps a stale one); when that
    /// is `None`, this is ignored and the stored repository is untouched.
    pub applied_commit_repo: Option<CommitRepo>,
    /// Agent reply note; `None` keeps the existing value. Submitted-only.
    pub reply: Option<&'a str>,
}

/// Updates a single comment within a review, enforcing the lifecycle rules.
///
/// While the review is a **draft**, only the comment's structure (`body`,
/// `anchor`, `doc`) may change. Once **submitted**, only its resolution
/// (`status`, `applied_commit`, `reply`) may change. Mixing both kinds in
/// one call fails on whichever rule the review's current state violates.
///
/// Setting an anchor ([`AnchorUpdate::Set`]) clears the comment's stored
/// anchor state, intended path and `document`: the anchor is authoritative.
///
/// # Errors
///
/// Returns [`CoreError::InvalidStoredChangeRevision`] for malformed resolved change
/// identities (head or present base must be 40 lowercase ASCII hex characters).
///
/// Returns [`Error::InvalidAppliedCommit`] if `applied_commit` is not exactly
/// 40 lowercase ASCII hex characters.
///
/// Returns [`Error::ReviewNotFound`] if the review doesn't exist,
/// [`Error::CommentNotFound`] if the comment id isn't in the review,
/// [`Error::LineAnchorMustBeDerived`] if `anchor` sets a caller-built
/// [`Anchor::LineRange`],
/// [`Error::ReviewNotDraft`] if a structural change is attempted after
/// submission, [`Error::ReviewNotSubmitted`] if any resolution field
/// (`status`, `applied_commit`, or `reply`) is changed while the review is
/// still a draft, [`Error::ReviewClosed`] if `status` is changed after the
/// review has reached a terminal state (`applied_commit` and `reply` remain
/// correctable there), [`Error::CommentDocOutOfScope`]/[`Error::CommentDocNotApplicable`]
/// for an invalid `doc`, [`Error::Host`] carrying the host's `phase.get`
/// error when a `doc`'s phase cannot be read for any reason but its
/// absence, [`CoreError::Io`] on read/write failure, or
/// [`CoreError::FrontmatterMissing`]/[`CoreError::FrontmatterParse`] on a malformed
/// review file.
pub fn update_comment<S: Store + Calls>(
    store: &mut S,
    req: UpdateComment<'_>,
) -> Result<Document<Review>> {
    let UpdateComment {
        project,
        review_id,
        comment_id,
        body,
        anchor,
        doc,
        status,
        applied_commit,
        applied_commit_repo,
        reply,
    } = req;
    if matches!(anchor, AnchorUpdate::Set(Anchor::LineRange { .. })) {
        return Err(Error::LineAnchorMustBeDerived);
    }
    if let Some(sha) = applied_commit
        && !rdm_core::model::is_full_commit_sha(sha)
    {
        return Err(Error::InvalidAppliedCommit(sha.to_string()));
    }
    let mut review_doc = crate::io::load_review(store, project, review_id)?;
    if !review_doc
        .frontmatter
        .comments
        .iter()
        .any(|c| c.id == comment_id)
    {
        return Err(Error::CommentNotFound {
            review_id: review_id.to_string(),
            comment_id,
        });
    }

    let structure_change = body.is_some() || anchor != AnchorUpdate::Keep || doc != DocUpdate::Keep;
    let status_change = status.is_some();
    let provenance_change = applied_commit.is_some() || reply.is_some();
    if structure_change && review_doc.frontmatter.state != ReviewState::Draft {
        return Err(Error::ReviewNotDraft(review_id.to_string()));
    }
    if (status_change || provenance_change) && review_doc.frontmatter.state == ReviewState::Draft {
        return Err(Error::ReviewNotSubmitted(review_id.to_string()));
    }
    if status_change && review_doc.frontmatter.state != ReviewState::Submitted {
        return Err(Error::ReviewClosed {
            review_id: review_id.to_string(),
            state: review_doc.frontmatter.state,
        });
    }
    if let DocUpdate::Set(ref d) = doc {
        validate_comment_doc(store, project, &review_doc.frontmatter.target, d)?;
    }

    let comment = review_doc
        .frontmatter
        .comments
        .iter_mut()
        .find(|c| c.id == comment_id)
        .expect("comment presence checked above");
    if let Some(b) = body {
        comment.body = b.to_string();
    }
    // An anchored comment carries neither anchor-state field nor a
    // document; a cleared anchor is a deliberate whole-document comment.
    match anchor {
        AnchorUpdate::Keep => {}
        AnchorUpdate::Set(a) => {
            comment.anchor = Some(a);
            comment.anchor_state = None;
            comment.intended_path = None;
            comment.document = None;
        }
        AnchorUpdate::Clear => {
            comment.anchor = None;
            comment.anchor_state = Some(AnchorState::WholeDocument);
            comment.intended_path = None;
        }
    }
    match doc {
        DocUpdate::Keep => {}
        DocUpdate::Set(d) => comment.doc = Some(d),
        DocUpdate::Clear => comment.doc = None,
    }
    if let Some(s) = status {
        comment.status = s;
    }
    if let Some(sha) = applied_commit {
        comment.applied_commit = Some(sha.to_string());
        comment.applied_commit_repo = applied_commit_repo;
    }
    if let Some(r) = reply {
        comment.reply = Some(r.to_string());
    }

    crate::io::write_review(store, project, review_id, &review_doc)?;
    Ok(review_doc)
}

/// Removes a comment from a draft review.
///
/// Remaining comments keep their ids — nothing is renumbered.
///
/// # Errors
///
/// Returns [`CoreError::InvalidStoredChangeRevision`] for malformed resolved change
/// identities (head or present base must be 40 lowercase ASCII hex characters).
///
/// Returns [`Error::ReviewNotFound`] if the review doesn't exist,
/// [`Error::ReviewNotDraft`] if the review has been submitted,
/// [`Error::CommentNotFound`] if the comment id isn't in the review,
/// [`CoreError::Io`] on read/write failure, or [`CoreError::FrontmatterMissing`]/
/// [`CoreError::FrontmatterParse`] on a malformed review file.
pub fn remove_comment(
    store: &mut impl Store,
    project: &str,
    review_id: &str,
    comment_id: u32,
) -> Result<Document<Review>> {
    let mut review_doc = crate::io::load_review(store, project, review_id)?;
    if review_doc.frontmatter.state != ReviewState::Draft {
        return Err(Error::ReviewNotDraft(review_id.to_string()));
    }
    let before = review_doc.frontmatter.comments.len();
    review_doc
        .frontmatter
        .comments
        .retain(|c| c.id != comment_id);
    if review_doc.frontmatter.comments.len() == before {
        return Err(Error::CommentNotFound {
            review_id: review_id.to_string(),
            comment_id,
        });
    }
    crate::io::write_review(store, project, review_id, &review_doc)?;
    Ok(review_doc)
}

/// Submits a draft review, stamping its verdict and submission time.
///
/// `verdict` is `Option<Verdict>` (rather than a required parameter) so that
/// frontends without argument-level "required" enforcement still get the
/// matchable [`Error::ReviewMissingVerdict`] from core.
///
/// # Plan status derivation
///
/// When the review targets a plan (`plan/<slug>`), submitting it with
/// `approve` or `request-changes` derives the plan's status from the
/// verdict in the same changeset, through the plans extension's
/// `plan.apply-verdict` on `store`'s host ([`PlanItems::apply_verdict`]):
/// `approve` approves the plan, `request-changes` requests changes on it,
/// and a superseded plan is never downgraded. A `comment` leaves the
/// plan's status alone, so its submit never reads or writes the plan. The
/// review is written first, so every refusal of the review comes before
/// any plan write, and the plan write is the last thing the submit does.
///
/// A plan that no longer exists, or a host where no extension offers
/// `plan.apply-verdict` (a build without the plans extension), leaves no
/// plan to update: the review is the durable record of the feedback, so
/// the submit lands it alone. Any other failure of the plan write — the
/// plan cannot be read, or its write is refused — fails the submit with
/// [`Error::Host`], and the caller discards the staged review with it, so
/// both documents stay as they were.
///
/// # Errors
///
/// Returns [`CoreError::InvalidStoredChangeRevision`] for malformed resolved change
/// identities (head or present base must be 40 lowercase ASCII hex characters).
///
/// Returns [`Error::ReviewNotFound`] if the review doesn't exist,
/// [`Error::ReviewNotDraft`] if the review was already submitted or is
/// terminal, [`Error::ReviewMissingVerdict`] if `verdict` is `None`,
/// [`Error::ReviewEmpty`] if the review has no comments and no summary,
/// [`CoreError::Io`] on read/write failure, [`CoreError::FrontmatterMissing`]/
/// [`CoreError::FrontmatterParse`] on a malformed review file, or
/// [`Error::Host`] when a plan target's verdict cannot be applied.
pub fn submit_review<S: Store + Calls>(
    store: &mut S,
    project: &str,
    review_id: &str,
    verdict: Option<Verdict>,
) -> Result<Document<Review>> {
    let mut review_doc = crate::io::load_review(store, project, review_id)?;
    if review_doc.frontmatter.state != ReviewState::Draft {
        return Err(Error::ReviewNotDraft(review_id.to_string()));
    }
    let verdict = verdict.ok_or_else(|| Error::ReviewMissingVerdict(review_id.to_string()))?;
    if review_doc.frontmatter.comments.is_empty() && review_doc.body.trim().is_empty() {
        return Err(Error::ReviewEmpty(review_id.to_string()));
    }
    review_doc.frontmatter.verdict = Some(verdict);
    review_doc.frontmatter.state = ReviewState::Submitted;
    review_doc.frontmatter.submitted = Some(Timestamp::now());
    crate::io::write_review(store, project, review_id, &review_doc)?;

    // Derive a plan's status from the verdict — see this function's
    // "Plan status derivation" section. A `comment` leaves the status
    // alone, so it never reaches the plan.
    if let ReviewTarget::Item(ItemRef::Plan { slug }) = &review_doc.frontmatter.target
        && verdict != Verdict::Comment
    {
        match PlanItems::new(&mut *store).apply_verdict(project, slug, &verdict.to_string()) {
            Ok(()) => {}
            // Neither a deleted plan target nor a host without the plans
            // extension leaves a plan to update; neither fails the submit.
            Err(err) if is_absent(&err) || is_unoffered(&err) => {}
            Err(err) => return Err(Error::Host(err)),
        }
    }

    Ok(review_doc)
}

/// Replaces a draft review's overall summary (the markdown body below the
/// frontmatter).
///
/// Draft-only, like every other structural mutation in this module. Routes
/// through [`BodyUpdate`](rdm_core::ops::BodyUpdate), so replacing a non-empty
/// summary with an empty string requires the explicit
/// [`Clear`](rdm_core::ops::BodyUpdate::Clear) opt-in — the same clobber
/// protection every other body-bearing entity gets.
///
/// # Errors
///
/// Returns [`CoreError::InvalidStoredChangeRevision`] for malformed resolved change
/// identities (head or present base must be 40 lowercase ASCII hex characters).
///
/// Returns [`Error::ReviewNotFound`] if the review doesn't exist,
/// [`Error::ReviewNotDraft`] if the review has been submitted,
/// [`CoreError::BodyClobberRefused`] if an empty `Set` would clobber a non-empty
/// summary, [`CoreError::Io`] on read/write failure, or
/// [`CoreError::FrontmatterMissing`]/[`CoreError::FrontmatterParse`] on a malformed
/// review file.
pub fn set_summary(
    store: &mut impl Store,
    project: &str,
    review_id: &str,
    body: rdm_core::ops::BodyUpdate,
) -> Result<Document<Review>> {
    let mut review_doc = crate::io::load_review(store, project, review_id)?;
    if review_doc.frontmatter.state != ReviewState::Draft {
        return Err(Error::ReviewNotDraft(review_id.to_string()));
    }
    body.apply(&mut review_doc.body)?;
    crate::io::write_review(store, project, review_id, &review_doc)?;
    Ok(review_doc)
}

/// A terminal state transition for a review.
///
/// `Draft` and `Submitted` are deliberately unrepresentable here:
/// `Submitted` is only reachable through [`submit_review`] (verdict-gated),
/// and nothing ever transitions back to `Draft`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReviewTransition {
    /// Close the review as addressed (submitted-only; requires every
    /// comment to be terminal).
    Addressed,
    /// Dismiss the review without acting on it (the human escape hatch,
    /// valid from draft or submitted).
    Dismissed,
}

/// Transitions a review to a terminal state per the lifecycle state machine.
///
/// `Addressed` requires the review to be `submitted` and every comment to be
/// terminal (`addressed` or `wont-fix`). `Dismissed` is valid from `draft`
/// or `submitted`. Terminal states reject any further transition.
///
/// # Errors
///
/// Returns [`CoreError::InvalidStoredChangeRevision`] for malformed resolved change
/// identities (head or present base must be 40 lowercase ASCII hex characters).
///
/// Returns [`Error::ReviewNotFound`] if the review doesn't exist,
/// [`Error::ReviewInvalidTransition`] if the state machine forbids the move,
/// [`Error::ReviewOpenComments`] if `Addressed` is requested while comments
/// remain open, [`CoreError::Io`] on read/write failure, or
/// [`CoreError::FrontmatterMissing`]/[`CoreError::FrontmatterParse`] on a malformed
/// review file.
pub fn update_review(
    store: &mut impl Store,
    project: &str,
    review_id: &str,
    transition: ReviewTransition,
) -> Result<Document<Review>> {
    let mut review_doc = crate::io::load_review(store, project, review_id)?;
    let from = review_doc.frontmatter.state;
    match transition {
        ReviewTransition::Addressed => {
            if from != ReviewState::Submitted {
                return Err(Error::ReviewInvalidTransition {
                    review_id: review_id.to_string(),
                    from,
                    to: ReviewState::Addressed,
                });
            }
            let open_count = review_doc.frontmatter.open_comment_count();
            if open_count > 0 {
                return Err(Error::ReviewOpenComments {
                    review_id: review_id.to_string(),
                    open_count,
                });
            }
            review_doc.frontmatter.state = ReviewState::Addressed;
        }
        ReviewTransition::Dismissed => {
            if from.is_terminal() {
                return Err(Error::ReviewInvalidTransition {
                    review_id: review_id.to_string(),
                    from,
                    to: ReviewState::Dismissed,
                });
            }
            review_doc.frontmatter.state = ReviewState::Dismissed;
        }
    }
    crate::io::write_review(store, project, review_id, &review_doc)?;
    Ok(review_doc)
}

/// Criteria for filtering a list of reviews.
///
/// Each populated field narrows the result set independently; a review is
/// kept only if it satisfies all populated criteria. The default value (all
/// fields `None`, `open_comments` `false`) keeps every review. Mirrors the
/// tasks extension's `rdm_ext_tasks::ops::TaskFilter`.
#[derive(Debug, Clone, Default)]
pub struct ReviewFilter {
    /// Target criterion: keep only reviews of exactly this target.
    pub target: Option<ReviewTarget>,
    /// Target-kind criterion: keep only reviews whose target has this kind
    /// discriminant (any roadmap / any phase / any task), regardless of
    /// which one.
    pub target_kind: Option<ReviewTargetKind>,
    /// State criterion: keep only reviews in exactly this state.
    pub state: Option<ReviewState>,
    /// Verdict criterion: keep only reviews stamped with exactly this
    /// verdict (a draft with no verdict never matches).
    pub verdict: Option<Verdict>,
    /// Author criterion: keep only reviews by exactly this author.
    pub author: Option<String>,
    /// Open-comment criterion: when `true`, keep only reviews holding at
    /// least one open comment ([`Review::open_comment_count`] is non-zero),
    /// so a review with no comments never matches. `false` (the default) is
    /// no criterion. It is independent of the review's state: combine it
    /// with `state` to exclude drafts or closed reviews.
    pub open_comments: bool,
}

/// Returns whether `review` satisfies every populated criterion in `filter`.
#[must_use]
pub fn review_matches(review: &Review, filter: &ReviewFilter) -> bool {
    // `same_item`, not `==`: a `change/<sha>` reference parsed from the
    // command line carries no `base`, while the stored target normally does.
    filter
        .target
        .as_ref()
        .is_none_or(|t| review.target.same_item(t))
        && filter.target_kind.is_none_or(|k| review.target.kind() == k)
        && filter.state.is_none_or(|s| review.state == s)
        && filter.verdict.is_none_or(|v| review.verdict == Some(v))
        && filter.author.as_deref().is_none_or(|a| review.author == a)
        && (!filter.open_comments || review.open_comment_count() > 0)
}

/// Filters `reviews` to those satisfying `filter`, preserving order.
///
/// An owned convenience wrapper over [`review_matches`] for callers holding
/// [`list_reviews`](crate::io::list_reviews) output.
#[must_use]
pub fn filter_reviews(
    reviews: Vec<(String, Document<Review>)>,
    filter: &ReviewFilter,
) -> Vec<(String, Document<Review>)> {
    reviews
        .into_iter()
        .filter(|(_, doc)| review_matches(&doc.frontmatter, filter))
        .collect()
}

/// Lists a project's change-request queue: submitted reviews whose verdict
/// is `request-changes`, sorted by review id.
///
/// This is the single definition of "reviews an agent must act on", shared
/// by the CLI (`rdm review requests`) and rdm-server so the two surfaces can
/// never disagree.
///
/// # Errors
///
/// Returns [`CoreError::InvalidStoredChangeRevision`] for malformed resolved change
/// identities (head or present base must be 40 lowercase ASCII hex characters).
///
/// Returns [`CoreError::ProjectNotFound`] if the project does not exist,
/// [`CoreError::Io`] if the reviews directory cannot be read, or
/// [`CoreError::FrontmatterMissing`]/[`CoreError::FrontmatterParse`] if a review
/// file has invalid frontmatter.
pub fn change_requests(
    store: &impl Store,
    project: &str,
) -> Result<Vec<(String, Document<Review>)>> {
    Ok(filter_reviews(
        crate::io::list_reviews(store, project)?,
        &ReviewFilter {
            state: Some(ReviewState::Submitted),
            verdict: Some(Verdict::RequestChanges),
            ..Default::default()
        },
    ))
}

/// Loads a single review by id.
///
/// # Errors
///
/// Returns [`CoreError::InvalidStoredChangeRevision`] for malformed resolved change
/// identities (head or present base must be 40 lowercase ASCII hex characters).
///
/// Returns [`Error::ReviewNotFound`] if the review doesn't exist,
/// [`CoreError::Io`] on read failure, or [`CoreError::FrontmatterMissing`]/
/// [`CoreError::FrontmatterParse`] on a malformed review file.
pub fn get_review(store: &impl Store, project: &str, review_id: &str) -> Result<Document<Review>> {
    crate::io::load_review(store, project, review_id)
}

/// Deletes a review file.
///
/// Only draft reviews may be deleted without `force` — submitted and
/// terminal reviews are part of the record and require an explicit
/// override.
///
/// # Errors
///
/// Returns [`CoreError::InvalidStoredChangeRevision`] for malformed resolved change
/// identities (head or present base must be 40 lowercase ASCII hex characters).
///
/// Returns [`Error::ReviewNotFound`] if the review doesn't exist,
/// [`Error::ReviewNotDraft`] if the review is not a draft and `force` is
/// `false`, [`CoreError::Io`] on read/delete failure, or
/// [`CoreError::FrontmatterMissing`]/[`CoreError::FrontmatterParse`] on a malformed
/// review file.
pub fn delete_review(
    store: &mut impl Store,
    project: &str,
    review_id: &str,
    force: bool,
) -> Result<()> {
    let review_doc = crate::io::load_review(store, project, review_id)?;
    if !force && review_doc.frontmatter.state != ReviewState::Draft {
        return Err(Error::ReviewNotDraft(review_id.to_string()));
    }
    store.delete(&crate::kind::review_path(project, review_id))?;
    Ok(())
}

/// Lists a project's reviews matching `filter`, newest first.
///
/// This is the listing `rdm review list` and rdm-server's review list
/// return. Ordering is part of the contract: reviews are sorted by their
/// `created` timestamp, most recent first, with ties broken by review id
/// (descending), so the first entry is always the newest match. Callers
/// that need the stable id order (links, search, the change-request queue)
/// use [`list_reviews`](crate::io::list_reviews) instead.
///
/// # Errors
///
/// Returns whatever [`list_reviews`](crate::io::list_reviews) returns.
pub fn query_reviews(
    store: &impl Store,
    project: &str,
    filter: &ReviewFilter,
) -> Result<Vec<(String, Document<Review>)>> {
    let mut reviews = filter_reviews(crate::io::list_reviews(store, project)?, filter);
    reviews.sort_by(|(a_id, a), (b_id, b)| {
        b.frontmatter
            .created
            .cmp(&a.frontmatter.created)
            .then_with(|| b_id.cmp(a_id))
    });
    Ok(reviews)
}

/// A finding settled on a phase or task: a comment of one of its change
/// reviews that was resolved `wont-fix` with a reply.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettledComment {
    /// The id of the review the comment is on.
    pub review: String,
    /// The comment's id within that review.
    pub comment: u32,
    /// The commit that review reviewed.
    pub head: String,
    /// The comment's text.
    pub body: String,
    /// The reply that settled it. [`settled_comments`] lists no comment
    /// without one.
    pub reply: Option<String>,
}

/// One change review of an item, as [`change_reviews_of`] selects it.
struct ItemReview {
    /// The review's id.
    id: String,
    /// The commit it reviewed.
    head: String,
    /// Its comments, in order.
    comments: Vec<ReviewComment>,
}

/// The change reviews of `item`, from the oldest to the newest (by
/// `created`, ties broken by id).
///
/// A change review belongs to the item whose plan it records in
/// `implements`. Every plan of the item counts, whatever its status, so a
/// record outlives the plan it was made under; a review that records no
/// plan belongs to no item. A draft is no review yet: a save that was cut off
/// leaves one behind, and the next save writes the same findings again. No
/// anchor is resolved, so no source repository is needed.
///
/// docs/specs/review/gating-comments.md#listing: this is where
/// a draft is left out, and where the reviews of superseded plans are kept.
///
/// `item` is compared as `plan.list` compares it
/// ([`PlanItems::plans_implementing`]): a phase may be named by its number,
/// and an item that does not exist has no review.
fn change_reviews_of<S: Store + Calls>(
    store: &mut S,
    project: &str,
    item: &ItemRef,
) -> Result<Vec<ItemReview>> {
    let plans: Vec<ItemRef> = PlanItems::new(&mut *store)
        .plans_implementing(project, item, None)?
        .into_iter()
        .map(|plan| ItemRef::Plan { slug: plan.slug })
        .collect();
    if plans.is_empty() {
        return Ok(Vec::new());
    }
    let mut reviews = crate::io::list_reviews(store, project)?;
    reviews.sort_by(|(a_id, a), (b_id, b)| {
        (a.frontmatter.created, a_id).cmp(&(b.frontmatter.created, b_id))
    });
    Ok(reviews
        .into_iter()
        .filter_map(|(id, doc)| {
            let review = doc.frontmatter;
            if review.state == ReviewState::Draft {
                return None;
            }
            let ReviewTarget::Change { head, .. } = review.target else {
                return None;
            };
            review
                .implements
                .is_some_and(|plan| plans.contains(&plan))
                .then_some(ItemReview {
                    id,
                    head,
                    comments: review.comments,
                })
        })
        .collect())
}

/// Lists the findings settled on `item`: every comment resolved `wont-fix`
/// with a reply on a change review of `item`, from the oldest review to the
/// newest (by `created`, ties broken by id) and in comment order within one.
///
/// A comment closed without a reply, or with a blank one, is not listed:
/// nothing says why it was closed, so there is no decision to repeat. A
/// review workflow closes that way the findings it recorded but dropped.
///
/// A change review belongs to the item whose plan it records in
/// `implements`, and every plan of the item counts, whatever its status, so
/// a decision outlives the plan it was made under. Whether the review is still
/// open is not asked: the comment's status is the decision. An item that does
/// not exist has nothing settled.
///
/// # Errors
///
/// Returns [`Error::Host`] with `plan.list`'s error, or whatever
/// [`list_reviews`](crate::io::list_reviews) returns.
pub fn settled_comments<S: Store + Calls>(
    store: &mut S,
    project: &str,
    item: &ItemRef,
) -> Result<Vec<SettledComment>> {
    let mut settled = Vec::new();
    for ItemReview { id, head, comments } in change_reviews_of(store, project, item)? {
        settled.extend(
            comments
                .into_iter()
                .filter(|comment| {
                    comment.status == ReviewCommentStatus::WontFix
                        && comment
                            .reply
                            .as_deref()
                            .is_some_and(|reply| !reply.trim().is_empty())
                })
                .map(|comment| SettledComment {
                    review: id.clone(),
                    comment: comment.id,
                    head: head.clone(),
                    body: comment.body,
                    reply: comment.reply,
                }),
        );
    }
    Ok(settled)
}

/// A comment that held a phase's or task's change back: a
/// [`gating`](ReviewComment::gating) comment of one of its change reviews.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GatingComment {
    /// The id of the review the comment is on.
    pub review: String,
    /// The comment's id within that review.
    pub comment: u32,
    /// The commit that review reviewed.
    pub head: String,
    /// The comment's resolution status.
    pub status: ReviewCommentStatus,
    /// The comment's text.
    pub body: String,
    /// The reply it was resolved with, if any.
    pub reply: Option<String>,
}

/// Lists the gating comments of `item`, whatever became of them: those of
/// every change review of `item`, from the oldest review to the newest and
/// in comment order within one. The reviews are the ones
/// [`settled_comments`] reads, so those under a superseded plan count too, and
/// drafts do not.
///
/// # Errors
///
/// Returns [`Error::Host`] with `plan.list`'s error, or whatever
/// [`list_reviews`](crate::io::list_reviews) returns.
pub fn gating_comments<S: Store + Calls>(
    store: &mut S,
    project: &str,
    item: &ItemRef,
) -> Result<Vec<GatingComment>> {
    let reviews = change_reviews_of(store, project, item)?;
    Ok(reviews
        .into_iter()
        .flat_map(|ItemReview { id, head, comments }| {
            comments
                .into_iter()
                .filter(|comment| comment.gating)
                .map(move |comment| GatingComment {
                    review: id.clone(),
                    comment: comment.id,
                    head: head.clone(),
                    status: comment.status,
                    body: comment.body,
                    reply: comment.reply,
                })
        })
        .collect())
}

/// Open-review / open-comment tallies for a single roadmap or task.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ReviewCounts {
    /// Number of open ([`ReviewState::Submitted`]) reviews on the item.
    pub open_reviews: usize,
    /// Number of open (non-terminal) comments across those reviews.
    pub open_comments: usize,
}

/// Per-target open-review aggregates: roadmap slug → counts and task slug →
/// counts.
///
/// Phase-targeted reviews roll up into their **parent roadmap's** counts —
/// listing surfaces (`INDEX.md` and the web list pages) have one row per
/// roadmap, and both must report the same numbers, so this is the single
/// counting shape they all consume.
#[derive(Debug, Clone, Default)]
pub struct OpenReviewCounts {
    /// Roadmap slug → counts. Phase-targeted reviews are included under
    /// their parent roadmap's slug.
    pub roadmaps: std::collections::HashMap<String, ReviewCounts>,
    /// Task slug → counts.
    pub tasks: std::collections::HashMap<String, ReviewCounts>,
}

/// Aggregates open reviews and their open comments per target.
///
/// Only [`ReviewState::Submitted`] reviews count as open: drafts are not yet
/// feedback and terminal reviews (`addressed`/`dismissed`) are resolved.
/// Within a counted review, only comments whose status is not terminal add
/// to `open_comments`. Phase-targeted reviews roll up into their parent
/// roadmap's entry (see [`OpenReviewCounts`]). Dangling targets
/// (renamed/deleted items) are harmless: nothing looks them up.
///
/// This is the shared counting pass behind both `INDEX.md` generation and
/// the web list pages — they must never disagree.
///
/// # Errors
///
/// Returns [`CoreError::InvalidStoredChangeRevision`] for malformed resolved change
/// identities (head or present base must be 40 lowercase ASCII hex characters).
///
/// Returns [`CoreError::ProjectNotFound`] if the project does not exist,
/// [`CoreError::Io`] if the reviews directory cannot be read, or
/// [`CoreError::FrontmatterMissing`]/[`CoreError::FrontmatterParse`] if a review
/// file is malformed.
pub fn count_open_reviews(store: &impl Store, project: &str) -> Result<OpenReviewCounts> {
    Ok(count_open_reviews_in(&crate::io::list_reviews(
        store, project,
    )?))
}

/// [`count_open_reviews`] over an already-loaded review list, for callers
/// that need the full list *and* the counts without a second store pass.
#[must_use]
pub fn count_open_reviews_in(reviews: &[(String, Document<Review>)]) -> OpenReviewCounts {
    let mut counts = OpenReviewCounts::default();
    for (_, doc) in reviews {
        let review = &doc.frontmatter;
        if review.state != ReviewState::Submitted {
            continue;
        }
        let open_comments = review.open_comment_count();
        let (map, key) = match &review.target {
            ReviewTarget::Item(ItemRef::Roadmap { roadmap }) => (&mut counts.roadmaps, roadmap),
            ReviewTarget::Item(ItemRef::Phase { roadmap, .. }) => (&mut counts.roadmaps, roadmap),
            ReviewTarget::Item(ItemRef::Task { slug }) => (&mut counts.tasks, slug),
            // Plans have no counts bucket: `OpenReviewCounts` backs the
            // server's roadmap/task list pages, and plan list pages are out
            // of scope until rdm-server gains real plan support.
            ReviewTarget::Item(ItemRef::Plan { .. }) => continue,
            // Likewise: a change review belongs to no roadmap or task page.
            ReviewTarget::Change { .. } => continue,
        };
        let entry = map.entry(key.clone()).or_default();
        entry.open_reviews += 1;
        entry.open_comments += open_comments;
    }
    counts
}

/// The comments of one review that annotate the code location `query`
/// names, each with its number and coarsest true target
/// ([`comment_target`](crate::comment_target::comment_target)): for a commit
/// query, the commit-level comments of a `change/<sha>` review whose head is
/// that commit; for a path query, the range- and file-level comments on that
/// path of a `change/<sha>` review whose head is the pinned revision, when
/// there is one. A plan-document review targets its item, never a code
/// location, so it annotates nothing.
fn review_annotations(
    review: &Review,
    source: &dyn rdm_kernel::source::SourceRepo,
    query: &rdm_core::kind_links::AnnotationQuery,
) -> Vec<(u32, rdm_core::kind_links::CommentTarget)> {
    use rdm_core::kind_links::{AnnotationQuery, TargetLevel};

    let ReviewTarget::Change { head, .. } = &review.target else {
        return Vec::new();
    };
    let mut out = Vec::new();
    match query {
        AnnotationQuery::Commit { rev } => {
            if !rdm_core::model::revs_match(head, rev) {
                return out;
            }
            for comment in &review.comments {
                let target = crate::comment_target::comment_target(&source, review, comment);
                if target.level == TargetLevel::Commit {
                    out.push((comment.id, target));
                }
            }
        }
        AnnotationQuery::Path { path, pinned } => {
            if pinned
                .as_deref()
                .is_some_and(|pinned| !head.eq_ignore_ascii_case(pinned))
            {
                return out;
            }
            for comment in &review.comments {
                // Pre-filter before touching the repository, so git calls
                // stay proportional to matches rather than to the project's
                // size.
                let quotes_path = matches!(
                    &comment.anchor,
                    Some(Anchor::FileQuote { path: p, .. }) if p == path
                );
                if !quotes_path && comment.intended_path.as_deref() != Some(path) {
                    continue;
                }
                let target = crate::comment_target::comment_target(&source, review, comment);
                let on_path = matches!(
                    &target.link,
                    rdm_kernel::link::Link::Code { path: p, .. } if p == path
                );
                if matches!(target.level, TargetLevel::Range | TargetLevel::File) && on_path {
                    out.push((comment.id, target));
                }
            }
        }
    }
    out
}

/// Every review comment in `project` anchored on the code location `query`
/// names, as [`PartAnnotation`](rdm_core::kind_links::PartAnnotation)s on
/// `review/<id>`: reviews in ID order, comments in comment order.
///
/// This is the part half of a code-location reverse lookup;
/// `rdm_ext_links::ops::code_annotations` takes it as data and merges it
/// with the document links it finds itself.
///
/// # Errors
///
/// What loading a review raises when its stored text does not parse, or
/// the store's read errors.
pub fn comment_annotations(
    kinds: &rdm_kernel::kind::KindRegistry,
    store: &impl Store,
    source: &dyn rdm_kernel::source::SourceRepo,
    project: &str,
    query: &rdm_core::kind_links::AnnotationQuery,
) -> Result<Vec<rdm_core::kind_links::PartAnnotation>> {
    let mut found = kinds.enumerate(store, REVIEW, Some(ACTIVE), &[("project", project)])?;
    found.sort_by(|a, b| a.at.id().cmp(b.at.id()));
    let mut out = Vec::new();
    for doc in found {
        let review = crate::io::load_review(store, project, doc.at.id())?.frontmatter;
        for (part, target) in review_annotations(&review, source, query) {
            out.push(rdm_core::kind_links::PartAnnotation {
                document: doc.at.doc_ref(),
                part,
                target,
            });
        }
    }
    Ok(out)
}

/// Everything a read surface shows about a review's comments, from one pass
/// of [`resolve_review`].
///
/// `resolutions` and `targets` are parallel to `review.comments`.
/// `comment_notes` is parallel too, but may be empty: only a `change/` review
/// read against a source repository carries per-comment ineligibility notes.
#[derive(Debug, Clone, PartialEq)]
pub struct ReviewResolution {
    /// Where each comment's anchor resolves.
    pub resolutions: Vec<crate::anchor::ResolvedComment>,
    /// Per-comment ineligibility notes (see
    /// [`crate::change::change_anchor_ineligibility`]); empty when there are
    /// none to report.
    pub comment_notes: Vec<Option<String>>,
    /// Why source-repository verification was skipped, when it was. With no
    /// source at all this is `None` — only the caller knows why it had none,
    /// so the caller sets it (see [`resolve_review`]).
    pub source_note: Option<String>,
    /// Each comment's coarsest true target (see [`crate::comment_target`]).
    pub targets: Vec<rdm_core::kind_links::CommentTarget>,
}

/// Runs the whole per-review read — resolutions, per-comment notes, the
/// source note, and one [`CommentTarget`](rdm_core::kind_links::CommentTarget)
/// per comment — for a review of any target kind.
///
/// The one place a read surface dispatches on the review's target kind:
///
/// - a plan-document review (roadmap, phase, task, plan) resolves against
///   the plan store through [`crate::anchor::resolve_comments`] and ignores
///   `source` (callers pass `None`); every comment targets its plan item;
/// - a `change/` review with `Some(source)` resolves through
///   [`crate::change::resolve_change_review`] and targets through
///   [`crate::comment_target::comment_target`];
/// - a `change/` review with `None` leaves every comment unresolved with no
///   notes, and targets it fail-open — an intended path becomes an unverified
///   file, otherwise the commit.
///
/// **The source note with no source is the caller's**: only the caller knows
/// *why* it had no source (discovery failed, no local `source.repo`, a build
/// without git), so with `None` this leaves [`ReviewResolution::source_note`]
/// as `None` for the caller to fill in.
///
/// Infallible, like [`crate::anchor::resolve_comments`].
///
/// # Panics
///
/// Never panics.
///
/// # Examples
///
/// A change review read with no source repository still gives every comment
/// a target:
///
/// ```
/// use rdm_core::kind_links::TargetLevel;
/// use rdm_core::model::{AnchorState, ReviewTarget};
/// use rdm_ext_reviews::model::{Review, ReviewComment, ReviewCommentStatus, ReviewState};
/// use rdm_ext_reviews::ops::resolve_review;
/// use rdm_kernel::source::MemorySourceRepo;
/// use rdm_kernel::store::MemoryStore;
///
/// let head = "a".repeat(40);
/// let comment = ReviewComment {
///     id: 1,
///     doc: None,
///     status: ReviewCommentStatus::Open,
///     applied_commit: None,
///     applied_commit_repo: None,
///     anchor: None,
///     anchor_state: Some(AnchorState::OutsideHunk),
///     intended_path: Some("src/lib.rs".to_string()),
///     document: None,
///     body: "a finding".to_string(),
///     reply: None,
///     gating: false,
/// };
/// let review = Review {
///     id: "r1".to_string(),
///     author: "tester".to_string(),
///     target: ReviewTarget::Change { head: head.clone(), base: None },
///     state: ReviewState::Draft,
///     verdict: None,
///     created: rdm_kernel::Timestamp::now(),
///     submitted: None,
///     created_commit: None,
///     implements: None,
///     change_branch: None,
///     follows: None,
///     rechecked: Vec::new(),
///     guidance: None,
///     comments: vec![comment],
/// };
///
/// let reading = resolve_review(rdm_core::vocabulary::base_registry(), &MemoryStore::new(), "demo", &review, None::<&MemorySourceRepo>);
/// assert_eq!(reading.source_note, None);
/// assert_eq!(reading.targets[0].level, TargetLevel::File);
/// assert_eq!(reading.targets[0].link.to_string(), format!("rdm:src/src/lib.rs@{head}"));
/// assert!(reading.targets[0].unverified);
/// ```
#[must_use]
pub fn resolve_review(
    kinds: &rdm_kernel::kind::KindRegistry,
    store: &impl VersionedStore,
    project: &str,
    review: &Review,
    source: Option<&impl SourceRepo>,
) -> ReviewResolution {
    let targets = crate::comment_target::comment_targets(source, review);
    if !matches!(review.target, ReviewTarget::Change { .. }) {
        return ReviewResolution {
            resolutions: crate::anchor::resolve_comments(kinds, store, project, review),
            comment_notes: Vec::new(),
            source_note: None,
            targets,
        };
    }
    let (resolutions, comment_notes, source_note) = match source {
        Some(source) => crate::change::resolve_change_review(source, review),
        None => (unresolved(review), Vec::new(), None),
    };
    ReviewResolution {
        resolutions,
        comment_notes,
        source_note,
        targets,
    }
}

/// `review` read without looking anything up: every comment unresolved,
/// targeted as with no source repository, and `note` saying why nothing was
/// located.
///
/// For a listing whose output shows no positions, where locating every
/// comment would be the whole cost.
///
/// # Examples
///
/// ```
/// use rdm_core::model::{AnchorState, ReviewTarget};
/// use rdm_ext_reviews::anchor::Resolution;
/// use rdm_ext_reviews::model::{Review, ReviewComment, ReviewCommentStatus, ReviewState};
/// use rdm_ext_reviews::ops::unlocated_review;
///
/// let review = Review {
///     id: "r1".to_string(),
///     author: "tester".to_string(),
///     target: ReviewTarget::Change { head: "a".repeat(40), base: None },
///     state: ReviewState::Draft,
///     verdict: None,
///     created: rdm_kernel::Timestamp::now(),
///     submitted: None,
///     created_commit: None,
///     implements: None,
///     change_branch: None,
///     follows: None,
///     rechecked: Vec::new(),
///     guidance: None,
///     comments: vec![ReviewComment {
///         id: 1,
///         doc: None,
///         status: ReviewCommentStatus::Open,
///         applied_commit: None,
///         applied_commit_repo: None,
///         anchor: None,
///         anchor_state: Some(AnchorState::WholeDocument),
///         intended_path: None,
///         document: None,
///         body: "a finding".to_string(),
///         reply: None,
///         gating: false,
///     }],
/// };
/// let reading = unlocated_review(&review, "not located".to_string());
/// assert_eq!(reading.resolutions[0].resolution, Resolution::Unresolved);
/// assert_eq!(reading.source_note.as_deref(), Some("not located"));
/// ```
#[must_use]
pub fn unlocated_review(review: &Review, note: String) -> ReviewResolution {
    ReviewResolution {
        resolutions: unresolved(review),
        comment_notes: Vec::new(),
        source_note: Some(note),
        targets: crate::comment_target::comment_targets(
            None::<&rdm_kernel::source::MemorySourceRepo>,
            review,
        ),
    }
}

/// Every comment of `review`, unresolved.
fn unresolved(review: &Review) -> Vec<crate::anchor::ResolvedComment> {
    review
        .comments
        .iter()
        .map(|_| crate::anchor::ResolvedComment {
            resolution: crate::anchor::Resolution::Unresolved,
            quote: None,
        })
        .collect()
}

/// The per-review read `review show` and `review list` report: what
/// [`resolve_review`] answers for `review`, reading a `change/` review's
/// anchors through `source`.
///
/// `source` is what the caller found: `Ok(Some(_))` a source repository,
/// `Ok(None)` none to read, `Err(note)` none, with why — the note is
/// reported as the read's `source_note`. A review of any other target reads
/// no source, whatever `source` is.
pub fn read_review<S: SourceRepo>(
    kinds: &rdm_kernel::kind::KindRegistry,
    store: &impl VersionedStore,
    project: &str,
    review: &Review,
    source: std::result::Result<Option<&S>, String>,
) -> ReviewResolution {
    let no_source = None::<&S>;
    if !matches!(review.target, ReviewTarget::Change { .. }) {
        return resolve_review(kinds, store, project, review, no_source);
    }
    match source {
        Ok(source) => resolve_review(kinds, store, project, review, source),
        Err(note) => ReviewResolution {
            source_note: Some(note),
            ..resolve_review(kinds, store, project, review, no_source)
        },
    }
}

/// What `review show --format json` prints for review `review_id`: the
/// review with [`read_review`]'s resolutions, its summary and comment
/// bodies emptied under `no_body` (after the read, which needs them).
///
/// # Errors
///
/// As [`get_review`].
pub fn review_view<S: SourceRepo>(
    kinds: &rdm_kernel::kind::KindRegistry,
    store: &impl VersionedStore,
    project: &str,
    review_id: &str,
    no_body: bool,
    source: std::result::Result<Option<&S>, String>,
) -> Result<crate::json::ReviewJson> {
    let mut doc = get_review(store, project, review_id)?;
    let reading = read_review(kinds, store, project, &doc.frontmatter, source);
    if no_body {
        doc.body = String::new();
        for comment in &mut doc.frontmatter.comments {
            comment.body = String::new();
        }
    }
    Ok(crate::json::review_reading_to_json(
        review_id, &doc, reading,
    ))
}

/// A review summary or comment body as given: `None` when it is absent or
/// blank (whitespace only), which the review commands treat as no text.
#[must_use]
pub fn nonblank(text: Option<String>) -> Option<String> {
    text.filter(|t| !t.trim().is_empty())
}

/// Whether a submit's summary must be refused: a blank summary was given
/// (`raw` is `Some` but blank) while the review already has a non-empty
/// one, which a blank summary would otherwise silently keep.
#[must_use]
pub fn blank_summary_refused(raw: Option<&str>, existing_summary: &str) -> bool {
    raw.is_some_and(|b| b.trim().is_empty()) && !existing_summary.trim().is_empty()
}

/// One repository an applied commit may resolve in, as the caller found
/// it.
pub enum AppliedCommitCandidate<'a> {
    /// The repository could not be located; the text is why (the
    /// discovery failure's own).
    Unavailable(String),
    /// The repository is at this path, which is not a git checkout.
    NotAGitCheckout(String),
    /// A git checkout at `path`, whose revisions `resolve` resolves to a
    /// full commit SHA (`None` when one does not resolve).
    Checkout {
        /// Where the checkout is.
        path: String,
        /// Resolves a revision in it.
        resolve: &'a dyn Fn(&str) -> rdm_core::error::Result<Option<String>>,
    },
}

/// Why an applied commit did not resolve in one candidate repository.
enum AppliedCommitMiss {
    Unavailable(String),
    NotAGitCheckout(String),
    DidNotResolve(String),
}

/// Whether `rev` is commit-shaped — a hex SHA or a SHA prefix of at least
/// seven characters — rather than a name such as `HEAD` or a branch: the
/// commit link's grammar.
#[must_use]
pub fn is_commit_shaped(rev: &str) -> bool {
    matches!(
        rdm_kernel::link::parse_in(&rdm_kernel::KindRegistry::new(), &format!("rdm:src@{rev}")),
        Ok(rdm_kernel::link::Link::Commit { .. })
    )
}

/// Resolves `applied_commit`'s value `sha` for a review of
/// `target`: in the repository the target's kind implies first (the source
/// repository for `change/`, the plan repo otherwise), then — for a
/// commit-shaped `sha` only — in the other, returning the full SHA and the
/// repository it resolved in. A later candidate's hit counts only when the
/// resolved SHA begins with `sha`.
///
/// # Errors
///
/// A candidate's own resolution failure (git failed in a checkout, or the
/// candidate refuses how `sha` is written). When `sha` resolves nowhere, the
/// inner `Err` is the refusal naming every place looked, by role and path, and
/// what happened there.
pub fn resolve_applied_commit(
    target: &ReviewTarget,
    sha: &str,
    plan: AppliedCommitCandidate<'_>,
    source: AppliedCommitCandidate<'_>,
) -> Result<std::result::Result<(String, CommitRepo), String>> {
    let candidates = match crate::model::CommitRepo::implied_by(target) {
        CommitRepo::Source => [(CommitRepo::Source, source), (CommitRepo::Plan, plan)],
        CommitRepo::Plan => [(CommitRepo::Plan, plan), (CommitRepo::Source, source)],
    };
    let primary_only = !is_commit_shaped(sha);
    let tried = if primary_only { 1 } else { candidates.len() };
    let mut misses = Vec::new();
    for (index, (repo, candidate)) in candidates.into_iter().take(tried).enumerate() {
        match candidate {
            AppliedCommitCandidate::Unavailable(reason) => {
                misses.push((repo, AppliedCommitMiss::Unavailable(reason)));
            }
            AppliedCommitCandidate::NotAGitCheckout(path) => {
                misses.push((repo, AppliedCommitMiss::NotAGitCheckout(path)));
            }
            AppliedCommitCandidate::Checkout { path, resolve } => match resolve(sha)? {
                Some(resolved) if index == 0 || resolved.starts_with(&sha.to_ascii_lowercase()) => {
                    return Ok(Ok((resolved, repo)));
                }
                _ => misses.push((repo, AppliedCommitMiss::DidNotResolve(path))),
            },
        }
    }
    Ok(Err(applied_commit_refusal(sha, &misses, primary_only)))
}

/// The refusal text for an applied commit that resolved in none of the
/// repositories looked in (`misses`, in the order they were tried).
fn applied_commit_refusal(
    sha: &str,
    misses: &[(CommitRepo, AppliedCommitMiss)],
    primary_only: bool,
) -> String {
    let role = |repo: &CommitRepo| match repo {
        CommitRepo::Plan => "the plan repo",
        CommitRepo::Source => "the project's configured source repo",
    };
    let places: Vec<String> = misses
        .iter()
        .map(|(repo, miss)| match miss {
            AppliedCommitMiss::DidNotResolve(path) => format!("{} at '{path}'", role(repo)),
            AppliedCommitMiss::NotAGitCheckout(path) => {
                format!("{} at '{path}' (which is not a git checkout)", role(repo))
            }
            AppliedCommitMiss::Unavailable(reason) => {
                format!("{} (not available: {reason})", role(repo))
            }
        })
        .collect();
    let mut message = format!(
        "`applied_commit` '{sha}' does not resolve to a commit in {}",
        places.join(" or in ")
    );
    if primary_only {
        message.push_str(
            " — a name such as HEAD or a branch is resolved only in the repository the review targets; pass the commit's SHA to have the other repository checked too",
        );
    } else if misses
        .iter()
        .any(|(_, miss)| matches!(miss, AppliedCommitMiss::DidNotResolve(_)))
    {
        message.push_str(
            " — if this is an abbreviated SHA, it may be ambiguous; try a longer prefix or the full SHA",
        );
    }
    message
}

/// The target of a `change/` review being started, resolved in `source`:
/// as a follow-up of review `follows` (its id and the head it reviewed) —
/// the new range starts where that one ended — or else with `base` (or the
/// merge base with the project's source default branch, falling back to
/// `config_default`), together with the branch the change is on.
///
/// # Errors
///
/// As [`crate::change::resolve_change_target`] /
/// [`crate::change::resolve_follow_up_target`]; a non-`change/` `parsed`
/// is [`CoreError::InvalidReviewTargetRef`].
pub fn change_target(
    store: &impl Store,
    project: &str,
    source: &impl crate::change::ChangeSource,
    parsed: &ReviewTarget,
    base: Option<&str>,
    follows: Option<(&str, &str)>,
    config_default: &str,
) -> Result<(ReviewTarget, Option<String>)> {
    let ReviewTarget::Change { head: rev, .. } = parsed else {
        return Err(CoreError::InvalidReviewTargetRef(parsed.label()).into());
    };
    match follows {
        Some((followed_id, followed_head)) => {
            crate::change::resolve_follow_up_target(source, rev, followed_id, followed_head)
        }
        None => {
            let default_branch =
                rdm_extkit::status::source_default_branch(store, project, Some(config_default));
            crate::change::resolve_change_target(source, rev, base, &default_branch)
        }
    }
}

/// What `review start` was asked beyond its target: the inputs that apply
/// only to a `change/` review.
#[derive(Debug, Clone, Copy, Default)]
pub struct StartRequest<'a> {
    /// The change's base, when given (`--base`).
    pub base: Option<&'a str>,
    /// The plan the change implements, or the roadmap whose rebased commits
    /// it is, as given (`--implements`). A plan is inferred from the
    /// invoking checkout when omitted; a roadmap never is.
    pub implements: Option<&'a str>,
    /// The id of the change review this one follows (`--follows`).
    pub follows: Option<&'a str>,
}

/// What [`start_target`] resolved: the review's target, the branch a
/// change is on, and the plan it implements — or the item to infer that
/// plan from, which [`resolve_implements`] reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartTarget {
    /// The review's target.
    pub target: ReviewTarget,
    /// The branch a `change/` target is on, when it is on one.
    pub change_branch: Option<String>,
    /// The plan or roadmap a `change/` review names; `None` for any other target,
    /// for a follow-up given no `implements` (it inherits the followed
    /// review's plan), and until [`resolve_implements`] has inferred it
    /// from [`infer_from`](Self::infer_from).
    pub implements: Option<ItemRef>,
    /// The invoking checkout's phase or task, whose one approved plan a
    /// `change/` review given neither `implements` nor `follows`
    /// implements; `None` otherwise.
    pub infer_from: Option<ItemRef>,
}

/// The environment `review start` runs in, as [`start_target`] asks it.
/// Each question is asked only when the composition needs its answer, so
/// a review of a plan item never touches the environment.
pub trait StartEnv {
    /// The error the surface reports.
    type Error;
    /// The repository a `change/` review reads.
    type Source: crate::change::ChangeSource;

    /// A review or core error as the surface reports it.
    fn core(&self, err: Error) -> Self::Error;

    /// The project's source repository, or why there is none.
    ///
    /// # Errors
    ///
    /// Why there is no source repository to read.
    fn source(&self) -> std::result::Result<Self::Source, Self::Error>;

    /// The default branch the project's configuration names, the fallback
    /// beneath the project's `source.default_branch`.
    ///
    /// # Errors
    ///
    /// An invalid configured value.
    fn default_branch(&self) -> std::result::Result<String, Self::Error>;

    /// The plan item the invoking checkout is a worktree for — read from
    /// its rdm marker, else from its branch name — or `None` when it is not
    /// on one.
    ///
    /// # Errors
    ///
    /// Why the checkout's item could not be read.
    fn checkout_item(&self) -> std::result::Result<Option<ItemRef>, String>;
}

/// Resolves what `review start` records, given its `parsed` target and
/// `request`.
///
/// Any target but `change/<sha>` refuses a `base`, `implements` or
/// `follows`, and is otherwise recorded as given. A `change/` target is
/// resolved in `env`'s source by [`change_target`]: as a follow-up of
/// `follows` (its base the followed review's head), or else against `base`
/// or the project's default branch. Its plan is `implements` when given; a
/// follow-up given none inherits its plan; otherwise the invoking
/// checkout's item, which must be a phase or task, is returned as
/// [`StartTarget::infer_from`], for [`resolve_implements`] to infer its
/// one approved plan from.
///
/// # Errors
///
/// [`Error::ReviewBaseNotApplicable`],
/// [`Error::ReviewImplementsNotApplicable`] or
/// [`Error::ReviewFollowsNotApplicable`] on a non-`change/` target; the
/// followed review's, `env`'s and [`change_target`]'s errors; an invalid
/// `implements` ([`parse_implements_reference`]); and, given neither
/// `implements` nor `follows`, [`Error::ReviewImplementsNoWorktree`] when
/// the invoking checkout is on no plan item,
/// [`Error::ReviewImplementsUnreadableWorktree`] when its item cannot be
/// read, or [`Error::ReviewImplementsWholeRoadmap`] when that item is a
/// roadmap. The plan is not inferred here, so
/// [`Error::ReviewImplementsNoApprovedPlan`] and
/// [`Error::ReviewImplementsAmbiguous`] come from [`resolve_implements`].
pub fn start_target<E: StartEnv>(
    store: &impl Store,
    project: &str,
    parsed: ReviewTarget,
    request: StartRequest<'_>,
    env: &E,
) -> std::result::Result<StartTarget, E::Error> {
    let core = |err: Error| env.core(err);
    if !matches!(parsed, ReviewTarget::Change { .. }) {
        if request.base.is_some() {
            return Err(core(Error::ReviewBaseNotApplicable));
        }
        if request.implements.is_some() {
            return Err(core(Error::ReviewImplementsNotApplicable(parsed.label())));
        }
        if request.follows.is_some() {
            return Err(core(Error::ReviewFollowsNotApplicable(parsed.label())));
        }
        return Ok(StartTarget {
            target: parsed,
            change_branch: None,
            implements: None,
            infer_from: None,
        });
    }
    let (target, change_branch) = match request.follows {
        // A follow-up's base is the followed review's head, never `base`
        // and never a merge base. Its head is read before the source, so
        // an unknown id is reported as such wherever the call runs.
        Some(followed_id) => {
            let followed_head = followed_review_head(store, project, followed_id).map_err(core)?;
            let source = env.source()?;
            change_target(
                store,
                project,
                &source,
                &parsed,
                None,
                Some((followed_id, &followed_head)),
                "",
            )
            .map_err(core)?
        }
        None => {
            let source = env.source()?;
            let config_default = env.default_branch()?;
            change_target(
                store,
                project,
                &source,
                &parsed,
                request.base,
                None,
                &config_default,
            )
            .map_err(core)?
        }
    };
    let (implements, infer_from) = match (request.implements, request.follows) {
        (Some(raw), _) => (Some(parse_implements_reference(raw).map_err(core)?), None),
        // A follow-up inherits the followed review's plan, so nothing is
        // inferred from the checkout.
        (None, Some(_)) => (None, None),
        (None, None) => (None, Some(checkout_item_to_infer_from(env).map_err(core)?)),
    };
    Ok(StartTarget {
        target,
        change_branch,
        implements,
        infer_from,
    })
}

/// The invoking checkout's item, whose plan a `change/` review given
/// neither `implements` nor `follows` implements: it must be a phase or a
/// task.
fn checkout_item_to_infer_from<E: StartEnv>(env: &E) -> Result<ItemRef> {
    let item = match env.checkout_item() {
        Ok(Some(item)) => item,
        Ok(None) => return Err(Error::ReviewImplementsNoWorktree),
        Err(why) => return Err(Error::ReviewImplementsUnreadableWorktree(why)),
    };
    if let ItemRef::Roadmap { roadmap } = item {
        return Err(Error::ReviewImplementsWholeRoadmap(roadmap));
    }
    Ok(item)
}

/// Fills `start`'s `implements` from its [`StartTarget::infer_from`]: the
/// one approved plan that item has ([`infer_implemented_plan`]), read
/// through `calls`. A `start` with nothing to infer from is left as it is.
///
/// `review start` runs it right after [`start_target`], so the inference
/// stays the last step of resolving what a review records.
///
/// # Errors
///
/// As [`infer_implemented_plan`].
pub fn resolve_implements(
    calls: &mut impl Calls,
    project: &str,
    start: &mut StartTarget,
) -> Result<()> {
    if let Some(item) = &start.infer_from {
        start.implements = Some(infer_implemented_plan(calls, project, item)?);
    }
    Ok(())
}

/// Infers the single `approved` plan `target` implements, as the
/// `plan/<slug>` reference a `change/` review records in `implements`.
///
/// This is the domain rule behind an omitted `--implements`: exactly one
/// approved plan is unambiguous and is used; zero and many are both
/// actionable, *matchable* errors rather than a guess, matching the
/// treatment [`Error::ReviewImplementsInvalidKind`] and
/// [`Error::ReviewImplementsNotApplicable`] already give the explicit
/// failure modes. Inference is deliberately restricted to approved plans;
/// an *explicit* `--implements` is accepted whatever the named plan's
/// status, because the operator asked for it.
///
/// # Errors
///
/// Returns [`Error::ReviewImplementsNoApprovedPlan`] when `target` has no
/// approved plan, [`Error::ReviewImplementsAmbiguous`] (listing every
/// candidate) when it has more than one, or [`Error::Host`] with
/// `plan.list`'s error, read through `calls`
/// ([`PlanItems::plans_implementing`]).
pub fn infer_implemented_plan(
    calls: &mut impl Calls,
    project: &str,
    target: &ItemRef,
) -> Result<ItemRef> {
    let approved: Vec<String> = PlanItems::new(&mut *calls)
        .plans_implementing(project, target, Some(APPROVED_PLAN))?
        .into_iter()
        .map(|plan| plan.slug)
        .collect();
    match approved.as_slice() {
        [slug] => Ok(ItemRef::Plan { slug: slug.clone() }),
        [] => Err(Error::ReviewImplementsNoApprovedPlan(target.label())),
        many => Err(Error::ReviewImplementsAmbiguous {
            item: target.label(),
            candidates: many.iter().map(|slug| format!("rdm:plan/{slug}")).collect(),
        }),
    }
}

/// Parses an explicit `--implements` reference into the `plan/<slug>` or
/// `roadmap/<slug>` it must name.
///
/// Accepts both the canonical `rdm:` URI and the bare reference — the prefix
/// is stripped before parsing — and rejects every other kind, so `--implements phase/x/y` fails with the
/// same matchable error as `--implements nonsense`.
///
/// # Errors
///
/// Returns [`Error::ReviewImplementsInvalidKind`] when `raw` does not parse
/// as a reference at all, or parses as any kind other than a plan or a
/// roadmap.
pub fn parse_implements_reference(raw: &str) -> Result<ItemRef> {
    let stripped = raw.strip_prefix("rdm:").unwrap_or(raw);
    let parsed: ReviewTarget = stripped
        .parse()
        .map_err(|_| Error::ReviewImplementsInvalidKind(raw.to_string()))?;
    match parsed {
        ReviewTarget::Item(item @ (ItemRef::Plan { .. } | ItemRef::Roadmap { .. })) => Ok(item),
        other => Err(Error::ReviewImplementsInvalidKind(other.label())),
    }
}

/// Plans written as the plan kind's typed view, for tests that need one
/// without the plans extension, and a host serving the plan operations
/// from the real plans extension.
#[cfg(test)]
pub(crate) mod test_plan {
    use rdm_core::document::Document;
    use rdm_core::item_ref::ItemRef;
    use rdm_ext_plans::model::{Plan, PlanStatus};
    use rdm_kernel::frontmatter::UnknownKeys;
    use rdm_kernel::store::Store;

    /// A host over the base registry and the plans extension, whose
    /// `plan.list` and `plan.apply-verdict` answer for the plans a test
    /// writes to its store.
    pub(crate) fn plans_host() -> rdm_host::ExtensionHost<'static> {
        rdm_host::ExtensionHost::builder(rdm_core::vocabulary::base_registry())
            .extension(Box::new(rdm_ext_plans::PlansExtension::new()))
            .build()
    }

    /// Writes plan `slug` of `project`, implementing `implements`, with
    /// `status`.
    pub(crate) fn write(
        store: &mut impl Store,
        project: &str,
        slug: &str,
        implements: ItemRef,
        supersedes: Option<ItemRef>,
        status: PlanStatus,
    ) {
        let day = jiff::civil::date(2026, 7, 1);
        rdm_ext_plans::io::write_plan(
            store,
            project,
            slug,
            &Document {
                frontmatter: Plan {
                    project: project.to_string(),
                    plan: slug.to_string(),
                    title: "A plan".to_string(),
                    implements,
                    supersedes,
                    status,
                    created: day,
                    updated: day,
                },
                body: "## Approach\n\nDetails.\n".to_string(),
                unknown: UnknownKeys::default(),
            },
        )
        .expect("write the plan");
    }
}

#[cfg(test)]
mod start_target_tests {
    use super::*;
    use crate::change::MemoryChangeSource;
    use rdm_core::document::Document;
    use rdm_core::model::Project;
    use rdm_ext_plans::model::PlanStatus;
    use rdm_kernel::source::MemorySourceRepo;
    use rdm_kernel::store::MemoryStore;

    const HEAD: &str = "1111111111111111111111111111111111111111";
    const BASE: &str = "2222222222222222222222222222222222222222";

    /// A `review start` environment with a fixed source, default branch and
    /// checkout item; `asked` records whether the checkout was asked.
    struct Env {
        item: std::result::Result<Option<ItemRef>, String>,
        asked: std::cell::Cell<bool>,
    }

    impl Env {
        fn on(item: std::result::Result<Option<ItemRef>, String>) -> Env {
            Env {
                item,
                asked: std::cell::Cell::new(false),
            }
        }
    }

    impl StartEnv for Env {
        type Error = Error;
        type Source = MemoryChangeSource;

        fn core(&self, err: Error) -> Error {
            err
        }

        fn source(&self) -> Result<MemoryChangeSource> {
            Ok(MemoryChangeSource::new(
                MemorySourceRepo::new()
                    .with_rev(HEAD, HEAD)
                    .with_rev(BASE, BASE),
            )
            .with_merge_base(HEAD, "main", BASE)
            .with_branch("task/fix-login"))
        }

        fn default_branch(&self) -> Result<String> {
            Ok("main".to_string())
        }

        fn checkout_item(&self) -> std::result::Result<Option<ItemRef>, String> {
            self.asked.set(true);
            self.item.clone()
        }
    }

    /// Project `test` with task `fix-login`, which `plan-a` (approved)
    /// implements.
    fn store() -> MemoryStore {
        let mut store = MemoryStore::new();
        let project = Document {
            frontmatter: Project {
                name: "test".to_string(),
                title: "Test".to_string(),
                source: None,
            },
            body: String::new(),
            unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
        };
        store
            .write(
                &rdm_core::paths::project_md_path("test"),
                project.render().unwrap(),
            )
            .unwrap();
        rdm_extkit::test_support::seed::seed_task(
            &mut store,
            rdm_extkit::test_support::seed::SeedTask {
                project: "test",
                slug: "fix-login",
                title: "Fix login",
                ..Default::default()
            },
        )
        .expect("write the task");
        test_plan::write(
            &mut store,
            "test",
            "plan-a",
            task(),
            None,
            PlanStatus::Approved,
        );
        store
    }

    fn task() -> ItemRef {
        ItemRef::Task {
            slug: "fix-login".to_string(),
        }
    }

    fn change() -> ReviewTarget {
        ReviewTarget::Change {
            head: HEAD.to_string(),
            base: None,
        }
    }

    fn start(target: ReviewTarget, request: StartRequest<'_>, env: &Env) -> Result<StartTarget> {
        start_target(&store(), "test", target, request, env)
    }

    #[test]
    fn a_plan_item_target_refuses_every_change_only_input_and_reads_nothing() {
        let env = Env::on(Ok(Some(task())));
        let cases = [
            (
                StartRequest {
                    base: Some("main"),
                    ..StartRequest::default()
                },
                Error::ReviewBaseNotApplicable,
            ),
            (
                StartRequest {
                    implements: Some("rdm:plan/plan-a"),
                    ..StartRequest::default()
                },
                Error::ReviewImplementsNotApplicable("task/fix-login".to_string()),
            ),
            (
                StartRequest {
                    follows: Some("r1"),
                    ..StartRequest::default()
                },
                Error::ReviewFollowsNotApplicable("task/fix-login".to_string()),
            ),
        ];
        for (request, expected) in cases {
            let err = start(ReviewTarget::from(task()), request, &env).unwrap_err();
            assert_eq!(err.to_string(), expected.to_string());
        }
        let started = start(ReviewTarget::from(task()), StartRequest::default(), &env).unwrap();
        assert_eq!(
            started,
            StartTarget {
                target: ReviewTarget::from(task()),
                change_branch: None,
                implements: None,
                infer_from: None,
            }
        );
        assert!(
            !env.asked.get(),
            "a plan-item review never asks the checkout"
        );
    }

    #[test]
    fn a_change_target_infers_its_plan_from_the_checkouts_item() {
        let env = Env::on(Ok(Some(task())));
        let mut store = store();
        let mut started =
            start_target(&store, "test", change(), StartRequest::default(), &env).unwrap();
        assert_eq!(started.infer_from, Some(task()));
        let mut host = test_plan::plans_host();
        resolve_implements(
            &mut rdm_extkit::items::Hosted::new(
                &mut store,
                &mut host,
                rdm_host::CallContext::new(None),
            ),
            "test",
            &mut started,
        )
        .unwrap();
        assert_eq!(
            started,
            StartTarget {
                target: ReviewTarget::Change {
                    head: HEAD.to_string(),
                    base: Some(BASE.to_string()),
                },
                change_branch: Some("task/fix-login".to_string()),
                implements: Some(ItemRef::Plan {
                    slug: "plan-a".to_string()
                }),
                infer_from: Some(task()),
            }
        );
    }

    #[test]
    fn an_explicit_implements_is_not_inferred() {
        let env = Env::on(Ok(None));
        let started = start(
            change(),
            StartRequest {
                implements: Some("plan/other"),
                ..StartRequest::default()
            },
            &env,
        )
        .unwrap();
        assert_eq!(
            started.implements,
            Some(ItemRef::Plan {
                slug: "other".to_string()
            })
        );
        assert!(!env.asked.get());
    }

    #[test]
    fn inference_refuses_a_checkout_with_no_single_plan_item() {
        let cases = [
            (Ok(None), Error::ReviewImplementsNoWorktree),
            (
                Err("bad marker".to_string()),
                Error::ReviewImplementsUnreadableWorktree("bad marker".to_string()),
            ),
            (
                Ok(Some(ItemRef::Roadmap {
                    roadmap: "alpha".to_string(),
                })),
                Error::ReviewImplementsWholeRoadmap("alpha".to_string()),
            ),
        ];
        for (item, expected) in cases {
            let err = start(change(), StartRequest::default(), &Env::on(item)).unwrap_err();
            assert_eq!(err.to_string(), expected.to_string());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ReviewCommitRef, ReviewState};
    use rdm_core::model::parse_review_target_ref;
    use rdm_core::model::{Project, ReviewTarget};
    use rdm_core::ops::id::MAX_ID_ATTEMPTS;
    use rdm_ext_plans::model::PlanStatus;
    use rdm_kernel::store::MemoryStore;

    fn setup_store() -> MemoryStore {
        let mut store = MemoryStore::new();
        let project_doc = Document {
            frontmatter: Project {
                name: "test".to_string(),
                title: "Test Project".to_string(),
                source: None,
            },
            body: String::new(),
            unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
        };
        store
            .write(
                &rdm_core::paths::project_md_path("test"),
                project_doc.render().unwrap(),
            )
            .unwrap();
        store
    }

    fn sample_review(id: &str) -> Document<Review> {
        Document {
            frontmatter: Review {
                id: id.to_string(),
                author: "ed".to_string(),
                target: ReviewTarget::Item(ItemRef::Task {
                    slug: "fix-login".to_string(),
                }),
                state: ReviewState::Draft,
                verdict: None,
                created: "2026-07-01T14:30:00Z".parse().unwrap(),
                submitted: None,
                created_commit: None,
                comments: vec![],
                implements: None,
                change_branch: None,
                follows: None,
                rechecked: Vec::new(),
                guidance: None,
            },
            body: "Review summary.".to_string(),
            unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
        }
    }

    #[test]
    fn list_reviews_sorted_by_id() {
        let mut store = setup_store();
        for id in [
            "2026-07-01-1430-zz99",
            "2026-06-30-0900-aa11",
            "2026-07-01-0800-mm55",
        ] {
            let doc = sample_review(id);
            crate::io::write_review(&mut store, "test", id, &doc).unwrap();
        }
        let reviews = crate::io::list_reviews(&store, "test").unwrap();
        assert_eq!(reviews.len(), 3);
        assert_eq!(reviews[0].0, "2026-06-30-0900-aa11");
        assert_eq!(reviews[1].0, "2026-07-01-0800-mm55");
        assert_eq!(reviews[2].0, "2026-07-01-1430-zz99");
        assert_eq!(reviews[0].1.frontmatter.id, "2026-06-30-0900-aa11");
    }

    fn write_review_created(store: &mut MemoryStore, id: &str, author: &str, created: Timestamp) {
        let mut doc = sample_review(id);
        doc.frontmatter.author = author.to_string();
        doc.frontmatter.created = created;
        crate::io::write_review(store, "test", id, &doc).unwrap();
    }

    fn query_ids(store: &MemoryStore, filter: &ReviewFilter) -> Vec<String> {
        query_reviews(store, "test", filter)
            .unwrap()
            .into_iter()
            .map(|(id, _)| id)
            .collect()
    }

    #[test]
    fn query_reviews_newest_first() {
        let mut store = setup_store();
        let at = |h| format!("2026-07-01T{h:02}:00:00Z").parse().unwrap();
        // Ids deliberately disagree with `created`, so the order is visibly
        // not the id order.
        write_review_created(&mut store, "2026-07-01-0100-cccc", "ed", at(9));
        write_review_created(&mut store, "2026-07-01-0200-bbbb", "ed", at(11));
        write_review_created(&mut store, "2026-07-01-0300-aaaa", "ed", at(10));
        assert_eq!(
            query_ids(&store, &ReviewFilter::default()),
            vec![
                "2026-07-01-0200-bbbb",
                "2026-07-01-0300-aaaa",
                "2026-07-01-0100-cccc"
            ]
        );
    }

    #[test]
    fn query_reviews_ties_broken_by_id_descending() {
        let mut store = setup_store();
        let at = "2026-07-01T09:00:00Z".parse().unwrap();
        write_review_created(&mut store, "2026-07-01-0900-aaaa", "ed", at);
        write_review_created(&mut store, "2026-07-01-0900-zzzz", "ed", at);
        write_review_created(&mut store, "2026-07-01-0900-mmmm", "ed", at);
        assert_eq!(
            query_ids(&store, &ReviewFilter::default()),
            vec![
                "2026-07-01-0900-zzzz",
                "2026-07-01-0900-mmmm",
                "2026-07-01-0900-aaaa"
            ]
        );
    }

    #[test]
    fn query_reviews_applies_the_filter() {
        let mut store = setup_store();
        let at = |h| format!("2026-07-01T{h:02}:00:00Z").parse().unwrap();
        write_review_created(&mut store, "2026-07-01-0100-aaaa", "ed", at(9));
        write_review_created(&mut store, "2026-07-01-0200-bbbb", "bot", at(12));
        write_review_created(&mut store, "2026-07-01-0300-cccc", "ed", at(10));
        let filter = ReviewFilter {
            author: Some("ed".to_string()),
            ..Default::default()
        };
        assert_eq!(
            query_ids(&store, &filter),
            vec!["2026-07-01-0300-cccc", "2026-07-01-0100-aaaa"]
        );
    }

    /// Writes a review on `target` in `state` whose comments carry `statuses`.
    fn write_review_with_comments(
        store: &mut MemoryStore,
        id: &str,
        target: ReviewTarget,
        state: ReviewState,
        statuses: &[ReviewCommentStatus],
    ) {
        let (_, doc) = counted_review(id, target, state, statuses);
        crate::io::write_review(store, "test", id, &doc).unwrap();
    }

    fn plan_target(slug: &str) -> ReviewTarget {
        ReviewTarget::Item(ItemRef::Plan {
            slug: slug.to_string(),
        })
    }

    #[test]
    fn open_comments_filter_keeps_only_reviews_with_an_open_comment() {
        use ReviewCommentStatus::{Addressed, Open, WontFix};
        let mut store = setup_store();
        write_review_with_comments(
            &mut store,
            "mixed",
            plan_target("p"),
            ReviewState::Submitted,
            &[Open, WontFix],
        );
        write_review_with_comments(
            &mut store,
            "all-terminal",
            plan_target("p"),
            ReviewState::Submitted,
            &[Addressed, WontFix],
        );
        write_review_with_comments(
            &mut store,
            "no-comments",
            plan_target("p"),
            ReviewState::Submitted,
            &[],
        );
        let filter = ReviewFilter {
            open_comments: true,
            ..Default::default()
        };
        assert_eq!(query_ids(&store, &filter), vec!["mixed"]);
        // Unset, the criterion drops nothing.
        assert_eq!(query_ids(&store, &ReviewFilter::default()).len(), 3);
    }

    #[test]
    fn open_comments_filter_ands_with_target_and_state() {
        use ReviewCommentStatus::Open;
        let mut store = setup_store();
        write_review_with_comments(
            &mut store,
            "on-p-submitted",
            plan_target("p"),
            ReviewState::Submitted,
            &[Open],
        );
        write_review_with_comments(
            &mut store,
            "on-p-draft",
            plan_target("p"),
            ReviewState::Draft,
            &[Open],
        );
        write_review_with_comments(
            &mut store,
            "on-q-submitted",
            plan_target("q"),
            ReviewState::Submitted,
            &[Open],
        );
        let filter = ReviewFilter {
            target: Some(plan_target("p")),
            state: Some(ReviewState::Submitted),
            open_comments: true,
            ..Default::default()
        };
        assert_eq!(query_ids(&store, &filter), vec!["on-p-submitted"]);
    }

    #[test]
    fn list_reviews_missing_dir_is_empty() {
        let store = setup_store();
        let reviews = crate::io::list_reviews(&store, "test").unwrap();
        assert!(reviews.is_empty());
    }

    #[test]
    fn list_reviews_project_not_found() {
        let store = MemoryStore::new();
        let result = crate::io::list_reviews(&store, "nonexistent");
        assert!(matches!(
            result,
            Err(Error::Core(CoreError::ProjectNotFound(_)))
        ));
    }

    // -- id generation --

    #[test]
    fn generate_review_id_format() {
        let now = "2026-07-01T14:30:05Z".parse().unwrap();
        let id = generate_review_id(now);
        assert!(id.starts_with("2026-07-01-1430-"), "got: {id}");
        let suffix = id.rsplit('-').next().unwrap();
        assert_eq!(suffix.len(), 4);
        assert!(
            suffix.chars().all(|c| c.is_ascii_hexdigit()),
            "suffix should be hex, got: {suffix}"
        );
    }

    #[test]
    fn generate_review_id_same_instant_still_unique() {
        let now = "2026-07-01T14:30:05Z".parse().unwrap();
        let a = generate_review_id(now);
        let b = generate_review_id(now);
        assert_ne!(a, b, "counter jitter must break same-instant ties");
    }

    #[test]
    fn next_available_review_id_returns_first_free_candidate() {
        let mut store = setup_store();
        crate::io::write_review(&mut store, "test", "taken", &sample_review("taken")).unwrap();
        let mut calls = 0;
        let id = next_available_review_id(&store, "test", || {
            calls += 1;
            if calls == 1 { "taken" } else { "free" }.to_string()
        })
        .unwrap();
        assert_eq!(id, "free");
        assert_eq!(calls, 2);
    }

    #[test]
    fn next_available_review_id_exhausted_after_repeated_collisions() {
        let mut store = setup_store();
        crate::io::write_review(&mut store, "test", "stuck", &sample_review("stuck")).unwrap();
        let mut calls = 0;
        let result = next_available_review_id(&store, "test", || {
            calls += 1;
            "stuck".to_string()
        });
        assert!(matches!(result, Err(Error::ReviewIdExhausted)));
        assert_eq!(calls, MAX_ID_ATTEMPTS);
    }

    // -- review filtering (pure) --

    fn review_for_filter(
        target: ReviewTarget,
        state: ReviewState,
        verdict: Option<Verdict>,
        author: &str,
    ) -> Review {
        Review {
            id: "2026-07-01-1430-a1b2".to_string(),
            author: author.to_string(),
            target,
            state,
            verdict,
            created: "2026-07-01T14:30:00Z".parse().unwrap(),
            submitted: None,
            created_commit: None,
            implements: None,
            change_branch: None,
            follows: None,
            rechecked: Vec::new(),
            guidance: None,
            comments: vec![],
        }
    }

    fn task_target(slug: &str) -> ReviewTarget {
        ReviewTarget::Item(ItemRef::Task {
            slug: slug.to_string(),
        })
    }

    #[test]
    fn review_filter_default_matches_everything() {
        let filter = ReviewFilter::default();
        let review = review_for_filter(task_target("a"), ReviewState::Draft, None, "ed");
        assert!(review_matches(&review, &filter));
        let review = review_for_filter(
            task_target("b"),
            ReviewState::Dismissed,
            Some(Verdict::Approve),
            "bot",
        );
        assert!(review_matches(&review, &filter));
    }

    #[test]
    fn review_filter_by_target_exact_match() {
        let filter = ReviewFilter {
            target: Some(task_target("a")),
            ..Default::default()
        };
        let matching = review_for_filter(task_target("a"), ReviewState::Draft, None, "ed");
        assert!(review_matches(&matching, &filter));
        let other_task = review_for_filter(task_target("b"), ReviewState::Draft, None, "ed");
        assert!(!review_matches(&other_task, &filter));
        let roadmap = review_for_filter(
            ReviewTarget::Item(ItemRef::Roadmap {
                roadmap: "a".to_string(),
            }),
            ReviewState::Draft,
            None,
            "ed",
        );
        assert!(!review_matches(&roadmap, &filter));
    }

    #[test]
    fn review_filter_by_target_kind() {
        let filter = ReviewFilter {
            target_kind: Some(ReviewTargetKind::Task),
            ..Default::default()
        };
        // Any task matches, regardless of slug.
        let task_a = review_for_filter(task_target("a"), ReviewState::Draft, None, "ed");
        assert!(review_matches(&task_a, &filter));
        let task_b = review_for_filter(task_target("b"), ReviewState::Draft, None, "ed");
        assert!(review_matches(&task_b, &filter));
        // Other kinds do not.
        let roadmap = review_for_filter(
            ReviewTarget::Item(ItemRef::Roadmap {
                roadmap: "a".to_string(),
            }),
            ReviewState::Draft,
            None,
            "ed",
        );
        assert!(!review_matches(&roadmap, &filter));
        let phase = review_for_filter(
            ReviewTarget::Item(ItemRef::Phase {
                roadmap: "a".to_string(),
                stem: "phase-1-one".to_string(),
            }),
            ReviewState::Draft,
            None,
            "ed",
        );
        assert!(!review_matches(&phase, &filter));
        // Combined with an exact target, both criteria must hold.
        let filter = ReviewFilter {
            target: Some(task_target("a")),
            target_kind: Some(ReviewTargetKind::Roadmap),
            ..Default::default()
        };
        assert!(!review_matches(&task_a, &filter));
    }

    #[test]
    fn review_filter_by_state() {
        let filter = ReviewFilter {
            state: Some(ReviewState::Submitted),
            ..Default::default()
        };
        let submitted = review_for_filter(
            task_target("a"),
            ReviewState::Submitted,
            Some(Verdict::Comment),
            "ed",
        );
        assert!(review_matches(&submitted, &filter));
        let draft = review_for_filter(task_target("a"), ReviewState::Draft, None, "ed");
        assert!(!review_matches(&draft, &filter));
    }

    #[test]
    fn review_filter_by_verdict() {
        let filter = ReviewFilter {
            verdict: Some(Verdict::RequestChanges),
            ..Default::default()
        };
        let matching = review_for_filter(
            task_target("a"),
            ReviewState::Submitted,
            Some(Verdict::RequestChanges),
            "ed",
        );
        assert!(review_matches(&matching, &filter));
        let approve = review_for_filter(
            task_target("a"),
            ReviewState::Submitted,
            Some(Verdict::Approve),
            "ed",
        );
        assert!(!review_matches(&approve, &filter));
        // A draft with no verdict never matches a verdict filter.
        let no_verdict = review_for_filter(task_target("a"), ReviewState::Draft, None, "ed");
        assert!(!review_matches(&no_verdict, &filter));
    }

    #[test]
    fn review_filter_by_author() {
        let filter = ReviewFilter {
            author: Some("ed".to_string()),
            ..Default::default()
        };
        let ed = review_for_filter(task_target("a"), ReviewState::Draft, None, "ed");
        assert!(review_matches(&ed, &filter));
        let bot = review_for_filter(task_target("a"), ReviewState::Draft, None, "bot");
        assert!(!review_matches(&bot, &filter));
    }

    #[test]
    fn review_filter_combines_criteria_as_and() {
        let filter = ReviewFilter {
            target: Some(task_target("a")),
            target_kind: Some(ReviewTargetKind::Task),
            state: Some(ReviewState::Submitted),
            verdict: Some(Verdict::Approve),
            author: Some("ed".to_string()),
            open_comments: false,
        };
        let all_match = review_for_filter(
            task_target("a"),
            ReviewState::Submitted,
            Some(Verdict::Approve),
            "ed",
        );
        assert!(review_matches(&all_match, &filter));
        // One mismatched criterion fails the AND.
        let wrong_author = review_for_filter(
            task_target("a"),
            ReviewState::Submitted,
            Some(Verdict::Approve),
            "bot",
        );
        assert!(!review_matches(&wrong_author, &filter));
    }

    #[test]
    fn filter_reviews_keeps_matching_in_order() {
        let reviews = vec![
            (
                "r1".to_string(),
                Document {
                    frontmatter: review_for_filter(
                        task_target("a"),
                        ReviewState::Draft,
                        None,
                        "ed",
                    ),
                    body: String::new(),
                    unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
                },
            ),
            (
                "r2".to_string(),
                Document {
                    frontmatter: review_for_filter(
                        task_target("a"),
                        ReviewState::Submitted,
                        Some(Verdict::Approve),
                        "ed",
                    ),
                    body: String::new(),
                    unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
                },
            ),
            (
                "r3".to_string(),
                Document {
                    frontmatter: review_for_filter(
                        task_target("a"),
                        ReviewState::Draft,
                        None,
                        "bot",
                    ),
                    body: String::new(),
                    unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
                },
            ),
        ];
        let filter = ReviewFilter {
            state: Some(ReviewState::Draft),
            ..Default::default()
        };
        let kept = filter_reviews(reviews, &filter);
        let ids: Vec<&str> = kept.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(ids, vec!["r1", "r3"]);
    }

    // -- change_requests --

    fn write_review_with(
        store: &mut MemoryStore,
        id: &str,
        state: ReviewState,
        verdict: Option<Verdict>,
    ) {
        let mut doc = sample_review(id);
        doc.frontmatter.state = state;
        doc.frontmatter.verdict = verdict;
        crate::io::write_review(store, "test", id, &doc).unwrap();
    }

    #[test]
    fn change_requests_keeps_only_submitted_request_changes() {
        let mut store = setup_store();
        write_review_with(
            &mut store,
            "2026-07-01-0900-aaaa",
            ReviewState::Submitted,
            Some(Verdict::RequestChanges),
        );
        write_review_with(
            &mut store,
            "2026-07-01-1000-bbbb",
            ReviewState::Submitted,
            Some(Verdict::RequestChanges),
        );
        let queue = change_requests(&store, "test").unwrap();
        let ids: Vec<&str> = queue.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(ids, vec!["2026-07-01-0900-aaaa", "2026-07-01-1000-bbbb"]);
    }

    #[test]
    fn change_requests_excludes_drafts_approvals_and_terminal_reviews() {
        let mut store = setup_store();
        // Draft (no verdict yet) — not actionable.
        write_review_with(&mut store, "r-draft", ReviewState::Draft, None);
        // Submitted but approved / neutral — nothing to change.
        write_review_with(
            &mut store,
            "r-approve",
            ReviewState::Submitted,
            Some(Verdict::Approve),
        );
        write_review_with(
            &mut store,
            "r-comment",
            ReviewState::Submitted,
            Some(Verdict::Comment),
        );
        // Terminal request-changes reviews — already handled.
        write_review_with(
            &mut store,
            "r-addressed",
            ReviewState::Addressed,
            Some(Verdict::RequestChanges),
        );
        write_review_with(
            &mut store,
            "r-dismissed",
            ReviewState::Dismissed,
            Some(Verdict::RequestChanges),
        );
        // The one live change request.
        write_review_with(
            &mut store,
            "r-live",
            ReviewState::Submitted,
            Some(Verdict::RequestChanges),
        );
        let queue = change_requests(&store, "test").unwrap();
        assert_eq!(queue.len(), 1);
        assert_eq!(queue[0].0, "r-live");
    }

    #[test]
    fn change_requests_project_not_found() {
        let store = MemoryStore::new();
        let result = change_requests(&store, "nonexistent");
        assert!(matches!(
            result,
            Err(Error::Core(CoreError::ProjectNotFound(_)))
        ));
    }

    // -- target / doc reference parsing --

    /// A store with a `test` project, roadmap `alpha` (one phase,
    /// `phase-1-one`), and task `fix-login`.
    fn setup_store_with_items() -> MemoryStore {
        let mut store = setup_store();
        rdm_extkit::test_support::seed::seed_roadmap(
            &mut store,
            rdm_extkit::test_support::seed::SeedRoadmap {
                project: "test",
                slug: "alpha",
                title: "Alpha",
                body: None,
                ..Default::default()
            },
        )
        .unwrap();
        rdm_extkit::test_support::seed::seed_phase(
            &mut store,
            rdm_extkit::test_support::seed::SeedPhase {
                project: "test",
                roadmap: "alpha",
                slug: "one",
                title: "One",
                number: Some(1),
                ..Default::default()
            },
        )
        .unwrap();
        rdm_extkit::test_support::seed::seed_task(
            &mut store,
            rdm_extkit::test_support::seed::SeedTask {
                project: "test",
                slug: "fix-login",
                title: "Fix login",
                ..Default::default()
            },
        )
        .expect("write the task");
        store
    }

    #[test]
    fn parse_target_ref_roadmap() {
        let store = setup_store_with_items();
        let target =
            parse_review_target_ref(crate::test_kinds(), &store, "test", "roadmap/alpha").unwrap();
        assert_eq!(
            target,
            ReviewTarget::Item(ItemRef::Roadmap {
                roadmap: "alpha".to_string()
            })
        );
    }

    #[test]
    fn parse_target_ref_task() {
        let store = setup_store_with_items();
        let target =
            parse_review_target_ref(crate::test_kinds(), &store, "test", "task/fix-login").unwrap();
        assert_eq!(
            target,
            ReviewTarget::Item(ItemRef::Task {
                slug: "fix-login".to_string()
            })
        );
    }

    #[test]
    fn parse_target_ref_phase_by_stem() {
        let store = setup_store_with_items();
        let target = parse_review_target_ref(
            crate::test_kinds(),
            &store,
            "test",
            "phase/alpha/phase-1-one",
        )
        .unwrap();
        assert_eq!(
            target,
            ReviewTarget::Item(ItemRef::Phase {
                roadmap: "alpha".to_string(),
                stem: "phase-1-one".to_string(),
            })
        );
    }

    #[test]
    fn parse_target_ref_phase_by_number() {
        let store = setup_store_with_items();
        let target =
            parse_review_target_ref(crate::test_kinds(), &store, "test", "phase/alpha/1").unwrap();
        assert_eq!(
            target,
            ReviewTarget::Item(ItemRef::Phase {
                roadmap: "alpha".to_string(),
                stem: "phase-1-one".to_string(),
            })
        );
    }

    #[test]
    fn parse_target_ref_rejects_malformed() {
        let store = setup_store_with_items();
        for bad in [
            "",
            "alpha",
            "roadmap/",
            "roadmap/a/b",
            "task/",
            "task/a/b",
            "phase/alpha",
            "phase//1",
            "phase/alpha/",
            "phase/alpha/1/extra",
            "widget/alpha",
        ] {
            let err =
                parse_review_target_ref(crate::test_kinds(), &store, "test", bad).unwrap_err();
            assert!(
                matches!(err, CoreError::InvalidReviewTargetRef(_)),
                "{bad:?} should be invalid, got {err:?}"
            );
            let message = err.to_string();
            // The full accepted-forms enumeration, including `plan/<slug>`
            // and `change/<head-sha>` (added by commit 8b3c1a2) — asserting
            // only the pre-existing `roadmap/<slug>` substring would stay
            // green even if those two forms were dropped from the Display
            // text again, since that substring predates the fix.
            for form in [
                "roadmap/<slug>",
                "phase/<roadmap-slug>/<stem-or-number>",
                "task/<slug>",
                "plan/<slug>",
                "change/<head-sha>",
            ] {
                assert!(
                    message.contains(form),
                    "error must show accepted form {form:?}: {message}"
                );
            }
        }
    }

    #[test]
    fn parse_target_ref_unknown_phase_number_errors() {
        let store = setup_store_with_items();
        let err = parse_review_target_ref(crate::test_kinds(), &store, "test", "phase/alpha/9")
            .unwrap_err();
        assert!(matches!(err, CoreError::DocumentNotFound(_)), "got {err:?}");
    }

    #[test]
    fn parse_comment_doc_ref_by_stem_and_number() {
        let mut store = setup_store_with_items();
        let doc = parse_comment_doc_ref(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, crate::test_kinds()),
            "test",
            "alpha",
            "phase/phase-1-one",
        )
        .unwrap();
        assert_eq!(doc.stem, "phase-1-one");
        let doc = parse_comment_doc_ref(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, crate::test_kinds()),
            "test",
            "alpha",
            "phase/1",
        )
        .unwrap();
        assert_eq!(doc.stem, "phase-1-one");
        assert_eq!(doc.kind, CommentDocKind::Phase);
    }

    #[test]
    fn parse_comment_doc_ref_resolves_a_legacy_stem_to_the_bare_phase() {
        let mut store = setup_store_with_items();
        rdm_extkit::test_support::seed::seed_bare_phase(
            &mut store,
            rdm_extkit::test_support::seed::SeedPhase {
                project: "test",
                roadmap: "alpha",
                slug: "build",
                title: "Build",
                number: Some(2),
                ..Default::default()
            },
        )
        .unwrap();
        // The legacy spelling's number is ignored: phase 1 is `phase-1-one`.
        let doc = parse_comment_doc_ref(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, crate::test_kinds()),
            "test",
            "alpha",
            "phase/phase-1-build",
        )
        .unwrap();
        assert_eq!(doc.stem, "build");
    }

    #[test]
    fn parse_comment_doc_ref_leaves_a_legacy_stem_naming_no_phase_to_the_scope_check() {
        let mut store = setup_store_with_items();
        let doc = parse_comment_doc_ref(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, crate::test_kinds()),
            "test",
            "alpha",
            "phase/phase-9-ghost",
        )
        .unwrap();
        assert_eq!(doc.stem, "phase-9-ghost");
        let target = ReviewTarget::Item(ItemRef::Roadmap {
            roadmap: "alpha".to_string(),
        });
        let err = validate_comment_doc(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, crate::test_kinds()),
            "test",
            &target,
            &doc,
        )
        .unwrap_err();
        assert!(
            matches!(
                err,
                Error::CommentDocOutOfScope(ref message)
                    if message == "phase 'phase-9-ghost' is not part of roadmap 'alpha'"
            ),
            "{err:?}"
        );
    }

    #[test]
    fn parse_comment_doc_ref_rejects_malformed() {
        let mut store = setup_store_with_items();
        for bad in ["", "phase-1-one", "phase/", "phase/a/b", "task/x"] {
            let err = parse_comment_doc_ref(
                &mut rdm_extkit::test_support::StoreItems::new(&mut store, crate::test_kinds()),
                "test",
                "alpha",
                bad,
            )
            .unwrap_err();
            assert!(
                matches!(err, Error::InvalidCommentDocRef(_)),
                "{bad:?} should be invalid, got {err:?}"
            );
        }
    }

    // -- set_summary --

    #[test]
    fn set_summary_replaces_draft_body() {
        let mut store = setup_store_with_items();
        let doc = create_review(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, crate::test_kinds()),
            CreateReview {
                project: "test",
                author: "ed",
                target: ReviewTarget::Item(ItemRef::Task {
                    slug: "fix-login".to_string(),
                }),
                body: Some("first draft"),
                implements: None,
                change_branch: None,
                follows: None,
                rechecked: &[],
                guidance: None,
            },
        )
        .unwrap();
        let id = doc.frontmatter.id.clone();
        let updated = set_summary(
            &mut store,
            "test",
            &id,
            rdm_core::ops::BodyUpdate::Set("final summary".to_string()),
        )
        .unwrap();
        assert_eq!(updated.body, "final summary");
    }

    #[test]
    fn set_summary_rejects_empty_clobber_without_clear() {
        let mut store = setup_store_with_items();
        let doc = create_review(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, crate::test_kinds()),
            CreateReview {
                project: "test",
                author: "ed",
                target: ReviewTarget::Item(ItemRef::Task {
                    slug: "fix-login".to_string(),
                }),
                body: Some("existing summary"),
                implements: None,
                change_branch: None,
                follows: None,
                rechecked: &[],
                guidance: None,
            },
        )
        .unwrap();
        let id = doc.frontmatter.id.clone();
        let err = set_summary(
            &mut store,
            "test",
            &id,
            rdm_core::ops::BodyUpdate::Set(String::new()),
        )
        .unwrap_err();
        assert!(
            matches!(err, Error::Core(CoreError::BodyClobberRefused)),
            "got {err:?}"
        );
        // Clear is the explicit opt-in.
        let cleared =
            set_summary(&mut store, "test", &id, rdm_core::ops::BodyUpdate::Clear).unwrap();
        assert_eq!(cleared.body, "");
    }

    #[test]
    fn set_summary_rejects_submitted_review() {
        let mut store = setup_store_with_items();
        let doc = create_review(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, crate::test_kinds()),
            CreateReview {
                project: "test",
                author: "ed",
                target: ReviewTarget::Item(ItemRef::Task {
                    slug: "fix-login".to_string(),
                }),
                body: Some("summary"),
                implements: None,
                change_branch: None,
                follows: None,
                rechecked: &[],
                guidance: None,
            },
        )
        .unwrap();
        let id = doc.frontmatter.id.clone();
        submit_review(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, crate::test_kinds()),
            "test",
            &id,
            Some(Verdict::Approve),
        )
        .unwrap();
        let err = set_summary(
            &mut store,
            "test",
            &id,
            rdm_core::ops::BodyUpdate::Set("late edit".to_string()),
        )
        .unwrap_err();
        assert!(matches!(err, Error::ReviewNotDraft(_)), "got {err:?}");
    }

    // -- AC2: plan status derived from the review verdict --

    /// Seeds a plan (implementing the fixture task) and returns its slug.
    fn seed_plan(store: &mut MemoryStore, slug: &str) -> String {
        test_plan::write(
            store,
            "test",
            slug,
            ItemRef::Task {
                slug: "fix-login".to_string(),
            },
            None,
            PlanStatus::Draft,
        );
        slug.to_string()
    }

    /// Submits review `id` with `verdict` over a host whose plan operations
    /// the real plans extension serves, so a plan review's verdict is
    /// applied by `plan.apply-verdict`.
    fn submit_with_plans(
        store: &mut MemoryStore,
        id: &str,
        verdict: Verdict,
    ) -> Result<Document<Review>> {
        let mut host = test_plan::plans_host();
        submit_review(
            &mut rdm_extkit::items::Hosted::new(store, &mut host, rdm_host::CallContext::new(None)),
            "test",
            id,
            Some(verdict),
        )
    }

    /// Starts and submits a review on `plan/<slug>` with `verdict`, returning
    /// the plan's resulting status.
    fn submit_on_plan(
        store: &mut MemoryStore,
        plan_slug: &str,
        verdict: Verdict,
    ) -> rdm_ext_plans::model::PlanStatus {
        let doc = create_review(
            &mut rdm_extkit::test_support::StoreItems::new(store, crate::test_kinds()),
            CreateReview {
                project: "test",
                author: "ed",
                target: ReviewTarget::Item(ItemRef::Plan {
                    slug: plan_slug.to_string(),
                }),
                body: Some("Looks reasonable."),
                implements: None,
                change_branch: None,
                follows: None,
                rechecked: &[],
                guidance: None,
            },
        )
        .unwrap();
        let id = doc.frontmatter.id.clone();
        submit_with_plans(store, &id, verdict).unwrap();
        rdm_ext_plans::io::load_plan(store, "test", plan_slug)
            .unwrap()
            .frontmatter
            .status
    }

    #[test]
    fn submit_approve_flips_plan_to_approved() {
        let mut store = setup_store_with_items();
        seed_plan(&mut store, "impl-login");
        assert_eq!(
            submit_on_plan(&mut store, "impl-login", Verdict::Approve),
            PlanStatus::Approved
        );
    }

    /// The orchestrator's plan-approval wait is a single origin-blind
    /// `rdm plan show` read (see `.claude/skills/rdm-dispatch-phase/SKILL.md`):
    /// a human's approve review and a review-workflow-persisted one must be the
    /// same write, so nothing downstream can branch on who authored it.
    #[test]
    fn submit_approve_flips_plan_to_approved_whoever_authored_it() {
        for author in ["ed", "rdm-wf-plan-review", "someone-else"] {
            let mut store = setup_store_with_items();
            seed_plan(&mut store, "impl-login");
            let doc = create_review(
                &mut rdm_extkit::test_support::StoreItems::new(&mut store, crate::test_kinds()),
                CreateReview {
                    project: "test",
                    author,
                    target: ReviewTarget::Item(ItemRef::Plan {
                        slug: "impl-login".to_string(),
                    }),
                    body: Some("Looks reasonable."),
                    implements: None,
                    change_branch: None,
                    follows: None,
                    rechecked: &[],
                    guidance: None,
                },
            )
            .unwrap();
            submit_with_plans(&mut store, &doc.frontmatter.id, Verdict::Approve).unwrap();
            assert_eq!(
                rdm_ext_plans::io::load_plan(&store, "test", "impl-login")
                    .unwrap()
                    .frontmatter
                    .status,
                PlanStatus::Approved,
                "author {author} should flip the plan the same way"
            );
        }
    }

    #[test]
    fn submit_request_changes_flips_plan_to_changes_requested() {
        let mut store = setup_store_with_items();
        seed_plan(&mut store, "impl-login");
        assert_eq!(
            submit_on_plan(&mut store, "impl-login", Verdict::RequestChanges),
            PlanStatus::ChangesRequested
        );
    }

    #[test]
    fn submit_comment_leaves_plan_status() {
        let mut store = setup_store_with_items();
        seed_plan(&mut store, "impl-login");
        assert_eq!(
            submit_on_plan(&mut store, "impl-login", Verdict::Comment),
            PlanStatus::Draft
        );
    }

    #[test]
    fn submit_on_superseded_plan_does_not_downgrade() {
        let mut store = setup_store_with_items();
        // v1, superseded by v2.
        test_plan::write(
            &mut store,
            "test",
            "impl-v1",
            ItemRef::Task {
                slug: "fix-login".to_string(),
            },
            None,
            PlanStatus::Superseded,
        );
        test_plan::write(
            &mut store,
            "test",
            "impl-v2",
            ItemRef::Task {
                slug: "fix-login".to_string(),
            },
            Some(ItemRef::Plan {
                slug: "impl-v1".to_string(),
            }),
            PlanStatus::Draft,
        );
        // Reviewing the stale v1 and approving it must not resurrect it.
        assert_eq!(
            submit_on_plan(&mut store, "impl-v1", Verdict::Approve),
            PlanStatus::Superseded
        );
    }

    #[test]
    fn submit_on_deleted_plan_still_succeeds() {
        let mut store = setup_store_with_items();
        seed_plan(&mut store, "impl-login");
        let doc = create_review(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, crate::test_kinds()),
            CreateReview {
                project: "test",
                author: "ed",
                target: ReviewTarget::Item(ItemRef::Plan {
                    slug: "impl-login".to_string(),
                }),
                body: Some("Looks reasonable."),
                implements: None,
                change_branch: None,
                follows: None,
                rechecked: &[],
                guidance: None,
            },
        )
        .unwrap();
        let id = doc.frontmatter.id.clone();
        store
            .delete(&rdm_ext_plans::kind::plan_path("test", "impl-login"))
            .unwrap();
        // The review is the durable record: a plan that no longer exists
        // never fails the submit.
        let submitted = submit_with_plans(&mut store, &id, Verdict::Approve).unwrap();
        assert_eq!(submitted.frontmatter.state, ReviewState::Submitted);
        assert_eq!(submitted.frontmatter.verdict, Some(Verdict::Approve));
    }

    #[test]
    fn review_start_on_a_missing_plan_reports_a_missing_target() {
        let mut store = setup_store_with_items();
        let err = create_review(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, crate::test_kinds()),
            CreateReview {
                project: "test",
                author: "ed",
                target: ReviewTarget::Item(ItemRef::Plan {
                    slug: "no-such-plan".to_string(),
                }),
                body: Some("summary"),
                implements: None,
                change_branch: None,
                follows: None,
                rechecked: &[],
                guidance: None,
            },
        )
        .unwrap_err();
        match err {
            Error::ReviewTargetMissing(msg) => assert!(msg.contains("plan"), "{msg}"),
            other => panic!("expected ReviewTargetMissing, got {other:?}"),
        }
    }

    #[test]
    fn comment_doc_is_not_applicable_on_a_plan_review() {
        let mut store = setup_store_with_items();
        seed_plan(&mut store, "impl-login");
        let doc = create_review(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, crate::test_kinds()),
            CreateReview {
                project: "test",
                author: "ed",
                target: ReviewTarget::Item(ItemRef::Plan {
                    slug: "impl-login".to_string(),
                }),
                body: Some("summary"),
                implements: None,
                change_branch: None,
                follows: None,
                rechecked: &[],
                guidance: None,
            },
        )
        .unwrap();
        let err = add_comment(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, crate::test_kinds()),
            AddComment {
                project: "test",
                review_id: &doc.frontmatter.id,
                body: "Scoped feedback.",
                doc: Some(CommentDoc {
                    kind: CommentDocKind::Phase,
                    stem: "phase-1-one".to_string(),
                }),
                anchor: None,
                ..Default::default()
            },
        )
        .unwrap_err();
        assert!(matches!(err, Error::CommentDocNotApplicable), "{err:?}");
    }

    // -- count_open_reviews --

    fn counted_review(
        id: &str,
        target: ReviewTarget,
        state: ReviewState,
        comment_statuses: &[ReviewCommentStatus],
    ) -> (String, Document<Review>) {
        let mut doc = sample_review(id);
        doc.frontmatter.target = target;
        doc.frontmatter.state = state;
        doc.frontmatter.comments = comment_statuses
            .iter()
            .enumerate()
            .map(|(i, status)| ReviewComment {
                anchor_state: None,
                intended_path: None,
                document: None,
                gating: false,
                id: (i + 1) as u32,
                doc: None,
                status: *status,
                applied_commit: None,
                applied_commit_repo: None,
                anchor: None,
                body: "note".to_string(),
                reply: None,
            })
            .collect();
        (id.to_string(), doc)
    }

    #[test]
    fn count_open_reviews_counts_only_submitted() {
        use ReviewCommentStatus::Open;
        let reviews = vec![
            counted_review(
                "r1",
                ReviewTarget::Item(ItemRef::Task {
                    slug: "fix".to_string(),
                }),
                ReviewState::Submitted,
                &[Open, Open],
            ),
            counted_review(
                "r2",
                ReviewTarget::Item(ItemRef::Task {
                    slug: "fix".to_string(),
                }),
                ReviewState::Draft,
                &[Open],
            ),
            counted_review(
                "r3",
                ReviewTarget::Item(ItemRef::Task {
                    slug: "fix".to_string(),
                }),
                ReviewState::Addressed,
                &[Open],
            ),
            counted_review(
                "r4",
                ReviewTarget::Item(ItemRef::Task {
                    slug: "fix".to_string(),
                }),
                ReviewState::Dismissed,
                &[Open],
            ),
        ];
        let counts = count_open_reviews_in(&reviews);
        assert_eq!(
            counts.tasks.get("fix").copied(),
            Some(ReviewCounts {
                open_reviews: 1,
                open_comments: 2
            })
        );
    }

    #[test]
    fn count_open_reviews_excludes_terminal_comments() {
        let reviews = vec![counted_review(
            "r1",
            ReviewTarget::Item(ItemRef::Task {
                slug: "fix".to_string(),
            }),
            ReviewState::Submitted,
            &[
                ReviewCommentStatus::Open,
                ReviewCommentStatus::Addressed,
                ReviewCommentStatus::WontFix,
            ],
        )];
        let counts = count_open_reviews_in(&reviews);
        assert_eq!(
            counts.tasks.get("fix").copied(),
            Some(ReviewCounts {
                open_reviews: 1,
                open_comments: 1
            })
        );
    }

    #[test]
    fn count_open_reviews_rolls_phase_reviews_into_parent_roadmap() {
        use ReviewCommentStatus::Open;
        let reviews = vec![
            counted_review(
                "r1",
                ReviewTarget::Item(ItemRef::Roadmap {
                    roadmap: "alpha".to_string(),
                }),
                ReviewState::Submitted,
                &[Open],
            ),
            counted_review(
                "r2",
                ReviewTarget::Item(ItemRef::Phase {
                    roadmap: "alpha".to_string(),
                    stem: "phase-1-one".to_string(),
                }),
                ReviewState::Submitted,
                &[Open, Open],
            ),
        ];
        let counts = count_open_reviews_in(&reviews);
        assert_eq!(
            counts.roadmaps.get("alpha").copied(),
            Some(ReviewCounts {
                open_reviews: 2,
                open_comments: 3
            })
        );
        assert!(counts.tasks.is_empty());
    }

    #[test]
    fn count_open_reviews_task_and_roadmap_slugs_do_not_collide() {
        use ReviewCommentStatus::Open;
        let reviews = vec![
            counted_review(
                "r1",
                ReviewTarget::Item(ItemRef::Roadmap {
                    roadmap: "same".to_string(),
                }),
                ReviewState::Submitted,
                &[Open],
            ),
            counted_review(
                "r2",
                ReviewTarget::Item(ItemRef::Task {
                    slug: "same".to_string(),
                }),
                ReviewState::Submitted,
                &[Open, Open],
            ),
        ];
        let counts = count_open_reviews_in(&reviews);
        assert_eq!(counts.roadmaps.get("same").unwrap().open_comments, 1);
        assert_eq!(counts.tasks.get("same").unwrap().open_comments, 2);
    }

    #[test]
    fn count_open_reviews_empty_when_no_reviews() {
        let counts = count_open_reviews_in(&[]);
        assert!(counts.roadmaps.is_empty());
        assert!(counts.tasks.is_empty());
    }

    #[test]
    fn count_open_reviews_store_pass_matches_in_memory_pass() {
        // The store-reading entry point and the slice-based pass must agree:
        // the web handlers may enter through either.
        let mut store = setup_store();
        let (id, doc) = counted_review(
            "2026-07-01-1200-aaaa",
            ReviewTarget::Item(ItemRef::Task {
                slug: "fix".to_string(),
            }),
            ReviewState::Submitted,
            &[ReviewCommentStatus::Open],
        );
        crate::io::write_review(&mut store, "test", &id, &doc).unwrap();
        let via_store = count_open_reviews(&store, "test").unwrap();
        let via_slice = count_open_reviews_in(&crate::io::list_reviews(&store, "test").unwrap());
        assert_eq!(via_store.tasks.get("fix"), via_slice.tasks.get("fix"));
        assert_eq!(via_store.tasks.get("fix").unwrap().open_reviews, 1);
    }
    #[test]
    fn malformed_change_identity_is_matchable_across_all_review_consumers() {
        for field in ["head", "base"] {
            for value in [
                "",
                "abc123",
                "HEAD",
                "--output=elsewhere",
                "é",
                "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
                "gggggggggggggggggggggggggggggggggggggggg",
                " aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
                "HEAD~1",
            ] {
                let mut store = setup_store();
                crate::io::write_review(&mut store, "test", "valid", &sample_review("valid"))
                    .unwrap();
                let mut doc = sample_review("bad");
                doc.frontmatter.target = ReviewTarget::Change {
                    head: if field == "head" {
                        value.into()
                    } else {
                        "a".repeat(40)
                    },
                    base: Some(if field == "base" {
                        value.into()
                    } else {
                        "b".repeat(40)
                    }),
                };
                let is_expected = |err: Error| {
                    assert!(
                        matches!(err, Error::Core(CoreError::InvalidStoredChangeRevision { field: f, value: v }) if f == field && v == value)
                    );
                };
                is_expected(crate::io::write_review(&mut store, "test", "bad", &doc).unwrap_err());
                assert!(!store.exists(&crate::kind::review_path("test", "bad")));
                // Structural serialization/deserialization deliberately accepts it;
                // the trusted loading boundary must reject it consistently.
                store
                    .write(
                        &crate::kind::review_path("test", "bad"),
                        doc.render().unwrap(),
                    )
                    .unwrap();
                is_expected(crate::io::load_review(&store, "test", "bad").unwrap_err());
                is_expected(get_review(&store, "test", "bad").unwrap_err());
                is_expected(crate::io::list_reviews(&store, "test").unwrap_err());
                is_expected(change_requests(&store, "test").unwrap_err());
                is_expected(count_open_reviews(&store, "test").unwrap_err());
                is_expected(
                    add_comment(
                        &mut rdm_extkit::test_support::StoreItems::new(
                            &mut store,
                            crate::test_kinds(),
                        ),
                        AddComment {
                            project: "test",
                            review_id: "bad",
                            body: "x",
                            doc: None,
                            anchor: None,
                            ..Default::default()
                        },
                    )
                    .unwrap_err(),
                );
                is_expected(
                    update_comment(
                        &mut rdm_extkit::test_support::StoreItems::new(
                            &mut store,
                            crate::test_kinds(),
                        ),
                        UpdateComment {
                            project: "test",
                            review_id: "bad",
                            comment_id: 1,
                            body: None,
                            anchor: AnchorUpdate::Keep,
                            doc: DocUpdate::Keep,
                            status: None,
                            applied_commit: None,
                            applied_commit_repo: None,
                            reply: None,
                        },
                    )
                    .unwrap_err(),
                );
                is_expected(remove_comment(&mut store, "test", "bad", 1).unwrap_err());
                is_expected(
                    submit_review(
                        &mut rdm_extkit::test_support::StoreItems::new(
                            &mut store,
                            crate::test_kinds(),
                        ),
                        "test",
                        "bad",
                        Some(Verdict::Approve),
                    )
                    .unwrap_err(),
                );
                is_expected(
                    set_summary(
                        &mut store,
                        "test",
                        "bad",
                        rdm_core::ops::BodyUpdate::Set("x".into()),
                    )
                    .unwrap_err(),
                );
                is_expected(
                    update_review(&mut store, "test", "bad", ReviewTransition::Dismissed)
                        .unwrap_err(),
                );
                is_expected(delete_review(&mut store, "test", "bad", true).unwrap_err());
                is_expected(
                    create_review(
                        &mut rdm_extkit::test_support::StoreItems::new(
                            &mut store,
                            crate::test_kinds(),
                        ),
                        CreateReview {
                            project: "test",
                            author: "test",
                            target: doc.frontmatter.target,
                            body: None,
                            implements: None,
                            change_branch: None,
                            follows: None,
                            rechecked: &[],
                            guidance: None,
                        },
                    )
                    .unwrap_err(),
                );
            }
        }
    }

    #[test]
    fn syntactic_change_identities_round_trip_offline_including_absent_base() {
        let mut store = setup_store();
        for base in [None, Some("b".repeat(40))] {
            let mut doc = sample_review("valid");
            doc.body.push('\n');
            doc.frontmatter.target = ReviewTarget::Change {
                head: "a".repeat(40),
                base,
            };
            crate::io::write_review(&mut store, "test", "valid", &doc).unwrap();
            assert_eq!(get_review(&store, "test", "valid").unwrap(), doc);
        }
        // Deleted non-change targets still load.
        crate::io::write_review(&mut store, "test", "dangling", &sample_review("dangling"))
            .unwrap();
        assert!(get_review(&store, "test", "dangling").is_ok());
        for rev in ["HEAD", "abc123", "topic"] {
            let target: ReviewTarget = format!("change/{rev}").parse().unwrap();
            assert!(matches!(target, ReviewTarget::Change { head, base: None } if head == rev));
        }
    }

    struct NoPlanAccess;
    impl Store for NoPlanAccess {
        fn read(&self, _: &rdm_kernel::store::RelPath) -> rdm_kernel::Result<String> {
            panic!("unexpected read")
        }
        fn exists(&self, _: &rdm_kernel::store::RelPath) -> bool {
            panic!("unexpected exists")
        }
        fn list(
            &self,
            _: &rdm_kernel::store::RelPath,
        ) -> rdm_kernel::Result<Vec<rdm_kernel::store::DirEntry>> {
            panic!("unexpected list")
        }
        fn write(&mut self, _: &rdm_kernel::store::RelPath, _: String) -> rdm_kernel::Result<()> {
            panic!("unexpected write")
        }
        fn delete(&mut self, _: &rdm_kernel::store::RelPath) -> rdm_kernel::Result<()> {
            panic!("unexpected delete")
        }
        fn commit(&mut self) -> rdm_kernel::Result<()> {
            panic!("unexpected commit")
        }
        fn discard(&mut self) {
            panic!("unexpected discard")
        }
    }
    impl VersionedStore for NoPlanAccess {
        fn head_sha(&self) -> rdm_kernel::Result<String> {
            panic!("unexpected plan Git inspection")
        }
        fn fetch_body_at(
            &self,
            _: &rdm_kernel::store::RelPath,
            _: &str,
        ) -> rdm_kernel::Result<String> {
            panic!("unexpected history")
        }
        fn revisions_of(
            &self,
            _: &rdm_kernel::store::RelPath,
        ) -> rdm_kernel::Result<Vec<rdm_kernel::store::Revision>> {
            panic!("unexpected history")
        }
    }

    #[test]
    fn invalid_creation_precedes_even_plan_store_inspection() {
        for (head, base, field) in [
            ("HEAD".into(), Some("b".repeat(40)), "head"),
            ("a".repeat(40), Some("--all".into()), "base"),
        ] {
            assert!(
                matches!(create_review(&mut rdm_extkit::test_support::StoreItems::new(&mut NoPlanAccess, crate::test_kinds()), CreateReview {
                project: "test", author: "test", target: ReviewTarget::Change { head, base },
                body: None, implements: None, change_branch: None, follows: None, rechecked: &[], guidance: None,
            }), Err(Error::Core(CoreError::InvalidStoredChangeRevision { field: f, .. })) if f == field)
            );
        }
    }

    // --- Review::commit_refs: derive-on-read source commit references ---

    fn comment_with(id: u32, applied_commit: Option<&str>) -> ReviewComment {
        ReviewComment {
            anchor_state: None,
            intended_path: None,
            document: None,
            gating: false,
            id,
            doc: None,
            status: if applied_commit.is_some() {
                ReviewCommentStatus::Addressed
            } else {
                ReviewCommentStatus::Open
            },
            applied_commit: applied_commit.map(str::to_string),
            applied_commit_repo: None,
            anchor: None,
            body: "Comment.".to_string(),
            reply: None,
        }
    }

    fn change_review(base: Option<&str>, comments: Vec<ReviewComment>) -> Review {
        let mut review = sample_review("2026-07-01-1430-a1b2").frontmatter;
        review.target = ReviewTarget::Change {
            head: "a".repeat(40),
            base: base.map(str::to_string),
        };
        review.comments = comments;
        review
    }

    #[test]
    fn review_commit_refs_yields_head_base_then_applied_commits_in_order() {
        let base = "b".repeat(40);
        let applied = "c".repeat(40);
        let review = change_review(
            Some(&base),
            vec![comment_with(1, None), comment_with(2, Some(&applied))],
        );
        let refs = review.commit_refs();
        assert_eq!(
            refs,
            vec![
                ReviewCommitRef {
                    comment: None,
                    field: "head",
                    rev: "a".repeat(40),
                },
                ReviewCommitRef {
                    comment: None,
                    field: "base",
                    rev: base.clone(),
                },
                ReviewCommitRef {
                    comment: Some(2),
                    field: "applied_commit",
                    rev: applied.clone(),
                },
            ]
        );
        assert_eq!(
            refs[2].link(),
            rdm_kernel::link::Link::Commit {
                rev: applied.clone()
            }
        );
        assert_eq!(refs[2].link().to_string(), format!("rdm:src@{applied}"));
    }

    #[test]
    fn review_commit_refs_omits_an_absent_base() {
        let review = change_review(None, vec![]);
        let refs = review.commit_refs();
        assert_eq!(refs.len(), 1);
        assert_eq!(refs[0].field, "head");
    }

    /// A record with no stored repository on a plan-document review reads
    /// as a plan-repo commit, so it is never a source commit reference.
    #[test]
    fn review_commit_refs_is_empty_for_a_plan_document_review() {
        let mut review = sample_review("2026-07-01-1430-a1b2").frontmatter;
        review.comments = vec![comment_with(1, Some(&"d".repeat(40)))];
        assert!(review.commit_refs().is_empty());
    }

    #[test]
    fn review_commit_refs_yields_a_source_applied_commit_on_a_plan_document_review() {
        let applied = "d".repeat(40);
        let mut review = sample_review("2026-07-01-1430-a1b2").frontmatter;
        review.comments = vec![
            ReviewComment {
                applied_commit_repo: Some(CommitRepo::Source),
                ..comment_with(1, Some(&applied))
            },
            ReviewComment {
                applied_commit_repo: Some(CommitRepo::Plan),
                ..comment_with(2, Some(&"e".repeat(40)))
            },
        ];
        assert_eq!(
            review.commit_refs(),
            vec![ReviewCommitRef {
                comment: Some(1),
                field: "applied_commit",
                rev: applied,
            }]
        );
    }

    #[test]
    fn review_commit_refs_omits_a_plan_applied_commit_on_a_change_review() {
        let review = change_review(
            None,
            vec![
                ReviewComment {
                    applied_commit_repo: Some(CommitRepo::Plan),
                    ..comment_with(1, Some(&"c".repeat(40)))
                },
                comment_with(2, Some(&"d".repeat(40))),
            ],
        );
        let refs = review.commit_refs();
        assert_eq!(refs.len(), 2, "{refs:?}");
        assert_eq!(refs[0].field, "head");
        assert_eq!(
            refs[1].comment,
            Some(2),
            "the legacy record stays a source ref"
        );
    }

    #[test]
    fn review_commit_refs_skips_legacy_non_hex_and_keeps_abbreviated() {
        let review = change_review(
            None,
            vec![
                comment_with(1, Some("abc1234def56")),
                comment_with(2, Some("HEAD")),
            ],
        );
        let refs = review.commit_refs();
        assert_eq!(refs.len(), 2, "{refs:?}");
        assert_eq!(refs[1].comment, Some(1));
        assert_eq!(refs[1].rev, "abc1234def56");
        assert!(refs.iter().all(|r| r.rev != "HEAD"));
    }

    // --- anchor state, intended path, and the anchor fall-back ---

    const HEAD: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const BASE: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

    /// A draft `change/` review stored under `id`, over [`anchor_source`].
    fn store_with_change_review(id: &str) -> MemoryStore {
        let mut store = setup_store();
        let mut doc = sample_review(id);
        doc.frontmatter.target = ReviewTarget::Change {
            head: HEAD.to_string(),
            base: Some(BASE.to_string()),
        };
        crate::io::write_review(&mut store, "test", id, &doc).unwrap();
        store
    }

    /// A two-line file at `HEAD` whose second line the change touched.
    fn anchor_source() -> rdm_kernel::source::MemorySourceRepo {
        rdm_kernel::source::MemorySourceRepo::new()
            .with_rev(HEAD, HEAD)
            .with_file(HEAD, "src/lib.rs", "fn untouched() {}\nfn touched() {}\n")
            .with_diff(
                BASE,
                HEAD,
                "src/lib.rs",
                "@@ -2 +2 @@\n-old\n+fn touched() {}\n",
            )
    }

    fn only_comment(doc: &Document<Review>) -> &ReviewComment {
        assert_eq!(doc.frontmatter.comments.len(), 1);
        &doc.frontmatter.comments[0]
    }

    /// Keys no frontmatter type declares, as another tool might write them,
    /// added to and read back from a stored document.
    mod unknown_keys_support {
        use rdm_kernel::store::{RelPath, Store};

        /// Top-level keys no frontmatter type declares.
        pub(super) const BLOCK: &str =
            "other_tool: 1.10\nmeta:\n  owner: other-tool\n  ids: [1.10, 0123]\n";

        /// Where the frontmatter of `content` ends: the start of the line of
        /// its closing `---`.
        fn frontmatter_end(content: &str) -> usize {
            content[3..].find("\n---\n").unwrap() + 4
        }

        /// Adds [`BLOCK`] at the end of the frontmatter of the document
        /// stored at `path`.
        pub(super) fn add_unknown_keys(store: &mut impl Store, path: &RelPath) {
            let content = store.read(path).unwrap();
            let end = frontmatter_end(&content);
            let content = format!("{}{BLOCK}{}", &content[..end], &content[end..]);
            store.write(path, content).unwrap();
        }

        /// The frontmatter of the document stored at `path`, without its
        /// delimiters.
        pub(super) fn stored_frontmatter(store: &impl Store, path: &RelPath) -> String {
            let content = store.read(path).unwrap();
            content[4..frontmatter_end(&content)].to_string()
        }
    }

    #[test]
    fn add_comment_keeps_unknown_frontmatter() {
        use unknown_keys_support::{BLOCK, add_unknown_keys, stored_frontmatter};

        let mut store = setup_store_with_items();
        crate::io::write_review(&mut store, "test", "r1", &sample_review("r1")).unwrap();
        let path = crate::kind::review_path("test", "r1");
        add_unknown_keys(&mut store, &path);

        add_comment(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, crate::test_kinds()),
            AddComment {
                project: "test",
                review_id: "r1",
                body: "A new comment.",
                ..Default::default()
            },
        )
        .unwrap();

        let frontmatter = stored_frontmatter(&store, &path);
        assert!(
            frontmatter.contains("body: A new comment.\n"),
            "{frontmatter}"
        );
        assert!(frontmatter.ends_with(BLOCK), "{frontmatter}");
    }

    #[test]
    fn add_comment_stamps_whole_document_on_an_anchorless_comment() {
        let mut store = setup_store_with_items();
        let doc = sample_review("r1");
        crate::io::write_review(&mut store, "test", "r1", &doc).unwrap();
        let doc = add_comment(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, crate::test_kinds()),
            AddComment {
                project: "test",
                review_id: "r1",
                body: "Overall.",
                ..Default::default()
            },
        )
        .unwrap();
        let c = only_comment(&doc);
        assert_eq!(c.anchor_state, Some(AnchorState::WholeDocument));
        assert_eq!(c.intended_path, None);
    }

    #[test]
    fn add_comment_rejects_an_anchor_with_a_state_or_path() {
        let mut store = store_with_change_review("r1");
        let anchor = Some(Anchor::TextQuote {
            quote: "q".to_string(),
            prefix: String::new(),
            suffix: String::new(),
        });
        for (state, path) in [
            (Some(AnchorState::OutsideHunk), None),
            (None, Some("src/lib.rs")),
        ] {
            let err = add_comment(
                &mut rdm_extkit::test_support::StoreItems::new(&mut store, crate::test_kinds()),
                AddComment {
                    project: "test",
                    review_id: "r1",
                    body: "b",
                    anchor: anchor.clone(),
                    anchor_state: state,
                    intended_path: path,
                    ..Default::default()
                },
            )
            .unwrap_err();
            assert!(matches!(err, Error::CommentAnchorStateWithAnchor), "{err}");
        }
    }

    #[test]
    fn add_comment_rejects_an_intended_path_on_a_task_review() {
        let mut store = setup_store_with_items();
        let doc = sample_review("r1");
        crate::io::write_review(&mut store, "test", "r1", &doc).unwrap();
        let err = add_comment(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, crate::test_kinds()),
            AddComment {
                project: "test",
                review_id: "r1",
                body: "b",
                intended_path: Some("src/lib.rs"),
                ..Default::default()
            },
        )
        .unwrap_err();
        assert!(
            matches!(&err, Error::CommentPathNotApplicable(label) if label == "task/fix-login"),
            "{err}"
        );
    }

    #[test]
    fn add_comment_stores_a_normalized_intended_path_with_its_reason() {
        let mut store = store_with_change_review("r1");
        let doc = add_comment(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, crate::test_kinds()),
            AddComment {
                project: "test",
                review_id: "r1",
                body: "b",
                anchor_state: Some(AnchorState::PathMissing),
                intended_path: Some("./src/x.rs"),
                ..Default::default()
            },
        )
        .unwrap();
        let c = only_comment(&doc);
        assert_eq!(c.anchor_state, Some(AnchorState::PathMissing));
        assert_eq!(c.intended_path.as_deref(), Some("src/x.rs"));
    }

    // --- the plan-repo document a change-review comment is about ---

    /// A draft `change/` review stored under `id`, in a store that also
    /// holds roadmap `alpha` (phase `phase-1-one`) and task `fix-login`.
    fn store_with_change_review_and_items(id: &str) -> MemoryStore {
        let mut store = setup_store_with_items();
        let mut doc = sample_review(id);
        doc.frontmatter.target = ReviewTarget::Change {
            head: HEAD.to_string(),
            base: Some(BASE.to_string()),
        };
        crate::io::write_review(&mut store, "test", id, &doc).unwrap();
        store
    }

    fn phase_one() -> ReviewTarget {
        ReviewTarget::Item(ItemRef::Phase {
            roadmap: "alpha".to_string(),
            stem: "phase-1-one".to_string(),
        })
    }

    fn add_document_comment(
        store: &mut MemoryStore,
        document: ReviewTarget,
    ) -> Result<Document<Review>> {
        add_comment(
            &mut rdm_extkit::test_support::StoreItems::new(store, crate::test_kinds()),
            AddComment {
                project: "test",
                review_id: "r1",
                body: "About the document.",
                document: Some(document),
                ..Default::default()
            },
        )
    }

    #[test]
    fn add_comment_stores_a_document_on_a_change_review_as_whole_document() {
        let mut store = store_with_change_review_and_items("r1");
        let doc = add_document_comment(&mut store, phase_one()).unwrap();
        let c = only_comment(&doc);
        assert_eq!(c.document.as_ref(), phase_one().item());
        assert_eq!(c.anchor, None);
        assert_eq!(c.anchor_state, Some(AnchorState::WholeDocument));
        assert_eq!(c.intended_path, None);
        // It survives a reload from the store.
        let reloaded = get_review(&store, "test", "r1").unwrap();
        assert_eq!(
            only_comment(&reloaded).document.as_ref(),
            phase_one().item()
        );
        assert_eq!(reloaded.frontmatter.degraded_anchor_count(), 0);
    }

    #[test]
    fn add_comment_accepts_an_explicit_whole_document_state_with_a_document() {
        let mut store = store_with_change_review_and_items("r1");
        let doc = add_comment(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, crate::test_kinds()),
            AddComment {
                project: "test",
                review_id: "r1",
                body: "b",
                anchor_state: Some(AnchorState::WholeDocument),
                document: Some(ReviewTarget::Item(ItemRef::Task {
                    slug: "fix-login".to_string(),
                })),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(
            only_comment(&doc).document,
            Some(ItemRef::Task {
                slug: "fix-login".to_string()
            })
        );
    }

    #[test]
    fn add_comment_rejects_a_document_on_a_review_that_is_not_a_change_review() {
        let mut store = setup_store_with_items();
        let doc = sample_review("r1");
        crate::io::write_review(&mut store, "test", "r1", &doc).unwrap();
        let err = add_document_comment(&mut store, phase_one()).unwrap_err();
        assert!(
            matches!(&err, Error::CommentDocumentNotApplicable(label) if label == "task/fix-login"),
            "{err}"
        );
        let text = err.to_string();
        assert!(text.contains("task/fix-login"), "{text}");
        assert!(text.contains("`doc` as `phase/"), "{text}");
        assert!(
            get_review(&store, "test", "r1")
                .unwrap()
                .frontmatter
                .comments
                .is_empty()
        );
    }

    #[test]
    fn add_comment_rejects_a_document_with_an_anchor_path_or_degraded_state() {
        let anchor = Anchor::FileQuote {
            path: "src/lib.rs".to_string(),
            quote: "fn touched() {}".to_string(),
            occurrence: 1,
            start_line: 2,
            end_line: 2,
        };
        let cases: [(Option<Anchor>, Option<AnchorState>, Option<&str>); 3] = [
            (Some(anchor), None, None),
            (None, Some(AnchorState::PathMissing), None),
            (None, None, Some("src/lib.rs")),
        ];
        for (anchor, anchor_state, intended_path) in cases {
            let mut store = store_with_change_review_and_items("r1");
            let err = add_comment(
                &mut rdm_extkit::test_support::StoreItems::new(&mut store, crate::test_kinds()),
                AddComment {
                    project: "test",
                    review_id: "r1",
                    body: "b",
                    doc: None,
                    anchor,
                    anchor_state: anchor_state.clone(),
                    intended_path,
                    document: Some(phase_one()),
                    gating: false,
                },
            )
            .unwrap_err();
            assert!(
                matches!(err, Error::CommentDocumentWithAnchor),
                "{anchor_state:?} {intended_path:?}: {err}"
            );
        }
    }

    #[test]
    fn add_comment_rejects_a_change_reference_as_the_document() {
        let mut store = store_with_change_review_and_items("r1");
        let err = add_document_comment(
            &mut store,
            ReviewTarget::Change {
                head: HEAD.to_string(),
                base: None,
            },
        )
        .unwrap_err();
        assert!(
            matches!(&err, Error::CommentDocumentIsChange(label) if label.starts_with("change/")),
            "{err}"
        );
    }

    #[test]
    fn add_comment_rejects_a_document_that_does_not_exist() {
        let missing = [
            ReviewTarget::Item(ItemRef::Phase {
                roadmap: "alpha".to_string(),
                stem: "phase-9-gone".to_string(),
            }),
            ReviewTarget::Item(ItemRef::Task {
                slug: "gone".to_string(),
            }),
            ReviewTarget::Item(ItemRef::Plan {
                slug: "gone".to_string(),
            }),
            ReviewTarget::Item(ItemRef::Roadmap {
                roadmap: "gone".to_string(),
            }),
        ];
        for document in missing {
            let mut store = store_with_change_review_and_items("r1");
            let err = add_document_comment(&mut store, document.clone()).unwrap_err();
            assert!(
                matches!(err, Error::ReviewTargetMissing(_)),
                "{document:?}: {err}"
            );
        }
    }

    #[test]
    fn add_comment_with_anchor_rejects_a_requested_anchor_alongside_a_document() {
        let mut store = store_with_change_review_and_items("r1");
        let err = add_comment_with_anchor(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, crate::test_kinds()),
            Some(&anchor_source()),
            AddComment {
                project: "test",
                review_id: "r1",
                body: "finding",
                document: Some(phase_one()),
                ..Default::default()
            },
            AnchorRequest {
                quote: Some("fn touched() {}"),
                path: Some("src/lib.rs"),
                selector: None,
                lines: None,
            },
            OnAnchorFailure::WholeDocument,
        )
        .unwrap_err();
        assert!(matches!(err, Error::CommentDocumentWithAnchor), "{err}");
    }

    #[test]
    fn add_comment_with_anchor_passes_a_document_through_when_no_anchor_is_requested() {
        let mut store = store_with_change_review_and_items("r1");
        let added = add_comment_with_anchor(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, crate::test_kinds()),
            None::<&rdm_kernel::source::MemorySourceRepo>,
            AddComment {
                project: "test",
                review_id: "r1",
                body: "finding",
                document: Some(phase_one()),
                ..Default::default()
            },
            AnchorRequest::default(),
            OnAnchorFailure::Refuse,
        )
        .unwrap();
        assert_eq!(added.refusal, None);
        assert_eq!(
            only_comment(&added.doc).document.as_ref(),
            phase_one().item()
        );
    }

    #[test]
    fn update_comment_set_clears_the_document() {
        let mut store = store_with_change_review_and_items("r1");
        add_document_comment(&mut store, phase_one()).unwrap();
        let doc = update_comment(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, crate::test_kinds()),
            UpdateComment {
                project: "test",
                review_id: "r1",
                comment_id: 1,
                anchor: AnchorUpdate::Set(Anchor::FileQuote {
                    path: "src/lib.rs".to_string(),
                    quote: "fn touched() {}".to_string(),
                    occurrence: 1,
                    start_line: 2,
                    end_line: 2,
                }),
                ..Default::default()
            },
        )
        .unwrap();
        let c = only_comment(&doc);
        assert!(c.anchor.is_some());
        assert_eq!(c.document, None);
        assert_eq!(c.anchor_state, None);
    }

    #[test]
    fn update_comment_set_clears_and_clear_restamps_the_anchor_state() {
        let mut store = store_with_change_review("r1");
        add_comment(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, crate::test_kinds()),
            AddComment {
                project: "test",
                review_id: "r1",
                body: "b",
                anchor_state: Some(AnchorState::OutsideHunk),
                intended_path: Some("src/lib.rs"),
                ..Default::default()
            },
        )
        .unwrap();
        let anchor = Anchor::FileQuote {
            path: "src/lib.rs".to_string(),
            quote: "fn touched() {}".to_string(),
            occurrence: 1,
            start_line: 2,
            end_line: 2,
        };
        let doc = update_comment(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, crate::test_kinds()),
            UpdateComment {
                project: "test",
                review_id: "r1",
                comment_id: 1,
                anchor: AnchorUpdate::Set(anchor),
                ..Default::default()
            },
        )
        .unwrap();
        let c = only_comment(&doc);
        assert!(c.anchor.is_some());
        assert_eq!(
            (c.anchor_state.clone(), c.intended_path.clone()),
            (None, None)
        );
        let doc = update_comment(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, crate::test_kinds()),
            UpdateComment {
                project: "test",
                review_id: "r1",
                comment_id: 1,
                anchor: AnchorUpdate::Clear,
                ..Default::default()
            },
        )
        .unwrap();
        let c = only_comment(&doc);
        assert_eq!(c.anchor, None);
        assert_eq!(c.anchor_state, Some(AnchorState::WholeDocument));
        assert_eq!(c.intended_path, None);
    }

    #[test]
    fn anchor_refusal_reason_maps_exactly_the_anchor_refusals() {
        let cases = [
            (
                Error::QuoteNotFound {
                    quote: "q".to_string(),
                    commit: None,
                },
                AnchorState::QuoteNotFound,
            ),
            (
                Error::QuoteAmbiguous {
                    quote: "q".to_string(),
                    commit: None,
                    occurrences: vec![],
                },
                AnchorState::Ambiguous,
            ),
            (
                Error::QuoteOccurrenceOutOfRange {
                    quote: "q".to_string(),
                    occurrence: 3,
                    available: 1,
                },
                AnchorState::OccurrenceOutOfRange,
            ),
            (
                Error::QuoteOutsideChangedHunks {
                    path: "p".to_string(),
                    start_line: 1,
                    end_line: 1,
                    nearest: None,
                    range: "r".to_string(),
                },
                AnchorState::OutsideHunk,
            ),
            (
                Error::Core(CoreError::ChangePathNotInRevision {
                    path: "p".to_string(),
                    rev: HEAD.to_string(),
                }),
                AnchorState::PathMissing,
            ),
            (
                Error::ChangePathNotAFile {
                    path: "p".to_string(),
                    rev: HEAD.to_string(),
                    found: rdm_kernel::source::SourceObjectKind::Tree,
                },
                AnchorState::PathNotAFile,
            ),
            (
                Error::Core(CoreError::ChangePathNotLinkable {
                    path: "a@b".to_string(),
                    delimiter: '@',
                }),
                AnchorState::PathNotLinkable,
            ),
            (
                Error::ChangeHeadNotInSource {
                    head: HEAD.to_string(),
                    location: None,
                },
                AnchorState::HeadNotInSource,
            ),
            (
                Error::LineRangeOutOfRange {
                    start: 9,
                    end: 9,
                    line_count: 2,
                    commit: None,
                },
                AnchorState::LineOutOfRange,
            ),
        ];
        for (err, want) in cases {
            assert_eq!(anchor_refusal_reason(&err), Some(want), "{err}");
        }
        for not_a_refusal in [
            Error::ChangeQuoteNeedsPath,
            Error::ChangePathNeedsQuote,
            Error::ChangeAnchorNeedsSource,
            Error::CommentPathNotApplicable("task/t".to_string()),
            Error::LineAnchorNotApplicable("change/x".to_string()),
            Error::LineAnchorWithQuote,
            Error::LineAnchorMustBeDerived,
            Error::ReviewNotDraft("r".to_string()),
            Error::Core(CoreError::Git("boom".to_string())),
        ] {
            assert_eq!(
                anchor_refusal_reason(&not_a_refusal),
                None,
                "{not_a_refusal}"
            );
        }
    }

    fn fall_back(
        store: &mut MemoryStore,
        source: &rdm_kernel::source::MemorySourceRepo,
        quote: Option<&str>,
        path: Option<&str>,
        mode: OnAnchorFailure,
    ) -> Result<AddedComment> {
        add_comment_with_anchor(
            &mut rdm_extkit::test_support::StoreItems::new(store, crate::test_kinds()),
            Some(source),
            AddComment {
                project: "test",
                review_id: "r1",
                body: "finding",
                ..Default::default()
            },
            AnchorRequest {
                quote,
                path,
                selector: None,
                lines: None,
            },
            mode,
        )
    }

    #[test]
    fn add_comment_with_anchor_anchors_when_core_accepts() {
        let mut store = store_with_change_review("r1");
        let added = fall_back(
            &mut store,
            &anchor_source(),
            Some("fn touched() {}"),
            Some("src/lib.rs"),
            OnAnchorFailure::WholeDocument,
        )
        .unwrap();
        assert_eq!(added.comment_id, 1);
        assert_eq!(added.refusal, None);
        let c = only_comment(&added.doc);
        assert!(matches!(c.anchor, Some(Anchor::FileQuote { .. })));
        assert_eq!(
            (c.anchor_state.clone(), c.intended_path.clone()),
            (None, None)
        );
    }

    #[test]
    fn add_comment_with_anchor_stores_an_outside_hunk_refusal_with_its_path() {
        let mut store = store_with_change_review("r1");
        let added = fall_back(
            &mut store,
            &anchor_source(),
            Some("fn untouched() {}"),
            Some("./src/lib.rs"),
            OnAnchorFailure::WholeDocument,
        )
        .unwrap();
        assert!(added.refusal.is_some());
        let c = only_comment(&added.doc);
        assert_eq!(c.anchor, None);
        assert_eq!(c.anchor_state, Some(AnchorState::OutsideHunk));
        assert_eq!(c.intended_path.as_deref(), Some("src/lib.rs"));
        // The persisted review agrees with the returned document.
        let stored = crate::io::load_review(&store, "test", "r1").unwrap();
        assert_eq!(only_comment(&stored), c);
    }

    #[test]
    fn add_comment_with_anchor_stores_a_quote_not_found_refusal() {
        let mut store = store_with_change_review("r1");
        let added = fall_back(
            &mut store,
            &anchor_source(),
            Some("absent text"),
            Some("src/lib.rs"),
            OnAnchorFailure::WholeDocument,
        )
        .unwrap();
        let c = only_comment(&added.doc);
        assert_eq!(c.anchor_state, Some(AnchorState::QuoteNotFound));
        assert_eq!(c.intended_path.as_deref(), Some("src/lib.rs"));
        assert!(added.refusal.unwrap().contains("absent text"));
    }

    #[test]
    fn add_comment_with_anchor_does_not_store_an_unlinkable_path() {
        let mut store = store_with_change_review("r1");
        let added = fall_back(
            &mut store,
            &anchor_source(),
            Some("fn touched() {}"),
            Some("src/a@b.rs"),
            OnAnchorFailure::WholeDocument,
        )
        .unwrap();
        let c = only_comment(&added.doc);
        assert_eq!(c.anchor_state, Some(AnchorState::PathNotLinkable));
        assert_eq!(c.intended_path, None);
    }

    #[test]
    fn add_comment_with_anchor_propagates_a_usage_error_even_in_fall_back_mode() {
        let mut store = store_with_change_review("r1");
        let err = fall_back(
            &mut store,
            &anchor_source(),
            Some("fn touched() {}"),
            None,
            OnAnchorFailure::WholeDocument,
        )
        .unwrap_err();
        assert!(matches!(err, Error::ChangeQuoteNeedsPath), "{err}");
        let stored = crate::io::load_review(&store, "test", "r1").unwrap();
        assert!(stored.frontmatter.comments.is_empty(), "nothing is written");
    }

    #[test]
    fn add_comment_with_anchor_refuse_mode_propagates_the_refusal() {
        let mut store = store_with_change_review("r1");
        let err = fall_back(
            &mut store,
            &anchor_source(),
            Some("fn untouched() {}"),
            Some("src/lib.rs"),
            OnAnchorFailure::Refuse,
        )
        .unwrap_err();
        assert!(
            matches!(err, Error::QuoteOutsideChangedHunks { .. }),
            "{err}"
        );
        let stored = crate::io::load_review(&store, "test", "r1").unwrap();
        assert!(stored.frontmatter.comments.is_empty(), "nothing is written");
    }

    #[test]
    fn add_comment_with_anchor_needs_a_source_for_a_change_anchor() {
        let mut store = store_with_change_review("r1");
        let err = add_comment_with_anchor::<rdm_kernel::source::MemorySourceRepo>(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, crate::test_kinds()),
            None,
            AddComment {
                project: "test",
                review_id: "r1",
                body: "b",
                ..Default::default()
            },
            AnchorRequest {
                quote: Some("q"),
                path: Some("src/lib.rs"),
                selector: None,
                lines: None,
            },
            OnAnchorFailure::WholeDocument,
        )
        .unwrap_err();
        assert!(matches!(err, Error::ChangeAnchorNeedsSource), "{err}");
    }

    #[test]
    fn add_comment_with_anchor_falls_back_on_a_plan_document_quote() {
        let mut store = setup_store_with_items();
        let doc = sample_review("r1");
        crate::io::write_review(&mut store, "test", "r1", &doc).unwrap();
        let added = add_comment_with_anchor::<rdm_kernel::source::MemorySourceRepo>(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, crate::test_kinds()),
            None,
            AddComment {
                project: "test",
                review_id: "r1",
                body: "b",
                ..Default::default()
            },
            AnchorRequest {
                quote: Some("absent"),
                path: None,
                selector: None,
                lines: None,
            },
            OnAnchorFailure::WholeDocument,
        )
        .unwrap();
        let c = only_comment(&added.doc);
        assert_eq!(c.anchor_state, Some(AnchorState::QuoteNotFound));
        assert_eq!(c.intended_path, None, "a plan document has no source path");
    }

    #[test]
    fn add_comment_with_anchor_near_line_anchors_the_nearer_occurrence() {
        let mut store = setup_store_with_items();
        let mut task = rdm_ext_tasks::io::load_task(&store, "test", "fix-login").unwrap();
        task.body = "dup\none\ntwo\ndup\n".to_string();
        rdm_ext_tasks::io::write_task(&mut store, "test", "fix-login", &task).unwrap();
        crate::io::write_review(&mut store, "test", "r1", &sample_review("r1")).unwrap();
        let added = add_comment_with_anchor::<rdm_kernel::source::MemorySourceRepo>(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, crate::test_kinds()),
            None,
            AddComment {
                project: "test",
                review_id: "r1",
                body: "b",
                ..Default::default()
            },
            AnchorRequest {
                quote: Some("dup"),
                selector: Some(crate::anchor::QuoteSelector::NearLine(3)),
                ..Default::default()
            },
            OnAnchorFailure::Refuse,
        )
        .unwrap();
        assert_eq!(added.refusal, None);
        assert_eq!(
            only_comment(&added.doc).anchor,
            Some(Anchor::TextQuote {
                quote: "dup".to_string(),
                prefix: "dup\none\ntwo\n".to_string(),
                suffix: "\n".to_string(),
            })
        );
    }

    /// A draft task review whose task body has four lines.
    fn store_with_lined_task_review() -> MemoryStore {
        let mut store = setup_store_with_items();
        let mut task = rdm_ext_tasks::io::load_task(&store, "test", "fix-login").unwrap();
        task.body = "one\ntwo\nthree\nfour\n".to_string();
        rdm_ext_tasks::io::write_task(&mut store, "test", "fix-login", &task).unwrap();
        let doc = sample_review("r1");
        crate::io::write_review(&mut store, "test", "r1", &doc).unwrap();
        store
    }

    fn add_lines(
        store: &mut MemoryStore,
        lines: &str,
        quote: Option<&str>,
        mode: OnAnchorFailure,
    ) -> Result<AddedComment> {
        add_comment_with_anchor::<rdm_kernel::source::MemorySourceRepo>(
            &mut rdm_extkit::test_support::StoreItems::new(store, crate::test_kinds()),
            None,
            AddComment {
                project: "test",
                review_id: "r1",
                body: "b",
                ..Default::default()
            },
            AnchorRequest {
                quote,
                lines: Some(lines.parse().unwrap()),
                ..Default::default()
            },
            mode,
        )
    }

    #[test]
    fn add_comment_with_anchor_derives_a_line_range_from_the_document() {
        let mut store = store_with_lined_task_review();
        let added = add_lines(&mut store, "2-3", None, OnAnchorFailure::Refuse).unwrap();
        assert_eq!(added.refusal, None);
        let c = only_comment(&added.doc);
        assert_eq!(
            c.anchor,
            Some(Anchor::LineRange {
                start_line: 2,
                end_line: 3,
                snippet: "two\nthree".to_string(),
            })
        );
        assert_eq!(c.anchor_state, None);
    }

    #[test]
    fn add_comment_with_anchor_refuses_lines_on_a_change_review_in_both_modes() {
        for mode in [OnAnchorFailure::Refuse, OnAnchorFailure::WholeDocument] {
            let mut store = store_with_change_review("r1");
            // No source: the not-applicable refusal comes first.
            let err = add_lines(&mut store, "1", None, mode).unwrap_err();
            assert!(
                matches!(&err, Error::LineAnchorNotApplicable(label) if label.starts_with("change/")),
                "{err}"
            );
            let stored = crate::io::load_review(&store, "test", "r1").unwrap();
            assert!(stored.frontmatter.comments.is_empty(), "nothing is written");
        }
    }

    #[test]
    fn add_comment_with_anchor_refuses_lines_with_a_quote() {
        let mut store = store_with_lined_task_review();
        let err =
            add_lines(&mut store, "1", Some("one"), OnAnchorFailure::WholeDocument).unwrap_err();
        assert!(matches!(err, Error::LineAnchorWithQuote), "{err}");
    }

    #[test]
    fn add_comment_with_anchor_refuses_an_out_of_range_line_in_refuse_mode() {
        let mut store = store_with_lined_task_review();
        let err = add_lines(&mut store, "4-5", None, OnAnchorFailure::Refuse).unwrap_err();
        assert!(
            matches!(
                err,
                Error::LineRangeOutOfRange {
                    start: 4,
                    end: 5,
                    line_count: 4,
                    ..
                }
            ),
            "{err}"
        );
        let stored = crate::io::load_review(&store, "test", "r1").unwrap();
        assert!(stored.frontmatter.comments.is_empty(), "nothing is written");
    }

    #[test]
    fn add_comment_with_anchor_stores_an_out_of_range_line_whole_document() {
        let mut store = store_with_lined_task_review();
        let added = add_lines(&mut store, "50", None, OnAnchorFailure::WholeDocument).unwrap();
        let refusal = added.refusal.expect("the refusal text is returned");
        assert!(refusal.contains("line 50 out of range"), "{refusal}");
        let c = only_comment(&added.doc);
        assert_eq!(c.anchor, None);
        assert_eq!(c.anchor_state, Some(AnchorState::LineOutOfRange));
        assert_eq!(c.intended_path, None);
    }

    #[test]
    fn a_caller_built_line_range_anchor_is_refused_on_add_and_update() {
        let mut store = store_with_lined_task_review();
        let forged = Anchor::LineRange {
            start_line: 1,
            end_line: 1,
            snippet: "not what line one says".to_string(),
        };
        let err = add_comment(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, crate::test_kinds()),
            AddComment {
                project: "test",
                review_id: "r1",
                body: "b",
                anchor: Some(forged.clone()),
                ..Default::default()
            },
        )
        .unwrap_err();
        assert!(matches!(err, Error::LineAnchorMustBeDerived), "{err}");

        add_comment(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, crate::test_kinds()),
            AddComment {
                project: "test",
                review_id: "r1",
                body: "b",
                ..Default::default()
            },
        )
        .unwrap();
        let err = update_comment(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, crate::test_kinds()),
            UpdateComment {
                project: "test",
                review_id: "r1",
                comment_id: 1,
                anchor: AnchorUpdate::Set(forged),
                ..Default::default()
            },
        )
        .unwrap_err();
        assert!(matches!(err, Error::LineAnchorMustBeDerived), "{err}");
        let stored = crate::io::load_review(&store, "test", "r1").unwrap();
        assert_eq!(only_comment(&stored).anchor, None);
    }

    #[test]
    fn on_anchor_failure_parses_both_modes_and_rejects_others() {
        assert_eq!(
            "refuse".parse::<OnAnchorFailure>().unwrap(),
            OnAnchorFailure::Refuse
        );
        assert_eq!(
            "whole-document".parse::<OnAnchorFailure>().unwrap(),
            OnAnchorFailure::WholeDocument
        );
        let err = "ignore".parse::<OnAnchorFailure>().unwrap_err().to_string();
        assert!(
            err.contains("refuse") && err.contains("whole-document"),
            "{err}"
        );
    }

    #[test]
    fn resolving_a_comment_keeps_an_unrecognised_anchors_fields_and_values() {
        use serde_json::json;

        // A review as a newer rdm would have written it: its comment is
        // anchored by a type this build has never heard of.
        let mut store = setup_store_with_items();
        let stored = r#"---
id: r1
author: future-rdm
target:
  kind: task
  slug: fix-login
state: submitted
verdict: request-changes
created: 2026-07-01T11:00:00Z
submitted: 2026-07-01T11:01:00Z
comments:
  - id: 1
    status: open
    anchor:
      anchor_type: heading-path
      label: 'false'
      depth: 3
      weight: 0.5
      parent: null
      path:
        - Intro
        - Goals
      span:
        from: 2
        to: 9
    body: Anchored by a future anchor type.
---

Summary.
"#;
        let path = crate::kind::review_path("test", "r1");
        store.write(&path, stored.to_string()).unwrap();

        // This build resolves the comment, which rewrites the whole file.
        update_comment(
            &mut rdm_extkit::test_support::StoreItems::new(&mut store, crate::test_kinds()),
            UpdateComment {
                project: "test",
                review_id: "r1",
                comment_id: 1,
                status: Some(ReviewCommentStatus::Addressed),
                reply: Some("Fixed."),
                ..Default::default()
            },
        )
        .unwrap();

        let rewritten = store.read(&path).unwrap();
        assert_ne!(rewritten, stored, "the operation rewrote the file");
        let doc: Document<Review> = Document::parse(&rewritten).unwrap();
        let comment = &doc.frontmatter.comments[0];
        assert_eq!(comment.status, ReviewCommentStatus::Addressed);
        assert_eq!(comment.reply.as_deref(), Some("Fixed."));
        let Some(Anchor::Unknown { anchor_type, raw }) = &comment.anchor else {
            panic!("expected Anchor::Unknown, got {:?}", comment.anchor);
        };
        assert_eq!(anchor_type, "heading-path");
        let fields = raw.as_object().expect("the anchor is a mapping");
        assert_eq!(fields.len(), 7, "{raw}");
        assert_eq!(fields.get("anchor_type"), Some(&json!("heading-path")));
        assert_eq!(fields.get("label"), Some(&json!("false")));
        assert_eq!(fields.get("depth"), Some(&json!(3)));
        assert_eq!(fields.get("weight"), Some(&json!(0.5)));
        assert_eq!(fields.get("parent"), Some(&serde_json::Value::Null));
        assert_eq!(fields.get("path"), Some(&json!(["Intro", "Goals"])));
        assert_eq!(fields.get("span"), Some(&json!({"from": 2, "to": 9})));
    }

    // -- The review-start inference and the verdict-derived plan status --

    fn task_ref() -> ItemRef {
        ItemRef::Task {
            slug: "fix-login".to_string(),
        }
    }

    /// [`infer_implemented_plan`] for `target` over a host whose
    /// `plan.list` the real plans extension serves.
    fn infer_with_plans(store: &mut MemoryStore, target: &ItemRef) -> Result<ItemRef> {
        let mut host = test_plan::plans_host();
        infer_implemented_plan(
            &mut rdm_extkit::items::Hosted::new(store, &mut host, rdm_host::CallContext::new(None)),
            "test",
            target,
        )
    }

    #[test]
    fn infer_implemented_plan_picks_the_single_approved_plan() {
        let mut store = setup_store_with_items();
        test_plan::write(
            &mut store,
            "test",
            "plan-a",
            task_ref(),
            None,
            PlanStatus::Draft,
        );
        // Only one of the two is approved, so there is no ambiguity.
        test_plan::write(
            &mut store,
            "test",
            "plan-b",
            task_ref(),
            None,
            PlanStatus::Approved,
        );
        assert_eq!(
            infer_with_plans(&mut store, &task_ref()).unwrap(),
            ItemRef::Plan {
                slug: "plan-b".to_string()
            }
        );
    }

    #[test]
    fn infer_implemented_plan_errors_when_nothing_is_approved() {
        let mut store = setup_store_with_items();
        // A draft plan does not count.
        test_plan::write(
            &mut store,
            "test",
            "plan-a",
            task_ref(),
            None,
            PlanStatus::Draft,
        );
        let err = infer_with_plans(&mut store, &task_ref()).unwrap_err();
        assert!(matches!(err, Error::ReviewImplementsNoApprovedPlan(_)));
        let text = err.to_string();
        assert!(
            text.contains("no approved plan") && text.contains("`implements`"),
            "zero approved plans must name `implements`: {text}"
        );
    }

    #[test]
    fn infer_implemented_plan_lists_every_candidate_when_ambiguous() {
        let mut store = setup_store_with_items();
        for slug in ["plan-a", "plan-b"] {
            test_plan::write(
                &mut store,
                "test",
                slug,
                task_ref(),
                None,
                PlanStatus::Approved,
            );
        }
        let err = infer_with_plans(&mut store, &task_ref()).unwrap_err();
        let Error::ReviewImplementsAmbiguous { ref candidates, .. } = err else {
            panic!("expected an ambiguous inference, got {err:?}");
        };
        assert_eq!(candidates, &["rdm:plan/plan-a", "rdm:plan/plan-b"]);
        let text = err.to_string();
        assert!(
            text.contains("rdm:plan/plan-a") && text.contains("rdm:plan/plan-b"),
            "an ambiguous inference must list every candidate: {text}"
        );
    }

    #[test]
    fn infer_implemented_plan_ignores_plans_for_another_item() {
        let mut store = setup_store_with_items();
        test_plan::write(
            &mut store,
            "test",
            "plan-a",
            task_ref(),
            None,
            PlanStatus::Approved,
        );
        let phase = ItemRef::Phase {
            roadmap: "auth".to_string(),
            stem: "phase-2-ship".to_string(),
        };
        assert!(matches!(
            infer_with_plans(&mut store, &phase),
            Err(Error::ReviewImplementsNoApprovedPlan(_))
        ));
    }

    #[test]
    fn parse_implements_reference_accepts_both_spellings_of_a_roadmap() {
        for raw in ["rdm:roadmap/auth", "roadmap/auth"] {
            assert_eq!(
                parse_implements_reference(raw).unwrap(),
                ItemRef::Roadmap {
                    roadmap: "auth".to_string()
                },
                "{raw} must parse"
            );
        }
    }

    #[test]
    fn parse_implements_reference_accepts_both_spellings_of_a_plan() {
        for raw in ["rdm:plan/impl-login", "plan/impl-login"] {
            assert_eq!(
                parse_implements_reference(raw).unwrap(),
                ItemRef::Plan {
                    slug: "impl-login".to_string()
                },
                "{raw} must parse"
            );
        }
    }

    #[test]
    fn parse_implements_reference_rejects_every_other_kind() {
        for raw in [
            "task/fix-login",
            "rdm:phase/auth/phase-2-ship",
            "change/HEAD",
            "not a reference",
        ] {
            assert!(
                matches!(
                    parse_implements_reference(raw),
                    Err(Error::ReviewImplementsInvalidKind(_))
                ),
                "{raw} must be refused as an --implements reference"
            );
        }
    }
}

#[cfg(test)]
mod resolve_review_tests {
    use super::*;
    use crate::anchor::{Resolution, ResolvedComment};
    use crate::comment_target::comment_target;
    use rdm_core::kind_links::{CommentTarget, TargetLevel, TargetReason};
    use rdm_kernel::link::Link;
    use rdm_kernel::source::MemorySourceRepo;
    use rdm_kernel::store::MemoryStore;

    const HEAD: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

    fn comment(
        id: u32,
        anchor: Option<Anchor>,
        anchor_state: Option<AnchorState>,
        intended_path: Option<&str>,
    ) -> ReviewComment {
        ReviewComment {
            id,
            doc: None,
            status: ReviewCommentStatus::Open,
            applied_commit: None,
            applied_commit_repo: None,
            anchor,
            anchor_state,
            intended_path: intended_path.map(str::to_string),
            document: None,
            gating: false,
            body: "b".to_string(),
            reply: None,
        }
    }

    fn review(target: ReviewTarget, comments: Vec<ReviewComment>) -> Review {
        Review {
            id: "r1".to_string(),
            author: "tester".to_string(),
            target,
            state: ReviewState::Submitted,
            verdict: None,
            created: rdm_kernel::Timestamp::now(),
            submitted: None,
            created_commit: None,
            implements: None,
            change_branch: None,
            follows: None,
            rechecked: Vec::new(),
            guidance: None,
            comments,
        }
    }

    fn file_quote() -> Anchor {
        Anchor::FileQuote {
            path: "src/lib.rs".to_string(),
            quote: "fn main() {}".to_string(),
            occurrence: 1,
            start_line: 1,
            end_line: 1,
        }
    }

    /// The four change-review comment shapes the fail-open cases care about.
    fn change_review() -> Review {
        review(
            ReviewTarget::Change {
                head: HEAD.to_string(),
                base: None,
            },
            vec![
                comment(1, None, Some(AnchorState::OutsideHunk), Some("src/lib.rs")),
                comment(2, None, Some(AnchorState::PathMissing), None),
                comment(3, Some(file_quote()), None, None),
                comment(4, None, None, None),
            ],
        )
    }

    fn none() -> Option<&'static MemorySourceRepo> {
        None
    }

    fn assert_unverified_file(target: &CommentTarget) {
        assert_eq!(target.level, TargetLevel::File);
        assert_eq!(
            target.link,
            Link::Code {
                path: "src/lib.rs".to_string(),
                rev: Some(HEAD.to_string()),
                fragment: None,
            }
        );
        assert!(target.unverified);
    }

    #[test]
    fn a_plan_document_review_resolves_against_the_store_and_targets_its_item() {
        let store = MemoryStore::new();
        let anchored = comment(
            1,
            Some(Anchor::TextQuote {
                quote: "q".to_string(),
                prefix: String::new(),
                suffix: String::new(),
            }),
            None,
            None,
        );
        let body_only = comment(2, None, Some(AnchorState::WholeDocument), None);
        let r = review(
            ReviewTarget::Item(ItemRef::Task {
                slug: "fix-login".to_string(),
            }),
            vec![anchored, body_only],
        );
        let reading = resolve_review(crate::test_kinds(), &store, "test", &r, none());
        assert_eq!(
            reading.resolutions,
            crate::anchor::resolve_comments(crate::test_kinds(), &store, "test", &r)
        );
        assert!(reading.comment_notes.is_empty());
        assert_eq!(reading.source_note, None);
        let levels: Vec<_> = reading.targets.iter().map(|t| t.level).collect();
        assert_eq!(levels, [TargetLevel::PlanItem, TargetLevel::PlanItem]);
        assert_eq!(reading.targets[0].link.to_string(), "rdm:task/fix-login");
        assert_eq!(reading.targets[0].reason, None);
        assert_eq!(
            reading.targets[1].reason,
            Some(TargetReason::Stored(AnchorState::WholeDocument))
        );
    }

    #[test]
    fn a_change_review_with_no_source_fails_open_on_every_comment() {
        let reading = resolve_review(
            crate::test_kinds(),
            &MemoryStore::new(),
            "test",
            &change_review(),
            none(),
        );
        assert!(
            reading
                .resolutions
                .iter()
                .all(|r| r.resolution == Resolution::Unresolved && r.quote.is_none())
        );
        assert_eq!(reading.resolutions.len(), 4);
        assert!(reading.comment_notes.is_empty());
        assert_eq!(reading.source_note, None);

        let t = &reading.targets;
        assert_unverified_file(&t[0]);
        assert_eq!(
            t[0].reason,
            Some(TargetReason::Stored(AnchorState::OutsideHunk))
        );
        assert_eq!(t[1].level, TargetLevel::Commit);
        assert_eq!(
            t[1].reason,
            Some(TargetReason::Stored(AnchorState::PathMissing))
        );
        assert!(!t[1].unverified);
        assert_eq!(t[2].level, TargetLevel::Range);
        assert!(t[2].unverified);
        assert_eq!(t[3].level, TargetLevel::Commit);
        assert_eq!(t[3].reason, Some(TargetReason::NotRecorded));
    }

    #[test]
    fn a_change_review_whose_head_is_missing_fails_open_with_a_note() {
        let source = MemorySourceRepo::new()
            .with_head(&"c".repeat(40))
            .with_missing_rev(HEAD);
        let reading = resolve_review(
            crate::test_kinds(),
            &MemoryStore::new(),
            "test",
            &change_review(),
            Some(&source),
        );
        let note = reading.source_note.expect("a head-not-in-source note");
        assert!(note.contains(HEAD), "{note}");
        assert_unverified_file(&reading.targets[0]);
    }

    #[test]
    fn an_unresolvable_tip_still_verifies_existence_at_the_head() {
        // The head and its file are present, but there is no tip to measure
        // drift against: resolution degrades, targets do not.
        let source = MemorySourceRepo::new().with_rev(HEAD, HEAD).with_file(
            HEAD,
            "src/lib.rs",
            "fn main() {}\n",
        );
        let reading = resolve_review(
            crate::test_kinds(),
            &MemoryStore::new(),
            "test",
            &change_review(),
            Some(&source),
        );
        let note = reading.source_note.expect("a tip note");
        assert!(note.contains("no resolvable HEAD"), "{note}");
        assert_eq!(reading.targets[0].level, TargetLevel::File);
        assert!(!reading.targets[0].unverified);
    }

    #[test]
    fn a_change_review_with_a_source_matches_its_building_blocks() {
        let source = MemorySourceRepo::new()
            .with_rev(HEAD, HEAD)
            .with_head(HEAD)
            .with_file(HEAD, "src/lib.rs", "fn main() {}\n");
        let r = change_review();
        let reading = resolve_review(
            crate::test_kinds(),
            &MemoryStore::new(),
            "test",
            &r,
            Some(&source),
        );
        let (resolutions, comment_notes, source_note) =
            crate::change::resolve_change_review(&source, &r);
        let expected_targets: Vec<CommentTarget> = r
            .comments
            .iter()
            .map(|c| comment_target(&source, &r, c))
            .collect();
        assert_eq!(
            reading,
            ReviewResolution {
                resolutions,
                comment_notes,
                source_note,
                targets: expected_targets,
            }
        );
        assert!(
            reading
                .resolutions
                .iter()
                .any(|r: &ResolvedComment| r.resolution != Resolution::Unresolved),
            "the anchored comment resolves against the source"
        );
    }
}
