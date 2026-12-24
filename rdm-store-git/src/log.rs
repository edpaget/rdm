//! [`GitCommitLog`]: the kernel's commit log port over a git repository.
//!
//! The history is read with the `git` command, as every history read of this
//! crate is, so a shallow, grafted or replaced history reads here as `git log`
//! shows it. A read is two processes at most, whatever the range: `git log`
//! gives each commit with what differs from its first parent, and, when there
//! are merges among them, `git diff-tree` what differs from their other
//! parents. Both are told by option what a user's configuration would
//! otherwise change in their output, and both separate every field with a NUL,
//! which neither a path nor a subject can hold.

use std::path::PathBuf;
use std::process::Output;

use rdm_kernel::commit_log::{CommitLog, LoggedChange, LoggedCommit};
use rdm_kernel::error::{Error, Result};

use crate::commit::revision;

/// What `git log` prints before a commit's id, so that a commit is told from
/// a change, which begins with a colon.
const COMMIT_MARK: char = '\x01';

/// The commits of a git repository, and what each one changed.
///
/// A content id is the id of the blob: what git stores for the file's bytes as
/// they are, before any conversion of line endings.
///
/// It holds no state of the repository, so every read is of what is there.
#[derive(Debug, Clone)]
pub struct GitCommitLog {
    root: PathBuf,
    hash: gix::hash::Kind,
}

impl GitCommitLog {
    /// The commit log of the git repository at `root`, which must be one
    /// [`GitStore::new`](crate::GitStore::new) accepts.
    ///
    /// # Errors
    ///
    /// [`Error::Git`] when there is no git repository at `root`.
    pub fn open(root: impl Into<PathBuf>) -> Result<GitCommitLog> {
        let root = root.into();
        let repo = gix::open(&root).map_err(|e| Error::Git(rdm_git::gix_error_text(&e)))?;
        Ok(GitCommitLog {
            hash: repo.object_hash(),
            root,
        })
    }

    /// Adds to each merge of `commits` what differs from its later parents.
    fn compare_later_parents(&self, commits: &mut [LoggedCommit]) -> Result<()> {
        let mut questions = Vec::new();
        for commit in commits.iter() {
            for parent in commit.parents.iter().skip(1) {
                questions.extend_from_slice(commit.revision.sha.as_bytes());
                questions.push(b' ');
                questions.extend_from_slice(parent.as_bytes());
                questions.push(b'\n');
            }
        }
        if questions.is_empty() {
            return Ok(());
        }
        // `--always` answers a question whose answer is that nothing differs,
        // so the answers are in the order of the questions, one for each.
        let output = finished(rdm_git::run_git_at_with_input(
            &self.root,
            &[
                "diff-tree",
                "--stdin",
                "--always",
                "-r",
                "--raw",
                "--no-abbrev",
                "--no-renames",
                "-z",
            ],
            &questions,
        )?)?;
        let mut fields = Fields::of("git diff-tree", &output);
        for commit in commits {
            for _ in commit.parents.iter().skip(1) {
                if fields.text()? != commit.revision.sha {
                    return Err(fields.unexpected());
                }
                commit.changes.push(fields.changes()?);
            }
        }
        fields.end()
    }
}

impl CommitLog for GitCommitLog {
    fn head(&self) -> Result<Option<String>> {
        Ok(rdm_git::head_commit_info_at(&self.root)?.map(|commit| commit.sha))
    }

    fn is_ancestor(&self, ancestor: &str, descendant: &str) -> Result<bool> {
        match rdm_git::is_ancestor_at(&self.root, ancestor, descendant) {
            // git fails alike whichever commit is missing.
            Err(_) if !rdm_git::commit_exists_at(&self.root, ancestor)? => Ok(false),
            answer => answer,
        }
    }

    fn commits(&self, head: &str, since: Option<&str>) -> Result<Vec<LoggedCommit>> {
        let format = "--format=%x01%H%x00%P%x00%cI%x00%s";
        let mut args = vec![
            "-c",
            "log.showRoot=true",
            "log",
            "--topo-order",
            "--reverse",
            "--diff-merges=first-parent",
            "--raw",
            "--no-abbrev",
            "--no-renames",
            "--no-show-signature",
            "--no-color",
            "-z",
            format,
            head,
        ];
        let since = since.map(|since| format!("^{since}"));
        args.extend(since.as_deref());
        args.push("--");
        let output = finished(rdm_git::run_git_at(&self.root, &args)?)?;
        let mut fields = Fields::of("git log", &output);
        let mut commits = Vec::new();
        while !fields.is_at_end() {
            commits.push(fields.commit()?);
        }
        self.compare_later_parents(&mut commits)?;
        Ok(commits)
    }

    fn content_id(&self, text: &str) -> Result<String> {
        gix::objs::compute_hash(self.hash, gix::objs::Kind::Blob, text.as_bytes())
            .map(|id| id.to_string())
            .map_err(|e| Error::Git(format!("failed to hash a file's content: {e}")))
    }
}

/// What a git command that succeeded printed.
fn finished(output: Output) -> Result<Vec<u8>> {
    if output.status.success() {
        return Ok(output.stdout);
    }
    let message = String::from_utf8_lossy(&output.stderr).trim().to_string();
    Err(Error::Git(message))
}

/// The NUL-terminated fields of a command's output, read by position, so that
/// what a path or a subject holds is never taken for anything else.
struct Fields<'a> {
    command: &'static str,
    /// What is still to be read.
    rest: &'a [u8],
    /// The field read last, for an error.
    last: &'a [u8],
}

impl<'a> Fields<'a> {
    fn of(command: &'static str, output: &'a [u8]) -> Fields<'a> {
        Fields {
            command,
            rest: output,
            last: &[],
        }
    }

    fn is_at_end(&self) -> bool {
        self.rest.is_empty()
    }

    /// The next field.
    fn next(&mut self) -> Result<&'a [u8]> {
        let Some(end) = self.rest.iter().position(|byte| *byte == 0) else {
            self.last = self.rest;
            return Err(self.unexpected());
        };
        let (field, rest) = self.rest.split_at(end);
        self.rest = &rest[1..];
        self.last = field;
        Ok(field)
    }

    fn text(&mut self) -> Result<String> {
        Ok(String::from_utf8_lossy(self.next()?).into_owned())
    }

    /// One commit of `git log`, with what differs from its first parent.
    fn commit(&mut self) -> Result<LoggedCommit> {
        let sha = self.text()?;
        let Some(sha) = sha.strip_prefix(COMMIT_MARK) else {
            return Err(self.unexpected());
        };
        let parents = self.text()?;
        let date = self.text()?;
        let Some(mut revision) = revision(sha, &date, "") else {
            return Err(self.unexpected());
        };
        revision.summary = self.text()?;
        Ok(LoggedCommit {
            revision,
            parents: parents.split_whitespace().map(str::to_string).collect(),
            changes: vec![self.changes()?],
        })
    }

    /// The changes that come next: `:<mode> <mode> <id> <id> <letter>` and the
    /// path, for each. `git log` starts a new line before the first.
    fn changes(&mut self) -> Result<Vec<LoggedChange>> {
        let mut changes = Vec::new();
        loop {
            let start = self.rest.strip_prefix(b"\n").unwrap_or(self.rest);
            if !start.starts_with(b":") {
                return Ok(changes);
            }
            let line = self.text()?;
            let mut parts = line.trim_start().split(' ');
            let (Some(mode), Some(id)) = (parts.nth(1), parts.nth(1)) else {
                return Err(self.unexpected());
            };
            // Nothing there is mode zero.
            let content = (mode.bytes().any(|digit| digit != b'0')).then(|| id.to_string());
            // A path that is not UTF-8 names no document.
            if let Ok(path) = std::str::from_utf8(self.next()?) {
                changes.push(LoggedChange {
                    path: path.to_string(),
                    content,
                });
            }
        }
    }

    /// Requires that everything was read.
    fn end(&self) -> Result<()> {
        if self.is_at_end() {
            return Ok(());
        }
        Err(self.unexpected())
    }

    /// The error of output that is not in the form asked for.
    fn unexpected(&self) -> Error {
        Error::Git(format!(
            "unexpected `{}` output at {:?}",
            self.command,
            String::from_utf8_lossy(self.last)
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git_test_support::{git, git_command};
    use std::path::Path;
    use tempfile::TempDir;

    fn sha(dir: &Path, rev: &str) -> String {
        let out = git(dir, &["rev-parse", rev]);
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    fn commit(dir: &Path, name: &str, text: &str, message: &str) {
        std::fs::write(dir.join(name), text).unwrap();
        git(dir, &["add", "-A"]);
        git(dir, &["commit", "-m", message]);
    }

    /// The changed paths of a comparison, a deleted one marked.
    fn paths(changes: &[LoggedChange]) -> Vec<String> {
        let marked = changes.iter().map(|change| match change.content {
            Some(_) => change.path.clone(),
            None => format!("-{}", change.path),
        });
        marked.collect()
    }

    /// A history with a side branch merged by a merge that takes one file from
    /// neither parent, an empty commit, and names that need quoting.
    fn repo() -> TempDir {
        let dir = TempDir::new().unwrap();
        let p = dir.path();
        git(p, &["init", "-b", "main"]);
        commit(p, "a b\n\u{e9}\".md", "one\n", "a: first");
        git(
            p,
            &["commit", "--allow-empty", "-m", ":looks like a change"],
        );
        git(p, &["checkout", "-b", "side"]);
        commit(p, "side.md", "side\n", "on the side");
        git(p, &["checkout", "main"]);
        commit(p, "main.md", "main\n", "on main");
        git(p, &["merge", "--no-commit", "side"]);
        std::fs::write(p.join("both.md"), "both\n").unwrap();
        std::fs::remove_file(p.join("main.md")).unwrap();
        git(p, &["add", "-A"]);
        git(p, &["commit", "-m", "merged"]);
        dir
    }

    #[test]
    fn every_commit_is_given_with_what_differs_from_each_parent() {
        let dir = repo();
        let p = dir.path();
        let log = GitCommitLog::open(p).unwrap();
        let head = log.head().unwrap().unwrap();
        assert_eq!(head, sha(p, "HEAD"));
        let commits = log.commits(&head, None).unwrap();
        let summaries: Vec<&str> = commits
            .iter()
            .map(|c| c.revision.summary.as_str())
            .collect();
        assert_eq!(summaries[..2], ["a: first", ":looks like a change"]);
        assert_eq!(summaries.len(), 5);
        let first = &commits[0];
        assert_eq!(first.parents, [""; 0]);
        assert_eq!(paths(&first.changes[0]), ["a b\n\u{e9}\".md"]);
        assert_eq!(
            first.changes[0][0].content,
            Some(log.content_id("one\n").unwrap())
        );
        assert_eq!(commits[1].changes, [vec![]]);
        let merge = &commits[4];
        assert_eq!(merge.parents, [sha(p, "HEAD^1"), sha(p, "HEAD^2")]);
        assert_eq!(paths(&merge.changes[0]), ["both.md", "-main.md", "side.md"]);
        assert_eq!(paths(&merge.changes[1]), ["both.md"]);
        assert_eq!(
            log.commits(&head, Some(&sha(p, "HEAD^1"))).unwrap().len(),
            2,
            "the merge and the side branch"
        );
        assert_eq!(log.commits(&head, Some(&head)).unwrap(), []);
    }

    /// The configuration is the repository's own here, which reaches git the
    /// same way as a user's.
    #[test]
    fn a_configuration_that_changes_git_s_output_changes_nothing() {
        let dir = repo();
        let p = dir.path();
        let log = GitCommitLog::open(p).unwrap();
        let head = log.head().unwrap().unwrap();
        let plain = log.commits(&head, None).unwrap();
        for (key, value) in [
            ("log.showRoot", "false"),
            ("log.showSignature", "true"),
            ("log.diffMerges", "off"),
            ("log.decorate", "full"),
            ("log.date", "relative"),
            ("log.follow", "true"),
            ("diff.renames", "copies"),
            ("diff.relative", "true"),
            ("diff.noprefix", "true"),
            ("color.ui", "always"),
            ("format.pretty", "fuller"),
            ("core.quotePath", "true"),
            ("core.abbrev", "7"),
        ] {
            git(p, &["config", key, value]);
        }
        assert_eq!(log.commits(&head, None).unwrap(), plain);
    }

    #[test]
    fn a_path_that_is_not_utf8_is_left_out() {
        let dir = TempDir::new().unwrap();
        let p = dir.path();
        git(p, &["init", "-b", "main"]);
        let stream = b"commit refs/heads/main\ncommitter T <t@e.com> 1700000000 +0000\ndata 1\nx\
            M 100644 inline \"\\377.md\"\ndata 1\nx\nM 100644 inline ok.md\ndata 1\nx\n";
        let input = p.join("stream");
        std::fs::write(&input, stream).unwrap();
        let imported = git_command()
            .args(["fast-import", "--quiet"])
            .stdin(std::fs::File::open(&input).unwrap())
            .current_dir(p)
            .status()
            .unwrap();
        assert!(imported.success());
        let log = GitCommitLog::open(p).unwrap();
        let commits = log.commits(&sha(p, "main"), None).unwrap();
        assert_eq!(paths(&commits[0].changes[0]), ["ok.md"]);
    }

    #[test]
    fn a_commit_the_repository_lost_is_no_ancestor() {
        let dir = repo();
        let p = dir.path();
        let log = GitCommitLog::open(p).unwrap();
        let head = sha(p, "HEAD");
        let lost = "1234567890123456789012345678901234567890";
        assert!(log.is_ancestor(&sha(p, "HEAD^2"), &head).unwrap());
        assert!(!log.is_ancestor(&head, &sha(p, "HEAD^2")).unwrap());
        assert!(!log.is_ancestor(lost, &head).unwrap());
        log.is_ancestor(&head, lost).unwrap_err();
    }

    #[test]
    fn before_the_first_commit_there_is_no_head() {
        let dir = TempDir::new().unwrap();
        git(dir.path(), &["init", "-b", "main"]);
        let log = GitCommitLog::open(dir.path()).unwrap();
        assert_eq!(log.head().unwrap(), None);
        GitCommitLog::open(dir.path().join("nowhere")).unwrap_err();
    }

    #[test]
    fn output_in_another_form_is_refused() {
        for output in [
            "abc",
            "abc\0",
            "\x01abc\0\0yesterday\0x\0",
            "\x01abc\0\x002026-07-01T00:00:00Z\0x\0\n:100644\0a\0",
            "\x01abc\0\x002026-07-01T00:00:00Z\0x\0\n:0 1 a b M\0",
        ] {
            let mut fields = Fields::of("git log", output.as_bytes());
            let error = fields.commit().unwrap_err().to_string();
            assert!(error.contains("unexpected `git log` output"), "{error}");
        }
    }
}
