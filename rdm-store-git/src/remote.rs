//! [`GitRepo`] remote porcelain: listing/adding/removing remotes, fetch,
//! push, pull, and ahead/behind sync status.
//!
//! Remotes are read as git reads them, from every configuration file that
//! applies, and their URLs leave this module without credentials
//! ([`rdm_git::redact`]). One fetch, pull or push of a repository runs at a
//! time ([`GitRepo::sync_lock`]); commits, writes and discards do not wait
//! for it.

use std::path::{Path, PathBuf};
use std::time::Duration;

use rdm_git::network::{Printed, Runner};
use rdm_git::redact::{Redactor, redact_url};
use rdm_kernel::error::{Error, Result, SyncError, SyncStep};
use rdm_kernel::lock::FileLock;

use crate::error::{self, GitError};
use crate::repo::GitRepo;
use crate::{MergeConflictResult, PullOutcome, PullResult, PushResult, RemoteInfo, SyncStatus};

/// How long a fetch, a pull or a push at a terminal waits for another one.
/// Its holder may be talking to a slow remote, but whoever waits can press
/// Ctrl-C.
#[cfg(not(test))]
const SYNC_LOCK_WAIT: Duration = Duration::from_secs(30);
#[cfg(test)]
const SYNC_LOCK_WAIT: Duration = Duration::from_secs(5);

/// The right to synchronise one repository with its remotes, held until this
/// is dropped. See [`GitRepo::sync_lock`].
#[derive(Debug)]
#[must_use = "the lock is released when this is dropped"]
pub(crate) struct SyncLock {
    /// `None` where there is nothing to lock.
    _file: Option<FileLock>,
}

/// The branch HEAD is on, and its commit.
#[derive(Debug, Clone)]
pub(crate) struct CurrentBranch {
    /// Its short name.
    pub(crate) name: String,
    pub(crate) head: gix::ObjectId,
}

impl CurrentBranch {
    /// Its full reference name.
    pub(crate) fn reference(&self) -> String {
        format!("refs/heads/{}", self.name)
    }

    /// The reference that says where this branch was on `remote` at the last
    /// fetch.
    pub(crate) fn tracking(&self, remote: &str) -> String {
        format!("refs/remotes/{remote}/{}", self.name)
    }
}

impl GitRepo {
    /// Returns the current branch name, or `None` if HEAD is detached or unborn.
    ///
    /// # Errors
    ///
    /// Returns `Error::Git` if `git` is not installed or the command fails.
    pub fn current_branch_name(&self) -> Result<Option<String>> {
        rdm_git::current_branch_at(&self.root)
    }

    /// Takes the sync lock, `<git-dir>/rdm/sync.lock`, which a fetch, a pull
    /// and a push hold from beginning to end.
    ///
    /// It comes before the tree lock and every other lock of the store.
    /// Nothing else takes it, so a slow remote holds up no write, commit or
    /// discard.
    ///
    /// Where the lock file cannot be created, nothing is locked, as for the
    /// tree lock.
    ///
    /// # Errors
    ///
    /// [`SyncError::Busy`] when another one runs: at once in an
    /// [unattended](rdm_kernel::store::repo::Unattended) store, otherwise
    /// when it still runs after the wait.
    pub(crate) fn sync_lock(&self) -> Result<SyncLock> {
        let wait = if self.unattended.is_some() {
            Duration::ZERO
        } else {
            SYNC_LOCK_WAIT
        };
        match FileLock::acquire(&self.git_dir().join("rdm").join("sync.lock"), wait) {
            Ok(Some(file)) => Ok(SyncLock { _file: Some(file) }),
            Ok(None) => Err(SyncError::Busy.into()),
            Err(_) => Ok(SyncLock { _file: None }),
        }
    }

    /// Lists every configured git remote that has a URL, by name, with its
    /// fetch URL as [`redact_url`] leaves it.
    ///
    /// They come from every configuration file git reads for this
    /// repository: its own, that of the repository a linked worktree belongs
    /// to, included files, and the user's.
    ///
    /// # Errors
    ///
    /// None today; the configuration was read when the repository was opened.
    pub fn git_remote_list(&self) -> Result<Vec<RemoteInfo>> {
        let repo = self.repo.to_thread_local();
        let config = repo.config_snapshot();
        Ok(repo
            .remote_names()
            .iter()
            .filter_map(|name| {
                let name = name.to_string();
                let of = |key: &str| {
                    let mut urls: Vec<String> = Vec::new();
                    for (section, _) in sections_of(config.plumbing(), &name) {
                        for url in section.values(key) {
                            // An empty one undoes those before it.
                            if url.is_empty() {
                                urls.clear();
                            } else {
                                urls.push(url.to_string());
                            }
                        }
                    }
                    urls.into_iter().next()
                };
                let url = of("url").or_else(|| of("pushurl"))?;
                Some(RemoteInfo {
                    name,
                    url: redact_url(&url),
                })
            })
            .collect())
    }

    /// Refuses a name that is no configured remote's. A name that looks like
    /// a URL, a path or an option can then only be one the operator gave a
    /// remote.
    pub(crate) fn require_remote(&self, name: &str) -> Result<()> {
        if self.git_remote_list()?.iter().any(|r| r.name == name) {
            return Ok(());
        }
        Err(SyncError::UnknownRemote {
            remote: name.to_string(),
        }
        .into())
    }

    /// The configuration file rdm edits: the repository's own, which a
    /// linked worktree shares with the repository it belongs to.
    fn local_config(&self) -> PathBuf {
        self.repo.to_thread_local().common_dir().join("config")
    }

    /// Adds a new git remote with the given name and URL, and returns it
    /// with its URL as [`redact_url`] leaves it.
    ///
    /// Configures the standard fetch refspec
    /// `+refs/heads/*:refs/remotes/<name>/*`.
    ///
    /// # Errors
    ///
    /// Returns [`GitError::DuplicateRemote`] if a remote with the given name
    /// already exists. Returns [`GitError::Git`] if git does not take the
    /// name or the configuration cannot be written.
    pub fn git_remote_add(&mut self, name: &str, url: &str) -> error::Result<RemoteInfo> {
        if self.git_remote_list()?.iter().any(|r| r.name == name) {
            return Err(GitError::DuplicateRemote(name.to_string()));
        }
        let output = self.run_git(&["remote", "add", "--", name, url])?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(GitError::Git(format!(
                "could not add the remote: {}",
                Redactor::new([url]).clean(stderr.trim())
            )));
        }
        // Reopen to refresh cached config
        self.reopen()?;
        Ok(RemoteInfo {
            name: name.to_string(),
            url: redact_url(url),
        })
    }

    /// Removes a git remote by name.
    ///
    /// # Errors
    ///
    /// Returns [`GitError::RemoteNotFound`] if no remote with the given name
    /// exists. Returns [`GitError::RemoteElsewhere`], with nothing changed,
    /// if a file other than the repository's own configuration gives it its
    /// URL: an included one, or the user's. Returns [`GitError::Git`] if the
    /// configuration cannot be written.
    pub fn git_remote_remove(&mut self, name: &str) -> error::Result<()> {
        if !self.git_remote_list()?.iter().any(|r| r.name == name) {
            return Err(GitError::RemoteNotFound(name.to_string()));
        }
        let local = self.local_config();
        let elsewhere = {
            let repo = self.repo.to_thread_local();
            let config = repo.config_snapshot();
            sections_of(config.plumbing(), name)
                .filter(|(section, _)| {
                    ["url", "pushurl"]
                        .iter()
                        .any(|key| !section.values(key).is_empty())
                })
                .map(|(_, path)| path)
                .find(|path| path.as_deref().is_none_or(|path| !same_file(path, &local)))
        };
        if let Some(file) = elsewhere {
            return Err(GitError::RemoteElsewhere {
                name: name.to_string(),
                file: file.map_or_else(
                    || "the environment".to_string(),
                    |path| path.display().to_string(),
                ),
            });
        }
        let section = format!("remote.{name}");
        let file = local.display().to_string();
        let output = self.run_git(&["config", "--file", &file, "--remove-section", &section])?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(GitError::Git(format!(
                "could not remove the remote: {}",
                stderr.trim()
            )));
        }

        // Reopen to refresh cached config
        self.reopen()?;

        Ok(())
    }

    /// Runs `git` with `args` for `step` of a synchronisation with
    /// `remote`; see [`Runner::run`]. The answer is `Ok` only when git
    /// succeeded or `expected` says that the failure means something.
    fn run_sync(
        &self,
        step: SyncStep,
        remote: &str,
        args: &[&str],
        expected: impl FnOnce(&Printed) -> bool,
    ) -> Result<Printed> {
        let redactor = Redactor::for_repo(&self.repo.to_thread_local());
        let runner = Runner {
            cwd: Some(&self.root),
            unattended: self.unattended.as_ref(),
            redactor: &redactor,
            step,
            remote,
        };
        let printed = runner.run(args)?;
        if printed.status.success() || expected(&printed) {
            Ok(printed)
        } else {
            Err(runner.failed(&printed).into())
        }
    }

    /// Fetches from a named git remote using the `git` CLI.
    ///
    /// Verifies the remote exists first, then shells out to `git fetch`.
    /// After a successful fetch, the repository is reopened to refresh refs.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Sync`]: [`SyncError::UnknownRemote`] if no remote
    /// with the given name exists, [`SyncError::Busy`] while another
    /// synchronisation runs, and [`SyncError::Failed`],
    /// [`SyncError::TimedOut`] or [`SyncError::Stopped`] if the fetch does
    /// not succeed. Returns [`Error::Git`] if `git` is not found.
    pub fn git_fetch(&mut self, remote_name: &str) -> Result<()> {
        self.require_remote(remote_name)?;
        let lock = self.sync_lock()?;
        self.fetch_locked(&lock, remote_name)
    }

    /// [`GitRepo::git_fetch`], for a caller that holds the sync lock and has
    /// looked the remote up.
    pub(crate) fn fetch_locked(&mut self, _lock: &SyncLock, remote: &str) -> Result<()> {
        let args = ["fetch", "--no-recurse-submodules", "--", remote];
        self.run_sync(SyncStep::Fetch, remote, &args, |_| false)?;
        // Reopen repo to refresh refs
        self.reopen()
    }

    /// Pushes the current branch to a named git remote, to the branch of the
    /// same name there and to nothing else.
    ///
    /// If `force` is true, `--force` is added; nothing else forces, whatever
    /// the remote's configured refspecs say. The operator's `pre-push` hook
    /// runs.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Sync`]: [`SyncError::NoBranch`] if HEAD is detached
    /// or unborn, [`SyncError::Rejected`] if the remote does not take the
    /// push, and otherwise as [`GitRepo::git_fetch`]. Returns [`Error::Git`]
    /// if `git` is not found or the repository cannot be read.
    pub fn git_push(&mut self, remote_name: &str, force: bool) -> Result<PushResult> {
        self.require_remote(remote_name)?;
        let _lock = self.sync_lock()?;
        let branch = self.current_branch()?.ok_or(SyncError::NoBranch)?;
        // What the remote gets, as far as is known before it is asked.
        let new_commits = self.commits_to_push(remote_name, &branch)?;

        let reference = branch.reference();
        // Written out, it replaces the refspecs configured for the remote,
        // one of which might force.
        let refspec = format!("{reference}:{reference}");
        let mut args = vec![
            "push",
            "--porcelain",
            "--no-follow-tags",
            "--recurse-submodules=no",
        ];
        if force {
            args.push("--force");
        }
        args.extend(["--", remote_name, &refspec]);
        let refusal = |printed: &Printed| pushed_refs(printed).any(|r| r.flag == '!');
        let printed = self.run_sync(SyncStep::Push, remote_name, &args, refusal)?;
        if let Some(refused) = pushed_refs(&printed).find(|r| r.flag == '!') {
            return Err(SyncError::Rejected {
                remote: remote_name.to_string(),
                branch: branch.name,
                reason: rejection(refused.outcome, &printed.stderr),
            }
            .into());
        }
        let changed = pushed_refs(&printed).any(|r| r.flag != '=');

        // Reopen repo to refresh refs
        self.reopen()?;

        Ok(PushResult {
            remote: remote_name.to_string(),
            branch: branch.name,
            commits_pushed: if changed { new_commits } else { 0 },
            changed,
        })
    }

    /// How many commits of `branch` `remote` did not have at the last fetch,
    /// on that branch or, if it had none, on any.
    fn commits_to_push(&self, remote: &str, branch: &CurrentBranch) -> Result<usize> {
        let head = branch.head.to_string();
        let known = match self.reference_id(&branch.tracking(remote))? {
            Some(id) => id.to_string(),
            None => format!("--remotes={remote}"),
        };
        let output = self.run_git(&["rev-list", "--count", &head, "--not", &known])?;
        count(&output).ok_or_else(|| {
            let stderr = String::from_utf8_lossy(&output.stderr);
            Error::Git(format!("failed to count the commits to push: {stderr}"))
        })
    }

    /// The branch HEAD is on, or `None` when HEAD is detached or the branch
    /// has no commit yet.
    pub(crate) fn current_branch(&self) -> Result<Option<CurrentBranch>> {
        let repo = self.repo.to_thread_local();
        let failed = |err: gix::Error| Error::Git(rdm_git::gix_error_text(&err));
        let Some(reference) = repo.head_ref().map_err(failed)? else {
            return Ok(None);
        };
        let name = reference.name().as_bstr().to_string();
        let Some(name) = name.strip_prefix("refs/heads/").map(str::to_string) else {
            return Ok(None);
        };
        let head = repo.head_id().map_err(failed)?.detach();
        Ok(Some(CurrentBranch { name, head }))
    }

    /// The commit `reference`, a full name, points at, or `None` when there
    /// is no such reference.
    pub(crate) fn reference_id(&self, reference: &str) -> Result<Option<gix::ObjectId>> {
        let repo = self.repo.to_thread_local();
        let failed = |err: gix::Error| Error::Git(rdm_git::gix_error_text(&err));
        match repo.try_find_reference(reference).map_err(failed)? {
            Some(mut found) => Ok(Some(found.peel_to_id().map_err(failed)?.detach())),
            None => Ok(None),
        }
    }

    /// Pulls from a named git remote (fetch + fast-forward merge).
    ///
    /// Fetches from the remote, checks sync status, and if behind,
    /// performs a `git merge --ff-only` to incorporate remote changes. If the
    /// local branch has also diverged (commits on both sides), attempts a
    /// real (non-fast-forward) `git merge --no-edit <tracking_ref>` instead —
    /// `--no-edit` is passed explicitly here as defense-in-depth, on top of
    /// the blanket `GIT_EDITOR=true`/`GIT_SEQUENCE_EDITOR=true` hardening
    /// every rdm-spawned git subprocess already gets (see
    /// `rdm_git::process::git_command`): a merge that needs a real merge
    /// commit would otherwise invoke an interactive editor and hang
    /// indefinitely waiting for input nobody will send.
    ///
    /// A diverged pull refuses on any uncommitted change, with no carve-out:
    /// rdm authors no file of its own into the worktree any more, so every
    /// dirty path is the user's. A fast-forward leaves that judgment to git,
    /// which is long-standing behavior.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Sync`] with [`SyncError::NoBranch`] if HEAD is
    /// detached or unborn, and otherwise as [`GitRepo::git_fetch`]. Returns
    /// [`Error::Git`] if `git` is not found, or the merge fails for a
    /// non-conflict reason.
    pub fn git_pull(&mut self, remote_name: &str) -> Result<PullOutcome> {
        self.require_remote(remote_name)?;
        let lock = self.sync_lock()?;
        let branch = self.current_branch()?.ok_or(SyncError::NoBranch)?.name;

        // Fetch first
        self.fetch_locked(&lock, remote_name)?;

        // Check sync status
        let status = self.git_sync_status(remote_name)?;
        let (ahead, behind) = match &status {
            Some(s) => (s.ahead, s.behind),
            None => {
                return Ok(PullOutcome::Success(PullResult {
                    remote: remote_name.to_string(),
                    branch,
                    commits_merged: 0,
                    changed: false,
                }));
            }
        };

        if behind == 0 {
            return Ok(PullOutcome::Success(PullResult {
                remote: remote_name.to_string(),
                branch,
                commits_merged: 0,
                changed: false,
            }));
        }

        let tracking_ref = format!("{remote_name}/{branch}");

        // Pre-merge working-tree guard for the diverged path.
        //
        // This used to carve out an uncommitted `.gitattributes` that was
        // byte-for-byte rdm's own merge-mapping back-fill, restoring it to
        // HEAD for the duration of the merge: rdm wrote that file on every
        // open, so a repo predating the mapping was dirty through no act of
        // the user's, and refusing on it wedged the pull unrecoverably. With
        // the merge driver retired rdm writes nothing into the worktree, so
        // there is no rdm-authored dirt left to carve out — and the carve-out
        // had to go with the writer, or a genuine user edit to
        // `.gitattributes` would stay silently discardable.
        //
        // Genuine user dirt is handled differently per path, deliberately: a
        // diverged pull needs a real merge commit and refuses outright, while a
        // fast-forward is left to git, which succeeds when the local edits do
        // not collide with the incoming ones. That is long-standing behavior
        // this guard must not tighten.
        let statuses = self.git_status_all()?;
        if ahead > 0 && !statuses.is_empty() {
            return Err(Error::Git(
                "cannot pull with uncommitted changes — commit or discard first".to_string(),
            ));
        }

        // Sync the git index with HEAD (GitStore commits bypass the index)
        self.sync_index_to_head()?;

        if ahead > 0 {
            // Diverged — attempt a real merge
            let output = self.run_git(&["merge", "--no-edit", &tracking_ref])?;

            if !output.status.success() {
                // Check if this is a merge conflict
                let unmerged = self.git_list_unmerged()?;
                if !unmerged.is_empty() {
                    return Ok(PullOutcome::Conflict(MergeConflictResult {
                        remote: remote_name.to_string(),
                        branch,
                        conflicted_files: unmerged,
                    }));
                }
                // Not a conflict — some other merge failure
                let stderr = String::from_utf8_lossy(&output.stderr);
                return Err(Error::Git(format!("git merge failed: {stderr}")));
            }

            // Clean merge succeeded
            self.reopen()?;
            return Ok(PullOutcome::Success(PullResult {
                remote: remote_name.to_string(),
                branch,
                commits_merged: behind,
                changed: true,
            }));
        }

        // Fast-forward merge (behind only). The index is already synced above.
        let output = self.run_git(&["merge", "--ff-only", &tracking_ref])?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(Error::Git(format!("git merge --ff-only failed: {stderr}")));
        }

        // Reopen repo to refresh state
        self.reopen()?;

        Ok(PullOutcome::Success(PullResult {
            remote: remote_name.to_string(),
            branch,
            commits_merged: behind,
            changed: true,
        }))
    }

    /// Computes the ahead/behind status between the local branch and a remote
    /// tracking branch, as of the last fetch.
    ///
    /// Returns `Ok(None)` if HEAD is detached, unborn, or no tracking ref
    /// exists for the remote (e.g., before the first fetch).
    ///
    /// Reads two references; only when they differ does it run a `git`.
    ///
    /// # Errors
    ///
    /// Returns [`SyncError::UnknownRemote`] if no remote with the given name
    /// exists. Returns [`Error::Git`] if the repository state cannot be read.
    pub fn git_sync_status(&self, remote_name: &str) -> Result<Option<SyncStatus>> {
        self.require_remote(remote_name)?;
        let Some(branch) = self.current_branch()? else {
            return Ok(None);
        };
        let Some(theirs) = self.reference_id(&branch.tracking(remote_name))? else {
            return Ok(None);
        };
        let (ahead, behind) = self.ahead_behind(branch.head, theirs)?;
        Ok(Some(SyncStatus {
            remote: remote_name.to_string(),
            branch: branch.name,
            ahead,
            behind,
        }))
    }

    /// How many commits `ours` has that `theirs` does not, and the reverse.
    pub(crate) fn ahead_behind(
        &self,
        ours: gix::ObjectId,
        theirs: gix::ObjectId,
    ) -> Result<(usize, usize)> {
        if ours == theirs {
            return Ok((0, 0));
        }
        let range = format!("{ours}...{theirs}");
        let output = self.run_git(&["rev-list", "--left-right", "--count", &range])?;
        let counts = String::from_utf8_lossy(&output.stdout);
        counts
            .trim()
            .split_once('\t')
            .filter(|_| output.status.success())
            .and_then(|(ahead, behind)| Some((ahead.parse().ok()?, behind.parse().ok()?)))
            .ok_or_else(|| {
                let stderr = String::from_utf8_lossy(&output.stderr);
                Error::Git(format!("failed to compute ahead/behind: {stderr}"))
            })
    }
}

/// The configuration sections of remote `name`, each with the file it is in,
/// which one from the environment has not.
fn sections_of<'a>(
    config: &'a gix::config::File,
    name: &str,
) -> impl Iterator<Item = (gix::config::file::SectionRef<'a>, Option<PathBuf>)> {
    config
        .sections_by_name("remote")
        .into_iter()
        .flatten()
        .filter(move |section| {
            section
                .header()
                .subsection_name()
                .is_some_and(|found| found == name)
        })
        .map(|section| {
            let path = section.meta().path.clone();
            (section, path)
        })
}

/// Whether both paths lead to one file, however they are spelled.
fn same_file(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

/// The number a `rev-list --count` printed.
fn count(output: &std::process::Output) -> Option<usize> {
    if !output.status.success() {
        return None;
    }
    String::from_utf8_lossy(&output.stdout).trim().parse().ok()
}

/// What became of one reference of a push.
struct PushedRef<'a> {
    /// `!` when it was refused, `=` when the remote had it already, and
    /// another character when it was updated.
    flag: char,
    /// What git says of it: `[rejected] (fetch first)`.
    outcome: &'a str,
}

/// The lines `git push --porcelain` prints, one for each reference:
/// `<flag>\t<from>:<to>\t<outcome>`.
fn pushed_refs(printed: &Printed) -> impl Iterator<Item = PushedRef<'_>> {
    printed.stdout.lines().filter_map(|line| {
        let mut fields = line.splitn(3, '\t');
        let flag = fields.next()?;
        let (_, outcome) = (fields.next()?, fields.next()?);
        let mut flag = flag.chars();
        Some(PushedRef {
            flag: flag.next().filter(|_| flag.next().is_none())?,
            outcome,
        })
    })
}

/// Why a push was refused, from git's `outcome` for the reference and its
/// error output, which holds what the remote said itself.
fn rejection(outcome: &str, stderr: &str) -> String {
    let (what, why) = outcome.split_once(" (").unwrap_or((outcome, ""));
    if what == "[rejected]" {
        return "the remote has commits this plan repo does not — pull first with `rdm remote \
                pull`, then push again"
            .to_string();
    }
    let why = why.strip_suffix(')').unwrap_or(why);
    let why = if why.is_empty() { what } else { why };
    let said: Vec<&str> = stderr
        .lines()
        .filter_map(|line| line.strip_prefix("remote:"))
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    if said.is_empty() {
        format!("the remote refused it ({why})")
    } else {
        format!("the remote refused it ({why}): {}", said.join("\n"))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;

    use rdm_kernel::store::repo::Unattended;

    use super::*;
    use crate::GitStore;
    use crate::sync_fixture::{Synced, path, printed};

    fn names(store: &GitStore) -> Vec<String> {
        let remotes = store.git().git_remote_list().unwrap();
        remotes.into_iter().map(|remote| remote.name).collect()
    }

    fn sync_error<T: std::fmt::Debug>(result: Result<T>) -> SyncError {
        match result {
            Err(Error::Sync(err)) => err,
            other => panic!("expected a sync error: {other:?}"),
        }
    }

    fn unattended() -> Unattended {
        Unattended {
            limit: Duration::from_secs(60),
            stop: Arc::new(AtomicBool::new(false)),
        }
    }

    #[test]
    fn a_remote_is_listed_and_added_without_its_credentials() {
        let synced = Synced::new();
        let mut store = synced.store("a");
        let url = "https://user:T0K3N@host.invalid/x.git?key=S3CR3T";
        let shown = "https://host.invalid/x.git";
        let added = store.git_mut().git_remote_add("web", url).unwrap();
        assert_eq!((&*added.name, &*added.url), ("web", shown));
        let listed = store.git().git_remote_list().unwrap();
        assert_eq!(listed.last(), Some(&added));
        assert_eq!(synced.git(&["config", "remote.web.url"]), url);

        let refused = store.git_mut().git_remote_add("bad name", url).unwrap_err();
        assert!(!refused.to_string().contains("T0K3N"), "{refused}");
    }

    /// The `#` starts a comment in a configuration file unless it is quoted.
    #[test]
    fn a_url_is_stored_as_it_was_given() {
        let synced = Synced::new();
        let mut store = synced.store("a");
        for (name, url) in [
            ("a", "https://host/x.git#part;more"),
            ("b", "/a \"b\" \\ c"),
        ] {
            store.git_mut().git_remote_add(name, url).unwrap();
            assert_eq!(synced.git(&["config", &format!("remote.{name}.url")]), url);
        }
        store.git_mut().git_remote_remove("a").unwrap();
        assert_eq!(names(&store), ["b", "origin"]);
    }

    #[test]
    fn a_remote_of_an_included_file_is_used_but_not_removed() {
        let synced = Synced::new();
        let included = synced.dir().join("shared.gitconfig");
        let text = format!(
            "[remote \"shared\"]\n\turl = {}\n\tfetch = +refs/heads/*:refs/remotes/shared/*\n",
            path(&synced.bare())
        );
        std::fs::write(&included, &text).unwrap();
        synced.git(&["config", "include.path", &path(&included)]);
        let mut store = synced.store("a");
        assert_eq!(names(&store), ["origin", "shared"]);
        store.git_mut().git_fetch("shared").unwrap();
        assert!(store.git().git_sync_status("shared").unwrap().is_some());

        let refused = store.git_mut().git_remote_remove("shared").unwrap_err();
        assert!(
            refused.to_string().contains("shared.gitconfig"),
            "it names the file: {refused}"
        );
        assert_eq!(std::fs::read_to_string(&included).unwrap(), text);
        assert_eq!(names(&store), ["origin", "shared"]);

        // One that the repository also gives a setting is no different.
        synced.git(&["config", "remote.shared.prune", "true"]);
        let mut store = synced.store("a");
        store.git_mut().git_remote_remove("shared").unwrap_err();
        assert_eq!(synced.git(&["config", "remote.shared.prune"]), "true");
    }

    #[test]
    fn a_linked_worktree_has_the_remotes_of_its_repository() {
        let synced = Synced::new();
        let linked = synced.dir().join("linked");
        synced.git(&["worktree", "add", "-q", "-b", "main2", &path(&linked)]);
        let mut store = GitStore::new(&linked).unwrap();
        assert_eq!(names(&store), ["origin"]);
        store.git_mut().git_fetch("origin").unwrap();
        store
            .git_mut()
            .git_remote_add("second", &path(&synced.bare()))
            .unwrap();
        assert_eq!(names(&synced.store("a")), ["origin", "second"]);
        store.git_mut().git_remote_remove("second").unwrap();
        assert_eq!(names(&store), ["origin"]);
        assert_eq!(names(&synced.store("a")), ["origin"]);
    }

    #[test]
    fn only_a_configured_name_is_a_remote() {
        let synced = Synced::new();
        synced.other_pushes(&[("new.md", Some("new"))]);
        let mut store = synced.store("a");
        let bare = path(&synced.bare());
        for name in [&*bare, "../bare", "--all", "--upload-pack=true", "", "."] {
            let unknown = SyncError::UnknownRemote {
                remote: name.to_string(),
            };
            let git = store.git_mut();
            assert_eq!(sync_error(git.git_fetch(name)), unknown);
            assert_eq!(sync_error(git.git_push(name, false)), unknown);
            assert_eq!(sync_error(git.git_sync_status(name)), unknown);
        }
        // Named by the operator, such a name is a name and nothing else.
        for name in ["--all", "../bare"] {
            for (key, value) in [("url", &*bare), ("fetch", "+refs/heads/*:refs/remotes/o/*")] {
                synced.git(&["config", &format!("remote.{name}.{key}"), value]);
            }
            let mut store = synced.store("a");
            store.git_mut().git_fetch(name).unwrap();
            assert_eq!(
                synced.git(&["log", "--format=%s", "-1", "o/main"]),
                "change"
            );
            synced.git(&["update-ref", "-d", "refs/remotes/o/main"]);
        }
    }

    #[test]
    fn a_push_sends_the_current_branch_and_says_how_much() {
        let synced = Synced::new();
        let mut store = synced.store("a");
        let push = |store: &mut GitStore| {
            let pushed = store.git_mut().git_push("origin", false).unwrap();
            (pushed.commits_pushed, pushed.changed)
        };
        assert_eq!(push(&mut store), (0, false), "nothing to push");
        synced.plan_commits(&[("a.md", Some("a"))]);
        synced.plan_commits(&[("b.md", Some("b"))]);
        assert_eq!(push(&mut store), (2, true));

        // A branch the remote does not have.
        synced.git(&["checkout", "-q", "-b", "topic"]);
        synced.plan_commits(&[("c.md", Some("c"))]);
        assert_eq!(push(&mut store), (1, true));
        assert_eq!(
            printed(&synced.bare(), &["rev-parse", "topic"]),
            synced.git(&["rev-parse", "HEAD"])
        );
    }

    /// Whatever the remote's own refspecs and settings say.
    #[test]
    fn only_the_flag_forces_a_push() {
        let synced = Synced::new();
        synced.plan_commits(&[("mine.md", Some("mine"))]);
        synced.git(&["tag", "-a", "-m", "tag", "v1"]);
        synced.other_pushes(&[("theirs.md", Some("theirs"))]);
        let theirs = printed(&synced.bare(), &["rev-parse", "main"]);
        for (key, value) in [
            ("remote.origin.push", "+refs/heads/*:refs/heads/*"),
            ("push.followTags", "true"),
        ] {
            synced.git(&["config", key, value]);
        }
        let refused = sync_error(synced.store("a").git_mut().git_push("origin", false));
        assert!(
            matches!(&refused, SyncError::Rejected { reason, .. } if reason.contains("pull first")),
            "{refused}"
        );
        assert_eq!(printed(&synced.bare(), &["rev-parse", "main"]), theirs);

        synced.git(&["config", "remote.origin.mirror", "true"]);
        sync_error(synced.store("a").git_mut().git_push("origin", false));
        assert_eq!(printed(&synced.bare(), &["rev-parse", "main"]), theirs);
        synced.git(&["config", "--unset", "remote.origin.mirror"]);

        let forced = synced.store("a").git_mut().git_push("origin", true);
        assert!(forced.unwrap().changed);
        assert_eq!(
            printed(&synced.bare(), &["rev-parse", "main"]),
            synced.git(&["rev-parse", "HEAD"])
        );
        assert_eq!(printed(&synced.bare(), &["tag"]), "", "no tag was pushed");
    }

    /// A forced push that only takes commits away has none to count.
    #[test]
    fn a_forced_push_of_an_older_commit_is_a_change() {
        let synced = Synced::new();
        synced.plan_commits(&[("a.md", Some("a"))]);
        let mut store = synced.store("a");
        store.git_mut().git_push("origin", false).unwrap();
        synced.git(&["reset", "-q", "--hard", "HEAD~1"]);
        let pushed = store.git_mut().git_push("origin", true).unwrap();
        assert_eq!((pushed.commits_pushed, pushed.changed), (0, true));
    }

    #[cfg(unix)]
    #[test]
    fn what_the_remote_says_of_a_push_is_passed_on() {
        use std::os::unix::fs::PermissionsExt;
        let synced = Synced::new();
        let hook = synced.bare().join("hooks/pre-receive");
        std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
        std::fs::write(&hook, "#!/bin/sh\necho main is frozen >&2\nexit 1\n").unwrap();
        std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
        synced.plan_commits(&[("a.md", Some("a"))]);
        let refused = sync_error(synced.store("a").git_mut().git_push("origin", false));
        assert!(
            matches!(&refused, SyncError::Rejected { reason, .. }
                if reason.contains("hook declined") && reason.contains("main is frozen")),
            "{refused}"
        );
    }

    #[test]
    fn without_a_branch_with_a_commit_only_a_fetch_works() {
        let synced = Synced::new();
        synced.git(&["checkout", "-q", "--detach"]);
        let mut store = synced.store("a");
        store.git_mut().git_fetch("origin").unwrap();
        assert_eq!(store.git().git_sync_status("origin").unwrap(), None);
        assert_eq!(
            sync_error(store.git_mut().git_push("origin", false)),
            SyncError::NoBranch
        );
        synced.git(&["checkout", "-q", "--orphan", "fresh"]);
        assert_eq!(store.git().git_sync_status("origin").unwrap(), None);
        assert_eq!(
            sync_error(store.git_mut().git_push("origin", false)),
            SyncError::NoBranch
        );
    }

    /// Held here as another process would hold it: the lock knows no
    /// difference.
    #[test]
    fn a_second_sync_waits_at_a_terminal_and_is_refused_without_one() {
        let synced = Synced::new();
        let holder = synced.store("holder");
        let lock = holder.git().sync_lock().unwrap();

        let mut server = synced.store("server");
        server.git_mut().unattended = Some(unattended());
        assert_eq!(
            sync_error(server.git_mut().git_fetch("origin")),
            SyncError::Busy
        );

        let mut shell = synced.store("shell");
        std::thread::scope(|scope| {
            let waiting = scope.spawn(move || shell.git_mut().git_fetch("origin"));
            std::thread::sleep(Duration::from_millis(100));
            assert!(!waiting.is_finished(), "it waits while the lock is held");
            drop(lock);
            waiting.join().unwrap().unwrap();
        });
        server.git_mut().git_fetch("origin").unwrap();
    }

    /// A write, a commit and a discard take no part in it.
    #[test]
    fn a_sync_in_progress_holds_up_nothing_else() {
        let synced = Synced::new();
        let _sync = synced.store("holder").git().sync_lock().unwrap();
        let mut store = synced.store("a");
        crate::sync_fixture::write(&mut store, "a.md", "a");
        store.commit_changeset(Some("a"), &[]).unwrap();
        crate::sync_fixture::write(&mut store, "b.md", "b");
        store.discard_changeset().unwrap();
        store.commit_whole_tree("all").unwrap();
    }

    #[test]
    fn a_failed_fetch_names_no_credential() {
        let synced = Synced::new();
        let mut store = synced.store("a");
        // Nothing listens on the port, and nothing is asked over a network.
        let url = "http://user:T0K3N@127.0.0.1:9/x.git?key=S3CR3T";
        store.git_mut().git_remote_add("web", url).unwrap();
        for attended in [true, false] {
            store.git_mut().unattended = (!attended).then(unattended);
            let failed = sync_error(store.git_mut().git_fetch("web"));
            let text = failed.to_string();
            assert!(text.contains("127.0.0.1"), "{text}");
            assert!(!text.contains("T0K3N"), "{text}");
            assert!(!text.contains("S3CR3T"), "{text}");
            assert_eq!(text.contains("rdm remote fetch web"), !attended, "{text}");
        }
    }

    #[test]
    fn a_failed_clone_names_no_credential() {
        let synced = Synced::new();
        let target = synced.dir().join("clone");
        let url = "http://T0K3N@127.0.0.1:9/x.git?key=S3CR3T";
        let Err(failed) = GitStore::clone_remote(url, &target, None) else {
            panic!("nothing listens there");
        };
        let text = failed.to_string();
        assert!(
            !text.contains("T0K3N") && !text.contains("S3CR3T"),
            "{text}"
        );
    }
}
