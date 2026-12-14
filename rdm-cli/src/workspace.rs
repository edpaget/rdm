//! The workspace this process attaches to an operation: the repositories
//! the invoking environment selects, discovered once, the way the commands
//! discover them.
//!
//! - **source**: the project's source repository, as
//!   [`crate::source_repo::discover_source_repo`] selects it (the cwd's
//!   checkout when it is the project's source, else its local `source.repo`).
//!   Its worktrees facet is over that repository; when
//!   [`rdm_git::worktree::discover_distinct_project_repo`] refuses it as
//!   not distinct from the plan repo, why is recorded beside it.
//! - **checkout**: the git checkout the cwd is in. Its changes facet reads
//!   the cwd; its worktrees facet is over
//!   `discover_distinct_project_repo(cwd, plan root)`; the plan item it is
//!   a worktree for is read by [`checkout_item`].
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
    checkout_item: Option<Result<rdm_core::kind::DocRef, String>>,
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
                    // The worktrees facet is over the distinct project repo
                    // when there is one, else over the selected root, with
                    // why it is not distinct recorded beside it.
                    let repo =
                        match rdm_git::worktree::discover_distinct_project_repo(&root, plan_root) {
                            Ok(repo) => repo,
                            Err(e) => {
                                owner.source_distinct_error = Some(e.to_string());
                                root.clone()
                            }
                        };
                    owner.source_worktrees = Some(rdm_git::worktree::GitWorktreeRepo::new(repo));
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
            owner.checkout_item = checkout_item(&cwd)
                .map(|item| item.map(|item| item.doc_ref()))
                .transpose();
        }
        owner
    }

    /// A build without `git` discovers no repository.
    #[cfg(not(feature = "git"))]
    pub(crate) fn discover(_store: &AppStore, _plan_root: &Path, _project: Option<&str>) -> Self {
        WorkspaceOwner::default()
    }

    /// The environment a status write reads: the invoking checkout, with
    /// git's ancestry check run where the commands run it.
    pub(crate) fn status_env(&self) -> rdm_core::ops::status_write::StatusWriteEnv<'_> {
        rdm_core::ops::status_write::StatusWriteEnv {
            #[cfg(feature = "git")]
            checkout: self
                .checkout
                .as_ref()
                .map(|r| r as &dyn rdm_core::source::ChangeSource),
            #[cfg(not(feature = "git"))]
            checkout: None,
            is_ancestor: Box::new(move |ancestor: &str, descendant: &str| {
                #[cfg(feature = "git")]
                {
                    let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
                    rdm_git::is_ancestor_at(&cwd, ancestor, descendant).map_err(|e| e.to_string())
                }
                #[cfg(not(feature = "git"))]
                {
                    let _ = (ancestor, descendant);
                    Err("no git checkout to read".to_string())
                }
            }),
        }
    }

    /// The repositories a status write's worktree side reads: the two
    /// repositories' worktrees, each refused when it is the plan repo, with
    /// git's commit check run where the commands run it.
    #[cfg(feature = "ext-worktrees")]
    pub(crate) fn worktree_ports(&self) -> rdm_ext_worktrees::status::WorktreePorts<'_> {
        use rdm_core::source::WorktreeRepo;

        let unavailable = || "no git checkout to read".to_string();
        let checkout_worktrees: Result<&dyn WorktreeRepo, String> = match &self.checkout_worktrees {
            Some(repo) => Ok(repo),
            None => Err(self
                .checkout_distinct_error
                .clone()
                .unwrap_or_else(unavailable)),
        };
        let source_worktrees: Result<&dyn WorktreeRepo, String> = match (
            &self.source_location,
            &self.source_distinct_error,
            &self.source_worktrees,
        ) {
            (Some(Err(reason)), _, _) => Err(reason.clone()),
            (_, Some(distinct), _) => Err(distinct.clone()),
            (_, None, Some(repo)) => Ok(repo),
            _ => Err(unavailable()),
        };
        rdm_ext_worktrees::status::WorktreePorts {
            checkout_worktrees,
            source_worktrees,
            commit_exists: Box::new(move |path: &Path, sha: &str| {
                rdm_git::commit_exists_at(path, sha).map_err(|e| e.to_string())
            }),
        }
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
                item: self.checkout_item.as_ref(),
                ..RepoPorts::default()
            },
            plan: self.plan.as_ref(),
        }
    }
}

/// Converts a worktree item reference (`rdm-git`'s `<roadmap>`,
/// `<roadmap>/<phase>`, `task/<slug>` grammar) to rdm-core's kind-prefixed
/// one.
///
/// The workspace attaches the checkout's item in every build with `git`,
/// with or without the worktrees extension, so this one type conversion is
/// kept here too (`rdm_ext_worktrees::items::to_core` is the same).
#[cfg(feature = "git")]
fn to_core(item: &rdm_git::worktree::ItemRef) -> rdm_core::item_ref::ItemRef {
    use rdm_core::item_ref::ItemRef as Core;
    use rdm_git::worktree::ItemRef as Git;
    match item {
        Git::Phase { roadmap, stem } => Core::Phase {
            roadmap: roadmap.clone(),
            stem: stem.clone(),
        },
        Git::Task { slug } => Core::Task { slug: slug.clone() },
        Git::Roadmap { roadmap } => Core::Roadmap {
            roadmap: roadmap.clone(),
        },
    }
}

/// The plan item the checkout containing `cwd` is a worktree for, as
/// [`rdm_git::worktree::current`] reads it (the rdm marker, else the
/// branch name), converted to rdm-core's reference: `Ok(None)` when the
/// checkout is on none (or `cwd` is in no checkout), `Err` with why when
/// its item does not parse.
///
/// The one reading of "which item is this checkout for" both `rdm review
/// start` and the workspace an operation runs in use.
#[cfg(feature = "git")]
pub(crate) fn checkout_item(
    cwd: &Path,
) -> std::result::Result<Option<rdm_core::item_ref::ItemRef>, String> {
    let Some(current) = rdm_git::worktree::current(cwd).ok().flatten() else {
        return Ok(None);
    };
    rdm_git::worktree::ItemRef::parse(&current.item)
        .map(|item| Some(to_core(&item)))
        .map_err(|e| e.to_string())
}

#[cfg(all(test, feature = "git"))]
mod tests {
    use super::*;

    #[test]
    fn to_core_maps_each_variant_with_fields_preserved() {
        use rdm_core::item_ref::ItemRef as Core;
        use rdm_git::worktree::ItemRef as Git;
        assert_eq!(
            to_core(&Git::Phase {
                roadmap: "auth".to_string(),
                stem: "phase-1-design".to_string(),
            }),
            Core::Phase {
                roadmap: "auth".to_string(),
                stem: "phase-1-design".to_string(),
            }
        );
        assert_eq!(
            to_core(&Git::Task {
                slug: "fix-bug".to_string(),
            }),
            Core::Task {
                slug: "fix-bug".to_string(),
            }
        );
        assert_eq!(
            to_core(&Git::Roadmap {
                roadmap: "auth".to_string(),
            }),
            Core::Roadmap {
                roadmap: "auth".to_string(),
            }
        );
    }
}
