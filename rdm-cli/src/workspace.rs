//! The workspace this process attaches to an operation: the repositories
//! the invoking environment selects, discovered once, the way the commands
//! discover them.
//!
//! - **source**: the project's source repository, as
//!   [`crate::source_repo::discover_source_repo`] selects it (the cwd's
//!   checkout when it is the project's source, else its local `source.repo`).
//!   Its worktrees facet is over that repository when
//!   [`rdm_git::worktree::discover_distinct_project_repo`] accepts it as
//!   distinct from the plan repo; when it refuses, why is recorded.
//! - **checkout**: the git checkout the cwd is in. Its changes facet reads
//!   the cwd; its worktrees facet is over
//!   `discover_distinct_project_repo(cwd, plan root)`.
//!
//! Where each was found (or why not) and where the plan repo is are
//! recorded as facts. A build without `git` attaches nothing.

use std::path::Path;

use rdm_host::{RepoLocation, RepoPorts, Workspace};

use crate::AppStore;

/// The repositories discovered for one call, owned so a [`Workspace`] can
/// borrow them.
#[derive(Default)]
pub(crate) struct WorkspaceOwner {
    #[cfg(feature = "git")]
    source: Option<rdm_git::GitSourceRepo>,
    #[cfg(feature = "git")]
    source_worktrees: Option<rdm_git::worktree::GitWorktreeRepo>,
    source_location: Option<Result<RepoLocation, String>>,
    source_distinct_error: Option<String>,
    #[cfg(feature = "git")]
    checkout: Option<rdm_git::GitSourceRepo>,
    #[cfg(feature = "git")]
    checkout_worktrees: Option<rdm_git::worktree::GitWorktreeRepo>,
    checkout_location: Option<Result<RepoLocation, String>>,
    checkout_distinct_error: Option<String>,
    plan: Option<RepoLocation>,
}

/// Where `path` is, and whether it is inside a git checkout.
#[cfg(feature = "git")]
fn location(path: &Path) -> RepoLocation {
    RepoLocation {
        path: path.display().to_string(),
        git_checkout: rdm_git::discover_git_dir(path).is_ok(),
    }
}

impl WorkspaceOwner {
    /// Discovers the workspace for a call on `project` (the source role
    /// needs one) over the plan repo at `plan_root`.
    #[cfg(feature = "git")]
    pub(crate) fn discover(store: &AppStore, plan_root: &Path, project: Option<&str>) -> Self {
        let mut owner = WorkspaceOwner {
            plan: Some(location(plan_root)),
            ..WorkspaceOwner::default()
        };
        if let Some(project) = project {
            match crate::source_repo::discover_source_repo(store, project) {
                Ok(source) => {
                    let root = source.root().to_path_buf();
                    owner.source_location = Some(Ok(location(&root)));
                    match rdm_git::worktree::discover_distinct_project_repo(&root, plan_root) {
                        Ok(repo) => {
                            owner.source_worktrees =
                                Some(rdm_git::worktree::GitWorktreeRepo::new(repo));
                        }
                        Err(e) => owner.source_distinct_error = Some(e.to_string()),
                    }
                    owner.source = Some(source);
                }
                Err(e) => owner.source_location = Some(Err(format!("{e:#}"))),
            }
        }
        if let Ok(cwd) = std::env::current_dir() {
            if rdm_git::worktree::discover_project_repo(&cwd).is_ok() {
                owner.checkout_location = Some(Ok(location(&cwd)));
                owner.checkout = Some(rdm_git::GitSourceRepo::new(&cwd));
            } else {
                owner.checkout_location = Some(Ok(RepoLocation {
                    path: cwd.display().to_string(),
                    git_checkout: false,
                }));
            }
            match rdm_git::worktree::discover_distinct_project_repo(&cwd, plan_root) {
                Ok(repo) => {
                    owner.checkout_worktrees = Some(rdm_git::worktree::GitWorktreeRepo::new(repo));
                }
                Err(e) => owner.checkout_distinct_error = Some(e.to_string()),
            }
        }
        owner
    }

    /// A build without `git` discovers no repository.
    #[cfg(not(feature = "git"))]
    pub(crate) fn discover(_store: &AppStore, _plan_root: &Path, _project: Option<&str>) -> Self {
        WorkspaceOwner::default()
    }

    /// The workspace over what was discovered.
    #[allow(clippy::needless_update)]
    pub(crate) fn ports(&self) -> Workspace<'_> {
        Workspace {
            source: RepoPorts {
                #[cfg(feature = "git")]
                changes: self
                    .source
                    .as_ref()
                    .map(|r| r as &dyn rdm_core::source::ChangeSource),
                #[cfg(feature = "git")]
                worktrees: self
                    .source_worktrees
                    .as_ref()
                    .map(|r| r as &dyn rdm_core::source::WorktreeRepo),
                location: self.source_location.as_ref(),
                distinct_error: self.source_distinct_error.as_deref(),
                ..RepoPorts::default()
            },
            checkout: RepoPorts {
                #[cfg(feature = "git")]
                changes: self
                    .checkout
                    .as_ref()
                    .map(|r| r as &dyn rdm_core::source::ChangeSource),
                #[cfg(feature = "git")]
                worktrees: self
                    .checkout_worktrees
                    .as_ref()
                    .map(|r| r as &dyn rdm_core::source::WorktreeRepo),
                location: self.checkout_location.as_ref(),
                distinct_error: self.checkout_distinct_error.as_deref(),
                ..RepoPorts::default()
            },
            plan: self.plan.as_ref(),
        }
    }
}
