//! The workspace an adapter attaches to a call: the repositories an
//! operation may read beyond the plan repo's store, by role.
//!
//! Two roles, each with two optional facets:
//!
//! - [`RepoRole::Source`] — the project's source repository, as the adapter
//!   selects it for the project the call names;
//! - [`RepoRole::Checkout`] — the git checkout the adapter was invoked in.
//!
//! The `changes` facet is a [`ChangeSource`] (read a path at a revision,
//! diff, resolve, merge-base, current branch); the `worktrees` facet is a
//! [`WorktreeRepo`] (the repository's registered worktrees and what each
//! holds). Both are read-only. A facet the adapter could not attach is
//! absent, and reading it fails with
//! [`Error::NoRepository`](crate::Error::NoRepository): an adapter with no
//! checkout (a server) attaches none.
//!
//! Beside the facets the adapter records facts an operation reports from:
//! where each role's repository is, or why it could not be found; why the
//! role's repository was refused as a distinct project repository; which
//! plan item the checkout is a worktree for; and where the plan repo is.
//!
//! An adapter attaches a [`Workspace`] it has already found, or a
//! [`FindWorkspace`] that finds each role when an operation first reads it,
//! so a call that reads no repository costs nothing to find one.

use rdm_kernel::kind::DocRef;
use rdm_kernel::source::ChangeSource;
use rdm_kernel::source::WorktreeRepo;
use serde::{Deserialize, Serialize};

/// A repository role an operation reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RepoRole {
    /// The project's source repository.
    Source,
    /// The git checkout the adapter was invoked in.
    Checkout,
}

impl std::fmt::Display for RepoRole {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            RepoRole::Source => "source",
            RepoRole::Checkout => "checkout",
        })
    }
}

/// A facet of a role's repository.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RepoFacet {
    /// Revisions, paths and diffs ([`ChangeSource`]).
    Changes,
    /// Registered worktrees and what each holds ([`WorktreeRepo`]).
    Worktrees,
}

impl std::fmt::Display for RepoFacet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            RepoFacet::Changes => "changes",
            RepoFacet::Worktrees => "worktrees",
        })
    }
}

/// Where a repository is, as the adapter found it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoLocation {
    /// Its path, as the adapter names it.
    pub path: String,
    /// Whether the path is inside a git checkout.
    pub git_checkout: bool,
}

/// One role's repository: its facets and the facts recorded about it.
#[derive(Clone, Copy, Default)]
pub struct RepoPorts<'a> {
    /// The `changes` facet, when attached.
    pub changes: Option<&'a dyn ChangeSource>,
    /// The `worktrees` facet, when attached.
    pub worktrees: Option<&'a dyn WorktreeRepo>,
    /// Where the repository is, or why the adapter could not find one;
    /// `None` when the adapter recorded nothing.
    pub location: Option<&'a Result<RepoLocation, String>>,
    /// Why the repository was refused as a project repository distinct
    /// from the plan repo, when it was.
    pub distinct_error: Option<&'a str>,
    /// The plan item the checkout is a worktree for, as the adapter read
    /// it (the worktree's rdm marker, else its branch name), or why it
    /// could not read it; `None` when it is on none, or the adapter
    /// recorded nothing.
    pub item: Option<&'a Result<DocRef, String>>,
}

impl std::fmt::Debug for RepoPorts<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RepoPorts")
            .field("changes", &self.changes.is_some())
            .field("worktrees", &self.worktrees.is_some())
            .field("location", &self.location)
            .field("distinct_error", &self.distinct_error)
            .field("item", &self.item)
            .finish()
    }
}

/// Every role's repository, and where the plan repo is. [`Default`] is
/// nothing attached.
#[derive(Debug, Clone, Copy, Default)]
pub struct Workspace<'a> {
    /// The project's source repository.
    pub source: RepoPorts<'a>,
    /// The checkout the adapter was invoked in.
    pub checkout: RepoPorts<'a>,
    /// Where the plan repo is, when the adapter knows.
    pub plan: Option<&'a RepoLocation>,
}

impl<'a> Workspace<'a> {
    /// Role `role`'s repository.
    #[must_use]
    pub fn role(&self, role: RepoRole) -> &RepoPorts<'a> {
        match role {
            RepoRole::Source => &self.source,
            RepoRole::Checkout => &self.checkout,
        }
    }
}

/// Finds a call's workspace when an operation reads it.
///
/// Each answer must stay the same for as long as the finder lives: a call
/// reads a role's facets and facts one at a time, and may read them again.
pub trait FindWorkspace {
    /// Role `role`'s repository, found now if it was not already.
    fn role(&self, role: RepoRole) -> RepoPorts<'_>;

    /// Where the plan repo is, when the adapter knows.
    fn plan(&self) -> Option<&RepoLocation>;
}

/// The workspace attached to a call. [`Default`] is nothing attached.
#[derive(Clone, Copy)]
pub enum CallWorkspace<'a> {
    /// Found before the call.
    Found(Workspace<'a>),
    /// Found by the adapter when an operation first reads it.
    OnDemand(&'a dyn FindWorkspace),
}

impl<'a> CallWorkspace<'a> {
    /// Role `role`'s repository.
    #[must_use]
    pub fn role(&self, role: RepoRole) -> RepoPorts<'a> {
        match self {
            CallWorkspace::Found(workspace) => *workspace.role(role),
            CallWorkspace::OnDemand(finder) => finder.role(role),
        }
    }

    /// Where the plan repo is, when the adapter knows.
    #[must_use]
    pub fn plan(&self) -> Option<&'a RepoLocation> {
        match self {
            CallWorkspace::Found(workspace) => workspace.plan,
            CallWorkspace::OnDemand(finder) => finder.plan(),
        }
    }
}

impl Default for CallWorkspace<'_> {
    fn default() -> Self {
        CallWorkspace::Found(Workspace::default())
    }
}

impl std::fmt::Debug for CallWorkspace<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CallWorkspace::Found(workspace) => f.debug_tuple("Found").field(workspace).finish(),
            CallWorkspace::OnDemand(_) => f.debug_tuple("OnDemand").finish_non_exhaustive(),
        }
    }
}
