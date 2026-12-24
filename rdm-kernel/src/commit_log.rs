//! The commit log of a plan repo as data: [`CommitLog`], the port an index
//! of every document's last commit is built on.
//!
//! [`VersionedStore::revisions_of`](crate::store::VersionedStore::revisions_of)
//! answers for one path at the cost of a walk of the history. This port gives
//! the history itself, once: each commit with the paths it changed against
//! each of its parents, so a reader can answer for every path from one walk
//! and read only what is new after the next commit.
//!
//! Commit ids and content ids are opaque: nothing here knows what they are
//! made of.

use crate::error::Result;
use crate::store::Revision;

/// One path that differs between a commit and one of its parents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoggedChange {
    /// The path, relative to the root of the plan repo.
    pub path: String,
    /// The id of the content the commit has there; `None` when it has none,
    /// the path having been deleted.
    pub content: Option<String>,
}

/// One commit of a [`CommitLog`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoggedCommit {
    /// Its id, commit time and summary, as
    /// [`revisions_of`](crate::store::VersionedStore::revisions_of) gives them.
    pub revision: Revision,
    /// The ids of its parents, in order.
    pub parents: Vec<String>,
    /// What differs from each parent, in parent order. A commit without
    /// parents has one entry: everything in it.
    pub changes: Vec<Vec<LoggedChange>>,
}

/// Read access to a plan repo's commits, and to what each one changed.
pub trait CommitLog: Send + Sync {
    /// The id of the commit HEAD names now, or `None` when there is no commit
    /// yet.
    ///
    /// # Errors
    ///
    /// [`Error::Git`](crate::Error::Git), or the backend's own, when it
    /// cannot be read.
    fn head(&self) -> Result<Option<String>>;

    /// Whether commit `ancestor` is reachable from commit `descendant`, or is
    /// it. `Ok(false)` when the repository no longer has `ancestor`: a commit
    /// it dropped is one nothing descends from.
    ///
    /// # Errors
    ///
    /// [`Error::Git`](crate::Error::Git), or the backend's own, when that
    /// cannot be told, as when there is no commit `descendant`.
    fn is_ancestor(&self, ancestor: &str, descendant: &str) -> Result<bool>;

    /// The commits reachable from `head` and not from `since`, each after its
    /// parents; every commit reachable from `head` without `since`.
    ///
    /// # Errors
    ///
    /// [`Error::Git`](crate::Error::Git), or the backend's own, when either
    /// names no commit or the history cannot be read.
    fn commits(&self, head: &str, since: Option<&str>) -> Result<Vec<LoggedCommit>>;

    /// The id [`LoggedChange::content`] has for a file whose content is
    /// `text`.
    ///
    /// # Errors
    ///
    /// The backend's own, when it cannot be computed.
    fn content_id(&self, text: &str) -> Result<String>;
}
