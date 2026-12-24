//! [`GitStore::pull`]: brings a remote's commits into the current branch and
//! the working tree, beside whatever other rdm processes do there.
//!
//! The remote is asked first, under the sync lock only. Everything else
//! happens under the tree lock, so nothing here is read twice: the merge is
//! computed in the object database, and what it changes is compared with the
//! working tree before anything changes. rdm then writes the files itself,
//! as its commits and discards do, so no hook and no smudge filter runs, and
//! none can wait for the lock this holds.
//!
//! The files are written first and HEAD is moved second. A process that dies
//! in between leaves incoming texts that are not committed: the next pull
//! finds them there, accepts them and finishes. The other order would show
//! the pulled work as reverted, and a commit of the whole tree would revert
//! it.

use std::collections::BTreeSet;

use gix::bstr::ByteSlice;
use rdm_kernel::error::{Error, Result, SyncError, SyncStep};
use rdm_kernel::session::{harness_barrier, journal};
use rdm_kernel::store::RelPath;
use rdm_store_fs::{NewFile, TreeLock};

use crate::remote::{CurrentBranch, same_file};
use crate::repo::GitRepo;
use crate::{GitStore, MergeConflictResult, PullOutcome, PullResult};

/// The environment variable naming a harness barrier file that a pull waits
/// at once it holds the tree lock and has checked everything, before its
/// first file changes. See [`harness_barrier`].
const HARNESS_PULL_BARRIER: &str = "RDM_HARNESS_PULL_BARRIER";

/// The git settings that turn every hook off. A command that runs under the
/// tree lock needs them: a hook that calls `rdm` would wait for the lock its
/// own parent holds.
pub(crate) const NO_HOOKS: [&str; 2] = ["-c", "core.hooksPath=/dev/null"];

/// A test-only step between the files and HEAD.
#[cfg(test)]
type Seam = Box<dyn FnMut() -> Result<()>>;

#[cfg(test)]
thread_local! {
    /// Run between the files and HEAD; an error stands for a HEAD that could
    /// not be moved.
    static BEFORE_HEAD_SEAM: std::cell::RefCell<Option<Seam>> =
        const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
fn before_head() -> Result<()> {
    BEFORE_HEAD_SEAM.with(|seam| seam.borrow_mut().as_mut().map_or(Ok(()), |seam| seam()))
}

#[cfg(not(test))]
fn before_head() -> Result<()> {
    Ok(())
}

/// What a merge in the object database came to.
enum Merged {
    /// The tree both sides make together.
    Tree(gix::ObjectId),
    /// The paths it cannot decide.
    Conflict(Vec<String>),
}

/// What became of a conflicting merge that was to be started.
enum Started {
    /// Whether it was, and the paths to resolve.
    Conflict(bool, Vec<String>),
    /// It was, and git could do it after all: a merge driver that needs the
    /// working tree, say.
    Merged,
}

/// One path on which HEAD and the pulled commit differ.
struct Incoming {
    path: RelPath,
    /// What HEAD has there.
    old: Option<gix::ObjectId>,
    /// What the pulled commit has there, and whether it may be executed.
    new: Option<(gix::ObjectId, bool)>,
}

/// What the working tree has at a path.
enum OnDisk {
    Nothing,
    File(gix::ObjectId),
    /// Something else at this path: that one, or one above it.
    Other(String),
}

impl GitStore {
    /// Fetches from `remote` and brings its commits on the branch named like
    /// the current one into that and into the working tree.
    ///
    /// Uncommitted changes to files the pull does not touch stay as they
    /// are, in their changesets. The pull is applied as a whole or not at
    /// all, and every other write, commit and discard of rdm waits
    /// meanwhile. What a changeset says of the files that were pulled is
    /// retired: it is now committed.
    ///
    /// When both sides changed the same lines, nothing changes and the
    /// outcome names the files. A store that is not
    /// [unattended](rdm_kernel::store::repo::Unattended) then also starts
    /// the merge in the working tree, for `rdm resolve`, unless there are
    /// uncommitted changes.
    ///
    /// # Errors
    ///
    /// [`Error::Sync`], with nothing changed but what was fetched:
    /// [`SyncError::InTheWay`] when a file the pull changes holds something
    /// that is not committed; [`SyncError::Unwritable`] when it changes
    /// something other than regular files at ordinary paths;
    /// [`SyncError::NoBranch`], [`SyncError::NoRemoteBranch`],
    /// [`SyncError::InProgress`] and [`SyncError::CannotMerge`]; and those of
    /// [`GitRepo::git_fetch`]. [`Error::PlanRepoBusy`] when another process
    /// holds the plan repo, [`Error::Io`] when a file cannot be written, and
    /// [`Error::Git`] when the repository cannot be read or written.
    pub fn pull(&mut self, remote: &str) -> Result<PullOutcome> {
        self.git.require_remote(remote)?;
        let sync = self.git.sync_lock()?;
        // Asked for before the remote is, which may take long; what counts is
        // the answer under the tree lock.
        self.git.branch_to_pull_into()?;
        self.git.fetch_locked(&sync, remote)?;
        let tree = self.inner.lock_tree()?;
        self.pull_fetched(&tree, remote)
    }

    /// The part of [`GitStore::pull`] after the fetch, under the tree lock.
    fn pull_fetched(&mut self, tree: &TreeLock, remote: &str) -> Result<PullOutcome> {
        let branch = self.git.branch_to_pull_into()?;
        let Some(theirs) = self.git.reference_id(&branch.tracking(remote))? else {
            return Err(SyncError::NoRemoteBranch {
                remote: remote.to_string(),
                branch: branch.name,
            }
            .into());
        };
        let pulled = |commits_merged, changed| {
            PullOutcome::Success(PullResult {
                remote: remote.to_string(),
                branch: branch.name.clone(),
                commits_merged,
                changed,
            })
        };
        let (ahead, behind) = self.git.ahead_behind(branch.head, theirs)?;
        if behind == 0 {
            return Ok(pulled(0, false));
        }
        let (target, log) = if ahead == 0 {
            (theirs, format!("pull {remote}: Fast-forward"))
        } else {
            let message = self.git.merge_message(remote, &branch, theirs)?;
            match self.git.merge_in_objects(remote, &branch, theirs)? {
                Merged::Tree(merged) => {
                    let parents = vec![branch.head, theirs];
                    let commit = self.git.write_commit(merged, parents, &message)?;
                    (commit, format!("pull {remote}: Merge made by rdm"))
                }
                Merged::Conflict(files) => {
                    return Ok(match self.start_merge(theirs, &message, files)? {
                        Started::Conflict(merge_started, conflicted_files) => {
                            PullOutcome::Conflict(MergeConflictResult {
                                remote: remote.to_string(),
                                branch: branch.name,
                                conflicted_files,
                                merge_started,
                            })
                        }
                        Started::Merged => pulled(behind, true),
                    });
                }
            }
        };
        self.apply_pull(tree, branch.head, target, &log)?;
        Ok(pulled(behind, true))
    }

    /// Starts the merge of `theirs`, which conflicts in `files`, in the
    /// working tree, for the person at the terminal to resolve. It is not
    /// started when nobody is there, or when the tree has uncommitted
    /// changes, which aborting the merge would lose.
    fn start_merge(
        &self,
        theirs: gix::ObjectId,
        message: &str,
        files: Vec<String>,
    ) -> Result<Started> {
        if self.git.unattended.is_some() || !self.git.git_status_all()?.is_empty() {
            return Ok(Started::Conflict(false, files));
        }
        // rdm's commits bypass the index, which `git merge` starts from.
        self.git.sync_index_to_head()?;
        let theirs = theirs.to_string();
        let args = ["merge", "--no-ff", "--no-edit", "-m", message, &theirs];
        let output = self.git.run_git(&[&NO_HOOKS[..], &args].concat())?;
        if output.status.success() {
            return Ok(Started::Merged);
        }
        let unmerged = self.git.git_list_unmerged()?;
        if unmerged.is_empty() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(Error::Git(format!("git merge failed: {}", stderr.trim())));
        }
        Ok(Started::Conflict(true, unmerged))
    }

    /// Makes the working tree and HEAD those of `target`, a descendant of
    /// `head`, which HEAD is; or changes nothing.
    fn apply_pull(
        &self,
        tree: &TreeLock,
        head: gix::ObjectId,
        target: gix::ObjectId,
        log: &str,
    ) -> Result<()> {
        let incoming = self.git.incoming(head, target)?;
        self.git.require_writable(&incoming)?;
        self.git.require_out_of_the_way(&incoming)?;
        let files = self.git.contents(&incoming)?;
        // Test seam, inert unless the harness variable is set.
        harness_barrier(HARNESS_PULL_BARRIER);

        let applied = self.inner.apply_files(tree, &files)?;
        if let Err(failed) = before_head().and_then(|()| self.git.move_head(head, target, log)) {
            return Err(match applied.undo(tree) {
                Ok(()) => failed,
                Err(left) => Error::Git(format!("{failed}; and {left}")),
            });
        }
        // The pull is done, and nothing below may say otherwise. A journal
        // that keeps a record says too much until its next commit, and an
        // index that is behind misleads only `git status`, until rdm's next
        // commit resets it.
        self.retire(&incoming);
        let _ = self.git.sync_index_to_head();
        Ok(())
    }

    /// Takes the pulled paths out of every changeset. Under the tree lock no
    /// record of a write is still to come, so this misses none.
    fn retire(&self, incoming: &[Incoming]) {
        let Some(paths) = self.session_paths.as_ref() else {
            return;
        };
        let pulled: BTreeSet<&str> = incoming.iter().map(|file| file.path.as_str()).collect();
        for id in journal::list_changeset_ids(paths).unwrap_or_default() {
            let mut entries = journal::read_journal(paths, &id).unwrap_or_default();
            entries.retain(|entry| pulled.contains(entry.path.as_str()));
            if !entries.is_empty() {
                let _ = journal::truncate(paths, &id, &entries);
            }
        }
    }
}

impl GitRepo {
    /// The current branch, if something can be merged into it now.
    fn branch_to_pull_into(&self) -> Result<CurrentBranch> {
        use gix::state::InProgress;
        let what = match self.repo.to_thread_local().state() {
            Some(InProgress::Merge) => Some("a merge"),
            Some(InProgress::CherryPick | InProgress::CherryPickSequence) => Some("a cherry-pick"),
            Some(InProgress::Revert | InProgress::RevertSequence) => Some("a revert"),
            Some(InProgress::Rebase | InProgress::RebaseInteractive) => Some("a rebase"),
            Some(InProgress::ApplyMailbox | InProgress::ApplyMailboxRebase) => {
                Some("applying patches")
            }
            Some(InProgress::Bisect) | None => None,
        };
        if let Some(what) = what {
            return Err(SyncError::InProgress {
                what: what.to_string(),
            }
            .into());
        }
        Ok(self.current_branch()?.ok_or(SyncError::NoBranch)?)
    }

    /// The message `git merge` would give the merge of `remote`'s branch.
    fn merge_message(
        &self,
        remote: &str,
        branch: &CurrentBranch,
        theirs: gix::ObjectId,
    ) -> Result<String> {
        let name = &branch.name;
        let merged = format!("{theirs}\t\tremote-tracking branch '{remote}/{name}' of .\n");
        let args = ["fmt-merge-msg"];
        let output = rdm_git::run_git_at_with_input(&self.root, &args, merged.as_bytes())?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(Error::Git(format!(
                "git fmt-merge-msg failed: {}",
                stderr.trim()
            )));
        }
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    }

    /// Merges `theirs` into `branch` in the object database alone.
    ///
    /// A merge driver that the operator configured runs, so this has the
    /// limits a fetch has.
    fn merge_in_objects(
        &self,
        remote: &str,
        branch: &CurrentBranch,
        theirs: gix::ObjectId,
    ) -> Result<Merged> {
        let refused = |reason: &str| {
            Err(SyncError::CannotMerge {
                reason: reason.to_string(),
            }
            .into())
        };
        let ours = branch.head.to_string();
        let theirs = theirs.to_string();
        let base = self.run_git(&["merge-base", &ours, &theirs])?;
        if base.status.code() == Some(1) {
            let shallow = self.repo.to_thread_local().is_shallow();
            let shallow = shallow.map_err(|err| Error::Git(rdm_git::gix_error_text(&err)))?;
            return refused(if shallow {
                "the plan repo is a shallow clone, and no commit it has is also the remote's, so \
                 nothing can be merged — run `git fetch --unshallow` in it, then pull again"
            } else {
                "the plan repo and the remote's branch have no commit in common, so rdm does not \
                 merge them — check that the remote is the right one"
            });
        }
        let args = [
            "merge-tree",
            "--write-tree",
            "-z",
            "--name-only",
            "--no-messages",
            &ours,
            &theirs,
        ];
        // 1 is a conflict, and 129 a git that does not know the options.
        let expected = [Some(1), Some(129)];
        let found = self.merge_files();
        let merged = self
            .run_sync(SyncStep::Merge, remote, &args, |printed| {
                expected.contains(&printed.status.code())
            })
            .inspect_err(|_| {
                // What a merge that was ended had written for its driver.
                for left in self.merge_files().difference(&found) {
                    let _ = std::fs::remove_file(left);
                }
            })?;
        if merged.status.code() == Some(129) {
            return refused(
                "the plan repo and the remote both have commits the other does not, and merging \
                 them needs git 2.38 or newer — update git, or run `git pull` in the plan repo",
            );
        }
        let mut fields = merged
            .raw_stdout
            .split(|byte| *byte == 0)
            .filter(|field| !field.is_empty());
        let tree = fields
            .next()
            .and_then(|id| gix::ObjectId::from_hex(id.trim()).ok())
            .ok_or_else(|| Error::Git("git merge-tree printed no tree".to_string()))?;
        if merged.status.success() {
            return Ok(Merged::Tree(tree));
        }
        let files: BTreeSet<String> = fields
            .map(|path| String::from_utf8_lossy(path).into_owned())
            .collect();
        Ok(Merged::Conflict(files.into_iter().collect()))
    }

    /// The files git has made in the working tree for a merge driver, which
    /// it removes when the driver is done.
    fn merge_files(&self) -> BTreeSet<std::path::PathBuf> {
        let entries = std::fs::read_dir(&self.root).into_iter().flatten();
        entries
            .filter_map(|entry| Some(entry.ok()?.path()))
            .filter(|path| {
                let name = path.file_name().unwrap_or_default();
                name.to_string_lossy().starts_with(".merge_file_")
            })
            .collect()
    }

    /// The paths on which `head` and `target` differ.
    ///
    /// # Errors
    ///
    /// [`SyncError::Unwritable`] for one that is not a regular file on both
    /// sides, or whose path this process would not write to.
    fn incoming(&self, head: gix::ObjectId, target: gix::ObjectId) -> Result<Vec<Incoming>> {
        let (head, target) = (head.to_string(), target.to_string());
        let args = [
            "diff-tree",
            "-r",
            "-z",
            "--raw",
            "--no-abbrev",
            "--no-renames",
            "--ignore-submodules=none",
            &head,
            &target,
        ];
        let output = self.run_git(&args)?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(Error::Git(format!("git diff-tree failed: {stderr}")));
        }
        let mut fields = output.stdout.split(|byte| *byte == 0);
        let mut incoming = Vec::new();
        while let (Some(change), Some(path)) = (fields.next(), fields.next()) {
            incoming.push(parse_incoming(change, path)?);
        }
        Ok(incoming)
    }

    /// Refuses a pull that would write through a symbolic link, or make a
    /// directory of a file or a file of a directory.
    fn require_writable(&self, incoming: &[Incoming]) -> Result<()> {
        let paths = |written: bool| -> BTreeSet<&str> {
            incoming
                .iter()
                .filter(|file| file.new.is_some() == written)
                .map(|file| file.path.as_str())
                .collect()
        };
        let (written, deleted) = (paths(true), paths(false));
        for file in incoming {
            let path = file.path.as_str();
            for above in above(path) {
                let reason = match std::fs::symlink_metadata(self.root.join(above)) {
                    Ok(found) if found.is_symlink() => "is below a symbolic link",
                    _ if deleted.contains(above) => "is below what was a file",
                    _ if written.contains(above) => {
                        return Err(unwritable(above, "takes the place of a directory"));
                    }
                    _ => continue,
                };
                return Err(unwritable(path, reason));
            }
        }
        Ok(())
    }

    /// Refuses a pull that would change a file which is neither as in HEAD
    /// nor as the pull would leave it: only the file itself holds that then.
    fn require_out_of_the_way(&self, incoming: &[Incoming]) -> Result<()> {
        let mut documents = BTreeSet::new();
        for file in incoming {
            let new = file.new.map(|(id, _)| id);
            match self.on_disk(file.path.as_str())? {
                OnDisk::Nothing if file.old.is_none() || new.is_none() => {}
                OnDisk::File(found) if Some(found) == file.old || Some(found) == new => {}
                OnDisk::File(found)
                    if self.other_case(file, incoming).is_some_and(|other| {
                        // One file with two names here. What it holds is
                        // judged once, at the deleted one, and may already be
                        // what the pull brings.
                        other.new.is_none() || Some(found) == other.new.map(|(id, _)| id)
                    }) => {}
                OnDisk::Nothing | OnDisk::File(_) => {
                    documents.insert(self.label(file.path.as_str()));
                }
                OnDisk::Other(path) => {
                    documents.insert(self.label(&path));
                }
            }
        }
        if documents.is_empty() {
            return Ok(());
        }
        Err(SyncError::InTheWay {
            documents: documents.into_iter().collect(),
        }
        .into())
    }

    /// The other half of a rename that changes only the case of `file`'s
    /// path, on a disk where both names are one file: the deleted name for
    /// an added one, and the reverse. Deletes are made first, so the file
    /// goes away before the new name is written.
    fn other_case<'a>(&self, file: &Incoming, incoming: &'a [Incoming]) -> Option<&'a Incoming> {
        let path = file.path.as_str();
        let lower = path.to_lowercase();
        incoming.iter().find(|other| {
            let name = other.path.as_str();
            let renames = |from: &Incoming, to: &Incoming| from.new.is_none() && to.old.is_none();
            (renames(file, other) || renames(other, file))
                && name != path
                && name.to_lowercase() == lower
                && same_file(&self.root.join(name), &self.root.join(path))
        })
    }

    /// What the working tree has at `path`, no symbolic link followed.
    fn on_disk(&self, path: &str) -> Result<OnDisk> {
        for above in above(path) {
            match std::fs::symlink_metadata(self.root.join(above)) {
                Ok(found) if found.is_dir() => {}
                Ok(_) => return Ok(OnDisk::Other(above.to_string())),
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                    return Ok(OnDisk::Nothing);
                }
                Err(err) => return Err(unreadable(above, &err)),
            }
        }
        let file = self.root.join(path);
        match std::fs::symlink_metadata(&file) {
            Ok(found) if found.is_file() => {}
            Ok(_) => return Ok(OnDisk::Other(path.to_string())),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(OnDisk::Nothing),
            Err(err) => return Err(unreadable(path, &err)),
        }
        let content = std::fs::read(&file).map_err(|err| unreadable(path, &err))?;
        let hash = self.repo.to_thread_local().object_hash();
        gix::objs::compute_hash(hash, gix::objs::Kind::Blob, &content)
            .map(OnDisk::File)
            .map_err(|err| Error::Git(format!("failed to hash {path}: {err}")))
    }

    /// What `incoming` leaves at each path.
    fn contents(&self, incoming: &[Incoming]) -> Result<Vec<(RelPath, Option<NewFile>)>> {
        let repo = self.repo.to_thread_local();
        incoming
            .iter()
            .map(|file| {
                let new = match file.new {
                    Some((id, executable)) => {
                        let mut blob = repo.find_object(id).map_err(|err| {
                            let why = rdm_git::gix_error_text(&err);
                            Error::Git(format!("failed to read {}: {why}", file.path.as_str()))
                        })?;
                        Some(NewFile {
                            content: std::mem::take(&mut blob.data),
                            executable,
                        })
                    }
                    None => None,
                };
                Ok((file.path.clone(), new))
            })
            .collect()
    }

    /// Moves HEAD's branch from `head` to `target`.
    ///
    /// # Errors
    ///
    /// [`SyncError::CannotMerge`] when it is no longer at `head`, and
    /// [`Error::Git`] when it cannot be moved. It has not been moved then.
    fn move_head(&self, head: gix::ObjectId, target: gix::ObjectId, log: &str) -> Result<()> {
        let repo = self.repo.to_thread_local();
        let moved = self.compare_and_swap_head(&repo, Some(head), target, log);
        // Whatever it said: with HEAD there, the files must stay.
        if matches!(moved, Ok(true)) || self.head_commit_oid(&repo) == Some(target) {
            return Ok(());
        }
        moved.and_then(|_| {
            Err(SyncError::CannotMerge {
                reason: "another program moved the branch while the pull was being applied. \
                         Nothing was changed — pull again"
                    .to_string(),
            }
            .into())
        })
    }
}

/// One record of `git diff-tree -z --raw`: `change` is
/// `:<old mode> <new mode> <old id> <new id> <status>`.
fn parse_incoming(change: &[u8], path: &[u8]) -> Result<Incoming> {
    let malformed = || {
        let change = change.as_bstr();
        Error::Git(format!(
            "git diff-tree printed what rdm does not know: {change}"
        ))
    };
    let shown = path.as_bstr().to_string();
    let mut fields = change
        .strip_prefix(b":")
        .ok_or_else(malformed)?
        .split(|byte| *byte == b' ');
    let mut next = || fields.next().ok_or_else(malformed);
    let (old_mode, new_mode, old, new) = (next()?, next()?, next()?, next()?);
    let side = |mode: &[u8], id: &[u8]| -> Result<Option<gix::ObjectId>> {
        match mode {
            b"000000" => return Ok(None),
            b"120000" => return Err(unwritable(&shown, "is or was a symbolic link")),
            b"160000" => return Err(unwritable(&shown, "is or was a submodule")),
            _ if mode.starts_with(b"100") => {}
            _ => return Err(unwritable(&shown, "is or was no regular file")),
        }
        let id = gix::ObjectId::from_hex(id).map_err(|_| malformed())?;
        Ok(Some(id))
    };
    let (old, new) = (side(old_mode, old)?, side(new_mode, new)?);
    let valid = |component: &[u8]| {
        let options = gix::validate::path::component::Options::default();
        gix::validate::path::component(component.as_bstr(), None, options).is_ok()
    };
    if !path.split(|byte| *byte == b'/').all(valid) {
        return Err(unwritable(&shown, "has a name that is not safe to write"));
    }
    let path = path
        .to_str()
        .ok()
        .and_then(|path| RelPath::new(path).ok())
        .ok_or_else(|| unwritable(&shown, "has a name that is not text"))?;
    Ok(Incoming {
        path,
        old,
        new: new.map(|id| (id, new_mode == b"100755")),
    })
}

/// The directories above `path`, outermost first.
fn above(path: &str) -> impl Iterator<Item = &str> {
    path.match_indices('/').map(|(end, _)| &path[..end])
}

fn unwritable(path: &str, reason: &str) -> Error {
    SyncError::Unwritable {
        path: path.to_string(),
        reason: reason.to_string(),
    }
    .into()
}

fn unreadable(path: &str, err: &std::io::Error) -> Error {
    Error::Git(format!("failed to read {path}: {err}"))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;
    use std::time::Duration;

    use rdm_kernel::session::SessionId;
    use rdm_kernel::store::repo::Unattended;
    use rdm_kernel::store::{PlanRepo, Store};

    use super::*;
    use crate::git_test_support::git;
    use crate::sync_fixture::{SEED, Synced, path, printed, write};

    /// What the remote's branch gets while the plan repo is not looking.
    const THEIRS: &[(&str, Option<&str>)] = &[
        (SEED, Some("theirs\n")),
        ("new/deep/doc.md", Some("new\n")),
        ("gone/old.md", None),
    ];

    /// A plan repo behind its remote by [`THEIRS`], and ahead of it by an
    /// unrelated commit when `diverged`.
    fn behind(diverged: bool) -> Synced {
        let synced = Synced::new();
        synced.plan_commits(&[("gone/old.md", Some("old\n")), ("kept.md", Some("kept\n"))]);
        synced.git(&["push", "-q", "origin", "main"]);
        git(
            &synced.other(),
            &["pull", "-q", "--ff-only", "origin", "main"],
        );
        synced.other_pushes(THEIRS);
        if diverged {
            synced.plan_commits(&[("ours.md", Some("ours\n"))]);
        }
        synced
    }

    fn unattended(store: &mut GitStore) {
        store.set_unattended(Unattended {
            limit: Duration::from_secs(60),
            stop: Arc::new(AtomicBool::new(false)),
        });
    }

    #[track_caller]
    fn sync_error(result: Result<PullOutcome>) -> SyncError {
        match result {
            Err(Error::Sync(err)) => err,
            other => panic!("expected a sync error: {other:?}"),
        }
    }

    #[track_caller]
    fn assert_pulled(outcome: PullOutcome, commits: usize) {
        match outcome {
            PullOutcome::Success(pulled) => {
                assert_eq!(
                    (pulled.commits_merged, pulled.changed),
                    (commits, commits > 0)
                );
            }
            PullOutcome::Conflict(conflict) => panic!("{conflict:?}"),
        }
    }

    fn journal_of(synced: &Synced, id: &str) -> Vec<String> {
        let store = synced.store(id);
        let id = SessionId::new(id).unwrap();
        let entries = journal::read_journal(store.session_paths().unwrap(), &id).unwrap();
        entries.into_iter().map(|entry| entry.path).collect()
    }

    /// Runs `change` between the files and HEAD of every pull of this
    /// thread, until the answer is dropped.
    fn before_head_runs(change: impl FnMut() -> Result<()> + 'static) -> impl Drop {
        struct Installed;
        impl Drop for Installed {
            fn drop(&mut self) {
                BEFORE_HEAD_SEAM.set(None);
            }
        }
        BEFORE_HEAD_SEAM.set(Some(Box::new(change)));
        Installed
    }

    #[test]
    fn a_pull_brings_files_head_and_index_and_leaves_the_rest() {
        for diverged in [false, true] {
            let synced = behind(diverged);
            let before = synced.git(&["rev-parse", "HEAD"]);
            let mut mine = synced.store("mine");
            write(&mut mine, "staged.md", "staged");
            write(&mut mine, "kept.md", "edited");
            std::fs::write(synced.plan().join("scratch.md"), "by hand").unwrap();

            assert_pulled(synced.store("puller").pull("origin").unwrap(), 1);

            assert_eq!(synced.text(SEED).as_deref(), Some("theirs\n"));
            assert_eq!(synced.text("new/deep/doc.md").as_deref(), Some("new\n"));
            assert!(!synced.plan().join("gone").exists(), "nor its directory");
            for (path, text) in [
                ("staged.md", "staged"),
                ("kept.md", "edited"),
                ("scratch.md", "by hand"),
            ] {
                assert_eq!(synced.text(path).as_deref(), Some(text));
            }
            assert_eq!(
                synced.git(&["status", "--porcelain"]),
                "M kept.md\n?? scratch.md\n?? staged.md"
            );
            let theirs = synced.git(&["rev-parse", "origin/main"]);
            let parents = synced.git(&["log", "-1", "--format=%P|%B"]);
            if diverged {
                let message = "Merge remote-tracking branch 'origin/main'";
                assert_eq!(parents, format!("{before} {theirs}|{message}"));
            } else {
                assert_eq!(synced.git(&["rev-parse", "HEAD"]), theirs);
            }
            synced.git(&["fsck", "--strict"]);
            assert_eq!(synced.git(&["symbolic-ref", "HEAD"]), "refs/heads/main");

            // The session's work lands on top of it, and nothing else does.
            mine.commit_changeset(Some("mine"), &[]).unwrap();
            assert_eq!(
                synced.git(&["diff", "--name-only", "HEAD~1", "HEAD"]),
                "kept.md\nstaged.md"
            );
            assert_pulled(synced.store("puller").pull("origin").unwrap(), 0);
        }
    }

    #[test]
    fn a_merge_on_another_branch_is_named_as_git_names_it() {
        let synced = Synced::new();
        synced.git(&["checkout", "-q", "-b", "topic"]);
        synced.git(&["push", "-q", "origin", "topic"]);
        git(&synced.other(), &["fetch", "-q"]);
        git(&synced.other(), &["checkout", "-q", "topic"]);
        std::fs::write(synced.other().join("theirs.md"), "theirs").unwrap();
        git(&synced.other(), &["add", "."]);
        git(&synced.other(), &["commit", "-q", "-m", "theirs"]);
        git(&synced.other(), &["push", "-q", "origin", "topic"]);
        synced.plan_commits(&[("ours.md", Some("ours"))]);
        assert_pulled(synced.store("a").pull("origin").unwrap(), 1);
        assert_eq!(
            synced.git(&["log", "-1", "--format=%s"]),
            "Merge remote-tracking branch 'origin/topic' into topic"
        );
        // git's own merge of the same two makes the same commit, but for its
        // author and its date.
        let ours = synced.git(&["rev-parse", "HEAD^{tree}"]);
        synced.git(&["reset", "-q", "--hard", "HEAD~1"]);
        synced.git(&["merge", "-q", "--no-edit", "origin/topic"]);
        assert_eq!(synced.git(&["rev-parse", "HEAD^{tree}"]), ours);
        assert_eq!(
            synced.git(&["log", "-1", "--format=%s"]),
            "Merge remote-tracking branch 'origin/topic' into topic"
        );
    }

    /// Each kind of thing that is not committed and where the pull would
    /// write, with the path the refusal names.
    #[test]
    fn a_file_in_the_way_stops_the_pull_and_is_named() {
        type Obstruct = fn(&Synced);
        let cases: &[(&str, Obstruct, &str)] = &[
            (
                "edited by a session",
                |synced| write(&mut synced.store("other"), SEED, "mine"),
                SEED,
            ),
            (
                "edited by hand",
                |synced| std::fs::write(synced.plan().join(SEED), "mine").unwrap(),
                SEED,
            ),
            (
                "deleted by a session",
                |synced| {
                    let mut store = synced.store("other");
                    Store::delete(&mut store, &RelPath::new(SEED).unwrap()).unwrap();
                    Store::commit(&mut store).unwrap();
                },
                SEED,
            ),
            (
                "edited, and deleted by the remote",
                |synced| write(&mut synced.store("other"), "gone/old.md", "mine"),
                "gone/old.md",
            ),
            (
                "untracked, where the remote adds a file",
                |synced| write(&mut synced.store("other"), "new/deep/doc.md", "mine"),
                "new/deep/doc.md",
            ),
            (
                "a directory in the place of a file",
                |synced| {
                    let place = synced.plan().join("new/deep/doc.md");
                    std::fs::create_dir_all(&place).unwrap();
                    std::fs::write(place.join("x"), "mine").unwrap();
                },
                "new/deep/doc.md",
            ),
            (
                "a file in the place of a directory",
                |synced| std::fs::write(synced.plan().join("new"), "mine").unwrap(),
                "new",
            ),
            #[cfg(unix)]
            (
                "a symbolic link in the place of a file",
                |synced| {
                    let place = synced.plan().join(SEED);
                    std::fs::rename(&place, synced.plan().join("moved")).unwrap();
                    std::os::unix::fs::symlink("moved", place).unwrap();
                },
                SEED,
            ),
        ];
        for (at, (what, obstruct, named)) in cases.iter().enumerate() {
            // Both kinds of pull, by turns.
            let synced = behind(at % 2 == 1);
            write(&mut synced.store("bystander"), "staged.md", "staged");
            obstruct(&synced);
            let before = synced.everything();
            assert_eq!(
                sync_error(synced.store("puller").pull("origin")),
                SyncError::InTheWay {
                    documents: vec![named.to_string()]
                },
                "{what}"
            );
            assert_eq!(synced.everything(), before, "{what}");
        }
    }

    /// The state a pull leaves that died between its files and HEAD.
    #[test]
    fn a_file_that_holds_what_the_pull_brings_is_not_in_the_way() {
        for diverged in [false, true] {
            let synced = behind(diverged);
            write(&mut synced.store("other"), SEED, "theirs\n");
            write(&mut synced.store("other"), "unrelated.md", "mine");
            std::fs::remove_dir_all(synced.plan().join("gone")).unwrap();
            assert_pulled(synced.store("puller").pull("origin").unwrap(), 1);
            assert_eq!(synced.git(&["status", "--porcelain"]), "?? unrelated.md");
            assert_eq!(synced.text("new/deep/doc.md").as_deref(), Some("new\n"));
            assert_eq!(
                journal_of(&synced, "other"),
                ["unrelated.md"],
                "what was pulled is nobody's change any more"
            );
        }
    }

    /// A plan repo with a clean `d/Doc.md`, which the remote has since
    /// renamed to `d/doc.md` and edited.
    fn renamed_in_case(diverged: bool) -> Synced {
        let synced = Synced::new();
        synced.other_pushes(&[("d/Doc.md", Some("old\n"))]);
        assert_pulled(synced.store("a").pull("origin").unwrap(), 1);
        let other = synced.other();
        git(&other, &["mv", "d/Doc.md", "d/doc.md"]);
        std::fs::write(other.join("d/doc.md"), "new\n").unwrap();
        git(&other, &["commit", "-q", "-a", "-m", "rename"]);
        git(&other, &["push", "-q", "origin", "HEAD:main"]);
        if diverged {
            synced.plan_commits(&[("ours.md", Some("ours\n"))]);
        }
        synced
    }

    /// The names in the directory of the document of [`renamed_in_case`], as
    /// the disk has them.
    fn names(synced: &Synced) -> Vec<String> {
        let entries = std::fs::read_dir(synced.plan().join("d")).unwrap();
        let names = entries.map(|entry| entry.unwrap().file_name().into_string().unwrap());
        let mut names: Vec<String> = names.collect();
        names.sort();
        names
    }

    /// Both names are one file on a disk that ignores case, whose content is
    /// then the old one's.
    #[test]
    fn a_file_renamed_only_in_case_and_edited_is_pulled() {
        for diverged in [false, true] {
            let synced = renamed_in_case(diverged);
            let before = synced.everything();
            let installed = before_head_runs(|| Err(Error::Git("no HEAD today".to_string())));
            synced.store("puller").pull("origin").unwrap_err();
            drop(installed);
            assert_eq!(names(&synced), ["Doc.md"]);
            assert_eq!(synced.everything(), before);

            assert_pulled(synced.store("puller").pull("origin").unwrap(), 1);
            assert_eq!(names(&synced), ["doc.md"]);
            assert_eq!(synced.text("d/doc.md").as_deref(), Some("new\n"));
            assert_eq!(synced.git(&["status", "--porcelain"]), "");
        }
    }

    /// The state a pull leaves that died between its files and HEAD.
    #[test]
    fn a_file_already_renamed_in_case_and_edited_is_not_in_the_way() {
        let synced = renamed_in_case(false);
        std::fs::remove_file(synced.plan().join("d/Doc.md")).unwrap();
        std::fs::write(synced.plan().join("d/doc.md"), "new\n").unwrap();
        assert_pulled(synced.store("puller").pull("origin").unwrap(), 1);
        assert_eq!(names(&synced), ["doc.md"]);
        assert_eq!(synced.text("d/doc.md").as_deref(), Some("new\n"));
        assert_eq!(synced.git(&["status", "--porcelain"]), "");
    }

    #[test]
    fn an_edited_file_that_the_pull_renames_in_case_is_in_the_way() {
        type Obstruct = fn(&Synced);
        let edited: Obstruct = |synced| write(&mut synced.store("other"), "d/Doc.md", "mine");
        let mut cases = vec![(edited, "d/Doc.md")];
        let probe = tempfile::NamedTempFile::with_prefix("PROBE").unwrap();
        let lower = path(probe.path()).replace("PROBE", "probe");
        if !std::path::Path::new(&lower).exists() {
            // Here it is a file of its own, and nobody else's even with the
            // old text of the other.
            cases.push((
                |synced| std::fs::write(synced.plan().join("d/doc.md"), "mine").unwrap(),
                "d/doc.md",
            ));
            cases.push((
                |synced| std::fs::write(synced.plan().join("d/doc.md"), "old\n").unwrap(),
                "d/doc.md",
            ));
        }
        for (at, (obstruct, named)) in cases.into_iter().enumerate() {
            let synced = renamed_in_case(false);
            obstruct(&synced);
            let before = synced.everything();
            let refused = sync_error(synced.store("puller").pull("origin"));
            let documents = vec![named.to_string()];
            assert_eq!(refused, SyncError::InTheWay { documents }, "{at}");
            assert_eq!(synced.everything(), before, "{at}");
        }
    }

    /// A record of a file that is as in HEAD again would keep its session
    /// from committing a later edit of the pulled text.
    #[test]
    fn a_stale_record_of_a_pulled_file_is_retired() {
        let synced = behind(false);
        let mut other = synced.store("other");
        write(&mut other, SEED, "edited");
        write(&mut other, SEED, "seed\n");
        assert_eq!(journal_of(&synced, "other"), [SEED]);
        assert_pulled(synced.store("puller").pull("origin").unwrap(), 1);
        assert_eq!(journal_of(&synced, "other"), [""; 0]);
        let mut other = synced.store("other");
        write(&mut other, SEED, "on top\n");
        assert_eq!(
            other.commit_changeset(Some("edit"), &[]).unwrap().committed,
            [SEED]
        );
    }

    #[test]
    fn a_document_read_before_a_pull_cannot_be_written_over_it() {
        let synced = behind(false);
        let mut editor = synced.store("editor");
        let seed = RelPath::new(SEED).unwrap();
        let text = editor.read(&seed).unwrap();
        assert_pulled(synced.store("puller").pull("origin").unwrap(), 1);
        editor.write(&seed, format!("{text}more")).unwrap();
        assert!(matches!(
            Store::commit(&mut editor),
            Err(Error::StaleWrite { .. })
        ));
        assert_eq!(synced.text(SEED).as_deref(), Some("theirs\n"));
    }

    #[test]
    fn a_head_that_cannot_be_moved_puts_every_file_back() {
        for diverged in [false, true] {
            let synced = behind(diverged);
            write(&mut synced.store("other"), "staged.md", "staged");
            let before = synced.everything();
            let plan = synced.plan();
            let installed = before_head_runs(move || {
                let seed = std::fs::read_to_string(plan.join(SEED)).unwrap();
                assert_eq!(seed, "theirs\n", "the files come first");
                Err(Error::Git("no HEAD today".to_string()))
            });
            let failed = synced.store("puller").pull("origin").unwrap_err();
            drop(installed);
            assert!(failed.to_string().contains("no HEAD today"), "{failed}");
            assert_eq!(synced.everything(), before);
            assert_pulled(synced.store("puller").pull("origin").unwrap(), 1);
        }
    }

    /// By a program that takes none of rdm's locks.
    #[test]
    fn a_branch_that_moved_meanwhile_keeps_its_commit() {
        let synced = behind(true);
        let plan = synced.plan();
        let installed = before_head_runs(move || {
            let args = ["commit", "-q", "--allow-empty", "-m", "from the shell"];
            git(&plan, &args);
            Ok(())
        });
        let refused = sync_error(synced.store("puller").pull("origin"));
        drop(installed);
        assert!(
            matches!(refused, SyncError::CannotMerge { .. }),
            "{refused}"
        );
        assert_eq!(synced.git(&["log", "-1", "--format=%s"]), "from the shell");
        assert_eq!(synced.git(&["status", "--porcelain"]), "");
        assert_eq!(synced.text(SEED).as_deref(), Some("seed\n"));
    }

    /// Both sides change a file with a name git would quote.
    fn conflicting() -> Synced {
        let synced = Synced::new();
        let name = "tâche \"1\".md";
        synced.other_pushes(&[
            (SEED, Some("theirs\n")),
            (name, Some("theirs\n")),
            ("fine.md", Some("fine\n")),
        ]);
        synced.plan_commits(&[(SEED, Some("ours\n")), (name, Some("ours\n"))]);
        synced
    }

    fn conflict(outcome: PullOutcome) -> (Vec<String>, bool) {
        match outcome {
            PullOutcome::Conflict(conflict) => (conflict.conflicted_files, conflict.merge_started),
            PullOutcome::Success(pulled) => panic!("{pulled:?}"),
        }
    }

    #[test]
    fn a_conflict_changes_nothing_when_nobody_is_there_to_resolve_it() {
        let named = [SEED.to_string(), "tâche \"1\".md".to_string()];
        let synced = conflicting();
        for id in ["a", "b"] {
            write(&mut synced.store(id), &format!("{id}.md"), "staged");
        }
        let before = synced.everything();
        let mut server = synced.store("server");
        unattended(&mut server);
        assert_eq!(
            conflict(server.pull("origin").unwrap()),
            (named.to_vec(), false)
        );
        assert_eq!(synced.everything(), before);
        assert!(!server.merge_in_progress().unwrap());
        // At a terminal, uncommitted changes keep the merge from starting.
        assert_eq!(
            conflict(synced.store("shell").pull("origin").unwrap()),
            (named.to_vec(), false)
        );
        assert_eq!(synced.everything(), before);
    }

    #[cfg(unix)]
    fn hook(synced: &Synced, name: &str, log: &std::path::Path) {
        use std::os::unix::fs::PermissionsExt;
        let hook = synced.plan().join(".git/hooks").join(name);
        std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
        let script = format!("#!/bin/sh\necho {name} >> '{}'\nexit 1\n", log.display());
        std::fs::write(&hook, script).unwrap();
        std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// The hooks a merge, a checkout or a commit would run, each of which
    /// writes to the answer and fails.
    #[cfg(unix)]
    fn hooks(synced: &Synced) -> std::path::PathBuf {
        let log = synced.dir().join("hooks.log");
        for name in [
            "post-merge",
            "pre-merge-commit",
            "prepare-commit-msg",
            "commit-msg",
            "pre-commit",
            "post-commit",
            "post-checkout",
        ] {
            hook(synced, name, &log);
        }
        log
    }

    #[cfg(unix)]
    #[test]
    fn at_a_terminal_a_conflict_is_left_to_be_resolved_and_no_hook_runs() {
        let synced = conflicting();
        let ran = hooks(&synced);
        let mut shell = synced.store("shell");
        let (files, started) = conflict(shell.pull("origin").unwrap());
        assert_eq!(files, [SEED, "tâche \"1\".md"]);
        assert!(started && shell.merge_in_progress().unwrap());
        assert_eq!(shell.unmerged().unwrap(), files);

        // Another pull does not disturb it.
        let refused = sync_error(synced.store("shell").pull("origin"));
        let what = "a merge".to_string();
        assert_eq!(refused, SyncError::InProgress { what });

        for (at, file) in files.iter().enumerate() {
            std::fs::write(synced.plan().join(file), "resolved\n").unwrap();
            let resolved = shell.resolve(file).unwrap();
            assert_eq!(resolved.remaining, files.len() - at - 1);
            assert_eq!(resolved.merge_completed, at + 1 == files.len());
        }
        assert_eq!(
            synced.git(&["log", "-1", "--format=%s"]),
            "Merge remote-tracking branch 'origin/main'"
        );
        assert_eq!(synced.git(&["status", "--porcelain"]), "");
        assert_eq!(synced.text("fine.md").as_deref(), Some("fine\n"));
        assert_pulled(shell.pull("origin").unwrap(), 0);
        assert!(!ran.exists(), "{:?}", std::fs::read_to_string(&ran));
    }

    #[cfg(unix)]
    #[test]
    fn an_applied_pull_runs_no_hook() {
        for diverged in [false, true] {
            let synced = behind(diverged);
            let ran = hooks(&synced);
            assert_pulled(synced.store("a").pull("origin").unwrap(), 1);
            assert!(!ran.exists(), "{:?}", std::fs::read_to_string(&ran));
        }
    }

    #[test]
    fn a_merge_that_is_aborted_leaves_what_was_there() {
        let synced = conflicting();
        let before = synced.everything();
        let mut shell = synced.store("shell");
        assert!(conflict(shell.pull("origin").unwrap()).1);
        shell.abort_merge().unwrap();
        assert_eq!(synced.everything(), before);
    }

    /// The lock file is held here as another process would hold it.
    #[test]
    fn applying_resolving_and_aborting_wait_for_the_tree_lock() {
        type Waits = fn(&mut GitStore) -> Result<()>;
        let waits: [(fn() -> Synced, Waits); 3] = [
            (|| behind(false), |store| store.pull("origin").map(drop)),
            (merging, |store| store.resolve(SEED).map(drop)),
            (merging, |store| store.abort_merge()),
        ];
        for (at, (synced, waits)) in waits.into_iter().enumerate() {
            let synced = synced();
            let lock = synced.store("holder").inner.lock_tree().unwrap();
            let before = synced.everything();
            let mut store = synced.store("waiter");
            std::thread::scope(|scope| {
                let waiting = scope.spawn(move || waits(&mut store));
                std::thread::sleep(Duration::from_millis(500));
                assert!(!waiting.is_finished(), "{at} did not wait");
                assert_eq!(synced.everything(), before, "{at}");
                drop(lock);
                waiting.join().unwrap().unwrap();
            });
            assert_ne!(synced.everything(), before, "{at}");
        }
    }

    /// A plan repo with a conflicting merge in its working tree.
    fn merging() -> Synced {
        let synced = conflicting();
        assert!(conflict(synced.store("shell").pull("origin").unwrap()).1);
        synced
    }

    #[test]
    fn a_pull_into_no_branch_is_refused() {
        let synced = behind(false);
        synced.git(&["checkout", "-q", "--detach"]);
        assert_eq!(
            sync_error(synced.store("a").pull("origin")),
            SyncError::NoBranch
        );
        synced.git(&["checkout", "-q", "--orphan", "fresh"]);
        assert_eq!(
            sync_error(synced.store("a").pull("origin")),
            SyncError::NoBranch
        );
    }

    #[test]
    fn a_pull_of_a_branch_the_remote_does_not_have_is_refused() {
        let synced = Synced::new();
        synced.git(&["checkout", "-q", "-b", "topic"]);
        assert_eq!(
            sync_error(synced.store("a").pull("origin")),
            SyncError::NoRemoteBranch {
                remote: "origin".to_string(),
                branch: "topic".to_string()
            }
        );
    }

    #[test]
    fn histories_with_nothing_in_common_are_not_merged() {
        let synced = Synced::new();
        git(&synced.other(), &["checkout", "-q", "--orphan", "fresh"]);
        git(&synced.other(), &["commit", "-q", "-m", "another start"]);
        git(
            &synced.other(),
            &["push", "-q", "--force", "origin", "HEAD:main"],
        );
        let before = synced.everything();
        let refused = sync_error(synced.store("a").pull("origin"));
        assert!(
            matches!(&refused, SyncError::CannotMerge { reason } if reason.contains("in common")),
            "{refused}"
        );
        assert_eq!(synced.everything(), before);

        // The same, because the clone was cut off after the commit that both
        // start from.
        let synced = Synced::new();
        synced.other_pushes(&[("old.md", Some("old"))]);
        let url = format!("file://{}", path(&synced.bare()));
        git(synced.dir(), &["clone", "-q", "--depth=1", &url, "shallow"]);
        let shallow = synced.dir().join("shallow");
        git(&synced.other(), &["reset", "-q", "--hard", "HEAD~1"]);
        git(
            &synced.other(),
            &["push", "-q", "--force", "origin", "HEAD:main"],
        );
        synced.other_pushes(&[("new.md", Some("new"))]);
        let refused = sync_error(GitStore::new(&shallow).unwrap().pull("origin"));
        assert!(
            matches!(&refused, SyncError::CannotMerge { reason } if reason.contains("--unshallow")),
            "{refused}"
        );
    }

    /// Makes `entries`, each `<mode> <type> <id>\t<name>`, a tree of the
    /// other clone, whatever git thinks of their names.
    fn tree(synced: &Synced, entries: &[(&str, &str, &str, &str)]) -> String {
        let mut raw = Vec::new();
        for (mode, _, id, name) in entries {
            raw.extend_from_slice(format!("{} {name}\0", mode.trim_start_matches('0')).as_bytes());
            raw.extend_from_slice(gix::ObjectId::from_hex(id.as_bytes()).unwrap().as_bytes());
        }
        let file = synced.dir().join("tree");
        std::fs::write(&file, raw).unwrap();
        printed(
            &synced.other(),
            &[
                "hash-object",
                "-t",
                "tree",
                "-w",
                "--literally",
                &path(&file),
            ],
        )
    }

    /// Pushes a commit whose tree is `tree` on top of the remote's branch.
    fn push_tree(synced: &Synced, tree: &str) {
        let other = synced.other();
        let head = printed(&other, &["rev-parse", "HEAD"]);
        let commit = printed(&other, &["commit-tree", "-p", &head, "-m", "odd", tree]);
        git(
            &other,
            &["push", "-q", "origin", &format!("{commit}:refs/heads/main")],
        );
    }

    #[test]
    fn a_tree_that_would_write_outside_its_place_is_refused() {
        // Without a check, a file would land in the first case's `.git`.
        let cases: &[(&[&str], &str)] = &[
            (&[".git", "x"], "not safe"),
            (&[".GIT", "x"], "not safe"),
            (&["git~1", "x"], "not safe"),
            (&["dir", ".g\u{200c}it", "x"], "not safe"),
            (&["dir", "..", "x"], "not safe"),
            (&["..", "x"], "not safe"),
            (&["."], "not safe"),
            (&["dir", "a\\b"], "not safe"),
        ];
        for (names, reason) in cases {
            let synced = Synced::new();
            let blob = printed(&synced.other(), &["rev-parse", &format!("HEAD:{SEED}")]);
            let (leaf, above) = names.split_last().unwrap();
            let mut id = tree(&synced, &[("100644", "blob", &blob, leaf)]);
            for (at, name) in above.iter().enumerate().rev() {
                // The seed stays where it is, so that only the odd path
                // differs.
                let mut entries = vec![("40000", "tree", &*id, *name)];
                if at == 0 {
                    entries.push(("100644", "blob", &blob, SEED));
                }
                entries.sort_by_key(|entry| entry.3);
                id = tree(&synced, &entries);
            }
            push_tree(&synced, &id);
            let before = synced.everything();
            let git_dir = std::fs::read_dir(synced.plan().join(".git"))
                .unwrap()
                .count();
            let refused = sync_error(synced.store("a").pull("origin"));
            assert!(
                matches!(&refused, SyncError::Unwritable { reason: why, .. } if why.contains(reason)),
                "{names:?}: {refused}"
            );
            assert_eq!(synced.everything(), before, "{names:?}");
            assert!(!synced.dir().join("x").exists(), "{names:?}");
            assert!(!synced.plan().join(".git/x").exists(), "{names:?}");
            // The state directory and what a fetch leaves may be new.
            let after = std::fs::read_dir(synced.plan().join(".git"))
                .unwrap()
                .count();
            assert!(after <= git_dir + 2, "{names:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_pull_neither_makes_nor_follows_a_symbolic_link() {
        // One that the remote adds.
        let synced = Synced::new();
        std::os::unix::fs::symlink(synced.dir(), synced.other().join("link")).unwrap();
        git(&synced.other(), &["add", "link"]);
        git(&synced.other(), &["commit", "-q", "-m", "link"]);
        git(&synced.other(), &["push", "-q", "origin", "HEAD:main"]);
        let before = synced.everything();
        let refused = sync_error(synced.store("a").pull("origin"));
        assert!(
            matches!(&refused, SyncError::Unwritable { path, .. } if path == "link"),
            "{refused}"
        );
        assert_eq!(synced.everything(), before);

        // One above the path of a file, in the working tree: made by hand,
        // over a directory both sides have.
        for change in [Some("theirs"), None] {
            let synced = Synced::new();
            synced.other_pushes(&[("docs/a.md", Some("a"))]);
            assert_pulled(synced.store("a").pull("origin").unwrap(), 1);
            let elsewhere = synced.dir().join("elsewhere");
            std::fs::rename(synced.plan().join("docs"), &elsewhere).unwrap();
            std::os::unix::fs::symlink(&elsewhere, synced.plan().join("docs")).unwrap();
            synced.other_pushes(&[("docs/a.md", change)]);
            let refused = sync_error(synced.store("a").pull("origin"));
            assert!(
                matches!(&refused, SyncError::Unwritable { path, .. } if path == "docs/a.md"),
                "{refused}"
            );
            assert_eq!(
                std::fs::read_to_string(elsewhere.join("a.md")).unwrap(),
                "a"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_name_that_is_not_text_is_refused() {
        let synced = Synced::new();
        let blob = printed(&synced.other(), &["rev-parse", &format!("HEAD:{SEED}")]);
        let mut raw = b"100644 caf\xe9.md\0".to_vec();
        raw.extend_from_slice(gix::ObjectId::from_hex(blob.as_bytes()).unwrap().as_bytes());
        raw.extend_from_slice(format!("100644 {SEED}\0").as_bytes());
        raw.extend_from_slice(gix::ObjectId::from_hex(blob.as_bytes()).unwrap().as_bytes());
        let file = synced.dir().join("tree");
        std::fs::write(&file, raw).unwrap();
        let id = printed(
            &synced.other(),
            &[
                "hash-object",
                "-t",
                "tree",
                "-w",
                "--literally",
                &path(&file),
            ],
        );
        push_tree(&synced, &id);
        let before = synced.everything();
        let refused = sync_error(synced.store("a").pull("origin"));
        assert!(
            matches!(&refused, SyncError::Unwritable { reason, .. } if reason.contains("not text")),
            "{refused}"
        );
        assert_eq!(synced.everything(), before);
    }

    #[test]
    fn a_file_that_becomes_a_directory_or_the_reverse_is_refused() {
        for (first, then) in [("swap", "swap/a.md"), ("swap/a.md", "swap")] {
            let synced = Synced::new();
            synced.other_pushes(&[(first, Some("first"))]);
            assert_pulled(synced.store("a").pull("origin").unwrap(), 1);
            git(&synced.other(), &["rm", "-q", "-r", "swap"]);
            std::fs::create_dir_all(synced.other().join(then).parent().unwrap()).unwrap();
            std::fs::write(synced.other().join(then), "then").unwrap();
            git(&synced.other(), &["add", "."]);
            git(&synced.other(), &["commit", "-q", "-m", "swap"]);
            git(&synced.other(), &["push", "-q", "origin", "HEAD:main"]);
            let before = synced.everything();
            let refused = sync_error(synced.store("a").pull("origin"));
            assert!(
                matches!(&refused, SyncError::Unwritable { path, .. } if path == then),
                "{refused}"
            );
            assert_eq!(synced.everything(), before);
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_file_keeps_its_executable_bit_and_its_bytes() {
        use std::os::unix::fs::PermissionsExt;
        let synced = Synced::new();
        let script = synced.other().join("run.sh");
        let bytes = b"#!/bin/sh\r\n\0\xff";
        std::fs::write(&script, bytes).unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        git(&synced.other(), &["add", "run.sh"]);
        git(&synced.other(), &["commit", "-q", "-m", "script"]);
        git(&synced.other(), &["push", "-q", "origin", "HEAD:main"]);
        assert_pulled(synced.store("a").pull("origin").unwrap(), 1);
        let pulled = synced.plan().join("run.sh");
        assert_eq!(std::fs::read(&pulled).unwrap(), bytes);
        assert_eq!(synced.git(&["status", "--porcelain"]), "");

        // Only the bit changes.
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o644)).unwrap();
        git(&synced.other(), &["commit", "-q", "-a", "-m", "no script"]);
        git(&synced.other(), &["push", "-q", "origin", "HEAD:main"]);
        assert_pulled(synced.store("a").pull("origin").unwrap(), 1);
        let mode = std::fs::metadata(&pulled).unwrap().permissions().mode();
        assert_eq!(mode & 0o111, 0);
        assert_eq!(synced.git(&["status", "--porcelain"]), "");
    }

    /// A merge driver of the operator runs while the tree lock is held.
    #[cfg(unix)]
    #[test]
    fn a_merge_driver_that_hangs_ends_at_the_limit() {
        let synced = Synced::new();
        synced.plan_commits(&[(".gitattributes", Some("*.md merge=slow\n"))]);
        synced.git(&["push", "-q", "origin", "main"]);
        git(
            &synced.other(),
            &["pull", "-q", "--ff-only", "origin", "main"],
        );
        synced.other_pushes(&[(SEED, Some("theirs\n"))]);
        synced.plan_commits(&[(SEED, Some("ours\n"))]);
        synced.git(&["config", "merge.slow.driver", "sleep 60"]);
        let before = synced.everything();
        let mut server = synced.store("server");
        server.set_unattended(Unattended {
            limit: Duration::from_secs(3),
            stop: Arc::new(AtomicBool::new(false)),
        });
        assert_eq!(
            sync_error(server.pull("origin")),
            SyncError::TimedOut {
                step: SyncStep::Merge,
                remote: "origin".to_string(),
                limit_secs: 3
            }
        );
        assert_eq!(synced.everything(), before);
        write(&mut synced.store("other"), "after.md", "the lock is free");
    }
}
