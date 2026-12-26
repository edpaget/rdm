//! The read-only **source repository** port.
//!
//! Read-only access to a source repository: resolve a revision, read what a
//! path holds at a revision, list the files beneath a directory at a
//! revision, diff a path between two revisions, name what the commits before a
//! revision changed. The port is [`SourceRepo`]; [`SourceEntry`] is what one
//! read answers, [`SourceListing`] one listing, [`SourceHistory`] one look at
//! the history, and [`path_presence`]/[`commit_presence`] answer whether a path
//! or a commit is there at all, through the port.
//!
//! The port separates *what* is read from *how*, exactly as
//! [`VersionedStore`](crate::store::VersionedStore) /
//! [`MemoryStore`](crate::store::MemoryStore) already do for plan data: an
//! implementation is injected, and the logic that consumes it is tested
//! without one.
//!
//! [`SourceRepo`] is a narrow trait of **reads only**. There is no write
//! method, and there never should be — the invariant that reading never
//! mutates the source repository requires implementations to protect
//! subprocess argument boundaries as well as expose only read operations.
//! `rdm-git`'s `GitSourceRepo` is the production implementation;
//! [`MemorySourceRepo`] is the in-memory implementation logic is unit-tested
//! against.
//!
//! Two extensions sit beside it, each as narrow and as read-only:
//! [`ChangeSource`] answers how commits and branches relate (merge base,
//! current branch), and [`WorktreeRepo`] answers questions about the linked worktrees a
//! repository has registered and the checkouts they hold.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::error::Result;

/// What kind of object a tree entry names: a file, a directory, or a
/// submodule.
///
/// Answered from the repository's own object typing, never guessed from
/// content, so a consumer that can only use a file (one whose content it
/// reads) tells the three apart reliably.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceObjectKind {
    /// A regular file (or symlink) — the only kind with readable content.
    Blob,
    /// A directory entry.
    Tree,
    /// A submodule entry (a commit object referenced by a tree).
    Gitlink,
}

/// What a path names at a revision, without its content, as a **tri-state**.
///
/// [`SourceEntry::lookup`] derives it from a [`SourceRepo::read_at`] answer.
///
/// The three outcomes are genuinely different situations and callers act
/// differently on each, so none of them is folded into another:
///
/// - [`Self::RevMissing`] — the revision itself is not in this checkout (an
///   unfetched branch, a commit that only exists on another machine). Nothing
///   about the path is known, and the remedy is environmental.
/// - [`Self::PathMissing`] — the revision resolves, but names no entry at
///   `path`. The remedy is to fix the path.
/// - [`Self::Kind`] — the entry exists, and this is what kind it is.
///
/// Folding the first into the second would report a path as missing from a
/// checkout that merely lacks the revision — a confidently false statement
/// about a path that is present in every checkout that has the commit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceObjectLookup {
    /// The revision does not resolve in this repository at all.
    RevMissing,
    /// The revision resolves, but holds no entry at the path.
    PathMissing,
    /// The path names an entry of this kind at the revision.
    Kind(SourceObjectKind),
}

/// What `path` holds at `rev`, as one [`SourceRepo::read_at`] answers it.
///
/// Both misses and the non-file kinds are *answers* of the read, not
/// failures: [`Self::RevMissing`] and [`Self::PathMissing`] keep the
/// [`SourceObjectLookup`] distinction between an absent revision and an
/// absent path, and a file's bytes come back raw — decoding them is the
/// consumer's job, so a caller that only asks whether a path exists never
/// fails on a binary file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceEntry {
    /// The revision does not resolve in this repository at all.
    RevMissing,
    /// The revision resolves, but holds no entry at the path.
    PathMissing,
    /// A file (or symlink), with its complete content.
    Blob(Vec<u8>),
    /// A directory.
    Tree,
    /// A submodule (a commit of another repository, recorded in the tree).
    Gitlink,
}

impl SourceEntry {
    /// This answer without its content: which miss occurred, or what kind of
    /// entry the path names.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_kernel::source::{SourceEntry, SourceObjectKind, SourceObjectLookup};
    ///
    /// assert_eq!(
    ///     SourceEntry::Blob(b"text".to_vec()).lookup(),
    ///     SourceObjectLookup::Kind(SourceObjectKind::Blob)
    /// );
    /// assert_eq!(SourceEntry::RevMissing.lookup(), SourceObjectLookup::RevMissing);
    /// ```
    #[must_use]
    pub fn lookup(&self) -> SourceObjectLookup {
        match self {
            Self::RevMissing => SourceObjectLookup::RevMissing,
            Self::PathMissing => SourceObjectLookup::PathMissing,
            Self::Blob(_) => SourceObjectLookup::Kind(SourceObjectKind::Blob),
            Self::Tree => SourceObjectLookup::Kind(SourceObjectKind::Tree),
            Self::Gitlink => SourceObjectLookup::Kind(SourceObjectKind::Gitlink),
        }
    }
}

/// What kind of entry a [`ListedFile`] is.
///
/// Unlike [`SourceObjectKind`], a listing tells a symlink from a regular
/// file, so a consumer that wants the file a link names knows to follow it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListedKind {
    /// A regular file.
    File,
    /// A symbolic link, listed itself and never followed. Reading it answers
    /// the path it names.
    Symlink,
    /// A submodule (a commit of another repository, recorded in the tree).
    Gitlink,
}

/// One entry of a [`SourceListing::Files`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedFile {
    /// Where the entry is, relative to the repository root.
    pub path: String,
    /// What it is.
    pub kind: ListedKind,
    /// What names its content: a file's or a symlink's object, a submodule's
    /// commit. Two entries of one kind with one ID hold the same; IDs that
    /// differ say nothing between two repositories. `None` when the repository
    /// does not say.
    pub id: Option<String>,
}

/// What is beneath a directory at a revision, as one
/// [`SourceRepo::list_at`] answers it.
///
/// Every miss is an *answer* of the listing, not a failure, and none is an
/// empty list: [`Self::Files`] with no entries says the directory is there
/// and holds nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceListing {
    /// The revision does not resolve in this repository at all.
    RevMissing,
    /// The revision resolves, but holds nothing at the path.
    PathMissing,
    /// The path names a file, a symlink or a submodule.
    NotADirectory,
    /// Every file beneath the directory, at any depth, ordered by the bytes
    /// of its path.
    Files(Vec<ListedFile>),
}

/// The directory a [`SourceRepo::list_at`] call names, in the one spelling
/// implementations look up: `dir` without the one trailing `/` it may carry,
/// `""` being the repository root.
///
/// `None` for a spelling that names nothing in a repository — a leading `/`,
/// or an empty, `.` or `..` segment — which an implementation answers with
/// [`SourceListing::PathMissing`].
///
/// # Examples
///
/// ```
/// use rdm_kernel::source::listing_dir;
///
/// assert_eq!(listing_dir(""), Some(""));
/// assert_eq!(listing_dir("docs/"), Some("docs"));
/// assert_eq!(listing_dir("docs/guidance"), Some("docs/guidance"));
/// for nothing in ["/", "/docs", "docs//a", "docs//", "./docs", "../docs", "docs/.."] {
///     assert_eq!(listing_dir(nothing), None, "{nothing}");
/// }
/// ```
#[must_use]
pub fn listing_dir(dir: &str) -> Option<&str> {
    if dir.is_empty() {
        return Some(dir);
    }
    let dir = dir.strip_suffix('/').unwrap_or(dir);
    (!dir
        .split('/')
        .any(|segment| matches!(segment, "" | "." | "..")))
    .then_some(dir)
}

/// What the commits before a revision changed, as one
/// [`SourceRepo::history_at`] answers it.
///
/// Both misses are *answers*, not failures, and neither is an empty list:
/// [`Self::Commits`] with none says that nothing changed in the window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceHistory {
    /// The revision does not resolve in this repository at all.
    RevMissing,
    /// The repository lacks a part of the history that lies in the window, as
    /// a shallow clone does. Nothing is told of the rest, which would look like
    /// the whole.
    Incomplete,
    /// Every commit of the window that changed a path, the newest committer
    /// date first, and those of one date by their ID.
    Commits(Vec<SourceCommit>),
}

/// One commit of a [`SourceHistory::Commits`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceCommit {
    /// Its full ID.
    pub id: String,
    /// The paths it changed, from the repository root, each once and ordered
    /// by their bytes. Never empty.
    pub paths: Vec<String>,
}

/// The committer time, in seconds, from which on a commit is in the window of
/// `days` days that ends with a commit of the time `tip`.
///
/// Implementations of [`SourceRepo::history_at`] share it, so that they agree
/// on the edge: a commit of exactly this time is in the window.
///
/// # Examples
///
/// ```
/// use rdm_kernel::source::history_start;
///
/// assert_eq!(history_start(100_000, 1), 13_600);
/// assert_eq!(history_start(i64::MIN, u32::MAX), i64::MIN);
/// ```
#[must_use]
pub fn history_start(tip: i64, days: u32) -> i64 {
    const DAY: i64 = 24 * 60 * 60;
    tip.saturating_sub(i64::from(days) * DAY)
}

/// A read-only view of a git-like source repository: resolve a revision
/// ([`Self::rev_parse`]), read what a path holds at a revision
/// ([`Self::read_at`]), list the files beneath a directory at a revision
/// ([`Self::list_at`]), diff a path between two revisions
/// ([`Self::unified_diff`]), and name what the commits before a revision
/// changed ([`Self::history_at`]).
///
/// Every method distinguishes a *benign* miss — an unknown revision, a path
/// absent at that revision — from a genuine failure: the miss is `Ok(None)`
/// (or, for [`Self::read_at`], [`Self::list_at`] and [`Self::history_at`],
/// whichever [`SourceEntry`], [`SourceListing`] or [`SourceHistory`] miss
/// occurred), and [`Err`] is reserved for a genuine tool failure (git missing, the path not
/// being a repository) or a revision refused for how it is written: one that
/// could be taken for an option, or an expression the implementation does not
/// take from its caller.
/// Production adapters reject option-shaped operands before spawning and peel
/// revisions to commits for file/diff reads; missing/noncommit objects are benign
/// misses. Identity syntax alone does not prove that an object is a commit.
/// Callers turn the
/// `None` into an actionable message with the context they have; they never
/// have to distinguish "git broke" from "not there" themselves.
pub trait SourceRepo {
    /// Resolves `rev` (a sha, abbreviated sha, branch, tag, or `HEAD`) to a
    /// full 40-character commit SHA.
    ///
    /// # Errors
    ///
    /// Returns an error when the repository cannot be queried at all.
    /// Also returns [`crate::error::Error::InvalidRevisionInput`]
    /// for option-shaped input, and for an expression the implementation does
    /// not take from its caller, before any subprocess.
    fn rev_parse(&self, rev: &str) -> Result<Option<String>>;

    /// What `path` holds at `rev`: a file with its complete content, a
    /// directory, a submodule, or which of the two misses occurred.
    ///
    /// Read from the object database, never from the working tree, so a
    /// dirty or differently line-ending-normalized checkout can never change
    /// the answer. A path is read from the repository root, except that a
    /// `./` or `../` prefix resolves against the directory the implementation
    /// is rooted at.
    ///
    /// An unresolvable `rev` and a `path` absent at a resolvable one are
    /// different answers ([`SourceEntry::RevMissing`] and
    /// [`SourceEntry::PathMissing`]); an implementation must never report the
    /// one as the other.
    ///
    /// # Errors
    ///
    /// Returns an error when the repository cannot be queried at all, or
    /// [`crate::error::Error::InvalidRevisionInput`] for a `rev` that
    /// [`Self::rev_parse`] refuses, before any subprocess.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_kernel::source::{MemorySourceRepo, SourceEntry, SourceRepo};
    ///
    /// let sha = "a".repeat(40);
    /// let repo = MemorySourceRepo::new()
    ///     .with_rev("main", &sha)
    ///     .with_file(&sha, "src/lib.rs", "fn main() {}\n");
    /// assert_eq!(
    ///     repo.read_at(&sha, "src/lib.rs").unwrap(),
    ///     SourceEntry::Blob(b"fn main() {}\n".to_vec())
    /// );
    /// assert_eq!(repo.read_at(&sha, "nope.rs").unwrap(), SourceEntry::PathMissing);
    /// assert_eq!(repo.read_at("unknown", "src/lib.rs").unwrap(), SourceEntry::RevMissing);
    /// ```
    fn read_at(&self, rev: &str, path: &str) -> Result<SourceEntry>;

    /// Every file beneath the directory `dir` at `rev`, at any depth.
    ///
    /// Read from the object database at `rev`, never from the working tree
    /// or the index. Each [`ListedFile::path`] is relative to the repository
    /// root — not to `dir`, and not to the directory the implementation is
    /// rooted at — and the list is ordered by the bytes of the paths. A name
    /// that is not UTF-8 is converted lossily. Directories themselves are
    /// not entries.
    ///
    /// `dir` is a path from the repository root: `""` is the root itself and
    /// one trailing `/` is ignored. A leading `/`, or an empty, `.` or `..`
    /// segment, names nothing ([`listing_dir`]): unlike [`Self::read_at`],
    /// this method has no form relative to the invoking directory.
    ///
    /// A symlink is one [`ListedKind::Symlink`] entry and is never followed;
    /// a submodule is one [`ListedKind::Gitlink`] entry with nothing beneath
    /// it. Each entry carries its ID ([`ListedFile::id`]) when the
    /// implementation knows one. A `dir` naming either, or a file, is
    /// [`SourceListing::NotADirectory`], and a `dir` inside a submodule is
    /// [`SourceListing::PathMissing`]. An unresolvable `rev` is
    /// [`SourceListing::RevMissing`]; an implementation must never report one
    /// miss as another, nor a failure as a miss.
    ///
    /// # Errors
    ///
    /// Returns an error when the repository cannot be queried or the listing
    /// cannot be read, or [`crate::error::Error::InvalidRevisionInput`] for a
    /// `rev` that [`Self::rev_parse`] refuses, before any subprocess.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_kernel::source::{
    ///     ListedKind, MemorySourceRepo, SourceListing, SourceRepo,
    /// };
    ///
    /// let sha = "a".repeat(40);
    /// let repo = MemorySourceRepo::new()
    ///     .with_rev("main", &sha)
    ///     .with_file(&sha, "docs/deep/b.md", "b\n")
    ///     .with_file(&sha, "src/lib.rs", "fn main() {}\n");
    /// let SourceListing::Files(files) = repo.list_at(&sha, "docs").unwrap() else {
    ///     panic!("`docs` is a directory");
    /// };
    /// assert_eq!(files.len(), 1);
    /// assert_eq!((files[0].path.as_str(), files[0].kind), ("docs/deep/b.md", ListedKind::File));
    /// assert!(files[0].id.is_some());
    /// assert_eq!(repo.list_at(&sha, "nope").unwrap(), SourceListing::PathMissing);
    /// assert_eq!(repo.list_at(&sha, "src/lib.rs").unwrap(), SourceListing::NotADirectory);
    /// assert_eq!(repo.list_at("unknown", "docs").unwrap(), SourceListing::RevMissing);
    /// ```
    fn list_at(&self, rev: &str, dir: &str) -> Result<SourceListing>;

    /// The content of the file or symlink a listing gives the ID `id`
    /// ([`ListedFile::id`]).
    ///
    /// It reads what [`Self::read_at`] cannot name: a listed path stands for a
    /// name that is not UTF-8, and is not that name.
    ///
    /// `Ok(None)` means the implementation has no reads by ID, as the default
    /// has none.
    ///
    /// # Errors
    ///
    /// Returns an error when the repository cannot be queried, or holds no
    /// file with that ID.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_kernel::source::{MemorySourceRepo, SourceListing, SourceRepo};
    ///
    /// let sha = "a".repeat(40);
    /// let repo = MemorySourceRepo::new().with_file(&sha, "a.txt", "one\n");
    /// let SourceListing::Files(files) = repo.list_at(&sha, "").unwrap() else {
    ///     panic!("the root is a directory");
    /// };
    /// let id = files[0].id.as_deref().unwrap();
    /// assert_eq!(repo.read_object(id).unwrap(), Some(b"one\n".to_vec()));
    /// assert!(repo.read_object("nothing").is_err());
    /// ```
    fn read_object(&self, id: &str) -> Result<Option<Vec<u8>>> {
        let _ = id;
        Ok(None)
    }

    /// A zero-context unified diff of `path` between `base` and `head`.
    ///
    /// `Ok(None)` means the change does not touch `path` at all, which is
    /// distinct from `Ok(Some(""))`.
    ///
    /// # Errors
    ///
    /// Returns an error when the repository cannot be queried at all.
    /// Also returns [`crate::error::Error::InvalidRevisionInput`] for a
    /// `base` or `head` that [`Self::rev_parse`] refuses, before any
    /// subprocess.
    fn unified_diff(&self, base: &str, head: &str, path: &str) -> Result<Option<String>>;

    /// What each commit changed that `rev` leads to, `rev` included, in the
    /// `days` days before `rev`.
    ///
    /// The window is measured by committer dates, which say when a change
    /// landed here, and ends with the date of `rev`: the day it is asked on
    /// has no part in the answer. It begins at [`history_start`]. Only the date
    /// of a commit itself decides, not that of one between it and `rev`. One
    /// dated later than `rev` is in the window: every commit found is an
    /// ancestor, so its clock was wrong.
    ///
    /// The paths a commit changed are those at which it differs from **every**
    /// parent, in kind, in content, or in mode where the repository records one:
    ///
    /// - What a merge only brings in counts at its own commit and not again. A
    ///   change made while merging counts at the merge.
    /// - A commit without a parent changed all its files.
    /// - A rename changed the old path and the new one. Whether two files are
    ///   one that was renamed would be a guess.
    /// - A deleted file's path is among them, though `rev` no longer has it.
    /// - A commit at which there is none is left out.
    ///
    /// A path is spelled as [`Self::list_at`] spells it, so the two can be
    /// compared.
    ///
    /// The answer is [`SourceHistory::Incomplete`] when a commit **in the
    /// window** has a parent that the repository was cloned without. A history
    /// that is cut before the window is answered as a whole one. That is right
    /// unless a clock was wrong: a missing commit may be dated in the window
    /// though the one the history is cut at is older. The clone does not know
    /// that date, and to refuse every cut would refuse ordinary shallow clones.
    ///
    /// # Errors
    ///
    /// Returns an error when the repository or an object it should have cannot
    /// be read, or [`crate::error::Error::InvalidRevisionInput`] for a `rev`
    /// that [`Self::rev_parse`] refuses, before any subprocess.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_kernel::source::{MemorySourceRepo, SourceHistory, SourceRepo};
    ///
    /// let day = 24 * 60 * 60;
    /// let repo = MemorySourceRepo::new()
    ///     .with_commit("first", &[], 0)
    ///     .with_file("first", "src/lib.rs", "one\n")
    ///     .with_commit("second", &["first"], 10 * day)
    ///     .with_file("second", "src/lib.rs", "two\n");
    /// let commits = |days| match repo.history_at("second", days).unwrap() {
    ///     SourceHistory::Commits(commits) => {
    ///         commits.into_iter().map(|commit| commit.id).collect::<Vec<_>>()
    ///     }
    ///     miss => panic!("{miss:?}"),
    /// };
    /// assert_eq!(commits(9), ["second"]);
    /// assert_eq!(commits(10), ["second", "first"]);
    /// assert_eq!(repo.history_at("gone", 9).unwrap(), SourceHistory::RevMissing);
    /// ```
    fn history_at(&self, rev: &str, days: u32) -> Result<SourceHistory>;

    /// The human-readable place this repository was read from, for an
    /// operator-facing message.
    ///
    /// `None` when the implementation has no filesystem identity to name (an
    /// in-memory implementation). A label, not a read: it lets an error about
    /// a missing revision name the checkout that was consulted without the
    /// caller re-composing the message.
    fn location(&self) -> Option<String> {
        None
    }
}

/// A reference to a [`SourceRepo`] is one, so a caller holding a
/// `&dyn SourceRepo` can pass it where `impl SourceRepo` is expected.
///
/// Every method forwards, [`SourceRepo::location`] included, so an
/// implementation's override of a defaulted method is never shadowed by the
/// default.
impl<T: SourceRepo + ?Sized> SourceRepo for &T {
    fn rev_parse(&self, rev: &str) -> Result<Option<String>> {
        (**self).rev_parse(rev)
    }

    fn read_at(&self, rev: &str, path: &str) -> Result<SourceEntry> {
        (**self).read_at(rev, path)
    }

    fn list_at(&self, rev: &str, dir: &str) -> Result<SourceListing> {
        (**self).list_at(rev, dir)
    }

    fn read_object(&self, id: &str) -> Result<Option<Vec<u8>>> {
        (**self).read_object(id)
    }

    fn unified_diff(&self, base: &str, head: &str, path: &str) -> Result<Option<String>> {
        (**self).unified_diff(base, head, path)
    }

    fn history_at(&self, rev: &str, days: u32) -> Result<SourceHistory> {
        (**self).history_at(rev, days)
    }

    fn location(&self) -> Option<String> {
        (**self).location()
    }
}

/// The source port's extension for how the commits and branches of a
/// repository relate: the read-only queries that [`SourceRepo`] cannot answer.
///
/// - [`Self::merge_base`] is the best common ancestor of two revisions —
///   the default base of a range, and the proof that one revision descends
///   from another (the merge base of an ancestor and its descendant is the
///   ancestor).
/// - [`Self::current_branch`] is the name `HEAD` points at, whatever
///   revision was given. A revision resolves to a SHA, not to a branch name,
///   and on an unborn orphan branch the name exists while `HEAD` does not
///   resolve.
/// - [`Self::is_reachable`] is whether a commit belongs to what the
///   repository shows of itself. It holds others too, such as a stash.
///
/// They live on their own trait rather than on [`SourceRepo`] so the base
/// port stays the operations every source reader needs; only a
/// consumer that has to know of branches or common ancestors bounds on this
/// one. Like the port, every
/// query takes `&self` and returns data: none writes.
pub trait ChangeSource: SourceRepo {
    /// The best common ancestor of `a` and `b`, as a full commit SHA, or
    /// `None` when the two histories share none.
    ///
    /// # Errors
    ///
    /// Returns an error when the repository cannot be queried at all.
    /// Also returns [`crate::error::Error::InvalidRevisionInput`] for an `a`
    /// or `b` that [`SourceRepo::rev_parse`] refuses, before any subprocess.
    fn merge_base(&self, a: &str, b: &str) -> Result<Option<String>>;

    /// The currently checked-out branch name, or `None` on a detached HEAD.
    ///
    /// # Errors
    ///
    /// Returns an error when the repository cannot be queried at all.
    fn current_branch(&self) -> Result<Option<String>>;

    /// Whether `commit`, a full SHA as [`SourceRepo::rev_parse`] answers, is
    /// a branch, a remote-tracking branch, a tag or `HEAD`, or an ancestor
    /// of one.
    ///
    /// A repository also holds commits that are not, and `rev_parse` resolves
    /// them: what `git stash` set aside, uncommitted work included, and what
    /// a rebase or a deleted branch left behind. A consumer that shows a
    /// repository to others asks this of the commit a revision of theirs starts
    /// from, before it walks from there or reads anything. `false` for a commit
    /// the repository does not have.
    ///
    /// # Errors
    ///
    /// Returns an error when the repository cannot be queried at all.
    /// Also returns [`crate::error::Error::InvalidRevisionInput`] for a
    /// `commit` that [`SourceRepo::rev_parse`] refuses, before any subprocess.
    fn is_reachable(&self, commit: &str) -> Result<bool>;
}

/// One linked worktree a source repository has registered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkedWorktree {
    /// The registration key the worktree was created under — an opaque
    /// string to the kernel, compared for equality by its consumers.
    pub key: String,
    /// The branch the worktree was registered on.
    pub branch: String,
    /// Where the worktree is checked out.
    pub path: PathBuf,
}

/// Read-only questions about a source repository's linked worktrees and the
/// checkouts they hold.
///
/// Like [`SourceRepo`], a trait of **reads only**: every method takes `&self`
/// and returns data, and none may change the repository, a checkout, or the
/// filesystem. Each question is asked of one `checkout` path, so the same
/// implementation answers for any worktree it lists.
///
/// Every failure is reported as [`crate::error::Error::Git`] carrying the
/// message to show — the repository could not be queried, a command failed
/// (its stderr), or its output was not text.
pub trait WorktreeRepo {
    /// Every linked worktree the repository has registered under a key.
    ///
    /// # Errors
    ///
    /// Returns [`crate::error::Error::Git`] when the registrations cannot be
    /// listed.
    fn linked_worktrees(&self) -> Result<Vec<LinkedWorktree>>;

    /// The raw `git status --porcelain`-format text for `checkout`.
    ///
    /// # Errors
    ///
    /// Returns [`crate::error::Error::Git`] when the status cannot be read.
    fn status_porcelain(&self, checkout: &Path) -> Result<String>;

    /// The branch `checkout` is on, or `None` on a detached HEAD.
    ///
    /// # Errors
    ///
    /// Returns [`crate::error::Error::Git`] when the checkout cannot be
    /// queried.
    fn current_branch(&self, checkout: &Path) -> Result<Option<String>>;

    /// The full SHA `checkout`'s HEAD points at.
    ///
    /// # Errors
    ///
    /// Returns [`crate::error::Error::Git`] when HEAD does not resolve.
    fn head(&self, checkout: &Path) -> Result<String>;

    /// The full SHA of the commit `rev` names in `checkout`.
    ///
    /// # Errors
    ///
    /// Returns [`crate::error::Error::Git`] when `rev` does not resolve to a
    /// commit.
    fn resolve_commit(&self, checkout: &Path, rev: &str) -> Result<String>;

    /// Whether `ancestor` is an ancestor of (or equal to) `descendant`.
    ///
    /// # Errors
    ///
    /// Returns [`crate::error::Error::Git`] when ancestry cannot be decided
    /// (an unknown SHA, for one).
    fn is_ancestor(&self, checkout: &Path, ancestor: &str, descendant: &str) -> Result<bool>;

    /// The best common ancestor of `a` and `b`, as a full SHA.
    ///
    /// # Errors
    ///
    /// Returns [`crate::error::Error::Git`] when the two share no history or
    /// cannot be queried.
    fn merge_base(&self, checkout: &Path, a: &str, b: &str) -> Result<String>;

    /// The paths, relative to the repository root, that differ between
    /// `base` and `head`: a renamed file under its old path and its new one.
    ///
    /// # Errors
    ///
    /// Returns [`crate::error::Error::Git`] when the diff cannot be read.
    fn changed_paths(&self, checkout: &Path, base: &str, head: &str) -> Result<Vec<String>>;

    /// The unified diff between `base` and `head`, produced by the
    /// repository's own diff machinery (no external drivers or text
    /// conversion).
    ///
    /// # Errors
    ///
    /// Returns [`crate::error::Error::Git`] when the diff cannot be read.
    fn diff(&self, checkout: &Path, base: &str, head: &str) -> Result<String>;

    /// The absolute common repository directory `checkout` belongs to — the
    /// same for every worktree of one repository.
    ///
    /// # Errors
    ///
    /// Returns [`crate::error::Error::Git`] when it cannot be read.
    fn common_dir(&self, checkout: &Path) -> Result<PathBuf>;

    /// `path` with every symlink resolved, the form two paths are compared
    /// in.
    ///
    /// # Errors
    ///
    /// Returns the I/O error when `path` does not exist or cannot be
    /// resolved.
    fn canonical_path(&self, path: &Path) -> std::io::Result<PathBuf>;
}

/// Whether something is in a source repository, as far as a read can tell.
///
/// The third answer is what keeps a check fail-open: a revision the
/// repository cannot resolve, or a read that failed outright, says nothing
/// about the thing asked after, so it is [`Self::Inconclusive`] rather than a
/// false [`Self::Missing`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Presence {
    /// It is there.
    Present,
    /// The repository was read, and it is not there.
    Missing,
    /// The read could not tell: the revision does not resolve here, or the
    /// repository could not be queried.
    Inconclusive,
}

/// Whether `path` is present at `rev`, read through [`SourceRepo::read_at`].
///
/// A file or a directory is [`Presence::Present`]. A missing path is
/// [`Presence::Missing`], and so is a submodule: its commit belongs to
/// another repository, so nothing at that path can be read from this one.
/// An unresolvable `rev`, or a read that fails, is
/// [`Presence::Inconclusive`]. Infallible: a failure is an answer.
///
/// # Examples
///
/// ```
/// use rdm_kernel::source::{MemorySourceRepo, Presence, SourceObjectKind, path_presence};
///
/// let sha = "a".repeat(40);
/// let repo = MemorySourceRepo::new()
///     .with_rev("main", &sha)
///     .with_file(&sha, "src/lib.rs", "fn main() {}\n")
///     .with_object_kind(&sha, "vendor/lib", SourceObjectKind::Gitlink);
/// assert_eq!(path_presence(&repo, &sha, "src/lib.rs"), Presence::Present);
/// assert_eq!(path_presence(&repo, &sha, "vendor/lib"), Presence::Missing);
/// assert_eq!(path_presence(&repo, &sha, "nope.rs"), Presence::Missing);
/// assert_eq!(path_presence(&repo, "unknown", "src/lib.rs"), Presence::Inconclusive);
/// ```
#[must_use]
pub fn path_presence(source: &impl SourceRepo, rev: &str, path: &str) -> Presence {
    match source.read_at(rev, path) {
        Ok(SourceEntry::Blob(_) | SourceEntry::Tree) => Presence::Present,
        Ok(SourceEntry::PathMissing | SourceEntry::Gitlink) => Presence::Missing,
        Ok(SourceEntry::RevMissing) | Err(_) => Presence::Inconclusive,
    }
}

/// Whether `rev` names a commit in this repository, read through
/// [`SourceRepo::rev_parse`].
///
/// A revision that resolves is [`Presence::Present`], one that does not is
/// [`Presence::Missing`], and a failed query is [`Presence::Inconclusive`].
/// Infallible: a failure is an answer.
///
/// # Examples
///
/// ```
/// use rdm_kernel::source::{MemorySourceRepo, Presence, commit_presence};
///
/// let sha = "a".repeat(40);
/// let repo = MemorySourceRepo::new()
///     .with_rev("main", &sha)
///     .with_failing_rev_parse("broken");
/// assert_eq!(commit_presence(&repo, &sha), Presence::Present);
/// assert_eq!(commit_presence(&repo, "deadbeef"), Presence::Missing);
/// assert_eq!(commit_presence(&repo, "broken"), Presence::Inconclusive);
/// ```
#[must_use]
pub fn commit_presence(source: &impl SourceRepo, rev: &str) -> Presence {
    match source.rev_parse(rev) {
        Ok(Some(_)) => Presence::Present,
        Ok(None) => Presence::Missing,
        Err(_) => Presence::Inconclusive,
    }
}

/// An in-memory [`SourceRepo`] for tests, with no git dependency.
///
/// Revisions, file contents and diffs are all seeded explicitly, so a test
/// can construct exactly the repository shape it needs (including ones that
/// are awkward to produce with real git, like two revisions with no merge
/// base) without spawning a process.
#[derive(Debug, Default, Clone)]
pub struct MemorySourceRepo {
    /// `rev` (as typed) → full SHA.
    revs: HashMap<String, String>,
    /// `(rev, path)` → file content at that revision.
    files: HashMap<(String, String), Vec<u8>>,
    /// `(base, head, path)` → unified diff.
    diffs: HashMap<(String, String, String), String>,
    /// What [`SourceRepo::rev_parse`] answers for `HEAD` without an explicit
    /// seed.
    head: Option<String>,
    /// `(rev, path)` → explicitly seeded object kind, for
    /// [`SourceRepo::read_at`].
    object_kinds: HashMap<(String, String), SourceObjectKind>,
    /// Which `(rev, path)` files are symlinks, their content being the path
    /// they name.
    symlinks: HashSet<(String, String)>,
    /// Commit → its parents and committer time, for
    /// [`SourceRepo::history_at`].
    commits: HashMap<String, (Vec<String>, i64)>,
    /// Revisions [`SourceRepo::rev_parse`] must fail on rather than miss.
    failing_rev_parses: HashSet<String>,
    /// Whether [`SourceRepo::rev_parse`] of `HEAD` must fail rather than
    /// answer.
    failing_head: bool,
    /// What [`SourceRepo::location`] reports.
    location: Option<String>,
    /// Revisions [`SourceRepo::read_at`] must report as
    /// [`SourceObjectLookup::RevMissing`] even though content is seeded for
    /// them — see [`Self::with_missing_rev`].
    missing_revs: HashSet<String>,
}

impl MemorySourceRepo {
    /// An empty repository: every lookup misses.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Seeds `rev` as resolving to `sha` (and `sha` to itself).
    #[must_use]
    pub fn with_rev(mut self, rev: &str, sha: &str) -> Self {
        self.revs.insert(rev.to_string(), sha.to_string());
        self.revs.insert(sha.to_string(), sha.to_string());
        self
    }

    /// Seeds `sha` as a commit on `parents`, made at the committer time `time`
    /// in seconds, for [`SourceRepo::history_at`].
    ///
    /// It resolves to itself and starts with every file of its first parent, so
    /// seed the parent and its files before. [`Self::with_file`],
    /// [`Self::with_bytes`], [`Self::with_symlink`] and [`Self::without_file`]
    /// then say what the commit changed. A parent that nothing else seeds is
    /// one the repository was cloned without.
    ///
    /// A revision seeded without this is a commit on no parent, at the time 0.
    #[must_use]
    pub fn with_commit(mut self, sha: &str, parents: &[&str], time: i64) -> Self {
        if let Some(first) = parents.first() {
            let moved = |(rev, path): &(String, String)| {
                (rev == first).then(|| (sha.to_string(), path.clone()))
            };
            let files: Vec<_> = (self.files.iter())
                .filter_map(|(key, content)| Some((moved(key)?, content.clone())))
                .collect();
            let kinds: Vec<_> = (self.object_kinds.iter())
                .filter_map(|(key, kind)| Some((moved(key)?, *kind)))
                .collect();
            let symlinks: Vec<_> = self.symlinks.iter().filter_map(moved).collect();
            self.files.extend(files);
            self.object_kinds.extend(kinds);
            self.symlinks.extend(symlinks);
        }
        let parents = parents.iter().map(ToString::to_string).collect();
        self.commits.insert(sha.to_string(), (parents, time));
        self.with_rev(sha, sha)
    }

    /// Seeds the content of `path` at `rev`.
    #[must_use]
    pub fn with_file(self, rev: &str, path: &str, content: &str) -> Self {
        self.with_bytes(rev, path, content.as_bytes())
    }

    /// Takes away what is seeded for `path` at `rev`, for a commit that deletes
    /// a file its parent has ([`Self::with_commit`]).
    #[must_use]
    pub fn without_file(mut self, rev: &str, path: &str) -> Self {
        let key = (rev.to_string(), path.to_string());
        self.files.remove(&key);
        self.object_kinds.remove(&key);
        self.symlinks.remove(&key);
        self
    }

    /// Seeds the raw content of `path` at `rev` — for a file that is not
    /// valid UTF-8, which [`Self::with_file`] cannot express.
    #[must_use]
    pub fn with_bytes(mut self, rev: &str, path: &str, content: &[u8]) -> Self {
        let key = (rev.to_string(), path.to_string());
        // The parent of a commit may have had a link there.
        self.symlinks.remove(&key);
        self.files.insert(key, content.to_vec());
        self
    }

    /// Seeds a symlink at `path`, naming `target`.
    ///
    /// Its content is `target`, as git records a symlink, so
    /// [`SourceRepo::read_at`] answers the target and [`SourceRepo::list_at`]
    /// a [`ListedKind::Symlink`].
    #[must_use]
    pub fn with_symlink(self, rev: &str, path: &str, target: &str) -> Self {
        let mut linked = self.with_file(rev, path, target);
        linked.symlinks.insert((rev.to_string(), path.to_string()));
        linked
    }

    /// Seeds the unified diff of `path` between `base` and `head`.
    #[must_use]
    pub fn with_diff(mut self, base: &str, head: &str, path: &str, diff: &str) -> Self {
        self.diffs.insert(
            (base.to_string(), head.to_string(), path.to_string()),
            diff.to_string(),
        );
        self
    }

    /// Seeds what [`SourceRepo::rev_parse`] answers for `HEAD`, unless an
    /// explicit [`Self::with_rev`]`("HEAD", …)` seed says otherwise.
    ///
    /// It does not seed `sha` as resolving to itself.
    #[must_use]
    pub fn with_head(mut self, sha: &str) -> Self {
        self.head = Some(sha.to_string());
        self
    }

    /// Makes [`SourceRepo::rev_parse`] return [`Err`] for `rev`, rather
    /// than the benign `Ok(None)` miss every other seed produces.
    ///
    /// Every `MemorySourceRepo` method is otherwise infallible, which makes
    /// the *genuine tool failure* arm of the [`SourceRepo`] contract —
    /// distinct from a miss, and the arm a caller must propagate rather than
    /// swallow — untestable without spawning real git. This is the seam.
    #[must_use]
    pub fn with_failing_rev_parse(mut self, rev: &str) -> Self {
        self.failing_rev_parses.insert(rev.to_string());
        self
    }

    /// Makes [`SourceRepo::rev_parse`] of `HEAD`, without an explicit seed,
    /// return [`Err`] rather than answering.
    ///
    /// The companion to [`Self::with_failing_rev_parse`]; see its note on
    /// why failure injection is needed at all.
    #[must_use]
    pub fn with_failing_head(mut self) -> Self {
        self.failing_head = true;
        self
    }

    /// Seeds what [`SourceRepo::location`] reports.
    ///
    /// Defaults to `None` (an in-memory repository has no filesystem
    /// identity), so a test that wants an error's *named*-location rendering
    /// opts in explicitly and a test that wants the degraded rendering simply
    /// leaves it alone.
    #[must_use]
    pub fn with_location(mut self, location: &str) -> Self {
        self.location = Some(location.to_string());
        self
    }

    /// Makes [`SourceRepo::read_at`] report `rev` as
    /// [`SourceEntry::RevMissing`], the way a real checkout that does
    /// not contain the commit does.
    ///
    /// A rev with no [`Self::with_rev`] seed is already `RevMissing`; this
    /// exists for the harder shape the tri-state branches need — a revision
    /// with seeded *content* (so a test can assert that the content is
    /// deliberately not reached) while the read reports the commit as
    /// absent. Without it, "the checkout does not have this commit" and
    /// "nothing is seeded at all" are indistinguishable.
    ///
    /// [`SourceRepo::rev_parse`] misses on it too, so the double stays
    /// coherent: a repository cannot resolve a commit it does not have.
    #[must_use]
    pub fn with_missing_rev(mut self, rev: &str) -> Self {
        self.missing_revs.insert(rev.to_string());
        self
    }

    /// Seeds the [`SourceObjectKind`] of `path` at `rev`, for
    /// [`SourceRepo::read_at`].
    ///
    /// Tests that only need a directory or submodule at a path (never its
    /// content) use this alone. A submodule's [`ListedFile::id`] is then
    /// `None`. To give it one, seed the same path with [`Self::with_file`]
    /// too: that content stands for the submodule's commit, and is its ID.
    ///
    /// Any other path seeded via [`Self::with_file`] does
    /// not need this too — [`SourceRepo::read_at`] infers
    /// [`SourceObjectKind::Blob`] for any `(rev, path)` with seeded content
    /// and no explicit kind, so the ~dozen pre-existing `with_file`-only call
    /// sites keep compiling and passing unmodified.
    #[must_use]
    pub fn with_object_kind(mut self, rev: &str, path: &str, kind: SourceObjectKind) -> Self {
        self.object_kinds
            .insert((rev.to_string(), path.to_string()), kind);
        self
    }
}

impl MemorySourceRepo {
    /// What the `HEAD` seed answers: [`Self::with_failing_head`]'s failure,
    /// else [`Self::with_head`]'s SHA.
    fn head_seed(&self) -> Result<Option<String>> {
        if self.failing_head {
            return Err(crate::error::Error::Git(
                "seeded HEAD lookup failure".to_string(),
            ));
        }
        Ok(self.head.clone())
    }

    /// What `path` names at `rev`, from the seeds: an explicitly missing rev,
    /// an explicit kind, a seeded file, or else which miss occurred.
    fn object_lookup(&self, rev: &str, path: &str) -> SourceObjectLookup {
        // An explicitly missing rev answers before anything else, so a test
        // can seed content at a revision and still express "this checkout
        // does not contain that commit".
        if self.missing_revs.contains(rev) {
            return SourceObjectLookup::RevMissing;
        }
        let key = (rev.to_string(), path.to_string());
        if let Some(kind) = self.object_kinds.get(&key) {
            return SourceObjectLookup::Kind(*kind);
        }
        // Inference fallback: any pre-existing `with_file`-only seed reads as
        // a Blob, so tests written before this method existed keep passing.
        if self.files.contains_key(&key) {
            return SourceObjectLookup::Kind(SourceObjectKind::Blob);
        }
        // Otherwise: a rev this repository knows anything about at all holds
        // nothing at this path; a rev it has never heard of is absent.
        if self.knows_rev(rev) {
            SourceObjectLookup::PathMissing
        } else {
            SourceObjectLookup::RevMissing
        }
    }

    /// Whether any seed names `rev`, and none makes it missing.
    ///
    /// Deliberately includes a rev that only appears as a
    /// `with_file`/`with_object_kind` key, so the ~dozen seeds that name a
    /// revision only through its content keep reporting a missing PATH (the
    /// pre-tri-state meaning of their `Ok(None)`) rather than silently
    /// becoming missing COMMITS.
    fn knows_rev(&self, rev: &str) -> bool {
        !self.missing_revs.contains(rev)
            && (self.revs.contains_key(rev)
                || self.files.keys().any(|(r, _)| r == rev)
                || self.object_kinds.keys().any(|(r, _)| r == rev)
                || self.diffs.keys().any(|(b, h, _)| b == rev || h == rev)
                || self.head.as_deref() == Some(rev))
    }

    /// The ID of the entry at `path`: a digest of a file's content, and for a
    /// submodule the content seeded for it, which stands for its commit.
    /// `None` for a submodule with none.
    fn seeded_id(&self, rev: &str, path: &str, kind: ListedKind) -> Option<String> {
        let content = self.files.get(&(rev.to_string(), path.to_string()));
        match kind {
            ListedKind::Gitlink => {
                content.map(|commit| String::from_utf8_lossy(commit).into_owned())
            }
            ListedKind::File | ListedKind::Symlink => {
                Some(content_id(content.map_or(&[][..], Vec::as_slice)))
            }
        }
    }

    /// What the seeds hold at `rev`: every path with its kind, in path order.
    fn seeded(&self, rev: &str) -> BTreeMap<&str, SourceObjectKind> {
        let files = self.files.keys().map(|key| (key, SourceObjectKind::Blob));
        let kinds = self.object_kinds.iter().map(|(key, kind)| (key, *kind));
        // An explicit kind answers before a seeded file, as `object_lookup`
        // reads them.
        files
            .chain(kinds)
            .filter(|((r, _), _)| r == rev)
            .map(|((_, path), kind)| (path.as_str(), kind))
            .collect()
    }

    /// Every file of the commit `id`, by its path.
    fn tree(&self, id: &str) -> Result<BTreeMap<String, ListedFile>> {
        Ok(match self.list_at(id, "")? {
            SourceListing::Files(files) => files
                .into_iter()
                .map(|file| (file.path.clone(), file))
                .collect(),
            _ => BTreeMap::new(),
        })
    }

    /// The paths at which the commit `id` differs from each of `parents`.
    fn changed(&self, id: &str, parents: &[String]) -> Result<Vec<String>> {
        let tree = self.tree(id)?;
        let parents = parents.iter().map(|parent| self.tree(parent));
        let parents = parents.collect::<Result<Vec<_>>>()?;
        let trees = std::iter::once(&tree).chain(&parents);
        let paths: BTreeSet<&String> = trees.flat_map(BTreeMap::keys).collect();
        let differs = |path: &str| {
            let here = tree.get(path);
            parents.iter().all(|parent| parent.get(path) != here)
        };
        Ok(paths
            .into_iter()
            .filter(|path| differs(path))
            .cloned()
            .collect())
    }
}

/// The ID [`MemorySourceRepo`] gives a file that holds `content`.
fn content_id(content: &[u8]) -> String {
    let digest = Sha256::digest(content);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

impl SourceRepo for MemorySourceRepo {
    fn rev_parse(&self, rev: &str) -> Result<Option<String>> {
        if self.failing_rev_parses.contains(rev) {
            return Err(crate::error::Error::Git(format!(
                "seeded rev-parse failure for '{rev}'"
            )));
        }
        // A rev seeded as absent misses here too — see `with_missing_rev`.
        if self.missing_revs.contains(rev) {
            return Ok(None);
        }
        if let Some(sha) = self.revs.get(rev) {
            return Ok(Some(sha.clone()));
        }
        if rev == "HEAD" {
            return self.head_seed();
        }
        Ok(None)
    }

    fn read_at(&self, rev: &str, path: &str) -> Result<SourceEntry> {
        Ok(match self.object_lookup(rev, path) {
            SourceObjectLookup::RevMissing => SourceEntry::RevMissing,
            SourceObjectLookup::PathMissing => SourceEntry::PathMissing,
            SourceObjectLookup::Kind(SourceObjectKind::Tree) => SourceEntry::Tree,
            SourceObjectLookup::Kind(SourceObjectKind::Gitlink) => SourceEntry::Gitlink,
            SourceObjectLookup::Kind(SourceObjectKind::Blob) => SourceEntry::Blob(
                self.files
                    .get(&(rev.to_string(), path.to_string()))
                    .cloned()
                    .unwrap_or_default(),
            ),
        })
    }

    fn list_at(&self, rev: &str, dir: &str) -> Result<SourceListing> {
        if !self.knows_rev(rev) {
            return Ok(SourceListing::RevMissing);
        }
        let Some(dir) = listing_dir(dir) else {
            return Ok(SourceListing::PathMissing);
        };
        let seeded = self.seeded(rev);
        let mut found = dir.is_empty();
        match seeded.get(dir) {
            Some(SourceObjectKind::Tree) => found = true,
            Some(SourceObjectKind::Blob | SourceObjectKind::Gitlink) => {
                return Ok(SourceListing::NotADirectory);
            }
            None => {}
        }
        let mut listed = Vec::new();
        for (path, kind) in seeded {
            let beneath = dir.is_empty()
                || path
                    .strip_prefix(dir)
                    .is_some_and(|rest| rest.starts_with('/'));
            if !beneath {
                continue;
            }
            found = true;
            let kind = match kind {
                SourceObjectKind::Tree => continue,
                SourceObjectKind::Gitlink => ListedKind::Gitlink,
                SourceObjectKind::Blob
                    if self.symlinks.contains(&(rev.to_string(), path.to_string())) =>
                {
                    ListedKind::Symlink
                }
                SourceObjectKind::Blob => ListedKind::File,
            };
            listed.push(ListedFile {
                path: path.to_string(),
                kind,
                id: self.seeded_id(rev, path, kind),
            });
        }
        Ok(if found {
            SourceListing::Files(listed)
        } else {
            SourceListing::PathMissing
        })
    }

    fn read_object(&self, id: &str) -> Result<Option<Vec<u8>>> {
        let mut files = self.files.values();
        let found = files.find(|content| content_id(content) == id);
        let missing = || crate::error::Error::Git(format!("no seeded file has the ID '{id}'"));
        found.cloned().map(Some).ok_or_else(missing)
    }

    fn unified_diff(&self, base: &str, head: &str, path: &str) -> Result<Option<String>> {
        Ok(self
            .diffs
            .get(&(base.to_string(), head.to_string(), path.to_string()))
            .cloned())
    }

    fn history_at(&self, rev: &str, days: u32) -> Result<SourceHistory> {
        let tip = self.rev_parse(rev)?.unwrap_or_else(|| rev.to_string());
        if !self.knows_rev(&tip) {
            return Ok(SourceHistory::RevMissing);
        }
        let seeded = |id: &str| self.commits.get(id).cloned().unwrap_or_default();
        let start = history_start(seeded(&tip).1, days);
        let mut found = Vec::new();
        let mut seen = HashSet::from([tip.clone()]);
        let mut open = vec![tip];
        while let Some(id) = open.pop() {
            let (parents, time) = seeded(&id);
            let cut = parents.iter().any(|parent| !self.knows_rev(parent));
            if time >= start {
                if cut {
                    return Ok(SourceHistory::Incomplete);
                }
                let paths = self.changed(&id, &parents)?;
                if !paths.is_empty() {
                    found.push((time, SourceCommit { id, paths }));
                }
            }
            // A clone that lacks one parent of a commit has none of them.
            if !cut {
                open.extend(parents.into_iter().filter(|id| seen.insert(id.clone())));
            }
        }
        found.sort_by(|(a_time, a), (b_time, b)| b_time.cmp(a_time).then(a.id.cmp(&b.id)));
        let commits = found.into_iter().map(|(_, commit)| commit);
        Ok(SourceHistory::Commits(commits.collect()))
    }

    fn location(&self) -> Option<String> {
        self.location.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHA: &str = "1111111111111111111111111111111111111111";

    #[test]
    fn memory_read_at_reports_seeded_blobs_trees_gitlinks_and_both_misses() {
        let repo = MemorySourceRepo::new()
            .with_rev("main", SHA)
            .with_file(SHA, "src/lib.rs", "fn main() {}\n")
            .with_object_kind(SHA, "src", SourceObjectKind::Tree)
            .with_object_kind(SHA, "vendor/lib", SourceObjectKind::Gitlink)
            .with_object_kind(SHA, "kind-only", SourceObjectKind::Blob)
            .with_missing_rev("gone");
        assert_eq!(
            repo.read_at(SHA, "src/lib.rs").unwrap(),
            SourceEntry::Blob(b"fn main() {}\n".to_vec())
        );
        assert_eq!(repo.read_at(SHA, "src").unwrap(), SourceEntry::Tree);
        assert_eq!(
            repo.read_at(SHA, "vendor/lib").unwrap(),
            SourceEntry::Gitlink
        );
        assert_eq!(
            repo.read_at(SHA, "kind-only").unwrap(),
            SourceEntry::Blob(Vec::new())
        );
        assert_eq!(
            repo.read_at(SHA, "nope.rs").unwrap(),
            SourceEntry::PathMissing
        );
        assert_eq!(
            repo.read_at("unknown", "src/lib.rs").unwrap(),
            SourceEntry::RevMissing
        );
        assert_eq!(
            repo.read_at("gone", "src/lib.rs").unwrap(),
            SourceEntry::RevMissing
        );
        for (path, lookup) in [
            (
                "src/lib.rs",
                SourceObjectLookup::Kind(SourceObjectKind::Blob),
            ),
            ("src", SourceObjectLookup::Kind(SourceObjectKind::Tree)),
            (
                "vendor/lib",
                SourceObjectLookup::Kind(SourceObjectKind::Gitlink),
            ),
            ("nope.rs", SourceObjectLookup::PathMissing),
        ] {
            assert_eq!(repo.read_at(SHA, path).unwrap().lookup(), lookup, "{path}");
        }
    }

    #[test]
    fn memory_list_at_agrees_with_read_at_about_misses_and_kinds() {
        let repo = MemorySourceRepo::new()
            .with_rev("main", SHA)
            .with_file(SHA, "src/lib.rs", "fn main() {}\n")
            .with_file(SHA, "src-gen/out.rs", "\n")
            .with_symlink(SHA, "src/link.rs", "lib.rs")
            .with_object_kind(SHA, "src", SourceObjectKind::Tree)
            .with_object_kind(SHA, "empty", SourceObjectKind::Tree)
            .with_object_kind(SHA, "src/vendor", SourceObjectKind::Gitlink)
            .with_missing_rev("gone")
            .with_file("gone", "src/lib.rs", "unreachable\n");
        let file = |path: &str, kind| ListedFile {
            path: path.to_string(),
            kind,
            id: repo.seeded_id(SHA, path, kind),
        };
        let src = vec![
            file("src/lib.rs", ListedKind::File),
            file("src/link.rs", ListedKind::Symlink),
            file("src/vendor", ListedKind::Gitlink),
        ];
        for dir in ["src", "src/"] {
            assert_eq!(
                repo.list_at(SHA, dir).unwrap(),
                SourceListing::Files(src.clone())
            );
        }
        let mut all = vec![file("src-gen/out.rs", ListedKind::File)];
        all.extend(src);
        assert_eq!(repo.list_at(SHA, "").unwrap(), SourceListing::Files(all));
        assert_eq!(
            repo.list_at(SHA, "empty").unwrap(),
            SourceListing::Files(Vec::new())
        );
        // A link reads as the path it names.
        assert_eq!(
            repo.read_at(SHA, "src/link.rs").unwrap(),
            SourceEntry::Blob(b"lib.rs".to_vec())
        );
        // Whatever `read_at` says is not a directory, or not there, the
        // listing says too.
        for (rev, path) in [
            (SHA, "src/lib.rs"),
            (SHA, "src/link.rs"),
            (SHA, "src/vendor"),
            (SHA, "src/vendor/inside.rs"),
            (SHA, "nope"),
            ("unknown", "src"),
            ("gone", "src"),
        ] {
            let listing = match repo.read_at(rev, path).unwrap() {
                SourceEntry::RevMissing => SourceListing::RevMissing,
                SourceEntry::PathMissing => SourceListing::PathMissing,
                SourceEntry::Blob(_) | SourceEntry::Gitlink => SourceListing::NotADirectory,
                SourceEntry::Tree => unreachable!("{path} is no directory"),
            };
            assert_eq!(repo.list_at(rev, path).unwrap(), listing, "{rev}:{path}");
        }
    }

    #[test]
    fn memory_list_at_gives_equal_content_one_id_and_other_content_another() {
        let old = "2222222222222222222222222222222222222222";
        let mut repo = MemorySourceRepo::new();
        for (rev, b, link, commit) in [(old, "b\n", "a", "c1"), (SHA, "changed\n", "b", "c2")] {
            repo = repo
                .with_file(rev, "a", "same\n")
                .with_file(rev, "b", b)
                .with_file(rev, "copy", "same\n")
                .with_symlink(rev, "link", link)
                .with_file(rev, "sub", commit)
                .with_object_kind(rev, "sub", SourceObjectKind::Gitlink)
                .with_object_kind(rev, "unknown", SourceObjectKind::Gitlink);
        }
        let ids = |rev: &str| {
            let SourceListing::Files(files) = repo.list_at(rev, "").unwrap() else {
                panic!("{rev} is listed");
            };
            files
                .into_iter()
                .map(|file| (file.path, file.id))
                .collect::<HashMap<_, _>>()
        };
        let (before, after) = (ids(old), ids(SHA));
        assert_eq!(before["a"], before["copy"]);
        assert_eq!(before["a"], after["a"]);
        for path in ["b", "link", "sub"] {
            assert!(before[path].is_some() && after[path].is_some(), "{path}");
            assert_ne!(before[path], after[path], "{path}");
        }
        assert_eq!(after["sub"].as_deref(), Some("c2"));
        assert_eq!(after["unknown"], None);
    }

    #[test]
    fn memory_read_object_answers_the_content_a_listed_id_names() {
        let repo = MemorySourceRepo::new()
            .with_bytes(SHA, "bytes", &[0x00, 0xff])
            .with_file(SHA, "empty", "")
            .with_symlink(SHA, "link", "bytes");
        let SourceListing::Files(files) = repo.list_at(SHA, "").unwrap() else {
            panic!("{SHA} is listed");
        };
        assert_eq!(files.len(), 3);
        for file in files {
            let content = repo.read_object(&file.id.unwrap()).unwrap();
            assert_eq!(
                content.map(SourceEntry::Blob),
                Some(repo.read_at(SHA, &file.path).unwrap()),
                "{}",
                file.path
            );
        }
        assert!(repo.read_object("c1").is_err());
        assert_eq!(Located.read_object("c1").unwrap(), None);
    }

    /// What [`MemorySourceRepo`] says of a history, `<id>: <paths>` for each
    /// commit.
    fn history(repo: &MemorySourceRepo, rev: &str, days: u32) -> Vec<String> {
        match repo.history_at(rev, days).unwrap() {
            SourceHistory::Commits(commits) => commits
                .into_iter()
                .map(|commit| format!("{}: {}", commit.id, commit.paths.join(" ")))
                .collect(),
            miss => vec![format!("{miss:?}")],
        }
    }

    #[test]
    fn memory_history_is_what_the_seeded_trees_say() {
        let repo = MemorySourceRepo::new()
            .with_commit("a", &[], 0)
            .with_file("a", "kept", "1\n")
            .with_file("a", "gone", "1\n")
            .with_symlink("a", "link", "kept")
            .with_commit("b", &["a"], 0)
            .without_file("b", "gone")
            // The same content, no longer as a link.
            .with_file("b", "link", "kept")
            .with_bytes("b", "new", &[0])
            .with_rev("main", "b");
        assert_eq!(
            history(&repo, "main", 1),
            ["a: gone kept link", "b: gone link new"]
        );
        assert_eq!(history(&repo, "a", 1), ["a: gone kept link"]);
        assert_eq!(history(&repo, "nowhere", 1), ["RevMissing"]);
        assert!(
            repo.with_failing_rev_parse("main")
                .history_at("main", 1)
                .is_err()
        );
    }

    #[test]
    fn a_memory_revision_seeded_without_a_commit_is_a_first_commit() {
        let repo = MemorySourceRepo::new()
            .with_rev("main", SHA)
            .with_file(SHA, "a.txt", "one\n")
            .with_missing_rev("gone");
        let all = [format!("{SHA}: a.txt")];
        assert_eq!(history(&repo, "main", 1), all);
        assert_eq!(history(&repo, SHA, 1), all);
        assert_eq!(history(&repo, "gone", 1), ["RevMissing"]);
        assert_eq!(history(&repo.with_head(SHA), "HEAD", 1), all);
    }

    #[test]
    fn memory_read_at_keeps_non_utf8_bytes() {
        let repo =
            MemorySourceRepo::new()
                .with_rev("main", SHA)
                .with_bytes(SHA, "bin.dat", &[0x00, 0xff]);
        assert_eq!(
            repo.read_at(SHA, "bin.dat").unwrap(),
            SourceEntry::Blob(vec![0x00, 0xff])
        );
        assert_eq!(path_presence(&repo, SHA, "bin.dat"), Presence::Present);
    }

    #[test]
    fn memory_rev_parse_head_answers_the_head_seed_and_its_failure() {
        let other = "2".repeat(40);
        let repo = MemorySourceRepo::new().with_head(SHA);
        assert_eq!(repo.rev_parse("HEAD").unwrap(), Some(SHA.to_string()));
        // The head seed does not make its own SHA resolve.
        assert_eq!(repo.rev_parse(SHA).unwrap(), None);
        let explicit = MemorySourceRepo::new()
            .with_head(SHA)
            .with_rev("HEAD", &other);
        assert_eq!(explicit.rev_parse("HEAD").unwrap(), Some(other));
        assert_eq!(MemorySourceRepo::new().rev_parse("HEAD").unwrap(), None);
        assert!(
            MemorySourceRepo::new()
                .with_head(SHA)
                .with_failing_head()
                .rev_parse("HEAD")
                .is_err()
        );
    }

    /// A [`SourceRepo`] whose every read fails — the "repository could not be
    /// queried" arm.
    struct Broken;

    impl SourceRepo for Broken {
        fn rev_parse(&self, _: &str) -> Result<Option<String>> {
            Err(crate::error::Error::Git("broken".to_string()))
        }
        fn read_at(&self, _: &str, _: &str) -> Result<SourceEntry> {
            Err(crate::error::Error::Git("broken".to_string()))
        }
        fn list_at(&self, _: &str, _: &str) -> Result<SourceListing> {
            Err(crate::error::Error::Git("broken".to_string()))
        }
        fn unified_diff(&self, _: &str, _: &str, _: &str) -> Result<Option<String>> {
            Err(crate::error::Error::Git("broken".to_string()))
        }
        fn history_at(&self, _: &str, _: u32) -> Result<SourceHistory> {
            Err(crate::error::Error::Git("broken".to_string()))
        }
    }

    /// A [`SourceRepo`] that names where it was read from.
    struct Located;

    impl SourceRepo for Located {
        fn rev_parse(&self, rev: &str) -> Result<Option<String>> {
            Ok((rev == "main").then(|| SHA.to_string()))
        }
        fn read_at(&self, _: &str, _: &str) -> Result<SourceEntry> {
            Ok(SourceEntry::PathMissing)
        }
        fn list_at(&self, _: &str, _: &str) -> Result<SourceListing> {
            Ok(SourceListing::PathMissing)
        }
        fn unified_diff(&self, _: &str, _: &str, _: &str) -> Result<Option<String>> {
            Ok(None)
        }
        fn history_at(&self, _: &str, _: u32) -> Result<SourceHistory> {
            Ok(SourceHistory::Commits(Vec::new()))
        }
        fn location(&self) -> Option<String> {
            Some("/srv/source".to_string())
        }
    }

    #[test]
    fn a_dyn_source_repo_reference_answers_as_the_repository_it_names() {
        fn answers(repo: &impl SourceRepo) -> (Option<String>, Option<String>) {
            (repo.location(), repo.rev_parse("main").unwrap())
        }
        fn object(repo: &impl SourceRepo, id: &str) -> Option<Vec<u8>> {
            repo.read_object(id).unwrap()
        }
        let repo: &dyn SourceRepo = &Located;
        assert_eq!(
            answers(&repo),
            (Some("/srv/source".to_string()), Some(SHA.to_string()))
        );
        let seeded = MemorySourceRepo::new().with_file(SHA, "a", "one\n");
        let repo: &dyn SourceRepo = &seeded;
        assert_eq!(
            object(&repo, &content_id(b"one\n")),
            Some(b"one\n".to_vec())
        );
    }

    #[test]
    fn path_presence_maps_every_entry_and_failure() {
        let repo = MemorySourceRepo::new()
            .with_rev("main", SHA)
            .with_file(SHA, "src/lib.rs", "x\n")
            .with_bytes(SHA, "bin.dat", &[0xff])
            .with_object_kind(SHA, "src", SourceObjectKind::Tree)
            .with_object_kind(SHA, "vendor/lib", SourceObjectKind::Gitlink);
        for (rev, path, presence) in [
            (SHA, "src/lib.rs", Presence::Present),
            (SHA, "bin.dat", Presence::Present),
            (SHA, "src", Presence::Present),
            (SHA, "vendor/lib", Presence::Missing),
            (SHA, "nope.rs", Presence::Missing),
            ("unknown", "src/lib.rs", Presence::Inconclusive),
        ] {
            assert_eq!(path_presence(&repo, rev, path), presence, "{rev}:{path}");
        }
        assert_eq!(
            path_presence(&Broken, SHA, "src/lib.rs"),
            Presence::Inconclusive
        );
    }

    #[test]
    fn commit_presence_maps_resolve_miss_and_failure() {
        let repo = MemorySourceRepo::new()
            .with_rev("main", SHA)
            .with_failing_rev_parse("broken");
        assert_eq!(commit_presence(&repo, SHA), Presence::Present);
        assert_eq!(commit_presence(&repo, "main"), Presence::Present);
        assert_eq!(commit_presence(&repo, "deadbeef"), Presence::Missing);
        assert_eq!(commit_presence(&repo, "broken"), Presence::Inconclusive);
        assert_eq!(commit_presence(&Broken, SHA), Presence::Inconclusive);
    }

    /// AC 3: code links resolve against the in-memory port, with no git
    /// repository anywhere.
    #[test]
    fn code_links_resolve_against_the_memory_port_without_git() {
        let topic = "2".repeat(40);
        // The double answers a read for the revision as it is spelled, so
        // the content is seeded under the names the links use.
        let repo = MemorySourceRepo::new()
            .with_rev("main", SHA)
            .with_rev("topic", &topic)
            .with_file("main", "src/lib.rs", "fn main() {}\n")
            .with_file("main", "gone.rs", "gone\n")
            .with_file("topic", "src/lib.rs", "fn main() { changed }\n")
            .with_object_kind("main", "src", SourceObjectKind::Tree)
            .with_object_kind("main", "vendor/lib", SourceObjectKind::Gitlink);
        let default_rev = "main";
        // `rdm:src/…` and `rdm:src@…` name no kind, so a registry with none
        // parses them.
        let registry = crate::kind::KindRegistry::new();
        for (uri, presence) in [
            ("rdm:src/src/lib.rs", Presence::Present),
            ("rdm:src/src/lib.rs@topic#L1", Presence::Present),
            ("rdm:src/src@main", Presence::Present),
            ("rdm:src/vendor/lib", Presence::Missing),
            ("rdm:src/gone.rs@topic", Presence::Missing),
            ("rdm:src/never.rs", Presence::Missing),
            (
                "rdm:src/src/lib.rs@0000000000000000000000000000000000000000",
                Presence::Inconclusive,
            ),
            (&format!("rdm:src@{SHA}"), Presence::Present),
            (&format!("rdm:src@{topic}"), Presence::Present),
            ("rdm:src@deadbeefdeadbeefdeadbeef", Presence::Missing),
        ] {
            let answer = match crate::link::parse_in(&registry, uri).unwrap() {
                crate::link::Link::Code { path, rev, .. } => {
                    path_presence(&repo, rev.as_deref().unwrap_or(default_rev), &path)
                }
                crate::link::Link::Commit { rev } => commit_presence(&repo, &rev),
                crate::link::Link::Doc(_) | crate::link::Link::Part { .. } => {
                    unreachable!("{uri} is a source link")
                }
            };
            assert_eq!(answer, presence, "{uri}");
        }
    }
}
