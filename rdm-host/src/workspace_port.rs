//! [`HostChangeSource`] and [`HostWorktreeRepo`]: the kernel's
//! [`ChangeSource`] and [`WorktreeRepo`] over a [`Host`]'s workspace
//! methods, for running code written against those traits inside an
//! operation — the counterparts of [`crate::HostStore`].
//!
//! Every read goes through the host, so it answers with whatever the caller
//! attached for the role, and fails as the host fails when it attached
//! nothing: [`crate::Error::NoRepository`], carried as a kernel
//! [`rdm_kernel::Error::Git`] error naming the role and facet.

use std::path::{Path, PathBuf};

use rdm_kernel::source::{
    ChangeSource, LinkedWorktree, SourceEntry, SourceHistory, SourceListing, SourceRepo,
    WorktreeRepo,
};

use crate::host_api::Host;
use crate::workspace::RepoRole;

/// A host error as the kernel's error: a kernel error stays itself, any
/// other becomes a `Git` error carrying the host error's message.
fn kernel_error(err: crate::Error) -> rdm_kernel::Error {
    match err {
        crate::Error::Kernel(err) => err,
        other => rdm_kernel::Error::Git(other.to_string()),
    }
}

/// A [`SourceRepo`] and [`ChangeSource`] over role `role`'s `changes` facet.
pub struct HostChangeSource<'a> {
    host: &'a dyn Host,
    role: RepoRole,
}

impl<'a> HostChangeSource<'a> {
    /// Role `role`'s repository, read through `host`.
    pub fn new(host: &'a dyn Host, role: RepoRole) -> HostChangeSource<'a> {
        HostChangeSource { host, role }
    }
}

impl SourceRepo for HostChangeSource<'_> {
    fn rev_parse(&self, rev: &str) -> rdm_kernel::Result<Option<String>> {
        self.host
            .repo_rev_parse(self.role, rev)
            .map_err(kernel_error)
    }

    fn read_at(&self, rev: &str, path: &str) -> rdm_kernel::Result<SourceEntry> {
        self.host
            .repo_read(self.role, rev, path)
            .map_err(kernel_error)
    }

    fn list_at(&self, rev: &str, dir: &str) -> rdm_kernel::Result<SourceListing> {
        self.host
            .repo_list(self.role, rev, dir)
            .map_err(kernel_error)
    }

    fn read_object(&self, id: &str) -> rdm_kernel::Result<Option<Vec<u8>>> {
        self.host
            .repo_read_object(self.role, id)
            .map_err(kernel_error)
    }

    fn unified_diff(
        &self,
        base: &str,
        head: &str,
        path: &str,
    ) -> rdm_kernel::Result<Option<String>> {
        self.host
            .repo_diff(self.role, base, head, path)
            .map_err(kernel_error)
    }

    fn history_at(&self, rev: &str, days: u32) -> rdm_kernel::Result<SourceHistory> {
        self.host
            .repo_history(self.role, rev, days)
            .map_err(kernel_error)
    }

    /// The path the caller recorded for the role, when it found one.
    fn location(&self) -> Option<String> {
        self.host
            .repo_location(self.role)
            .and_then(Result::ok)
            .map(|location| location.path)
    }
}

impl ChangeSource for HostChangeSource<'_> {
    fn merge_base(&self, a: &str, b: &str) -> rdm_kernel::Result<Option<String>> {
        self.host
            .repo_merge_base(self.role, a, b)
            .map_err(kernel_error)
    }

    fn current_branch(&self) -> rdm_kernel::Result<Option<String>> {
        self.host
            .repo_current_branch(self.role)
            .map_err(kernel_error)
    }

    fn is_reachable(&self, commit: &str) -> rdm_kernel::Result<bool> {
        self.host
            .repo_reachable(self.role, commit)
            .map_err(kernel_error)
    }
}

/// A [`WorktreeRepo`] over role `role`'s `worktrees` facet.
pub struct HostWorktreeRepo<'a> {
    host: &'a dyn Host,
    role: RepoRole,
}

impl<'a> HostWorktreeRepo<'a> {
    /// Role `role`'s worktrees, read through `host`.
    pub fn new(host: &'a dyn Host, role: RepoRole) -> HostWorktreeRepo<'a> {
        HostWorktreeRepo { host, role }
    }
}

impl WorktreeRepo for HostWorktreeRepo<'_> {
    fn linked_worktrees(&self) -> rdm_kernel::Result<Vec<LinkedWorktree>> {
        self.host.worktree_list(self.role).map_err(kernel_error)
    }

    fn status_porcelain(&self, checkout: &Path) -> rdm_kernel::Result<String> {
        self.host
            .worktree_status(self.role, checkout)
            .map_err(kernel_error)
    }

    fn current_branch(&self, checkout: &Path) -> rdm_kernel::Result<Option<String>> {
        self.host
            .worktree_branch(self.role, checkout)
            .map_err(kernel_error)
    }

    fn head(&self, checkout: &Path) -> rdm_kernel::Result<String> {
        self.host
            .worktree_head(self.role, checkout)
            .map_err(kernel_error)
    }

    fn resolve_commit(&self, checkout: &Path, rev: &str) -> rdm_kernel::Result<String> {
        self.host
            .worktree_resolve_commit(self.role, checkout, rev)
            .map_err(kernel_error)
    }

    fn is_ancestor(
        &self,
        checkout: &Path,
        ancestor: &str,
        descendant: &str,
    ) -> rdm_kernel::Result<bool> {
        self.host
            .worktree_is_ancestor(self.role, checkout, ancestor, descendant)
            .map_err(kernel_error)
    }

    fn merge_base(&self, checkout: &Path, a: &str, b: &str) -> rdm_kernel::Result<String> {
        self.host
            .worktree_merge_base(self.role, checkout, a, b)
            .map_err(kernel_error)
    }

    fn changed_paths(
        &self,
        checkout: &Path,
        base: &str,
        head: &str,
    ) -> rdm_kernel::Result<Vec<String>> {
        self.host
            .worktree_changed_paths(self.role, checkout, base, head)
            .map_err(kernel_error)
    }

    fn diff(&self, checkout: &Path, base: &str, head: &str) -> rdm_kernel::Result<String> {
        self.host
            .worktree_diff(self.role, checkout, base, head)
            .map_err(kernel_error)
    }

    fn common_dir(&self, checkout: &Path) -> rdm_kernel::Result<PathBuf> {
        self.host
            .worktree_common_dir(self.role, checkout)
            .map_err(kernel_error)
    }

    fn canonical_path(&self, path: &Path) -> std::io::Result<PathBuf> {
        self.host
            .worktree_canonical_path(self.role, path)
            .map_err(|err| match err {
                crate::Error::Kernel(rdm_kernel::Error::Io(io)) => io,
                other => std::io::Error::other(other.to_string()),
            })
    }
}
