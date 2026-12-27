//! Keeping the commits of a submitted change review: a ref in the source
//! repository, so that they can be read when no branch leads to them any
//! more.

use std::path::Path;

use rdm_core::model::ReviewTarget;
use rdm_host::{Event, ExtensionError, Host, HostStore, RepoRole};

use crate::items::PlanItems;

/// The ref that keeps the commits of `review`.
fn reference(review: &str) -> String {
    format!("refs/rdm/reviews/{review}")
}

/// Keeps the commits of each change review that `event`, a `post-write` of
/// reviews, submitted, whatever its verdict. The base needs no ref of its
/// own, since the head leads to it.
///
/// # Errors
///
/// An `internal` error naming each review whose commits are not kept, with
/// why and how to make up for it; or `review.records`' error, when the
/// reviews cannot be read.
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
        // One that was deleted is not among them.
        let reviews = PlanItems::new(HostStore::new(host)).reviews(project, false)?;
        let Some(review) = reviews.into_iter().find(|r| r.id == change.id) else {
            continue;
        };
        let ReviewTarget::Change { head, .. } = &review.target else {
            continue;
        };
        if let Err(why) = keep(host, &review.id, head) {
            let id = &review.id;
            failures.push(format!(
                "the commits of review {id} are not kept: {why} — run `git update-ref {} {head}` \
                 in the source repository to keep them",
                reference(id)
            ));
        }
    }
    if failures.is_empty() {
        return Ok(());
    }
    Err(crate::extension::KIT.internal("commits-not-kept", failures.join("; ")))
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
