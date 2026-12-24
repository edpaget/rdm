//! Error type for git-porcelain operations on the plan repo.
//!
//! These errors arise from the remote/merge porcelain methods on
//! [`GitRepo`](crate::GitRepo) (`git_remote_add`, `git_remote_remove`,
//! `git_resolve_conflict`, …); a fetch, a pull or a push fails with the
//! kernel's [`SyncError`]. They are deliberately self-contained in
//! `rdm-store-git`, mirroring `rdm-git`'s `WorktreeError`:
//! the porcelain methods are not part of the [`Store`](rdm_kernel::store::Store)
//! trait, so they do not belong in `rdm-core`'s error enum, which a
//! filesystem-only build would otherwise compile in but never produce.

use rdm_kernel::error::SyncError;

/// Errors that can occur during git-porcelain operations.
///
/// Variants are matchable so callers can map each to an actionable message.
#[derive(Debug)]
pub enum GitError {
    /// The specified git remote was not found.
    RemoteNotFound(String),
    /// A git remote with the given name already exists.
    DuplicateRemote(String),
    /// The remote is configured in a file rdm does not edit, so it was not
    /// removed.
    RemoteElsewhere {
        /// The remote.
        name: String,
        /// The file.
        file: String,
    },
    /// No merge is in progress.
    NoMergeInProgress,
    /// A file is not in the unmerged list.
    NotConflicted(String),
    /// A git operation failed; carries a human-readable message.
    Git(String),
}

impl std::fmt::Display for GitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            GitError::RemoteNotFound(name) => unknown_remote(name).fmt(f),
            GitError::DuplicateRemote(name) => {
                write!(f, "remote '{name}' already exists")
            }
            GitError::RemoteElsewhere { name, file } => {
                write!(
                    f,
                    "remote '{name}' is configured in {file}, which rdm does not edit — remove \
                     it there. Nothing was changed"
                )
            }
            GitError::NoMergeInProgress => {
                write!(f, "no merge in progress — nothing to resolve")
            }
            GitError::NotConflicted(path) => {
                write!(f, "file '{path}' is not in the unmerged list")
            }
            GitError::Git(msg) => write!(f, "git error: {msg}"),
        }
    }
}

impl std::error::Error for GitError {}

fn unknown_remote(name: &str) -> SyncError {
    SyncError::UnknownRemote {
        remote: name.to_string(),
    }
}

impl From<rdm_kernel::Error> for GitError {
    /// Bridges the kernel errors raised by internal git plumbing (e.g.
    /// `run_git`) into [`GitError::Git`], preserving the message of a kernel
    /// [`Error::Git`](rdm_kernel::Error::Git) without double-prefixing.
    fn from(err: rdm_kernel::Error) -> Self {
        match err {
            rdm_kernel::Error::Git(msg) => GitError::Git(msg),
            other => GitError::Git(other.to_string()),
        }
    }
}

impl From<GitError> for rdm_kernel::Error {
    /// Carries a porcelain failure across the kernel's plan-repo port
    /// ([`PlanRepo`](rdm_kernel::store::PlanRepo)): an unknown remote as
    /// [`Error::Sync`](rdm_kernel::Error::Sync), and everything else as
    /// [`Error::Git`](rdm_kernel::Error::Git), a [`GitError::Git`]'s message
    /// as it is and any other variant's text.
    fn from(err: GitError) -> Self {
        match err {
            GitError::Git(msg) => rdm_kernel::Error::Git(msg),
            GitError::RemoteNotFound(name) => unknown_remote(&name).into(),
            other => rdm_kernel::Error::Git(other.to_string()),
        }
    }
}

/// A convenience `Result` type for git-porcelain operations.
pub type Result<T> = std::result::Result<T, GitError>;
