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
//! ports) run this one composition.

use serde::{Deserialize, Serialize};

use crate::error::Error;
use crate::item_ref::ItemRef;
use crate::source::ChangeSource;
use crate::store::Store;
use crate::worktree::WorktreeObservation;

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

/// The `started_head` recorded on the phase or task `item`, if it has one:
/// what a status write hands the worktrees extension to default a source
/// binding's base to. `None` for any other item, or one that cannot be read.
#[must_use]
pub fn recorded_started_head(store: &impl Store, project: &str, item: &ItemRef) -> Option<String> {
    match item {
        ItemRef::Phase { roadmap, stem } => crate::io::load_phase(store, project, roadmap, stem)
            .ok()
            .and_then(|doc| doc.frontmatter.started_head),
        ItemRef::Task { slug } => crate::io::load_task(store, project, slug)
            .ok()
            .and_then(|doc| doc.frontmatter.started_head),
        _ => None,
    }
}

/// The needs-review warning: the stamped `review_sha` has nothing to review.
///
/// For a phase, a sibling phase's stamped (or landed) commit that `HEAD`
/// contains is the baseline: `review_sha` equal to the latest such sibling
/// means no new commit since. Otherwise — and always for a task — the
/// baseline is the default branch. Any git failure suppresses the warning.
fn needs_review_warning(
    store: &impl Store,
    project: &str,
    req: &StatusWriteRequest<'_>,
    env: &StatusWriteEnv<'_>,
    review_sha: &str,
    review_branch: Option<&str>,
) -> Option<String> {
    let default_branch = req.default_branch;
    if review_branch == Some(default_branch) {
        return None;
    }
    match &req.item {
        ItemRef::Task { slug } => match (env.is_ancestor)(review_sha, default_branch) {
            Ok(true) => Some(format!(
                "warning: task '{slug}' is now needs-review, but HEAD has no commits beyond '{default_branch}' — there may be nothing to review. Confirm this task's work was committed before finalizing."
            )),
            _ => None,
        },
        ItemRef::Phase { roadmap, stem } => {
            env.checkout?;
            let phases = crate::ops::phase::list_phases(store, project, roadmap).ok()?;
            let mut candidates: Vec<String> = Vec::new();
            for (other, doc) in &phases {
                if other == stem {
                    continue;
                }
                let Some(sha) = doc
                    .frontmatter
                    .review_sha
                    .clone()
                    .or_else(|| doc.frontmatter.commit.clone())
                else {
                    continue;
                };
                match (env.is_ancestor)(&sha, "HEAD") {
                    Ok(true) => {
                        if !candidates.contains(&sha) {
                            candidates.push(sha);
                        }
                    }
                    Ok(false) => {}
                    Err(_) => return None,
                }
            }
            let mut prior_sibling_sha: Option<String> = None;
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
                prior_sibling_sha = Some(candidate.clone());
                break;
            }
            if let Some(sibling_sha) = prior_sibling_sha {
                if review_sha == sibling_sha {
                    return Some(format!(
                        "warning: phase '{stem}' is now needs-review, but HEAD has no new commit since the previous finalized phase — there may be nothing to review. Confirm this phase's work was committed before finalizing."
                    ));
                }
                return None;
            }
            match (env.is_ancestor)(review_sha, default_branch) {
                Ok(true) => Some(format!(
                    "warning: phase '{stem}' is now needs-review, but HEAD has no commits beyond '{default_branch}' — there may be nothing to review. Confirm this phase's work was committed before finalizing."
                )),
                _ => None,
            }
        }
        _ => None,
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
    store: &impl Store,
    project: &str,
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
    let warning = review_sha.as_deref().and_then(|sha| {
        needs_review_warning(store, project, req, env, sha, review_branch.as_deref())
    });
    Ok(PreparedStatusWrite {
        review_sha,
        review_branch,
        started_head,
        warning,
    })
}
