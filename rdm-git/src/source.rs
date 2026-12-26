//! [`GitSourceRepo`]: the git-backed implementation of the kernel's
//! read-only [`SourceRepo`] port, and of its extension [`ChangeSource`].
//!
//! [`SourceRepo::rev_parse`] and [`SourceRepo::read_at`] are answered in this
//! process with `gix`, so their cost does not include starting `git`. For a
//! revision that covers a full hash, a ref name and a short hash; `git`
//! resolves every other expression (`HEAD~1`, `main@{yesterday}`,
//! `HEAD^{/text}`), because `gix` answers some of them differently. They also
//! fall back to `git` where `gix` cannot answer: a commit or another object it
//! does not find, which `git` may fetch in a partial clone; and a repository
//! it cannot open, such as one with SHA-256 object names. What `read_at` finds
//! is kept for the life of the instance (`ReadCache`).
//!
//! Everything else spawns `git`, and every spawn uses a **read-only**
//! subcommand — `rev-parse`, `rev-list`, `merge-base`, `ls-tree`, `cat-file`,
//! `diff`, or `diff-tree` — but that list is only the starting point. Revision operands are rejected if
//! option-shaped, command-specific option boundaries prevent reinterpretation,
//! and file/diff reads resolve operands to commits before constructing
//! object/range expressions.

use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::process::Output;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use gix::objs::Kind;
use gix::objs::tree::EntryKind;
use rdm_kernel::error::{Error, Result};
use rdm_kernel::source::{
    ChangeSource, ListedFile, ListedKind, SourceCommit, SourceEntry, SourceHistory, SourceListing,
    SourceObjectKind, SourceRepo, history_start, listing_dir,
};

use crate::{run_git_at, run_git_split};

/// How much one [`GitSourceRepo`] keeps in its [`ReadCache`], file content and
/// the paths it was read by.
const READ_CACHE_BYTES: usize = 64 * 1024 * 1024;

/// A source repository rooted at a filesystem path, read through `gix` and
/// `git`.
///
/// Clones share the opened repository and the entries already read.
#[derive(Debug, Clone)]
pub struct GitSourceRepo {
    root: PathBuf,
    /// The repository containing `root`, opened by the first read that needs
    /// it. A failed open is not remembered.
    opened: Arc<OnceLock<gix::ThreadSafeRepository>>,
    read: Arc<Mutex<ReadCache>>,
}

impl GitSourceRepo {
    /// Wraps the repository containing `root`.
    ///
    /// No validation happens here — a path that is not inside a git
    /// repository surfaces as an [`Error::Git`] from the first call.
    #[must_use]
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self::with_read_cache(root, READ_CACHE_BYTES)
    }

    /// [`Self::new`], keeping at most `limit` bytes of file content.
    fn with_read_cache(root: impl Into<PathBuf>, limit: usize) -> Self {
        Self {
            root: root.into(),
            opened: Arc::default(),
            read: Arc::new(Mutex::new(ReadCache::new(limit))),
        }
    }

    /// The filesystem path this repository is rooted at.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The repository containing `root`, opened with `gix`.
    ///
    /// Discovery ignores `GIT_DIR`, and denying `git_prefix` makes `gix`
    /// ignore `GIT_WORK_TREE` and `GIT_INDEX_FILE` too, as the `git`
    /// processes this crate starts do.
    fn open(&self) -> Result<gix::Repository> {
        if let Some(repo) = self.opened.get() {
            return Ok(repo.to_thread_local());
        }
        let discovery = gix::discover::upwards::Options {
            match_ceiling_dir_or_error: false,
            ..Default::default()
        }
        .apply_environment();
        let mut permissions = gix::open::Permissions::all();
        permissions.env.git_prefix = gix::sec::Permission::Deny;
        let options = gix::open::Options::default().permissions(permissions);
        // The same options whoever owns the repository, in place of gix's
        // defaults for each trust level.
        let repo = gix::ThreadSafeRepository::discover_opts(&self.root, discovery, |_, _| options)
            .map_err(|e| Error::Git(crate::gix_error_text(&e)))?;
        Ok(self.opened.get_or_init(|| repo).to_thread_local())
    }

    /// What this repository has read, locked. The lock is held to look up and
    /// to insert, never across a read.
    fn cache(&self) -> MutexGuard<'_, ReadCache> {
        self.read.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Resolves `rev` with one `git rev-parse`, for what `gix` cannot answer.
    fn rev_parse_with_git(&self, rev: &str) -> Result<Option<String>> {
        Ok(run_ok(&self.root, &rev_parse_argv(rev))?
            .and_then(single_line)
            .filter(|sha| is_full_hash(sha)))
    }

    /// The commit the full hash `hash` names, itself or as an annotated tag.
    ///
    /// Only the object is looked up. A ref may have any 40 digits as its name,
    /// and must not stand in for a commit that is not here.
    fn resolve_hash(&self, repo: &gix::Repository, hash: &str) -> Result<Option<String>> {
        let commit = gix::ObjectId::from_hex(hash.as_bytes())
            .ok()
            .and_then(|id| commit_named(repo, id));
        // In a partial clone `git` fetches the commit a full hash names, as it
        // does no abbreviation or name.
        if commit.is_some() || !is_partial_clone(repo) || self.cache().unfetched.contains(hash) {
            return Ok(commit);
        }
        let commit = self.rev_parse_with_git(hash)?;
        if commit.is_none() {
            self.cache().unfetched.insert(hash.to_string());
        }
        Ok(commit)
    }

    /// The commit `name`, a ref name or a short hash, names.
    ///
    /// The steps are `git`'s, in its order: a ref, what `git describe` prints,
    /// a short hash. `gix`'s own parser tries the ref last. Whatever is not
    /// plainly found or plainly absent is left to `git`.
    fn resolve_name(&self, repo: &gix::Repository, name: &str) -> Result<Option<String>> {
        let full = name.starts_with("refs/");
        // `git` first looks for a file of that name beside `HEAD`, which is
        // how `ORIG_HEAD` resolves, and `head` where case is ignored. `gix`
        // finds more in another worktree than `git` does.
        if (name != "HEAD" && !full && repo.git_dir().join(name).is_file())
            || name.starts_with("main-worktree/")
            || name.starts_with("worktrees/")
        {
            return self.rev_parse_with_git(name);
        }
        let id = match repo.try_find_reference(name) {
            Ok(Some(mut found)) => found.follow_to_object().ok().map(gix::Id::detach),
            // `refs/x` may still be the branch `refs/heads/refs/x`, which
            // `gix` does not look for.
            Ok(None) if full || is_described(name) => None,
            Ok(None) => {
                let Ok(prefix) = gix::hash::Prefix::from_hex(name) else {
                    return Ok(None);
                };
                match repo.objects.lookup_prefix(prefix, None) {
                    Ok(Some(Ok(id))) => Some(id),
                    Ok(None) => return Ok(None),
                    // Several objects fit; one of them may be the only commit.
                    Ok(Some(Err(()))) | Err(_) => None,
                }
            }
            Err(_) => None,
        };
        match id.and_then(|id| commit_named(repo, id)) {
            Some(commit) => Ok(Some(commit)),
            None => self.rev_parse_with_git(name),
        }
    }

    /// The content of the object `id`, which is of kind `kind`.
    ///
    /// An object `gix` does not find is asked of `git` once: in a partial
    /// clone `git` fetches it, and from then on it is here for `gix` to find.
    fn object(&self, repo: &gix::Repository, id: gix::ObjectId, kind: Kind) -> Result<Vec<u8>> {
        match repo.try_find_object(id) {
            Ok(Some(object)) if object.kind == kind => Ok(object.detach().data),
            _ => run_or_fail(&self.root, &cat_file_argv(kind, &id.to_string())),
        }
    }

    /// The content of the object the full hash `id` names, which is of kind
    /// `kind`, also where `gix` cannot open the repository.
    fn object_named(&self, id: &str, kind: Kind) -> Result<Vec<u8>> {
        match self.open() {
            Ok(repo) => {
                let id = gix::ObjectId::from_hex(id.as_bytes())
                    .map_err(|e| Error::Git(format!("unreadable object ID {id}: {e}")))?;
                self.object(&repo, id, kind)
            }
            Err(opening) => run_or_fail(&self.root, &cat_file_argv(kind, id))
                .map_err(|e| after_failed_open(e, &opening)),
        }
    }

    /// Whether the commit `id`, a full hash, was made on another one, whatever
    /// of that this repository holds.
    ///
    /// In a shallow clone `git rev-list` prints a commit whose parents were
    /// left out as it prints one that has none. The object still names them.
    fn has_a_parent(&self, id: &str) -> Result<bool> {
        let commit = self.object_named(id, Kind::Commit)?;
        // The first line names the tree, the next ones the parents.
        let second = commit.split(|byte| *byte == b'\n').nth(1);
        Ok(second.is_some_and(|line| line.starts_with(b"parent ")))
    }

    /// What `path` holds in the tree of `commit`, a full commit hash.
    fn entry_at(&self, repo: &gix::Repository, commit: &str, path: &str) -> Result<SourceEntry> {
        let commit = gix::ObjectId::from_hex(commit.as_bytes())
            .map_err(|e| Error::Git(format!("unreadable commit id {commit}: {e}")))?;
        let Some(TreePath { names, directory }) = tree_path(path, || self.position(repo))? else {
            return Ok(SourceEntry::PathMissing);
        };
        let hash = repo.object_hash();
        let unreadable = |what: &str, id, e: &gix::Error| {
            Error::Git(format!(
                "unreadable {what} {id}: {}",
                crate::gix_error_text(e)
            ))
        };

        let content = self.object(repo, commit, Kind::Commit)?;
        let mut id = gix::objs::CommitRefIter::from_bytes(&content, hash)
            .tree_id()
            .map_err(|e| unreadable("commit", commit, &e))?;
        let mut kind = EntryKind::Tree;
        for name in &names {
            // Nothing is below a file, a symlink or a submodule.
            if kind != EntryKind::Tree {
                return Ok(SourceEntry::PathMissing);
            }
            let tree = self.object(repo, id, Kind::Tree)?;
            let mut found = None;
            for entry in gix::objs::TreeRefIter::from_bytes(&tree, hash) {
                let entry = entry.map_err(|e| unreadable("tree", id, &e))?;
                if entry.filename == name.as_str() {
                    found = Some((entry.oid.to_owned(), entry.mode.kind()));
                    break;
                }
            }
            let Some(entry) = found else {
                return Ok(SourceEntry::PathMissing);
            };
            (id, kind) = entry;
        }
        Ok(match kind {
            EntryKind::Tree => SourceEntry::Tree,
            _ if directory => SourceEntry::PathMissing,
            EntryKind::Commit => SourceEntry::Gitlink,
            EntryKind::Blob | EntryKind::BlobExecutable | EntryKind::Link => {
                SourceEntry::Blob(self.object(repo, id, Kind::Blob)?)
            }
        })
    }

    /// [`Self::entry_at`] with `git`, for a repository `gix` cannot open.
    fn entry_at_with_git(&self, commit: &str, path: &str) -> Result<SourceEntry> {
        let Some(TreePath { names, directory }) = tree_path(path, || self.position_with_git())?
        else {
            return Ok(SourceEntry::PathMissing);
        };
        if names.is_empty() {
            return Ok(SourceEntry::Tree);
        }
        // `ls-tree` would normalise these names, which no tree holds.
        if names
            .iter()
            .any(|name| matches!(name.as_str(), "" | "." | ".."))
        {
            return Ok(SourceEntry::PathMissing);
        }
        // `literal`, so that a leading `:` is part of the name.
        let argv = ls_tree_kind_argv(commit, &format!(":(literal){}", names.join("/")));
        let Some((kind, id)) = parse_ls_tree_entry(&run_or_fail(&self.root, &argv)?) else {
            return Ok(SourceEntry::PathMissing);
        };
        Ok(match kind {
            SourceObjectKind::Tree => SourceEntry::Tree,
            _ if directory => SourceEntry::PathMissing,
            SourceObjectKind::Gitlink => SourceEntry::Gitlink,
            SourceObjectKind::Blob => {
                SourceEntry::Blob(run_or_fail(&self.root, &cat_file_argv(Kind::Blob, &id))?)
            }
        })
    }

    /// Where the root is inside the work tree, or `None` when it is not
    /// inside one.
    fn position(&self, repo: &gix::Repository) -> Result<Option<Vec<String>>> {
        let Some(work_tree) = repo.workdir() else {
            return Ok(None);
        };
        let canonical = |path: &Path| {
            path.canonicalize()
                .map_err(|e| Error::Git(format!("failed to resolve {}: {e}", path.display())))
        };
        let root = canonical(&self.root)?;
        if root.starts_with(canonical(repo.git_dir())?) {
            return Ok(None);
        }
        let Ok(inside) = root.strip_prefix(canonical(work_tree)?) else {
            return Ok(None);
        };
        Ok(inside
            .components()
            .map(|component| match component {
                Component::Normal(name) => name.to_str().map(str::to_string),
                _ => None,
            })
            .collect())
    }

    /// [`Self::position`] with `git`, for a repository `gix` cannot open.
    fn position_with_git(&self) -> Result<Option<Vec<String>>> {
        let printed = run_or_fail(&self.root, &position_argv())?;
        Ok(std::str::from_utf8(&printed)
            .ok()
            .and_then(|printed| printed.strip_prefix("true\n"))
            .map(|prefix| {
                let prefix = prefix.strip_suffix('\n').unwrap_or(prefix);
                prefix.split_terminator('/').map(str::to_string).collect()
            }))
    }
}

/// `error`, a failure of the `git` started because opening the repository
/// failed with `opening`, naming both.
fn after_failed_open(error: Error, opening: &Error) -> Error {
    match (error, opening) {
        (Error::Git(error), Error::Git(opening)) => Error::Git(format!(
            "{error} (git was started because rdm could not open the repository itself: {opening})"
        )),
        (error, _) => error,
    }
}

/// The commit `id` names, itself or as an annotated tag, or `None` when it
/// names another object or the commit is not here.
fn commit_named(repo: &gix::Repository, id: gix::ObjectId) -> Option<String> {
    let mut object = repo.try_find_object(id).ok()??;
    // `gix`'s own peeling panics on a tag it cannot read.
    while object.kind == Kind::Tag {
        let target = object.to_tag_ref_iter().target_id().ok()?;
        object = repo.try_find_object(target).ok()??;
    }
    (object.kind == Kind::Commit).then(|| object.id.to_string())
}

/// Whether `git` fetches a missing object of `repo` from a remote.
fn is_partial_clone(repo: &gix::Repository) -> bool {
    let config = repo.config_snapshot();
    config.string("extensions.partialClone").is_some()
        || repo
            .remote_names()
            .iter()
            .any(|name| config.boolean(format!("remote.{name}.promisor").as_str()) == Some(true))
}

/// A path as the tree entries to walk.
struct TreePath {
    /// The entry names from the top of the tree; none names the top itself.
    names: Vec<String>,
    /// Whether the spelling requires a directory, as a trailing `/` does.
    directory: bool,
}

/// The tree entries `path` names, or `None` when it names nothing that can be
/// in a repository.
///
/// This is the path half of git's `<commit>:<path>` syntax. A `./` or `../`
/// prefix is resolved against `position`, the directory the repository is
/// rooted at inside its work tree, and normalised; outside a work tree it
/// names nothing. Any other path is read from the top of the tree as spelled,
/// so an empty or `.` name, which no tree holds, stays in it and is not found.
fn tree_path(
    path: &str,
    position: impl FnOnce() -> Result<Option<Vec<String>>>,
) -> Result<Option<TreePath>> {
    if !(path.starts_with("./") || path.starts_with("../")) {
        let (path, directory) = match path.strip_suffix('/') {
            Some(path) => (path, true),
            None => (path, false),
        };
        return Ok(Some(TreePath {
            names: path.split('/').map(str::to_string).collect(),
            directory,
        }));
    }
    let Some(mut names) = position()? else {
        return Ok(None);
    };
    for name in path.split('/') {
        match name {
            "" | "." => {}
            ".." => {
                if names.pop().is_none() {
                    return Ok(None);
                }
            }
            name => names.push(name.to_string()),
        }
    }
    Ok(Some(TreePath {
        names,
        directory: matches!(path.rsplit('/').next(), Some("" | "." | "..")),
    }))
}

/// What [`GitSourceRepo::read_at`] has already found, so that a file many
/// comments name is read once.
///
/// The key is a resolved commit and the path as given. Neither a revision's
/// resolution nor a failure is kept, so an entry never goes stale: a branch is
/// resolved on every call, and what a commit holds at a path does not change.
/// A commit `git` could not fetch is remembered only to not go to the remote
/// for it again; it is still found once it is here.
struct ReadCache {
    /// The most held, in bytes: file content, and the keys, as a file's path
    /// may be longer than its content.
    limit: usize,
    held: usize,
    entries: HashMap<(String, String), SourceEntry>,
    /// The full hashes `git` was asked for in a partial clone, and did not
    /// find.
    unfetched: HashSet<String>,
}

impl ReadCache {
    fn new(limit: usize) -> Self {
        Self {
            limit,
            held: 0,
            entries: HashMap::new(),
            unfetched: HashSet::new(),
        }
    }

    /// Keeps `entry`, dropping everything held when it would pass the limit.
    /// An entry larger than the limit is not kept.
    fn insert(&mut self, key: (String, String), entry: SourceEntry) {
        let key_len = key.0.len() + key.1.len();
        let size = key_len + content_len(&entry);
        if size > self.limit {
            return;
        }
        if self.held + size > self.limit {
            self.entries.clear();
            self.held = 0;
        }
        self.held += size;
        if let Some(replaced) = self.entries.insert(key, entry) {
            self.held -= key_len + content_len(&replaced);
        }
    }
}

impl std::fmt::Debug for ReadCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReadCache")
            .field("limit", &self.limit)
            .field("held", &self.held)
            .field("entries", &self.entries.len())
            .finish()
    }
}

/// How many bytes of file content `entry` holds.
fn content_len(entry: &SourceEntry) -> usize {
    match entry {
        SourceEntry::Blob(bytes) => bytes.len(),
        _ => 0,
    }
}

/// Whether `text` is a full SHA-1 or SHA-256 object hash.
fn is_full_hash(text: &str) -> bool {
    matches!(text.len(), 40 | 64) && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// Whether `rev` is written in `git`'s revision syntax. A range needs no
/// mention: no ref name holds a `..`.
fn is_expression(rev: &str) -> bool {
    rev.contains(['^', '~', ':']) || rev.contains("@{")
}

/// Whether `name` ends as what `git describe` prints does, in `-g` and a short
/// hash.
fn is_described(name: &str) -> bool {
    name.rsplit_once("-g")
        .is_some_and(|(_, hash)| gix::hash::Prefix::from_hex(hash).is_ok())
}

/// The argv [`GitSourceRepo::rev_parse`] builds for `rev` where `gix` cannot
/// answer.
///
/// Split out (with its siblings below) so the read-only command allow-list
/// is testable without spawning git.
#[must_use]
pub fn rev_parse_argv(rev: &str) -> Vec<String> {
    vec![
        "rev-parse".to_string(),
        "--verify".to_string(),
        "--quiet".to_string(),
        "--end-of-options".to_string(),
        format!("{rev}^{{commit}}"),
    ]
}

/// The argv [`GitSourceRepo`]'s [`ChangeSource::merge_base`] builds.
#[must_use]
pub fn merge_base_argv(a: &str, b: &str) -> Vec<String> {
    vec![
        "merge-base".to_string(),
        "--".to_string(),
        a.to_string(),
        b.to_string(),
    ]
}

/// The argv [`GitSourceRepo`]'s [`ChangeSource::is_reachable`] builds: it
/// prints `commit`, a full hash, or an ancestor of it, unless all of them are in
/// the history of a branch, a remote-tracking branch, a tag or `head`.
///
/// `git` walks from the refs back to the date of `commit`, so a recent commit
/// takes a few milliseconds and the first one of a long history a full walk.
#[must_use]
pub fn unreachable_argv(commit: &str, head: Option<&str>) -> Vec<String> {
    let refs = ["--not", "--branches", "--remotes", "--tags"];
    ["rev-list", "--max-count=1", commit]
        .into_iter()
        .chain(refs)
        .chain(head)
        .map(str::to_string)
        .collect()
}

/// The argv [`GitSourceRepo::read_at`] builds to read the object `id`, a full
/// hash, where `gix` does not find it.
///
/// `git` fetches a missing object on demand in a partial clone. `cat-file
/// <kind>` prints the object's content unconverted, and fails when the object
/// is of another kind.
#[must_use]
pub fn cat_file_argv(kind: Kind, id: &str) -> Vec<String> {
    vec!["cat-file".to_string(), kind.to_string(), id.to_string()]
}

/// The argv [`GitSourceRepo::read_at`] builds to find the directory the
/// repository is rooted at, where `gix` cannot open it.
///
/// It prints `true` and the path from the top of the work tree, ended by `/`
/// unless it is empty, or `false` and an empty line outside a work tree.
fn position_argv() -> Vec<String> {
    ["rev-parse", "--is-inside-work-tree", "--show-prefix"]
        .map(str::to_string)
        .to_vec()
}

/// The argv [`GitSourceRepo::list_at`] builds to classify `path`, after
/// resolving `rev` to a commit, as [`GitSourceRepo::read_at`] does where `gix`
/// cannot open the repository.
///
/// `git ls-tree <tree> -- <path>` reports a tree entry's recorded mode/type
/// directly from the tree object, with **no need for the entry's own object
/// to exist locally** — the one property that makes this usable for a
/// gitlink: the commit it names lives in the *submodule's* object database,
/// essentially never the superproject's, so `git cat-file -t <rev>:<path>`
/// (which requires actually opening that object) reliably fails on exactly
/// the gitlink case this has to detect. `--full-tree` is required
/// for the same reason [`unified_diff_argv`] needs `:(top)`/`--no-relative`:
/// without it, `ls-tree`'s pathspec is matched relative to the invoking cwd,
/// silently returning nothing for a path that does exist when `GitSourceRepo`
/// is rooted at a subdirectory of the checkout.
#[must_use]
pub fn ls_tree_kind_argv(rev: &str, path: &str) -> Vec<String> {
    vec![
        "ls-tree".to_string(),
        "--full-tree".to_string(),
        "--end-of-options".to_string(),
        rev.to_string(),
        "--".to_string(),
        path.to_string(),
    ]
}

/// Parses one `git ls-tree` output line (`<mode> <type> <sha>\t<path>`) into
/// its [`SourceObjectKind`] and object hash, returning `None` for an empty
/// result (the path does not exist in the tree) or an unrecognized type.
///
/// Both `None` cases are a missing path to [`GitSourceRepo::list_at`] and
/// [`GitSourceRepo::read_at`]: git emits only `blob`/`tree`/`commit`,
/// so an unrecognized type is unreachable, and treating it as an ineligible
/// path is the fail-safe reading.
fn parse_ls_tree_entry(bytes: &[u8]) -> Option<(SourceObjectKind, String)> {
    let line = String::from_utf8_lossy(bytes);
    let mut fields = line.lines().next()?.split_whitespace().skip(1);
    let kind = match fields.next()? {
        "blob" => SourceObjectKind::Blob,
        "tree" => SourceObjectKind::Tree,
        "commit" => SourceObjectKind::Gitlink,
        _ => return None,
    };
    Some((kind, fields.next()?.to_string()))
}

/// The argv [`GitSourceRepo::list_at`] builds to list every file beneath
/// `dir` — a directory [`ls_tree_kind_argv`] has classified, or `""` for the
/// repository root — after resolving `commit`.
///
/// `-r` prints files only, at any depth, and never enters a submodule.
/// `-z` prints each path raw and ends it with NUL, where git would otherwise
/// quote a name holding a space-like or non-ASCII byte. `--full-tree` reads
/// `dir` and prints paths from the repository root whatever directory the
/// repository is rooted at. `ls-tree` takes `dir` literally, so a `[` or `*`
/// in it is no pattern.
#[must_use]
pub fn ls_tree_files_argv(commit: &str, dir: &str) -> Vec<String> {
    let mut argv: Vec<String> = [
        "ls-tree",
        "-r",
        "-z",
        "--full-tree",
        "--end-of-options",
        commit,
    ]
    .map(str::to_string)
    .to_vec();
    if !dir.is_empty() {
        argv.extend(["--".to_string(), format!("{dir}/")]);
    }
    argv
}

/// Parses one entry of `git ls-tree -r -z` output, `<mode> <type>
/// <sha>\t<path>`: its kind is by its mode, and its ID that of its object, which
/// for a submodule is its commit.
///
/// # Errors
///
/// Returns [`Error::Git`] naming the entry when it has any other shape, so an
/// entry is never silently left out of the listing.
fn parse_ls_tree_file(entry: &[u8]) -> Result<ListedFile> {
    let entry = String::from_utf8_lossy(entry);
    let (mode, id, path) = entry
        .split_once('\t')
        .and_then(|(meta, path)| {
            let mut fields = meta.split(' ');
            Some((fields.next()?, fields.nth(1)?, path))
        })
        .ok_or_else(|| Error::Git(format!("unexpected `git ls-tree` entry: {entry}")))?;
    let kind = match mode {
        "120000" => ListedKind::Symlink,
        "160000" => ListedKind::Gitlink,
        _ => ListedKind::File,
    };
    Ok(ListedFile {
        path: path.to_string(),
        kind,
        id: Some(id.to_string()),
    })
}

/// What `git ls-tree -r -z`, with the arguments `argv`, lists in the repository
/// at `root`, by path. Each entry is parsed as git prints it, so the printed
/// list is never held beside the parsed one.
///
/// # Errors
///
/// Returns [`Error::Git`] when git fails, also after it listed some entries,
/// and for an entry [`parse_ls_tree_file`] refuses.
fn list_files(root: &Path, argv: &[String]) -> Result<Vec<ListedFile>> {
    let mut files = Vec::new();
    run_split(root, argv, &[], 0, |entry| {
        if !entry.is_empty() {
            files.push(parse_ls_tree_file(entry)?);
        }
        Ok(())
    })?;
    files.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(files)
}

/// The argv [`GitSourceRepo::history_at`] builds to find `commit`, a full hash,
/// and every commit it leads to: `<committer time> <id>`, then the parents, one
/// commit on a line and `commit` on the first.
///
/// There is no `--since`: it ends the walk at the first commits that are older,
/// and so misses what a commit with a wrong clock leads to. The `--` keeps a file
/// that is named like the commit from making the operand ambiguous.
#[must_use]
pub fn ancestors_argv(commit: &str) -> Vec<String> {
    ["rev-list", "--timestamp", "--parents", commit, "--"]
        .map(str::to_string)
        .to_vec()
}

/// The argv [`GitSourceRepo::history_at`] builds to compare each commit named
/// on the standard input with its parents.
///
/// - `--root` compares a commit without a parent with nothing, and `-c` lists of
///   a merge only what differs from every parent.
/// - `--raw`, not `--name-only`: each path then follows a field that begins with
///   a colon, so a file that is named like a commit is not taken for one.
/// - `--no-renames` and `-z` give a renamed file as the old path and the new one,
///   each as it is.
/// - `--ignore-submodules=none`, because the `ignore` that `.gitmodules` or a
///   user's configuration may set for a submodule hides its changes even here.
///
/// `diff-tree` reads no other setting that changes this output.
#[must_use]
pub fn changed_paths_argv() -> Vec<String> {
    [
        "diff-tree",
        "--stdin",
        "-r",
        "--root",
        "-c",
        "--raw",
        "--no-abbrev",
        "--no-renames",
        "--ignore-submodules=none",
        "-z",
    ]
    .map(str::to_string)
    .to_vec()
}

/// A commit of the window, as [`ancestors_argv`] prints it.
struct Dated {
    time: i64,
    id: String,
    /// Whether it was printed with a parent.
    on_another: bool,
}

/// Parses one line that [`ancestors_argv`] prints.
fn parse_ancestor(line: &[u8]) -> Result<Dated> {
    let line = String::from_utf8_lossy(line);
    let mut fields = line.split(' ');
    let parsed = (|| {
        let time: u64 = fields.next()?.parse().ok()?;
        let id = fields.next().filter(|id| is_full_hash(id))?;
        Some(Dated {
            // A commit may record a time that is no date.
            time: i64::try_from(time).unwrap_or(i64::MAX),
            id: id.to_string(),
            on_another: fields.next().is_some(),
        })
    })();
    parsed.ok_or_else(|| Error::Git(format!("unexpected `git rev-list` output: {line}")))
}

/// What [`changed_paths_argv`] prints, taken field by field as it comes: the ID
/// of a commit that changed something, then for each path `:<modes> <ids>
/// <letters>` and the path. What a field is follows from the one before it.
#[derive(Default)]
struct ChangedPaths {
    commits: Vec<SourceCommit>,
    path_is_next: bool,
}

impl ChangedPaths {
    fn field(&mut self, field: &[u8]) -> Result<()> {
        let text = String::from_utf8_lossy(field);
        match self.commits.last_mut() {
            Some(commit) if self.path_is_next => {
                commit.paths.push(text.into_owned());
                self.path_is_next = false;
            }
            Some(_) if text.starts_with(':') => self.path_is_next = true,
            _ if is_full_hash(&text) => self.commits.push(SourceCommit {
                id: text.into_owned(),
                paths: Vec::new(),
            }),
            _ => {
                return Err(Error::Git(format!(
                    "unexpected `git diff-tree` output: {text}"
                )));
            }
        }
        Ok(())
    }

    /// The commits, once everything was printed.
    fn finish(mut self) -> Vec<SourceCommit> {
        // `git` prints the ID of a merge also when it changed nothing itself.
        self.commits.retain(|commit| !commit.paths.is_empty());
        for commit in &mut self.commits {
            commit.paths.sort();
            // Two names that are not UTF-8 may be converted to one.
            commit.paths.dedup();
        }
        self.commits
    }
}

/// The argv [`GitSourceRepo::unified_diff`] builds after resolving both commits.
///
/// FOUR guards make this agree with [`GitSourceRepo::read_at`] about what `path` means,
/// and every one of them is required. The first two defend against the
/// invoking *directory*, the last two against the invoking *configuration* —
/// and in both pairs a missing guard produces the same confidently false
/// answer about a file the change really does modify, or about which file was
/// read at all.
///
/// The content read always resolves from the **repository root**, but
/// `GitSourceRepo` is routinely rooted at a subdirectory of the checkout — it
/// is built from the invoking cwd, so a linked worktree's own HEAD is what
/// `change/HEAD` pins. Unless the diff agrees, a comment anchored from a
/// subdirectory reads its file successfully but computes an empty hunk set,
/// and is refused as "not touched by `<base>..<head>`" for a file the change
/// really does modify.
///
/// - `:(top)` on the pathspec anchors it at the repository root, since git
///   otherwise resolves a `diff` pathspec relative to the current directory.
///   It is a no-op when the root already is the top level.
/// - `--no-relative` overrides the user's `diff.relative` config. With
///   `diff.relative = true` set in `~/.gitconfig`, git restricts the diff to
///   the current directory and strips the rest — which re-opens exactly the
///   empty-hunk-set bug even with the `:(top)` pathspec, because the output
///   is filtered after the pathspec is matched. rdm's git subprocesses do not
///   clear `GIT_CONFIG_GLOBAL`/`GIT_CONFIG_SYSTEM`, so ambient user config
///   reaches this command and the flag is what makes the result independent
///   of it.
/// - `--no-ext-diff` overrides `diff.external` (and any `diff.<driver>.command`
///   selected through a `.gitattributes` `diff=<driver>` attribute). An
///   external diff driver replaces git's own diff machinery entirely: it is
///   *executed*, and whatever it writes is the output. A driver that prints
///   nothing in git's unified format — a `difftool`-style wrapper, a
///   graphical differ, a linting script — makes `rdm_ext_reviews::change::parse_hunks`-shaped
///   output come back empty, so a genuinely
///   modified file is refused as "not touched by `<base>..<head>`"; a driver
///   that exits non-zero fails the diff outright. Executing an
///   operator-configured script during a read rdm documents as read-only is
///   the security half of the same flag.
/// - `--no-textconv` overrides a `.gitattributes` `diff=<driver>` filter whose
///   `diff.<driver>.textconv` program rewrites the blob before diffing. Same
///   two failures — a script rdm executes on the operator's behalf, and hunk
///   line numbers that index the *converted* text rather than the file
///   [`GitSourceRepo::read_at`] reads, so an anchor's `start_line`/`end_line` and its
///   `rdm:src/` permalink would point at lines that do not exist in the file.
///
/// The pathspec is additionally `literal`, not merely `top`: the content read
/// takes its path literally, while a diff
/// pathspec is a glob by default, so `a?b.txt` matched — and returned the
/// hunks of — a sibling `axb.txt`. That is the same class of bug the `:(top)`
/// and `--no-relative` entries above guard, one axis over: the two reads
/// disagreeing about WHICH file is under discussion. `--literal-pathspecs` is
/// deliberately NOT used for this, because it disables *all* pathspec magic
/// including `:(top)`, reopening the subdirectory empty-hunk-set bug.
#[must_use]
pub fn unified_diff_argv(base: &str, head: &str, path: &str) -> Vec<String> {
    vec![
        "diff".to_string(),
        "--unified=0".to_string(),
        "--no-color".to_string(),
        "--no-ext-diff".to_string(),
        "--no-textconv".to_string(),
        "--no-relative".to_string(),
        "--end-of-options".to_string(),
        format!("{base}..{head}"),
        "--".to_string(),
        format!(":(top,literal){path}"),
    ]
}

/// Runs `argv` in this repository, returning `None` on a non-zero exit.
fn run_ok(root: &Path, argv: &[String]) -> Result<Option<Vec<u8>>> {
    let borrowed: Vec<&str> = argv.iter().map(String::as_str).collect();
    let out = run_git_at(root, &borrowed)?;
    if !out.status.success() {
        return Ok(None);
    }
    Ok(Some(out.stdout))
}

/// Runs `argv` in this repository, a non-zero exit being an [`Error::Git`]
/// with git's stderr: for a command whose operands are already known to
/// exist, so that a failure is never read as a miss.
fn run_or_fail(root: &Path, argv: &[String]) -> Result<Vec<u8>> {
    let borrowed: Vec<&str> = argv.iter().map(String::as_str).collect();
    let out = run_git_at(root, &borrowed)?;
    succeeded(&out)?;
    Ok(out.stdout)
}

/// Runs `argv` as [`run_or_fail`] does, with `input` as its standard input, and
/// gives `each` every part of the output that `end` terminates as it comes. So
/// the output is never held beside what is made of it.
///
/// # Errors
///
/// Returns [`Error::Git`] when git fails, also after it printed some parts, and
/// the first error of `each`, which is given nothing after it.
fn run_split(
    root: &Path,
    argv: &[String],
    input: &[u8],
    end: u8,
    mut each: impl FnMut(&[u8]) -> Result<()>,
) -> Result<()> {
    let mut parsed = Ok(());
    let borrowed: Vec<&str> = argv.iter().map(String::as_str).collect();
    let out = run_git_split(root, &borrowed, input, end, |part| {
        if parsed.is_ok() {
            parsed = each(part);
        }
    })?;
    succeeded(&out)?;
    parsed
}

/// Refuses the output of a git that failed, with what it wrote to stderr.
fn succeeded(out: &Output) -> Result<()> {
    if out.status.success() {
        return Ok(());
    }
    Err(Error::Git(
        String::from_utf8_lossy(&out.stderr).trim().to_string(),
    ))
}

/// Trims trailing whitespace off a single-line git result, mapping an empty
/// result to `None`.
fn single_line(bytes: Vec<u8>) -> Option<String> {
    let s = String::from_utf8_lossy(&bytes).trim().to_string();
    if s.is_empty() { None } else { Some(s) }
}

// Reject before any subprocess, including before resolving the other operand.
fn validate_revision_input(rev: &str) -> Result<()> {
    if rev.starts_with('-') {
        return Err(Error::InvalidRevisionInput(rev.to_string()));
    }
    Ok(())
}

impl SourceRepo for GitSourceRepo {
    fn rev_parse(&self, rev: &str) -> Result<Option<String>> {
        validate_revision_input(rev)?;
        if is_expression(rev) {
            return self.rev_parse_with_git(rev);
        }
        let repo = match self.open() {
            Ok(repo) => repo,
            Err(opening) => {
                return self
                    .rev_parse_with_git(rev)
                    .map_err(|e| after_failed_open(e, &opening));
            }
        };
        // `gix` opens a repository with another ref storage, such as reftable,
        // and finds no refs in it.
        if repo
            .config_snapshot()
            .plumbing()
            .string("extensions.refStorage")
            .is_some_and(|storage| !storage.eq_ignore_ascii_case(b"files"))
        {
            return self.rev_parse_with_git(rev);
        }
        if is_full_hash(rev) && rev.len() == repo.object_hash().len_in_hex() {
            return self.resolve_hash(&repo, rev);
        }
        // `@` alone is another spelling of `HEAD`.
        self.resolve_name(&repo, if rev == "@" { "HEAD" } else { rev })
    }

    fn read_at(&self, rev: &str, path: &str) -> Result<SourceEntry> {
        validate_revision_input(rev)?;
        // The two misses are reported apart: a rev this checkout cannot
        // resolve is an environmental skip, while a resolvable rev holding
        // nothing at the path is a statement about the path.
        let Some(commit) = self.rev_parse(rev)? else {
            return Ok(SourceEntry::RevMissing);
        };
        let key = (commit, path.to_string());
        if let Some(entry) = self.cache().entries.get(&key) {
            return Ok(entry.clone());
        }
        let entry = match self.open() {
            Ok(repo) => self.entry_at(&repo, &key.0, path)?,
            Err(opening) => self
                .entry_at_with_git(&key.0, path)
                .map_err(|e| after_failed_open(e, &opening))?,
        };
        self.cache().insert(key, entry.clone());
        Ok(entry)
    }

    fn list_at(&self, rev: &str, dir: &str) -> Result<SourceListing> {
        validate_revision_input(rev)?;
        let Some(commit) = self.rev_parse(rev)? else {
            return Ok(SourceListing::RevMissing);
        };
        let Some(dir) = listing_dir(dir) else {
            return Ok(SourceListing::PathMissing);
        };
        if !dir.is_empty() {
            // The commit resolves and `ls-tree` exits 0 on a path it does not
            // hold, so a failure here is a failure to read the repository.
            let entry =
                parse_ls_tree_entry(&run_or_fail(&self.root, &ls_tree_kind_argv(&commit, dir))?);
            match entry {
                None => return Ok(SourceListing::PathMissing),
                Some((SourceObjectKind::Blob | SourceObjectKind::Gitlink, _)) => {
                    return Ok(SourceListing::NotADirectory);
                }
                Some((SourceObjectKind::Tree, _)) => {}
            }
        }
        let files = list_files(&self.root, &ls_tree_files_argv(&commit, dir))?;
        Ok(SourceListing::Files(files))
    }

    fn read_object(&self, id: &str) -> Result<Option<Vec<u8>>> {
        if !is_full_hash(id) {
            return Err(Error::Git(format!("not an object ID: {id}")));
        }
        self.object_named(id, Kind::Blob).map(Some)
    }

    fn unified_diff(&self, base: &str, head: &str, path: &str) -> Result<Option<String>> {
        validate_revision_input(base)?;
        validate_revision_input(head)?;
        let Some(base) = self.rev_parse(base)? else {
            return Ok(None);
        };
        let Some(head) = self.rev_parse(head)? else {
            return Ok(None);
        };
        let Some(bytes) = run_ok(&self.root, &unified_diff_argv(&base, &head, path))? else {
            return Ok(None);
        };
        let text = String::from_utf8_lossy(&bytes).to_string();
        // `git diff` exits 0 with empty output when the range does not touch
        // the path at all — report that as "untouched", not "empty diff".
        if text.trim().is_empty() {
            return Ok(None);
        }
        Ok(Some(text))
    }

    // docs/specs/extensions/repository-requests.md#the-commits-before-a-revision
    // Which commits are in the window, and that a cut inside it is told, is
    // decided here; what a commit changed, by the options of `diff-tree`.
    fn history_at(&self, rev: &str, days: u32) -> Result<SourceHistory> {
        validate_revision_input(rev)?;
        let Some(tip) = self.rev_parse(rev)? else {
            return Ok(SourceHistory::RevMissing);
        };
        let mut start = None;
        let mut window = Vec::new();
        run_split(&self.root, &ancestors_argv(&tip), &[], b'\n', |line| {
            let commit = parse_ancestor(line)?;
            // The walk begins at the tip, so its line is the first.
            if commit.time >= *start.get_or_insert(history_start(commit.time, days)) {
                window.push(commit);
            }
            Ok(())
        })?;
        for commit in &window {
            if !commit.on_another && self.has_a_parent(&commit.id)? {
                return Ok(SourceHistory::Incomplete);
            }
        }
        if window.is_empty() {
            return Ok(SourceHistory::Commits(Vec::new()));
        }
        window.sort_by(|a, b| b.time.cmp(&a.time).then_with(|| a.id.cmp(&b.id)));
        let ids: String = window.iter().map(|c| format!("{}\n", c.id)).collect();
        // `diff-tree` answers in the order it is asked.
        let mut changed = ChangedPaths::default();
        run_split(
            &self.root,
            &changed_paths_argv(),
            ids.as_bytes(),
            0,
            |field| changed.field(field),
        )?;
        Ok(SourceHistory::Commits(changed.finish()))
    }

    fn location(&self) -> Option<String> {
        Some(self.root.display().to_string())
    }
}

impl ChangeSource for GitSourceRepo {
    fn merge_base(&self, a: &str, b: &str) -> Result<Option<String>> {
        validate_revision_input(a)?;
        validate_revision_input(b)?;
        Ok(run_ok(&self.root, &merge_base_argv(a, b))?.and_then(single_line))
    }

    fn current_branch(&self) -> Result<Option<String>> {
        crate::current_branch_at(&self.root)
    }

    fn is_reachable(&self, commit: &str) -> Result<bool> {
        let Some(commit) = self.rev_parse(commit)? else {
            return Ok(false);
        };
        // There is none on a branch without a commit.
        let head = self.rev_parse("HEAD")?;
        let found = run_or_fail(&self.root, &unreachable_argv(&commit, head.as_deref()))?;
        Ok(found.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git_test_support;
    use rdm_kernel::source::{MemorySourceRepo, SourceObjectLookup};
    use tempfile::TempDir;

    /// The complete set of git subcommands this module is permitted to run.
    /// Adding to it is a deliberate act: the port is read-only by
    /// construction, and this is where that construction is enforced.
    const READ_ONLY_COMMANDS: &[&str] = &[
        "rev-parse",
        "rev-list",
        "merge-base",
        "cat-file",
        "diff",
        "diff-tree",
        "ls-tree",
    ];

    #[test]
    fn every_built_argv_starts_with_a_read_only_subcommand() {
        let argvs = vec![
            rev_parse_argv("HEAD"),
            merge_base_argv("main", "topic"),
            unreachable_argv("abc123", Some("def456")),
            cat_file_argv(Kind::Blob, "abc123"),
            position_argv(),
            unified_diff_argv("base", "head", "src/lib.rs"),
            ls_tree_kind_argv("abc123", "src/lib.rs"),
            ls_tree_files_argv("abc123", "src/dir"),
            ancestors_argv("abc123"),
            changed_paths_argv(),
        ];
        assert_eq!(argvs.len(), 10);
        let mut diff_argvs = 0;
        for argv in &argvs {
            let subcommand = argv.first().map(String::as_str).unwrap_or_default();
            assert!(
                READ_ONLY_COMMANDS.contains(&subcommand),
                "git subcommand {subcommand:?} is not in the read-only allow-list"
            );
            // `diff` is the one read-only subcommand that can EXECUTE an
            // operator-configured program: `diff.external` replaces git's diff
            // machinery outright, and a `.gitattributes` `textconv` filter
            // rewrites the blob before diffing. Both also make a modified file
            // read as untouched. Asserted over the argv LIST rather than over
            // `unified_diff_argv` alone, so a second diff builder added later
            // is covered by construction rather than by remembering to.
            if subcommand == "diff" {
                diff_argvs += 1;
                for flag in ["--no-ext-diff", "--no-textconv"] {
                    assert!(
                        argv.iter().any(|a| a == flag),
                        "a `diff` argv must carry {flag}: {argv:?}"
                    );
                }
            }
        }
        assert!(
            diff_argvs >= 1,
            "the clause above is vacuous unless at least one built argv is a diff"
        );
    }

    #[test]
    fn no_built_argv_mentions_a_mutating_subcommand() {
        let joined = [
            rev_parse_argv("HEAD"),
            merge_base_argv("a", "b"),
            unreachable_argv("a", Some("b")),
            cat_file_argv(Kind::Blob, "a"),
            position_argv(),
            unified_diff_argv("a", "b", "p"),
            ls_tree_kind_argv("a", "p"),
            ls_tree_files_argv("a", "p"),
            ancestors_argv("a"),
            changed_paths_argv(),
        ]
        .concat()
        .join(" ");
        for forbidden in ["add", "commit", "checkout", "write-tree", "reset", "push"] {
            assert!(
                !joined.split_whitespace().any(|tok| tok == forbidden),
                "argv unexpectedly contains {forbidden:?}: {joined}"
            );
        }
    }

    /// A `git` command in `dir`, isolated from the developer's real
    /// global/system git config — see `git_test_support`'s module doc.
    fn git(dir: &Path, args: &[&str]) {
        git_test_support::git(dir, args);
    }

    fn seed() -> TempDir {
        let dir = TempDir::new().unwrap();
        let p = dir.path();
        git(p, &["init", "-b", "main"]);
        std::fs::write(p.join("a.txt"), "one\ntwo\nthree\n").unwrap();
        git(p, &["add", "."]);
        git(p, &["commit", "-m", "base"]);
        git(p, &["checkout", "-b", "topic"]);
        std::fs::write(p.join("a.txt"), "one\nTWO\nthree\n").unwrap();
        git(p, &["add", "."]);
        git(p, &["commit", "-m", "edit"]);
        dir
    }

    #[test]
    fn rev_parse_resolves_symbolic_and_abbreviated_revs() {
        let dir = seed();
        let repo = GitSourceRepo::new(dir.path());
        let head = repo.rev_parse("HEAD").unwrap().unwrap();
        assert_eq!(head.len(), 40);
        assert_eq!(repo.rev_parse(&head[..7]).unwrap().unwrap(), head);
        assert_eq!(repo.rev_parse("topic").unwrap().unwrap(), head);
        assert_eq!(repo.current_branch().unwrap().unwrap(), "topic");
    }

    /// Whether the commit `rev` names in the repository at `dir` is
    /// reachable.
    fn reachable(dir: &Path, rev: &str) -> bool {
        let repo = GitSourceRepo::new(dir);
        let commit = repo.rev_parse(rev).unwrap();
        repo.is_reachable(&commit.unwrap_or_else(|| panic!("{rev} names no commit")))
            .unwrap()
    }

    /// A commit of `HEAD`'s files that nothing names, on top of `HEAD`.
    fn dangling(dir: &Path) -> String {
        let args = ["commit-tree", "HEAD^{tree}", "-p", "HEAD", "-m", "dangling"];
        let made = git_test_support::git(dir, &args).stdout;
        String::from_utf8(made).unwrap().trim().to_string()
    }

    #[test]
    fn a_commit_is_reachable_from_a_branch_a_tag_or_head_only() {
        let dir = seed();
        let p = dir.path();
        std::fs::write(p.join("a.txt"), "not committed\n").unwrap();
        std::fs::write(p.join("secret.txt"), "not tracked\n").unwrap();
        git(p, &["stash", "push", "--include-untracked"]);
        // Neither the first commit after the stash nor its parent is it.
        git(p, &["commit", "--allow-empty", "-m", "later"]);
        for rev in ["HEAD", "main", "topic", "topic~1", "stash^1"] {
            assert!(reachable(p, rev), "{rev}");
        }
        for rev in ["stash", "stash@{0}", "stash^2", "stash^3", &dangling(p)] {
            assert!(!reachable(p, rev), "{rev}");
        }

        // Each kind of ref, and a HEAD on none, alone holds a commit.
        for update in [
            &["update-ref", "refs/remotes/origin/there"][..],
            &["tag"],
            &["tag", "--annotate", "--message", "m"],
            &["branch"],
        ] {
            let commit = dangling(p);
            let (name, args) = match update {
                ["tag", ..] => ("v1", [update, &["v1", &commit]].concat()),
                ["branch"] => ("kept", vec!["branch", "kept", &commit]),
                _ => ("origin/there", [update, &[&commit]].concat()),
            };
            assert!(!reachable(p, &commit), "{update:?}");
            git(p, &args);
            assert!(reachable(p, name), "{update:?}");
            assert!(reachable(p, &commit), "{update:?}");
            match update[0] {
                "tag" => git(p, &["tag", "--delete", name]),
                "branch" => git(p, &["branch", "--delete", "--force", name]),
                _ => git(p, &["update-ref", "-d", update[1]]),
            }
        }
        let commit = dangling(p);
        git(p, &["checkout", "--detach", &commit]);
        assert!(reachable(p, &commit));
        // Something else that names it does not count.
        git(p, &["checkout", "topic"]);
        git(p, &["update-ref", "refs/notes/x", &commit]);
        assert!(!reachable(p, &commit));
    }

    #[test]
    fn reachability_is_answered_in_unusual_repositories() {
        let dir = seed();
        let p = dir.path();
        let topic = GitSourceRepo::new(p).rev_parse("topic").unwrap().unwrap();
        // A branch with no commit yet, and a remote whose branch is gone.
        git(p, &["checkout", "--orphan", "empty"]);
        let gone = ["refs/remotes/origin/HEAD", "refs/remotes/origin/gone"];
        git(p, &["symbolic-ref", gone[0], gone[1]]);
        assert_eq!(GitSourceRepo::new(p).rev_parse("HEAD").unwrap(), None);
        assert!(reachable(p, "topic"));
        git(p, &["branch", "--delete", "--force", "topic"]);
        assert!(!reachable(p, &topic));

        let repo = GitSourceRepo::new(p);
        assert!(!repo.is_reachable(&"1".repeat(40)).unwrap());
        assert!(!repo.is_reachable("no-such-rev").unwrap());
        for option in ["--all", "-1"] {
            assert!(repo.is_reachable(option).is_err(), "{option:?}");
        }
    }

    #[test]
    fn rev_parse_returns_none_for_an_unknown_rev() {
        let dir = seed();
        let repo = GitSourceRepo::new(dir.path());
        assert_eq!(repo.rev_parse("no-such-rev").unwrap(), None);
    }

    #[test]
    fn merge_base_and_diff_and_file_reads_work() {
        let dir = seed();
        let repo = GitSourceRepo::new(dir.path());
        let base = repo.merge_base("main", "topic").unwrap().unwrap();
        let head = repo.rev_parse("topic").unwrap().unwrap();
        assert_eq!(
            repo.read_at(&head, "a.txt").unwrap(),
            SourceEntry::Blob(b"one\nTWO\nthree\n".to_vec())
        );
        assert_eq!(
            repo.read_at(&base, "a.txt").unwrap(),
            SourceEntry::Blob(b"one\ntwo\nthree\n".to_vec())
        );
        let diff = repo.unified_diff(&base, &head, "a.txt").unwrap().unwrap();
        assert!(diff.contains("@@"), "expected hunk headers in {diff}");
        // An untouched path is `None`, not an empty diff.
        assert_eq!(
            repo.unified_diff(&base, &head, "missing.txt").unwrap(),
            None
        );
    }

    /// `GitSourceRepo` is rooted at the invoking cwd (so a linked worktree's own
    /// HEAD is what `change/HEAD` pins), which means the root is very often a
    /// SUBDIRECTORY of the checkout rather than its top level. `read_at` resolves
    /// its path from the repository root, so it works from anywhere; a bare `git diff -- <path>` pathspec is resolved
    /// relative to the CWD instead. Unless the two agree, a comment anchored
    /// from a subdirectory reads the file fine but sees an empty hunk set and
    /// is refused as "not touched by <base>..<head>" — a confidently false
    /// error about a file the change really does modify.
    #[test]
    fn unified_diff_finds_hunks_from_a_subdirectory_of_the_checkout() {
        let dir = seed();
        let top = dir.path();
        // A sibling directory to stand in. `seed` leaves HEAD on `topic`, so
        // this commit lands only there — it just needs to exist in the working
        // tree for `GitSourceRepo` to be rooted at it.
        std::fs::create_dir_all(top.join("other")).unwrap();
        std::fs::write(top.join("other/keep.txt"), "x\n").unwrap();
        git(top, &["add", "."]);
        git(top, &["commit", "-m", "sibling"]);
        // `diff.relative = true` is a real thing users set. It restricts a diff
        // to the cwd, re-opening the empty-hunk-set bug even with the `:(top)`
        // pathspec — so pin it here in the repo's LOCAL config, and the
        // assertions below fail if `--no-relative` is dropped.
        git(top, &["config", "diff.relative", "true"]);

        // Pin the same setting again, but sourced from the GLOBAL config
        // layer instead — the layer the `2c55784` bug report actually named
        // ("a real config users set" in `~/.gitconfig`). Never touches a real
        // `~/.gitconfig`: the scratch file lives in its own `TempDir`.
        let global_dir = TempDir::new().unwrap();
        let hostile_global =
            git_test_support::write_global_config(global_dir.path(), "[diff]\n\trelative = true\n");
        // Confirm the scratch file is genuinely read as the GLOBAL layer
        // through `GIT_CONFIG_GLOBAL`, not silently ignored.
        let read_back = git_test_support::git_with_global(
            top,
            &["config", "--global", "--get", "diff.relative"],
            &hostile_global,
        );
        assert_eq!(
            String::from_utf8_lossy(&read_back.stdout).trim(),
            "true",
            "the hostile file must be read as the GLOBAL config layer"
        );

        let from_top = GitSourceRepo::new(top);
        let base = from_top.merge_base("main", "topic").unwrap().unwrap();
        let head = from_top.rev_parse("topic").unwrap().unwrap();

        // Rooted at a subdirectory — what `discover_source_repo` hands us when
        // the operator runs rdm from anywhere but the checkout's top level.
        let from_sub = GitSourceRepo::new(top.join("other"));

        // The control: reading the file at head already works from here.
        assert_eq!(
            from_sub.read_at(&head, "a.txt").unwrap(),
            SourceEntry::Blob(b"one\nTWO\nthree\n".to_vec()),
            "read_at resolves from the repo root, so this half always worked"
        );

        // Exercise the production diff path itself with the hostile setting
        // reaching it through `GIT_CONFIG_GLOBAL`, on top of the LOCAL config
        // already pinned above — proving the guard survives both layers at
        // once, not just whichever one happened to be set.
        //
        // SAFETY: cargo-nextest isolates each test into its own OS process
        // (the same invariant `process.rs`'s `spawn_and_parse_env` relies on),
        // so mutating the process-wide `GIT_CONFIG_GLOBAL` here cannot race
        // with any other test.
        let previous_global = std::env::var_os("GIT_CONFIG_GLOBAL");
        unsafe {
            std::env::set_var("GIT_CONFIG_GLOBAL", &hostile_global);
        }
        let diff_result = from_sub.unified_diff(&base, &head, "a.txt");
        let missing_result = from_sub.unified_diff(&base, &head, "missing.txt");
        unsafe {
            match &previous_global {
                Some(v) => std::env::set_var("GIT_CONFIG_GLOBAL", v),
                None => std::env::remove_var("GIT_CONFIG_GLOBAL"),
            }
        }

        let diff = diff_result
            .unwrap()
            .expect("a.txt IS modified by base..head, so the diff must not be None");
        assert!(
            diff.contains("@@"),
            "expected hunk headers when diffing from a subdirectory, got: {diff}"
        );

        // And an untouched path is still None from here, not a false positive.
        assert_eq!(missing_result.unwrap(), None);
    }

    #[test]
    fn read_at_returns_path_missing_for_a_missing_path() {
        let dir = seed();
        let repo = GitSourceRepo::new(dir.path());
        let head = repo.rev_parse("HEAD").unwrap().unwrap();
        assert_eq!(
            repo.read_at(&head, "nope.txt").unwrap(),
            SourceEntry::PathMissing
        );
    }

    #[test]
    fn read_at_distinguishes_blob_and_tree() {
        let dir = seed();
        let p = dir.path();
        std::fs::create_dir_all(p.join("sub")).unwrap();
        std::fs::write(p.join("sub/nested.txt"), "nested\n").unwrap();
        git(p, &["add", "."]);
        git(p, &["commit", "-m", "add subdirectory"]);
        let repo = GitSourceRepo::new(p);
        let head = repo.rev_parse("HEAD").unwrap().unwrap();
        assert_eq!(
            repo.read_at(&head, "a.txt").unwrap().lookup(),
            SourceObjectLookup::Kind(SourceObjectKind::Blob)
        );
        assert_eq!(repo.read_at(&head, "sub").unwrap(), SourceEntry::Tree);
        // A resolvable head holding nothing at the path is a missing PATH,
        // never a missing commit — the tri-state distinction defect 5 closes.
        assert_eq!(
            repo.read_at(&head, "nope.txt").unwrap(),
            SourceEntry::PathMissing
        );
    }

    /// `read_at` must keep working when `GitSourceRepo` is rooted at a
    /// subdirectory of the checkout rather than its top level.
    #[test]
    fn read_at_resolves_from_a_subdirectory_of_the_checkout() {
        let dir = seed();
        let top = dir.path();
        std::fs::create_dir_all(top.join("sub")).unwrap();
        std::fs::write(top.join("sub/nested.txt"), "nested\n").unwrap();
        std::fs::create_dir_all(top.join("other")).unwrap();
        std::fs::write(top.join("other/keep.txt"), "x\n").unwrap();
        git(top, &["add", "."]);
        git(top, &["commit", "-m", "add subdirectories"]);
        let repo = GitSourceRepo::new(top.join("other"));
        let head = repo.rev_parse("HEAD").unwrap().unwrap();
        assert_eq!(
            repo.read_at(&head, "a.txt").unwrap().lookup(),
            SourceObjectLookup::Kind(SourceObjectKind::Blob)
        );
        assert_eq!(repo.read_at(&head, "sub").unwrap(), SourceEntry::Tree);
    }

    /// A gitlink (mode 160000) is a tree entry recording another
    /// repository's commit — built by hand via `update-index --cacheinfo` so
    /// this needs no real submodule content or network access, and the
    /// referenced commit is never fetched into this repository's object
    /// database (exactly the real-world shape: a submodule's commits live in
    /// its own separate repository). `read_at` must still take the entry's kind
    /// straight from the tree object, without looking the commit up.
    #[test]
    fn read_at_reports_a_gitlink() {
        let dir = seed();
        let p = dir.path();
        let fake_submodule_sha = "a".repeat(40);
        git(
            p,
            &[
                "update-index",
                "--add",
                "--cacheinfo",
                &format!("160000,{fake_submodule_sha},vendor/lib"),
            ],
        );
        git(p, &["commit", "-m", "add gitlink"]);
        let repo = GitSourceRepo::new(p);
        let head = repo.rev_parse("HEAD").unwrap().unwrap();
        assert_eq!(
            repo.read_at(&head, "vendor/lib").unwrap(),
            SourceEntry::Gitlink
        );
    }

    /// Defect 2 (AC2), at the adapter level. A diff pathspec is a GLOB by
    /// default, so `a?b.txt` matched the sibling `axb.txt` and returned ITS
    /// hunks — an anchor whose recorded line range and `rdm:src/` permalink
    /// pointed at a file the reviewed range never touched. The content read has
    /// always been literal, so the two
    /// reads disagreed about which file was under discussion.
    #[test]
    fn unified_diff_pathspec_is_literal_not_a_glob() {
        let dir = TempDir::new().unwrap();
        let p = dir.path();
        git(p, &["init", "-b", "main"]);
        // The glob-shaped name is committed once and NEVER modified; only its
        // would-be match is.
        std::fs::write(p.join("a?b.txt"), "glob-shaped name\n").unwrap();
        std::fs::write(p.join("axb.txt"), "one\ntwo\nthree\n").unwrap();
        // A filesystem that rejects `?` in a name would make this test pass
        // vacuously, so prove the file exists before relying on it.
        assert!(
            p.join("a?b.txt").exists(),
            "this filesystem rejected '?' in a filename — the glob fixture cannot be built"
        );
        git(p, &["add", "-A"]);
        git(p, &["commit", "-m", "base"]);
        let repo = GitSourceRepo::new(p);
        let base = repo.rev_parse("HEAD").unwrap().unwrap();
        std::fs::write(p.join("axb.txt"), "one\nTWO\nthree\n").unwrap();
        git(p, &["add", "-A"]);
        git(p, &["commit", "-m", "edit axb only"]);
        let head = repo.rev_parse("HEAD").unwrap().unwrap();

        // The control: the file that really changed still produces hunks.
        let real = repo.unified_diff(&base, &head, "axb.txt").unwrap().unwrap();
        assert!(real.contains("@@"), "expected hunks for axb.txt: {real}");

        // The fix: the untouched glob-shaped name returns NONE of them.
        assert_eq!(
            repo.unified_diff(&base, &head, "a?b.txt").unwrap(),
            None,
            "a glob metacharacter in a filename must not anchor into a sibling file's hunks"
        );
    }

    /// Defect 1 (AC1), at the adapter level, covering the layer a FLAG cannot
    /// reach: `GIT_EXTERNAL_DIFF` is read straight from the environment, so
    /// only `git_command`'s `env_remove` closes it. With the driver live, git
    /// would execute the script (firing the marker) and emit no unified diff,
    /// which `derive_change_anchor` reports as "path not touched".
    #[test]
    fn a_configured_external_diff_driver_neither_runs_nor_suppresses_the_diff() {
        let dir = seed();
        let p = dir.path();
        let repo = GitSourceRepo::new(p);
        let base = repo.merge_base("main", "topic").unwrap().unwrap();
        let head = repo.rev_parse("topic").unwrap().unwrap();

        let scratch = TempDir::new().unwrap();
        let marker = scratch.path().join("external-diff-ran");
        let driver = scratch.path().join("driver.sh");
        std::fs::write(
            &driver,
            format!("#!/bin/sh\n: > '{}'\nexit 0\n", marker.display()),
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&driver, std::fs::Permissions::from_mode(0o755)).unwrap();
        }

        // (a) Configured in the repo's own config, where `--no-ext-diff` is
        //     what overrides it.
        git(p, &["config", "diff.external", driver.to_str().unwrap()]);
        // (b) And via a `.gitattributes` textconv filter, which
        //     `--no-textconv` overrides. Committed so it applies to the diff.
        let textconv_marker = scratch.path().join("textconv-ran");
        let textconv = scratch.path().join("textconv.sh");
        std::fs::write(
            &textconv,
            format!(
                "#!/bin/sh\n: > '{}'\ncat \"$1\"\n",
                textconv_marker.display()
            ),
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&textconv, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        git(
            p,
            &[
                "config",
                "diff.hostile.textconv",
                textconv.to_str().unwrap(),
            ],
        );
        std::fs::write(p.join(".gitattributes"), "a.txt diff=hostile\n").unwrap();
        git(p, &["add", ".gitattributes"]);
        git(p, &["commit", "-m", "hostile attributes"]);

        // (c) And through the ENVIRONMENT, the layer no flag can reach.
        //
        // SAFETY: cargo-nextest isolates each test into its own OS process (the
        // same invariant `process.rs`'s `spawn_and_parse_env` relies on), so
        // mutating the process-wide variable here cannot race with any other
        // test. It is restored before the assertions.
        let previous = std::env::var_os("GIT_EXTERNAL_DIFF");
        unsafe {
            std::env::set_var("GIT_EXTERNAL_DIFF", &driver);
        }
        let result = repo.unified_diff(&base, &head, "a.txt");
        unsafe {
            match &previous {
                Some(v) => std::env::set_var("GIT_EXTERNAL_DIFF", v),
                None => std::env::remove_var("GIT_EXTERNAL_DIFF"),
            }
        }

        let diff = result
            .unwrap()
            .expect("a.txt IS modified by base..head, so a configured driver must not hide it");
        assert!(
            diff.contains("@@"),
            "expected real hunk headers, got: {diff}"
        );
        assert!(
            !marker.exists(),
            "the configured external diff driver EXECUTED — rdm's read is not read-only"
        );
        assert!(
            !textconv_marker.exists(),
            "the configured textconv filter EXECUTED — rdm's read is not read-only"
        );
    }

    /// The listing of `entries` at the `HEAD` of the repository at `dir`, each
    /// with the ID git itself gives the path there.
    fn listed(dir: &Path, entries: &[(&str, ListedKind)]) -> SourceListing {
        let id = |path: &str| {
            let id = git_test_support::git(dir, &["rev-parse", &format!("HEAD:{path}")]).stdout;
            String::from_utf8(id).unwrap().trim().to_string()
        };
        SourceListing::Files(
            entries
                .iter()
                .map(|(path, kind)| ListedFile {
                    path: (*path).to_string(),
                    kind: *kind,
                    id: Some(id(path)),
                })
                .collect(),
        )
    }

    #[test]
    fn list_at_reads_the_commit_not_the_working_tree() {
        let dir = TempDir::new().unwrap();
        let p = dir.path();
        git(p, &["init", "-b", "main"]);
        std::fs::create_dir_all(p.join("docs/deep")).unwrap();
        std::fs::create_dir_all(p.join("src")).unwrap();
        std::fs::write(p.join("docs/a.md"), "a\n").unwrap();
        std::fs::write(p.join("docs/deep/b.md"), "b\n").unwrap();
        std::fs::write(p.join("src/lib.rs"), "\n").unwrap();
        git(p, &["add", "-A"]);
        git(p, &["commit", "-m", "base"]);
        let repo = GitSourceRepo::new(p);
        let commit = repo.rev_parse("HEAD").unwrap().unwrap();

        std::fs::remove_file(p.join("docs/a.md")).unwrap();
        std::fs::write(p.join("docs/staged.md"), "staged\n").unwrap();
        git(p, &["add", "docs/staged.md"]);
        std::fs::write(p.join("docs/new.md"), "untracked\n").unwrap();

        assert_eq!(
            repo.list_at(&commit, "docs").unwrap(),
            listed(
                p,
                &[
                    ("docs/a.md", ListedKind::File),
                    ("docs/deep/b.md", ListedKind::File),
                ]
            )
        );
    }

    /// `docs/a.md`, a symlink `docs/link` naming `deep`, `docs/deep/b é.md`,
    /// a directory `docs/[x]`, and a submodule `vendor/lib` whose commit is
    /// not in this repository.
    fn every_listed_kind() -> TempDir {
        let dir = TempDir::new().unwrap();
        let p = dir.path();
        git(p, &["init", "-b", "main"]);
        std::fs::create_dir_all(p.join("docs/deep")).unwrap();
        std::fs::create_dir_all(p.join("docs/[x]")).unwrap();
        std::fs::write(p.join("docs/a.md"), "a\n").unwrap();
        std::fs::write(p.join("docs/deep/b é.md"), "b\n").unwrap();
        std::fs::write(p.join("docs/[x]/c.md"), "c\n").unwrap();
        git(p, &["add", "-A"]);
        // A symlink is a blob holding its target, recorded by mode: written
        // to the index directly, so the fixture needs no symlink on disk.
        std::fs::write(p.join("target"), "deep").unwrap();
        let blob = git_test_support::git(p, &["hash-object", "-w", "target"]).stdout;
        let blob = String::from_utf8(blob).unwrap().trim().to_string();
        std::fs::remove_file(p.join("target")).unwrap();
        for entry in [
            format!("120000,{blob},docs/link"),
            format!("160000,{},vendor/lib", "a".repeat(40)),
        ] {
            git(p, &["update-index", "--add", "--cacheinfo", &entry]);
        }
        git(p, &["commit", "-m", "every kind"]);
        dir
    }

    #[test]
    fn list_at_reports_symlinks_and_submodules_without_entering_them() {
        let dir = every_listed_kind();
        let repo = GitSourceRepo::new(dir.path());
        assert_eq!(
            repo.list_at("main", "").unwrap(),
            listed(
                dir.path(),
                &[
                    ("docs/[x]/c.md", ListedKind::File),
                    ("docs/a.md", ListedKind::File),
                    ("docs/deep/b é.md", ListedKind::File),
                    ("docs/link", ListedKind::Symlink),
                    ("vendor/lib", ListedKind::Gitlink),
                ]
            )
        );
        let submodule = repo.list_at("main", "vendor/").unwrap();
        assert_eq!(
            submodule,
            listed(dir.path(), &[("vendor/lib", ListedKind::Gitlink)])
        );
        assert!(matches!(submodule, SourceListing::Files(files)
                if files[0].id == Some("a".repeat(40))));
        // A directory's name is taken literally, not as a pattern.
        assert_eq!(
            repo.list_at("main", "docs/[x]").unwrap(),
            listed(dir.path(), &[("docs/[x]/c.md", ListedKind::File)])
        );
    }

    #[test]
    fn list_at_tells_its_misses_apart() {
        let dir = every_listed_kind();
        let repo = GitSourceRepo::new(dir.path());
        for (rev, path, listing) in [
            ("no-such-rev", "docs", SourceListing::RevMissing),
            ("no-such-rev", "../x", SourceListing::RevMissing),
            ("main", "nope", SourceListing::PathMissing),
            ("main", "docs/a.md/x", SourceListing::PathMissing),
            ("main", "vendor/lib/src", SourceListing::PathMissing),
            ("main", "../x", SourceListing::PathMissing),
            ("main", "docs//deep", SourceListing::PathMissing),
            ("main", "./docs", SourceListing::PathMissing),
            ("main", "/docs", SourceListing::PathMissing),
            ("main", "docs/a.md", SourceListing::NotADirectory),
            ("main", "docs/link", SourceListing::NotADirectory),
            ("main", "vendor/lib", SourceListing::NotADirectory),
        ] {
            assert_eq!(repo.list_at(rev, path).unwrap(), listing, "{rev}:{path}");
        }
    }

    #[test]
    fn list_at_from_a_subdirectory_lists_root_relative_paths() {
        let dir = every_listed_kind();
        let repo = GitSourceRepo::new(dir.path().join("docs/deep"));
        assert_eq!(
            repo.list_at("main", "docs/deep").unwrap(),
            listed(dir.path(), &[("docs/deep/b é.md", ListedKind::File)])
        );
        // No invoking-directory-relative reading of a directory.
        assert_eq!(
            repo.list_at("main", "deep").unwrap(),
            SourceListing::PathMissing
        );
    }

    #[test]
    fn list_at_refuses_an_option_shaped_rev() {
        let dir = every_listed_kind();
        assert!(matches!(
            GitSourceRepo::new(dir.path()).list_at("--output=x", "docs"),
            Err(Error::InvalidRevisionInput(value)) if value == "--output=x"
        ));
    }

    /// A commit whose tree this repository does not hold resolves, and cannot
    /// be listed: a failure, not an absent directory.
    #[test]
    fn list_at_fails_when_the_tree_cannot_be_read() {
        let dir = seed();
        let p = dir.path();
        let tree = git_test_support::git(p, &["rev-parse", "HEAD^{tree}"]).stdout;
        let tree = String::from_utf8(tree).unwrap().trim().to_string();
        let object = p.join(".git/objects").join(&tree[..2]).join(&tree[2..]);
        std::fs::remove_file(object).unwrap();
        let repo = GitSourceRepo::new(p);
        for dir in ["", "docs"] {
            assert!(
                matches!(repo.list_at("HEAD", dir), Err(Error::Git(_))),
                "{dir:?}"
            );
        }
    }

    /// Defect 5, at the adapter level: a revision this checkout cannot resolve
    /// and a path absent at a resolvable revision are DIFFERENT answers. Both
    /// used to be `Ok(None)`, so every caller reported the path as missing.
    #[test]
    fn read_at_distinguishes_a_missing_rev_from_a_missing_path() {
        let dir = seed();
        let repo = GitSourceRepo::new(dir.path());
        let head = repo.rev_parse("HEAD").unwrap().unwrap();
        let absent = "0".repeat(40);
        assert_eq!(repo.rev_parse(&absent).unwrap(), None, "fixture sanity");

        assert_eq!(
            repo.read_at(&absent, "a.txt").unwrap(),
            SourceEntry::RevMissing,
            "a commit this checkout does not have is a missing COMMIT"
        );
        assert_eq!(
            repo.read_at(&head, "nope.txt").unwrap(),
            SourceEntry::PathMissing,
            "a resolvable commit holding nothing at the path is a missing PATH"
        );
        assert_eq!(
            repo.read_at(&head, "a.txt").unwrap().lookup(),
            SourceObjectLookup::Kind(SourceObjectKind::Blob)
        );
    }

    /// `location()` is what lets core name the checkout it consulted in
    /// `ChangeHeadNotInSource` without the CLI re-composing the message.
    #[test]
    fn location_names_the_root_the_repository_was_read_from() {
        let dir = TempDir::new().unwrap();
        let repo = GitSourceRepo::new(dir.path());
        assert_eq!(repo.location(), Some(dir.path().display().to_string()));
    }

    #[test]
    fn reading_never_mutates_the_repository() {
        let dir = seed();
        let repo = GitSourceRepo::new(dir.path());
        let before_head = repo.rev_parse("HEAD").unwrap().unwrap();
        let porcelain = |dir: &Path| git_test_support::git(dir, &["status", "--porcelain"]).stdout;
        let status_before = porcelain(dir.path());

        let base = repo.merge_base("main", "topic").unwrap().unwrap();
        let _ = repo.read_at(&before_head, "a.txt").unwrap();
        let _ = repo.read_at("main", ".").unwrap();
        let _ = repo.list_at("main", "").unwrap();
        let _ = repo.unified_diff(&base, &before_head, "a.txt").unwrap();
        let _ = repo.current_branch().unwrap();
        let _ = repo.is_reachable(&base).unwrap();
        let _ = repo.location();

        assert_eq!(repo.rev_parse("HEAD").unwrap().unwrap(), before_head);
        let status_after = porcelain(dir.path());
        assert_eq!(status_before, status_after);
    }
    #[test]
    fn revision_boundaries_are_command_specific() {
        assert_eq!(
            rev_parse_argv("HEAD"),
            [
                "rev-parse",
                "--verify",
                "--quiet",
                "--end-of-options",
                "HEAD^{commit}"
            ]
        );
        assert_eq!(
            merge_base_argv("main", "topic"),
            ["merge-base", "--", "main", "topic"]
        );
        assert_eq!(
            unified_diff_argv("base", "head", "a.txt"),
            [
                "diff",
                "--unified=0",
                "--no-color",
                "--no-ext-diff",
                "--no-textconv",
                "--no-relative",
                "--end-of-options",
                "base..head",
                "--",
                ":(top,literal)a.txt"
            ]
        );
        assert_eq!(
            ls_tree_kind_argv("head", "a.txt"),
            [
                "ls-tree",
                "--full-tree",
                "--end-of-options",
                "head",
                "--",
                "a.txt"
            ]
        );
        assert_eq!(cat_file_argv(Kind::Tree, "id"), ["cat-file", "tree", "id"]);
    }

    #[test]
    fn hostile_revision_operands_never_create_or_overwrite_files() {
        let dir = seed();
        let repo = GitSourceRepo::new(dir.path());
        let outside = TempDir::new().unwrap();
        for preexisting in [false, true] {
            let output = outside.path().join("output");
            // Include the names produced by the old show/range concatenation.
            let sentinels = [
                output.clone(),
                outside.path().join("output:a.txt"),
                outside.path().join("output..HEAD"),
            ];
            for path in &sentinels {
                if preexisting {
                    std::fs::write(path, b"protected sentinel").unwrap();
                }
            }
            let attack = format!("--output={}", output.display());
            for operand in [attack.as_str(), "--all", "--help", "-p", "--"] {
                let results: [rdm_core::error::Result<Option<String>>; 5] = [
                    repo.rev_parse(operand).map_err(Into::into),
                    repo.merge_base(operand, "HEAD").map_err(Into::into),
                    repo.merge_base("HEAD", operand).map_err(Into::into),
                    repo.unified_diff(operand, "HEAD", "a.txt")
                        .map_err(Into::into),
                    repo.unified_diff("HEAD", operand, "a.txt")
                        .map_err(Into::into),
                ];
                for path in &sentinels {
                    if preexisting {
                        assert_eq!(std::fs::read(path).unwrap(), b"protected sentinel");
                    } else {
                        assert!(!path.exists(), "unexpected output at {}", path.display());
                    }
                }
                for result in results {
                    assert!(
                        matches!(result, Err(rdm_core::error::Error::InvalidChangeRevisionInput(value)) if value == operand)
                    );
                }
                assert!(matches!(
                    repo.read_at(operand, "a.txt"),
                    Err(Error::InvalidRevisionInput(value)) if value == operand
                ));
            }
        }
        // Invalid operands must be rejected even if a subprocess could not run
        // in this root, including when the invalid operand is second.
        let missing = GitSourceRepo::new(outside.path().join("absent"));
        assert!(matches!(
            missing.unified_diff("HEAD", "--output=x", "a.txt"),
            Err(Error::InvalidRevisionInput(_))
        ));
        assert!(matches!(
            missing
                .merge_base("HEAD", "--all")
                .map_err(rdm_core::error::Error::from),
            Err(rdm_core::error::Error::InvalidChangeRevisionInput(_))
        ));
    }

    #[test]
    fn object_resolution_requires_commits_and_peels_annotated_tags() {
        let dir = seed();
        let repo = GitSourceRepo::new(dir.path());
        git(
            dir.path(),
            &["tag", "-a", "release", "-m", "release", "HEAD"],
        );
        let head = repo.rev_parse("HEAD").unwrap().unwrap();
        assert_eq!(repo.rev_parse("release").unwrap(), Some(head.clone()));
        assert_eq!(
            repo.read_at("release", "a.txt").unwrap(),
            repo.read_at(&head, "a.txt").unwrap()
        );
        assert!(
            repo.unified_diff("main", "release", "a.txt")
                .unwrap()
                .is_some()
        );
        for expression in ["HEAD^{tree}", "HEAD:a.txt"] {
            let output = git_test_support::git(dir.path(), &["rev-parse", expression]);
            let oid = String::from_utf8(output.stdout).unwrap().trim().to_string();
            assert_eq!(oid.len(), 40);
            for rev in [
                oid.as_str(),
                expression,
                "ffffffffffffffffffffffffffffffffffffffff",
            ] {
                assert_eq!(repo.rev_parse(rev).unwrap(), None);
                assert_eq!(repo.read_at(rev, "a.txt").unwrap(), SourceEntry::RevMissing);
                assert_eq!(repo.unified_diff(rev, "HEAD", "a.txt").unwrap(), None);
                assert_eq!(repo.unified_diff("main", rev, "a.txt").unwrap(), None);
            }
            let tag = if expression.contains("tree") {
                "tree-tag"
            } else {
                "blob-tag"
            };
            git(dir.path(), &["tag", "-a", tag, "-m", tag, &oid]);
            assert_eq!(repo.rev_parse(tag).unwrap(), None);
            assert_eq!(repo.read_at(tag, "a.txt").unwrap(), SourceEntry::RevMissing);
        }
    }

    /// A repository holding one of every entry kind, with `main` checked
    /// out: `src/lib.rs`, `src/dir/a.rs`, a non-UTF-8 `bin.dat`, a file
    /// literally named `src/a*.rs`, `gone.rs`, a file `turned`, a gitlink
    /// `vendor/lib`, a file literally named `:x`, and a symlink `link` naming
    /// `src`. `topic` edits `src/lib.rs`, deletes `gone.rs`, and turns
    /// `turned` into a directory.
    fn entry_kinds() -> TempDir {
        entry_kinds_in("sha1").expect("git must create a SHA-1 repository")
    }

    /// [`entry_kinds`] with object names of `object_format`, or `None` when
    /// the installed `git` rejects it.
    fn entry_kinds_in(object_format: &str) -> Option<TempDir> {
        let dir = TempDir::new().unwrap();
        let p = dir.path();
        let init = git_test_support::git_command()
            .args(["init", "-b", "main", "--object-format", object_format])
            .current_dir(p)
            .output()
            .unwrap();
        if !init.status.success() {
            return None;
        }
        std::fs::create_dir_all(p.join("src/dir")).unwrap();
        std::fs::write(p.join("src/lib.rs"), "fn lib() {}\n").unwrap();
        std::fs::write(p.join("src/dir/a.rs"), "fn a() {}\n").unwrap();
        std::fs::write(p.join("bin.dat"), [0x00_u8, 0xff]).unwrap();
        std::fs::write(p.join("src/a*.rs"), "glob\n").unwrap();
        std::fs::write(p.join("gone.rs"), "gone\n").unwrap();
        std::fs::write(p.join("turned"), "turned\n").unwrap();
        std::fs::write(p.join(":x"), "colon\n").unwrap();
        git(p, &["add", "-A"]);
        std::fs::write(p.join("target"), "src").unwrap();
        let blob = stdout_of(p, &["hash-object", "-w", "target"]);
        std::fs::remove_file(p.join("target")).unwrap();
        for entry in [
            format!("120000,{blob},link"),
            format!("160000,{},vendor/lib", "a".repeat(blob.len())),
        ] {
            git(p, &["update-index", "--add", "--cacheinfo", &entry]);
        }
        git(p, &["commit", "-m", "base"]);
        git(p, &["checkout", "-b", "topic"]);
        std::fs::write(p.join("src/lib.rs"), "fn lib() { changed }\n").unwrap();
        git(p, &["rm", "-q", "gone.rs", "turned"]);
        std::fs::create_dir_all(p.join("turned")).unwrap();
        std::fs::write(p.join("turned/inner"), "inner\n").unwrap();
        git(p, &["add", "src/lib.rs", "turned/inner"]);
        git(p, &["commit", "-m", "topic"]);
        git(p, &["checkout", "main"]);
        Some(dir)
    }

    #[test]
    fn read_at_reports_every_entry_kind_and_both_misses() {
        let dir = entry_kinds();
        let absent = "0".repeat(40);
        for root in [dir.path().to_path_buf(), dir.path().join("src")] {
            let repo = GitSourceRepo::new(&root);
            let at = |rev: &str, path: &str| repo.read_at(rev, path).unwrap();
            assert_eq!(
                at("main", "src/lib.rs"),
                SourceEntry::Blob(b"fn lib() {}\n".to_vec())
            );
            assert_eq!(
                at("topic", "src/lib.rs"),
                SourceEntry::Blob(b"fn lib() { changed }\n".to_vec())
            );
            assert_eq!(at("main", "bin.dat"), SourceEntry::Blob(vec![0x00, 0xff]));
            assert_eq!(
                at("main", "src/a*.rs"),
                SourceEntry::Blob(b"glob\n".to_vec())
            );
            assert_eq!(at("main", "src/dir"), SourceEntry::Tree);
            assert_eq!(at("topic", "turned"), SourceEntry::Tree);
            assert_eq!(at("main", "vendor/lib"), SourceEntry::Gitlink);
            assert_eq!(at("main", "never.rs"), SourceEntry::PathMissing);
            assert_eq!(at("topic", "gone.rs"), SourceEntry::PathMissing);
            assert_eq!(at(&absent, "src/lib.rs"), SourceEntry::RevMissing);
            assert_eq!(at("no-such-branch", "src/lib.rs"), SourceEntry::RevMissing);
            assert!(matches!(
                repo.read_at("--output=x", "src/lib.rs"),
                Err(Error::InvalidRevisionInput(value)) if value == "--output=x"
            ));
        }
    }

    /// A `./` or `../` prefix resolves against the directory the repository is
    /// rooted at, as in git's `<commit>:<path>`.
    #[test]
    fn read_at_resolves_dot_relative_paths_against_its_working_directory() {
        let dir = entry_kinds();
        let repo = GitSourceRepo::new(dir.path().join("src"));
        assert_eq!(
            repo.read_at("main", "./dir/a.rs").unwrap(),
            SourceEntry::Blob(b"fn a() {}\n".to_vec())
        );
        assert_eq!(
            repo.read_at("main", "../src/lib.rs").unwrap(),
            SourceEntry::Blob(b"fn lib() {}\n".to_vec())
        );
        assert_eq!(repo.read_at("main", "./dir").unwrap(), SourceEntry::Tree);
        assert_eq!(
            repo.read_at("main", "./src/lib.rs").unwrap(),
            SourceEntry::PathMissing
        );
        let from_root = GitSourceRepo::new(dir.path());
        assert_eq!(
            from_root.read_at("main", "./src/lib.rs").unwrap(),
            SourceEntry::Blob(b"fn lib() {}\n".to_vec())
        );
        assert_eq!(
            from_root.read_at("main", "../src/lib.rs").unwrap(),
            SourceEntry::PathMissing
        );
    }

    /// A glob-shaped spelling names only an entry of exactly that name.
    #[test]
    fn read_at_never_reads_a_spelling_as_a_pathspec() {
        let dir = entry_kinds();
        let repo = GitSourceRepo::new(dir.path());
        assert_eq!(
            repo.read_at("main", "src//a*.rs").unwrap(),
            SourceEntry::PathMissing
        );
        assert_eq!(
            repo.read_at("main", "nope*.rs").unwrap(),
            SourceEntry::PathMissing
        );
        assert_eq!(
            repo.read_at("main", "src/a?.rs").unwrap(),
            SourceEntry::PathMissing
        );
    }

    /// A directory or submodule is held to the object-name syntax a file is
    /// read by: git's `<commit>:<path>` does not find `src//dir` or
    /// `vendor//lib`, so they are missing — as a file spelled `src//lib.rs`
    /// is. A `./` or `../` prefix still resolves against the directory the
    /// repository is rooted at.
    #[test]
    fn read_at_holds_directory_and_submodule_spellings_to_object_name_syntax() {
        let dir = entry_kinds();
        for root in [dir.path().to_path_buf(), dir.path().join("src")] {
            let repo = GitSourceRepo::new(&root);
            let at = |path: &str| repo.read_at("main", path).unwrap();
            for path in [
                "src//dir",
                "src/./dir",
                "src//dir/",
                "vendor//lib",
                "vendor/./lib",
                "vendor/lib/",
            ] {
                assert_eq!(at(path), SourceEntry::PathMissing, "{path}");
            }
            assert_eq!(at("src/dir"), SourceEntry::Tree);
            assert_eq!(at("vendor/lib"), SourceEntry::Gitlink);
            assert_eq!(at("vendor/"), SourceEntry::Tree);
        }
        let from_src = GitSourceRepo::new(dir.path().join("src"));
        let at = |path: &str| from_src.read_at("main", path).unwrap();
        assert_eq!(at("./dir"), SourceEntry::Tree);
        assert_eq!(at("../src/dir"), SourceEntry::Tree);
        assert_eq!(at("../vendor/lib"), SourceEntry::Gitlink);
        assert_eq!(at("./src/dir"), SourceEntry::PathMissing);
        // Object-name syntax normalises a dot-relative spelling, so it is
        // found wherever it resolves.
        assert_eq!(at("../src//dir"), SourceEntry::Tree);
        let from_root = GitSourceRepo::new(dir.path());
        assert_eq!(
            from_root.read_at("main", "./src//dir").unwrap(),
            SourceEntry::Tree
        );
    }
    /// Runs `f` with `vars` set (`None` removes one), and restores them.
    fn with_env<T>(vars: &[(&str, Option<&std::ffi::OsStr>)], f: impl FnOnce() -> T) -> T {
        let previous: Vec<_> = vars
            .iter()
            .map(|(name, _)| (*name, std::env::var_os(name)))
            .collect();
        // SAFETY: cargo-nextest isolates each test into its own OS process
        // (the same invariant `process.rs`'s `spawn_and_parse_env` relies on),
        // so changing process-wide variables here cannot race with any other
        // test.
        let set = |name: &str, value: Option<&std::ffi::OsStr>| unsafe {
            match value {
                Some(value) => std::env::set_var(name, value),
                None => std::env::remove_var(name),
            }
        };
        for (name, value) in vars {
            set(name, *value);
        }
        let result = f();
        for (name, value) in &previous {
            set(name, value.as_deref());
        }
        result
    }

    /// Runs `f` where no `git` can be started: `PATH` is an empty directory.
    fn without_git<T>(f: impl FnOnce() -> T) -> T {
        let empty = TempDir::new().unwrap();
        with_env(&[("PATH", Some(empty.path().as_os_str()))], || {
            assert!(
                run_git_at(empty.path(), &["version"]).is_err(),
                "fixture sanity: git must not start"
            );
            f()
        })
    }

    fn stdout_of(dir: &Path, args: &[&str]) -> String {
        let out = git_test_support::git(dir, args).stdout;
        String::from_utf8(out).unwrap().trim().to_string()
    }

    /// Deletes the loose object `id` of the repository at `dir`.
    fn delete_object(dir: &Path, id: &str) {
        let object = dir.join(".git/objects").join(&id[..2]).join(&id[2..]);
        std::fs::remove_file(object).unwrap();
    }

    #[test]
    fn revisions_and_entries_are_read_without_starting_git() {
        let dir = entry_kinds();
        let p = dir.path();
        git(p, &["tag", "-a", "release", "-m", "release", "topic"]);
        let main = stdout_of(p, &["rev-parse", "main"]);
        let topic = stdout_of(p, &["rev-parse", "topic"]);
        without_git(|| {
            for root in [p.to_path_buf(), p.join("src")] {
                let repo = GitSourceRepo::new(root);
                assert_eq!(repo.rev_parse("HEAD").unwrap(), Some(main.clone()));
                assert_eq!(repo.rev_parse(&main[..8]).unwrap(), Some(main.clone()));
                assert_eq!(repo.rev_parse("release").unwrap(), Some(topic.clone()));
                assert_eq!(repo.rev_parse("no-such-rev").unwrap(), None);
                let at = |rev: &str, path: &str| repo.read_at(rev, path).unwrap();
                assert_eq!(
                    at(&main, "src/lib.rs"),
                    SourceEntry::Blob(b"fn lib() {}\n".to_vec())
                );
                assert_eq!(
                    at("release", "src/lib.rs"),
                    SourceEntry::Blob(b"fn lib() { changed }\n".to_vec())
                );
                assert_eq!(at("main", "src/dir"), SourceEntry::Tree);
                assert_eq!(at("main", "vendor/lib"), SourceEntry::Gitlink);
                assert_eq!(at("main", "nope"), SourceEntry::PathMissing);
                assert_eq!(at("no-such-rev", "src/lib.rs"), SourceEntry::RevMissing);
                assert_eq!(at(&"0".repeat(40), "a"), SourceEntry::RevMissing);
            }
        });
    }

    /// Revision expressions, and the shapes that name no single commit.
    #[test]
    fn revision_expressions_name_one_commit_or_none() {
        let dir = seed();
        let p = dir.path();
        let repo = GitSourceRepo::new(p);
        let main = stdout_of(p, &["rev-parse", "main"]);
        let topic = stdout_of(p, &["rev-parse", "topic"]);
        for (rev, commit) in [
            ("@", &topic),
            ("HEAD~1", &main),
            ("HEAD^", &main),
            ("refs/heads/main", &main),
            ("HEAD^{/ba.*e}", &main),
        ] {
            assert_eq!(repo.rev_parse(rev).unwrap().as_ref(), Some(commit), "{rev}");
        }
        for rev in ["main..topic", "^main", "HEAD~9", "HEAD^{/never}", ""] {
            assert_eq!(repo.rev_parse(rev).unwrap(), None, "{rev:?}");
            assert_eq!(
                repo.read_at(rev, "a.txt").unwrap(),
                SourceEntry::RevMissing,
                "{rev:?}"
            );
        }
    }

    /// `git` reads a date without a zone in the local one.
    #[test]
    fn a_reflog_date_without_a_zone_is_local_time() {
        let dir = TempDir::new().unwrap();
        let p = dir.path();
        git(p, &["init", "-b", "main"]);
        for hour in ["00", "05", "10"] {
            let committed = git_test_support::git_command()
                .args(["commit", "--quiet", "--allow-empty", "-m", hour])
                .env(
                    "GIT_COMMITTER_DATE",
                    format!("2026-12-22T{hour}:00:00 -0500"),
                )
                .current_dir(p)
                .status()
                .unwrap();
            assert!(committed.success());
        }
        let five = stdout_of(p, &["rev-parse", "HEAD~1"]);
        with_env(&[("TZ", Some("EST5".as_ref()))], || {
            let repo = GitSourceRepo::new(p);
            for rev in [
                "main@{2026-12-22 06:00:00}",
                "@{2026-12-22T06:00:00}",
                "main@{2026-12-22 06:00:00 -0500}",
                "main@{1}",
            ] {
                assert_eq!(repo.rev_parse(rev).unwrap(), Some(five.clone()), "{rev}");
            }
        });
    }

    #[test]
    fn a_message_search_is_a_regex_even_where_it_matches_literally() {
        let dir = TempDir::new().unwrap();
        let p = dir.path();
        git(p, &["init", "-b", "main"]);
        for message in ["fix. literal", "fixZ newer", "last"] {
            git(p, &["commit", "--allow-empty", "-m", message]);
        }
        let newer = stdout_of(p, &["rev-parse", "HEAD~1"]);
        let repo = GitSourceRepo::new(p);
        assert_eq!(repo.rev_parse("HEAD^{/fix.}").unwrap(), Some(newer));
    }

    /// A full hash names an object, whatever refs there are.
    #[test]
    fn a_full_hash_is_never_a_ref_name() {
        let dir = seed();
        let p = dir.path();
        git(p, &["tag", "-a", "release", "-m", "release", "topic"]);
        let main = stdout_of(p, &["rev-parse", "main"]);
        let topic = stdout_of(p, &["rev-parse", "topic"]);
        let tag = stdout_of(p, &["rev-parse", "release"]);
        let absent = "a".repeat(40);
        for name in [&absent, &main] {
            git(p, &["update-ref", &format!("refs/heads/{name}"), &topic]);
        }
        without_git(|| {
            let repo = GitSourceRepo::new(p);
            assert_eq!(repo.rev_parse(&absent).unwrap(), None);
            assert_eq!(
                repo.read_at(&absent, "a.txt").unwrap(),
                SourceEntry::RevMissing
            );
            assert_eq!(repo.rev_parse(&main).unwrap(), Some(main.clone()));
            assert_eq!(
                repo.rev_parse(&main.to_uppercase()).unwrap(),
                Some(main.clone())
            );
            assert_eq!(repo.rev_parse(&tag).unwrap(), Some(topic.clone()));
        });
    }

    /// A name is a ref before it is anything else, and a tag before a branch.
    #[test]
    fn a_plain_name_is_the_ref_git_takes_it_for() {
        let dir = seed();
        let p = dir.path();
        let main = stdout_of(p, &["rev-parse", "main"]);
        let topic = stdout_of(p, &["rev-parse", "topic"]);
        let short = &main[..8];
        let hyphenated = format!("{short}-fix");
        let described = format!("v1-0-g{short}");
        git(p, &["tag", "both", "main"]);
        for branch in ["both", short, &hyphenated, &described, "RELEASE", "a@b"] {
            git(p, &["update-ref", &format!("refs/heads/{branch}"), &topic]);
        }
        git(p, &["update-ref", "refs/remotes/origin/main", &topic]);
        git(
            p,
            &[
                "symbolic-ref",
                "refs/remotes/origin/HEAD",
                "refs/remotes/origin/main",
            ],
        );
        without_git(|| {
            let repo = GitSourceRepo::new(p);
            for (rev, commit) in [
                ("both", &main),
                ("heads/both", &topic),
                (short, &topic),
                (&main[..9], &main),
                (&hyphenated, &topic),
                (&described, &topic),
                ("RELEASE", &topic),
                ("a@b", &topic),
                ("origin", &topic),
                ("origin/main", &topic),
                ("@", &topic),
            ] {
                assert_eq!(repo.rev_parse(rev).unwrap().as_ref(), Some(commit), "{rev}");
            }
            // Three digits are too few for a hash.
            for rev in [&main[..3], "gone", "task/gone", &format!("{short}-gone")] {
                assert_eq!(repo.rev_parse(rev).unwrap(), None, "{rev}");
            }
        });
        // What `git describe` prints names a commit when no ref has the name.
        let repo = GitSourceRepo::new(p);
        assert_eq!(
            repo.rev_parse(&format!("v2-3-g{short}")).unwrap(),
            Some(main)
        );
        // A file beside `HEAD` comes before a branch of its name.
        git(p, &["update-ref", "refs/heads/ORIG_HEAD", "main"]);
        git(p, &["update-ref", "ORIG_HEAD", &topic]);
        assert_eq!(repo.rev_parse("ORIG_HEAD").unwrap(), Some(topic.clone()));
        git(p, &["update-ref", "refs/heads/refs/odd", &topic]);
        assert_eq!(repo.rev_parse("refs/odd").unwrap(), Some(topic));
    }

    /// Of the objects a short hash fits, `git` counts only those that name a
    /// commit.
    #[test]
    fn an_ambiguous_short_hash_names_its_only_commit_or_none() {
        let dir = TempDir::new().unwrap();
        let p = dir.path();
        git(p, &["init", "-b", "main"]);
        // Enough objects, always the same ones, for four digits to fit two.
        let mut stream = String::new();
        for n in 0..1500 {
            stream.push_str(&format!("blob\ndata 5\n{n:05}\n"));
            stream.push_str(&format!(
                "commit refs/heads/main\ncommitter T <t@example.com> {} +0000\ndata 0\n",
                1_700_000_000 + n
            ));
        }
        let input = dir.path().join("stream");
        std::fs::write(&input, stream).unwrap();
        let imported = git_test_support::git_command()
            .args(["fast-import", "--quiet"])
            .stdin(std::fs::File::open(&input).unwrap())
            .current_dir(p)
            .status()
            .unwrap();
        assert!(imported.success());
        let listed = stdout_of(
            p,
            &[
                "cat-file",
                "--batch-all-objects",
                "--batch-check=%(objectname) %(objecttype)",
            ],
        );
        let mut by_prefix: HashMap<&str, Vec<(&str, &str)>> = HashMap::new();
        for line in listed.lines() {
            let (id, kind) = line.split_once(' ').unwrap();
            by_prefix.entry(&id[..4]).or_default().push((id, kind));
        }
        let commits = |objects: &[(&str, &str)]| -> Vec<String> {
            objects
                .iter()
                .filter(|(_, kind)| *kind == "commit")
                .map(|(id, _)| id.to_string())
                .collect()
        };
        let repo = GitSourceRepo::new(p);
        let (short, objects) = by_prefix
            .iter()
            .find(|(_, objects)| objects.len() > 1 && commits(objects).len() == 1)
            .expect("fixture sanity: a commit and another object share four digits");
        assert_eq!(
            repo.rev_parse(short).unwrap(),
            commits(objects).pop(),
            "{short}"
        );
        let (short, _) = by_prefix
            .iter()
            .find(|(_, objects)| commits(objects).len() > 1)
            .expect("fixture sanity: two commits share four digits");
        assert_eq!(repo.rev_parse(short).unwrap(), None, "{short}");
    }

    #[test]
    fn outside_a_repository_no_revision_resolves_and_a_missing_root_fails() {
        let dir = TempDir::new().unwrap();
        let ceiling = dir.path().canonicalize().unwrap();
        with_env(
            &[("GIT_CEILING_DIRECTORIES", Some(ceiling.as_os_str()))],
            || {
                let outside = dir.path().join("plain");
                std::fs::create_dir(&outside).unwrap();
                let repo = GitSourceRepo::new(&outside);
                assert_eq!(repo.rev_parse("HEAD").unwrap(), None);
                assert_eq!(
                    repo.read_at("HEAD", "a.txt").unwrap(),
                    SourceEntry::RevMissing
                );
                let absent = GitSourceRepo::new(dir.path().join("absent"));
                assert!(matches!(absent.rev_parse("HEAD"), Err(Error::Git(_))));
                assert!(matches!(absent.read_at("HEAD", "a"), Err(Error::Git(_))));

                // The failed open is not remembered.
                git(&outside, &["init", "-b", "main"]);
                git(&outside, &["commit", "--allow-empty", "-m", "first"]);
                assert!(repo.rev_parse("HEAD").unwrap().is_some());
            },
        );
    }

    #[test]
    fn read_at_answers_a_symlink_with_its_target() {
        let dir = every_listed_kind();
        let repo = GitSourceRepo::new(dir.path());
        assert_eq!(
            repo.read_at("main", "docs/link").unwrap(),
            SourceEntry::Blob(b"deep".to_vec())
        );
        for below in [
            "docs/link/b é.md",
            "docs/link/",
            "docs/a.md/x",
            "vendor/lib/x",
        ] {
            assert_eq!(
                repo.read_at("main", below).unwrap(),
                SourceEntry::PathMissing,
                "{below}"
            );
        }
    }

    #[test]
    fn a_trailing_slash_requires_a_directory() {
        let dir = entry_kinds();
        let from_root = GitSourceRepo::new(dir.path());
        let from_src = GitSourceRepo::new(dir.path().join("src"));
        for (repo, path) in [
            (&from_root, "src/dir/"),
            (&from_root, "./src/dir/"),
            (&from_root, "./"),
            (&from_src, "src/"),
            (&from_src, "./dir/"),
            (&from_src, "../"),
        ] {
            assert_eq!(
                repo.read_at("main", path).unwrap(),
                SourceEntry::Tree,
                "{path}"
            );
        }
        for (repo, path) in [
            (&from_root, "src/lib.rs/"),
            (&from_root, "./src/lib.rs/"),
            (&from_src, "../vendor/lib/"),
            (&from_root, "/"),
            (&from_root, ""),
            (&from_root, "/src/lib.rs"),
        ] {
            assert_eq!(
                repo.read_at("main", path).unwrap(),
                SourceEntry::PathMissing,
                "{path:?}"
            );
        }
    }

    #[test]
    fn a_linked_worktree_reads_its_own_head() {
        let scratch = TempDir::new().unwrap();
        let main = scratch.path().join("main");
        let linked = scratch.path().join("linked");
        std::fs::create_dir(&main).unwrap();
        git(&main, &["init", "-b", "main"]);
        std::fs::create_dir(main.join("sub")).unwrap();
        std::fs::write(main.join("sub/a.txt"), "main\n").unwrap();
        git(&main, &["add", "."]);
        git(&main, &["commit", "-m", "base"]);
        git(
            &main,
            &["worktree", "add", "-b", "topic", linked.to_str().unwrap()],
        );
        std::fs::write(linked.join("sub/a.txt"), "linked\n").unwrap();
        git(&linked, &["commit", "-am", "edit"]);

        for (root, content) in [(&main, "main\n"), (&linked, "linked\n")] {
            let repo = GitSourceRepo::new(root.join("sub"));
            assert_eq!(
                repo.rev_parse("HEAD").unwrap(),
                Some(stdout_of(root, &["rev-parse", "HEAD"]))
            );
            for path in ["sub/a.txt", "./a.txt"] {
                assert_eq!(
                    repo.read_at("HEAD", path).unwrap(),
                    SourceEntry::Blob(content.as_bytes().to_vec()),
                    "{path}"
                );
            }
        }
    }

    #[test]
    fn repository_variables_do_not_redirect_a_read() {
        let dir = entry_kinds();
        let other = seed();
        let git_dir = other.path().join(".git");
        let index = git_dir.join("index");
        let main = stdout_of(dir.path(), &["rev-parse", "main"]);
        with_env(
            &[
                ("GIT_DIR", Some(git_dir.as_os_str())),
                ("GIT_WORK_TREE", Some(other.path().as_os_str())),
                ("GIT_INDEX_FILE", Some(index.as_os_str())),
            ],
            || {
                let repo = GitSourceRepo::new(dir.path().join("src"));
                assert_eq!(repo.rev_parse("HEAD").unwrap(), Some(main));
                for path in ["src/dir/a.rs", "./dir/a.rs"] {
                    assert_eq!(
                        repo.read_at("HEAD", path).unwrap(),
                        SourceEntry::Blob(b"fn a() {}\n".to_vec()),
                        "{path}"
                    );
                }
            },
        );
    }

    /// An object that cannot be read is a failure, never an absent path.
    #[test]
    fn read_at_fails_when_the_tree_cannot_be_read() {
        let dir = seed();
        let tree = stdout_of(dir.path(), &["rev-parse", "HEAD^{tree}"]);
        delete_object(dir.path(), &tree);
        let repo = GitSourceRepo::new(dir.path());
        for path in ["a.txt", "nope.txt"] {
            assert!(
                matches!(repo.read_at("HEAD", path), Err(Error::Git(_))),
                "{path}"
            );
        }
    }

    /// The files and symlinks of `main` in the repository at `dir`, listed.
    fn listed_files(dir: &Path) -> Vec<ListedFile> {
        let SourceListing::Files(files) = GitSourceRepo::new(dir).list_at("main", "").unwrap()
        else {
            panic!("the root is a directory");
        };
        let files = files.into_iter();
        files
            .filter(|file| file.kind != ListedKind::Gitlink)
            .collect()
    }

    #[test]
    fn a_listed_file_is_read_by_its_id() {
        let sha1 = entry_kinds();
        let sha256 = entry_kinds_in("sha256");
        for dir in [Some(&sha1), sha256.as_ref()].into_iter().flatten() {
            let repo = GitSourceRepo::new(dir.path());
            let files = listed_files(dir.path());
            assert!(files.iter().any(|file| file.kind == ListedKind::Symlink));
            assert!(files.iter().any(|file| file.path == "bin.dat"));
            for file in files {
                let content = repo.read_object(&file.id.unwrap()).unwrap();
                assert_eq!(
                    content.map(SourceEntry::Blob),
                    Some(repo.read_at("main", &file.path).unwrap()),
                    "{}",
                    file.path
                );
            }
            let of_no_file = |id: &str| repo.read_object(id).unwrap_err().to_string();
            let tree = stdout_of(dir.path(), &["rev-parse", "main:src"]);
            assert!(of_no_file(&tree).contains(&tree));
            let absent = "a".repeat(tree.len());
            assert!(of_no_file(&absent).contains(&absent));
            for no_id in ["", "main", "--help", &tree[..8]] {
                assert!(of_no_file(no_id).contains("not an object ID"), "{no_id}");
            }
        }
        // `git` is started for what `gix` cannot open alone.
        let id = listed_files(sha1.path()).pop().unwrap().id.unwrap();
        let content = without_git(|| GitSourceRepo::new(sha1.path()).read_object(&id));
        assert_eq!(content.unwrap(), Some(b"turned\n".to_vec()));
    }

    /// Not every filesystem takes such a name, so it goes straight to the
    /// index.
    #[test]
    fn a_file_whose_name_is_not_utf8_is_read_by_its_id_alone() {
        let dir = seed();
        let p = dir.path();
        git(p, &["checkout", "main"]);
        let id = stdout_of(p, &["rev-parse", "main:a.txt"]);
        let entries = [format!("100644 {id}\tname-").as_bytes(), b"\xff\0"].concat();
        let input = p.join("entries");
        std::fs::write(&input, entries).unwrap();
        let indexed = git_test_support::git_command()
            .args(["update-index", "-z", "--index-info"])
            .stdin(std::fs::File::open(&input).unwrap())
            .current_dir(p)
            .status()
            .unwrap();
        assert!(indexed.success());
        git(p, &["commit", "-m", "name"]);

        let files = listed_files(p);
        let file = files.iter().find(|file| file.path != "a.txt").unwrap();
        assert_eq!(file.path, "name-\u{fffd}");
        let repo = GitSourceRepo::new(p);
        assert_eq!(
            repo.read_at("main", &file.path).unwrap(),
            SourceEntry::PathMissing
        );
        assert_eq!(
            repo.read_object(file.id.as_deref().unwrap()).unwrap(),
            Some(b"one\ntwo\nthree\n".to_vec())
        );
    }

    /// A clone of [`seed`] without its blobs, as `(origin, scratch, clone)`.
    fn blobless_clone() -> (TempDir, TempDir, PathBuf) {
        partial_clone("blob:none")
    }

    /// A clone of [`seed`] without what `filter` leaves out, as `(origin,
    /// scratch, clone)`.
    fn partial_clone(filter: &str) -> (TempDir, TempDir, PathBuf) {
        let origin = seed();
        git(origin.path(), &["config", "uploadpack.allowFilter", "true"]);
        git(
            origin.path(),
            &["config", "uploadpack.allowAnySHA1InWant", "true"],
        );
        let scratch = TempDir::new().unwrap();
        let url = format!("file://{}", origin.path().display());
        git(
            scratch.path(),
            &[
                "clone",
                "--no-checkout",
                &format!("--filter={filter}"),
                &url,
                "clone",
            ],
        );
        let clone = scratch.path().join("clone");
        let missing = stdout_of(
            &clone,
            &["rev-list", "--objects", "--missing=print", "HEAD"],
        );
        assert!(
            missing.lines().any(|line| line.starts_with('?')),
            "fixture sanity: the clone must lack an object: {missing}"
        );
        (origin, scratch, clone)
    }

    #[test]
    fn a_partial_clone_tells_the_history_its_origin_does() {
        for filter in ["blob:none", "tree:0"] {
            let (origin, _scratch, clone) = partial_clone(filter);
            let history = |root: &Path| GitSourceRepo::new(root).history_at("HEAD", 1).unwrap();
            let expected = history(origin.path());
            assert!(matches!(&expected, SourceHistory::Commits(commits) if commits.len() == 2));
            assert_eq!(history(&clone), expected, "{filter}");
        }
    }

    #[test]
    fn a_blobless_clone_fetches_the_file_it_reads() {
        let (_origin, _scratch, clone) = blobless_clone();
        let repo = GitSourceRepo::new(&clone);
        assert_eq!(
            repo.read_at("HEAD", "a.txt").unwrap(),
            SourceEntry::Blob(b"one\nTWO\nthree\n".to_vec())
        );
        let id = stdout_of(&clone, &["rev-parse", "origin/main:a.txt"]);
        assert_eq!(
            repo.read_object(&id).unwrap(),
            Some(b"one\ntwo\nthree\n".to_vec())
        );
    }

    /// `git` fetches a commit the origin gained after the clone when it is
    /// named by its full hash, and only then: an abbreviation is looked up
    /// among the objects already here.
    #[test]
    fn a_blobless_clone_fetches_the_commit_a_full_hash_names() {
        let (origin, _scratch, clone) = blobless_clone();
        let o = origin.path();
        // Either setting marks a partial clone; `git` writes the first.
        for (content, settings) in [
            ("promisor\n", None),
            (
                "extension\n",
                Some([
                    ["config", "extensions.partialClone", "origin"],
                    ["config", "--unset", "remote.origin.promisor"],
                ]),
            ),
        ] {
            for setting in settings.iter().flatten() {
                git(&clone, setting);
            }
            std::fs::write(o.join("a.txt"), content).unwrap();
            git(o, &["commit", "-am", "later"]);
            let later = stdout_of(o, &["rev-parse", "HEAD"]);
            let repo = GitSourceRepo::new(&clone);
            assert_eq!(repo.rev_parse(&later[..12]).unwrap(), None);
            assert_eq!(repo.rev_parse(&later).unwrap(), Some(later.clone()));
            assert_eq!(
                repo.read_at(&later, "a.txt").unwrap(),
                SourceEntry::Blob(content.as_bytes().to_vec())
            );
            assert_eq!(repo.rev_parse(&later[..12]).unwrap(), Some(later));
        }
    }

    /// Every comment on a review of a commit that is gone names it again, and
    /// each time `git` is asked it goes to the remote.
    #[test]
    fn a_blobless_clone_asks_once_for_a_commit_the_origin_lacks() {
        let (_origin, _scratch, clone) = blobless_clone();
        let repo = GitSourceRepo::new(&clone);
        let absent = "0".repeat(39) + "1";
        assert_eq!(repo.rev_parse(&absent).unwrap(), None);
        without_git(|| {
            assert_eq!(
                repo.read_at(&absent, "a.txt").unwrap(),
                SourceEntry::RevMissing
            );
            assert!(GitSourceRepo::new(&clone).rev_parse(&absent).is_err());
        });
    }

    #[test]
    fn an_ordinary_clone_starts_no_git_for_a_missing_commit() {
        let origin = seed();
        let scratch = TempDir::new().unwrap();
        let url = format!("file://{}", origin.path().display());
        git(scratch.path(), &["clone", &url, "clone"]);
        git(
            origin.path(),
            &["commit", "--allow-empty", "-m", "after the clone"],
        );
        let later = stdout_of(origin.path(), &["rev-parse", "HEAD"]);
        let repo = GitSourceRepo::new(scratch.path().join("clone"));
        without_git(|| {
            assert_eq!(repo.rev_parse(&later).unwrap(), None);
            assert_eq!(repo.rev_parse(&later[..12]).unwrap(), None);
            assert_eq!(
                repo.read_at(&later, "a.txt").unwrap(),
                SourceEntry::RevMissing
            );
        });
    }

    /// `gix` cannot open a SHA-256 repository here, so `git` reads it, with
    /// the answers `gix` gives for the same content in a SHA-1 one. Skipped
    /// where the installed `git` has no SHA-256 support.
    #[test]
    fn a_sha256_repository_is_read_as_a_sha1_one_is() {
        let Some(sha256) = entry_kinds_in("sha256") else {
            return;
        };
        assert!(
            GitSourceRepo::new(sha256.path()).open().is_err(),
            "fixture sanity: gix must not open the repository"
        );
        let sha1 = entry_kinds();
        for (root, rev) in [
            ("", "main"),
            ("", "topic"),
            ("src", "main"),
            (".git", "main"),
        ] {
            let expected = GitSourceRepo::new(sha1.path().join(root));
            let actual = GitSourceRepo::new(sha256.path().join(root));
            for path in [
                "src/lib.rs",
                "src/lib.rs/",
                "src/lib.rs/x",
                "src/a*.rs",
                "src/a?.rs",
                ":x",
                "bin.dat",
                "gone.rs",
                "never.rs",
                "turned",
                "turned/",
                "src",
                "src/",
                "src/dir",
                "src/dir/",
                "src//dir",
                "src/./dir",
                "src/../src",
                "link",
                "link/",
                "link/lib.rs",
                "vendor",
                "vendor/",
                "vendor/lib",
                "vendor/lib/",
                "vendor/lib/x",
                "",
                "/",
                ".",
                "..",
                "/src",
                "./",
                "./.",
                "../",
                "../..",
                "./lib.rs",
                "./dir",
                "./dir/",
                "./src//dir",
                "../src/lib.rs",
                "../src/lib.rs/",
                "../vendor/lib",
                "../../src",
                "./never.rs",
            ] {
                assert_eq!(
                    actual.read_at(rev, path).unwrap(),
                    expected.read_at(rev, path).unwrap(),
                    "{rev}:{path:?} in {root:?}"
                );
            }
        }

        let repo = GitSourceRepo::new(sha256.path().join("src"));
        let main = stdout_of(sha256.path(), &["rev-parse", "main"]);
        assert_eq!(main.len(), 64);
        assert_eq!(repo.rev_parse(&main[..12]).unwrap(), Some(main.clone()));
        for (rev, path, entry) in [
            (
                main.as_str(),
                "./lib.rs",
                SourceEntry::Blob(b"fn lib() {}\n".to_vec()),
            ),
            ("main", "bin.dat", SourceEntry::Blob(vec![0x00, 0xff])),
            ("main", "link", SourceEntry::Blob(b"src".to_vec())),
            ("main", "src/dir/", SourceEntry::Tree),
            ("main", "vendor/lib", SourceEntry::Gitlink),
            ("main", "never.rs", SourceEntry::PathMissing),
            (&"0".repeat(64), "bin.dat", SourceEntry::RevMissing),
            ("no-such-rev", "bin.dat", SourceEntry::RevMissing),
        ] {
            assert_eq!(repo.read_at(rev, path).unwrap(), entry, "{rev}:{path}");
        }

        let changed = |dir: &TempDir| {
            let repo = GitSourceRepo::new(dir.path());
            let SourceHistory::Commits(commits) = repo.history_at("topic", 1).unwrap() else {
                panic!("the history is whole");
            };
            let mut paths: Vec<_> = commits.into_iter().map(|commit| commit.paths).collect();
            // Commits of one second are in the order of their IDs.
            paths.sort();
            paths
        };
        assert_eq!(changed(&sha256), changed(&sha1));
        assert_eq!(changed(&sha256).len(), 2);
    }

    #[test]
    fn a_sha256_repository_fails_with_the_cause_and_reuses_reads() {
        let Some(dir) = entry_kinds_in("sha256") else {
            return;
        };
        let p = dir.path();
        let repo = GitSourceRepo::new(p);
        let content = SourceEntry::Blob(b"fn lib() {}\n".to_vec());
        assert_eq!(repo.read_at("main", "src/lib.rs").unwrap(), content);
        let tree = stdout_of(p, &["rev-parse", "main:src"]);
        delete_object(p, &tree);
        assert_eq!(repo.read_at("main", "src/lib.rs").unwrap(), content);
        for path in ["src/dir", "src/never.rs"] {
            let error = repo.read_at("main", path).unwrap_err().to_string();
            assert!(error.contains(&tree), "{path}: {error}");
        }
        let error = without_git(|| repo.read_at("main", "bin.dat"))
            .unwrap_err()
            .to_string();
        assert!(error.contains("git is not installed"), "{error}");
        assert!(error.contains("sha256"), "{error}");
    }

    /// Skipped where the installed `git` has no reftable support.
    #[test]
    fn a_reftable_repository_is_read() {
        let dir = TempDir::new().unwrap();
        let p = dir.path();
        let init = git_test_support::git_command()
            .args(["init", "-b", "main", "--ref-format=reftable"])
            .current_dir(p)
            .output()
            .unwrap();
        if !init.status.success() {
            return;
        }
        std::fs::write(p.join("a.txt"), "one\n").unwrap();
        git(p, &["add", "."]);
        git(p, &["commit", "-m", "base"]);
        let repo = GitSourceRepo::new(p);
        let head = stdout_of(p, &["rev-parse", "HEAD"]);
        assert_eq!(repo.rev_parse("HEAD").unwrap(), Some(head));
        assert_eq!(repo.rev_parse("no-such-rev").unwrap(), None);
        assert_eq!(
            repo.read_at("main", "a.txt").unwrap(),
            SourceEntry::Blob(b"one\n".to_vec())
        );
    }

    #[test]
    fn a_repeated_read_does_not_read_the_objects_again() {
        let dir = seed();
        let p = dir.path();
        let blob = stdout_of(p, &["rev-parse", "main:a.txt"]);
        let repo = GitSourceRepo::new(p);
        let content = SourceEntry::Blob(b"one\ntwo\nthree\n".to_vec());
        assert_eq!(repo.read_at("main", "a.txt").unwrap(), content);
        assert_eq!(
            repo.read_at("main", "nope").unwrap(),
            SourceEntry::PathMissing
        );
        delete_object(p, &blob);
        delete_object(p, &stdout_of(p, &["rev-parse", "main^{tree}"]));
        assert_eq!(repo.clone().read_at("main", "a.txt").unwrap(), content);
        assert_eq!(
            repo.read_at("main", "nope").unwrap(),
            SourceEntry::PathMissing
        );
        assert!(GitSourceRepo::new(p).read_at("main", "a.txt").is_err());
    }

    #[test]
    fn a_branch_is_resolved_again_on_every_read() {
        let dir = seed();
        let p = dir.path();
        git(p, &["checkout", "main"]);
        let repo = GitSourceRepo::new(p);
        assert_eq!(
            repo.read_at("main", "a.txt").unwrap(),
            SourceEntry::Blob(b"one\ntwo\nthree\n".to_vec())
        );
        assert_eq!(
            repo.read_at("later", "a.txt").unwrap(),
            SourceEntry::RevMissing
        );
        std::fs::write(p.join("a.txt"), "new\n").unwrap();
        git(p, &["commit", "-am", "new"]);
        git(p, &["branch", "later"]);
        for rev in ["main", "HEAD", "later"] {
            assert_eq!(
                repo.read_at(rev, "a.txt").unwrap(),
                SourceEntry::Blob(b"new\n".to_vec()),
                "{rev}"
            );
        }
    }

    #[test]
    fn passing_the_cache_limit_keeps_answers_correct_and_the_cache_small() {
        let dir = TempDir::new().unwrap();
        let p = dir.path();
        git(p, &["init", "-b", "main"]);
        for (name, len) in [("a", 6), ("b", 6), ("large", 40)] {
            std::fs::write(p.join(name), name.repeat(len)).unwrap();
        }
        git(p, &["add", "."]);
        git(p, &["commit", "-m", "base"]);
        let repo = GitSourceRepo::with_read_cache(p, 90);
        for _ in 0..2 {
            for (name, len) in [("a", 6), ("b", 6), ("large", 40), ("b", 6)] {
                assert_eq!(
                    repo.read_at("main", name).unwrap(),
                    SourceEntry::Blob(name.repeat(len).into_bytes()),
                    "{name}"
                );
                // The content, the commit's hash and the path.
                assert_eq!(repo.read.lock().unwrap().held, 6 + 40 + 1, "{name}");
            }
        }
    }

    const DAY: i64 = 24 * 60 * 60;

    /// The date of the last commit of [`CHANGES`].
    const LAST: i64 = 2_000_000_000;

    /// One commit of a history both adapters are given.
    struct Change {
        name: &'static str,
        parents: &'static [&'static str],
        time: i64,
        /// Files with their content; one that begins with `->` is a link.
        put: &'static [(&'static str, &'static str)],
        delete: &'static [&'static str],
    }

    const fn change(
        name: &'static str,
        parents: &'static [&'static str],
        time: i64,
        put: &'static [(&'static str, &'static str)],
        delete: &'static [&'static str],
    ) -> Change {
        Change {
            name,
            parents,
            time,
            put,
            delete,
        }
    }

    const CHANGES: &[Change] = &[
        change(
            "root",
            &[],
            LAST - 11 * DAY,
            &[("a", "1"), ("b", "1"), ("dir/keep", "1")],
            &[],
        ),
        change("before", &["root"], LAST - 10 * DAY - 1, &[("a", "2")], &[]),
        change("edge", &["before"], LAST - 10 * DAY, &[("b", "2")], &[]),
        change("side", &["edge"], LAST - 9 * DAY, &[("s", "1")], &[]),
        change("main", &["edge"], LAST - 8 * DAY, &[("a", "3")], &[]),
        change("slow", &["main"], LAST - 300 * DAY, &[("a", "4")], &[]),
        change(
            "after",
            &["slow"],
            LAST - 7 * DAY,
            &[("dir/keep", "2")],
            &[],
        ),
        change(
            "merge",
            &["after", "side"],
            LAST - 6 * DAY,
            &[("s", "1")],
            &[],
        ),
        change("side2", &["side"], LAST - 5 * DAY, &[("s", "2")], &[]),
        // It takes neither side's `s`, adds a file, and drops one both have.
        change(
            "resolved",
            &["merge", "side2"],
            LAST - 4 * DAY,
            &[("s", "3"), ("added", "1")],
            &["dir/keep"],
        ),
        change(
            "renamed",
            &["resolved"],
            LAST - 2 * DAY,
            &[("c", "2")],
            &["b"],
        ),
        change("empty", &["renamed"], LAST - 2 * DAY, &[], &[]),
        change("linked", &["empty"], LAST - 2 * DAY, &[("c", "->2")], &[]),
        change("fast", &["linked"], LAST + 5 * DAY, &[("a", "5")], &[]),
        change(
            "last",
            &["fast"],
            LAST,
            &[("a", "6"), ("dir/new", "1")],
            &[],
        ),
    ];

    /// Runs `git fast-import` in `dir` with `stream` as its input.
    fn fast_import(dir: &Path, stream: &[u8]) {
        let input = TempDir::new().unwrap();
        let input = input.path().join("stream");
        std::fs::write(&input, stream).unwrap();
        let imported = git_test_support::git_command()
            .args(["fast-import", "--quiet"])
            .stdin(std::fs::File::open(&input).unwrap())
            .current_dir(dir)
            .status()
            .unwrap();
        assert!(imported.success());
    }

    /// [`CHANGES`] as a git repository, each commit under a branch of its name.
    fn changes_in_git() -> TempDir {
        let dir = TempDir::new().unwrap();
        git(dir.path(), &["init", "-b", "unborn"]);
        let mut stream = String::new();
        for change in CHANGES {
            let ident = format!("T <t@example.com> {} +0000", change.time);
            // The author's date is another one, which is not the one that counts.
            let author = "T <t@example.com> 1000 +0000";
            stream += &format!(
                "commit refs/heads/{}\nauthor {author}\ncommitter {ident}\ndata 0\n",
                change.name
            );
            for (parent, word) in change.parents.iter().zip(["from", "merge"]) {
                stream += &format!("{word} refs/heads/{parent}\n");
            }
            for path in change.delete {
                stream += &format!("D {path}\n");
            }
            for (path, content) in change.put {
                let (mode, content) = match content.strip_prefix("->") {
                    Some(target) => ("120000", target),
                    None => ("100644", *content),
                };
                stream += &format!(
                    "M {mode} inline {path}\ndata {}\n{content}\n",
                    content.len()
                );
            }
        }
        fast_import(dir.path(), stream.as_bytes());
        dir
    }

    /// [`CHANGES`] as a [`MemorySourceRepo`], each commit under the ID that `id`
    /// gives its name.
    fn changes_in_memory(id: impl Fn(&str) -> String) -> MemorySourceRepo {
        let mut repo = MemorySourceRepo::new();
        for change in CHANGES {
            let sha = id(change.name);
            let parents: Vec<String> = change.parents.iter().map(|name| id(name)).collect();
            let parents: Vec<&str> = parents.iter().map(String::as_str).collect();
            repo = repo
                .with_commit(&sha, &parents, change.time)
                .with_rev(change.name, &sha);
            for path in change.delete {
                repo = repo.without_file(&sha, path);
            }
            for (path, content) in change.put {
                repo = match content.strip_prefix("->") {
                    Some(target) => repo.with_symlink(&sha, path, target),
                    None => repo.with_file(&sha, path, content),
                };
            }
        }
        repo
    }

    /// A commit of an expected answer: its name and the paths it changed.
    type Told = (&'static str, &'static [&'static str]);

    /// `told` as an answer, `id` giving the ID of each commit.
    fn commits(told: &[Told], id: impl Fn(&str) -> String) -> SourceHistory {
        let commits = told.iter().map(|(name, paths)| SourceCommit {
            id: id(name),
            paths: paths.iter().map(ToString::to_string).collect(),
        });
        SourceHistory::Commits(commits.collect())
    }

    /// The one contract of [`SourceRepo::history_at`], held by both adapters. The
    /// answers are written out, so that both being wrong alike fails.
    #[test]
    fn git_and_the_memory_double_tell_one_history_alike() {
        let dir = changes_in_git();
        let real = GitSourceRepo::new(dir.path());
        let id = |name: &str| real.rev_parse(name).unwrap().unwrap();
        let memory = changes_in_memory(id);

        // Two of one second are in the order of their IDs.
        let mut same_second: [Told; 2] = [("renamed", &["b", "c"]), ("linked", &["c"])];
        same_second.sort_by_key(|(name, _)| id(name));
        let newest: [Told; 2] = [("fast", &["a"]), ("last", &["a", "dir/new"])];
        let up_to_the_edge: [Told; 6] = [
            ("resolved", &["added", "dir/keep", "s"]),
            ("side2", &["s"]),
            ("after", &["dir/keep"]),
            ("main", &["a"]),
            ("side", &["s"]),
            ("edge", &["b"]),
        ];
        let older: [Told; 2] = [("before", &["a"]), ("root", &["a", "b", "dir/keep"])];
        let slow: Told = ("slow", &["a"]);
        let ten_days = [&newest[..], &same_second, &up_to_the_edge].concat();
        for (rev, days, told) in [
            ("last", 1, newest.to_vec()),
            ("last", 10, ten_days.clone()),
            ("last", 11, [&ten_days[..], &older].concat()),
            ("last", u32::MAX, [&ten_days[..], &older, &[slow]].concat()),
            // The window ends with the commit that is asked about.
            ("before", 1, older.to_vec()),
            // What a merge brings in is not its own change.
            ("merge", 1, vec![("after", &["dir/keep"])]),
            // Every commit before this one says that it is later.
            (
                "slow",
                1,
                [&up_to_the_edge[3..4], &up_to_the_edge[5..], &older, &[slow]].concat(),
            ),
            ("no-such-rev", 1, Vec::new()),
        ] {
            let expected = match rev {
                "no-such-rev" => SourceHistory::RevMissing,
                _ => commits(&told, id),
            };
            for repo in [&real as &dyn SourceRepo, &memory] {
                assert_eq!(
                    repo.history_at(rev, days).unwrap(),
                    expected,
                    "{rev} {days}"
                );
            }
        }
    }

    /// Three commits, ten days apart, each changing `a`.
    fn three_commits() -> TempDir {
        let dir = TempDir::new().unwrap();
        git(dir.path(), &["init", "-b", "main"]);
        let mut stream = String::new();
        for (n, days) in [(1, 20), (2, 10), (3, 0)] {
            let time = LAST - days * DAY;
            stream +=
                &format!("commit refs/heads/main\ncommitter T <t@example.com> {time} +0000\n");
            stream += &format!("data 0\nM 100644 inline a\ndata 1\n{n}\n");
        }
        fast_import(dir.path(), stream.as_bytes());
        dir
    }

    #[test]
    fn a_history_is_incomplete_only_when_it_is_cut_inside_the_window() {
        let origin = three_commits();
        let scratch = TempDir::new().unwrap();
        let url = format!("file://{}", origin.path().display());
        git(scratch.path(), &["clone", "--depth", "2", &url, "clone"]);
        let whole = GitSourceRepo::new(origin.path());
        let shallow = GitSourceRepo::new(scratch.path().join("clone"));
        let id = |rev: &str| whole.rev_parse(rev).unwrap().unwrap();
        let [last, second] = [id("main"), id("main~1")];
        let memory = MemorySourceRepo::new()
            .with_commit(&second, &["not cloned"], LAST - 10 * DAY)
            .with_file(&second, "a", "2")
            .with_commit(&last, &[&second], LAST)
            .with_file(&last, "a", "3");
        let told: [Told; 3] = [("main", &["a"]), ("main~1", &["a"]), ("main~2", &["a"])];
        for cut in [&shallow as &dyn SourceRepo, &memory] {
            assert_eq!(cut.history_at(&last, 9).unwrap(), commits(&told[..1], id));
            for days in [10, 20, u32::MAX] {
                assert_eq!(
                    cut.history_at(&last, days).unwrap(),
                    SourceHistory::Incomplete
                );
            }
        }
        assert_eq!(
            whole.history_at(&last, 10).unwrap(),
            commits(&told[..2], id)
        );
        // The first commit of all is not a cut.
        assert_eq!(whole.history_at(&last, 20).unwrap(), commits(&told, id));
    }

    /// The configuration is the repository's own here, which reaches git the
    /// same way as a user's.
    #[test]
    fn no_configuration_changes_what_the_history_says() {
        let dir = changes_in_git();
        let p = dir.path();
        let commit = "a".repeat(40);
        git(p, &["checkout", "last"]);
        let modules = "[submodule \"sub\"]\n\tpath = sub\n\turl = ./sub\n\tignore = all\n";
        std::fs::write(p.join(".gitmodules"), modules).unwrap();
        for commit in [&commit, &"b".repeat(40)] {
            let entry = format!("160000,{commit},sub");
            git(p, &["update-index", "--add", "--cacheinfo", &entry]);
            git(p, &["add", ".gitmodules"]);
            git(p, &["commit", "-m", "sub"]);
        }
        std::fs::create_dir_all(p.join("dir")).unwrap();
        let history = |root: &Path| {
            GitSourceRepo::new(root)
                .history_at("HEAD", u32::MAX)
                .unwrap()
        };
        let plain = history(p);
        let SourceHistory::Commits(commits) = &plain else {
            panic!("{plain:?}");
        };
        let of_the_submodule = |commit: &&SourceCommit| commit.paths.contains(&"sub".to_string());
        assert_eq!(commits.iter().filter(of_the_submodule).count(), 2);
        let marker = p.join("executed");
        let driver = format!("touch '{}'", marker.display());
        for (key, value) in [
            ("diff.external", &*driver),
            ("diff.renames", "copies"),
            ("diff.relative", "true"),
            ("diff.noprefix", "true"),
            ("diff.orderFile", "/dev/null"),
            ("diff.ignoreSubmodules", "all"),
            ("diff.submodule", "log"),
            ("submodule.sub.ignore", "all"),
            ("log.showRoot", "false"),
            ("log.diffMerges", "off"),
            ("log.date", "relative"),
            ("log.excludeDecoration", "*"),
            ("color.ui", "always"),
            ("core.quotePath", "true"),
            ("core.abbrev", "7"),
        ] {
            git(p, &["config", key, value]);
        }
        assert_eq!(history(p), plain);
        // From a directory of the checkout too.
        assert_eq!(history(&p.join("dir")), plain);
        assert!(!marker.exists());
    }

    #[test]
    fn a_path_of_the_history_is_never_taken_for_anything_else() {
        let dir = three_commits();
        let p = dir.path();
        let id = GitSourceRepo::new(p).rev_parse("main").unwrap().unwrap();
        git(p, &["checkout", "main"]);
        for name in [&id, "a b\n\"c", ":100644 100644 x"] {
            std::fs::write(p.join(name), "x\n").unwrap();
        }
        git(p, &["add", "."]);
        git(p, &["commit", "-m", "names"]);
        // Not every filesystem takes a name that is not UTF-8.
        let blob = stdout_of(p, &["rev-parse", "main:a"]);
        let mut entries = Vec::new();
        for byte in [0xfe, 0xff] {
            entries.extend_from_slice(format!("100644 {blob}\tname-").as_bytes());
            entries.extend_from_slice(&[byte, 0]);
        }
        let input = p.join(".git/entries");
        std::fs::write(&input, entries).unwrap();
        let indexed = git_test_support::git_command()
            .args(["update-index", "-z", "--index-info"])
            .stdin(std::fs::File::open(&input).unwrap())
            .current_dir(p)
            .status()
            .unwrap();
        assert!(indexed.success());
        git(p, &["commit", "-m", "bytes"]);

        let repo = GitSourceRepo::new(p);
        // A file beside it has the name of this commit.
        repo.history_at(&id, 1).unwrap();
        let SourceHistory::Commits(commits) = repo.history_at("main", u32::MAX).unwrap() else {
            panic!("the history is whole");
        };
        // As the listing spells them.
        let mut paths: Vec<Vec<String>> = commits.into_iter().map(|commit| commit.paths).collect();
        paths.sort();
        let mut named = vec![id, "a b\n\"c".to_string(), ":100644 100644 x".to_string()];
        named.sort();
        let mut expected = vec![vec!["a".to_string()]; 3];
        expected.extend([named, vec!["name-\u{fffd}".to_string()]]);
        expected.sort();
        assert_eq!(paths, expected);
        assert!(
            listed_files(p)
                .iter()
                .any(|file| file.path == "name-\u{fffd}")
        );
    }

    #[test]
    fn a_revision_the_history_does_not_take_is_refused_and_a_broken_object_fails() {
        let dir = changes_in_git();
        let repo = GitSourceRepo::new(dir.path());
        for option in ["--all", "-1"] {
            let err = repo.history_at(option, 1).unwrap_err();
            assert!(matches!(err, Error::InvalidRevisionInput(_)), "{err:?}");
        }
        let missing = dir.path().join("nowhere");
        assert!(GitSourceRepo::new(missing).history_at("HEAD", 1).is_err());
        // What the last commit changed can be told without the tree of the first,
        // and is no answer for a window that has all three.
        let broken = three_commits();
        let tree = stdout_of(broken.path(), &["rev-parse", "main~2^{tree}"]);
        delete_object(broken.path(), &tree);
        let repo = GitSourceRepo::new(broken.path());
        let last = repo.history_at("main", 9).unwrap();
        assert!(matches!(&last, SourceHistory::Commits(told) if told.len() == 1));
        let err = repo.history_at("main", 20).unwrap_err();
        assert!(matches!(err, Error::Git(_)), "{err:?}");
        let ChangedPaths { commits, .. } = {
            let mut changed = ChangedPaths::default();
            assert!(changed.field(b":100644").is_err(), "a path of no commit");
            assert!(changed.field(b"text").is_err());
            changed
        };
        assert_eq!(commits, []);
        for line in [
            "",
            "x",
            "1 abc",
            "x 0123456789012345678901234567890123456789",
        ] {
            assert!(parse_ancestor(line.as_bytes()).is_err(), "{line}");
        }
    }
}
