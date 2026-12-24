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
//! Nor does a reset ask git whether a tracked file is unchanged. git goes by
//! its index, whose flags and times anyone can set, and by the content as it
//! would add it, from which attributes remove line endings and `$Id$`. Creating
//! a worktree records the mode and the digest of every file the checkout wrote.
//! A reset deletes each file that differs from the record, has git write those
//! again, and holds all of them against the record once more. If one still
//! differs, a setting has changed what git writes, and the worktree is created
//! again.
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
//! stash its user made, or a change to the repository's settings, which include
//! its `info/attributes` and `info/exclude`.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};
use std::process::Output;

use sha2::{Digest as _, Sha256};

use crate::worktree::{Result, WorktreeError, run_git_at, worktrees_dir};

/// How old a throwaway worktree is, in seconds, before creating another one
/// deletes it: its user ended without removing it.
const MAX_AGE_SECONDS: u64 = 24 * 60 * 60;

/// The file in a worktree's admin directory that holds its [`Record`].
const RECORD: &str = "rdm-throwaway-files";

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
/// A reset gives every tracked file the bytes and the mode it was created with
/// and deletes untracked ones, nested repositories and the contents of
/// submodules included. It keeps ignored files, and leaves unchanged tracked
/// ones untouched, so a build in the worktree stays warm. A worktree it cannot
/// clean, or whose sparse checkout is no longer the repository's, is deleted
/// and created again.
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
    if let Some(made) = find(repo_root, id)? {
        record(repo_root, &made)?;
    }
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

/// What a checkout made of the commit's files: the [`fingerprint`] of each by
/// its path in the worktree.
type Record = BTreeMap<PathBuf, String>;

/// Records the files of a worktree that was just created.
fn record(repo_root: &Path, made: &Owned) -> Result<()> {
    let listing = git(
        repo_root,
        &[
            "ls-tree",
            "-r",
            "-z",
            "--name-only",
            "--full-tree",
            &made.head,
        ],
    )?;
    let listed = listing.stdout.clone();
    succeed(listing)?;
    let failed = |path: &Path, err: io::Error| {
        WorktreeError::Git(format!("failed to record {}: {err}", path.display()))
    };
    let mut text = Vec::new();
    for name in listed.split(|b| *b == 0).filter(|name| !name.is_empty()) {
        let path = made.path.join(path_from(name)?);
        // A gitlink, which a reset empties.
        if fs::symlink_metadata(&path).is_ok_and(|found| found.is_dir()) {
            continue;
        }
        text.extend(fingerprint(&path).map_err(|e| failed(&path, e))?.bytes());
        text.push(b'\t');
        text.extend(name);
        text.push(0);
    }
    // Renamed into place, so that there is never part of a record.
    let place = made.admin.join(RECORD);
    let partial = place.with_extension("new");
    fs::write(&partial, text)
        .and_then(|()| fs::rename(&partial, &place))
        .map_err(|e| failed(&place, e))
}

fn read_record(admin: &Path) -> Option<Record> {
    let text = fs::read(admin.join(RECORD)).ok()?;
    let entries = text.split(|b| *b == 0).filter(|entry| !entry.is_empty());
    entries
        .map(|entry| {
            let tab = entry.iter().position(|b| *b == b'\t')?;
            let fingerprint = String::from_utf8(entry[..tab].to_vec()).ok()?;
            Some((path_from(&entry[tab + 1..]).ok()?, fingerprint))
        })
        .collect()
}

/// The mode of the file or symlink at `path`, and the digest of its bytes or
/// its target. A sparse checkout leaves out files, so that nothing is there has
/// a fingerprint too.
fn fingerprint(path: &Path) -> io::Result<String> {
    let found = match fs::symlink_metadata(path) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok("absent".to_string()),
        found => found?,
    };
    let mut digest = Sha256::new();
    if found.is_symlink() {
        digest.update(fs::read_link(path)?.as_os_str().as_encoded_bytes());
    } else if found.is_file() {
        let mut file = fs::File::open(path)?;
        let mut buffer = vec![0; 64 * 1024];
        loop {
            match file.read(&mut buffer)? {
                0 => break,
                n => digest.update(&buffer[..n]),
            }
        }
    } else {
        return Err(io::Error::other("neither a file nor a symlink"));
    }
    #[cfg(unix)]
    let mode = std::os::unix::fs::MetadataExt::mode(&found);
    #[cfg(not(unix))]
    let mode = u32::from(found.is_symlink());
    let digest: String = digest
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    Ok(format!("{mode:o} {digest}"))
}

/// The files of the record that are not in the worktree as recorded.
fn changed<'a>(owned: &'a Owned, files: &'a Record) -> impl Iterator<Item = PathBuf> + 'a {
    files.iter().filter_map(|(path, recorded)| {
        let path = owned.path.join(path);
        let same = fingerprint(&path).is_ok_and(|found| found == *recorded);
        (!same).then_some(path)
    })
}

/// A path as git prints it with `-z`.
fn path_from(name: &[u8]) -> Result<PathBuf> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        Ok(std::ffi::OsStr::from_bytes(name).into())
    }
    #[cfg(not(unix))]
    str::from_utf8(name)
        .map(PathBuf::from)
        .map_err(|err| WorktreeError::Git(format!("a file name is not valid UTF-8: {err}")))
}

/// Resets the worktree to its commit, and returns whether it is clean at it
/// now.
fn reset(repo_root: &Path, owned: &Owned) -> bool {
    if !is_intact(owned) {
        return false;
    }
    let Some(files) = read_record(&owned.admin) else {
        return false;
    };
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
    // What is left of the files after this is as recorded, so the new index may
    // take it as it is: the refresh notes each file's times, and the checkout
    // writes only the missing ones.
    clear_planted(owned, &files, run).is_some()
        && changed(owned, &files).all(|path| delete_path(&path).is_ok())
        && delete_path(&owned.admin.join("index")).is_ok()
        && run(&["read-tree", &owned.head]).is_some()
        && {
            // It fails when a file is missing.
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
        // An ignore file that `clean` deleted may have hidden others from it.
        && run(&["ls-files", "--others", "--exclude-standard"]).is_some_and(|left| left.is_empty())
        && changed(owned, &files).next().is_none()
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

/// Empties every gitlink of the worktree's commit, and deletes from each of its
/// directories what git would act on and the checkout did not write: a `.git`,
/// which git neither reports nor cleans, and an attributes or ignore file,
/// which has a say in what git writes and cleans. `None` when that fails.
fn clear_planted(
    owned: &Owned,
    files: &Record,
    run: impl Fn(&[&str]) -> Option<String>,
) -> Option<()> {
    let delete_unrecorded = |dir: &Path, names: &[&str]| {
        names
            .iter()
            .map(|name| dir.join(name))
            .filter(|path| !files.contains_key(path))
            .try_for_each(|path| delete_path(&owned.path.join(path)).ok())
    };
    delete_unrecorded(Path::new(""), &[".gitattributes", ".gitignore"])?;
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
        let dir = Path::new(path);
        let path = owned.path.join(dir);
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
            delete_unrecorded(dir, &[".git", ".gitattributes", ".gitignore"])?;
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
