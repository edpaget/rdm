//! The write-time **`reviewed` transition gate**.
//!
//! `docs/decisions/reviewed-is-gated-by-rdm.md` records why rdm enforces this
//! itself rather than leaving it to prose: a weaker model collapses the
//! planner, reviewer and implementer roles inline, and prose cannot prevent
//! it. If rdm refuses the terminal write unless the review records exist, a
//! model that skipped a gate cannot complete the phase without forging a
//! review — and the trail shows exactly what happened.
//!
//! [`check_reviewed_gate`] evaluates three preconditions in a **fixed order**,
//! so the first failure reported is always the most specific one an operator
//! can act on:
//!
//! 1. **(a)** an `approved` implementation plan implements the item;
//! 2. **(b)** an approving `change/` review's `implements` names that same
//!    plan, and — whenever a checkout was observed at all, dirty or clean —
//!    was recorded at that checkout's HEAD. When that review is a
//!    **follow-up** (it carries `follows`), it approves only the commits
//!    since the review it follows, so it counts only if its whole chain
//!    holds — see [Follow-up chains](#follow-up-chains);
//! 3. **(c)** the item's worktree, if `rdm worktree` knows one, is clean (as
//!    the worktrees extension observed it, [`WorktreeObservation`]).
//!
//! # Follow-up chains
//!
//! A follow-up review at HEAD is accepted only after walking `follows` back
//! to a review that follows nothing (the full review). Every followed link
//! `L`, with `follower` being the review that names it, must hold all of:
//!
//! 1. `L` is not already part of the chain (no cycle);
//! 2. `L` exists;
//! 3. `L` reviews a change and implements the same plan as the chain's tip;
//! 4. `L`'s verdict is `approve`, or `request-changes` with at least one
//!    `gating` comment, so what it held the change back for is known;
//! 5. `L` is `addressed` — which carries "every comment is terminal", since
//!    core refuses to close a review as `addressed` over an open comment;
//! 6. `follower`'s recorded base is `L`'s head, so the reviewed ranges meet
//!    with no commit between them;
//! 7. every `gating` comment of `L`, whatever `L`'s verdict, is in the
//!    `rechecked` list of the chain's **tip**. Naming it in an earlier
//!    follow-up is not enough: a later commit may have brought the problem
//!    back.
//!
//! The gate trusts what a review records as rechecked, as it trusts an
//! `approve` verdict.
//!
//! The first violation is a
//! [`Error::GateFollowUpChain`] naming the link, its
//! [`FollowUpChainProblem`] and the tip. Only the followed links must be
//! `addressed`; the tip keeps the ordinary rule (`approve`, and `submitted`
//! or `addressed`). A review that follows nothing is judged exactly as it
//! was before follow-ups existed.
//!
//! Ancestry between a follow-up's head and the head it follows is proven once,
//! when the follow-up is started
//! (`rdm_ext_reviews::change::resolve_follow_up_target`), not here: the gate has no
//! source-repository access, and ancestry between two fixed commits cannot
//! change afterwards. What a *record* can get wrong is continuity, which is
//! invariant 6.
//!
//! `--override-gate` waives **(a) and (b) only** — cleanliness always applies,
//! because a dirty worktree means the reviewed code is not the committed code
//! and no operator intent can make that untrue. An override supplied while the
//! gate is *not* enforcing is refused outright rather than honored as a no-op,
//! so `phase show` can never silently disagree with what the operator asked
//! for.
//!
//! The gate is opt-in behind the repo-only `gates.reviewed` config key and
//! defaults to `false`. See
//! `docs/specs/review/gate-settings.md#turning-it-on`.
//!
//! # Where the gate's inputs come from
//!
//! A [`ReviewedGate`] owns everything it is evaluated against: whether it is
//! enforcing, the worktree observation the writer took before the write (a
//! [`WorktreeObservation`], the probe's one answer as data), and the
//! operator's override. [`ReviewedGate::from_context`] reads the override
//! from an operation's [`CallContext`] — the `gate.override` entry and the
//! context's actor — so every surface reaches the gate the same way.
//! [`decide`] maps a write's gate decision onto the [`GateOverrideUpdate`]
//! the writer stamps in its single write.
//!
//! The records it is evaluated against — plans and reviews — are read
//! through the host, with the plans extension's `plan.list` and the reviews
//! extension's `review.records` ([`Calls`]), never through the plan or review
//! kind's typed view.

use std::collections::{BTreeMap, HashSet};

use rdm_core::item_ref::ItemRef;
use rdm_core::model::{GateOverride, ReviewTarget};
use rdm_core::ops::GateOverrideUpdate;
use rdm_core::worktree::WorktreeObservation;
use rdm_extkit::items::{Approval, Calls, PlanItems, ReviewRecord};
use rdm_host::CallContext;

use crate::error::{Error, Result, broken_chain};

pub use rdm_extkit::status::GATE_OVERRIDE;

// The stored spellings the gate's evidence is read in. They are the plan
// repo's file format, so the gate compares them as stored rather than
// through the plan and review kinds' own types.

/// The verdict an approving review stores.
pub(crate) const APPROVE: &str = "approve";
/// The verdict of a review that requests changes.
const REQUEST_CHANGES: &str = "request-changes";
/// The state of a review submitted and not yet closed.
pub(crate) const SUBMITTED: &str = "submitted";
/// The state of a review whose comments were worked and that was closed.
pub(crate) const ADDRESSED: &str = "addressed";
/// The status of an approved plan.
const APPROVED: &str = "approved";

/// What is wrong with one link of a follow-up review's chain.
///
/// Carried by [`Error::GateFollowUpChain`] beside the id of the link it
/// describes. See the [module documentation](self#follow-up-chains) for the
/// invariants; each variant is the violation of one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FollowUpChainProblem {
    /// The link is already part of the chain: the `follows` records form a
    /// cycle and never reach a review that follows nothing.
    Cycle,
    /// No review with the link's id exists.
    Missing {
        /// Id of the review whose `follows` names the missing link.
        follower: String,
    },
    /// The link does not review a change, or does not implement the plan the
    /// chain's tip implements.
    WrongPlan {
        /// Slug of the plan the chain's tip implements.
        expected: String,
        /// Label of what the link reviews.
        target: String,
        /// Label of the plan the link implements, or `None` when it
        /// implements none.
        implements: Option<String>,
    },
    /// The link does not review a change, or does not name the roadmap the
    /// chain's tip names. Only a chain of roadmap reviews
    /// ([`approvals`]) can break this way: the gate asks for a plan.
    WrongRoadmap {
        /// Slug of the roadmap the chain's tip names.
        expected: String,
        /// Label of what the link reviews.
        target: String,
        /// Label of what the link implements, or `None` when it implements
        /// nothing.
        implements: Option<String>,
    },
    /// The link's verdict is neither `approve` nor `request-changes`.
    NotApproving {
        /// The link's verdict as stored, or `None` when it has none.
        verdict: Option<String>,
    },
    /// The link requested changes and marks no comment as gating, so nothing
    /// says what a later review had to check again.
    NothingToRecheck,
    /// The link is not `addressed`.
    NotAddressed {
        /// The link's state as stored.
        state: String,
    },
    /// The review that follows the link does not start where the link
    /// ended: its recorded base is not the link's head.
    Discontinuous {
        /// Id of the review whose `follows` names the link.
        follower: String,
        /// The base that review recorded, or `None` when it recorded none.
        follower_base: Option<String>,
        /// The head the link was recorded at.
        link_head: String,
    },
    /// The chain's tip does not record that it checked every gating comment
    /// of the link again.
    NotRechecked {
        /// The comments it does not name, each as `rdm:review/<id>#c<n>`.
        comments: Vec<String>,
    },
}

/// Walks the `follows` chain of the approving review `tip` back to a review
/// that follows nothing, the full review.
///
/// Returns that full review when every link holds (`tip` itself when it
/// follows nothing), or the id of the first broken link with its problem.
/// `wanted` is what `tip` names in `implements`; every link must name it too.
/// `reviews` is every review in the project, by id, as `review.records` read
/// them: a link is looked up there, so a link that could not be read has
/// already failed the caller.
fn full_review<'r>(
    reviews: &BTreeMap<&str, &'r ReviewRecord>,
    wanted: &ItemRef,
    tip: &'r ReviewRecord,
) -> std::result::Result<&'r ReviewRecord, (String, FollowUpChainProblem)> {
    let mut seen: HashSet<&str> = HashSet::from([tip.id.as_str()]);
    let mut follower = tip;
    loop {
        let Some(link_id) = follower.follows.clone() else {
            // `follower` follows nothing: it is the full review the chain
            // ends at.
            return Ok(follower);
        };
        let broken = |problem| Err((link_id.clone(), problem));
        // 1. No cycle. Checked before the lookup so a hand-written cycle
        //    terminates.
        if seen.contains(link_id.as_str()) {
            return broken(FollowUpChainProblem::Cycle);
        }
        // 2. The link exists.
        let Some(link) = reviews.get(link_id.as_str()).copied() else {
            return broken(FollowUpChainProblem::Missing {
                follower: follower.id.clone(),
            });
        };
        // 3. The link reviews a change and implements what the tip does, so
        //    a chain cannot borrow another item's full review.
        let wrong_plan = || {
            let target = link.target.label();
            let implements = link.implements.as_ref().map(ItemRef::label);
            match wanted {
                ItemRef::Roadmap { roadmap } => FollowUpChainProblem::WrongRoadmap {
                    expected: roadmap.clone(),
                    target,
                    implements,
                },
                ItemRef::Plan { slug } => FollowUpChainProblem::WrongPlan {
                    expected: slug.clone(),
                    target,
                    implements,
                },
                other => FollowUpChainProblem::WrongPlan {
                    expected: other.label(),
                    target,
                    implements,
                },
            }
        };
        let ReviewTarget::Change {
            head: link_head, ..
        } = &link.target
        else {
            return broken(wrong_plan());
        };
        if link.implements.as_ref() != Some(wanted) {
            return broken(wrong_plan());
        }
        // 4. The link approved, or says what it requested changes for.
        match link.verdict.as_deref() {
            Some(APPROVE) => {}
            Some(REQUEST_CHANGES) if link.gating.is_empty() => {
                return broken(FollowUpChainProblem::NothingToRecheck);
            }
            Some(REQUEST_CHANGES) => {}
            _ => {
                return broken(FollowUpChainProblem::NotApproving {
                    verdict: link.verdict.clone(),
                });
            }
        }
        // 5. The link is addressed: its comments were worked and it was
        //    closed, not left open and not dismissed.
        if link.state != ADDRESSED {
            return broken(FollowUpChainProblem::NotAddressed {
                state: link.state.clone(),
            });
        }
        // 6. The follower starts where the link ended.
        let follower_base = match &follower.target {
            ReviewTarget::Change { base, .. } => base.clone(),
            _ => None,
        };
        if follower_base.as_ref() != Some(link_head) {
            return broken(FollowUpChainProblem::Discontinuous {
                follower: follower.id.clone(),
                follower_base,
                link_head: link_head.clone(),
            });
        }
        // 7. The tip checked again whatever the link held the change back for.
        let comments: Vec<String> = link
            .gating
            .iter()
            .map(|comment| format!("rdm:review/{link_id}#c{comment}"))
            .filter(|comment| !tip.rechecked.contains(comment))
            .collect();
        if !comments.is_empty() {
            return broken(FollowUpChainProblem::NotRechecked { comments });
        }
        seen.insert(link.id.as_str());
        follower = link;
    }
}

/// Whether `review` **approves** what it reviews: its verdict is `approve`
/// and its state `submitted` or `addressed`.
///
/// The state filter is an **allowlist**, not a `!= draft` denylist, for two
/// reasons. A `dismissed` review is closed *without having been acted on*,
/// which retracts its approval as gate evidence — an approval someone
/// deliberately threw away must not keep satisfying the gate — while
/// `addressed` means the approval stood and its comments were worked, so it
/// still counts. And an allowlist fails closed: a future review state is
/// excluded until someone decides it should count, rather than
/// silently counting.
///
/// This is the record precondition (b) of the `reviewed` transition gate
/// ([`check_reviewed_gate`]). A *plan's* own status is derived
/// independently, at submit time, from the verdict of the review targeting
/// it (the plans extension's `plan.apply-verdict`), so tightening this filter
/// does not move any plan status.
fn approves(review: &ReviewRecord) -> bool {
    review.verdict.as_deref() == Some(APPROVE)
        && [SUBMITTED, ADDRESSED].contains(&review.state.as_str())
}

/// The `change/<sha>` reviews among `reviews` that approve the change
/// implementing `plan/<slug>`, in `reviews`' (review-id) order: the change
/// reviews of the plan ([`ReviewRecord::is_change_review_of_plan`]) that
/// [`approves`] holds for.
fn approving_change_reviews_for_plan<'r>(
    reviews: &'r [ReviewRecord],
    slug: &str,
) -> impl Iterator<Item = &'r ReviewRecord> {
    reviews
        .iter()
        .filter(move |review| review.is_change_review_of_plan(slug) && approves(review))
}

/// The change reviews that approve each of `items`, in their order, each
/// oldest first by when it was submitted, then by id.
///
/// For a phase or task these are the approving change reviews of the plans
/// that implement it, whatever a plan's status is: one that was superseded
/// since is still what the code was judged by. For a roadmap or a plan they
/// are those that name it in `implements`. A follow-up carries the base of
/// the full review its chain ends at, or why its chain is broken. By the
/// same rules as the gate, but whether the gate is on or not, and without
/// comparing any `HEAD`.
///
/// See `docs/specs/review/reviewed-gate.md#asking-for-the-approvals`.
///
/// # Errors
///
/// [`Error::Host`] with what `plan.list` or `review.records` returns. The
/// reviews of the project are read once, however many `items` there are.
pub fn approvals(
    calls: &mut impl Calls,
    project: &str,
    items: &[ItemRef],
) -> Result<Vec<Vec<Approval>>> {
    let mut read = PlanItems::new(&mut *calls);
    let records = read.reviews(project, false)?;
    let by_id: BTreeMap<&str, &ReviewRecord> = records
        .iter()
        .map(|review| (review.id.as_str(), review))
        .collect();
    items
        .iter()
        .map(|item| {
            // What a review of the item's change names in `implements`.
            let named: Vec<ItemRef> = match item {
                ItemRef::Phase { .. } | ItemRef::Task { .. } => read
                    .plans_implementing(project, item, None)?
                    .into_iter()
                    .map(|plan| ItemRef::Plan { slug: plan.slug })
                    .collect(),
                ItemRef::Roadmap { .. } | ItemRef::Plan { .. } => vec![item.clone()],
            };
            let mut found: Vec<Approval> = records
                .iter()
                .filter(|review| approves(review))
                .filter_map(|review| {
                    let wanted = named
                        .iter()
                        .find(|wanted| review.implements.as_ref() == Some(wanted))?;
                    let ReviewTarget::Change { head, .. } = &review.target else {
                        return None;
                    };
                    let (base, broken) = match full_review(&by_id, wanted, review) {
                        Ok(full) => match &full.target {
                            ReviewTarget::Change { base, .. } => (base.clone(), None),
                            ReviewTarget::Item(_) => (None, None),
                        },
                        Err((link, problem)) => {
                            (None, Some(broken_chain(&review.id, &link, &problem)))
                        }
                    };
                    Some(Approval {
                        review: review.id.clone(),
                        submitted: review.submitted,
                        head: head.clone(),
                        base,
                        broken,
                    })
                })
                .collect();
            found.sort_by(|a, b| (&a.submitted, &a.review).cmp(&(&b.submitted, &b.review)));
            Ok(found)
        })
        .collect()
}

/// An approving candidate rejected only by the HEAD match.
struct StaleCandidate {
    /// The candidate's review id.
    review_id: String,
    /// The head it was recorded at.
    head: String,
    /// The review it follows, if it is a follow-up.
    follows: Option<String>,
}

/// Picks the stale candidate a [`Error::GateStaleChangeReview`] names: the
/// **chain tip**, the first candidate that no other candidate follows.
///
/// A full review and the follow-ups after it are all stale together once
/// HEAD moves again, and the one worth naming — and worth following — is the
/// latest of them, whatever order their ids sort in. `rejected` is in plan
/// slug then review id order, so candidates that are tips of unrelated
/// chains tie-break by that order, as does a set in which every candidate is
/// followed (a hand-written cycle).
fn stale_chain_tip(rejected: &[StaleCandidate]) -> Option<&StaleCandidate> {
    let followed: HashSet<&str> = rejected
        .iter()
        .filter_map(|candidate| {
            candidate
                .follows
                .as_deref()
                .filter(|followed| *followed != candidate.review_id)
        })
        .collect();
    rejected
        .iter()
        .find(|candidate| !followed.contains(candidate.review_id.as_str()))
        .or_else(|| rejected.first())
}

/// An operator's request to bypass the gate's record preconditions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GateOverrideRequest {
    /// Why the gate is being bypassed. Empty or whitespace-only is rejected.
    pub reason: String,
    /// Who is bypassing it.
    pub actor: String,
}

/// The gate configuration one status write is evaluated against.
///
/// Construct it with [`ReviewedGate::disabled`] (the default when
/// `gates.reviewed` is unset) or [`ReviewedGate::enforcing`], optionally
/// adding an operator bypass with [`ReviewedGate::with_override`] — or build
/// all three from an operation's call context with
/// [`ReviewedGate::from_context`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewedGate {
    enabled: bool,
    observed: Option<WorktreeObservation>,
    over: Option<GateOverrideRequest>,
}

impl ReviewedGate {
    /// The gate one write is evaluated against, from an operation's call
    /// context: enforcing over `observed` when `enabled`, disabled
    /// otherwise, with the context's `gate.override` reason and actor
    /// attached either way — so the gate can refuse an override of a
    /// disabled gate rather than drop it. The entry is read with
    /// [`rdm_extkit::status::context_override`], the reading `phase.update`
    /// and `task.update` share.
    ///
    /// # Errors
    ///
    /// [`Error::GateOverrideNotAString`] when the `gate.override` entry is
    /// not a string, and [`Error::GateOverrideNoActor`] when it is set but
    /// the context has no actor to record it against.
    pub fn from_context(
        enabled: bool,
        observed: Option<WorktreeObservation>,
        context: &CallContext,
    ) -> Result<Self> {
        let gate = if enabled {
            Self::enforcing(observed)
        } else {
            Self::disabled()
        };
        Ok(match rdm_extkit::status::context_override(context)? {
            Some(over) => gate.with_override(over.reason, over.actor),
            None => gate,
        })
    }

    /// A gate that never fires — every `reviewed` write is
    /// [`GateDecision::NotApplicable`].
    ///
    /// This is what every caller gets when `gates.reviewed` is unset, which is
    /// the default, so enabling core-enforced gates is always a deliberate
    /// act.
    ///
    /// The one thing a disabled gate still does is *refuse* an operator
    /// override attached with [`ReviewedGate::with_override`]: there is
    /// nothing to bypass, and honoring the request as a no-op would throw away
    /// the reason and actor instead of recording them.
    #[must_use]
    pub fn disabled() -> Self {
        Self {
            enabled: false,
            observed: None,
            over: None,
        }
    }

    /// A gate that enforces all three preconditions.
    ///
    /// `observed` is the writer's one observation of the item's worktree,
    /// which precondition (c) and (b)'s HEAD match read. `None` means the
    /// caller has no worktree context at all (the HTTP server, a `validate`
    /// subscriber, a unit test), which skips (c) and the HEAD match — the
    /// same documented fail-open the "if `rdm worktree` knows one" clause
    /// already carries.
    #[must_use]
    pub fn enforcing(observed: Option<WorktreeObservation>) -> Self {
        Self {
            enabled: true,
            observed,
            over: None,
        }
    }

    /// Attaches an operator bypass of preconditions (a) and (b).
    #[must_use]
    pub fn with_override(mut self, reason: impl Into<String>, actor: impl Into<String>) -> Self {
        self.over = Some(GateOverrideRequest {
            reason: reason.into(),
            actor: actor.into(),
        });
        self
    }

    /// Whether an operator bypass was requested.
    #[must_use]
    pub fn has_override(&self) -> bool {
        self.over.is_some()
    }

    /// The operator bypass requested, if any.
    #[must_use]
    pub fn override_request(&self) -> Option<&GateOverrideRequest> {
        self.over.as_ref()
    }

    /// Whether the gate is enforcing at all.
    #[must_use]
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }
}

/// What [`check_reviewed_gate`] concluded about one `reviewed` write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GateDecision {
    /// The gate did not apply — it is disabled, or the write is not a
    /// transition to `reviewed`.
    NotApplicable,
    /// Every precondition held. Carries the records that satisfied it, so a
    /// caller can report *why* the write was allowed.
    Satisfied {
        /// Slug of the approved plan that satisfied (a).
        plan: String,
        /// Id of the approving change review that satisfied (b). For a
        /// follow-up this is the follow-up itself (the chain's tip), not
        /// the full review its chain ends at.
        review_id: String,
    },
    /// An operator bypassed (a) and (b); (c) still held.
    Overridden(GateOverride),
}

/// Evaluates the `reviewed` transition gate for `item`.
///
/// The caller is responsible for only invoking this on a write whose status is
/// `Some(Reviewed)`; this function does not inspect the status itself, because
/// the phase and task status enums are distinct types.
///
/// Plans are read through `plan.list` and reviews through `review.records`,
/// on `calls`. Those operations read the same store the write goes through,
/// so an approved plan or an approving review created earlier in the **same
/// uncommitted session** counts — an agent never has to `rdm commit`
/// mid-dispatch just to satisfy its own gate. Reviews are read once, and
/// only once (a) holds.
///
/// # Errors
///
/// In the fixed order (a) → (b) → (c):
///
/// - [`Error::GateOverrideGateDisabled`] if an override is supplied while the
///   gate is not enforcing (checked before anything else — a bypass of a gate
///   that is not running is refused, never honored as a silent no-op);
/// - [`Error::GateOverrideEmptyReason`] if an override carries no reason
///   (a malformed bypass is never silently honored);
/// - [`Error::GateNoApprovedPlan`] when no `approved` plan implements `item`;
/// - [`Error::GateNoApprovedChangeReview`] when no approving `change/` review
///   names any of those plans at all, listing every plan checked;
/// - [`Error::GateStaleChangeReview`] when such a review *does* exist but was
///   recorded at a different HEAD than the observed checkout, or the observed
///   checkout's HEAD could not be read (which matches no approval). The
///   HEAD-matching rule applies to **every observed checkout**, dirty or
///   clean, and is skipped only when nothing was observed: no observation
///   was supplied, the probe errored, or rdm manages no worktree for the
///   item.
///   Decoupling it from cleanliness moves only which refusal is reported,
///   never which writes are accepted — every observed-but-not-clean checkout
///   already fails (c). When several approving reviews are stale, the one
///   named is the **chain tip**: the first, by plan slug then review id,
///   that no other stale candidate follows — so a follow-up is named in
///   preference to the review it follows, whatever order their ids sort in;
/// - [`Error::GateWorktreeDirty`] when the item's worktree has uncommitted
///   changes;
/// - [`Error::GateWorktreeUnobservable`] when the worktree could not be
///   inspected at all (fail-closed). Every probe error becomes this,
///   including the worktrees extension's `ReviewSourceItemMismatch`,
///   `ReviewSourceBranchChanged` and `ReviewSourceDetached` refusals, whose
///   text names the real condition in the `cause`. A probe error
///   short-circuits (b)'s HEAD comparison — nothing was observed — so it
///   can never surface as a stale refusal;
/// - [`Error::GateFollowUpChain`] when the only approving reviews that pass
///   the HEAD match are follow-ups whose chain is broken (see the
///   [module documentation](self#follow-up-chains)), naming the first such
///   follow-up by plan slug then review id and the link its chain breaks
///   at. It is reported in preference to [`Error::GateStaleChangeReview`],
///   and it also fires when nothing was observed: a follow-up never
///   satisfies (b) without its chain on any surface. An override waives it
///   with the rest of (b);
/// - anything `plan.list` or `review.records` returns — a plan or review
///   that cannot be read (so a chain link that cannot be read fails closed),
///   a project that does not exist, or no extension offering the operation —
///   as [`Error::Host`].
pub fn check_reviewed_gate(
    calls: &mut impl Calls,
    project: &str,
    item: &ItemRef,
    gate: &ReviewedGate,
) -> Result<GateDecision> {
    if !gate.enabled {
        // An override against a gate that is not enforcing is refused, not
        // honored as a no-op. Silently accepting it would discard the reason
        // and actor the operator supplied — `phase show` would then disagree
        // with what they asked for — and it would undermine the one guarantee
        // the override exists to provide: that a bypass is an *audited* act.
        // Exactly the reasoning that already rejects an override on a
        // transition the gate never guards.
        if gate.over.is_some() {
            return Err(Error::GateOverrideGateDisabled);
        }
        return Ok(GateDecision::NotApplicable);
    }

    // A malformed bypass is rejected before anything else: recording an empty
    // reason would leave an audit trail that explains nothing.
    let over = match &gate.over {
        Some(req) if req.reason.trim().is_empty() => {
            return Err(Error::GateOverrideEmptyReason);
        }
        other => other,
    };

    // Observe once so record selection and cleanliness inspect one checkout.
    let observed = gate.observed.clone().map(WorktreeObservation::into_result);
    let satisfied = if over.is_some() {
        // (a) and (b) waived. (c) below still runs.
        None
    } else {
        // (a) an approved plan implements the item.
        let approved: Vec<String> = PlanItems::new(&mut *calls)
            .plans_implementing(project, item, Some(APPROVED))?
            .into_iter()
            .map(|plan| plan.slug)
            .collect();
        if approved.is_empty() {
            return Err(Error::GateNoApprovedPlan(item.label()));
        }
        // Every review in the project, read once, id-sorted; the candidates
        // and the chain links are both found here.
        let records = PlanItems::new(&mut *calls).reviews(project, false)?;
        let by_id: BTreeMap<&str, &ReviewRecord> = records
            .iter()
            .map(|review| (review.id.as_str(), review))
            .collect();
        // (b) an approving `change/` review's `implements` names one of them,
        // recorded at the HEAD the observed checkout is actually at.
        //
        // The HEAD match is deliberately NOT gated on `check.is_clean()`. It
        // applies to every *observed* checkout and is skipped only for the
        // three genuinely-unobserved shapes: no probe at all, a probe error,
        // and a benign miss (rdm manages no worktree for this item).
        //
        // Decoupling it from cleanliness cannot loosen the gate. Every
        // observed-but-not-clean checkout already fails (c) below — dirty →
        // `GateWorktreeDirty`, unreadable status → `GateWorktreeUnobservable`
        // — so tightening (b) for those checkouts changes only *which*
        // refusal is reported, never whether the write is allowed. What it
        // buys is the documented (a) → (b) → (c) order actually holding: a
        // dirty worktree whose approval is stale now surfaces the stale
        // refusal rather than a cleanliness complaint that hides it.
        let mut hit: Option<(String, String)> = None;
        // Approving candidates rejected *only* by the HEAD match, so a
        // failure can say "stale" instead of "absent". Deterministic:
        // `review.records` yields id-sorted reviews and `plan.list` yields
        // slug-sorted plans, so the order is stable — no clock, no
        // randomness.
        let mut rejected: Vec<StaleCandidate> = Vec::new();
        // The first follow-up that passed the HEAD match but whose chain is
        // broken: `(tip, link, problem)`. The search continues past it, so a
        // full approve at HEAD still satisfies (b) beside a broken follow-up.
        let mut chain_failure: Option<(String, String, FollowUpChainProblem)> = None;
        for slug in &approved {
            for review in approving_change_reviews_for_plan(&records, slug) {
                let review_id = review.id.clone();
                let at_head = match &observed {
                    Some(Ok(Some(check))) => match &review.target {
                        ReviewTarget::Change { head, .. } => {
                            if check.head.as_ref() == Some(head) {
                                true
                            } else {
                                rejected.push(StaleCandidate {
                                    review_id: review_id.clone(),
                                    head: head.clone(),
                                    follows: review.follows.clone(),
                                });
                                false
                            }
                        }
                        _ => false,
                    },
                    // No probe, a probe error, or rdm manages no worktree:
                    // nothing was observed, so nothing can be compared.
                    _ => true,
                };
                if !at_head {
                    continue;
                }
                // A follow-up approves only the commits since the review it
                // follows, so it is accepted only through its chain. This
                // runs whether or not a checkout was observed: a follow-up
                // never satisfies (b) on its own on any surface.
                let plan = ItemRef::Plan { slug: slug.clone() };
                if let Err((link, problem)) = full_review(&by_id, &plan, review) {
                    chain_failure.get_or_insert((review_id, link, problem));
                    continue;
                }
                hit = Some((slug.clone(), review_id));
                break;
            }
            if hit.is_some() {
                break;
            }
        }
        let Some((plan, review_id)) = hit else {
            // A chain failure outranks a stale review: it is about the
            // review that IS at the observed HEAD.
            if let Some((tip, link, problem)) = chain_failure {
                return Err(Error::GateFollowUpChain {
                    item: item.label(),
                    tip,
                    link,
                    problem: Box::new(problem),
                });
            }
            if let Some(stale) = stale_chain_tip(&rejected) {
                return Err(Error::GateStaleChangeReview {
                    item: item.label(),
                    review_id: stale.review_id.clone(),
                    reviewed_head: stale.head.clone(),
                    observed_head: match &observed {
                        Some(Ok(Some(check))) => check.head.clone(),
                        _ => None,
                    },
                });
            }
            return Err(Error::GateNoApprovedChangeReview {
                item: item.label(),
                plans: approved,
            });
        };
        Some((plan, review_id))
    };

    // (c) the worktree, if rdm knows one, is clean. Never waived by an
    // override: a dirty worktree means the reviewed code is not the committed
    // code, which no operator intent can make untrue.
    if let Some(observed) = observed {
        match observed {
            // rdm manages no worktree for this item — the "if `rdm worktree`
            // knows one" escape clause. Skip (c).
            Ok(None) => {}
            Ok(Some(check)) if check.is_clean() => {}
            Ok(Some(check)) if !check.observable => {
                return Err(Error::GateWorktreeUnobservable {
                    item: item.label(),
                    cause: format!(
                        "unreadable `git status --porcelain` output for {}",
                        check.path
                    ),
                });
            }
            Ok(Some(check)) => {
                return Err(Error::GateWorktreeDirty {
                    path: check.path,
                    paths: check.dirty,
                    truncated: check.truncated,
                });
            }
            // Fail-closed: an unobservable worktree is never a clean one.
            Err(message) => {
                return Err(Error::GateWorktreeUnobservable {
                    item: item.label(),
                    cause: message,
                });
            }
        }
    }

    Ok(match (over, satisfied) {
        (Some(req), _) => GateDecision::Overridden(GateOverride {
            reason: req.reason.clone(),
            actor: req.actor.clone(),
            at: jiff::ZonedDateTime::now().date(),
        }),
        (None, Some((plan, review_id))) => GateDecision::Satisfied { plan, review_id },
        // Unreachable: `over` is None exactly when `satisfied` is Some.
        (None, None) => GateDecision::NotApplicable,
    })
}

/// The [`GateOverrideUpdate`] a write stamps when the gate does not guard
/// it, or `None` when it does: `lands_on_reviewed` says whether the write
/// sets status `reviewed`, the only transition the gate guards.
///
/// A write that does not land on `reviewed` is not gated and clears any
/// override only as it leaves `reviewed` — the update [`decide`] stamps on
/// it, reading nothing. A caller that builds what [`decide`] reads through
/// only when the gate has something to read asks this first, so it never
/// builds the reads for a write that needs none, nor names the update
/// itself.
///
/// # Examples
///
/// ```
/// use rdm_core::ops::GateOverrideUpdate;
///
/// assert_eq!(
///     rdm_ext_gates::ungated(false),
///     Some(GateOverrideUpdate::ClearOnLeavingReviewed)
/// );
/// assert_eq!(rdm_ext_gates::ungated(true), None);
/// ```
#[must_use]
pub fn ungated(lands_on_reviewed: bool) -> Option<GateOverrideUpdate> {
    (!lands_on_reviewed).then_some(GateOverrideUpdate::ClearOnLeavingReviewed)
}

/// The [`GateOverrideUpdate`] one write of `item` stamps, from the gate's
/// decision: `lands_on_reviewed` says whether the write sets status
/// `reviewed`, the only transition the gate guards.
///
/// A write that does not land on `reviewed` is not gated ([`ungated`]) and
/// clears any override only as it leaves `reviewed`. Otherwise the gate runs
/// ([`check_reviewed_gate`]): an override is stamped, a satisfied gate
/// drops any override the item was carrying (the write is authorized by
/// real records now, so a stale bypass must stop claiming otherwise), and a
/// disabled gate behaves exactly like the ungated primitive.
///
/// Reads go through `calls`, whose operations read the store the write goes
/// through, so the gate observes the same staged state the write will land
/// into.
///
/// # Errors
///
/// Whatever [`check_reviewed_gate`] returns.
pub fn decide(
    calls: &mut impl Calls,
    project: &str,
    item: &ItemRef,
    lands_on_reviewed: bool,
    gate: &ReviewedGate,
) -> Result<GateOverrideUpdate> {
    if let Some(update) = ungated(lands_on_reviewed) {
        return Ok(update);
    }
    Ok(match check_reviewed_gate(calls, project, item, gate)? {
        GateDecision::Overridden(o) => GateOverrideUpdate::Set(o),
        GateDecision::Satisfied { .. } => GateOverrideUpdate::Clear,
        GateDecision::NotApplicable => GateOverrideUpdate::ClearOnLeavingReviewed,
    })
}
