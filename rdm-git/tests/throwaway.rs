//! Integration tests for `rdm_git::throwaway` against real temp git repos:
//! what a reset restores and keeps, and what a reset or a removal never
//! touches.

use std::fs;
use std::path::{Path, PathBuf};

use rdm_git::throwaway::{self, Throwaway};
use rdm_git::worktree::{self, ItemRef, WorktreeError};
use tempfile::TempDir;

#[path = "../src/git_test_support.rs"]
mod git_test_support;
use git_test_support::git;

/// The time every test's first worktree is created at.
const NOW: u64 = 1_700_000_000;
const DAY: u64 = 24 * 60 * 60;

/// A project repo one level below its `TempDir`, so the sibling
/// `repo__worktrees` is removed with it. `first` is its first commit; its
/// checkout is one commit further, on `main`.
struct Repo {
    _dir: TempDir,
    /// The `TempDir`'s real path.
    base: PathBuf,
    root: PathBuf,
    first: String,
}

impl Repo {
    fn new() -> Repo {
        let dir = TempDir::new().unwrap();
        let base = dir.path().canonicalize().unwrap();
        let root = base.join("repo");
        fs::create_dir_all(&root).unwrap();
        git(&root, &["init", "-b", "main"]);
        // The library's git reads this repo's config, not the test's
        // environment, for an identity.
        git(&root, &["config", "user.name", "test"]);
        git(&root, &["config", "user.email", "test@test.com"]);
        fs::write(root.join("tracked.txt"), "one\n").unwrap();
        fs::write(root.join(".gitignore"), "build/\n").unwrap();
        git(&root, &["add", "."]);
        git(&root, &["commit", "-m", "first"]);
        let first = head(&root);
        fs::write(root.join("tracked.txt"), "two\n").unwrap();
        git(&root, &["commit", "-am", "second"]);
        Repo {
            _dir: dir,
            base,
            root,
            first,
        }
    }

    fn prepare(&self, id: &str) -> Throwaway {
        throwaway::prepare(&self.root, id, &self.first, NOW)
            .unwrap_or_else(|e| panic!("prepare {id}: {e}"))
    }

    /// Where the throwaway worktree `id` belongs.
    fn place(&self, id: &str) -> PathBuf {
        self.base
            .join("repo__worktrees")
            .join(format!("throwaway-{id}"))
    }

    /// An rdm worktree for `task/<slug>`, holding uncommitted work.
    fn item_worktree(&self, slug: &str) -> PathBuf {
        let item = ItemRef::parse(&format!("task/{slug}")).unwrap();
        let info = worktree::add(&self.root, &item, &item.branch_name(), None).unwrap();
        fs::write(info.path.join("tracked.txt"), "unsaved\n").unwrap();
        fs::write(info.path.join("draft.txt"), "draft\n").unwrap();
        info.path
    }

    /// The paths `git worktree list` registers, sorted.
    fn registered(&self) -> Vec<PathBuf> {
        let out = git(&self.root, &["worktree", "list", "--porcelain"]);
        let mut paths: Vec<PathBuf> = String::from_utf8(out.stdout)
            .unwrap()
            .lines()
            .filter_map(|l| l.strip_prefix("worktree "))
            .map(PathBuf::from)
            .collect();
        paths.sort();
        paths
    }
}

fn text(dir: &Path, args: &[&str]) -> String {
    String::from_utf8(git(dir, args).stdout)
        .unwrap()
        .trim()
        .to_owned()
}

fn head(dir: &Path) -> String {
    text(dir, &["rev-parse", "HEAD"])
}

fn read(path: impl AsRef<Path>) -> String {
    let path = path.as_ref();
    fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// The worktree is a detached, clean checkout of `commit`.
fn assert_fresh(path: &Path, commit: &str) {
    assert_eq!(head(path), commit);
    assert_eq!(text(path, &["rev-parse", "--abbrev-ref", "HEAD"]), "HEAD");
    assert_eq!(text(path, &["status", "--porcelain"]), "");
    assert_eq!(read(path.join("tracked.txt")), "one\n");
}

/// The uncommitted work [`Repo::item_worktree`] left is still there.
fn assert_unsaved(path: &Path) {
    assert_eq!(read(path.join("tracked.txt")), "unsaved\n");
    assert_eq!(read(path.join("draft.txt")), "draft\n");
}

#[test]
fn creates_a_worktree_at_the_commit_then_resets_it_and_removes_it() {
    let repo = Repo::new();
    let made = repo.prepare("review-1");
    assert_eq!(
        made,
        Throwaway {
            id: "review-1".to_string(),
            head: repo.first.clone(),
            path: repo.place("review-1"),
            created: true,
        }
    );
    assert_ne!(head(&repo.root), repo.first, "not the checkout's own HEAD");
    assert_fresh(&made.path, &repo.first);

    fs::write(made.path.join("tracked.txt"), "edited\n").unwrap();
    fs::write(made.path.join("notes.txt"), "untracked\n").unwrap();
    fs::create_dir(made.path.join("build")).unwrap();
    fs::write(made.path.join("build/out"), "ignored\n").unwrap();
    let again = repo.prepare("review-1");
    assert_eq!(
        again,
        Throwaway {
            created: false,
            ..made.clone()
        }
    );
    assert_fresh(&made.path, &repo.first);
    assert!(!made.path.join("notes.txt").exists());
    assert_eq!(read(made.path.join("build/out")), "ignored\n");

    assert!(throwaway::remove(&repo.root, "review-1").unwrap());
    assert!(!made.path.exists());
    assert_eq!(repo.registered(), std::slice::from_ref(&repo.root));
    assert_eq!(read(repo.root.join("tracked.txt")), "two\n");
    // Cleanup can always run: nothing is left to remove.
    assert!(!throwaway::remove(&repo.root, "review-1").unwrap());
    assert!(!throwaway::remove(&repo.root, "never-made").unwrap());
}

#[test]
fn an_unchanged_file_keeps_its_modification_time_over_a_reset() {
    let repo = Repo::new();
    let made = repo.prepare("warm");
    let tracked = made.path.join("tracked.txt");
    let written = || fs::metadata(&tracked).unwrap().modified().unwrap();
    let before = written();
    fs::write(made.path.join(".gitignore"), "build/\nmore/\n").unwrap();
    assert!(!repo.prepare("warm").created);
    assert_eq!(written(), before);
    assert_eq!(read(made.path.join(".gitignore")), "build/\n");
}

#[test]
fn a_reset_leaves_the_branch_the_caller_switched_to_where_it_is() {
    let repo = Repo::new();
    git(&repo.root, &["branch", "topic"]);
    let made = repo.prepare("switch");
    git(&made.path, &["checkout", "topic"]);
    fs::write(made.path.join("tracked.txt"), "committed\n").unwrap();
    git(&made.path, &["commit", "-am", "on topic"]);
    let topic = head(&made.path);
    fs::write(made.path.join("staged.txt"), "staged\n").unwrap();
    git(&made.path, &["add", "staged.txt"]);

    assert!(!repo.prepare("switch").created);
    assert_fresh(&made.path, &repo.first);
    assert!(!made.path.join("staged.txt").exists());
    assert_eq!(text(&repo.root, &["rev-parse", "topic"]), topic);
}

#[test]
fn a_reset_deletes_a_nested_repository() {
    let repo = Repo::new();
    let made = repo.prepare("nested");
    let nested = made.path.join("vendor/inner");
    fs::create_dir_all(&nested).unwrap();
    git(&nested, &["init", "-b", "main"]);
    fs::write(nested.join("file"), "x").unwrap();
    assert!(!repo.prepare("nested").created);
    assert!(!made.path.join("vendor").exists());
    assert_fresh(&made.path, &repo.first);
}

/// A stale index lock makes every git write fail, so the reset cannot
/// succeed in place.
#[test]
fn a_worktree_a_reset_cannot_clean_is_made_again() {
    let repo = Repo::new();
    let made = repo.prepare("stuck");
    let index = text(&made.path, &["rev-parse", "--git-path", "index.lock"]);
    fs::write(made.path.join(index), "").unwrap();
    fs::write(made.path.join("tracked.txt"), "edited\n").unwrap();
    assert!(repo.prepare("stuck").created);
    assert_fresh(&made.path, &repo.first);
}

/// Without its `.git`, the worktree is just a directory of the enclosing
/// repository, and git run in it would act on that one.
#[test]
fn a_deleted_git_file_never_lets_a_reset_reach_an_enclosing_repository() {
    let repo = Repo::new();
    let outer = &repo.base;
    git(outer, &["init", "-b", "main"]);
    fs::write(outer.join("outer.txt"), "committed\n").unwrap();
    git(outer, &["add", "outer.txt"]);
    git(outer, &["commit", "-m", "outer"]);
    fs::write(outer.join("outer.txt"), "edited\n").unwrap();
    fs::write(outer.join("untracked.txt"), "outer work\n").unwrap();
    for step in ["reset", "remove"] {
        let made = repo.prepare("lost");
        fs::write(made.path.join("notes.txt"), "x").unwrap();
        fs::remove_file(made.path.join(".git")).unwrap();
        if step == "reset" {
            assert!(repo.prepare("lost").created, "rebuilt, not reset");
            assert_fresh(&made.path, &repo.first);
            assert!(!made.path.join("notes.txt").exists());
        } else {
            assert!(throwaway::remove(&repo.root, "lost").unwrap());
            assert!(!made.path.exists());
            assert_eq!(repo.registered(), std::slice::from_ref(&repo.root));
        }
        assert_eq!(read(outer.join("outer.txt")), "edited\n", "{step}");
        assert_eq!(read(outer.join("untracked.txt")), "outer work\n", "{step}");
        assert_eq!(read(repo.root.join("tracked.txt")), "two\n", "{step}");
    }
}

#[test]
fn a_repointed_git_file_never_lets_a_reset_reach_another_worktree() {
    let repo = Repo::new();
    let item = repo.item_worktree("fix");
    let made = repo.prepare("repointed");
    fs::copy(item.join(".git"), made.path.join(".git")).unwrap();
    assert!(repo.prepare("repointed").created, "rebuilt, not reset");
    assert_fresh(&made.path, &repo.first);
    assert_unsaved(&item);
    assert_eq!(
        text(&item, &["rev-parse", "--abbrev-ref", "HEAD"]),
        "task/fix"
    );

    fs::copy(item.join(".git"), made.path.join(".git")).unwrap();
    assert!(throwaway::remove(&repo.root, "repointed").unwrap());
    assert!(!made.path.exists());
    assert_unsaved(&item);
    assert_eq!(repo.registered(), [repo.root.clone(), item]);
}

#[cfg(unix)]
#[test]
fn a_symlink_in_the_worktrees_place_is_dropped_not_followed() {
    let repo = Repo::new();
    let item = repo.item_worktree("fix");
    let made = repo.prepare("linked");
    for step in ["reset", "remove"] {
        fs::remove_dir_all(&made.path).unwrap();
        std::os::unix::fs::symlink(&item, &made.path).unwrap();
        if step == "reset" {
            assert!(repo.prepare("linked").created);
            assert_fresh(&made.path, &repo.first);
        } else {
            assert!(throwaway::remove(&repo.root, "linked").unwrap());
            assert!(fs::symlink_metadata(&made.path).is_err());
        }
        assert_unsaved(&item);
        assert!(repo.registered().contains(&item), "{step}");
    }
}

/// A test under review may leave a directory nobody can write to.
#[cfg(unix)]
#[test]
fn removal_deletes_a_directory_the_caller_made_read_only() {
    use std::os::unix::fs::PermissionsExt;
    let repo = Repo::new();
    let made = repo.prepare("read-only");
    let sealed = made.path.join("build/sealed");
    fs::create_dir_all(&sealed).unwrap();
    fs::write(sealed.join("out"), "x").unwrap();
    fs::set_permissions(&sealed, fs::Permissions::from_mode(0o500)).unwrap();
    assert!(throwaway::remove(&repo.root, "read-only").unwrap());
    assert!(!made.path.exists());
    assert_eq!(repo.registered(), std::slice::from_ref(&repo.root));
}

#[test]
fn a_directory_or_worktree_rdm_did_not_make_is_refused_and_left_alone() {
    let repo = Repo::new();
    let refuse = |id: &str| {
        let place = repo.place(id);
        for result in [
            throwaway::prepare(&repo.root, id, &repo.first, NOW).map(|_| ()),
            throwaway::remove(&repo.root, id).map(|_| ()),
        ] {
            assert!(
                matches!(&result, Err(WorktreeError::ThrowawayPathOccupied(p)) if *p == place),
                "{id}: {result:?}"
            );
        }
        assert_eq!(read(place.join("keep.txt")), "keep\n", "{id}");
    };
    let plain = repo.place("plain");
    fs::create_dir_all(&plain).unwrap();
    fs::write(plain.join("keep.txt"), "keep\n").unwrap();
    refuse("plain");

    // A person's worktree there, unlocked and then locked by them.
    let theirs = repo.place("theirs");
    let place = theirs.to_str().unwrap();
    git(&repo.root, &["worktree", "add", "-b", "mine", place]);
    fs::write(theirs.join("keep.txt"), "keep\n").unwrap();
    refuse("theirs");
    git(&repo.root, &["worktree", "lock", "--reason", "mine", place]);
    refuse("theirs");

    // One of ours by its lock, but claimed for a plan item since.
    let claimed = repo.prepare("claimed").path;
    fs::write(claimed.join("keep.txt"), "keep\n").unwrap();
    let marker = text(&claimed, &["rev-parse", "--git-path", "rdm-item"]);
    fs::write(claimed.join(marker), "task/fix\ntask/fix\n").unwrap();
    refuse("claimed");
}

#[test]
fn another_commit_for_the_same_id_is_refused_with_nothing_changed() {
    let repo = Repo::new();
    let made = repo.prepare("one");
    fs::write(made.path.join("tracked.txt"), "edited\n").unwrap();
    let second = head(&repo.root);
    match throwaway::prepare(&repo.root, "one", &second, NOW) {
        Err(WorktreeError::ThrowawayHeadMismatch {
            id,
            recorded,
            requested,
        }) => {
            assert_eq!(id, "one");
            assert_eq!(recorded, repo.first);
            assert_eq!(requested, second);
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(read(made.path.join("tracked.txt")), "edited\n");
    assert_eq!(head(&made.path), repo.first);
}

#[test]
fn an_id_that_could_leave_its_directory_and_a_partial_revision_are_refused() {
    let repo = Repo::new();
    let long = "a".repeat(65);
    for id in [
        "", "../x", "a/b", "/abs", "-x", "a b", "A", "a.b", "a\nb", &long,
    ] {
        for result in [
            throwaway::prepare(&repo.root, id, &repo.first, NOW).map(|_| ()),
            throwaway::remove(&repo.root, id).map(|_| ()),
        ] {
            assert!(
                matches!(&result, Err(WorktreeError::InvalidThrowawayId(got)) if got == id),
                "{id:?}: {result:?}"
            );
        }
    }
    let tree = text(&repo.root, &["rev-parse", "HEAD^{tree}"]);
    for revision in [
        "HEAD",
        "main",
        "",
        "-f",
        &repo.first[..12],
        &"0".repeat(40),
        &tree,
    ] {
        let result = throwaway::prepare(&repo.root, "fine", revision, NOW);
        assert!(
            matches!(&result, Err(WorktreeError::InvalidThrowawayHead(got)) if got == revision),
            "{revision:?}: {result:?}"
        );
    }
    assert_eq!(repo.registered(), std::slice::from_ref(&repo.root));
    assert!(!repo.base.join("repo__worktrees").exists());
    // The longest id is one.
    assert!(repo.prepare(&long[..64]).created);
}

#[test]
fn removal_leaves_every_other_worktree_and_its_uncommitted_work() {
    let repo = Repo::new();
    let item = repo.item_worktree("fix");
    fs::write(repo.root.join("tracked.txt"), "unsaved\n").unwrap();
    fs::write(repo.root.join("draft.txt"), "draft\n").unwrap();
    // A worktree on a disk that is not mounted now.
    let away = repo.base.join("away");
    git(
        &repo.root,
        &["worktree", "add", "-b", "away", away.to_str().unwrap()],
    );
    fs::rename(&away, repo.base.join("unmounted")).unwrap();

    let made = repo.prepare("gone");
    assert!(throwaway::remove(&repo.root, "gone").unwrap());
    assert!(!made.path.exists());
    assert_unsaved(&item);
    assert_unsaved(&repo.root);
    assert_eq!(repo.registered(), [away, repo.root.clone(), item]);
}

/// With a relative `core.hooksPath`, `git worktree add` and `checkout` would
/// run the hook of the commit under review.
#[cfg(unix)]
#[test]
fn a_hook_of_the_reviewed_commit_does_not_run() {
    use std::os::unix::fs::PermissionsExt;
    let repo = Repo::new();
    let hooks = repo.root.join(".hooks");
    fs::create_dir(&hooks).unwrap();
    let ran = repo.base.join("ran");
    fs::write(
        hooks.join("post-checkout"),
        format!("#!/bin/sh\necho ran >> '{}'\n", ran.display()),
    )
    .unwrap();
    fs::set_permissions(
        hooks.join("post-checkout"),
        fs::Permissions::from_mode(0o755),
    )
    .unwrap();
    git(&repo.root, &["add", ".hooks"]);
    git(&repo.root, &["commit", "-m", "hook"]);
    git(&repo.root, &["config", "core.hooksPath", ".hooks"]);
    let commit = head(&repo.root);
    // The hook is live for an ordinary worktree.
    let plain = repo.base.join("plain");
    git(
        &repo.root,
        &["worktree", "add", "--detach", plain.to_str().unwrap()],
    );
    assert!(ran.exists());
    fs::remove_file(&ran).unwrap();

    let made = throwaway::prepare(&repo.root, "hook", &commit, NOW).unwrap();
    fs::write(made.path.join("tracked.txt"), "edited\n").unwrap();
    assert!(
        !throwaway::prepare(&repo.root, "hook", &commit, NOW)
            .unwrap()
            .created
    );
    assert!(throwaway::remove(&repo.root, "hook").unwrap());
    assert!(!ran.exists());
}

#[test]
fn creating_one_sweeps_throwaways_older_than_a_day() {
    let repo = Repo::new();
    let item = repo.item_worktree("fix");
    let old = repo.prepare("old");
    let at = |id: &str, now: u64| throwaway::prepare(&repo.root, id, &repo.first, now).unwrap();
    let recent = at("recent", NOW + DAY / 2);
    assert!(old.path.exists(), "half a day old");
    // A reset sweeps nothing.
    at("recent", NOW + DAY + 1);
    assert!(old.path.exists());

    let new = at("new", NOW + DAY + 1);
    assert!(!old.path.exists());
    assert!(recent.path.exists());
    assert_unsaved(&item);
    let mut expected = vec![repo.root.clone(), item, recent.path, new.path];
    expected.sort();
    assert_eq!(repo.registered(), expected);
}

#[test]
fn a_bare_repository_gets_its_worktree_beside_it() {
    let repo = Repo::new();
    let bare = repo.base.join("canonical.git");
    git(
        &repo.base,
        &[
            "clone",
            "--bare",
            repo.root.to_str().unwrap(),
            bare.to_str().unwrap(),
        ],
    );
    let made = throwaway::prepare(&bare, "bare", &repo.first, NOW).unwrap();
    assert_eq!(
        made.path,
        repo.base.join("canonical__worktrees/throwaway-bare")
    );
    fs::write(made.path.join("tracked.txt"), "edited\n").unwrap();
    assert!(
        !throwaway::prepare(&bare, "bare", &repo.first, NOW)
            .unwrap()
            .created
    );
    assert_fresh(&made.path, &repo.first);
    assert!(throwaway::remove(&bare, "bare").unwrap());
    assert!(!made.path.exists());
}
