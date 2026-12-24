//! The source repository an operation reads, and which of its revisions it
//! reads for whom (docs/rest-api.md#policy).
//!
//! A repository also holds commits that no branch or tag leads to: stashes,
//! and what a rebase or a deleted branch left behind. [`resolve`] refuses
//! those for every caller, and [`refuse_unreachable`] only for one that is
//! not the user of this machine, so that an operation the command line needs
//! on such a commit keeps working there. Both refuse with a
//! [`RevisionError`], which [`Kit::revision`](crate::Kit::revision) reports.

use std::fmt;

use rdm_host::adapter::ACCESS_CONTEXT;
use rdm_host::{Host, HostChangeSource, RepoFacet, RepoRole};
use rdm_kernel::source::{ChangeSource, SourceRepo};

/// Why a revision of the source repository is not read.
#[derive(Debug)]
pub enum RevisionError {
    /// The repository could not be asked.
    Source(rdm_kernel::Error),
    /// The repository does not hold it.
    Missing {
        /// The revision as given.
        rev: String,
        /// The repository looked in.
        location: String,
        /// The input that names it.
        input: &'static str,
    },
    /// No branch, remote-tracking branch or tag leads to it, nor `HEAD`.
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

/// The project's source repository as `host` attaches it.
///
/// # Errors
///
/// Why there is none to read: the reason the host recorded, or that the
/// recorded place is not a git checkout, or that nothing is attached. It is
/// worded to follow a colon, so each extension refuses in its own words.
pub fn attached(host: &dyn Host) -> Result<HostChangeSource<'_>, String> {
    if host.repo_attached(RepoRole::Source, RepoFacet::Changes) {
        return Ok(HostChangeSource::new(host, RepoRole::Source));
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
/// asks: a stash holds work nobody committed. An operation that has to read
/// one at the command line asks [`refuse_unreachable`] instead.
///
/// An extension that calls this has to require host API `^0.1.15`, the first
/// that says what is reachable.
///
/// # Errors
///
/// [`RevisionError::Missing`] when `source` does not hold the revision,
/// [`RevisionError::Unreachable`] when nothing leads to the one `rev` names,
/// and [`RevisionError::Source`] when `source` cannot say.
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

/// Refuses `rev`, which `input` names, when the call answers somebody other
/// than the user of this machine and nothing leads to it.
///
/// Whom the call answers is told by its context: an adapter that serves
/// others sets [`ACCESS_CONTEXT`] on every call, and one without the entry is
/// not checked. An operation asks this before it reads anything at `rev`, and
/// before it records it. A revision the source repository does not hold, and a
/// call with no such repository, pass: the operation words those itself.
///
/// Pass `rev` as the client wrote it. The refusal repeats it, so a resolved
/// commit would tell the client its ID.
///
/// An extension that calls this has to require host API `^0.1.15`, the first
/// that says what is reachable.
///
/// # Errors
///
/// [`RevisionError::Unreachable`] when no branch, remote-tracking branch or
/// tag leads to `rev`, nor `HEAD`, and [`RevisionError::Source`] when the
/// repository cannot say.
// docs/extension-host.md#the-call-context
// That the entry is there is the signal, whatever it holds, so a malformed one
// is checked too. The host cannot tell an adapter that forgot it from one that
// has no caller but this machine's user: the command line, `rdm op call` and a
// library that calls the host directly set nothing, and refusing without the
// entry would break them.
//
// docs/guidance/threat-model.md#trust-1--plan-repo-writers-are-trusted
// A client of `rdm serve` is a network client here, even one that may write
// through it, and not one of the plan-repo writers that section trusts.
pub fn refuse_unreachable(
    host: &dyn Host,
    rev: &str,
    input: &'static str,
) -> Result<(), RevisionError> {
    if host.context().get(ACCESS_CONTEXT).is_none() {
        return Ok(());
    }
    let Ok(source) = attached(host) else {
        return Ok(());
    };
    match resolve(&source, Some(rev), input) {
        Ok(_) | Err(RevisionError::Missing { .. }) => Ok(()),
        Err(err) => Err(err),
    }
}
