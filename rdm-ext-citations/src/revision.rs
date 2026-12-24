//! [`resolve`]: the commit of the source repository that a caller names
//! (docs/rest-api.md#the-tour-of-a-change).

use rdm_kernel::source::{ChangeSource, SourceRepo};

use crate::error::{Error, Result};

/// The commit `rev` names in `source`, or its `HEAD`; `input` is what names
/// `rev`.
///
/// One in no branch's or tag's history, nor `HEAD`'s, is refused. A stash
/// holds work nobody committed, and an operation cannot tell a caller at the
/// repository's own machine from one that only reaches `rdm serve`.
pub(crate) fn resolve(
    source: &impl ChangeSource,
    rev: Option<&str>,
    input: &'static str,
) -> Result<String> {
    let named = rev.unwrap_or("HEAD");
    let commit = source
        .rev_parse(named)?
        .ok_or_else(|| Error::RevisionMissing {
            rev: named.to_string(),
            location: location(source),
            input,
        })?;
    if rev.is_some() && !source.is_reachable(&commit)? {
        return Err(Error::RevisionUnreachable {
            rev: named.to_string(),
            location: location(source),
            input,
        });
    }
    Ok(commit)
}

/// Where `source` is, for a reader.
pub(crate) fn location(source: &impl SourceRepo) -> String {
    source
        .location()
        .unwrap_or_else(|| "the source repository".to_string())
}
