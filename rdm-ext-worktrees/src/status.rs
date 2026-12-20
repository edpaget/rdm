//! The worktree side of one `phase update`/`task update` status write: the
//! explicit source binding's identity, the `--start-commit` validation and
//! the `reviewed` gate's one observation of the item's worktree.
//!
//! [`worktree_status`] answers it over [`WorktreePorts`] — the repositories'
//! worktrees and a commit check — as the `worktree.status` operation reads
//! them from the host's workspace ports ([`HostWorktrees`]). Every writer,
//! the `phase.update`/`task.update` operations and the CLI's `phase
//! update`/`task update` alike, reaches it through that operation
//! (`rdm_extkit::status::prepare_write`), then stamps and writes from the
//! answer (`rdm_core::ops::status_write`).

use std::path::{Path, PathBuf};

use rdm_core::item_ref::ItemRef;
use rdm_core::ops::status_write::{SourceBinding, SourceStamp, WorktreeStatus};
use rdm_host::{Host, HostWorktreeRepo, RepoFacet, RepoRole};
use rdm_kernel::source::WorktreeRepo;
use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::probe::{DynWorktreeRepo, RepoWorktreeProbe, observe, review_worktree_item};
use crate::source::bind_source;

/// Whether a SHA names a commit in the repository at a path; `Err` names
/// why git could not say.
pub type CommitCheck<'a> = Box<dyn Fn(&Path, &str) -> std::result::Result<bool, String> + 'a>;

/// The repositories a status write's worktree side reads.
pub struct WorktreePorts<'a> {
    /// The worktrees of the checkout's project repository (refused when it
    /// is the plan repo), or why there are none.
    pub checkout_worktrees: std::result::Result<&'a dyn WorktreeRepo, String>,
    /// The worktrees of the project's selected source repository (refused
    /// when it is the plan repo), or why there are none.
    pub source_worktrees: std::result::Result<&'a dyn WorktreeRepo, String>,
    /// Whether `sha` names a commit in the repository at `path`.
    pub commit_exists: CommitCheck<'a>,
}

/// What one status write asks of its worktree side.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatusRequest {
    /// The phase or task written.
    pub item: ItemRef,
    /// The explicit source binding; bound when any of its flags is given.
    #[serde(default)]
    pub source: SourceBinding,
    /// The project's configured default branch.
    pub default_branch: String,
    /// The `started_head` the item already recorded, which defaults a
    /// binding's base.
    #[serde(default)]
    pub started_head: Option<String>,
    /// `--start-commit`, validated against the item's checkout.
    #[serde(default)]
    pub start_commit: Option<String>,
    /// Whether to observe the item's worktree for the `reviewed` gate.
    #[serde(default)]
    pub observe: bool,
}

/// Validates `--start-commit <sha>` for `item`: a full commit SHA that
/// exists in the explicit `--source` checkout (`source_path`), else in the
/// item's registered worktree.
///
/// # Errors
///
/// [`Error::Refused`] naming `sha` when it is not a full commit SHA, when
/// there is no checkout to validate against, or when it does not resolve to
/// a commit there (naming that path).
pub fn validate_start_commit(
    item: &ItemRef,
    source_path: Option<&str>,
    ports: &WorktreePorts<'_>,
    sha: &str,
) -> Result<String> {
    let refused = Error::Refused;
    rdm_core::model::ReviewTarget::validate_change_identity(sha, None)
        .map_err(|e| refused(format!("invalid --start-commit '{sha}': {e}")))?;
    let repo_path: PathBuf = match source_path {
        Some(path) => PathBuf::from(path),
        None => {
            let repo = ports
                .checkout_worktrees
                .as_ref()
                .map_err(|e| refused(e.clone()))?;
            let key = review_worktree_item(item);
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
    if !(ports.commit_exists)(&repo_path, sha).map_err(refused)? {
        return Err(refused(format!(
            "--start-commit '{sha}' does not resolve to a commit in '{}'",
            repo_path.display()
        )));
    }
    Ok(sha.to_string())
}

/// The worktree side of one status write, in the order a write has always
/// taken it: bind the explicit source when any binding flag is given (its
/// identity is what the write stamps), validate `--start-commit`, then —
/// only when asked — observe the item's worktree for the `reviewed` gate,
/// through the bound probe when there is one, else over the checkout's
/// worktrees. Nothing asked is left `None`.
///
/// # Errors
///
/// [`Error::Refused`] for an unbindable source or an invalid
/// `--start-commit`; the binding's own error for a source that does not
/// resolve.
pub fn worktree_status(ports: &WorktreePorts<'_>, req: &StatusRequest) -> Result<WorktreeStatus> {
    let binding = if req.source.is_explicit() {
        Some(bind_source(
            &ports.source_worktrees,
            &req.item,
            &req.source,
            &req.default_branch,
            req.started_head.clone(),
            false,
        )?)
    } else {
        None
    };
    let start_commit = req
        .start_commit
        .as_deref()
        .map(|sha| validate_start_commit(&req.item, req.source.path.as_deref(), ports, sha))
        .transpose()?;
    let observed =
        if req.observe {
            match &binding {
                Some((probe, _)) => Some(observe(probe, &req.item)),
                None => ports.checkout_worktrees.as_ref().ok().map(|repo| {
                    observe(&RepoWorktreeProbe::new(DynWorktreeRepo(*repo)), &req.item)
                }),
            }
        } else {
            None
        };
    Ok(WorktreeStatus {
        source: binding.map(|(_, identity)| SourceStamp {
            head: identity.head,
            branch: identity.branch,
        }),
        start_commit,
        observed,
    })
}

fn reason_or(host: &dyn Host, role: RepoRole, fallback: &str) -> String {
    match host.repo_location(role) {
        Some(Err(reason)) => reason,
        _ => host
            .repo_distinct_error(role)
            .unwrap_or_else(|| fallback.to_string()),
    }
}

/// Whether `sha` names a commit in the repository at `path`, through
/// whichever worktrees facet is attached.
fn commit_exists(host: &dyn Host, path: &Path, sha: &str) -> std::result::Result<bool, String> {
    for role in [RepoRole::Checkout, RepoRole::Source] {
        if host.repo_attached(role, RepoFacet::Worktrees) {
            return Ok(host.worktree_resolve_commit(role, path, sha).is_ok());
        }
    }
    Err("no git checkout is attached to this call".to_string())
}

/// The bridges an operation reads the host's workspace worktrees through,
/// owned so [`WorktreePorts`] can borrow them.
pub struct HostWorktrees<'a> {
    host: &'a dyn Host,
    checkout: HostWorktreeRepo<'a>,
    source: HostWorktreeRepo<'a>,
}

impl<'a> HostWorktrees<'a> {
    /// The bridges over `host`.
    #[must_use]
    pub fn new(host: &'a dyn Host) -> HostWorktrees<'a> {
        HostWorktrees {
            host,
            checkout: HostWorktreeRepo::new(host, RepoRole::Checkout),
            source: HostWorktreeRepo::new(host, RepoRole::Source),
        }
    }

    /// The status write's worktree ports: each facet the caller attached,
    /// and for one it did not, why (as the caller recorded it). The source
    /// role is refused when it is not distinct from the plan repo.
    #[must_use]
    pub fn ports(&self) -> WorktreePorts<'_> {
        let host = self.host;
        let checkout_worktrees: std::result::Result<&dyn WorktreeRepo, String> =
            if host.repo_attached(RepoRole::Checkout, RepoFacet::Worktrees) {
                Ok(&self.checkout)
            } else {
                Err(reason_or(
                    host,
                    RepoRole::Checkout,
                    "no git checkout is attached to this call",
                ))
            };
        let source_worktrees: std::result::Result<&dyn WorktreeRepo, String> =
            match host.repo_location(RepoRole::Source) {
                Some(Err(reason)) => Err(reason),
                _ => match host.repo_distinct_error(RepoRole::Source) {
                    Some(distinct) => Err(distinct),
                    None if host.repo_attached(RepoRole::Source, RepoFacet::Worktrees) => {
                        Ok(&self.source)
                    }
                    None => Err("no source repository is attached to this call".to_string()),
                },
            };
        WorktreePorts {
            checkout_worktrees,
            source_worktrees,
            commit_exists: Box::new(move |p: &Path, sha: &str| commit_exists(host, p, sha)),
        }
    }

    /// The source role's worktrees whether or not the source is distinct
    /// from the plan repo (`review source` binds it either way); or why
    /// there are none.
    ///
    /// # Errors
    ///
    /// Why the caller found no source repository.
    pub fn review_source_worktrees(&self) -> std::result::Result<&dyn WorktreeRepo, String> {
        match self.host.repo_location(RepoRole::Source) {
            Some(Err(reason)) => Err(reason),
            _ if self
                .host
                .repo_attached(RepoRole::Source, RepoFacet::Worktrees) =>
            {
                Ok(&self.source)
            }
            _ => Err("no source repository is attached to this call".to_string()),
        }
    }
}
