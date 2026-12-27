//! Repo-agnostic git primitives shared across rdm.
//!
//! Everything here operates on a git repository identified by a filesystem
//! path — it neither knows nor cares whether that path is the **plan repo**
//! (`RDM_ROOT`, backed by the `GitStore` in `rdm-store-git`) or the
//! **project/code repo** rdm is invoked in. That neutrality is the whole point
//! of this crate: the plan-store backend in `rdm-store-git` delegates its
//! HEAD/log/branch reads here, while the project-repo concerns — review-history
//! reachability ([`is_ancestor_of_head_at`], [`is_ancestor_of_branch_at`]) and
//! the [`worktree`] lifecycle, disposable [`throwaway`] worktrees included —
//! live here too, so neither set leaks into the other crate's API.
//!
//! All process spawning is set up in the private `process` module; the
//! [`run_git`]/[`run_git_at`]/[`run_git_at_with_input`] wrappers map the raw
//! [`std::io::Result`] into [`rdm_kernel::error::Error`].
//!
//! Every child `git` process spawned here is hardened to be strictly
//! non-interactive (see `process::git_command`'s doc comment for the full
//! rationale and the exact environment variables involved).

#![warn(missing_docs)]

use std::path::{Path, PathBuf};

use rdm_kernel::error::{Error, Result};

pub use commit_lookup::{
    CandidateMiss, CommitCandidate, CommitLookup, is_commit_shaped, resolve_commit_in_candidates,
};
pub use source::GitSourceRepo;

pub mod commit_lookup;
#[cfg(test)]
mod git_test_support;
pub mod network;
mod process;
pub mod redact;
pub mod source;
pub mod throwaway;
pub mod worktree;

/// Information about a single commit (its SHA and raw message).
///
/// Returned by [`head_commit_info_at`], and re-exported from `rdm-store-git`
/// as the return type of the corresponding `GitRepo` method.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeadCommitInfo {
    /// The full commit SHA.
    pub sha: String,
    /// The raw commit message.
    pub message: String,
}

/// The one-line text of a gix error: its message, then each cause under it,
/// joined with `: `.
///
/// A gix error's own `Display` is its outermost message only, which often says
/// what failed but not why (a held lock, a permission). Its alternate form
/// (`{:#}`) is no substitute: unless gix is built with `auto-chain-error`, that
/// is a multi-line tree.
#[must_use]
pub fn gix_error_text(error: &gix::Error) -> String {
    let mut parts: Vec<String> = Vec::new();
    for cause in error.iter_errors() {
        let text = cause.to_string();
        // An error that only wraps another prints the same text as it.
        if parts.last() != Some(&text) {
            parts.push(text);
        }
    }
    parts.join(": ")
}

/// Run a git command without a working directory (e.g. for `git clone`).
///
/// # Errors
///
/// Returns [`Error::Git`] if git is not installed or the spawn fails.
pub fn run_git(args: &[&str]) -> Result<std::process::Output> {
    process::git_command(None, args).map_err(|e| spawn_failure(&e))
}

/// Run a git command in the working directory of the repository containing
/// `path`.
///
/// # Errors
///
/// Returns [`Error::Git`] if git is not installed or the spawn fails.
pub fn run_git_at(path: &Path, args: &[&str]) -> Result<std::process::Output> {
    process::git_command(Some(path), args).map_err(|e| spawn_failure(&e))
}

/// Run a git command as [`run_git_at`] does, with `input` as its standard
/// input. Of any size: it is written while the output is read.
///
/// # Errors
///
/// Returns [`Error::Git`] if git is not installed or the spawn fails.
pub fn run_git_at_with_input(
    path: &Path,
    args: &[&str],
    input: &[u8],
) -> Result<std::process::Output> {
    process::git_command_with_input(Some(path), args, input).map_err(|e| spawn_failure(&e))
}

/// Run a git command as [`run_git_at_with_input`] does, giving `each` every part
/// of its output that `end` terminates as it comes. The output returned has only
/// the status and what git wrote to its standard error.
///
/// # Errors
///
/// Returns [`Error::Git`] if git is not installed, the spawn fails, or its
/// output cannot be read.
pub(crate) fn run_git_split(
    path: &Path,
    args: &[&str],
    input: &[u8],
    end: u8,
    each: impl FnMut(&[u8]),
) -> Result<std::process::Output> {
    process::git_command_split(Some(path), args, input, end, each).map_err(|e| spawn_failure(&e))
}

/// The error of a git command that could not be run at all.
fn spawn_failure(error: &std::io::Error) -> Error {
    if error.kind() == std::io::ErrorKind::NotFound {
        return Error::Git("git is not installed — install git to use remote features".to_string());
    }
    Error::Git(format!("failed to run git: {error}"))
}

/// Discover the git directory for the repository containing `path`.
///
/// Uses `gix::discover` to walk up from `path` until a `.git` directory is
/// found.
///
/// # Errors
///
/// Returns [`Error::Git`] if no git repository is found at or above `path`.
pub fn discover_git_dir(path: &Path) -> Result<PathBuf> {
    let repo = gix::discover(path).map_err(|e| Error::Git(gix_error_text(&e)))?;
    Ok(repo.git_dir().to_owned())
}

/// Discover the effective hooks directory for the repository containing `path`.
///
/// Checks `core.hooksPath` in the merged git config first. If set, returns
/// that path (resolved against the working tree root when relative). Falls
/// back to `<git_dir>/hooks` when unset.
///
/// # Errors
///
/// Returns [`Error::Git`] if no git repository is found at or above `path`.
pub fn discover_hooks_dir(path: &Path) -> Result<PathBuf> {
    let repo = gix::discover(path).map_err(|e| Error::Git(gix_error_text(&e)))?;
    let config = repo.config_snapshot();
    if let Some(hooks_path) = config.string("core.hooksPath") {
        let p = PathBuf::from(hooks_path.to_string());
        if p.is_absolute() {
            return Ok(p);
        }
        // Relative paths are resolved against the working tree root.
        if let Some(work_dir) = repo.workdir() {
            return Ok(work_dir.join(p));
        }
    }
    Ok(repo.git_dir().join("hooks"))
}

/// Read HEAD commit info from the repository containing `path`.
///
/// Uses `gix::discover` to find the repo, then reads the HEAD commit.
/// Returns `Ok(None)` if the repository has no commits (unborn HEAD).
///
/// # Errors
///
/// Returns [`Error::Git`] if no git repository is found at or above `path`.
pub fn head_commit_info_at(path: &Path) -> Result<Option<HeadCommitInfo>> {
    let repo = gix::discover(path).map_err(|e| Error::Git(gix_error_text(&e)))?;
    let commit = match repo.head().ok().and_then(|mut h| h.peel_to_commit().ok()) {
        Some(c) => c,
        None => return Ok(None),
    };
    let sha = commit.id().to_string();
    let message = commit.message_raw_sloppy().to_string();
    Ok(Some(HeadCommitInfo { sha, message }))
}

/// Returns the current branch name for the repository containing `path`,
/// or `None` if HEAD is detached or unborn.
///
/// # Errors
///
/// Returns [`Error::Git`] if `path` is not inside a git repository or git is
/// not installed.
pub fn current_branch_at(path: &Path) -> Result<Option<String>> {
    let output = run_git_at(path, &["symbolic-ref", "--quiet", "HEAD"])?;
    if !output.status.success() {
        return Ok(None);
    }
    let full_ref = String::from_utf8_lossy(&output.stdout).trim().to_string();
    Ok(full_ref.strip_prefix("refs/heads/").map(|s| s.to_string()))
}

/// Raw `git status --porcelain` output for the working tree at `path`.
///
/// Returned verbatim (lossily UTF-8 decoded) for the worktrees extension's
/// `rdm_ext_worktrees::probe::parse_porcelain` to interpret, so the "what
/// counts as dirty" rule lives in one place — where it is unit-tested —
/// rather than being re-derived at each git call site.
///
/// # Errors
///
/// Returns [`Error::Git`] if `path` is not inside a git repository, git is not
/// installed, or the command exits non-zero (carrying its stderr).
pub fn status_porcelain_at(path: &Path) -> Result<String> {
    let output = run_git_at(path, &["status", "--porcelain"])?;
    if !output.status.success() {
        return Err(Error::Git(
            String::from_utf8_lossy(&output.stderr).trim().to_string(),
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).to_string())
}

/// Whether `sha` is an ancestor of (or equal to) HEAD in the repo at `path`.
///
/// Shells out to `git merge-base --is-ancestor <sha> HEAD`: exit code 0 means
/// `sha` is reachable from HEAD (`Ok(true)`), exit code 1 means it is not
/// (`Ok(false)`). Any other exit code (e.g. an unknown SHA, or HEAD being
/// unborn) is treated as an error.
///
/// # Errors
///
/// Returns [`Error::Git`] if `path` is not inside a git repository, git is not
/// installed, or the command fails for a reason other than a clean
/// ancestor/not-ancestor determination (such as an invalid `sha`).
pub fn is_ancestor_of_head_at(path: &Path, sha: &str) -> Result<bool> {
    let output = run_git_at(path, &["merge-base", "--is-ancestor", sha, "HEAD"])?;
    match output.status.code() {
        Some(0) => Ok(true),
        Some(1) => Ok(false),
        _ => {
            let stderr = String::from_utf8_lossy(&output.stderr);
            Err(Error::Git(format!(
                "git merge-base --is-ancestor failed: {}",
                stderr.trim()
            )))
        }
    }
}

/// Whether `sha` is an ancestor of (or equal to) `branch` in the repo at `path`.
///
/// Like [`is_ancestor_of_head_at`], but resolves reachability against an
/// explicitly named branch rather than the checkout's current `HEAD`. This is
/// the execution-side primitive for reviewing a stamped branch from a different
/// checkout: given an item's recorded `review_branch`, decide whether a commit
/// is reachable from that branch's tip even when the reviewer is standing
/// somewhere else.
///
/// Shells out to `git merge-base --is-ancestor <sha> <branch>`: exit code 0
/// means `sha` is reachable from `branch` (`Ok(true)`), exit code 1 means it is
/// not (`Ok(false)`). Any other exit code (e.g. an unknown SHA or an unknown
/// branch) is treated as an error.
///
/// # Errors
///
/// Returns [`Error::Git`] if `path` is not inside a git repository, git is not
/// installed, or the command fails for a reason other than a clean
/// ancestor/not-ancestor determination (such as an invalid `sha` or `branch`).
pub fn is_ancestor_of_branch_at(path: &Path, branch: &str, sha: &str) -> Result<bool> {
    let output = run_git_at(path, &["merge-base", "--is-ancestor", sha, branch])?;
    match output.status.code() {
        Some(0) => Ok(true),
        Some(1) => Ok(false),
        _ => {
            let stderr = String::from_utf8_lossy(&output.stderr);
            Err(Error::Git(format!(
                "git merge-base --is-ancestor failed: {}",
                stderr.trim()
            )))
        }
    }
}

/// Whether `ancestor_sha` is an ancestor of (or equal to) `descendant_sha` in
/// the repo at `path`.
///
/// Like [`is_ancestor_of_head_at`] and [`is_ancestor_of_branch_at`], but
/// compares two arbitrary commits directly rather than HEAD or a named
/// branch. Used to rank candidate baseline commits by recency: among several
/// reachable candidates, the nearest-prior one is the one every other
/// candidate is an ancestor of.
///
/// Shells out to `git merge-base --is-ancestor <ancestor_sha> <descendant_sha>`:
/// exit code 0 means `ancestor_sha` is reachable from `descendant_sha`
/// (`Ok(true)`), exit code 1 means it is not (`Ok(false)`). Any other exit
/// code (e.g. an unknown SHA) is treated as an error.
///
/// # Errors
///
/// Returns [`Error::Git`] if `path` is not inside a git repository, git is not
/// installed, or the command fails for a reason other than a clean
/// ancestor/not-ancestor determination (such as an invalid SHA).
pub fn is_ancestor_at(path: &Path, ancestor_sha: &str, descendant_sha: &str) -> Result<bool> {
    let output = run_git_at(
        path,
        &["merge-base", "--is-ancestor", ancestor_sha, descendant_sha],
    )?;
    match output.status.code() {
        Some(0) => Ok(true),
        Some(1) => Ok(false),
        _ => {
            let stderr = String::from_utf8_lossy(&output.stderr);
            Err(Error::Git(format!(
                "git merge-base --is-ancestor failed: {}",
                stderr.trim()
            )))
        }
    }
}

/// Whether `sha` resolves to a real commit object in the repository at `path`.
///
/// Shells out to `git cat-file -e <sha>^{commit}`. Used to validate a `--start-commit` value before it is stamped onto a
/// phase or task's `started_head`: this checks only that the object exists
/// and is a commit, not that it is reachable from any particular branch —
/// ancestry is `review source`'s concern at read time, not this write's.
///
/// # Errors
///
/// Returns [`Error::Git`] if git is not installed or `path` is not inside a
/// git repository.
pub fn commit_exists_at(path: &Path, sha: &str) -> Result<bool> {
    let output = run_git_at(path, &["cat-file", "-e", &format!("{sha}^{{commit}}")])?;
    Ok(output.status.success())
}

/// Makes `reference`, a full ref name, lead to the commit `sha` in the
/// repository at `path`, so that git keeps the commit and its history when
/// no branch leads to them. A ref that is there already is moved.
///
/// The worktrees of a repository share the ref, except in the namespaces
/// that git keeps for each worktree, such as `refs/bisect/`.
///
/// # Errors
///
/// Returns [`Error::Git`] if the repository has no commit `sha`, git refuses
/// the name or cannot write the ref, git is not installed, or `path` is not
/// inside a git repository.
pub fn keep_commit(path: &Path, reference: &str, sha: &str) -> Result<()> {
    if !commit_exists_at(path, sha)? {
        return Err(Error::Git(format!(
            "the repository at {} has no commit {sha}",
            path.display()
        )));
    }
    let output = run_git_at(path, &["update-ref", reference, sha])?;
    if output.status.success() {
        return Ok(());
    }
    Err(Error::Git(
        String::from_utf8_lossy(&output.stderr).trim().to_string(),
    ))
}

/// The URL configured for `remote` in the repository at `repo_path`, or
/// `None` if no such remote is configured.
///
/// Shells out to `git remote get-url <remote>`. A nonzero exit (no such
/// remote) is `Ok(None)`, not an error — only a spawn failure (git not
/// installed, or `repo_path` not inside a git repository) is an [`Err`].
/// Used by `rdm link check`'s path verification to confirm the checkout it
/// found is actually the project's configured `source.repo`, not merely
/// *some* git repository that happens to contain the invoking `cwd`.
///
/// # Errors
///
/// Returns [`Error::Git`] if git is not installed or `repo_path` is not
/// inside a git repository.
pub fn remote_url(repo_path: &Path, remote: &str) -> Result<Option<String>> {
    let output = run_git_at(repo_path, &["remote", "get-url", remote])?;
    if !output.status.success() {
        return Ok(None);
    }
    let url = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if url.is_empty() {
        return Ok(None);
    }
    Ok(Some(url))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git_test_support::git;
    use tempfile::TempDir;

    /// Initialize a repo on `main` at `dir`.
    fn init_repo() -> TempDir {
        let dir = TempDir::new().unwrap();
        git(dir.path(), &["init", "-b", "main"]);
        dir
    }

    /// Write `name` with `content`, commit it with `name` as the message, and
    /// return the new commit SHA.
    fn commit_file(dir: &Path, name: &str, content: &str) -> String {
        std::fs::write(dir.join(name), content).unwrap();
        git(dir, &["add", "."]);
        git(dir, &["commit", "-m", name]);
        let out = git(dir, &["rev-parse", "HEAD"]);
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    /// More than a pipe holds each way, so writing all of it before reading
    /// would never end.
    #[test]
    fn a_large_input_is_written_while_the_output_is_read() {
        let dir = init_repo();
        let sha = commit_file(dir.path(), "base.md", "base");
        let input = format!("{sha}\n").repeat(50_000);
        let asked = ["cat-file", "--batch-check=%(objectname) %(objecttype)"];
        let output = run_git_at_with_input(dir.path(), &asked, input.as_bytes()).unwrap();
        assert!(output.status.success());
        let answers = String::from_utf8(output.stdout).unwrap();
        assert_eq!(answers.lines().count(), 50_000);
        assert_eq!(answers.lines().last(), Some(&*format!("{sha} commit")));
    }

    /// As [`a_large_input_is_written_while_the_output_is_read`], where the
    /// output is taken part by part.
    #[test]
    fn a_large_input_is_written_while_the_output_is_split() {
        let dir = init_repo();
        let sha = commit_file(dir.path(), "base.md", "base");
        // Over 400 kB each way, and a pipe holds 64.
        let input = format!("{sha}\n").repeat(10_000);
        let asked = ["cat-file", "--batch-check=%(objectname) %(objecttype)"];
        let answer = format!("{sha} commit");
        let mut answers = 0;
        let output = run_git_split(dir.path(), &asked, input.as_bytes(), b'\n', |part| {
            assert_eq!(part, answer.as_bytes());
            answers += 1;
        })
        .unwrap();
        assert!(output.status.success());
        assert_eq!(answers, 10_000);
    }

    #[test]
    fn a_git_that_does_not_read_its_input_answers_with_its_status() {
        let dir = init_repo();
        let input = vec![b'x'; 1 << 20];
        let output = run_git_at_with_input(dir.path(), &["no-such-command"], &input).unwrap();
        assert!(!output.status.success());
    }

    #[test]
    fn is_ancestor_of_head_distinguishes_branches() {
        let dir = init_repo();
        let base_sha = commit_file(dir.path(), "base.md", "base");

        // Branch A: a commit reachable from the branch-A tip.
        git(dir.path(), &["checkout", "-b", "branch-a"]);
        let a_sha = commit_file(dir.path(), "a.md", "a");

        // Branch B (off base): its tip is NOT reachable from branch A's HEAD.
        git(dir.path(), &["checkout", "-b", "branch-b", &base_sha]);
        let b_sha = commit_file(dir.path(), "b.md", "b");

        // Back on branch A.
        git(dir.path(), &["checkout", "branch-a"]);

        // From branch A's HEAD: base and A's own tip are ancestors; B is not.
        assert!(is_ancestor_of_head_at(dir.path(), &base_sha).unwrap());
        assert!(is_ancestor_of_head_at(dir.path(), &a_sha).unwrap());
        assert!(!is_ancestor_of_head_at(dir.path(), &b_sha).unwrap());
    }

    #[test]
    fn is_ancestor_of_head_errors_on_unknown_sha() {
        let dir = init_repo();
        commit_file(dir.path(), "init.md", "init");

        let result = is_ancestor_of_head_at(dir.path(), "0000000000000000000000000000000000000000");
        assert!(result.is_err());
    }

    #[test]
    fn is_ancestor_of_branch_distinguishes_branches() {
        let dir = init_repo();
        let base_sha = commit_file(dir.path(), "base.md", "base");

        // Branch A: a commit reachable from the branch-A tip.
        git(dir.path(), &["checkout", "-b", "branch-a"]);
        let a_sha = commit_file(dir.path(), "a.md", "a");

        // Branch B (off base): its tip is NOT reachable from branch A's tip.
        git(dir.path(), &["checkout", "-b", "branch-b", &base_sha]);
        let b_sha = commit_file(dir.path(), "b.md", "b");

        // Standing on branch B, query reachability against branch-a *by name*:
        // base and A's own tip are ancestors of branch-a; B's tip is not.
        assert!(is_ancestor_of_branch_at(dir.path(), "branch-a", &base_sha).unwrap());
        assert!(is_ancestor_of_branch_at(dir.path(), "branch-a", &a_sha).unwrap());
        assert!(!is_ancestor_of_branch_at(dir.path(), "branch-a", &b_sha).unwrap());
    }

    #[test]
    fn is_ancestor_of_branch_errors_on_unknown_ref() {
        let dir = init_repo();
        let sha = commit_file(dir.path(), "init.md", "init");

        let result = is_ancestor_of_branch_at(dir.path(), "no-such-branch", &sha);
        assert!(result.is_err());
    }

    #[test]
    fn is_ancestor_at_compares_two_commits_directly() {
        let dir = init_repo();
        let base_sha = commit_file(dir.path(), "base.md", "base");
        let a_sha = commit_file(dir.path(), "a.md", "a");
        let c_sha = commit_file(dir.path(), "c.md", "c");

        // base is an ancestor of both later commits; a later commit is not an
        // ancestor of an earlier one.
        assert!(is_ancestor_at(dir.path(), &base_sha, &a_sha).unwrap());
        assert!(is_ancestor_at(dir.path(), &a_sha, &c_sha).unwrap());
        assert!(!is_ancestor_at(dir.path(), &c_sha, &a_sha).unwrap());
        // A commit is its own ancestor.
        assert!(is_ancestor_at(dir.path(), &a_sha, &a_sha).unwrap());
    }

    #[test]
    fn is_ancestor_at_errors_on_unknown_sha() {
        let dir = init_repo();
        let sha = commit_file(dir.path(), "init.md", "init");

        let result = is_ancestor_at(dir.path(), "0000000000000000000000000000000000000000", &sha);
        assert!(result.is_err());
    }

    #[test]
    fn a_kept_commit_is_there_when_no_branch_leads_to_it() {
        let dir = init_repo();
        commit_file(dir.path(), "base.md", "base");
        git(dir.path(), &["checkout", "-b", "topic"]);
        let sha = commit_file(dir.path(), "a.md", "a");
        keep_commit(dir.path(), "refs/kept/a", &sha).unwrap();
        git(dir.path(), &["checkout", "main"]);
        git(dir.path(), &["branch", "-D", "topic"]);
        git(dir.path(), &["reflog", "expire", "--expire=now", "--all"]);
        git(dir.path(), &["gc", "-q", "--prune=now"]);
        assert!(commit_exists_at(dir.path(), &sha).unwrap());
    }

    #[test]
    fn a_commit_that_is_not_there_or_a_bad_name_keeps_nothing() {
        let dir = init_repo();
        let sha = commit_file(dir.path(), "base.md", "base");
        let absent = "0123456789012345678901234567890123456789";
        let err = keep_commit(dir.path(), "refs/kept/a", absent).unwrap_err();
        assert!(err.to_string().contains("has no commit"), "{err}");
        assert!(keep_commit(dir.path(), "refs/kept/a..b", &sha).is_err());
        let refs = git(dir.path(), &["for-each-ref", "refs/kept"]);
        assert!(refs.stdout.is_empty());
    }

    #[test]
    fn current_branch_at_reports_branch_and_none_when_detached() {
        let dir = init_repo();
        let sha = commit_file(dir.path(), "init.md", "init");
        assert_eq!(
            current_branch_at(dir.path()).unwrap().as_deref(),
            Some("main")
        );

        git(dir.path(), &["checkout", "--detach", &sha]);
        assert_eq!(current_branch_at(dir.path()).unwrap(), None);
    }

    #[test]
    fn discover_git_dir_finds_repo() {
        let dir = TempDir::new().unwrap();
        gix::init(dir.path()).unwrap();
        let git_dir = discover_git_dir(dir.path()).unwrap();
        assert!(git_dir.ends_with(".git"));
    }

    #[test]
    fn discover_git_dir_from_subdir() {
        let dir = TempDir::new().unwrap();
        gix::init(dir.path()).unwrap();
        let sub = dir.path().join("a/b");
        std::fs::create_dir_all(&sub).unwrap();
        let git_dir = discover_git_dir(&sub).unwrap();
        assert!(git_dir.ends_with(".git"));
    }

    #[test]
    fn discover_git_dir_errors_for_non_repo() {
        let dir = TempDir::new().unwrap();
        assert!(discover_git_dir(dir.path()).is_err());
    }

    #[test]
    fn gix_error_text_joins_every_cause_once_on_one_line() {
        use gix::error::{ErrorExt, message};

        let cause = std::io::Error::other("disk full");
        let error = cause.and_raise(message("could not write"));
        assert_eq!(error.to_string(), "could not write");
        assert_eq!(gix_error_text(&error), "could not write: disk full");
    }

    #[test]
    fn head_commit_info_at_returns_none_for_empty_repo() {
        let dir = TempDir::new().unwrap();
        gix::init(dir.path()).unwrap();
        let info = head_commit_info_at(dir.path()).unwrap();
        assert!(info.is_none());
    }

    #[test]
    fn head_commit_info_at_reads_commit() {
        let dir = init_repo();
        commit_file(dir.path(), "file.md", "content");

        let info = head_commit_info_at(dir.path()).unwrap().unwrap();
        assert!(!info.sha.is_empty());
        assert!(!info.message.is_empty());
    }

    #[test]
    fn remote_url_returns_configured_origin() {
        let dir = init_repo();
        commit_file(dir.path(), "init.md", "init");
        git(
            dir.path(),
            &[
                "remote",
                "add",
                "origin",
                "https://example.com/org/repo.git",
            ],
        );
        assert_eq!(
            remote_url(dir.path(), "origin").unwrap(),
            Some("https://example.com/org/repo.git".to_string())
        );
    }

    #[test]
    fn remote_url_none_when_remote_absent() {
        let dir = init_repo();
        commit_file(dir.path(), "init.md", "init");
        assert_eq!(remote_url(dir.path(), "origin").unwrap(), None);
    }
}
