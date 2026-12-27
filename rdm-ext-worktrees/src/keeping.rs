//! Keeping the commits of a submitted change review: a ref in the source
//! repository, so that they can be read when no branch leads to them any
//! more.

use std::path::Path;

use rdm_core::model::ReviewTarget;
use rdm_core::vocabulary::REVIEW;
use rdm_host::{Event, ExtensionError, Host, RepoRole};
use rdm_kernel::frontmatter::from_frontmatter;
use rdm_kernel::kind::DocRef;
use serde::Deserialize;

/// The ref that keeps the commits of `review`.
fn reference(review: &str) -> String {
    format!("refs/rdm/reviews/{review}")
}

/// What is read of a review.
#[derive(Deserialize)]
struct Reviewed {
    target: ReviewTarget,
}

/// Keeps the commits of each change review that `event`, a `post-write` of
/// reviews, submitted, whatever its verdict. The base needs no ref of its
/// own, since the head leads to it.
///
/// # Errors
///
/// An `internal` error naming each review whose commits are not kept, with
/// why and how to make up for it.
// docs/specs/review/change-reviews.md#kept-commits
pub(crate) fn keep_submitted(event: &Event, host: &mut dyn Host) -> Result<(), ExtensionError> {
    let mut failures = Vec::new();
    for change in &event.changes {
        let submitted = change
            .delta
            .as_ref()
            .is_some_and(|delta| delta.changed_fields.iter().any(|f| f == "submitted"));
        let Some(project) = change.project.as_deref().filter(|_| submitted) else {
            continue;
        };
        let id = &change.id;
        let (why, commit) = match reviewed_head(host, project, id) {
            Ok(None) => continue,
            Ok(Some(head)) => match keep(host, id, &head) {
                Ok(()) => continue,
                Err(why) => (why, head),
            },
            Err(why) => (why, "<the commit that was reviewed>".to_string()),
        };
        failures.push(format!(
            "the commits of review {id} are not kept: {why} — run `git update-ref {} {commit}` \
             in the source repository to keep them",
            reference(id)
        ));
    }
    if failures.is_empty() {
        return Ok(());
    }
    Err(crate::extension::KIT.internal("commits-not-kept", failures.join("; ")))
}

/// The head of the change that `review` is about; `None` when it is about a
/// document, or is not there any more. It reads no other review, whose file
/// may be damaged.
fn reviewed_head(host: &dyn Host, project: &str, review: &str) -> Result<Option<String>, String> {
    let doc = host
        .get(project, &DocRef::new(REVIEW, review), None)
        .map_err(|err| err.to_string())?;
    let Some(doc) = doc else {
        return Ok(None);
    };
    let target = doc.entry("target").unwrap_or_default();
    let read: Reviewed = from_frontmatter(target).map_err(|err| err.to_string())?;
    Ok(match read.target {
        ReviewTarget::Change { head, .. } => Some(head),
        ReviewTarget::Item(_) => None,
    })
}

/// Makes the ref for `head`, or says why it cannot.
fn keep(host: &dyn Host, review: &str, head: &str) -> Result<(), String> {
    match host.repo_location(RepoRole::Source) {
        Some(Ok(location)) if location.git_checkout => {
            let repo = Path::new(&location.path);
            rdm_git::keep_commit(repo, &reference(review), head).map_err(|err| err.to_string())
        }
        Some(Ok(location)) => Err(format!("{} is not a git checkout", location.path)),
        Some(Err(why)) => Err(why),
        None => Err("no source repository is attached to this call".to_string()),
    }
}
