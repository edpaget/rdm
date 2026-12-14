//! The task JSON the tasks extension answers in beyond the command output:
//! the record `task.get` and `task.records` return to other extensions.

use rdm_core::document::Document;
use rdm_core::json::TaskJson;
use rdm_core::model::Task;
use serde::Serialize;

/// One task as another extension reads it (`task.get`, `task.records`):
/// what `task show --format json` prints of the task itself — without the
/// plans implementing it — plus the review stamp, when one is set.
#[derive(Debug, Clone, Serialize)]
pub struct TaskRecordJson {
    /// The task as `task show --format json` prints it, with no plans.
    #[serde(flatten)]
    pub task: TaskJson,
    /// The source HEAD stamped when the task entered `needs-review`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub review_sha: Option<String>,
    /// The branch stamped when the task entered `needs-review`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub review_branch: Option<String>,
}

/// The record of task `slug`.
#[must_use]
pub fn task_record_to_json(slug: &str, doc: &Document<Task>) -> TaskRecordJson {
    TaskRecordJson {
        task: rdm_core::json::task_to_json(slug, doc, None),
        review_sha: doc.frontmatter.review_sha.clone(),
        review_branch: doc.frontmatter.review_branch.clone(),
    }
}
