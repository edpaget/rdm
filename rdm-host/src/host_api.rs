//! The [`Host`] trait: everything an extension can reach.

use rdm_kernel::edge::{Edge, EdgeFilter};
use rdm_kernel::kind::{DocRef, KindRegistry};
use rdm_kernel::query::{DocQuery, ListedDoc};
use std::path::{Path, PathBuf};
use std::time::Instant;

use rdm_kernel::Doc;
use rdm_kernel::source::{LinkedWorktree, SourceEntry, SourceHistory, SourceListing};
use rdm_kernel::store::{DirEntry, RelPath, Revision};
use rdm_kernel::tags::TagUse;
use serde_json::Value;

use crate::context::CallContext;
use crate::contributed::Contributed;
use crate::error::Result;
use crate::extension::Warning;
use crate::history_index::LastChanges;
use crate::ui::{Fragment, SlotQuery};
use crate::workspace::{RepoFacet, RepoLocation, RepoRole};

/// Which edges [`Host::edges`] returns: the kernel's [`EdgeFilter`], and
/// optionally only those from one document or to one document.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EdgeQuery {
    /// Source kind, target kind, relation and field filters.
    pub filter: EdgeFilter,
    /// Only edges whose source is this document.
    pub from: Option<DocRef>,
    /// Only edges whose target is this document, or one part of it.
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
                .is_none_or(|to| edge.target.doc() == Some(to))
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

    /// The instant the request in progress — the operation call or the
    /// event being handled — must be answered by, when the host set one.
    ///
    /// Each request has its own deadline, and an extension is judged on its
    /// own time: a nested call it makes gets a fresh deadline, and its own
    /// moves back by the time the nested call took — even when that is
    /// longer than it had left — so the value this returns moves later
    /// after each nested call, and an extension that misses its own
    /// deadline is the one blamed. An executable extension's deadline also
    /// moves back by the time the host spends answering each of its other
    /// `host/*` requests. An executable extension that misses it is
    /// stopped; a built-in runs on
    /// the caller's thread and is not, so for it the deadline is advisory
    /// (see [`ExtensionHostBuilder::call_deadline`]). An extension doing
    /// long work can read it to give up in time. `None` by default.
    ///
    /// The deadline of an operation that fills a slot of a page does not
    /// move back at all ([`deadline_is_fixed`](Self::deadline_is_fixed)).
    ///
    /// [`ExtensionHostBuilder::call_deadline`]: crate::registry::ExtensionHostBuilder::call_deadline
    fn deadline(&self) -> Option<Instant> {
        None
    }

    /// Whether [`deadline`](Self::deadline) is the last instant the request
    /// may be answered at, whatever it waits for: its nested calls, the
    /// host's answers to it, and its turn with a process other requests use
    /// too. So it is while an extension fills a slot of a page
    /// ([`fragments`](Self::fragments)) — the page waits for it — and in the
    /// operations it calls then. `false` by default, and always in an
    /// executable extension's own process, which is told only how long it
    /// has.
    fn deadline_is_fixed(&self) -> bool {
        false
    }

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
    /// refusal, [`crate::Error::InvalidField`] when it changes a field an
    /// extension contributes to the kind to a value the field may not hold,
    /// [`crate::Error::WriteInEvent`] while an event is delivered,
    /// [`crate::Error::WriteInFragment`] while a slot is filled,
    /// [`crate::Error::CallNotServed`] in a call that may not write
    /// ([`Ports::without_writes`](crate::Ports::without_writes)), which then
    /// fails whatever the caller does with the error, or a
    /// [`crate::Error::Kernel`] render or store error.
    fn put(&mut self, project: &str, doc: &DocRef, content: &Doc) -> Result<()>;

    /// Deletes document `doc` where it is.
    ///
    /// # Errors
    ///
    /// [`crate::Error::InvalidDocRef`], [`crate::Error::DocumentNotFound`],
    /// [`crate::Error::WriteRefused`], [`crate::Error::WriteInEvent`],
    /// [`crate::Error::WriteInFragment`], [`crate::Error::CallNotServed`] as
    /// [`put`](Self::put), or a [`crate::Error::Kernel`] store error.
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
    /// [`crate::Error::WriteInEvent`], [`crate::Error::WriteInFragment`],
    /// [`crate::Error::CallNotServed`] as [`put`](Self::put), or a
    /// [`crate::Error::Kernel`] store error.
    fn relocate(&mut self, project: &str, doc: &DocRef, to_layout: &str) -> Result<()>;

    /// The edges of project `project` that `query` accepts, in edge-table
    /// order.
    ///
    /// # Errors
    ///
    /// As [`rdm_kernel::edge::EdgeTable::build`], as
    /// [`crate::Error::Kernel`].
    fn edges(&self, project: &str, query: &EdgeQuery) -> Result<Vec<Edge>>;

    /// The last commit that changed each of `docs`, documents of project
    /// `project`, and whether each has changes that are not committed: one
    /// answer for each, in order. Ask for all the documents of a list at
    /// once.
    ///
    /// A document that was moved between its kind's layouts (archived) has one
    /// history over all of them, so its last commit is the newest entry of
    /// that; renames are not followed. A document that was deleted has the
    /// commit that deleted it. One nobody committed, or that never was, has
    /// none.
    ///
    /// It is uncommitted when what is stored of it now differs from the commit
    /// HEAD names, whichever session wrote it, this call included.
    ///
    /// Only a host that keeps an index of the plan repo's history knows, and
    /// it answers [`LastChanges::Reading`] while it first reads that history.
    /// Neither that nor [`LastChanges::NotIndexed`] is a failure: a caller goes
    /// on without the dates.
    ///
    /// # Errors
    ///
    /// [`crate::Error::InvalidDocRef`] when one of `docs` names no document
    /// path, whether or not there is an index; [`crate::Error::Kernel`] when
    /// the history or a stored file cannot be read.
    fn last_changes(&self, project: &str, docs: &[DocRef]) -> Result<LastChanges>;

    /// The tags in use on project `project`'s documents of `kinds` (every
    /// kind when empty), as [`rdm_kernel::tags::tag_counts`] counts them.
    ///
    /// # Errors
    ///
    /// As [`rdm_kernel::tags::tag_counts`], as [`crate::Error::Kernel`].
    fn tag_counts(&self, project: &str, kinds: &[String]) -> Result<Vec<TagUse>>;

    /// The fields extensions contribute to kind `kind` that `content`, a
    /// document of it, has: each value typed by the field's schema, with
    /// everything wrong with it, in the order the extensions were given.
    /// Empty when nothing is contributed to the kind
    /// ([`Kind::contributed`](rdm_kernel::kind::Kind::contributed)) or it is
    /// not registered.
    ///
    /// `content` is what the caller already read, so the fields of a
    /// document as it was at a revision are read the same way.
    ///
    /// # Errors
    ///
    /// None in the host process. Over the protocol, [`crate::Error::Kernel`]
    /// when `content` does not render, or a transport failure.
    fn contributed(&self, kind: &str, content: &Doc) -> Result<Vec<Contributed>>;

    /// What the extensions put in slot `query.slot` of the page the running
    /// operation answers with: one [`Fragment`] for each that has something
    /// to show or failed to, in the order the extensions were given.
    ///
    /// Each extension whose manifest fills the slot
    /// ([`Manifest::slots`](crate::manifest::Manifest::slots)) has its
    /// operation called with a [`SlotRequest`](crate::ui::SlotRequest). Only
    /// a host that mounts pages
    /// ([`ExtensionHostBuilder::http`](crate::registry::ExtensionHostBuilder::http))
    /// asks any; elsewhere, and when no extension fills the slot, the answer
    /// is empty and nothing is called or started.
    ///
    /// - **A failure is no error.** An extension that fails, crashes or runs
    ///   out of time is a fragment that says so
    ///   ([`FragmentContent::Failed`](crate::ui::FragmentContent::Failed)),
    ///   and the others are still asked.
    /// - **It only reads.** A write, or a call to a mutating operation, is
    ///   refused with [`crate::Error::WriteInFragment`] before anything is
    ///   staged, so it does not fail the running operation.
    /// - **One already being called is skipped**: the caller, or an extension
    ///   waiting for it. Asked while a slot is being filled, or while an
    ///   event is delivered, the answer is empty.
    /// - **Its time is bounded** by
    ///   [`fragment_deadline`](crate::registry::ExtensionHostBuilder::fragment_deadline)
    ///   and
    ///   [`fragment_budget`](crate::registry::ExtensionHostBuilder::fragment_budget),
    ///   and is not the running operation's own.
    ///
    /// For slot `search.result` nothing is asked when `query.docs` is empty.
    ///
    /// # Errors
    ///
    /// [`crate::Error::UnknownSlot`]; over the protocol, also a transport
    /// failure, as [`crate::Error::Kernel`].
    fn fragments(&mut self, query: &SlotQuery) -> Result<Vec<Fragment>>;

    /// Whether the caller attached role `role`'s `facet`.
    fn repo_attached(&self, role: RepoRole, facet: RepoFacet) -> bool;

    /// Where role `role`'s repository is, or why the caller could not find
    /// one; `None` when the caller recorded nothing.
    fn repo_location(&self, role: RepoRole) -> Option<std::result::Result<RepoLocation, String>>;

    /// Why role `role`'s repository was refused as a project repository
    /// distinct from the plan repo, when it was.
    fn repo_distinct_error(&self, role: RepoRole) -> Option<String>;

    /// The plan item role `role`'s checkout is a worktree for, as the
    /// caller read it (its rdm marker, else its branch name), or why the
    /// caller could not read it; `None` when it is on none, or the caller
    /// recorded nothing.
    fn repo_item(&self, role: RepoRole) -> Option<std::result::Result<DocRef, String>>;

    /// Where the plan repo is, when the caller knows.
    fn plan_location(&self) -> Option<RepoLocation>;

    /// Resolves `rev` in role `role`'s repository; `None` when it does not
    /// resolve.
    ///
    /// # Errors
    ///
    /// [`crate::Error::NoRepository`] when the caller attached no `changes`
    /// facet for `role`, or a [`crate::Error::Kernel`] repository error.
    fn repo_rev_parse(&self, role: RepoRole, rev: &str) -> Result<Option<String>>;

    /// What `path` holds at `rev` in role `role`'s repository.
    ///
    /// # Errors
    ///
    /// As [`repo_rev_parse`](Self::repo_rev_parse).
    fn repo_read(&self, role: RepoRole, rev: &str, path: &str) -> Result<SourceEntry>;

    /// Every file beneath the directory `dir` at `rev` in role `role`'s
    /// repository, or which miss occurred; as
    /// [`rdm_kernel::source::SourceRepo::list_at`]. Since API `0.1.9`.
    ///
    /// # Errors
    ///
    /// As [`repo_rev_parse`](Self::repo_rev_parse).
    fn repo_list(&self, role: RepoRole, rev: &str, dir: &str) -> Result<SourceListing>;

    /// The content of the file or symlink [`repo_list`](Self::repo_list) gives
    /// the ID `id` in role `role`'s repository, for one whose name is not
    /// UTF-8, which [`repo_read`](Self::repo_read) does not find; `None` when
    /// the repository has no reads by ID; as
    /// [`rdm_kernel::source::SourceRepo::read_object`]. Since API `0.1.15`.
    ///
    /// # Errors
    ///
    /// As [`repo_rev_parse`](Self::repo_rev_parse); also a
    /// [`crate::Error::Kernel`] when the repository has reads by ID and holds
    /// no file with the ID `id`. `None` only says that it has no such reads.
    fn repo_read_object(&self, role: RepoRole, id: &str) -> Result<Option<Vec<u8>>>;

    /// A zero-context unified diff of `path` between `base` and `head` in
    /// role `role`'s repository; `None` when the change does not touch it.
    ///
    /// # Errors
    ///
    /// As [`repo_rev_parse`](Self::repo_rev_parse).
    fn repo_diff(
        &self,
        role: RepoRole,
        base: &str,
        head: &str,
        path: &str,
    ) -> Result<Option<String>>;

    /// What each commit changed that `rev` leads to in role `role`'s
    /// repository, in the `days` days before `rev`, or why that cannot be
    /// said; as [`rdm_kernel::source::SourceRepo::history_at`]. Since API
    /// `0.1.16`.
    ///
    /// # Errors
    ///
    /// As [`repo_rev_parse`](Self::repo_rev_parse).
    fn repo_history(&self, role: RepoRole, rev: &str, days: u32) -> Result<SourceHistory>;

    /// The merge base of `a` and `b` in role `role`'s repository.
    ///
    /// # Errors
    ///
    /// As [`repo_rev_parse`](Self::repo_rev_parse).
    fn repo_merge_base(&self, role: RepoRole, a: &str, b: &str) -> Result<Option<String>>;

    /// The branch role `role`'s repository has checked out; `None` when
    /// detached.
    ///
    /// # Errors
    ///
    /// As [`repo_rev_parse`](Self::repo_rev_parse).
    fn repo_current_branch(&self, role: RepoRole) -> Result<Option<String>>;

    /// Whether `commit`, a full SHA as [`repo_rev_parse`](Self::repo_rev_parse)
    /// answers, is in the history of a branch, a remote-tracking branch, a tag
    /// or `HEAD` of role `role`'s repository; as
    /// [`rdm_kernel::source::ChangeSource::is_reachable`]. Since API `0.1.15`.
    ///
    /// An operation that can be called over HTTP asks this before it reads a
    /// revision that a client may have written, in the call or in a document: a
    /// stash resolves like any other commit. It asks it of the commit an
    /// expression starts from, not of what the expression resolves to, and
    /// answers for one that nothing leads to as for one that is not there, since
    /// a difference tells the client what the commit holds. An operation that has
    /// to read such a commit at the command line makes this check only when the
    /// call answers somebody else, which
    /// [`ACCESS_CONTEXT`](crate::adapter::ACCESS_CONTEXT) in its context says.
    ///
    /// # Errors
    ///
    /// As [`repo_rev_parse`](Self::repo_rev_parse).
    fn repo_reachable(&self, role: RepoRole, commit: &str) -> Result<bool>;

    /// The worktrees registered in role `role`'s repository.
    ///
    /// # Errors
    ///
    /// [`crate::Error::NoRepository`] when the caller attached no
    /// `worktrees` facet for `role`, or a [`crate::Error::Kernel`]
    /// repository error.
    fn worktree_list(&self, role: RepoRole) -> Result<Vec<LinkedWorktree>>;

    /// `git status --porcelain` of `checkout`.
    ///
    /// # Errors
    ///
    /// As [`worktree_list`](Self::worktree_list).
    fn worktree_status(&self, role: RepoRole, checkout: &Path) -> Result<String>;

    /// The branch `checkout` has checked out; `None` when detached.
    ///
    /// # Errors
    ///
    /// As [`worktree_list`](Self::worktree_list).
    fn worktree_branch(&self, role: RepoRole, checkout: &Path) -> Result<Option<String>>;

    /// `checkout`'s HEAD commit.
    ///
    /// # Errors
    ///
    /// As [`worktree_list`](Self::worktree_list).
    fn worktree_head(&self, role: RepoRole, checkout: &Path) -> Result<String>;

    /// `rev` resolved to a commit in `checkout`.
    ///
    /// # Errors
    ///
    /// As [`worktree_list`](Self::worktree_list).
    fn worktree_resolve_commit(&self, role: RepoRole, checkout: &Path, rev: &str)
    -> Result<String>;

    /// Whether `ancestor` is an ancestor of `descendant` in `checkout`.
    ///
    /// # Errors
    ///
    /// As [`worktree_list`](Self::worktree_list).
    fn worktree_is_ancestor(
        &self,
        role: RepoRole,
        checkout: &Path,
        ancestor: &str,
        descendant: &str,
    ) -> Result<bool>;

    /// The merge base of `a` and `b` in `checkout`.
    ///
    /// # Errors
    ///
    /// As [`worktree_list`](Self::worktree_list).
    fn worktree_merge_base(
        &self,
        role: RepoRole,
        checkout: &Path,
        a: &str,
        b: &str,
    ) -> Result<String>;

    /// The paths changed between `base` and `head` in `checkout`.
    ///
    /// # Errors
    ///
    /// As [`worktree_list`](Self::worktree_list).
    fn worktree_changed_paths(
        &self,
        role: RepoRole,
        checkout: &Path,
        base: &str,
        head: &str,
    ) -> Result<Vec<String>>;

    /// The diff between `base` and `head` in `checkout`.
    ///
    /// # Errors
    ///
    /// As [`worktree_list`](Self::worktree_list).
    fn worktree_diff(
        &self,
        role: RepoRole,
        checkout: &Path,
        base: &str,
        head: &str,
    ) -> Result<String>;

    /// `checkout`'s common git directory.
    ///
    /// # Errors
    ///
    /// As [`worktree_list`](Self::worktree_list).
    fn worktree_common_dir(&self, role: RepoRole, checkout: &Path) -> Result<PathBuf>;

    /// `path`, canonicalized as role `role`'s repository compares paths.
    ///
    /// # Errors
    ///
    /// As [`worktree_list`](Self::worktree_list); an I/O failure as a
    /// [`crate::Error::Kernel`] `Io` error.
    fn worktree_canonical_path(&self, role: RepoRole, path: &Path) -> Result<PathBuf>;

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
    /// refused it, the call already holds a refusal, it changes a
    /// contributed field to a value the field may not hold, an event is
    /// being delivered, or a slot of a page is being filled; otherwise as
    /// [`rdm_kernel::Store::write`].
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

    /// `rev` resolved to its full revision id in the store; `None` when it
    /// does not resolve.
    ///
    /// # Errors
    ///
    /// As [`rdm_kernel::VersionedStore::resolve_revision`].
    fn resolve_revision(&self, rev: &str) -> rdm_kernel::Result<Option<String>>;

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
    /// [`crate::Error::TopLevelOnly`] for a host operation (`repo.*`,
    /// `session.*`, `remote.*`), which runs only as a top-level call,
    /// [`crate::Error::CallNotServed`] when the adapter's guard refuses the
    /// operation, when it is mutating and the call may not write
    /// ([`Ports::without_writes`](crate::Ports::without_writes)), or when it
    /// is called while a slot is filled and the time for that is spent, or, while an event is delivered,
    /// [`crate::Error::WriteInEvent`] for a mutating operation — or, while a
    /// slot is filled, [`crate::Error::WriteInFragment`] — before anything
    /// runs; otherwise
    /// what the operation fails with, or — when its extension is an executable
    /// one — [`crate::Error::DeadlineExceeded`] when it did not answer
    /// within its deadline and was stopped, or
    /// [`crate::Error::ExtensionCrashed`] when it exited, closed its output
    /// or broke the protocol; either way that extension stays unavailable
    /// for the rest of the host's life. A nested call that fails after
    /// staging a write also fails the top-level call, whatever the caller
    /// does with the error.
    fn call(&mut self, op: &str, input: Value) -> Result<Value>;

    /// Records `warning`: a problem the running operation worked around,
    /// which a successful top-level call returns to its caller in
    /// [`CallOutcome::warnings`](crate::dispatch::CallOutcome::warnings).
    ///
    /// - **Each once:** every `warn` call appears once in the top-level
    ///   call's warnings, whichever nested call made it — [`call`](Self::call)
    ///   returns a bare output, so a caller never receives a nested call's
    ///   warnings to pass on again. Two `warn` calls with equal text are two
    ///   warnings; nothing is deduplicated by content.
    /// - **Order:** the order the host receives them. A built-in
    ///   extension's land when it calls `warn`; an executable extension's
    ///   own arrive with its operation's result, so they follow those of
    ///   any operation it called through the host.
    /// - **A failure discards them:** when an operation fails, the warnings
    ///   it and the operations it called recorded are dropped, even when
    ///   its caller handles the failure; a failed top-level call returns
    ///   none.
    /// - **Events:** while an event is delivered (including an operation a
    ///   handler calls) a warning is not recorded, nor while a slot is
    ///   filled.
    ///
    /// The method is required, not defaulted, so a `Host` cannot drop
    /// warnings silently.
    fn warn(&mut self, warning: Warning);
}
