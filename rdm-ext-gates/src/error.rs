//! The gates extension's errors: the `reviewed` gate's refusals, plus the
//! host operation errors the gate passes on and any `rdm_core` error a
//! caller converts into this type.
//!
//! [`Error::Core`] is transparent: it prints as the core error prints and
//! hands on the core error's own source, so an error chain reads exactly as
//! it did when the gate lived in `rdm-core`. [`Error::Host`] is a host
//! operation's error — a plan or review the gate reads through `plan.list` or
//! `review.records` that cannot be read — and prints as its message. Every
//! refusal's text is the text it had there, byte for byte.

use std::fmt;

use rdm_extkit::status::OverrideShapeError;
use rdm_extkit::{Kit, kebab};
use rdm_host::{ErrorClass, ExtensionError};

use crate::gate::FollowUpChainProblem;

/// Errors the `reviewed` gate returns.
#[derive(Debug)]
pub enum Error {
    /// An `rdm_core` error. Nothing in this crate returns one — a plan or
    /// review that cannot be read arrives as [`Error::Host`] — so it is
    /// kept for the `From<rdm_core::error::Error>` conversion, through which
    /// a caller can carry a core error of its own in this type.
    Core(rdm_core::error::Error),
    /// A host operation's error: a plan or review the gate reads through
    /// `plan.list` or `review.records` that cannot be read, a project that
    /// does not exist, or no extension offering the operation. Kept as the
    /// operation reported it.
    Host(ExtensionError),
    /// The `reviewed` transition gate refused: the item has no `approved`
    /// implementation plan. Carries the item's label.
    GateNoApprovedPlan(String),
    /// The `reviewed` transition gate refused: the item has at least one
    /// `approved` plan, but none of them is named by an approving `change/`
    /// review's `implements`.
    GateNoApprovedChangeReview {
        /// Label of the item being transitioned.
        item: String,
        /// Every approved plan that was checked, as a `plan/<slug>` reference.
        plans: Vec<String>,
    },
    /// The `reviewed` transition gate refused: the item's worktree has
    /// uncommitted changes.
    GateWorktreeDirty {
        /// Absolute path of the dirty worktree.
        path: String,
        /// The uncommitted paths, already capped.
        paths: Vec<String>,
        /// How many further uncommitted paths the cap dropped.
        truncated: usize,
    },
    /// The `reviewed` transition gate refused: the item's worktree could not
    /// be observed at all. Fail-closed — an unobservable worktree is never a
    /// clean one.
    GateWorktreeUnobservable {
        /// Label of the item being transitioned.
        item: String,
        /// What went wrong when probing the worktree.
        cause: String,
    },
    /// The `reviewed` transition gate refused: an approving `change/` review
    /// implementing the item's plan exists, but it was recorded against a
    /// different HEAD than the observed checkout (or the checkout's HEAD
    /// could not be read at all), so it cannot approve the code being
    /// marked reviewed. Distinct from
    /// [`Error::GateNoApprovedChangeReview`], which would tell the operator
    /// to create a review that already exists.
    GateStaleChangeReview {
        /// Label of the item being transitioned.
        item: String,
        /// Id of the approving review whose head did not match.
        review_id: String,
        /// The head that review was recorded at.
        reviewed_head: String,
        /// The observed checkout's HEAD, or `None` when it could not be
        /// read.
        observed_head: Option<String>,
    },
    /// The `reviewed` transition gate refused: an approving `change/` review
    /// implementing the item's plan passed the HEAD match, but it is a
    /// follow-up (it carries `follows`) and its chain back to a review that
    /// follows nothing is broken. A follow-up approves only the commits
    /// since the review it follows, so it stands in for a full approval only
    /// when every link behind it holds.
    GateFollowUpChain {
        /// Label of the item being transitioned.
        item: String,
        /// Id of the approving follow-up review the chain was walked from.
        tip: String,
        /// Id of the link the chain is broken at.
        link: String,
        /// What is wrong with that link. Boxed so this variant does not
        /// widen every [`Result`] in the crate.
        problem: Box<FollowUpChainProblem>,
    },
    /// `--override-gate` was passed an empty or whitespace-only reason.
    GateOverrideEmptyReason,
    /// `--override-gate` was passed while the `reviewed` transition gate is
    /// not enforcing, so there is nothing to bypass. Refused rather than
    /// silently ignored: the whole point of the override is that a bypass is
    /// an audited act, and honoring it as a no-op would discard the reason and
    /// actor the operator supplied without telling them.
    GateOverrideGateDisabled,
    /// The `gate.override` call-context entry is not a string.
    GateOverrideNotAString,
    /// The `gate.override` call-context entry is set, but the context has no
    /// actor to record the override against.
    GateOverrideNoActor,
}

/// A `Result` whose error is the gates extension's [`Error`].
pub type Result<T> = std::result::Result<T, Error>;

/// `rev` cut to 12 characters, on a character boundary.
fn short_rev(rev: &str) -> String {
    let mut at = rev.len().min(12);
    while at > 0 && !rev.is_char_boundary(at) {
        at -= 1;
    }
    rev[..at].to_string()
}

/// How the chain of the follow-up `tip` is broken at review `link`:
/// `its chain back to a full review is broken at review <link>: <why>`.
pub(crate) fn broken_chain(tip: &str, link: &str, problem: &FollowUpChainProblem) -> String {
    use FollowUpChainProblem as Problem;
    let what = match problem {
        Problem::Cycle => {
            "it is already part of the chain, so the `follows` records form a cycle".to_string()
        }
        Problem::Missing { follower } => {
            format!("review {follower} follows it, but no such review exists")
        }
        Problem::WrongPlan {
            expected,
            target,
            implements,
        } => format!(
            "it is not a change review implementing plan/{expected} (it reviews \
             {target} and implements {})",
            implements.as_deref().unwrap_or("no plan"),
        ),
        Problem::WrongRoadmap {
            expected,
            target,
            implements,
        } => format!(
            "it is not a change review of roadmap/{expected} (it reviews {target} and \
             implements {})",
            implements.as_deref().unwrap_or("nothing"),
        ),
        Problem::NotApproving { verdict } => match verdict {
            Some(verdict) => format!("its verdict is `{verdict}`, not `approve`"),
            None => "it has no verdict, not `approve`".to_string(),
        },
        Problem::NothingToRecheck => "its verdict is `request-changes`, but it marks \
                                      no comment as `gating`, so nothing says what \
                                      had to be checked again"
            .to_string(),
        Problem::NotAddressed { state } => {
            format!("it is `{state}`, not `addressed`")
        }
        Problem::Discontinuous {
            follower,
            follower_base,
            link_head,
        } => format!(
            "review {follower} follows it from {}, but it was recorded at HEAD {}",
            match follower_base {
                Some(base) => format!("base {}", short_rev(base)),
                None => "no recorded base".to_string(),
            },
            short_rev(link_head),
        ),
        Problem::NotRechecked { comments } => format!(
            "review {tip} does not record that it checked its gating comments again: {}",
            comments.join(", "),
        ),
    };
    format!("its chain back to a full review is broken at review {link}: {what}")
}

impl fmt::Display for Error {
    #[allow(clippy::too_many_lines)]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Core(err) => fmt::Display::fmt(err, f),
            Error::Host(err) => f.write_str(&err.message),
            Error::GateNoApprovedPlan(item) => {
                write!(
                    f,
                    "refusing to mark {item} reviewed: no approved implementation plan implements it — \
                     create a plan that `implements` `{item}`, then approve it: start a review `on` \
                     `plan/<slug>` and submit it with the `verdict` `approve` (or bypass the record \
                     checks with an `override_gate` reason)"
                )
            }
            Error::GateNoApprovedChangeReview { item, plans } => {
                write!(
                    f,
                    "refusing to mark {item} reviewed: no approving change review implements {} — \
                     start a review `on` `change/HEAD` that `implements` `plan/{}` and submit it with \
                     the `verdict` `approve` (or bypass the record checks with an `override_gate` \
                     reason). Checked: {}",
                    if plans.len() == 1 {
                        format!("plan/{}", plans[0])
                    } else {
                        format!("any of its {} approved plans", plans.len())
                    },
                    plans.first().map_or("<slug>", String::as_str),
                    plans
                        .iter()
                        .map(|p| format!("plan/{p}"))
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            }
            Error::GateWorktreeDirty {
                path,
                paths,
                truncated,
            } => {
                let more = if *truncated > 0 {
                    format!(" …and {truncated} more")
                } else {
                    String::new()
                };
                write!(
                    f,
                    "refusing to mark this item reviewed: worktree {path} has uncommitted changes: {}{more} — \
                     commit or stash them, then retry. `override_gate` does NOT bypass this check: it waives \
                     the plan and change-review records only.",
                    paths.join(", ")
                )
            }
            Error::GateWorktreeUnobservable { item, cause } => {
                write!(
                    f,
                    "refusing to mark {item} reviewed: its worktree could not be inspected ({cause}) — \
                     an unobservable worktree is never a clean one. Fix the repository (or run from the \
                     project checkout), then retry. `override_gate` does NOT bypass this check."
                )
            }
            Error::GateStaleChangeReview {
                item,
                review_id,
                reviewed_head,
                observed_head,
            } => {
                let short = short_rev;
                match observed_head {
                    Some(observed) => write!(
                        f,
                        "refusing to mark {item} reviewed: the approving change review {review_id} \
                         was recorded at HEAD {} but the checkout is at HEAD {} — re-review the \
                         current HEAD: start a review `on` `change/HEAD` that `implements` \
                         `plan/<slug>` and submit it with the `verdict` `approve`, or, once that \
                         review is `addressed`, review only the commits since it: start a review \
                         `on` `change/HEAD` that `follows` `{review_id}` (or bypass the record \
                         checks with an `override_gate` reason)",
                        short(reviewed_head),
                        short(observed),
                    ),
                    None => write!(
                        f,
                        "refusing to mark {item} reviewed: the approving change review {review_id} \
                         was recorded at HEAD {}, but the checkout's own HEAD could not be \
                         observed, so no approval can be matched to it — re-review the current \
                         HEAD: start a review `on` `change/HEAD` that `implements` `plan/<slug>` \
                         and submit it with the `verdict` `approve`, or, once that review is \
                         `addressed`, review only the commits since it: start a review `on` \
                         `change/HEAD` that `follows` `{review_id}` (or bypass the record checks \
                         with an `override_gate` reason)",
                        short(reviewed_head),
                    ),
                }
            }
            Error::GateFollowUpChain {
                item,
                tip,
                link,
                problem,
            } => {
                use FollowUpChainProblem as Problem;
                let broken = broken_chain(tip, link, problem);
                let full_review = "run a full review of the current HEAD: start a review `on` \
                                   `change/HEAD` that `implements` `plan/<slug>`, without \
                                   `follows`, and submit it with the `verdict` `approve`";
                let remedy = match problem.as_ref() {
                    Problem::NotAddressed { state } if state == crate::gate::SUBMITTED => format!(
                        "resolve its comments and set the `state` of `{link}` to `addressed`, then \
                         retry, or {full_review}"
                    ),
                    Problem::NotRechecked { .. } => format!(
                        "review the current HEAD with a follow-up that checks them too and names \
                         every one in `rechecked`, or {full_review}"
                    ),
                    _ => full_review.to_string(),
                };
                write!(
                    f,
                    "refusing to mark {item} reviewed: the approving change review {tip} is a \
                     follow-up, and {broken} — {remedy} (or bypass the record checks with an \
                     `override_gate` reason)"
                )
            }
            Error::GateOverrideGateDisabled => {
                write!(
                    f,
                    "`override_gate` has nothing to bypass: the `reviewed` transition gate is not \
                     enforcing in this plan repo, so the write needs no override and the reason and \
                     actor would not be recorded — drop it, or enable the gate first with \
                     `rdm config set gates.reviewed true`"
                )
            }
            Error::GateOverrideEmptyReason => {
                write!(
                    f,
                    "`override_gate` requires a non-empty reason — it is recorded on the item as the \
                     audit trail for the bypass, e.g. \"hotfix: plan filed retroactively\""
                )
            }
            Error::GateOverrideNotAString => OverrideShapeError::NotAString.fmt(f),
            Error::GateOverrideNoActor => OverrideShapeError::NoActor.fmt(f),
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

impl From<OverrideShapeError> for Error {
    fn from(err: OverrideShapeError) -> Self {
        match err {
            OverrideShapeError::NotAString => Error::GateOverrideNotAString,
            OverrideShapeError::NoActor => Error::GateOverrideNoActor,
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

impl Error {
    /// The error as the gates extension reports it from an operation.
    ///
    /// A core error goes through the `gates` kit's core mapping, and a host
    /// operation's error is returned as the operation reported it. A gate
    /// error keeps its message and gets the code `gates.<variant in
    /// kebab-case>` (`gates.gate-no-approved-plan`) and the class
    /// rdm-extkit's table gave it while it was a core error: every refusal,
    /// and an override of a gate that is not enforcing, is `refused`; an
    /// empty override reason, and an override the call context cannot
    /// carry, is `invalid-input`.
    #[must_use]
    pub fn into_extension_error(self) -> ExtensionError {
        let kit = Kit::new(crate::GatesExtension::NAME);
        let class = match &self {
            Error::Core(_) | Error::Host(_) => None,
            Error::GateNoApprovedPlan(_)
            | Error::GateNoApprovedChangeReview { .. }
            | Error::GateWorktreeDirty { .. }
            | Error::GateWorktreeUnobservable { .. }
            | Error::GateStaleChangeReview { .. }
            | Error::GateFollowUpChain { .. }
            | Error::GateOverrideGateDisabled => Some(ErrorClass::Refused),
            Error::GateOverrideEmptyReason
            | Error::GateOverrideNotAString
            | Error::GateOverrideNoActor => Some(ErrorClass::InvalidInput),
        };
        match (self, class) {
            (Error::Core(err), _) => kit.core(err),
            (Error::Host(err), _) => err,
            (err, class) => {
                let debug = format!("{err:?}");
                let variant: String = debug
                    .chars()
                    .take_while(char::is_ascii_alphanumeric)
                    .collect();
                ExtensionError::new(
                    format!("{}.{}", kit.ns(), kebab(&variant)),
                    err.to_string(),
                    class.unwrap_or(ErrorClass::Internal),
                )
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_host_error_prints_its_message_and_keeps_its_code_and_class() {
        let host = ExtensionError::new("plans.frontmatter-parse", "bad plan", ErrorClass::Internal);
        let err = Error::from(host.clone());
        assert_eq!(err.to_string(), "bad plan");
        assert!(std::error::Error::source(&err).is_none());
        assert_eq!(err.into_extension_error(), host);
    }

    #[test]
    fn a_gate_error_keeps_its_code_and_class() {
        let cases = [
            (
                Error::GateNoApprovedPlan("task/x".to_string()),
                "gates.gate-no-approved-plan",
                ErrorClass::Refused,
            ),
            (
                Error::GateFollowUpChain {
                    item: "task/x".to_string(),
                    tip: "r2".to_string(),
                    link: "r1".to_string(),
                    problem: Box::new(FollowUpChainProblem::Cycle),
                },
                "gates.gate-follow-up-chain",
                ErrorClass::Refused,
            ),
            (
                Error::GateOverrideGateDisabled,
                "gates.gate-override-gate-disabled",
                ErrorClass::Refused,
            ),
            (
                Error::GateOverrideEmptyReason,
                "gates.gate-override-empty-reason",
                ErrorClass::InvalidInput,
            ),
            (
                Error::GateOverrideNotAString,
                "gates.gate-override-not-a-string",
                ErrorClass::InvalidInput,
            ),
            (
                Error::GateOverrideNoActor,
                "gates.gate-override-no-actor",
                ErrorClass::InvalidInput,
            ),
        ];
        for (err, code, class) in cases {
            let message = err.to_string();
            let ext = err.into_extension_error();
            assert_eq!(ext.code, code);
            assert_eq!(ext.class, class);
            assert_eq!(ext.message, message);
        }
        let ext = Error::from(rdm_core::error::Error::ProjectNotFound("x".to_string()))
            .into_extension_error();
        assert_eq!(ext.code, "gates.project-not-found");
        assert_eq!(ext.class, ErrorClass::NotFound);
    }

    /// Wrapping a long `write!` literal across source lines without a `\`
    /// continuation bakes the source indentation into the message, so the
    /// rendered text carries a mid-sentence run of raw spaces. Every gate
    /// refusal is operator-facing (CLI stderr, and the server's 409
    /// problem-detail body), so the rendering is checked here for all of
    /// them at once rather than per message.
    #[test]
    fn operator_facing_gate_messages_render_without_space_runs() {
        use crate::FollowUpChainProblem as Problem;
        let follow_up_chain = |problem: Problem| {
            Error::GateFollowUpChain {
                item: "task/fix-bug".to_string(),
                tip: "r3".to_string(),
                link: "r1".to_string(),
                problem: Box::new(problem),
            }
            .to_string()
        };
        let rendered: Vec<(&str, String)> = vec![
            (
                "GateNoApprovedPlan",
                Error::GateNoApprovedPlan("task/fix-bug".to_string()).to_string(),
            ),
            (
                "GateNoApprovedChangeReview",
                Error::GateNoApprovedChangeReview {
                    item: "task/fix-bug".to_string(),
                    plans: vec!["plan/fix-bug".to_string()],
                }
                .to_string(),
            ),
            (
                "GateWorktreeDirty",
                Error::GateWorktreeDirty {
                    path: "/wt/gates".to_string(),
                    paths: vec!["oops.rs".to_string()],
                    truncated: 2,
                }
                .to_string(),
            ),
            (
                "GateWorktreeUnobservable",
                Error::GateWorktreeUnobservable {
                    item: "task/fix-bug".to_string(),
                    cause: "no such repository".to_string(),
                }
                .to_string(),
            ),
            (
                "GateStaleChangeReview (observed head)",
                Error::GateStaleChangeReview {
                    item: "task/fix-bug".to_string(),
                    review_id: "r1".to_string(),
                    reviewed_head: "a".repeat(40),
                    observed_head: Some("b".repeat(40)),
                }
                .to_string(),
            ),
            (
                "GateStaleChangeReview (unobserved head)",
                Error::GateStaleChangeReview {
                    item: "task/fix-bug".to_string(),
                    review_id: "r1".to_string(),
                    reviewed_head: "a".repeat(40),
                    observed_head: None,
                }
                .to_string(),
            ),
            ("GateFollowUpChain (cycle)", follow_up_chain(Problem::Cycle)),
            (
                "GateFollowUpChain (missing)",
                follow_up_chain(Problem::Missing {
                    follower: "r2".to_string(),
                }),
            ),
            (
                "GateFollowUpChain (wrong plan)",
                follow_up_chain(Problem::WrongPlan {
                    expected: "fix-bug".to_string(),
                    target: format!("change/{}", "a".repeat(40)),
                    implements: Some("plan/other".to_string()),
                }),
            ),
            (
                "GateFollowUpChain (no plan)",
                follow_up_chain(Problem::WrongPlan {
                    expected: "fix-bug".to_string(),
                    target: "task/fix-bug".to_string(),
                    implements: None,
                }),
            ),
            (
                "GateFollowUpChain (verdict)",
                follow_up_chain(Problem::NotApproving {
                    verdict: Some("request-changes".to_string()),
                }),
            ),
            (
                "GateFollowUpChain (no verdict)",
                follow_up_chain(Problem::NotApproving { verdict: None }),
            ),
            (
                "GateFollowUpChain (submitted)",
                follow_up_chain(Problem::NotAddressed {
                    state: "submitted".to_string(),
                }),
            ),
            (
                "GateFollowUpChain (dismissed)",
                follow_up_chain(Problem::NotAddressed {
                    state: "dismissed".to_string(),
                }),
            ),
            (
                "GateFollowUpChain (discontinuous)",
                follow_up_chain(Problem::Discontinuous {
                    follower: "r2".to_string(),
                    follower_base: Some("c".repeat(40)),
                    link_head: "a".repeat(40),
                }),
            ),
            (
                "GateFollowUpChain (no base)",
                follow_up_chain(Problem::Discontinuous {
                    follower: "r2".to_string(),
                    follower_base: None,
                    link_head: "a".repeat(40),
                }),
            ),
            (
                "GateOverrideEmptyReason",
                Error::GateOverrideEmptyReason.to_string(),
            ),
            (
                "GateOverrideGateDisabled",
                Error::GateOverrideGateDisabled.to_string(),
            ),
            (
                "GateOverrideNotAString",
                Error::GateOverrideNotAString.to_string(),
            ),
            (
                "GateOverrideNoActor",
                Error::GateOverrideNoActor.to_string(),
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
