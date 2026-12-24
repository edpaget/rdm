//! A plan repo with a remote and somebody else's clone of it, for the tests
//! of what synchronises them. All three are local.

use std::path::{Path, PathBuf};

use rdm_kernel::session::SessionId;
use rdm_kernel::store::{RelPath, Store};
use tempfile::TempDir;

use crate::GitStore;
use crate::git_test_support::git;

/// The document every one of them starts with.
pub(crate) const SEED: &str = "seed.md";

/// A plan repo on `main`, the bare repository that is its remote `origin`,
/// and another clone of that.
pub(crate) struct Synced {
    dir: TempDir,
}

impl Synced {
    pub(crate) fn new() -> Synced {
        // The stores under test run `git` themselves: not with the settings
        // of whoever runs the tests.
        // SAFETY: nextest runs each test in a process of its own, and no
        // other thread of this one runs yet.
        unsafe {
            std::env::set_var("GIT_CONFIG_GLOBAL", "/dev/null");
            std::env::set_var("GIT_CONFIG_SYSTEM", "/dev/null");
        }
        let synced = Synced {
            dir: TempDir::new().unwrap(),
        };
        std::fs::create_dir(synced.plan()).unwrap();
        git(&synced.plan(), &["init", "-q", "-b", "main"]);
        for (key, value) in [("user.name", "plan"), ("user.email", "plan@example.com")] {
            git(&synced.plan(), &["config", key, value]);
        }
        std::fs::write(synced.plan().join(SEED), "seed\n").unwrap();
        git(&synced.plan(), &["add", "."]);
        git(&synced.plan(), &["commit", "-q", "-m", "seed"]);
        git(
            synced.dir.path(),
            &["clone", "-q", "--bare", "plan", "bare"],
        );
        git(
            &synced.plan(),
            &["remote", "add", "origin", &path(&synced.bare())],
        );
        git(&synced.plan(), &["fetch", "-q"]);
        git(synced.dir.path(), &["clone", "-q", "bare", "other"]);
        synced
    }

    /// The directory the three are in.
    pub(crate) fn dir(&self) -> &Path {
        self.dir.path()
    }

    pub(crate) fn plan(&self) -> PathBuf {
        self.dir.path().join("plan")
    }

    pub(crate) fn bare(&self) -> PathBuf {
        self.dir.path().join("bare")
    }

    pub(crate) fn other(&self) -> PathBuf {
        self.dir.path().join("other")
    }

    /// A store over the plan repo whose session is `id`.
    pub(crate) fn store(&self, id: &str) -> GitStore {
        GitStore::new(self.plan())
            .unwrap()
            .with_session_id(SessionId::new(id).unwrap())
    }

    /// Commits `changes` in the other clone, each a path with its text, or
    /// none for a delete, and pushes them.
    pub(crate) fn other_pushes(&self, changes: &[(&str, Option<&str>)]) {
        change(&self.other(), changes);
        git(&self.other(), &["push", "-q", "origin", "HEAD:main"]);
    }

    /// Commits `changes` in the plan repo.
    pub(crate) fn plan_commits(&self, changes: &[(&str, Option<&str>)]) {
        change(&self.plan(), changes);
    }

    /// What `git` prints for `args` in the plan repo, trimmed.
    pub(crate) fn git(&self, args: &[&str]) -> String {
        printed(&self.plan(), args)
    }

    /// What `path` of the plan repo holds, if there is such a file.
    pub(crate) fn text(&self, path: &str) -> Option<String> {
        std::fs::read_to_string(self.plan().join(path)).ok()
    }

    /// Everything a refused pull must leave as it was: HEAD, its branch, the
    /// status, and every file with its bytes and every directory, those of
    /// rdm's session state included.
    pub(crate) fn everything(&self) -> Vec<(String, Vec<u8>)> {
        let mut found = vec![
            ("HEAD".to_string(), self.git(&["rev-parse", "HEAD"]).into()),
            (
                "on".to_string(),
                self.git(&["symbolic-ref", "-q", "HEAD"]).into(),
            ),
            (
                "status".to_string(),
                self.git(&["status", "--porcelain"]).into(),
            ),
        ];
        files(&self.plan(), &mut found);
        files(&self.plan().join(".git/rdm/changesets"), &mut found);
        found
    }
}

/// Adds every directory and file below `dir` to `found`, but for `.git`.
fn files(dir: &Path, found: &mut Vec<(String, Vec<u8>)>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.map(|entry| entry.unwrap().path()).collect();
    paths.sort();
    for at in paths.into_iter().filter(|at| !at.ends_with(".git")) {
        let holds = if at.is_symlink() {
            std::fs::read_link(&at)
                .unwrap()
                .display()
                .to_string()
                .into()
        } else if at.is_dir() {
            files(&at, found);
            Vec::new()
        } else {
            std::fs::read(&at).unwrap()
        };
        found.push((path(&at), holds));
    }
}

/// What `git` prints for `args` in `dir`, trimmed.
pub(crate) fn printed(dir: &Path, args: &[&str]) -> String {
    String::from_utf8(git(dir, args).stdout)
        .unwrap()
        .trim()
        .to_string()
}

/// `path` as text.
pub(crate) fn path(path: &Path) -> String {
    path.to_str().unwrap().to_string()
}

/// Makes and commits `changes` in the working tree `dir`, and nothing else
/// that is changed there.
fn change(dir: &Path, changes: &[(&str, Option<&str>)]) {
    for (path, text) in changes {
        let target = dir.join(path);
        match text {
            Some(text) => {
                std::fs::create_dir_all(target.parent().unwrap()).unwrap();
                std::fs::write(target, text).unwrap();
            }
            None => std::fs::remove_file(target).unwrap(),
        }
        git(dir, &["add", "--", path]);
    }
    let paths = changes.iter().map(|(path, _)| *path);
    let args: Vec<&str> = ["commit", "-q", "-m", "change", "--"]
        .into_iter()
        .chain(paths)
        .collect();
    git(dir, &args);
}

/// Writes `path` through `store` and flushes it into its changeset.
pub(crate) fn write(store: &mut GitStore, path: &str, text: &str) {
    store
        .write(&RelPath::new(path).unwrap(), text.to_string())
        .unwrap();
    store.commit().unwrap();
}
