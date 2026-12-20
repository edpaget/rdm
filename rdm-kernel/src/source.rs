//! The read-only **source repository** port.
//!
//! Read-only access to a source repository: resolve a revision, read what a
//! path holds at a revision, diff a path between two revisions. The port is
//! [`SourceRepo`]; [`SourceEntry`] is what one read answers, and
//! [`path_presence`]/[`commit_presence`] answer whether a path or a commit is
//! there at all, through the port.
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
//! [`ChangeSource`] answers history questions (merge base, current branch),
//! and [`WorktreeRepo`] answers questions about the linked worktrees a
//! repository has registered and the checkouts they hold.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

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

/// A read-only view of a git-like source repository: resolve a revision
/// ([`Self::rev_parse`]), read what a path holds at a revision
/// ([`Self::read_at`]), and diff a path between two revisions
/// ([`Self::unified_diff`]).
///
/// Every method distinguishes a *benign* miss — an unknown revision, a path
/// absent at that revision — from a genuine failure: the miss is `Ok(None)`
/// (or, for [`Self::read_at`], whichever [`SourceEntry`] miss occurred), and
/// [`Err`] is reserved for a genuine tool failure (git missing, the path not
/// being a repository) or unsafe revision input.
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
    /// for option-shaped input, before any subprocess.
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
    /// [`crate::error::Error::InvalidRevisionInput`] for option-shaped
    /// input, before any subprocess.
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

    /// A zero-context unified diff of `path` between `base` and `head`.
    ///
    /// `Ok(None)` means the change does not touch `path` at all, which is
    /// distinct from `Ok(Some(""))`.
    ///
    /// # Errors
    ///
    /// Returns an error when the repository cannot be queried at all.
    /// Also returns [`crate::error::Error::InvalidRevisionInput`]
    /// for option-shaped input, before any subprocess.
    fn unified_diff(&self, base: &str, head: &str, path: &str) -> Result<Option<String>>;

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

    fn unified_diff(&self, base: &str, head: &str, path: &str) -> Result<Option<String>> {
        (**self).unified_diff(base, head, path)
    }

    fn location(&self) -> Option<String> {
        (**self).location()
    }
}

/// The history extension of the source port: two read-only queries that
/// resolving a revision, reading a path and diffing a path cannot answer.
///
/// - [`Self::merge_base`] is the best common ancestor of two revisions —
///   the default base of a range, and the proof that one revision descends
///   from another (the merge base of an ancestor and its descendant is the
///   ancestor).
/// - [`Self::current_branch`] is the name `HEAD` points at, whatever
///   revision was given. A revision resolves to a SHA, not to a branch name,
///   and on an unborn orphan branch the name exists while `HEAD` does not
///   resolve.
///
/// They live on their own trait rather than on [`SourceRepo`] so the base
/// port stays the three operations every source reader needs; only a
/// consumer that needs history bounds on this one. Like the port, both
/// queries take `&self` and return data: neither writes.
pub trait ChangeSource: SourceRepo {
    /// The best common ancestor of `a` and `b`, as a full commit SHA, or
    /// `None` when the two histories share none.
    ///
    /// # Errors
    ///
    /// Returns an error when the repository cannot be queried at all.
    /// Also returns [`crate::error::Error::InvalidRevisionInput`] for
    /// option-shaped input, before any subprocess.
    fn merge_base(&self, a: &str, b: &str) -> Result<Option<String>>;

    /// The currently checked-out branch name, or `None` on a detached HEAD.
    ///
    /// # Errors
    ///
    /// Returns an error when the repository cannot be queried at all.
    fn current_branch(&self) -> Result<Option<String>>;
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
    /// `base` and `head`.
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

    /// Seeds the content of `path` at `rev`.
    #[must_use]
    pub fn with_file(mut self, rev: &str, path: &str, content: &str) -> Self {
        self.files.insert(
            (rev.to_string(), path.to_string()),
            content.as_bytes().to_vec(),
        );
        self
    }

    /// Seeds the raw content of `path` at `rev` — for a file that is not
    /// valid UTF-8, which [`Self::with_file`] cannot express.
    #[must_use]
    pub fn with_bytes(mut self, rev: &str, path: &str, content: &[u8]) -> Self {
        self.files
            .insert((rev.to_string(), path.to_string()), content.to_vec());
        self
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
    /// content) use this alone. A path seeded via [`Self::with_file`] does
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
        // nothing at this path; a rev it has never heard of is absent. "Knows
        // anything about" deliberately includes a rev that only appears as a
        // `with_file`/`with_object_kind` key, so the ~dozen seeds that name a
        // revision only through its content keep reporting a missing PATH
        // (the pre-tri-state meaning of their `Ok(None)`) rather than
        // silently becoming missing COMMITS.
        let rev_known = self.revs.contains_key(rev)
            || self.files.keys().any(|(r, _)| r == rev)
            || self.object_kinds.keys().any(|(r, _)| r == rev)
            || self.diffs.keys().any(|(b, h, _)| b == rev || h == rev)
            || self.head.as_deref() == Some(rev);
        if rev_known {
            SourceObjectLookup::PathMissing
        } else {
            SourceObjectLookup::RevMissing
        }
    }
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

    fn unified_diff(&self, base: &str, head: &str, path: &str) -> Result<Option<String>> {
        Ok(self
            .diffs
            .get(&(base.to_string(), head.to_string(), path.to_string()))
            .cloned())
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
        fn unified_diff(&self, _: &str, _: &str, _: &str) -> Result<Option<String>> {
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
        fn unified_diff(&self, _: &str, _: &str, _: &str) -> Result<Option<String>> {
            Ok(None)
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
        let repo: &dyn SourceRepo = &Located;
        assert_eq!(
            answers(&repo),
            (Some("/srv/source".to_string()), Some(SHA.to_string()))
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
