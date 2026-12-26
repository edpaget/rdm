//! The source repository an operation reads, and which of its revisions it
//! reads for whom (docs/specs/server/source-revisions.md#what-a-client-may-name).
//!
//! A repository also holds commits that no branch or tag leads to: stashes,
//! and what a rebase or a deleted branch left behind. For a caller other than
//! the user of this machine ([`is_remote`]), those do not exist: a revision
//! that starts from one is answered exactly as one that names nothing.
//! [`CallerSource`] is the repository with that rule applied, whoever wrote the
//! revision down: the call, a document or the project's configuration.
//!
//! For the user of this machine it is the plain repository. An operation that
//! does not read such commits for them either calls [`resolve`], which says
//! that the commit is there but nothing leads to it.
//!
//! Refusals are a [`RevisionError`], which
//! [`Kit::revision`](crate::Kit::revision) reports.

use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt;

use rdm_host::adapter::ACCESS_CONTEXT;
use rdm_host::{Host, HostChangeSource, RepoFacet, RepoRole};
use rdm_kernel::source::{ChangeSource, SourceEntry, SourceHistory, SourceListing, SourceRepo};

/// Why a revision of the source repository is not read.
#[derive(Debug)]
pub enum RevisionError {
    /// The repository could not be asked, or refuses `rev` as an expression.
    Source(rdm_kernel::Error),
    /// The repository does not hold it, or, for a caller other than the user of
    /// this machine, nothing leads to it.
    Missing {
        /// The revision as given.
        rev: String,
        /// The repository looked in.
        location: String,
        /// The input that names it.
        input: &'static str,
    },
    /// No branch, remote-tracking branch or tag leads to it, nor `HEAD`. Only
    /// the user of this machine is told so.
    Unreachable {
        /// The revision as given.
        rev: String,
        /// The repository it is in.
        location: String,
        /// The input that names it.
        input: &'static str,
    },
}

impl fmt::Display for RevisionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RevisionError::Source(err) => fmt::Display::fmt(err, f),
            RevisionError::Missing {
                rev,
                location,
                input,
            } => write!(
                f,
                "the revision `{rev}` is not in {location} — fetch it, or name another with \
                 `{input}`"
            ),
            RevisionError::Unreachable {
                rev,
                location,
                input,
            } => write!(
                f,
                "the revision `{rev}` is in {location} but on no branch, remote-tracking branch \
                 or tag, so what it holds is not shown — create a branch at it, or name another \
                 with `{input}`"
            ),
        }
    }
}

impl std::error::Error for RevisionError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            // Transparent, as `Display` is: a chain prints it once.
            RevisionError::Source(err) => std::error::Error::source(err),
            RevisionError::Missing { .. } | RevisionError::Unreachable { .. } => None,
        }
    }
}

impl From<rdm_kernel::Error> for RevisionError {
    fn from(err: rdm_kernel::Error) -> Self {
        RevisionError::Source(err)
    }
}

/// The project's source repository as `host` attaches it, for the caller of its
/// call.
///
/// # Errors
///
/// Why there is none to read: the reason the host recorded, or that the
/// recorded place is not a git checkout, or that nothing is attached. It is
/// worded to follow a colon, so each extension refuses in its own words.
pub fn attached(host: &dyn Host) -> Result<CallerSource<'_>, String> {
    if host.repo_attached(RepoRole::Source, RepoFacet::Changes) {
        return Ok(CallerSource::new(host));
    }
    Err(match host.repo_location(RepoRole::Source) {
        Some(Err(reason)) => reason,
        Some(Ok(location)) => format!("{} is not a git checkout", location.path),
        None => "no source repository is attached to this call".to_string(),
    })
}

/// The commit `rev` names in `source`, or its `HEAD`; `input` is what names
/// `rev`.
///
/// One in no branch's or tag's history, nor `HEAD`'s, is refused, whoever
/// asks: a stash holds work nobody committed. In a [`CallerSource`] that
/// answers somebody else it is [`RevisionError::Missing`], as the source does
/// not tell. An operation that has to read one at the command line asks the
/// [`CallerSource`] itself.
///
/// An extension that calls this has to require host API `^0.1.15`, the first
/// that says what is reachable.
///
/// # Errors
///
/// [`RevisionError::Missing`] when `source` does not hold the revision,
/// [`RevisionError::Unreachable`] when nothing leads to the one `rev` names,
/// and [`RevisionError::Source`] when `source` cannot say, or refuses the
/// expression `rev` is.
pub fn resolve(
    source: &impl ChangeSource,
    rev: Option<&str>,
    input: &'static str,
) -> Result<String, RevisionError> {
    let named = rev.unwrap_or("HEAD");
    let commit = source
        .rev_parse(named)?
        .ok_or_else(|| RevisionError::Missing {
            rev: named.to_string(),
            location: location(source),
            input,
        })?;
    if rev.is_some() && !source.is_reachable(&commit)? {
        return Err(RevisionError::Unreachable {
            rev: named.to_string(),
            location: location(source),
            input,
        });
    }
    Ok(commit)
}

/// Where `source` is, for a reader.
#[must_use]
pub fn location(source: &impl SourceRepo) -> String {
    source
        .location()
        .unwrap_or_else(|| "the source repository".to_string())
}

/// Whether the call answers somebody other than the user of this machine.
///
/// Its context tells: an adapter that serves others sets [`ACCESS_CONTEXT`] on
/// every call.
// docs/specs/extensions/call-context.md#calls-for-somebody-else
// That the entry is there is the signal, whatever it holds, so a malformed one
// counts too. The host cannot tell an adapter that forgot it from one that has
// no caller but this machine's user: the command line, `rdm op call` and a
// library that calls the host directly set nothing, and holding back without
// the entry would break them.
//
// docs/standards/threat-model.md#trust-1--plan-repo-writers-are-trusted
// A client of `rdm serve` is a network client here, even one that may write
// through it, and not one of the plan-repo writers that section trusts. So a
// revision it could have written into a document is no more trusted than one it
// names in the call.
#[must_use]
pub fn is_remote(host: &dyn Host) -> bool {
    host.context().get(ACCESS_CONTEXT).is_some()
}

/// The project's source repository as the caller may name revisions in it.
///
/// For the user of this machine it is the repository itself. For anybody else
/// ([`is_remote`]), only commits that a branch, a remote-tracking branch, a tag
/// or `HEAD` leads to are in it, and each method treats another commit as it
/// treats one that is not there:
///
/// - A revision is a name or a commit ID, long or short, followed by nothing
///   but `~`, `^` and digits. Any other expression is
///   [`rdm_kernel::Error::InvalidRevisionInput`], before the repository is
///   asked.
/// - The name or the ID is resolved first, and only from a commit that
///   something leads to are the steps after it walked.
///
/// Both are needed. git resolves `stash^{/text}` and `:/text` by what commit
/// messages say, and answers `stash~1` with a commit of a branch: whatever is
/// done with a result, whether there is one, and which, tells what the hidden
/// commit holds. The steps from a commit that something leads to only reach
/// others like it, so what is answered after the start was found depends on
/// nothing hidden.
///
/// What a revision resolves to is kept for the life of the value.
///
/// An extension that uses it has to require host API `^0.1.15`, the first that
/// says what is reachable, and `^0.1.16` if it asks for a history.
pub struct CallerSource<'a> {
    source: HostChangeSource<'a>,
    remote: bool,
    /// What each revision asked about resolved to.
    commits: RefCell<HashMap<String, Option<String>>>,
}

impl<'a> CallerSource<'a> {
    /// The source repository `host` attaches, for the caller of its call. With
    /// none attached, each method fails as [`HostChangeSource`]'s does.
    #[must_use]
    pub fn new(host: &'a dyn Host) -> CallerSource<'a> {
        CallerSource {
            source: HostChangeSource::new(host, RepoRole::Source),
            remote: is_remote(host),
            commits: RefCell::default(),
        }
    }

    /// The commit a remote caller's `rev` names, or `None` when there is none
    /// that something leads to.
    // docs/specs/server/source-revisions.md#what-a-client-may-name
    // The two steps of the rule: what the text may be, then where it starts.
    // Why the start was not found is not kept, so that no caller can tell.
    fn commit(&self, rev: &str) -> rdm_kernel::Result<Option<String>> {
        let (start, steps) = rev.split_at(rev.find(['~', '^']).unwrap_or(rev.len()));
        let stepwise = |c: char| matches!(c, '~' | '^') || c.is_ascii_digit();
        if start.is_empty()
            || [":", "..", "@{"].iter().any(|part| start.contains(part))
            || !steps.chars().all(stepwise)
        {
            return Err(rdm_kernel::Error::InvalidRevisionInput(rev.to_string()));
        }
        let from = self.kept(start, || {
            let commit = self.source.rev_parse(start)?;
            Ok(match commit {
                Some(commit) if self.source.is_reachable(&commit)? => Some(commit),
                _ => None,
            })
        })?;
        match from {
            Some(from) if !steps.is_empty() => {
                self.kept(rev, || self.source.rev_parse(&format!("{from}{steps}")))
            }
            from => Ok(from),
        }
    }

    /// What `rev` was found to resolve to, else what `find` answers. A commit
    /// it finds is one that something leads to, so its ID is answered too.
    fn kept(
        &self,
        rev: &str,
        find: impl FnOnce() -> rdm_kernel::Result<Option<String>>,
    ) -> rdm_kernel::Result<Option<String>> {
        if let Some(kept) = self.commits.borrow().get(rev) {
            return Ok(kept.clone());
        }
        let found = find()?;
        let mut commits = self.commits.borrow_mut();
        if let Some(commit) = &found {
            commits.insert(commit.clone(), found.clone());
        }
        commits.insert(rev.to_string(), found.clone());
        Ok(found)
    }

    /// The commits a remote caller's `a` and `b` name, when both are there.
    fn both(&self, a: &str, b: &str) -> rdm_kernel::Result<Option<(String, String)>> {
        let (a, b) = (self.commit(a)?, self.commit(b)?);
        Ok(a.zip(b))
    }
}

impl SourceRepo for CallerSource<'_> {
    fn rev_parse(&self, rev: &str) -> rdm_kernel::Result<Option<String>> {
        if !self.remote {
            return self.source.rev_parse(rev);
        }
        self.commit(rev)
    }

    fn read_at(&self, rev: &str, path: &str) -> rdm_kernel::Result<SourceEntry> {
        if !self.remote {
            return self.source.read_at(rev, path);
        }
        match self.commit(rev)? {
            Some(commit) => self.source.read_at(&commit, path),
            None => Ok(SourceEntry::RevMissing),
        }
    }

    fn list_at(&self, rev: &str, dir: &str) -> rdm_kernel::Result<SourceListing> {
        if !self.remote {
            return self.source.list_at(rev, dir);
        }
        match self.commit(rev)? {
            Some(commit) => self.source.list_at(&commit, dir),
            None => Ok(SourceListing::RevMissing),
        }
    }

    /// As the repository answers: `id` comes from a listing, and so from a
    /// commit that was allowed.
    fn read_object(&self, id: &str) -> rdm_kernel::Result<Option<Vec<u8>>> {
        self.source.read_object(id)
    }

    fn unified_diff(
        &self,
        base: &str,
        head: &str,
        path: &str,
    ) -> rdm_kernel::Result<Option<String>> {
        if !self.remote {
            return self.source.unified_diff(base, head, path);
        }
        match self.both(base, head)? {
            Some((base, head)) => self.source.unified_diff(&base, &head, path),
            None => Ok(None),
        }
    }

    // docs/specs/extensions/repository-requests.md#revisions-that-a-request-names
    // Whatever a commit that something leads to was made on, something leads to
    // as well, so only the start is checked.
    fn history_at(&self, rev: &str, days: u32) -> rdm_kernel::Result<SourceHistory> {
        if !self.remote {
            return self.source.history_at(rev, days);
        }
        match self.commit(rev)? {
            Some(commit) => self.source.history_at(&commit, days),
            None => Ok(SourceHistory::RevMissing),
        }
    }

    /// For a remote caller, what of the repository is searched for a revision:
    /// a message that one is not there is then true of a hidden commit too.
    fn location(&self) -> Option<String> {
        let location = self.source.location()?;
        Some(if self.remote {
            format!("the history of the branches, tags and HEAD of {location}")
        } else {
            location
        })
    }
}

impl ChangeSource for CallerSource<'_> {
    fn merge_base(&self, a: &str, b: &str) -> rdm_kernel::Result<Option<String>> {
        if !self.remote {
            return self.source.merge_base(a, b);
        }
        match self.both(a, b)? {
            Some((a, b)) => self.source.merge_base(&a, &b),
            None => Ok(None),
        }
    }

    fn current_branch(&self) -> rdm_kernel::Result<Option<String>> {
        self.source.current_branch()
    }

    fn is_reachable(&self, commit: &str) -> rdm_kernel::Result<bool> {
        if !self.remote {
            return self.source.is_reachable(commit);
        }
        Ok(self.commit(commit)?.is_some())
    }
}

/// Refuses `rev`, which `input` names, when the call answers somebody other
/// than the user of this machine and `rev` names no commit that something leads
/// to.
///
/// For an operation that has to read any commit at the command line, and reads
/// or records one that it does not resolve through a [`CallerSource`]. It asks
/// this before it does either. A call for the user of this machine passes, and
/// so does one with no source repository attached, which the operation words
/// itself.
///
/// Pass `rev` as it was written, since the refusal repeats it.
///
/// An extension that calls this has to require host API `^0.1.15`, the first
/// that says what is reachable.
///
/// # Errors
///
/// [`RevisionError::Missing`] when `rev` is not there or nothing leads to it,
/// which it does not tell apart, and [`RevisionError::Source`] when `rev` is an
/// expression a [`CallerSource`] refuses or the repository cannot say.
pub fn refuse_unreachable(
    host: &dyn Host,
    rev: &str,
    input: &'static str,
) -> Result<(), RevisionError> {
    if !is_remote(host) {
        return Ok(());
    }
    match attached(host) {
        Ok(source) => resolve(&source, Some(rev), input).map(|_| ()),
        Err(_) => Ok(()),
    }
}
