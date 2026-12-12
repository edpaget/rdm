//! The [`Host`] trait: everything an extension can reach.

use rdm_kernel::edge::{Edge, EdgeFilter};
use rdm_kernel::kind::{DocRef, KindRegistry};
use rdm_kernel::query::{DocQuery, ListedDoc};
use rdm_kernel::source::SourceEntry;
use rdm_kernel::store::{DirEntry, RelPath, Revision};
use rdm_kernel::tags::TagUse;
use rdm_kernel::{Doc, Link};
use serde_json::Value;

use crate::context::CallContext;
use crate::error::Result;

/// Which edges [`Host::edges`] returns: the kernel's [`EdgeFilter`], and
/// optionally only those from one document or to one document.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EdgeQuery {
    /// Source kind, target kind, relation and field filters.
    pub filter: EdgeFilter,
    /// Only edges whose source is this document.
    pub from: Option<DocRef>,
    /// Only edges whose target is this document.
    pub to: Option<DocRef>,
}

impl EdgeQuery {
    /// Whether the query accepts `edge`.
    #[must_use]
    pub fn matches(&self, edge: &Edge) -> bool {
        self.filter.matches(edge)
            && self.from.as_ref().is_none_or(|from| edge.source == *from)
            && self
                .to
                .as_ref()
                .is_none_or(|to| matches!(&edge.target, Link::Doc(target) if target == to))
    }
}

/// What an extension sees of the host while one of its operations runs.
///
/// Every write it makes — through the document methods or the store port —
/// is staged in the one changeset of the top-level call, together with the
/// writes of every operation it calls, and lands or is discarded with it.
/// A document is located across its kind's layouts in declaration order,
/// so a document in a secondary layout (an archive) is found where it is.
///
/// The store-port methods are the path-level face of the same store, for
/// code written against `Store` (see
/// [`HostStore`](crate::store_port::HostStore)); they return the kernel's
/// own errors.
pub trait Host {
    /// The registered kinds.
    fn kinds(&self) -> &KindRegistry;

    /// The top-level call's context: the actor, and the entries its caller
    /// set. The same for every operation and subscriber of the call.
    fn context(&self) -> &CallContext;

    /// The documents `query` selects, as
    /// [`rdm_kernel::query::list`] reads them.
    ///
    /// # Errors
    ///
    /// As [`rdm_kernel::query::list`], as [`crate::Error::Kernel`].
    fn list(&self, query: &DocQuery) -> Result<Vec<ListedDoc>>;

    /// Document `doc` of project `project`, as it is now or, with `at`, as
    /// it was at revision `at`; `None` when it does not exist (at `at`).
    ///
    /// # Errors
    ///
    /// [`crate::Error::InvalidDocRef`] for a reference no kind fits, or a
    /// [`crate::Error::Kernel`] read, revision or parse error.
    fn get(&self, project: &str, doc: &DocRef, at: Option<&str>) -> Result<Option<Doc>>;

    /// Writes `content` as document `doc`, where it is now, or in its
    /// kind's primary layout when it does not exist.
    ///
    /// # Errors
    ///
    /// [`crate::Error::InvalidDocRef`], [`crate::Error::WriteRefused`]
    /// when a `pre-write` subscriber refused it or the call already holds a
    /// refusal, [`crate::Error::WriteInEvent`] while an event is delivered,
    /// or a [`crate::Error::Kernel`] render or store error.
    fn put(&mut self, project: &str, doc: &DocRef, content: &Doc) -> Result<()>;

    /// Deletes document `doc` where it is.
    ///
    /// # Errors
    ///
    /// [`crate::Error::InvalidDocRef`], [`crate::Error::DocumentNotFound`],
    /// [`crate::Error::WriteRefused`], [`crate::Error::WriteInEvent`], or a
    /// [`crate::Error::Kernel`] store error.
    fn delete(&mut self, project: &str, doc: &DocRef) -> Result<()>;

    /// Moves document `doc` from where it is to its kind's layout
    /// `to_layout`: read where it is, written at the target, and deleted at
    /// the old path, all in the one changeset. A document already there is
    /// left as it is.
    ///
    /// # Errors
    ///
    /// [`crate::Error::InvalidDocRef`], [`crate::Error::UnknownLayout`],
    /// [`crate::Error::DocumentNotFound`], [`crate::Error::WriteRefused`],
    /// [`crate::Error::WriteInEvent`], or a [`crate::Error::Kernel`] store
    /// error.
    fn relocate(&mut self, project: &str, doc: &DocRef, to_layout: &str) -> Result<()>;

    /// The edges of project `project` that `query` accepts, in edge-table
    /// order.
    ///
    /// # Errors
    ///
    /// As [`rdm_kernel::edge::EdgeTable::build`], as
    /// [`crate::Error::Kernel`].
    fn edges(&self, project: &str, query: &EdgeQuery) -> Result<Vec<Edge>>;

    /// The tags in use on project `project`'s documents of `kinds` (every
    /// kind when empty), as [`rdm_kernel::tags::tag_counts`] counts them.
    ///
    /// # Errors
    ///
    /// As [`rdm_kernel::tags::tag_counts`], as [`crate::Error::Kernel`].
    fn tag_counts(&self, project: &str, kinds: &[String]) -> Result<Vec<TagUse>>;

    /// Resolves `rev` in the source repository; `None` when it does not
    /// resolve.
    ///
    /// # Errors
    ///
    /// [`crate::Error::NoSourceRepo`] when the caller attached none, or a
    /// [`crate::Error::Kernel`] repository error.
    fn source_rev_parse(&self, rev: &str) -> Result<Option<String>>;

    /// What `path` holds at `rev` in the source repository.
    ///
    /// # Errors
    ///
    /// As [`source_rev_parse`](Self::source_rev_parse).
    fn source_read(&self, rev: &str, path: &str) -> Result<SourceEntry>;

    /// A zero-context unified diff of `path` between `base` and `head` in
    /// the source repository; `None` when the change does not touch it.
    ///
    /// # Errors
    ///
    /// As [`source_rev_parse`](Self::source_rev_parse).
    fn source_diff(&self, base: &str, head: &str, path: &str) -> Result<Option<String>>;

    /// Reads `path` from the store, staged content first.
    ///
    /// # Errors
    ///
    /// As [`rdm_kernel::Store::read`].
    fn read_path(&self, path: &RelPath) -> rdm_kernel::Result<String>;

    /// Whether `path` exists in the store, staged or committed.
    fn path_exists(&self, path: &RelPath) -> bool;

    /// The entries of directory `path` in the store.
    ///
    /// # Errors
    ///
    /// As [`rdm_kernel::Store::list`].
    fn list_dir(&self, path: &RelPath) -> rdm_kernel::Result<Vec<DirEntry>>;

    /// Stages a write of `content` to `path`.
    ///
    /// # Errors
    ///
    /// `rdm_kernel::Error::WriteRefused` when a `pre-write` subscriber
    /// refused it, the call already holds a refusal, or an event is being
    /// delivered; otherwise as [`rdm_kernel::Store::write`].
    fn write_path(&mut self, path: &RelPath, content: String) -> rdm_kernel::Result<()>;

    /// Stages the deletion of `path`.
    ///
    /// # Errors
    ///
    /// As [`write_path`](Self::write_path), or as
    /// [`rdm_kernel::Store::delete`].
    fn delete_path(&mut self, path: &RelPath) -> rdm_kernel::Result<()>;

    /// The store's current committed revision.
    ///
    /// # Errors
    ///
    /// As [`rdm_kernel::VersionedStore::head_sha`].
    fn head(&self) -> rdm_kernel::Result<String>;

    /// `path` as it was at revision `rev`.
    ///
    /// # Errors
    ///
    /// As [`rdm_kernel::VersionedStore::fetch_body_at`].
    fn read_path_at(&self, path: &RelPath, rev: &str) -> rdm_kernel::Result<String>;

    /// The committed revisions that changed `path`, oldest first.
    ///
    /// # Errors
    ///
    /// As [`rdm_kernel::VersionedStore::revisions_of`].
    fn path_revisions(&self, path: &RelPath) -> rdm_kernel::Result<Vec<Revision>>;

    /// Calls operation `op` with `input`, through the host: the input is
    /// validated, a call into an extension already on the call stack is
    /// refused, and the call's writes join this changeset.
    ///
    /// # Errors
    ///
    /// [`crate::Error::UnknownOperation`], [`crate::Error::InvalidInput`],
    /// [`crate::Error::Reentrant`], [`crate::Error::ExtensionUnavailable`],
    /// or, while an event is delivered, [`crate::Error::WriteInEvent`] for a
    /// mutating operation, before anything runs; otherwise what
    /// the operation fails with. A nested call that fails after staging a
    /// write also fails the top-level call, whatever the caller does with
    /// the error.
    fn call(&mut self, op: &str, input: Value) -> Result<Value>;
}
