//! The workspace this process attaches to an operation: the repositories
//! the invoking environment selects, each found the way the commands find
//! them, when the operation first reads it.
//!
//! - **source**: the project's source repository, as
//!   [`crate::source_repo::discover_source_repo`] selects it (the cwd's
//!   checkout when it is the project's source, else its local `source.repo`).
//!   Its worktrees facet is over that repository; when
//!   [`rdm_git::worktree::distinct_from_plan`] refuses it as not distinct
//!   from the plan repo, why is recorded beside it.
//! - **checkout**: the git checkout the cwd is in. Its changes facet reads
//!   the cwd; its worktrees facet is over the cwd's repository, unless that
//!   is the plan repo; the plan item it is a worktree for is read by
//!   [`checkout_item`].
//!
//! Where each was found (or why not) and where the plan repo is are
//! recorded as facts. A build without `git` attaches nothing.
//!
//! The roles, and the plan repo, may be one directory. Each asks where a
//! directory is through one [`Discoveries`], which lives as long as the call,
//! so git is asked once per directory and a later call asks again.

use std::path::Path;
#[cfg(feature = "git")]
use std::{cell::OnceCell, path::PathBuf};

use rdm_host::{FindWorkspace, RepoLocation, RepoPorts, RepoRole};

use crate::AppStore;
#[cfg(feature = "git")]
use crate::source_repo::Discoveries;

/// One call's workspace: what finding it takes, and what was found, owned so
/// the call's ports can borrow it.
#[cfg(feature = "git")]
pub(crate) struct WorkspaceOwner {
    plan_root: PathBuf,
    /// The project the call names, and its configured `source`.
    project: Option<(String, Option<rdm_core::model::Source>)>,
    discoveries: Discoveries,
    source: OnceCell<Role>,
    checkout: OnceCell<Role>,
    plan: OnceCell<RepoLocation>,
}

/// A build without `git` finds no repository.
#[cfg(not(feature = "git"))]
pub(crate) struct WorkspaceOwner;

/// What was found for one role; see [`RepoPorts`].
#[cfg(feature = "git")]
#[derive(Default)]
struct Role {
    repo: Option<rdm_git::GitSourceRepo>,
    worktrees: Option<rdm_git::worktree::GitWorktreeRepo>,
    location: Option<Result<RepoLocation, String>>,
    distinct_error: Option<String>,
    item: Option<Result<rdm_kernel::kind::DocRef, String>>,
}

/// Where `path` is, and whether it is inside a git checkout.
#[cfg(feature = "git")]
fn location(path: &Path) -> RepoLocation {
    RepoLocation {
        path: path.display().to_string(),
        git_checkout: rdm_git::discover_git_dir(path).is_ok(),
    }
}

#[cfg(feature = "git")]
impl WorkspaceOwner {
    /// The workspace of a call on `project` (the source role needs one) over
    /// the plan repo at `plan_root`.
    ///
    /// Only the project's `source` is read now, as it is when the call
    /// begins: the operation has the store to itself, and may change it.
    pub(crate) fn new(store: &AppStore, plan_root: &Path, project: Option<&str>) -> Self {
        let project = project.map(|project| {
            let source = rdm_core::io::load_project(store, project)
                .ok()
                .and_then(|doc| doc.frontmatter.source);
            (project.to_string(), source)
        });
        WorkspaceOwner {
            plan_root: plan_root.to_path_buf(),
            project,
            discoveries: Discoveries::default(),
            source: OnceCell::new(),
            checkout: OnceCell::new(),
            plan: OnceCell::new(),
        }
    }

    fn find_source(&self) -> Role {
        let mut role = Role::default();
        let Some((project, configured)) = &self.project else {
            return role;
        };
        match crate::source_repo::discover_source_repo(
            &self.discoveries,
            &self.plan_root,
            project,
            configured.as_ref(),
        ) {
            Ok(source) => {
                let root = source.root().to_path_buf();
                role.location = Some(Ok(location(&root)));
                // The worktrees facet is over the distinct project repo
                // when there is one, else over the selected root, with
                // why it is not distinct recorded beside it.
                let repo = self.distinct_repo(&root).unwrap_or_else(|e| {
                    role.distinct_error = Some(e.to_string());
                    root
                });
                role.worktrees = Some(rdm_git::worktree::GitWorktreeRepo::new(repo));
                role.repo = Some(source);
            }
            Err(e) => role.location = Some(Err(format!("{e:#}"))),
        }
        role
    }

    fn find_checkout(&self) -> Role {
        let mut role = Role::default();
        let Ok(cwd) = std::env::current_dir() else {
            return role;
        };
        let discovered = self.discoveries.of(&cwd);
        if discovered.is_ok() {
            role.location = Some(Ok(location(&cwd)));
            role.repo = Some(rdm_git::GitSourceRepo::new(&cwd));
        } else {
            role.location = Some(Ok(RepoLocation {
                path: cwd.display().to_string(),
                git_checkout: false,
            }));
        }
        match self.distinct_repo(&cwd) {
            Ok(repo) => {
                role.worktrees = Some(rdm_git::worktree::GitWorktreeRepo::new(repo));
            }
            Err(e) => role.distinct_error = Some(e.to_string()),
        }
        role.item = discovered
            .ok()
            .and_then(|repo| repo.toplevel)
            .and_then(|toplevel| checkout_item(&toplevel).transpose())
            .map(|item| item.map(|item| item.doc_ref()));
        role
    }

    /// The root of the repository `dir` is in, which must not be the plan
    /// repo.
    fn distinct_repo(&self, dir: &Path) -> rdm_git::worktree::Result<PathBuf> {
        rdm_git::worktree::distinct_from_plan(self.discoveries.of(dir)?.root, &self.plan_root)
    }
}

#[cfg(not(feature = "git"))]
impl WorkspaceOwner {
    /// A workspace with nothing attached.
    pub(crate) fn new(_store: &AppStore, _plan_root: &Path, _project: Option<&str>) -> Self {
        WorkspaceOwner
    }
}

#[cfg(feature = "git")]
impl FindWorkspace for WorkspaceOwner {
    fn role(&self, role: RepoRole) -> RepoPorts<'_> {
        let found = match role {
            RepoRole::Source => self.source.get_or_init(|| self.find_source()),
            RepoRole::Checkout => self.checkout.get_or_init(|| self.find_checkout()),
        };
        RepoPorts {
            changes: found
                .repo
                .as_ref()
                .map(|r| r as &dyn rdm_kernel::source::ChangeSource),
            worktrees: found
                .worktrees
                .as_ref()
                .map(|r| r as &dyn rdm_kernel::source::WorktreeRepo),
            location: found.location.as_ref(),
            distinct_error: found.distinct_error.as_deref(),
            item: found.item.as_ref(),
        }
    }

    fn plan(&self) -> Option<&RepoLocation> {
        Some(self.plan.get_or_init(|| location(&self.plan_root)))
    }
}

#[cfg(not(feature = "git"))]
impl FindWorkspace for WorkspaceOwner {
    fn role(&self, _role: RepoRole) -> RepoPorts<'_> {
        RepoPorts::default()
    }

    fn plan(&self) -> Option<&RepoLocation> {
        None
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

/// The plan item the checkout whose top level is `toplevel` is a worktree
/// for, as [`rdm_git::worktree::current_in`] reads it (the rdm marker, else
/// the branch name), converted to rdm-core's reference: `Ok(None)` when the
/// checkout is on none, `Err` with why when its item does not parse.
///
/// The one reading of "which item is this checkout for" both `rdm review
/// start` and the workspace an operation runs in use.
#[cfg(feature = "git")]
pub(crate) fn checkout_item(
    toplevel: &Path,
) -> std::result::Result<Option<rdm_core::item_ref::ItemRef>, String> {
    let Some(current) = rdm_git::worktree::current_in(toplevel).ok().flatten() else {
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
