//! Private, read-only checkouts of a repository at a pinned head, for the
//! agents `label-refuter-corpus` and `replay-refuter-corpus` dispatch into
//! each item's working directory, plus the source-to-repository rule the
//! precision miner and the labeller share.
//!
//! A checkout is one of two [`CheckoutKind`]s, and neither touches the
//! repository's own index, `HEAD`, refs, worktree list or files:
//!
//! - **Extract** (the labeller's): reads the head's tree into a private index
//!   file (`GIT_INDEX_FILE`) and checks that index out under a fresh
//!   directory. It has no `.git`.
//! - **Clone** (the replay's, whose refuter runs `git log` / `git diff`):
//!   `git clone --quiet --shared --no-checkout`, then `remote remove origin`,
//!   then `checkout --quiet -B <branch> <head>` (or `--detach <head>` when no
//!   branch was recorded). The clone borrows the repository's objects through
//!   its alternates, so a head or base that is present but unreachable from
//!   any ref still reads.
//!
//! Every git child runs with the repository-locating git variables removed.
//! Each `(repository, head)` is checked out at most once, and removed when its
//! last user releases it. A clone's branch is carried per key in the use map
//! ([`CheckoutUse`]); the key is `(repository, head)` only, so items that
//! share a head share one clone, and the caller picks which branch it carries.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};

/// Git variables that would point a child at some other repository or index
/// (a hook exports several); removed from every extraction's environment.
const GIT_CONTEXT_VARS: [&str; 8] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_COMMON_DIR",
    "GIT_PREFIX",
    "GIT_NAMESPACE",
];

/// `git -C <dir> <args>` with the git context variables removed (stdin
/// null): `Ok(stdout)` on success, else the exit description.
fn git(dir: &Path, args: &[&str], index: Option<&Path>) -> Result<Vec<u8>, String> {
    let mut cmd = Command::new("git");
    cmd.arg("-C").arg(dir).args(args);
    for k in GIT_CONTEXT_VARS {
        cmd.env_remove(k);
    }
    if let Some(index) = index {
        cmd.env("GIT_INDEX_FILE", index);
    }
    let out = cmd
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|e| format!("cannot run git: {e}"))?;
    if out.status.success() {
        Ok(out.stdout)
    } else {
        Err(format!(
            "git {} exited {}",
            args.first().copied().unwrap_or(""),
            out.status
                .code()
                .map_or_else(|| "on a signal".to_owned(), |c| c.to_string())
        ))
    }
}

fn is_git_checkout(dir: &Path) -> bool {
    dir.is_dir() && git(dir, &["rev-parse", "--git-dir"], None).is_ok()
}

/// The git checkout for a recorded source path: the path itself when it is
/// a git checkout, else the main checkout `<parent>/<repo>` of a
/// `<parent>/<repo>__worktrees/<item>` worktree; `None` when neither is.
pub fn resolve_repository(source: &str) -> Option<PathBuf> {
    let path = Path::new(source);
    if is_git_checkout(path) {
        return Some(path.to_owned());
    }
    let parent = path.parent()?;
    let repo = parent.file_name()?.to_str()?.strip_suffix("__worktrees")?;
    let main = parent.parent()?.join(repo);
    is_git_checkout(&main).then_some(main)
}

/// One checkout: `(repository, head)`.
pub type CheckoutKey = (PathBuf, String);

/// How a checkout is made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckoutKind {
    /// A private-index extraction of the head's tree (no `.git`).
    Extract,
    /// A `--shared` clone checked out at the head, with history.
    Clone,
}

/// One key's planned use: how many [`CheckoutCache::release`] calls remove
/// it, and the branch a [`CheckoutKind::Clone`] checks out (`None`: a
/// detached head).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckoutUse {
    /// Planned uses.
    pub uses: usize,
    /// The branch a clone carries.
    pub branch: Option<String>,
}

/// The stable directory name of `key` in a persistent cache: the first 16
/// hex digits of `sha256(repository \0 head)`.
pub fn key_name(key: &CheckoutKey) -> String {
    let digest = super::corpus::sha256(&format!("{}\0{}", key.0.display(), key.1));
    digest[..16].to_owned()
}

struct Entry {
    dir: PathBuf,
    branch: Option<String>,
    extracted: OnceLock<Result<PathBuf, String>>,
    remaining: Mutex<usize>,
}

enum Root {
    Temp(tempfile::TempDir),
    Persistent(PathBuf),
}

/// Checkouts shared by every item that pins the same `(repository, head)`,
/// under one private temporary directory ([`Self::new`]) or under stable,
/// key-named directories ([`Self::persistent`]).
pub struct CheckoutCache {
    root: Root,
    empty: PathBuf,
    kind: CheckoutKind,
    entries: BTreeMap<CheckoutKey, Entry>,
}

impl Drop for CheckoutCache {
    fn drop(&mut self) {
        // A persistent cache's checkouts never outlive the run, even when it
        // stops before every planned use was released.
        if matches!(self.root, Root::Persistent(_)) {
            for e in self.entries.values() {
                let _ = std::fs::remove_dir_all(&e.dir);
                let _ = std::fs::remove_file(index_path(&e.dir));
            }
        }
    }
}

impl CheckoutCache {
    /// A cache under a fresh temporary directory inside `work_dir`, for the
    /// given use count of each key (an extraction is removed once that many
    /// [`Self::release`] calls have been made for it).
    ///
    /// # Errors
    ///
    /// When the temporary directory cannot be created.
    pub fn new(work_dir: &Path, uses: &BTreeMap<CheckoutKey, usize>) -> Result<Self, String> {
        let root = tempfile::Builder::new()
            .prefix("rdm-judge-checkouts-")
            .tempdir_in(work_dir)
            .map_err(|e| {
                format!(
                    "cannot create a checkout directory under {}: {e}",
                    work_dir.display()
                )
            })?;
        let empty = root.path().join("empty");
        std::fs::create_dir(&empty)
            .map_err(|e| format!("cannot create {}: {e}", empty.display()))?;
        let entries = uses
            .iter()
            .enumerate()
            .map(|(i, (key, n))| {
                (
                    key.clone(),
                    Entry {
                        dir: root.path().join(format!("checkout-{i}")),
                        branch: None,
                        extracted: OnceLock::new(),
                        remaining: Mutex::new(*n),
                    },
                )
            })
            .collect();
        Ok(Self {
            root: Root::Temp(root),
            empty,
            kind: CheckoutKind::Extract,
            entries,
        })
    }

    /// A cache rooted at `root`: each key's checkout is
    /// `<root>/checkouts/<key_name>` (so its path is the same on every run)
    /// and `<root>/empty` is the empty directory. Checkouts are made as
    /// `kind`; a clone checks out its key's [`CheckoutUse::branch`]. Every
    /// checkout is removed after its last use, and any left on drop.
    ///
    /// # Errors
    ///
    /// When the directories cannot be created.
    pub fn persistent(
        root: &Path,
        uses: &BTreeMap<CheckoutKey, CheckoutUse>,
        kind: CheckoutKind,
    ) -> Result<Self, String> {
        let checkouts = root.join("checkouts");
        let empty = root.join("empty");
        for d in [&checkouts, &empty] {
            std::fs::create_dir_all(d)
                .map_err(|e| format!("cannot create {}: {e}", d.display()))?;
        }
        let entries = uses
            .iter()
            .map(|(key, u)| {
                (
                    key.clone(),
                    Entry {
                        dir: checkouts.join(key_name(key)),
                        branch: u.branch.clone(),
                        extracted: OnceLock::new(),
                        remaining: Mutex::new(u.uses),
                    },
                )
            })
            .collect();
        Ok(Self {
            root: Root::Persistent(root.to_owned()),
            empty,
            kind,
            entries,
        })
    }

    /// An empty directory, for items that have no checkout.
    pub fn empty_dir(&self) -> &Path {
        &self.empty
    }

    /// The cache's root directory.
    pub fn root(&self) -> &Path {
        match &self.root {
            Root::Temp(t) => t.path(),
            Root::Persistent(p) => p,
        }
    }

    /// The extraction of `key`, made on first use (concurrent callers wait
    /// for the one extraction).
    ///
    /// # Errors
    ///
    /// When the key was not declared, the head is not in the repository, or
    /// the files cannot be written; the message names no path.
    pub fn acquire(&self, key: &CheckoutKey) -> Result<PathBuf, String> {
        let entry = self
            .entries
            .get(key)
            .ok_or_else(|| "no checkout was planned for this head".to_owned())?;
        entry
            .extracted
            .get_or_init(|| match self.kind {
                CheckoutKind::Extract => extract(&key.0, &key.1, &entry.dir),
                CheckoutKind::Clone => {
                    clone_at(&key.0, &key.1, entry.branch.as_deref(), &entry.dir)
                }
            })
            .clone()
    }

    /// Records one finished use of `key`, removing its extraction after the
    /// last.
    pub fn release(&self, key: &CheckoutKey) {
        let Some(entry) = self.entries.get(key) else {
            return;
        };
        let Ok(mut remaining) = entry.remaining.lock() else {
            return;
        };
        *remaining = remaining.saturating_sub(1);
        if *remaining == 0 {
            let _ = std::fs::remove_dir_all(&entry.dir);
            let _ = std::fs::remove_file(index_path(&entry.dir));
        }
    }
}

fn index_path(dir: &Path) -> PathBuf {
    let mut name = dir.as_os_str().to_owned();
    name.push(".index");
    PathBuf::from(name)
}

/// Reads `head`'s tree into a private index and checks it out under `dir`.
fn extract(repo: &Path, head: &str, dir: &Path) -> Result<PathBuf, String> {
    let fail = |e: String| format!("cannot extract head {head}: {e}");
    std::fs::create_dir_all(dir).map_err(|e| fail(e.kind().to_string()))?;
    let index = index_path(dir);
    git(repo, &["read-tree", head], Some(&index)).map_err(fail)?;
    let mut prefix = dir.as_os_str().to_owned();
    prefix.push("/");
    let prefix_arg = format!("--prefix={}", prefix.to_string_lossy());
    git(repo, &["checkout-index", "-a", &prefix_arg], Some(&index)).map_err(fail)?;
    let _ = std::fs::remove_file(&index);
    Ok(dir.to_owned())
}

/// A `--shared` clone of `repo` under `dir`, checked out at `head` on
/// `branch` (detached without one), with no remote left behind.
fn clone_at(repo: &Path, head: &str, branch: Option<&str>, dir: &Path) -> Result<PathBuf, String> {
    let fail = |e: String| format!("cannot clone head {head}: {e}");
    // A clone left by an interrupted run is replaced, never reused.
    if dir.exists() {
        std::fs::remove_dir_all(dir).map_err(|e| fail(e.kind().to_string()))?;
    }
    if let Some(parent) = dir.parent() {
        std::fs::create_dir_all(parent).map_err(|e| fail(e.kind().to_string()))?;
    }
    let repo_arg = repo.to_string_lossy();
    let dir_arg = dir.to_string_lossy();
    let parent = dir.parent().unwrap_or(dir);
    git(
        parent,
        &[
            "clone",
            "--quiet",
            "--shared",
            "--no-checkout",
            &repo_arg,
            &dir_arg,
        ],
        None,
    )
    .map_err(fail)?;
    git(dir, &["remote", "remove", "origin"], None).map_err(fail)?;
    let checkout = match branch {
        Some(b) => git(dir, &["checkout", "--quiet", "-B", b, head], None),
        None => git(dir, &["checkout", "--quiet", "--detach", head], None),
    };
    if let Err(e) = checkout {
        let _ = std::fs::remove_dir_all(dir);
        return Err(fail(e));
    }
    Ok(dir.to_owned())
}

/// Whether `rev` names a commit in the git checkout at `dir`.
pub fn has_commit(dir: &Path, rev: &str) -> bool {
    git(dir, &["cat-file", "-e", &format!("{rev}^{{commit}}")], None).is_ok()
}

/// `git -C <dir> <args>` with the git context variables removed: stdout on
/// success, else the exit description.
///
/// # Errors
///
/// When git cannot be started or exits non-zero.
pub fn git_output(dir: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    git(dir, args, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run_git(dir: &Path, args: &[&str]) -> String {
        let mut cmd = Command::new("git");
        cmd.arg("-C")
            .arg(dir)
            .args([
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.com",
                "-c",
                "commit.gpgsign=false",
                "-c",
                "init.defaultBranch=main",
            ])
            .args(args)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1");
        for k in GIT_CONTEXT_VARS {
            cmd.env_remove(k);
        }
        let out = cmd
            .stdin(Stdio::null())
            .output()
            .unwrap_or_else(|e| panic!("git: {e}"));
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    }

    /// A repository with two commits whose `src/lib.rs` differs; returns
    /// (repo, older head, newer head).
    fn two_commit_repo(tmp: &Path) -> (PathBuf, String, String) {
        let repo = tmp.join("repo");
        std::fs::create_dir_all(repo.join("src")).unwrap_or_else(|e| panic!("{e}"));
        run_git(&repo, &["init", "-q"]);
        std::fs::write(repo.join("src/lib.rs"), "old\n").unwrap_or_else(|e| panic!("{e}"));
        run_git(&repo, &["add", "-A"]);
        run_git(&repo, &["commit", "-q", "-m", "one"]);
        let old = run_git(&repo, &["rev-parse", "HEAD"]);
        std::fs::write(repo.join("src/lib.rs"), "new\n").unwrap_or_else(|e| panic!("{e}"));
        run_git(&repo, &["commit", "-q", "-am", "two"]);
        let new = run_git(&repo, &["rev-parse", "HEAD"]);
        (repo, old, new)
    }

    fn state(repo: &Path) -> (String, String, String, Vec<u8>) {
        (
            run_git(repo, &["status", "--porcelain"]),
            run_git(repo, &["rev-parse", "HEAD"]),
            run_git(repo, &["worktree", "list", "--porcelain"]),
            std::fs::read(repo.join(".git/index")).unwrap_or_default(),
        )
    }

    #[test]
    fn checkout_extracts_the_pinned_head_without_touching_the_repository() {
        let tmp = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let (repo, old, _new) = two_commit_repo(tmp.path());
        let before = state(&repo);
        let work = tmp.path().join("work");
        std::fs::create_dir(&work).unwrap_or_else(|e| panic!("{e}"));
        let key: CheckoutKey = (repo.clone(), old.clone());
        let uses = BTreeMap::from([(key.clone(), 2)]);
        let cache = CheckoutCache::new(&work, &uses).unwrap_or_else(|e| panic!("{e}"));
        let dir = cache.acquire(&key).unwrap_or_else(|e| panic!("{e}"));
        assert!(dir.starts_with(&work) && !dir.starts_with(&repo));
        assert_eq!(
            std::fs::read_to_string(dir.join("src/lib.rs")).unwrap_or_default(),
            "old\n",
            "the pinned head's file, not the working tree's"
        );
        assert_eq!(
            cache.acquire(&key).unwrap_or_else(|e| panic!("{e}")),
            dir,
            "one extraction per key"
        );
        assert_eq!(state(&repo), before, "index, HEAD and worktrees untouched");
        cache.release(&key);
        assert!(dir.is_dir(), "still in use");
        cache.release(&key);
        assert!(!dir.exists(), "the last release removes it");
        let missing: CheckoutKey = (repo.clone(), "0".repeat(40));
        let uses = BTreeMap::from([(missing.clone(), 1)]);
        let cache = CheckoutCache::new(&work, &uses).unwrap_or_else(|e| panic!("{e}"));
        let err = cache.acquire(&missing).expect_err("an absent head fails");
        assert!(err.contains("cannot extract head"), "{err}");
        assert!(!err.contains(&*repo.to_string_lossy()), "no path: {err}");
        assert_eq!(state(&repo), before);
        assert!(cache.empty_dir().is_dir());
        let root = cache.root().to_owned();
        drop(cache);
        assert!(!root.exists(), "the cache root is removed on drop");
    }

    #[test]
    fn clone_checkout_is_at_the_pinned_head_with_history_and_leaves_the_repo_untouched() {
        let tmp = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let (repo, old, new) = two_commit_repo(tmp.path());
        // An unreachable-but-present head: a commit no ref points at.
        std::fs::write(repo.join("src/lib.rs"), "dangling\n").unwrap_or_else(|e| panic!("{e}"));
        run_git(&repo, &["commit", "-q", "-am", "three"]);
        let dangling = run_git(&repo, &["rev-parse", "HEAD"]);
        run_git(&repo, &["reset", "-q", "--hard", &new]);
        let before = state(&repo);
        let refs_before = run_git(&repo, &["for-each-ref"]);
        let work = tmp.path().join("work");
        let key: CheckoutKey = (repo.clone(), new.clone());
        let detached: CheckoutKey = (repo.clone(), dangling.clone());
        let uses = BTreeMap::from([
            (
                key.clone(),
                CheckoutUse {
                    uses: 1,
                    branch: Some("roadmap/demo".to_owned()),
                },
            ),
            (
                detached.clone(),
                CheckoutUse {
                    uses: 1,
                    branch: None,
                },
            ),
        ]);
        let cache = CheckoutCache::persistent(&work, &uses, CheckoutKind::Clone)
            .unwrap_or_else(|e| panic!("{e}"));
        let dir = cache.acquire(&key).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(
            dir,
            work.join("checkouts").join(key_name(&key)),
            "stable path"
        );
        assert_eq!(run_git(&dir, &["rev-parse", "HEAD"]), new, "at the pin");
        assert_eq!(
            run_git(&dir, &["rev-parse", "--abbrev-ref", "HEAD"]),
            "roadmap/demo",
            "the recorded branch is checked out"
        );
        assert_eq!(
            run_git(&dir, &["diff", "--name-only", &format!("{old}..{new}")]),
            "src/lib.rs",
            "history is there"
        );
        assert_eq!(run_git(&dir, &["remote"]), "", "no remote");
        let d2 = cache.acquire(&detached).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(run_git(&d2, &["rev-parse", "HEAD"]), dangling);
        assert_eq!(run_git(&d2, &["rev-parse", "--abbrev-ref", "HEAD"]), "HEAD");
        assert_eq!(state(&repo), before, "index, HEAD and worktrees untouched");
        assert_eq!(
            run_git(&repo, &["for-each-ref"]),
            refs_before,
            "refs untouched"
        );
        cache.release(&key);
        assert!(!dir.exists(), "the last release removes the clone");
        assert!(d2.is_dir());
        drop(cache);
        assert!(!d2.exists(), "drop removes what is left");
        assert!(work.join("empty").is_dir());
        let missing: CheckoutKey = (repo.clone(), "0".repeat(40));
        let uses = BTreeMap::from([(
            missing.clone(),
            CheckoutUse {
                uses: 1,
                branch: None,
            },
        )]);
        let cache = CheckoutCache::persistent(&work, &uses, CheckoutKind::Clone)
            .unwrap_or_else(|e| panic!("{e}"));
        let err = cache.acquire(&missing).expect_err("an absent head fails");
        assert!(err.contains("cannot clone head"), "{err}");
        assert!(has_commit(&repo, &new) && !has_commit(&repo, &"0".repeat(40)));
    }

    #[test]
    fn resolve_repository_falls_back_to_the_main_checkout() {
        let tmp = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let (repo, _, _) = two_commit_repo(tmp.path());
        let s = |p: &Path| p.to_string_lossy().into_owned();
        assert_eq!(resolve_repository(&s(&repo)), Some(repo.clone()));
        let gone = tmp.path().join("repo__worktrees").join("item");
        assert_eq!(
            resolve_repository(&s(&gone)),
            Some(tmp.path().join("repo")),
            "a gone worktree resolves to its main checkout"
        );
        assert_eq!(resolve_repository(&s(&tmp.path().join("nowhere/x"))), None);
        assert_eq!(
            resolve_repository(&s(&tmp.path().join("other__worktrees/item"))),
            None
        );
    }
}
