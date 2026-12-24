//! Disposable worktrees of the **project repo**: one detached checkout of a
//! commit, reset between uses without losing its ignored build output, and
//! deleted at the end.
//!
//! A caller names a throwaway worktree by an id, never by a path. [`prepare`]
//! creates it, or resets it when it exists; [`remove`] deletes it. Both throw
//! away uncommitted work, so they act only on a worktree that
//!
//! 1. git lists as a linked worktree whose lock reason is the one [`prepare`]
//!    wrote, with this id,
//! 2. is at `<repo>__worktrees/throwaway-<id>`, and
//! 3. carries no `rdm-item` marker, which would make it a plan item's
//!    ([`crate::worktree`]).
//!
//! The lock reason is the ownership mark because `git worktree add` writes it
//! together with the worktree: none ever exists unmarked. The lock also keeps
//! `git worktree prune`, and `git worktree remove --force`, off it.
//!
//! Whoever used the worktree may have changed anything in it, its `.git` file
//! included, and git run there would then act on another repository or
//! worktree. So a reset first checks that the worktree and its admin directory
//! still name each other, and passes git both explicitly; one that fails the
//! check is deleted and created again.
//!
//! No git command here runs a hook or a file monitor. With a relative
//! `core.hooksPath`, `worktree add` and `checkout` would run the
//! `post-checkout` hook of the commit being checked out, and a relative
//! `hook.<name>.command` or `core.fsmonitor` names a script of that commit too.
//! A filter the config defines does run, as files would have the wrong content
//! without it.
//!
//! None enters a nested repository either. Whoever used the worktree may have
//! put one at a gitlink, and its config names commands that git would run. A
//! reset empties every gitlink before anything else, and its git commands do
//! not recurse into submodules, in case a process left behind fills one again.
//!
//! A linked worktree shares its refs, its config and its stash with the
//! repository. Neither a reset nor a removal undoes a branch, a commit or a
//! stash its user made.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Output;

use crate::worktree::{Result, WorktreeError, run_git_at, worktrees_dir};

/// How old a throwaway worktree is, in seconds, before creating another one
/// deletes it: its user ended without removing it.
const MAX_AGE_SECONDS: u64 = 24 * 60 * 60;

/// A throwaway worktree, as [`prepare`] leaves it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Throwaway {
    /// The id it was asked for by.
    pub id: String,
    /// The commit it has checked out, detached.
    pub head: String,
    /// The absolute path to the worktree.
    pub path: PathBuf,
    /// Whether it was created now — for the first time, or again because a
    /// reset could not clean it — rather than reset.
    pub created: bool,
}

/// Creates the throwaway worktree `id` at the commit `head`, or resets it when
/// it exists.
///
/// A reset restores tracked files and deletes untracked ones, nested
/// repositories and the contents of submodules included. It keeps ignored
/// files, and leaves unchanged tracked ones untouched, so a build in the
/// worktree stays warm. A worktree it cannot clean, or whose sparse checkout is
/// no longer the repository's, is deleted and created again.
///
/// `now` is the current time in seconds since the Unix epoch. Creating one
/// also deletes, as far as possible, the repository's throwaway worktrees
/// created more than a day before it.
///
/// # Errors
///
/// Returns [`WorktreeError::InvalidThrowawayId`] if `id` is not
/// `[a-z0-9][a-z0-9-]{0,63}`, [`WorktreeError::InvalidThrowawayHead`] if `head`
/// is not the full id of a commit in the repository,
/// [`WorktreeError::ThrowawayHeadMismatch`] if `id` exists at another commit,
/// [`WorktreeError::ThrowawayPathOccupied`] if something else is at its path,
/// [`WorktreeError::Git`] if git or the filesystem fails,
/// [`WorktreeError::GitMissing`] if `git` is not installed, or
/// [`WorktreeError::NoSuchDirectory`] if `repo_root` is not a directory.
pub fn prepare(repo_root: &Path, id: &str, head: &str, now: u64) -> Result<Throwaway> {
    check_id(id)?;
    check_commit(repo_root, head)?;
    if let Some(owned) = find(repo_root, id)? {
        if owned.head != head {
            return Err(WorktreeError::ThrowawayHeadMismatch {
                id: id.to_string(),
                recorded: owned.head,
                requested: head.to_string(),
            });
        }
        if reset(repo_root, &owned) {
            return Ok(Throwaway {
                id: id.to_string(),
                head: head.to_string(),
                path: owned.path,
                created: false,
            });
        }
        delete(repo_root, &owned)?;
    }

    let path = place(repo_root, id);
    let reason = Mark {
        id,
        head,
        created: now,
    }
    .reason();
    let hooks_off = configured_hooks_off(|args| succeed(git(repo_root, args)?))?;
    let mut add: Vec<&str> = hooks_off.iter().map(String::as_str).collect();
    add.extend([
        "worktree",
        "add",
        "--detach",
        "--lock",
        "--reason",
        &reason,
        utf8(&path)?,
        head,
    ]);
    succeed(git(repo_root, &add)?)?;
    // Best effort: what stays is swept by the next creation.
    for old in owned_worktrees(repo_root).unwrap_or_default() {
        if now.saturating_sub(old.created) > MAX_AGE_SECONDS {
            let _ = delete(repo_root, &old);
        }
    }
    Ok(Throwaway {
        id: id.to_string(),
        head: head.to_string(),
        // Asked again: git has created the directory it is in.
        path: place(repo_root, id),
        created: true,
    })
}

/// Deletes the throwaway worktree `id`, whatever its state, and returns
/// whether there was one.
///
/// # Errors
///
/// Returns [`WorktreeError::InvalidThrowawayId`] if `id` is not
/// `[a-z0-9][a-z0-9-]{0,63}`, [`WorktreeError::ThrowawayPathOccupied`] if
/// something else is at its path, [`WorktreeError::Git`] if git or the
/// filesystem fails, [`WorktreeError::GitMissing`] if `git` is not installed,
/// or [`WorktreeError::NoSuchDirectory`] if `repo_root` is not a directory.
pub fn remove(repo_root: &Path, id: &str) -> Result<bool> {
    check_id(id)?;
    match find(repo_root, id)? {
        Some(owned) => delete(repo_root, &owned).map(|()| true),
        None => Ok(false),
    }
}

/// What the lock reason records about a throwaway worktree.
#[derive(Debug, PartialEq, Eq)]
struct Mark<'a> {
    id: &'a str,
    head: &'a str,
    created: u64,
}

impl<'a> Mark<'a> {
    fn reason(&self) -> String {
        format!(
            "rdm-throwaway id={} head={} created={}",
            self.id, self.head, self.created
        )
    }

    fn parse(reason: &'a str) -> Option<Self> {
        let rest = reason.strip_prefix("rdm-throwaway id=")?;
        let (id, rest) = rest.split_once(" head=")?;
        let (head, created) = rest.split_once(" created=")?;
        let created = created.parse().ok()?;
        (is_id(id) && is_full_sha(head)).then_some(Mark { id, head, created })
    }
}

/// A worktree this module may reset and delete.
struct Owned {
    id: String,
    head: String,
    created: u64,
    /// Its path, exactly as git lists it.
    path: PathBuf,
    /// Its admin directory, found from the repository's side: the worktree's
    /// own `.git` file may have been changed.
    admin: PathBuf,
}

fn is_id(id: &str) -> bool {
    let allowed = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-';
    (1..=64).contains(&id.len()) && !id.starts_with('-') && id.bytes().all(allowed)
}

fn is_full_sha(value: &str) -> bool {
    (40..=64).contains(&value.len())
        && value
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn check_id(id: &str) -> Result<()> {
    if is_id(id) {
        Ok(())
    } else {
        Err(WorktreeError::InvalidThrowawayId(id.to_string()))
    }
}

fn check_commit(repo_root: &Path, head: &str) -> Result<()> {
    if is_full_sha(head) {
        let commit = format!("{head}^{{commit}}");
        let found = git(repo_root, &["rev-parse", "--verify", "--quiet", &commit])?;
        if found.status.success() && String::from_utf8_lossy(&found.stdout).trim() == head {
            return Ok(());
        }
    }
    Err(WorktreeError::InvalidThrowawayHead(head.to_string()))
}

/// Where the throwaway worktree `id` belongs.
fn place(repo_root: &Path, id: &str) -> PathBuf {
    let dir = worktrees_dir(repo_root);
    dir.canonicalize()
        .unwrap_or(dir)
        .join(format!("throwaway-{id}"))
}

/// Whether `a` and `b` are the same entry of the same directory. The entry
/// itself is not resolved: it may have been replaced with a symlink.
fn same_place(a: &Path, b: &Path) -> bool {
    let dir = |p: &Path| {
        let parent = p.parent()?;
        Some(
            parent
                .canonicalize()
                .unwrap_or_else(|_| parent.to_path_buf()),
        )
    };
    a.file_name() == b.file_name() && dir(a) == dir(b)
}

/// The throwaway worktree `id`; `None` when nothing is at its path.
fn find(repo_root: &Path, id: &str) -> Result<Option<Owned>> {
    if let Some(owned) = owned_worktrees(repo_root)?.into_iter().find(|w| w.id == id) {
        return Ok(Some(owned));
    }
    let path = place(repo_root, id);
    let registered = linked_worktrees(repo_root)?
        .iter()
        .any(|w| same_place(&w.path, &path));
    if registered || fs::symlink_metadata(&path).is_ok() {
        return Err(WorktreeError::ThrowawayPathOccupied(path));
    }
    Ok(None)
}

/// Every throwaway worktree of the repository.
fn owned_worktrees(repo_root: &Path) -> Result<Vec<Owned>> {
    let common = succeed(git(
        repo_root,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
    )?)?;
    let admins = Path::new(common.trim_end()).join("worktrees");
    let owned = linked_worktrees(repo_root)?.into_iter().filter_map(|w| {
        let mark = Mark::parse(w.lock.as_deref()?)?;
        let admin = admin_of(&admins, &w.path)?;
        (same_place(&w.path, &place(repo_root, mark.id)) && !admin.join("rdm-item").exists()).then(
            || Owned {
                id: mark.id.to_string(),
                head: mark.head.to_string(),
                created: mark.created,
                path: w.path,
                admin,
            },
        )
    });
    Ok(owned.collect())
}

struct Linked {
    path: PathBuf,
    lock: Option<String>,
}

/// The repository's linked worktrees; git lists the main one first.
fn linked_worktrees(repo_root: &Path) -> Result<Vec<Linked>> {
    let listing = succeed(git(repo_root, &["worktree", "list", "--porcelain"])?)?;
    let linked = listing.split("\n\n").skip(1).filter_map(|block| {
        let line = |key: &str| block.lines().find_map(|l| l.strip_prefix(key));
        Some(Linked {
            path: PathBuf::from(line("worktree ")?),
            lock: line("locked ").map(str::to_string),
        })
    });
    Ok(linked.collect())
}

/// The directory in `admins` whose `gitdir` names the worktree at `path`.
fn admin_of(admins: &Path, path: &Path) -> Option<PathBuf> {
    fs::read_dir(admins).ok()?.find_map(|entry| {
        let admin = entry.ok()?.path();
        // Relative to the admin directory under `worktree.useRelativePaths`.
        let dot_git = admin.join(fs::read_to_string(admin.join("gitdir")).ok()?.trim_end());
        same_place(dot_git.parent()?, path).then_some(admin)
    })
}

/// Whether the worktree is a real directory whose `.git` file names the admin
/// directory that names it.
fn is_intact(owned: &Owned) -> bool {
    let kind = |path: &Path| fs::symlink_metadata(path).map(|m| m.file_type());
    let dot_git = owned.path.join(".git");
    kind(&owned.path).is_ok_and(|t| t.is_dir())
        && kind(&dot_git).is_ok_and(|t| t.is_file())
        && fs::read_to_string(&dot_git).is_ok_and(|text| {
            text.strip_prefix("gitdir: ").is_some_and(|admin| {
                let named = owned.path.join(admin.trim_end()).canonicalize();
                named.is_ok_and(|named| owned.admin.canonicalize().is_ok_and(|a| a == named))
            })
        })
}

/// Resets the worktree to its commit, and returns whether it is clean at it
/// now.
fn reset(repo_root: &Path, owned: &Owned) -> bool {
    if !is_intact(owned) {
        return false;
    }
    let (Some(admin), Some(path)) = (owned.admin.to_str(), owned.path.to_str()) else {
        return false;
    };
    let git_dir = format!("--git-dir={admin}");
    let work_tree = format!("--work-tree={path}");
    let inside = [git_dir, work_tree];
    let run_with = |options: &[String], args: &[&str]| -> Result<String> {
        let mut full: Vec<&str> = inside.iter().chain(options).map(String::as_str).collect();
        full.extend(args);
        succeed(git(&owned.path, &full)?)
    };
    let Ok(hooks_off) = configured_hooks_off(|args| run_with(&[], args)) else {
        return false;
    };
    let run = |args: &[&str]| run_with(&hooks_off, args).ok();
    // `git worktree add` gave the worktree the repository's patterns; with
    // others, files of the commit would be missing and git would call it clean.
    let patterns = sparse_patterns(|args| succeed(git(repo_root, args).ok()?).ok());
    if patterns.is_none() || patterns != sparse_patterns(run) {
        return false;
    }
    // git takes the index's word for a file marked skip-worktree or
    // assume-unchanged. So the index is made again: `read-tree` lists the
    // commit's files and the refresh compares each with the one on disk, which
    // leaves the checkout only those that differ to write.
    empty_nested(owned, run).is_some()
        && delete_path(&owned.admin.join("index")).is_ok()
        && run(&["read-tree", &owned.head]).is_some()
        && {
            // It fails when a file differs.
            let _ = run(&["update-index", "-q", "--refresh"]);
            true
        }
        // Detached first: `reset --hard` on a branch the worktree was switched
        // to would move that branch.
        && run(&[
            "checkout",
            "--quiet",
            "--force",
            "--no-recurse-submodules",
            "--detach",
            &owned.head,
        ])
        .is_some()
        && run(&["clean", "-ffdq"]).is_some()
        && run(&["rev-parse", "--verify", "HEAD"]).is_some_and(|h| h.trim_end() == owned.head)
        && run(&[
            "status",
            "--porcelain",
            "--untracked-files=normal",
            "--ignore-submodules=all",
        ])
        .is_some_and(|changes| changes.is_empty())
}

/// Which files of a commit the checkout `run` runs git in leaves out: whether
/// its sparse patterns are in cone mode, and their text. `Some(None)` when it
/// leaves out none, `None` when that cannot be read.
fn sparse_patterns(run: impl Fn(&[&str]) -> Option<String>) -> Option<Option<(bool, String)>> {
    let is_set = |key: &str| {
        let value = run(&["config", "--type=bool", "--default=false", "--get", key])?;
        Some(value.trim_end() == "true")
    };
    if !is_set("core.sparseCheckout")? {
        return Some(None);
    }
    let file = run(&[
        "rev-parse",
        "--path-format=absolute",
        "--git-path",
        "info/sparse-checkout",
    ])?;
    let text = match fs::read_to_string(file.trim_end()) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => String::new(),
        text => text.ok()?,
    };
    Some(Some((is_set("core.sparseCheckoutCone")?, text)))
}

/// Empties every gitlink of the worktree's commit, and deletes any `.git` in a
/// directory with tracked files, which git neither reports nor cleans. `None`
/// when that fails.
fn empty_nested(owned: &Owned, run: impl Fn(&[&str]) -> Option<String>) -> Option<()> {
    // The commit's directories and gitlinks, each directory before what is in
    // it.
    let listing = run(&["ls-tree", "-r", "-d", "-z", "--full-tree", &owned.head])?;
    // A name that is not UTF-8 was read as another one, so what is at it cannot
    // be looked at.
    if listing.contains(char::REPLACEMENT_CHARACTER) {
        return None;
    }
    for entry in listing.split_terminator('\0') {
        let (kind, path) = entry.split_once('\t')?;
        let path = owned.path.join(path);
        match fs::symlink_metadata(&path) {
            Ok(found) if found.is_dir() => {}
            // Nothing below a symlink is looked at: with it gone, everything
            // listed under it is absent.
            Ok(_) => {
                delete_path(&path).ok()?;
                continue;
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => continue,
            Err(_) => return None,
        }
        if kind.starts_with("160000 ") {
            if fs::read_dir(&path).ok()?.next().is_some() {
                delete_path(&path).ok()?;
                fs::create_dir(&path).ok()?;
            }
        } else {
            delete_path(&path.join(".git")).ok()?;
        }
    }
    Some(())
}

/// Deletes the worktree and its registration. Never `git worktree prune`,
/// which would drop every worktree whose directory is missing just now.
fn delete(repo_root: &Path, owned: &Owned) -> Result<()> {
    let path = utf8(&owned.path)?;
    let args = ["worktree", "remove", "-f", "-f", path];
    // git resolves a symlink there, and would remove the worktree it names.
    if fs::symlink_metadata(&owned.path).is_ok_and(|m| m.is_symlink()) {
        delete_path(&owned.path)?;
    }
    if git(repo_root, &args)?.status.success() {
        return Ok(());
    }
    // git refuses a worktree whose `.git` file is damaged, and gives up on a
    // directory it may not write to. With the directory gone it only drops the
    // registration, unless the first run already did.
    delete_path(&owned.path)?;
    if linked_worktrees(repo_root)?
        .iter()
        .any(|w| w.path == owned.path)
    {
        succeed(git(repo_root, &args)?)?;
    }
    Ok(())
}

/// Deletes whatever is at `path`, following no symlink.
fn delete_path(path: &Path) -> Result<()> {
    let delete = || match fs::symlink_metadata(path) {
        Ok(found) if found.is_dir() => fs::remove_dir_all(path),
        Ok(_) => fs::remove_file(path),
        Err(err) => Err(err),
    };
    let deleted = delete().or_else(|err| {
        if err.kind() != io::ErrorKind::PermissionDenied {
            return Err(err);
        }
        unseal(path);
        delete()
    });
    match deleted {
        Err(err) if err.kind() != io::ErrorKind::NotFound => Err(WorktreeError::Git(format!(
            "failed to delete {}: {err}",
            path.display()
        ))),
        _ => Ok(()),
    }
}

/// Makes the directories under `path` writable again, so that their entries
/// can be deleted.
fn unseal(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if fs::symlink_metadata(path).is_ok_and(|m| m.is_dir()) {
            let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o700));
            for entry in fs::read_dir(path).into_iter().flatten().flatten() {
                unseal(&entry.path());
            }
        }
    }
    #[cfg(not(unix))]
    let _ = path;
}

/// The git options that turn off every hook the config defines
/// (`hook.<name>.event`), which `core.hooksPath` does not. `run` runs git where
/// the config is to be read.
fn configured_hooks_off(run: impl Fn(&[&str]) -> Result<String>) -> Result<Vec<String>> {
    let keys = run(&["config", "--list", "--name-only", "--null"])?;
    let names = keys
        .split('\0')
        .filter_map(|key| key.strip_prefix("hook.")?.strip_suffix(".event"));
    Ok(names
        .flat_map(|name| ["-c".to_string(), format!("hook.{name}.enabled=false")])
        .collect())
}

/// Runs git in `dir` with no hook from a hooks directory and no file monitor.
/// A command that updates a ref or an index needs [`configured_hooks_off`] too.
fn git(dir: &Path, args: &[&str]) -> Result<Output> {
    let mut full = vec![
        "-c",
        "core.hooksPath=/dev/null",
        "-c",
        "core.fsmonitor=false",
    ];
    full.extend(args);
    run_git_at(dir, &full)
}

/// The stdout of a git command that succeeded; its stderr as an error when it
/// did not.
fn succeed(output: Output) -> Result<String> {
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    if output.status.success() {
        Ok(text(&output.stdout))
    } else {
        Err(WorktreeError::Git(text(&output.stderr).trim().to_string()))
    }
}

fn utf8(path: &Path) -> Result<&str> {
    path.to_str().ok_or_else(|| {
        WorktreeError::Git(format!("the path {} is not valid UTF-8", path.display()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mark_reads_back_from_its_lock_reason_and_nothing_else_does() {
        let head = "a".repeat(40);
        let mark = Mark {
            id: "review-1",
            head: &head,
            created: 1_700_000_000,
        };
        assert_eq!(Mark::parse(&mark.reason()), Some(mark));
        for reason in [
            "".to_string(),
            "mine".to_string(),
            format!("rdm-throwaway id=../x head={head} created=1"),
            format!("rdm-throwaway id=x head={head}"),
            format!("rdm-throwaway id=x head={head} created=1 more"),
            "rdm-throwaway id=x head=main created=1".to_string(),
        ] {
            assert_eq!(Mark::parse(&reason), None, "{reason:?}");
        }
    }
}
