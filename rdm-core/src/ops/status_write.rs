//! What `phase update` and `task update` read from the invoking environment
//! before a status write: the `review_sha`/`review_branch` stamp, the
//! explicit source binding, the `--start-commit` validation, the
//! needs-review warning and the `reviewed` gate's worktree probe.
//!
//! The environment arrives as [`StatusWriteEnv`] — the invoking checkout's
//! change source, the repositories' worktrees, and two git queries — so the
//! CLI (over git directly) and an operation (over the host's workspace
//! ports) run this one composition.

use std::path::{Path, PathBuf};

use crate::error::Error;
use crate::item_ref::ItemRef;
use crate::source::{ChangeSource, LinkedWorktree, WorktreeRepo};
use crate::store::Store;
use crate::worktree::{RepoWorktreeProbe, ReviewSource, ReviewSourceRequest};

/// A [`WorktreeRepo`] trait object as a sized [`WorktreeRepo`], so a
/// [`RepoWorktreeProbe`] can run over one.
#[derive(Clone, Copy)]
pub struct DynWorktreeRepo<'a>(pub &'a dyn WorktreeRepo);

impl WorktreeRepo for DynWorktreeRepo<'_> {
    fn linked_worktrees(&self) -> rdm_kernel::Result<Vec<LinkedWorktree>> {
        self.0.linked_worktrees()
    }

    fn status_porcelain(&self, checkout: &Path) -> rdm_kernel::Result<String> {
        self.0.status_porcelain(checkout)
    }

    fn current_branch(&self, checkout: &Path) -> rdm_kernel::Result<Option<String>> {
        self.0.current_branch(checkout)
    }

    fn head(&self, checkout: &Path) -> rdm_kernel::Result<String> {
        self.0.head(checkout)
    }

    fn resolve_commit(&self, checkout: &Path, rev: &str) -> rdm_kernel::Result<String> {
        self.0.resolve_commit(checkout, rev)
    }

    fn is_ancestor(&self, checkout: &Path, a: &str, d: &str) -> rdm_kernel::Result<bool> {
        self.0.is_ancestor(checkout, a, d)
    }

    fn merge_base(&self, checkout: &Path, a: &str, b: &str) -> rdm_kernel::Result<String> {
        self.0.merge_base(checkout, a, b)
    }

    fn changed_paths(
        &self,
        checkout: &Path,
        base: &str,
        head: &str,
    ) -> rdm_kernel::Result<Vec<String>> {
        self.0.changed_paths(checkout, base, head)
    }

    fn diff(&self, checkout: &Path, base: &str, head: &str) -> rdm_kernel::Result<String> {
        self.0.diff(checkout, base, head)
    }

    fn common_dir(&self, checkout: &Path) -> rdm_kernel::Result<PathBuf> {
        self.0.common_dir(checkout)
    }

    fn canonical_path(&self, path: &Path) -> std::io::Result<PathBuf> {
        self.0.canonical_path(path)
    }
}

/// The worktree probe the `reviewed` gate reads.
pub type StatusGateProbe<'a> = RepoWorktreeProbe<DynWorktreeRepo<'a>>;

/// Whether an ancestor (first) is an ancestor of a descendant (second) in
/// the invoking checkout; `Err` names why git could not say.
pub type AncestryCheck<'a> = Box<dyn Fn(&str, &str) -> Result<bool, String> + 'a>;

/// Whether a SHA names a commit in the repository at a path; `Err` names
/// why git could not say.
pub type CommitCheck<'a> = Box<dyn Fn(&Path, &str) -> Result<bool, String> + 'a>;

/// The invoking environment a status write reads.
pub struct StatusWriteEnv<'a> {
    /// The checkout the caller runs in, when it runs in one.
    pub checkout: Option<&'a dyn ChangeSource>,
    /// The worktrees of the checkout's project repository (refused when it
    /// is the plan repo), or why there are none.
    pub checkout_worktrees: Result<&'a dyn WorktreeRepo, String>,
    /// The worktrees of the project's selected source repository (refused
    /// when it is the plan repo), or why there are none.
    pub source_worktrees: Result<&'a dyn WorktreeRepo, String>,
    /// Whether `ancestor` is an ancestor of `descendant` (a SHA, `HEAD` or
    /// a branch) in the invoking checkout.
    pub is_ancestor: AncestryCheck<'a>,
    /// Whether `sha` names a commit in the repository at `path`.
    pub commit_exists: CommitCheck<'a>,
}

/// The explicit source binding of a status write (`--source`, `--base`,
/// `--expected-head`, `--expected-branch`, `--no-code`).
#[derive(Debug, Clone, Default)]
pub struct SourceBinding {
    /// `--source`: the registered checkout to bind.
    pub path: Option<String>,
    /// `--base`.
    pub base: Option<String>,
    /// `--expected-head`.
    pub expected_head: Option<String>,
    /// `--expected-branch`.
    pub expected_branch: Option<String>,
    /// `--no-code`.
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
    /// `--start-commit`.
    pub start_commit: Option<&'a str>,
    /// The project's configured default branch.
    pub default_branch: &'a str,
}

/// What a status write stamps and checks, prepared before it is written.
pub struct PreparedStatusWrite<'a> {
    /// The `review_sha` to stamp.
    pub review_sha: Option<String>,
    /// The `review_branch` to stamp.
    pub review_branch: Option<String>,
    /// The `started_head` to record.
    pub started_head: Option<String>,
    /// The needs-review warning, when the stamped head has nothing to
    /// review.
    pub warning: Option<String>,
    /// The `reviewed` gate's worktree probe: bound to the explicit source,
    /// else over the invoking checkout's worktrees. Read only when the gate
    /// is enabled.
    pub gate_probe: Option<StatusGateProbe<'a>>,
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

fn started_head_of(store: &impl Store, project: &str, item: &ItemRef) -> Option<String> {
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

/// The explicit source binding resolved: the probe bound to it, and the
/// identity it resolved.
///
/// # Errors
///
/// [`StatusWriteError::Refused`] with `source_worktrees`' reason when there
/// is no source repository to bind; a [`StatusWriteError::Core`] error from
/// [`crate::worktree::resolve_review_source`].
pub fn bind_source<'a>(
    store: &impl Store,
    project: &str,
    item: &ItemRef,
    binding: &SourceBinding,
    default_branch: &str,
    report_moved_head: bool,
    source_worktrees: &Result<&'a dyn WorktreeRepo, String>,
) -> Result<(StatusGateProbe<'a>, ReviewSource), StatusWriteError> {
    let repo = source_worktrees
        .as_ref()
        .map_err(|reason| StatusWriteError::Refused(reason.clone()))?;
    let request = ReviewSourceRequest {
        path: binding.path.clone(),
        base: binding.base.clone(),
        expected_head: binding.expected_head.clone(),
        expected_branch: binding.expected_branch.clone(),
        default_branch: default_branch.to_string(),
        no_code: binding.no_code,
        started_head: started_head_of(store, project, item),
        report_moved_head,
    };
    let probe = RepoWorktreeProbe::new(DynWorktreeRepo(*repo));
    let identity = crate::worktree::resolve_review_source(&probe, item, &request)?;
    Ok((probe.with_source(item.clone(), request), identity))
}

/// Validates `--start-commit <sha>` for `item`: a full commit SHA that
/// exists in the explicit `--source` checkout (`source_path`), else in the
/// item's registered worktree.
///
/// # Errors
///
/// [`StatusWriteError::Refused`] naming `sha` when it is not a full commit
/// SHA, when there is no checkout to validate against, or when it does not
/// resolve to a commit there (naming that path).
pub fn validate_start_commit(
    item: &ItemRef,
    source_path: Option<&str>,
    env: &StatusWriteEnv<'_>,
    sha: &str,
) -> Result<String, StatusWriteError> {
    let refused = StatusWriteError::Refused;
    crate::model::ReviewTarget::validate_change_identity(sha, None)
        .map_err(|e| refused(format!("invalid --start-commit '{sha}': {e}")))?;
    let repo_path: PathBuf = match source_path {
        Some(path) => PathBuf::from(path),
        None => {
            let repo = env
                .checkout_worktrees
                .as_ref()
                .map_err(|e| refused(e.clone()))?;
            let key = crate::worktree::review_worktree_item(item);
            let registered = match key {
                Some(key) => repo
                    .linked_worktrees()
                    .map_err(|e| refused(e.to_string()))?
                    .into_iter()
                    .find(|w| w.key == key),
                None => None,
            };
            registered.map(|w| w.path).ok_or_else(|| {
                refused(format!(
                    "cannot validate --start-commit '{sha}': no rdm worktree is registered for \
                     this item — create one with `rdm worktree add`, or pass --source to validate \
                     against an explicit checkout"
                ))
            })?
        }
    };
    if !(env.commit_exists)(&repo_path, sha).map_err(refused)? {
        return Err(refused(format!(
            "--start-commit '{sha}' does not resolve to a commit in '{}'",
            repo_path.display()
        )));
    }
    Ok(sha.to_string())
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

/// Everything `task update`/`phase update` read from the environment
/// between parsing their arguments and writing: the stamp from the
/// invoking checkout (`needs-review` only), the explicit source binding
/// (which then supplies the stamp and the gate's probe), the
/// `--start-commit` validation, the needs-review warning and the gate's
/// probe over the invoking checkout's worktrees.
///
/// # Errors
///
/// [`StatusWriteError::Refused`] for a source binding without a status,
/// an unbindable source or an invalid `--start-commit`;
/// [`StatusWriteError::Core`] for a source binding that does not resolve.
pub fn prepare_status_write<'a>(
    store: &impl Store,
    project: &str,
    req: &StatusWriteRequest<'_>,
    env: &StatusWriteEnv<'a>,
) -> Result<PreparedStatusWrite<'a>, StatusWriteError> {
    let explicit = req.source.is_explicit();
    if explicit && !req.status_given {
        return Err(StatusWriteError::Refused(
            "source binding requires an explicit --status".to_string(),
        ));
    }
    let binding = if explicit {
        Some(bind_source(
            store,
            project,
            &req.item,
            &req.source,
            req.default_branch,
            false,
            &env.source_worktrees,
        )?)
    } else {
        None
    };
    let (mut review_sha, mut review_branch) = (None, None);
    if req.needs_review
        && let Some(checkout) = env.checkout
    {
        review_sha = checkout.rev_parse("HEAD").ok().flatten();
        review_branch = checkout.current_branch().ok().flatten();
    }
    if let Some((_, source)) = &binding
        && req.needs_review
    {
        review_sha = Some(source.head.clone());
    }
    if let Some((_, source)) = &binding
        && review_sha.is_some()
    {
        review_branch = Some(source.branch.clone());
    }
    let started_head = req
        .start_commit
        .map(|sha| validate_start_commit(&req.item, req.source.path.as_deref(), env, sha))
        .transpose()?;
    let warning = review_sha.as_deref().and_then(|sha| {
        needs_review_warning(store, project, req, env, sha, review_branch.as_deref())
    });
    let gate_probe = match binding {
        Some((probe, _)) => Some(probe),
        None => env
            .checkout_worktrees
            .as_ref()
            .ok()
            .map(|repo| RepoWorktreeProbe::new(DynWorktreeRepo(*repo))),
    };
    Ok(PreparedStatusWrite {
        review_sha,
        review_branch,
        started_head,
        warning,
        gate_probe,
    })
}

/// A worktree probe that already observed its one item: the `reviewed`
/// gate observes the worktree once per write, so its answer can be taken
/// before the write — by a caller whose probe reads through the same handle
/// the write needs.
pub struct ObservedProbe {
    answer:
        std::cell::RefCell<Option<crate::error::Result<Option<crate::worktree::WorktreeCheck>>>>,
}

impl ObservedProbe {
    /// `probe`'s answer for `item`, taken now.
    #[must_use]
    pub fn observe(probe: &dyn crate::worktree::WorktreeProbe, item: &ItemRef) -> ObservedProbe {
        ObservedProbe {
            answer: std::cell::RefCell::new(Some(probe.worktree_for(item))),
        }
    }
}

impl crate::worktree::WorktreeProbe for ObservedProbe {
    /// The observed answer; asked again, an error.
    fn worktree_for(
        &self,
        _item: &ItemRef,
    ) -> crate::error::Result<Option<crate::worktree::WorktreeCheck>> {
        self.answer.borrow_mut().take().unwrap_or_else(|| {
            Err(Error::Git(
                "the worktree was already observed for this write".to_string(),
            ))
        })
    }
}
