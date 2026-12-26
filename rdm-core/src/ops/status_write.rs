//! What `phase update` and `task update` read from the invoking environment
//! before a status write: the `review_sha`/`review_branch` stamp, the
//! needs-review warning, and the refusal of a source binding without a
//! status.
//!
//! The worktree side of the write — binding an explicit source checkout,
//! validating `--start-commit` and observing the item's worktree for the
//! `reviewed` gate — is the worktrees extension's (`rdm_ext_worktrees`,
//! the `worktree.status` operation). Its answer arrives here as a
//! [`WorktreeStatus`], and the invoking checkout as [`StatusWriteEnv`], so
//! the CLI (over git directly) and an operation (over the host's workspace
//! ports) run this one composition. The item's siblings — for a phase, the
//! other phases of its roadmap — come from the item's owner as
//! [`Siblings`], so this module reads no kind of its own.

use serde::{Deserialize, Serialize};

use crate::error::Error;
use crate::item_ref::ItemRef;
use crate::worktree::WorktreeObservation;
use rdm_kernel::source::ChangeSource;

/// Whether an ancestor (first) is an ancestor of a descendant (second) in
/// the invoking checkout; `Err` names why git could not say.
pub type AncestryCheck<'a> = Box<dyn Fn(&str, &str) -> Result<bool, String> + 'a>;

/// The invoking environment a status write reads.
pub struct StatusWriteEnv<'a> {
    /// The checkout the caller runs in, when it runs in one.
    pub checkout: Option<&'a dyn ChangeSource>,
    /// Whether `ancestor` is an ancestor of `descendant` (a SHA, `HEAD` or
    /// a branch) in the invoking checkout.
    pub is_ancestor: AncestryCheck<'a>,
}

/// The explicit source binding of a status write (`--source`, `--base`,
/// `--expected-head`, `--expected-branch`, `--no-code`).
///
/// In JSON (the `worktree.status` operation's `source` input) every field
/// is optional and an unset one is left out.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceBinding {
    /// `--source`: the registered checkout to bind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// `--base`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
    /// `--expected-head`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_head: Option<String>,
    /// `--expected-branch`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_branch: Option<String>,
    /// `--no-code`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_code: bool,
}

impl SourceBinding {
    /// Whether any of the binding's flags was given.
    #[must_use]
    pub fn is_explicit(&self) -> bool {
        self.path.is_some()
            || self.base.is_some()
            || self.expected_head.is_some()
            || self.expected_branch.is_some()
            || self.no_code
    }
}

/// One status write's request.
pub struct StatusWriteRequest<'a> {
    /// The phase or task written.
    pub item: ItemRef,
    /// Whether a status is being set.
    pub status_given: bool,
    /// Whether the status set is `needs-review`.
    pub needs_review: bool,
    /// The explicit source binding.
    pub source: SourceBinding,
    /// The project's configured default branch.
    pub default_branch: &'a str,
    /// The item's siblings' stamps, which the needs-review warning measures
    /// the stamped head against; the item's owner reads them.
    pub siblings: Siblings,
}

/// What the item's owner knows of the item's siblings for the needs-review
/// warning: whether the item has siblings at all, and if so the commit each
/// stamped.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Siblings {
    /// The item has no siblings (a task): the warning measures the stamped
    /// head against the default branch.
    #[default]
    None,
    /// The item has siblings, but they could not be read: no warning.
    Unreadable,
    /// The item's siblings' stamps, in order and excluding the item: each
    /// sibling's `review_sha`, or else its landed `commit`; a sibling with
    /// neither is left out.
    Stamped(Vec<String>),
}

/// The source identity an explicit binding resolved: what a status write
/// stamps as `review_sha`/`review_branch` in place of the invoking
/// checkout's.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceStamp {
    /// The bound checkout's full HEAD SHA.
    pub head: String,
    /// The bound checkout's branch.
    pub branch: String,
}

/// The worktrees extension's answer for one status write (the
/// `worktree.status` operation's output): the explicit source binding's
/// identity, the validated `--start-commit`, and the `reviewed` gate's one
/// observation of the item's worktree. Every field is `None` when nothing
/// was asked of it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorktreeStatus {
    /// The identity the explicit source binding resolved.
    #[serde(default)]
    pub source: Option<SourceStamp>,
    /// The validated `--start-commit`, to record as `started_head`.
    #[serde(default)]
    pub start_commit: Option<String>,
    /// The item's worktree as observed for the `reviewed` gate.
    #[serde(default)]
    pub observed: Option<WorktreeObservation>,
}

/// What a status write stamps and checks, prepared before it is written.
pub struct PreparedStatusWrite {
    /// The `review_sha` to stamp.
    pub review_sha: Option<String>,
    /// The `review_branch` to stamp.
    pub review_branch: Option<String>,
    /// The `started_head` to record.
    pub started_head: Option<String>,
    /// The needs-review warning, when the stamped head has nothing to
    /// review.
    pub warning: Option<String>,
}

/// Why a status write was refused before anything was written.
#[derive(Debug)]
pub enum StatusWriteError {
    /// A core error.
    Core(Error),
    /// A refusal, with its message.
    Refused(String),
}

impl From<Error> for StatusWriteError {
    fn from(err: Error) -> Self {
        StatusWriteError::Core(err)
    }
}

impl std::fmt::Display for StatusWriteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StatusWriteError::Core(err) => write!(f, "{err}"),
            StatusWriteError::Refused(message) => f.write_str(message),
        }
    }
}

/// The needs-review warning: the stamped `review_sha` has nothing to review.
///
/// For an item with siblings ([`Siblings::Stamped`]), the latest sibling
/// stamp `HEAD` contains is the baseline: `review_sha` equal to it means no
/// new commit since, and with no such sibling the baseline is the default
/// branch. For an item without siblings ([`Siblings::None`]) the baseline is
/// always the default branch. Siblings that could not be read, an item with
/// siblings and no invoking checkout, and any git failure suppress the
/// warning. The warning names the item by its kind.
fn needs_review_warning(
    req: &StatusWriteRequest<'_>,
    env: &StatusWriteEnv<'_>,
    review_sha: &str,
    review_branch: Option<&str>,
) -> Option<String> {
    let default_branch = req.default_branch;
    if review_branch == Some(default_branch) {
        return None;
    }
    let (kind, name) = match &req.item {
        ItemRef::Roadmap { roadmap } => ("roadmap", roadmap.as_str()),
        ItemRef::Phase { stem, .. } => ("phase", stem.as_str()),
        ItemRef::Task { slug } => ("task", slug.as_str()),
        ItemRef::Plan { slug } => ("plan", slug.as_str()),
    };
    let beyond_default = || match (env.is_ancestor)(review_sha, default_branch) {
        Ok(true) => Some(format!(
            "warning: {kind} '{name}' is now needs-review, but HEAD has no commits beyond '{default_branch}' — there may be nothing to review. Confirm this {kind}'s work was committed before finalizing."
        )),
        _ => None,
    };
    let stamps = match &req.siblings {
        Siblings::None => return beyond_default(),
        Siblings::Unreadable => return None,
        Siblings::Stamped(stamps) => stamps,
    };
    env.checkout?;
    let mut candidates: Vec<&String> = Vec::new();
    for sha in stamps {
        match (env.is_ancestor)(sha, "HEAD") {
            Ok(true) => {
                if !candidates.contains(&sha) {
                    candidates.push(sha);
                }
            }
            Ok(false) => {}
            Err(_) => return None,
        }
    }
    let mut prior_sibling_sha: Option<&String> = None;
    'outer: for candidate in &candidates {
        for other in &candidates {
            if other == candidate {
                continue;
            }
            match (env.is_ancestor)(other, candidate) {
                Ok(true) => {}
                Ok(false) => continue 'outer,
                Err(_) => return None,
            }
        }
        prior_sibling_sha = Some(candidate);
        break;
    }
    match prior_sibling_sha {
        Some(sibling_sha) if review_sha == sibling_sha.as_str() => Some(format!(
            "warning: {kind} '{name}' is now needs-review, but HEAD has no new commit since the previous finalized {kind} — there may be nothing to review. Confirm this {kind}'s work was committed before finalizing."
        )),
        Some(_) => None,
        None => beyond_default(),
    }
}

/// Refuses an explicit source binding without a status: the binding only
/// says which checkout a status write stamps.
///
/// # Errors
///
/// [`StatusWriteError::Refused`] for a source binding without a status.
pub fn check_source_binding(req: &StatusWriteRequest<'_>) -> Result<(), StatusWriteError> {
    if req.source.is_explicit() && !req.status_given {
        return Err(StatusWriteError::Refused(
            "source binding requires an explicit --status".to_string(),
        ));
    }
    Ok(())
}

/// Everything `task update`/`phase update` read from the environment
/// between parsing their arguments and writing: the stamp from the
/// invoking checkout (`needs-review` only), replaced by the explicit source
/// binding's identity from `worktree` when there is one, the `started_head`
/// `worktree` validated, and the needs-review warning.
///
/// # Errors
///
/// [`StatusWriteError::Refused`] for a source binding without a status.
pub fn prepare_status_write(
    req: &StatusWriteRequest<'_>,
    env: &StatusWriteEnv<'_>,
    worktree: &WorktreeStatus,
) -> Result<PreparedStatusWrite, StatusWriteError> {
    check_source_binding(req)?;
    let (mut review_sha, mut review_branch) = (None, None);
    if req.needs_review
        && let Some(checkout) = env.checkout
    {
        review_sha = checkout.rev_parse("HEAD").ok().flatten();
        review_branch = checkout.current_branch().ok().flatten();
    }
    if let Some(source) = &worktree.source
        && req.needs_review
    {
        review_sha = Some(source.head.clone());
    }
    if let Some(source) = &worktree.source
        && review_sha.is_some()
    {
        review_branch = Some(source.branch.clone());
    }
    let started_head = worktree.start_commit.clone();
    let warning = review_sha
        .as_deref()
        .and_then(|sha| needs_review_warning(req, env, sha, review_branch.as_deref()));
    Ok(PreparedStatusWrite {
        review_sha,
        review_branch,
        started_head,
        warning,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rdm_kernel::source::{SourceEntry, SourceHistory, SourceListing, SourceRepo};

    /// A checkout that answers nothing: the warning only needs one present.
    struct Checkout;

    impl SourceRepo for Checkout {
        fn rev_parse(&self, _rev: &str) -> rdm_kernel::Result<Option<String>> {
            Ok(None)
        }
        fn read_at(&self, _rev: &str, _path: &str) -> rdm_kernel::Result<SourceEntry> {
            Ok(SourceEntry::RevMissing)
        }
        fn list_at(&self, _rev: &str, _dir: &str) -> rdm_kernel::Result<SourceListing> {
            Ok(SourceListing::PathMissing)
        }
        fn unified_diff(
            &self,
            _base: &str,
            _head: &str,
            _path: &str,
        ) -> rdm_kernel::Result<Option<String>> {
            Ok(None)
        }
        fn history_at(&self, _rev: &str, _days: u32) -> rdm_kernel::Result<SourceHistory> {
            Ok(SourceHistory::RevMissing)
        }
    }

    impl ChangeSource for Checkout {
        fn merge_base(&self, _a: &str, _b: &str) -> rdm_kernel::Result<Option<String>> {
            Ok(None)
        }
        fn current_branch(&self) -> rdm_kernel::Result<Option<String>> {
            Ok(None)
        }
        fn is_reachable(&self, _commit: &str) -> rdm_kernel::Result<bool> {
            Ok(true)
        }
    }

    /// History in which `main` < `a` < `b` < `HEAD`, and `x` is unknown.
    fn is_ancestor(ancestor: &str, descendant: &str) -> Result<bool, String> {
        let order = ["main", "a", "b", "HEAD"];
        let at = |rev: &str| order.iter().position(|known| *known == rev);
        match (at(ancestor), at(descendant)) {
            (Some(ancestor), Some(descendant)) => Ok(ancestor <= descendant),
            _ => Err(format!("unknown revision {ancestor}")),
        }
    }

    fn phase(siblings: Siblings) -> StatusWriteRequest<'static> {
        StatusWriteRequest {
            item: ItemRef::Phase {
                roadmap: "alpha".to_string(),
                stem: "phase-2-two".to_string(),
            },
            status_given: true,
            needs_review: true,
            source: SourceBinding::default(),
            default_branch: "main",
            siblings,
        }
    }

    fn warning(req: &StatusWriteRequest<'_>, checkout: bool, review_sha: &str) -> Option<String> {
        let env = StatusWriteEnv {
            checkout: checkout.then_some(&Checkout as &dyn ChangeSource),
            is_ancestor: Box::new(is_ancestor),
        };
        needs_review_warning(req, &env, review_sha, Some("feature"))
    }

    fn stamped(shas: &[&str]) -> Siblings {
        Siblings::Stamped(shas.iter().map(ToString::to_string).collect())
    }

    const SINCE_SIBLING: &str = "warning: phase 'phase-2-two' is now needs-review, but HEAD has no new commit since the previous finalized phase — there may be nothing to review. Confirm this phase's work was committed before finalizing.";

    #[test]
    fn a_head_equal_to_the_latest_sibling_stamp_has_nothing_to_review() {
        let req = phase(stamped(&["a", "b"]));
        assert_eq!(warning(&req, true, "b").as_deref(), Some(SINCE_SIBLING));
    }

    #[test]
    fn a_head_beyond_the_latest_sibling_stamp_has_something_to_review() {
        assert_eq!(warning(&phase(stamped(&["a"])), true, "b"), None);
    }

    #[test]
    fn with_no_sibling_stamp_the_baseline_is_the_default_branch() {
        assert_eq!(
            warning(&phase(stamped(&[])), true, "main").as_deref(),
            Some(
                "warning: phase 'phase-2-two' is now needs-review, but HEAD has no commits beyond 'main' — there may be nothing to review. Confirm this phase's work was committed before finalizing."
            )
        );
        assert_eq!(warning(&phase(stamped(&[])), true, "a"), None);
    }

    #[test]
    fn unreadable_siblings_an_unknown_stamp_or_no_checkout_warn_of_nothing() {
        assert_eq!(warning(&phase(Siblings::Unreadable), true, "main"), None);
        assert_eq!(warning(&phase(stamped(&["x"])), true, "main"), None);
        assert_eq!(warning(&phase(stamped(&["b"])), false, "b"), None);
    }

    #[test]
    fn an_item_without_siblings_is_measured_against_the_default_branch() {
        let req = StatusWriteRequest {
            item: ItemRef::Task {
                slug: "fix-it".to_string(),
            },
            ..phase(Siblings::None)
        };
        assert_eq!(
            warning(&req, false, "main").as_deref(),
            Some(
                "warning: task 'fix-it' is now needs-review, but HEAD has no commits beyond 'main' — there may be nothing to review. Confirm this task's work was committed before finalizing."
            )
        );
        assert_eq!(warning(&req, false, "a"), None);
    }
}
