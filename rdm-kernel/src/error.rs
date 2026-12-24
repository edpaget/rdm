//! The kernel's error type.
//!
//! [`Error`] is a closed enum of exactly what the kernel's own code raises,
//! plus what a store backend raises through the kernel's store traits. A
//! consumer that keeps its own error type converts each variant into its
//! own; the messages are written so that conversion can keep them verbatim.

/// Why a document's YAML frontmatter could not be read or written.
///
/// Carried by [`Error::FrontmatterParse`]. It names the document the
/// frontmatter came from when the caller knew it — every document loaded
/// from a store does; a bare string handed to
/// [`Doc::parse`](crate::doc::Doc::parse) does not — together
/// with the problem and, when the YAML reader reported one, the position it
/// was found at. A document read as it stood at a historical revision names
/// that revision too, because the file as it stands now may be fine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrontmatterError {
    document: Option<String>,
    revision: Option<String>,
    problem: String,
    position: Option<(u64, u64)>,
}

impl FrontmatterError {
    /// Builds an error from the reader's (or writer's) description of the
    /// problem and the 1-based `(line, column)` it reported, if any.
    pub fn new(problem: impl Into<String>, position: Option<(u64, u64)>) -> Self {
        FrontmatterError {
            document: None,
            revision: None,
            problem: problem.into(),
            position,
        }
    }

    /// Names the document the frontmatter came from.
    pub fn in_document(mut self, document: impl Into<String>) -> Self {
        self.document = Some(document.into());
        self
    }

    /// Names the revision the document was read at, when it was not read as
    /// it stands now.
    pub fn at_revision(mut self, revision: impl Into<String>) -> Self {
        self.revision = Some(revision.into());
        self
    }

    /// Shifts the reported line down by `lines`, the number of lines that
    /// precede the frontmatter text in the file it was cut from, so the
    /// line counts from the top of that file.
    pub fn after_lines(mut self, lines: u64) -> Self {
        if let Some((line, _)) = &mut self.position {
            *line = line.saturating_add(lines);
        }
        self
    }

    /// The plan-repo-relative path of the document the frontmatter came
    /// from, or `None` when a bare string was parsed.
    pub fn document(&self) -> Option<&str> {
        self.document.as_deref()
    }

    /// The revision the document was read at, as the caller gave it, or
    /// `None` when the document was read as it stands now. When it is set,
    /// the problem is in the content at that revision, not necessarily in
    /// the current file.
    pub fn revision(&self) -> Option<&str> {
        self.revision.as_deref()
    }

    /// Writes the document and, when it was read at one, the revision: where
    /// the frontmatter came from. Writes nothing when no document is known.
    fn fmt_origin(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(document) = &self.document {
            f.write_str(document)?;
            if let Some(revision) = &self.revision {
                write!(f, " at {revision}")?;
            }
        }
        Ok(())
    }

    /// What is wrong, in the YAML reader's words, without the position.
    pub fn problem(&self) -> &str {
        &self.problem
    }

    /// The 1-based line the problem was found at, when the reader reported
    /// one. It counts from the top of the parsed text — the whole file for a
    /// document, delimiters included.
    pub fn line(&self) -> Option<u64> {
        self.position.map(|(line, _)| line)
    }

    /// The 1-based column the problem was found at, when the reader
    /// reported one.
    pub fn column(&self) -> Option<u64> {
        self.position.map(|(_, column)| column)
    }

    /// Writes the problem followed by its position, the part of the message
    /// that does not depend on the document.
    fn fmt_problem(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.problem)?;
        if let Some((line, column)) = self.position {
            write!(f, " at line {line}, column {column}")?;
        }
        Ok(())
    }
}

impl std::fmt::Display for FrontmatterError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.document.is_some() {
            self.fmt_origin(f)?;
            f.write_str(": ")?;
        }
        self.fmt_problem(f)
    }
}

impl std::error::Error for FrontmatterError {}

/// A refusal raised by a kind's view check
/// ([`KindSpec::view_check`](crate::kind::KindSpec::view_check)).
///
/// The kernel cannot name the error a registrant's check raises, so it
/// carries it opaquely: its message is the check's, and the registrant
/// recovers the exact error it raised with [`ViewError::into_inner`] and a
/// downcast.
#[derive(Debug)]
pub struct ViewError(Box<dyn std::error::Error + Send + Sync + 'static>);

impl ViewError {
    /// Wraps the error a view check raised.
    pub fn new(error: impl Into<Box<dyn std::error::Error + Send + Sync + 'static>>) -> Self {
        ViewError(error.into())
    }

    /// The error the view check raised.
    #[must_use]
    pub fn get_ref(&self) -> &(dyn std::error::Error + Send + Sync + 'static) {
        &*self.0
    }

    /// Unwraps the error the view check raised.
    #[must_use]
    pub fn into_inner(self) -> Box<dyn std::error::Error + Send + Sync + 'static> {
        self.0
    }
}

impl std::fmt::Display for ViewError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

impl std::error::Error for ViewError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.0.source()
    }
}

/// Which step of a synchronisation with a remote a [`SyncError`] is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncStep {
    /// Reading the remote's branches.
    Fetch,
    /// Sending the current branch to the remote.
    Push,
    /// Merging what was fetched into the current branch.
    Merge,
}

impl SyncStep {
    /// The step as something being done: `fetching from`.
    fn doing(self) -> &'static str {
        match self {
            SyncStep::Fetch => "fetching from",
            SyncStep::Push => "pushing to",
            SyncStep::Merge => "merging the changes of",
        }
    }

    /// What is known of the step once it was stopped, and what to do then.
    /// A remote may have taken a push before the program that sent it was
    /// stopped, and only the remote can say so.
    fn once_stopped(self) -> &'static str {
        match self {
            SyncStep::Fetch | SyncStep::Merge => "Try again",
            SyncStep::Push => {
                "The remote may already have the commits: a fetch shows whether it does. If it \
                 does not, push again"
            }
        }
    }
}

/// Why a fetch, a pull or a push of a remote did not happen, or did not
/// finish.
///
/// Carried by [`Error::Sync`]. The documents, paths and reasons are text an
/// operator reads: a backend puts no credential in any of them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SyncError {
    /// No remote of that name is configured.
    UnknownRemote {
        /// The name asked for.
        remote: String,
    },
    /// Another fetch, pull or push of this plan repo is running.
    Busy,
    /// HEAD is on no branch, or on one without a commit, so there is nothing
    /// to pull into or to push.
    NoBranch,
    /// The remote has no branch named like the current one.
    NoRemoteBranch {
        /// The remote.
        remote: String,
        /// The current branch.
        branch: String,
    },
    /// The repository is in the middle of something a pull would disturb.
    InProgress {
        /// What it is, with its article: `a merge`.
        what: String,
    },
    /// The remote's commits cannot be merged into the current branch.
    CannotMerge {
        /// Why, and what to do about it.
        reason: String,
    },
    /// Files with uncommitted changes are where the pull would write.
    InTheWay {
        /// Each one, as the store's caller labels it. Never empty.
        documents: Vec<String>,
    },
    /// The remote's branch holds something rdm does not write into a plan
    /// repo's working tree.
    Unwritable {
        /// Its path.
        path: String,
        /// What is wrong with it.
        reason: String,
    },
    /// The remote did not take the push.
    Rejected {
        /// The remote.
        remote: String,
        /// The branch pushed.
        branch: String,
        /// Why, and what to do about it.
        reason: String,
    },
    /// The remote could not be reached, refused, or answered with an error.
    Failed {
        /// The step that failed.
        step: SyncStep,
        /// The remote.
        remote: String,
        /// What the program that spoke to it said.
        detail: String,
        /// Whether it ran with nobody to ask for credentials
        /// ([`Unattended`](crate::store::repo::Unattended)).
        unattended: bool,
    },
    /// The step did not finish within its time limit and was stopped. The
    /// remote may have taken a push all the same.
    TimedOut {
        /// The step that was stopped.
        step: SyncStep,
        /// The remote.
        remote: String,
        /// The limit, in seconds.
        limit_secs: u64,
    },
    /// The step was stopped because the process it ran in is ending. The
    /// remote may have taken a push all the same.
    Stopped {
        /// The step that was stopped.
        step: SyncStep,
        /// The remote.
        remote: String,
    },
}

impl std::fmt::Display for SyncError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SyncError::UnknownRemote { remote } => write!(
                f,
                "remote not found: {remote} — `rdm remote list` names the configured ones, and \
                 `rdm remote add` adds one"
            ),
            SyncError::Busy => write!(
                f,
                "another fetch, pull or push of this plan repo is running — try again once it is \
                 done"
            ),
            SyncError::NoBranch => write!(
                f,
                "HEAD is on no branch with a commit, so there is nothing to pull into or to push \
                 — check out a branch of the plan repo first"
            ),
            SyncError::NoRemoteBranch { remote, branch } => write!(
                f,
                "'{remote}' has no branch '{branch}', so there is nothing to pull — push the \
                 branch first, or check out one the remote has"
            ),
            SyncError::InProgress { what } => write!(
                f,
                "{what} is in progress in the plan repo — finish or abort it at the shell first"
            ),
            SyncError::CannotMerge { reason } => f.write_str(reason),
            SyncError::InTheWay { documents } => write!(
                f,
                "uncommitted changes are in the way of the pull, which changes the same files: \
                 {}. Nothing was changed — commit or discard them, then pull again",
                documents.join(", ")
            ),
            SyncError::Unwritable { path, reason } => write!(
                f,
                "the remote's branch holds {path}, which {reason}, so rdm does not pull it. \
                 Nothing was changed — `git pull` in the plan repo can"
            ),
            SyncError::Rejected {
                remote,
                branch,
                reason,
            } => write!(f, "push to {remote}/{branch} rejected: {reason}"),
            SyncError::Failed {
                step,
                remote,
                detail,
                unattended,
            } => {
                write!(f, "{} '{remote}' failed: {detail}", step.doing())?;
                if *unattended {
                    let command = match step {
                        SyncStep::Fetch => "fetch",
                        SyncStep::Push => "push",
                        SyncStep::Merge => "pull",
                    };
                    write!(
                        f,
                        ". Nobody could be asked for a password, a passphrase or a host key; if \
                         one was needed, run `rdm remote {command} {remote}` at a shell of this \
                         machine, as the user this process runs as"
                    )?;
                }
                Ok(())
            }
            SyncError::TimedOut {
                step,
                remote,
                limit_secs,
            } => write!(
                f,
                "{} '{remote}' did not finish within its limit of {limit_secs} s and was \
                 stopped. {}, or raise the limit first (`rdm serve --sync-timeout <SECONDS>`)",
                step.doing(),
                step.once_stopped()
            ),
            SyncError::Stopped { step, remote } => write!(
                f,
                "{} '{remote}' was stopped because this process is ending. {} once it is back",
                step.doing(),
                step.once_stopped()
            ),
        }
    }
}

impl std::error::Error for SyncError {}

/// Errors the kernel raises, and that a backend raises through the kernel's
/// [`Store`](crate::store::Store),
/// [`VersionedStore`](crate::store::VersionedStore) and
/// [`SourceRepo`](crate::source::SourceRepo) traits.
#[derive(Debug)]
pub enum Error {
    /// An I/O error occurred.
    Io(std::io::Error),
    /// A path, or a request about one, is not valid. The payload says why.
    InvalidPath(String),
    /// A git operation failed.
    Git(String),
    /// The revision exists, but the requested path is not present in that
    /// revision (e.g. the file was added later or deleted at that point).
    BodyAtRevisionMissing {
        /// The relative path that was requested.
        path: String,
        /// The revision (commit SHA) that was searched.
        sha: String,
    },
    /// The requested revision does not exist in the backing store.
    RevisionUnknown {
        /// The revision (commit SHA) that could not be resolved.
        sha: String,
    },
    /// The storage backend has no notion of history (e.g. an unborn HEAD or a
    /// backend that opted out of revision-scoped reads).
    HistoryUnavailable,
    /// A staged write was derived from content another process has since
    /// changed, so flushing it would silently drop that other work.
    ///
    /// Raised by the filesystem store's flush precondition *before* anything
    /// is written: the whole flush is refused, all-or-nothing, and the staged
    /// changes stay staged. The fix is always to re-run the command so it
    /// re-reads the current content.
    StaleWrite {
        /// The document's label, as the store's caller gives it.
        item: String,
        /// The store-relative path, for the case where the label alone is
        /// not enough to locate it.
        path: String,
    },
    /// A path this changeset journaled has since been overwritten by another
    /// session, so committing it would land the other session's bytes under
    /// this changeset's message.
    ///
    /// The commit-time half of the same content check: the flush precondition
    /// covers a write derived from a stale read; this covers the window
    /// between a successful flush and the scoped commit that lands it.
    ChangesetPathOverwritten {
        /// The document's label, as the store's caller gives it.
        item: String,
        /// The store-relative path.
        path: String,
    },
    /// A path this changeset journaled a *deletion* of is present on disk
    /// again at commit time, so another session recreated it and applying the
    /// delete would destroy their content.
    ///
    /// The delete-side half of the same commit-time content check that raises
    /// [`Error::ChangesetPathOverwritten`] for writes. It is a distinct
    /// variant because "overwritten" describes the wrong side of a delete:
    /// nothing this changeset wrote was overwritten — the path this changeset
    /// left *absent* was refilled by someone else.
    ///
    /// The reference point is the **working tree at commit time**, never HEAD.
    /// A session that deletes a path leaves it absent, so absent means "still
    /// as I left it" and present means "someone else has been here".
    ChangesetDeletePathRecreated {
        /// The document's label, as the store's caller gives it.
        item: String,
        /// The store-relative path.
        path: String,
    },
    /// A document's YAML frontmatter could not be read, or could not be
    /// written. The payload names the document when one is known, the
    /// problem, and where in the file it was found.
    FrontmatterParse(FrontmatterError),
    /// The document is missing a frontmatter block.
    FrontmatterMissing,
    /// A tag that trims to nothing was given where a tag is required, such
    /// as the new name of a [`tags::rename`](crate::tags::rename). Holds the
    /// tag as given.
    InvalidTag(String),
    /// A kind's view check refused a stored document. The payload is the
    /// check's own error, and the message is its message.
    ViewRefused(ViewError),
    /// A source revision operand is written in a way the source port refuses,
    /// whatever the repository holds. It starts with a dash and could be taken
    /// for a command-line option by the tool that reads the repository, or it is
    /// an expression that the caller may not use. The forms the message then
    /// names are the ones `rdm-extkit`'s `CallerSource` takes from a client of a
    /// server; the git adapter alone refuses only the dash.
    InvalidRevisionInput(String),
    /// A write was refused before it was staged: a rule the write is subject
    /// to (an extension subscribed to `pre-write`, or a host delivering an
    /// event, which accepts no writes) said no. Nothing was staged.
    WriteRefused {
        /// The store-relative path that was to be written or deleted.
        path: String,
        /// Why it was refused.
        reason: String,
    },
    /// Another process has held the plan repo for as long as this one waits
    /// for it, so a flush, a commit or a discard was refused before it
    /// changed anything. What was staged stays staged, and the same request
    /// can be made again.
    PlanRepoBusy {
        /// How long this process waited, in seconds.
        waited_secs: u64,
    },
    /// A fetch, a pull or a push of a remote did not happen, or did not
    /// finish. The payload says why, and the message is its message.
    Sync(SyncError),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Io(e) => write!(f, "I/O error: {e}"),
            Error::InvalidPath(msg) => write!(f, "invalid path: {msg}"),
            Error::Git(msg) => write!(f, "git error: {msg}"),
            Error::BodyAtRevisionMissing { path, sha } => {
                write!(f, "path '{path}' is not present at revision {sha}")
            }
            Error::RevisionUnknown { sha } => {
                write!(f, "revision '{sha}' is not known to the store")
            }
            Error::HistoryUnavailable => {
                write!(
                    f,
                    "the store has no history available (unborn HEAD or backend without revision support)"
                )
            }
            Error::StaleWrite { item, path } => {
                write!(
                    f,
                    "refusing to write {item}: it changed on disk after this command read it \
                     (another session wrote it concurrently). Nothing was written — re-run the \
                     command so your change applies on top of the current content. Path: {path}"
                )
            }
            Error::ChangesetPathOverwritten { item, path } => {
                write!(
                    f,
                    "refusing to commit {item}: another session overwrote it after this changeset \
                     wrote it, so committing would land their content under your message. Nothing \
                     was committed — re-running the command that produced your change will fold in \
                     whatever content is on disk now (which may be that other session's \
                     already-landed edit) before committing under your message; re-read the item \
                     first if that is not what you want. Path: {path}"
                )
            }
            Error::ChangesetDeletePathRecreated { item, path } => {
                write!(
                    f,
                    "refusing to commit the deletion of {item}: it is present on disk again, so \
                     another session recreated it after this changeset deleted it — committing \
                     would destroy their content. Nothing was committed — re-read the item (it \
                     exists again) and re-run your delete if it is still right, then commit. \
                     Path: {path}"
                )
            }
            Error::FrontmatterParse(e) => {
                if e.document().is_some() {
                    write!(f, "failed to parse frontmatter in {e}")
                } else {
                    write!(f, "failed to parse frontmatter: {e}")
                }
            }
            Error::FrontmatterMissing => {
                write!(f, "document is missing frontmatter delimiters (---)")
            }
            Error::InvalidTag(tag) => {
                write!(f, "invalid tag '{tag}': a tag cannot be empty")
            }
            Error::ViewRefused(e) => e.fmt(f),
            Error::InvalidRevisionInput(value) if value.starts_with('-') => write!(
                f,
                "invalid change revision {value:?}: a revision must not start with '-'"
            ),
            Error::InvalidRevisionInput(value) => write!(
                f,
                "invalid change revision {value:?}: write a branch, a tag, HEAD or a commit ID, \
                 with ~<n> or ^<n> after it to go back from there; a server takes no other form"
            ),
            Error::WriteRefused { path, reason } => write!(
                f,
                "refused to write {path} before it was staged: {reason}. Nothing was staged — \
                 address the refusal and re-run the command"
            ),
            Error::PlanRepoBusy { waited_secs } => write!(
                f,
                "the plan repo is busy: another rdm process has held it for {waited_secs} s. \
                 The write, commit or discard that waited for it was refused and changed nothing \
                 — try it again once that process is done"
            ),
            Error::Sync(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Io(e) => Some(e),
            // `Display` already writes the whole of a frontmatter error, of
            // a view check's refusal and of a sync error, so handing one of
            // these payloads on as a source would make a chain print it
            // twice.
            _ => None,
        }
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}

impl From<SyncError> for Error {
    fn from(e: SyncError) -> Self {
        Error::Sync(e)
    }
}

impl From<ViewError> for Error {
    fn from(e: ViewError) -> Self {
        Error::ViewRefused(e)
    }
}

/// A convenient `Result` type for the kernel.
pub type Result<T> = std::result::Result<T, Error>;

#[cfg(test)]
mod tests {
    use super::*;

    /// A flush, a commit and a discard are all refused with it, and a commit
    /// can follow a write that landed: it answers for the refused step, not
    /// for the command that took it.
    #[test]
    fn a_busy_plan_repo_answers_only_for_the_step_it_refused() {
        let text = Error::PlanRepoBusy { waited_secs: 30 }.to_string();
        assert!(text.starts_with("the plan repo is busy"), "{text}");
        assert!(text.contains("30 s"), "{text}");
        let refused = "The write, commit or discard that waited for it was refused";
        assert!(text.contains(refused), "{text}");
        assert!(text.contains("changed nothing"), "{text}");
        for of_the_command in ["Nothing was written", "re-run the command"] {
            assert!(!text.contains(of_the_command), "{text}");
        }
    }

    #[test]
    fn a_refused_revision_says_what_to_write_in_its_place() {
        let option = Error::InvalidRevisionInput("--all".to_string()).to_string();
        assert_eq!(
            option,
            "invalid change revision \"--all\": a revision must not start with '-'"
        );
        let search = Error::InvalidRevisionInput("main^{/x}".to_string()).to_string();
        assert_eq!(
            search,
            "invalid change revision \"main^{/x}\": write a branch, a tag, HEAD or a commit ID, \
             with ~<n> or ^<n> after it to go back from there; a server takes no other form"
        );
    }

    /// A remote may take a push and its program still be busy when git is
    /// stopped. A fetch and a merge change nothing there.
    #[test]
    fn a_step_that_was_stopped_says_what_may_have_happened_and_what_to_do() {
        let remote = || "origin".to_string();
        for step in [SyncStep::Fetch, SyncStep::Push, SyncStep::Merge] {
            let timed_out = SyncError::TimedOut {
                step,
                remote: remote(),
                limit_secs: 45,
            };
            let ending = SyncError::Stopped {
                step,
                remote: remote(),
            };
            for (stopped, by_the_limit) in [(timed_out, true), (ending, false)] {
                let text = stopped.to_string();
                assert!(text.contains("was stopped"), "{text}");
                let pushed = step == SyncStep::Push;
                for part in ["may already have the commits", "a fetch shows"] {
                    assert_eq!(text.contains(part), pushed, "{text}");
                }
                assert!(text.contains("again"), "{text}");
                for part in ["limit of 45 s", "--sync-timeout"] {
                    assert_eq!(text.contains(part), by_the_limit, "{text}");
                }
            }
        }
    }
}
