//! Private, read-only extractions of a repository at a pinned head, for the
//! judge `label-refuter-corpus` dispatches into each item's working
//! directory, plus the source-to-repository rule the precision miner and
//! the labeller share.
//!
//! An extraction never touches the repository's own index, `HEAD`, worktree
//! list or files: it reads the head's tree into a private index file
//! (`GIT_INDEX_FILE`) and checks that index out under a fresh directory,
//! with every repository-locating git variable removed from the child
//! environment. Each `(repository, head)` is extracted at most once, and
//! removed when its last user releases it.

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

/// One extraction: `(repository, head)`.
pub type CheckoutKey = (PathBuf, String);

struct Entry {
    dir: PathBuf,
    extracted: OnceLock<Result<PathBuf, String>>,
    remaining: Mutex<usize>,
}

/// Extractions shared by every item that pins the same `(repository, head)`,
/// under one private temporary directory.
pub struct CheckoutCache {
    root: tempfile::TempDir,
    empty: PathBuf,
    entries: BTreeMap<CheckoutKey, Entry>,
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
                        extracted: OnceLock::new(),
                        remaining: Mutex::new(*n),
                    },
                )
            })
            .collect();
        Ok(Self {
            root,
            empty,
            entries,
        })
    }

    /// An empty directory, for items that have no checkout.
    pub fn empty_dir(&self) -> &Path {
        &self.empty
    }

    /// The cache's root directory.
    pub fn root(&self) -> &Path {
        self.root.path()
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
            .get_or_init(|| extract(&key.0, &key.1, &entry.dir))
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
