//! Storage abstraction layer for plan repo data.
//!
//! This module provides a [`Store`] trait that decouples document handling
//! from the filesystem, enabling in-memory backends for testing and
//! filesystem and git backends in their own crates.

mod memory;
mod overlay;
pub mod repo;

pub use memory::{MEMORY_EPOCH, MemoryStore};
pub use overlay::{StagedEntry, StagedOverlay};
pub use repo::PlanRepo;

use chrono::{DateTime, Utc};

use crate::error::{Error, Result};

/// Returns the content identity of `content`: its sha256, lowercase hex.
///
/// This is the single notion of "same bytes" the optimistic-concurrency check
/// is built on, and it lives here — not in a backend — so the filesystem store
/// and the changeset journal can never disagree about what identity means.
/// It is keyed on **content only**, never on who wrote it: that is exactly
/// what lets a session's own sequential writes pass while a genuinely stale
/// read is rejected, even from the same session id in a different process.
///
/// # Examples
///
/// ```
/// use rdm_kernel::store::content_digest;
///
/// assert_eq!(content_digest("a"), content_digest("a"));
/// assert_ne!(content_digest("a"), content_digest("b"));
/// assert_eq!(content_digest("").len(), 64);
/// ```
#[must_use]
pub fn content_digest(content: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(content.as_bytes());
    hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// What a process observed at a store path the *first* time it touched it.
///
/// Captured on the first read, existence probe, delete, or blind write of a
/// path within one process, and compared against the path's on-disk state at
/// flush time. First touch wins: a later staged read must never overwrite the
/// baseline, or the check would compare a write against itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Baseline {
    /// The path did not exist when this process first looked.
    Absent,
    /// The path held content with this [`content_digest`].
    Present(String),
    /// The path could not be observed (unreadable, non-UTF8, a directory).
    ///
    /// The check is **skipped** for such a path — it fails open, so an
    /// unreadable neighbour can never brick an unrelated mutation.
    Unknown,
}

/// A validated relative path within a store.
///
/// `RelPath` guarantees the path contains no leading `/`, no `..` components,
/// no `\` characters, no `.` components, and is not empty (except for the
/// special root sentinel). Double slashes and trailing slashes are normalized.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RelPath(String);

impl RelPath {
    /// Creates a new `RelPath` from the given string, validating and normalizing it.
    ///
    /// # Errors
    ///
    /// Returns `Error::InvalidPath` if the path is empty, starts with `/`,
    /// contains `\` or `..` or `.` components.
    pub fn new(path: &str) -> Result<Self> {
        if path.is_empty() {
            return Err(Error::InvalidPath("path must not be empty".to_string()));
        }
        if path.starts_with('/') {
            return Err(Error::InvalidPath(
                "path must not start with '/'".to_string(),
            ));
        }
        if path.contains('\\') {
            return Err(Error::InvalidPath("path must not contain '\\'".to_string()));
        }

        // Normalize: collapse double slashes, strip trailing slash
        let normalized: String = path
            .split('/')
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("/");

        if normalized.is_empty() {
            return Err(Error::InvalidPath("path must not be empty".to_string()));
        }

        // Validate components
        for component in normalized.split('/') {
            if component == ".." {
                return Err(Error::InvalidPath(
                    "path must not contain '..' components".to_string(),
                ));
            }
            if component == "." {
                return Err(Error::InvalidPath(
                    "path must not contain '.' components".to_string(),
                ));
            }
        }

        Ok(Self(normalized))
    }

    /// Returns the root sentinel, used for listing the top-level directory.
    pub fn root() -> Self {
        Self(String::new())
    }

    /// Joins this path with a child segment.
    ///
    /// # Errors
    ///
    /// Returns `Error::InvalidPath` if the resulting path is invalid.
    pub fn join(&self, child: &str) -> Result<Self> {
        if self.0.is_empty() {
            Self::new(child)
        } else {
            Self::new(&format!("{}/{child}", self.0))
        }
    }

    /// Returns the parent directory, or `None` if this is a single-component path or root.
    pub fn parent(&self) -> Option<Self> {
        if self.0.is_empty() {
            return None;
        }
        match self.0.rsplit_once('/') {
            Some((parent, _)) => Some(Self(parent.to_string())),
            None => Some(Self::root()),
        }
    }

    /// Returns the final component of the path, or `None` for root.
    pub fn file_name(&self) -> Option<&str> {
        if self.0.is_empty() {
            return None;
        }
        Some(self.0.rsplit('/').next().unwrap_or(&self.0))
    }

    /// Returns the inner string slice.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for RelPath {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// The kind of a directory entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DirEntryKind {
    /// A regular file.
    File,
    /// A directory.
    Dir,
}

/// A single entry in a directory listing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirEntry {
    /// The name of this entry (final path component, not a full path).
    pub name: String,
    /// Whether this entry is a file or directory.
    pub kind: DirEntryKind,
}

/// A staged change to be committed atomically.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// Write (create or overwrite) a file.
    Write {
        /// The path to write.
        path: RelPath,
        /// The file content.
        content: String,
    },
    /// Delete a file.
    Delete {
        /// The path to delete.
        path: RelPath,
    },
}

/// An abstract storage backend for plan repo data.
///
/// Implementations provide staged writes with atomic commit semantics.
/// Reads see staged (uncommitted) writes for read-your-own-writes consistency.
pub trait Store {
    /// Reads the content of a file.
    ///
    /// Returns staged content if present, otherwise committed content.
    ///
    /// # Errors
    ///
    /// Returns an error if the file does not exist.
    fn read(&self, path: &RelPath) -> Result<String>;

    /// Checks whether a file exists (staged or committed).
    fn exists(&self, path: &RelPath) -> bool;

    /// Lists the entries in a directory, sorted by name.
    ///
    /// Returns files and subdirectories that are direct children of the given path.
    ///
    /// # Errors
    ///
    /// Returns an error if the path does not represent a directory.
    fn list(&self, path: &RelPath) -> Result<Vec<DirEntry>>;

    /// Stages a write (create or overwrite) for the given path.
    ///
    /// # Errors
    ///
    /// Returns an error if the path is invalid.
    fn write(&mut self, path: &RelPath, content: String) -> Result<()>;

    /// Stages a deletion for the given path.
    ///
    /// # Errors
    ///
    /// Returns an error if the file does not exist.
    fn delete(&mut self, path: &RelPath) -> Result<()>;

    /// Commits all staged changes atomically, merging them into the committed state.
    ///
    /// # Preconditions
    ///
    /// A backend that shares its committed state with other processes (the
    /// filesystem store) verifies, before touching anything, that every staged
    /// path still holds the content this process first observed — its
    /// [`Baseline`]. A path another process changed in the meantime means this
    /// flush was derived from stale content, and the whole flush is refused
    /// with nothing written. Derived indexes are exempt (every mutation
    /// regenerates them from disk), as are paths whose baseline is
    /// [`Baseline::Unknown`].
    ///
    /// # Errors
    ///
    /// Returns [`Error::StaleWrite`] if a staged path changed on disk since
    /// this process first observed it, and [`Error::PlanRepoBusy`] if another
    /// process kept the committed state locked for too long — nothing is
    /// written in either case, and the staged changes remain staged.
    /// Otherwise returns an error if the commit fails.
    fn commit(&mut self) -> Result<()>;

    /// Discards all staged changes without committing.
    fn discard(&mut self);

    /// Returns the last-modified time of a committed file, if the backend
    /// tracks one.
    ///
    /// The default implementation returns `Ok(None)`; history-less or
    /// in-memory backends keep it. Filesystem-backed stores override it to
    /// return the real on-disk mtime, and `Ok(None)` when the file is absent.
    ///
    /// # Errors
    ///
    /// Returns an error if the backend tracks mtimes but the lookup fails for
    /// a reason other than the file being absent.
    fn modified(&self, _path: &RelPath) -> Result<Option<std::time::SystemTime>> {
        Ok(None)
    }

    /// What tells the file at `path`, staged or committed, from the same
    /// path with other content: while two calls return equal stamps, the
    /// content did not change between them. `None` when there is no file.
    ///
    /// The converse does not hold: a stamp may differ over the same content.
    ///
    /// The default reads the file and returns its [`Stamp::Content`].
    /// Filesystem-backed stores override it where the file's metadata can
    /// be trusted to tell, which is cheaper.
    ///
    /// # Errors
    ///
    /// What [`read`](Self::read) returns for any reason but the file's
    /// absence.
    fn stamp(&self, path: &RelPath) -> Result<Option<Stamp>> {
        Ok(present(self.read(path))?.map(|text| Stamp::of(&text)))
    }
}

/// What [`Store::stamp`] tells one state of a file from another by.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stamp {
    /// The [`content_digest`] of its text.
    Content(String),
    /// Its metadata, where a change of the file cannot leave all of it as it
    /// was. The times are seconds and nanoseconds since the Unix epoch.
    Metadata {
        /// Its length in bytes.
        len: u64,
        /// When its content was last modified, as the file says; a program
        /// can set it.
        modified: (i64, i64),
        /// When the file or its metadata last changed, as the filesystem
        /// says; no program can set it.
        changed: (i64, i64),
        /// The file's inode.
        inode: u64,
    },
}

impl Stamp {
    /// The stamp of a file whose text is `text`.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_kernel::store::{Stamp, content_digest};
    ///
    /// assert!(Stamp::of("a").is_content(&content_digest("a")));
    /// assert_ne!(Stamp::of("a"), Stamp::of("b"));
    /// ```
    #[must_use]
    pub fn of(text: &str) -> Stamp {
        Stamp::Content(content_digest(text))
    }

    /// Whether it says that the content has [`content_digest`] `digest`.
    /// Metadata does not say what the content is.
    #[must_use]
    pub fn is_content(&self, digest: &str) -> bool {
        matches!(self, Stamp::Content(own) if own == digest)
    }
}

/// Reads the document a listing of `store` found at `path`, or `None` when
/// it has been deleted since: another process, or another request of a
/// server, may delete one at any moment, and a listing that no longer holds
/// is no failure.
///
/// # Errors
///
/// What [`Store::read`] returns for any other reason.
pub(crate) fn read_listed(store: &impl Store, path: &RelPath) -> Result<Option<String>> {
    present(store.read(path))
}

/// The text `read` returned, or `None` when there is no file to read.
fn present(read: Result<String>) -> Result<Option<String>> {
    match read {
        Ok(text) => Ok(Some(text)),
        Err(Error::Io(err)) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err),
    }
}

/// A [`Store`] that also exposes read access to committed history.
///
/// Version-control-backed stores (such as the git store) and the in-memory
/// test store implement this in addition to [`Store`]; a minimal,
/// history-less backend can implement just [`Store`]. Functions that read a
/// document as of a specific revision are bounded by `VersionedStore` rather
/// than the base [`Store`].
pub trait VersionedStore: Store {
    /// Returns an opaque identifier for the current committed state.
    ///
    /// For git-backed stores this is the HEAD commit SHA. For the in-memory
    /// store this is a synthetic `mem-N` token that advances on each
    /// [`Store::commit`] call (see [`MemoryStore`] for details).
    ///
    /// The returned value is opaque — callers must treat it as a string,
    /// not assume any specific format.
    ///
    /// # Errors
    ///
    /// Returns [`Error::HistoryUnavailable`] when the backend has no
    /// committed state to identify (e.g. an unborn HEAD in a fresh git
    /// repository), or when the backend has opted out of revision tracking.
    fn head_sha(&self) -> Result<String>;

    /// Reads the content of a file as it existed at a specific revision.
    ///
    /// Unlike [`Store::read`], this method ignores staged changes and reads
    /// from history.
    ///
    /// # Errors
    ///
    /// - [`Error::RevisionUnknown`] if `sha` does not name a known revision.
    /// - [`Error::BodyAtRevisionMissing`] if `sha` exists but `path` is not
    ///   present at that revision (added later, deleted at that point, etc).
    /// - [`Error::HistoryUnavailable`] if the backend has no notion of
    ///   history.
    fn fetch_body_at(&self, path: &RelPath, sha: &str) -> Result<String>;

    /// Lists the committed revisions that changed `path`, oldest first.
    ///
    /// Only revisions whose commit added, modified or deleted `path` are
    /// listed; staged changes are ignored. Renames are **not** followed: a
    /// document moved from another path has no history here from before the
    /// move. A path no revision ever touched yields an empty list.
    ///
    /// # Errors
    ///
    /// - [`Error::HistoryUnavailable`] if the backend has no notion of
    ///   history.
    /// - A backend error (e.g. [`Error::Git`]) if history cannot be read.
    fn revisions_of(&self, path: &RelPath) -> Result<Vec<Revision>>;

    /// `rev` resolved to its full revision id in this store's history —
    /// what [`head_sha`](Self::head_sha) and [`Revision::sha`] name — or
    /// `None` when it resolves to no revision.
    ///
    /// # Errors
    ///
    /// [`crate::Error::HistoryUnavailable`] (the default) for a store with
    /// no history to resolve against; otherwise the backend's own failure.
    fn resolve_revision(&self, rev: &str) -> Result<Option<String>> {
        let _ = rev;
        Err(crate::Error::HistoryUnavailable)
    }

    /// The plan repo's version control beyond its documents — the session's
    /// changeset, merges and remotes — when this store is backed by a
    /// repository that keeps them; `None` (the default) when it is not.
    ///
    /// The git store offers it. The in-memory and filesystem stores, and a
    /// store port an extension is handed, keep the default, so an extension
    /// never reaches the repository through its store.
    fn plan_repo(&mut self) -> Option<&mut dyn PlanRepo> {
        None
    }
}

/// One committed revision of a stored document, as listed by
/// [`VersionedStore::revisions_of`].
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Revision {
    /// The opaque revision id: a git commit SHA, or a `mem-N` token for the
    /// in-memory store. Pass it to [`VersionedStore::fetch_body_at`].
    pub sha: String,
    /// When the revision was committed (the committer date, not the author
    /// date).
    pub committed_at: DateTime<Utc>,
    /// The revision's one-line summary (a git commit subject).
    pub summary: String,
}

impl Store for Box<dyn VersionedStore + Send + Sync> {
    fn read(&self, path: &RelPath) -> Result<String> {
        (**self).read(path)
    }

    fn exists(&self, path: &RelPath) -> bool {
        (**self).exists(path)
    }

    fn list(&self, path: &RelPath) -> Result<Vec<DirEntry>> {
        (**self).list(path)
    }

    fn write(&mut self, path: &RelPath, content: String) -> Result<()> {
        (**self).write(path, content)
    }

    fn delete(&mut self, path: &RelPath) -> Result<()> {
        (**self).delete(path)
    }

    fn commit(&mut self) -> Result<()> {
        (**self).commit()
    }

    fn discard(&mut self) {
        (**self).discard();
    }

    fn modified(&self, path: &RelPath) -> Result<Option<std::time::SystemTime>> {
        (**self).modified(path)
    }

    fn stamp(&self, path: &RelPath) -> Result<Option<Stamp>> {
        (**self).stamp(path)
    }
}

impl VersionedStore for Box<dyn VersionedStore + Send + Sync> {
    fn head_sha(&self) -> Result<String> {
        (**self).head_sha()
    }

    fn fetch_body_at(&self, path: &RelPath, sha: &str) -> Result<String> {
        (**self).fetch_body_at(path, sha)
    }

    fn revisions_of(&self, path: &RelPath) -> Result<Vec<Revision>> {
        (**self).revisions_of(path)
    }

    fn resolve_revision(&self, rev: &str) -> Result<Option<String>> {
        (**self).resolve_revision(rev)
    }

    fn plan_repo(&mut self) -> Option<&mut dyn PlanRepo> {
        (**self).plan_repo()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_digest_matches_sha256_known_answers() {
        assert_eq!(
            content_digest(""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            content_digest("abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn relpath_valid_simple() {
        let p = RelPath::new("foo/bar.md").unwrap();
        assert_eq!(p.as_str(), "foo/bar.md");
    }

    #[test]
    fn relpath_valid_single_component() {
        let p = RelPath::new("README.md").unwrap();
        assert_eq!(p.as_str(), "README.md");
    }

    #[test]
    fn relpath_normalizes_trailing_slash() {
        let p = RelPath::new("foo/bar/").unwrap();
        assert_eq!(p.as_str(), "foo/bar");
    }

    #[test]
    fn relpath_normalizes_double_slashes() {
        let p = RelPath::new("foo//bar//baz").unwrap();
        assert_eq!(p.as_str(), "foo/bar/baz");
    }

    #[test]
    fn relpath_rejects_empty() {
        assert!(RelPath::new("").is_err());
    }

    #[test]
    fn relpath_rejects_leading_slash() {
        assert!(RelPath::new("/foo").is_err());
    }

    #[test]
    fn relpath_rejects_dotdot() {
        assert!(RelPath::new("foo/../bar").is_err());
    }

    #[test]
    fn relpath_rejects_dot_component() {
        assert!(RelPath::new("foo/./bar").is_err());
    }

    #[test]
    fn relpath_rejects_backslash() {
        assert!(RelPath::new("foo\\bar").is_err());
    }

    #[test]
    fn relpath_join() {
        let p = RelPath::new("foo").unwrap();
        let joined = p.join("bar/baz.md").unwrap();
        assert_eq!(joined.as_str(), "foo/bar/baz.md");
    }

    #[test]
    fn relpath_join_from_root() {
        let p = RelPath::root();
        let joined = p.join("foo.md").unwrap();
        assert_eq!(joined.as_str(), "foo.md");
    }

    #[test]
    fn relpath_parent() {
        let p = RelPath::new("foo/bar/baz.md").unwrap();
        let parent = p.parent().unwrap();
        assert_eq!(parent.as_str(), "foo/bar");

        let grandparent = parent.parent().unwrap();
        assert_eq!(grandparent.as_str(), "foo");

        let root = grandparent.parent().unwrap();
        assert_eq!(root.as_str(), "");

        assert!(root.parent().is_none());
    }

    #[test]
    fn relpath_file_name() {
        assert_eq!(
            RelPath::new("foo/bar.md").unwrap().file_name(),
            Some("bar.md")
        );
        assert_eq!(RelPath::new("bar.md").unwrap().file_name(), Some("bar.md"));
        assert_eq!(RelPath::root().file_name(), None);
    }

    #[test]
    fn boxed_versioned_store_delegates_read_write_commit() {
        let inner = MemoryStore::new();
        let mut boxed: Box<dyn VersionedStore + Send + Sync> = Box::new(inner);

        let path = RelPath::new("foo.md").unwrap();
        Store::write(&mut boxed, &path, "hello".to_string()).unwrap();
        Store::commit(&mut boxed).unwrap();

        assert_eq!(Store::read(&boxed, &path).unwrap(), "hello");
        assert!(Store::exists(&boxed, &path));
    }

    #[test]
    fn boxed_versioned_store_delegates_head_sha_and_fetch_body_at() {
        let mut plain = MemoryStore::new();
        let path = RelPath::new("foo.md").unwrap();
        plain.write(&path, "hello".to_string()).unwrap();
        plain.commit().unwrap();
        let plain_sha = plain.head_sha().unwrap();
        let plain_body = plain.fetch_body_at(&path, &plain_sha).unwrap();

        let boxed: Box<dyn VersionedStore + Send + Sync> = Box::new(plain);
        assert_eq!(VersionedStore::head_sha(&boxed).unwrap(), plain_sha);
        assert_eq!(
            VersionedStore::fetch_body_at(&boxed, &path, &plain_sha).unwrap(),
            plain_body
        );
    }

    #[test]
    fn boxed_versioned_store_delegates_revisions_of() {
        let mut plain = MemoryStore::new();
        let path = RelPath::new("foo.md").unwrap();
        plain.write(&path, "hello".to_string()).unwrap();
        plain.commit().unwrap();
        let expected = plain.revisions_of(&path).unwrap();
        assert_eq!(expected.len(), 1);

        let boxed: Box<dyn VersionedStore + Send + Sync> = Box::new(plain);
        assert_eq!(
            VersionedStore::revisions_of(&boxed, &path).unwrap(),
            expected
        );
    }

    #[test]
    fn the_in_memory_store_keeps_no_plan_repo_boxed_or_not() {
        let mut plain = MemoryStore::new();
        assert!(plain.plan_repo().is_none());
        let mut boxed: Box<dyn VersionedStore + Send + Sync> = Box::new(plain);
        assert!(VersionedStore::plan_repo(&mut boxed).is_none());
    }
}
