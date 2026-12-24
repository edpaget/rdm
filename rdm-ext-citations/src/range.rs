//! [`resolve`]: which two revisions a tour is of
//! (docs/tours.md#which-range-it-shows).

use rdm_extkit::source::attached;
use rdm_extkit::status::{default_branch, source_default_branch};
use rdm_host::{ExtensionError, Host, HostStore, RepoFacet, RepoRole};
use rdm_kernel::source::{ChangeSource, SourceRepo};
use serde::Deserialize;
use serde_json::json;

use crate::KIT;
use crate::error::{Error, Result};

/// What names a range. An item goes with neither revision.
#[derive(Debug, Default)]
pub(crate) struct Asked {
    pub(crate) base: Option<String>,
    pub(crate) head: Option<String>,
    /// A phase or a task.
    pub(crate) on: Option<String>,
}

/// Two revisions of the source repository.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Range {
    pub(crate) base: String,
    pub(crate) head: String,
    /// What a reader should know of it.
    #[serde(default, rename = "baseNote")]
    pub(crate) note: Option<String>,
}

/// The range `asked` names in the source repository of `project`.
pub(crate) fn resolve(
    host: &mut dyn Host,
    project: &str,
    asked: &Asked,
) -> std::result::Result<Range, ExtensionError> {
    let no_source = |reason| Error::NoSourceRepo { reason };
    attached(host).map_err(no_source)?;
    if let Some(item) = &asked.on {
        return reviewed(host, project, item);
    }
    let branch = {
        let store = HostStore::new(host);
        let configured = default_branch(KIT, &store, project)?;
        source_default_branch(&store, project, Some(&configured))
    };
    let source = attached(host).map_err(no_source)?;
    let head = asked.head.as_deref().unwrap_or("HEAD");
    Ok(between(&source, asked.base.as_deref(), head, &branch)?)
}

/// The range from `base`, else from where `head` left `branch`, to `head`.
fn between(
    source: &impl ChangeSource,
    base: Option<&str>,
    head: &str,
    branch: &str,
) -> Result<Range> {
    let named = |rev: &str, input| {
        source
            .rev_parse(rev)?
            .ok_or_else(|| Error::RevisionMissing {
                rev: rev.to_string(),
                location: location(source),
                input,
            })
    };
    let sha = named(head, "head")?;
    let Some(base) = base else {
        let base = source
            .merge_base(branch, &sha)?
            .ok_or_else(|| Error::NoCommonBase {
                head: head.to_string(),
                branch: branch.to_string(),
            })?;
        return Ok(Range {
            base,
            head: sha,
            note: None,
        });
    };
    let base = named(base, "base")?;
    let note = if base == sha {
        None
    } else {
        match source.merge_base(&base, &sha)? {
            Some(common) if common == base => None,
            Some(common) => Some(format!(
                "the head does not contain the base, so what only the base has is shown as \
                 deleted; both contain {common}, a base that leaves it out"
            )),
            None => Some(
                "the base and the head have no commit in common, so all that only the base has \
                 is shown as deleted"
                    .to_string(),
            ),
        }
    };
    Ok(Range {
        base,
        head: sha,
        note,
    })
}

/// Where `source` is, for a reader.
pub(crate) fn location(source: &impl SourceRepo) -> String {
    source
        .location()
        .unwrap_or_else(|| "the source repository".to_string())
}

/// The range `item` is reviewed at, as the extension that knows it says.
fn reviewed(
    host: &mut dyn Host,
    project: &str,
    item: &str,
) -> std::result::Result<Range, ExtensionError> {
    let none = |reason| {
        ExtensionError::from(Error::NoReviewSource {
            item: item.to_string(),
            reason,
        })
    };
    if !host.repo_attached(RepoRole::Source, RepoFacet::Worktrees) {
        return Err(none(
            "the worktrees of the source repository cannot be read here",
        ));
    }
    // An empty range is an empty tour, not a refusal.
    let input = json!({ "project": project, "on": item, "no_code": true });
    let source = host
        .call("review.source", input)
        .map_err(ExtensionError::from)
        .map_err(|err| {
            if rdm_extkit::items::is_unoffered(&err) {
                none("this rdm has no extension that knows it")
            } else {
                err
            }
        })?;
    KIT.input(source)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_review_source_is_read_with_or_without_its_note() {
        let read = |source| serde_json::from_value::<Range>(source).unwrap();
        let noted = read(json!({
            "item": "task/a", "base": "b", "head": "h", "baseNote": "merge-base with main"
        }));
        assert_eq!((noted.base.as_str(), noted.head.as_str()), ("b", "h"));
        assert_eq!(noted.note.as_deref(), Some("merge-base with main"));
        assert_eq!(read(json!({ "base": "b", "head": "h" })).note, None);
    }
}
