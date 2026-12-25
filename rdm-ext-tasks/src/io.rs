//! The task kind's readers and writer: a task file read as, and written
//! from, its typed view ([`Task`]).

use rdm_core::document::Document;
use rdm_core::error::Error as CoreError;
use rdm_core::io::{parse_stored, parse_stored_at};
use rdm_core::vocabulary::ACTIVE;
use rdm_core::vocabulary::TASK;
use rdm_kernel::store::{Store, VersionedStore};

use crate::model::Task;
use crate::{Error, Result};

/// Loads and parses a task document from the store.
///
/// # Errors
///
/// Returns [`Error::TaskNotFound`] if the task file does not exist,
/// [`CoreError::Io`] on read failure, or
/// [`CoreError::FrontmatterMissing`]/[`CoreError::FrontmatterParse`] if the
/// YAML is invalid.
pub fn load_task(store: &impl Store, project: &str, task_slug: &str) -> Result<Document<Task>> {
    let path = crate::kind::task_path(project, task_slug);
    if !store.exists(&path) {
        return Err(Error::TaskNotFound(task_slug.to_string()));
    }
    let content = store.read(&path)?;
    Ok(parse_stored(&path, &content)?)
}

/// Lists all tasks for a project, sorted by slug: the task kind's typed
/// view, with no filter. The tasks extension filters it
/// ([`filter_tasks`](crate::ops::filter_tasks)).
///
/// Returns `(slug, Document<Task>)` tuples. Returns an empty vec if the
/// tasks directory doesn't exist.
///
/// # Errors
///
/// Returns [`CoreError::Io`] if the directory cannot be read, or
/// [`CoreError::FrontmatterMissing`]/[`CoreError::FrontmatterParse`] if a
/// task file has invalid frontmatter.
pub fn list_tasks(store: &impl Store, project: &str) -> Result<Vec<(String, Document<Task>)>> {
    if !store.exists(&rdm_core::paths::project_md_path(project)) {
        return Err(CoreError::ProjectNotFound(project.to_string()).into());
    }
    let mut tasks: Vec<(String, Document<Task>)> = Vec::new();
    for found in
        crate::kind::registry().enumerate(store, TASK, Some(ACTIVE), &[("project", project)])?
    {
        let slug = found.at.id().to_string();
        let doc = load_task(store, project, &slug)?;
        tasks.push((slug, doc));
    }
    tasks.sort_by(|(a, _), (b, _)| a.cmp(b));
    Ok(tasks)
}

/// Loads a task document with its body read at a specific git revision.
///
/// Metadata reflects the current state; only the body is replaced with the
/// version from `sha`.
///
/// # Errors
///
/// Returns [`Error::TaskNotFound`] if the task does not currently exist,
/// [`CoreError::RevisionUnknown`] if `sha` is not a known revision,
/// [`CoreError::BodyAtRevisionMissing`] if `sha` exists but the task file is
/// not present at that revision, [`CoreError::HistoryUnavailable`] if the
/// backend cannot serve history, or
/// [`CoreError::FrontmatterMissing`]/[`CoreError::FrontmatterParse`] if the
/// historical content fails to parse.
pub fn load_task_at(
    store: &impl VersionedStore,
    project: &str,
    task_slug: &str,
    sha: &str,
) -> Result<Document<Task>> {
    let mut doc = load_task(store, project, task_slug)?;
    let path = crate::kind::task_path(project, task_slug);
    let historical = store.fetch_body_at(&path, sha)?;
    doc.body = parse_stored_at::<Task>(&path, sha, &historical)?.body;
    Ok(doc)
}

/// Writes a task document to the store.
///
/// # Errors
///
/// Returns [`CoreError::Io`] if writing fails, or
/// [`CoreError::FrontmatterParse`] if the frontmatter cannot be serialized.
pub fn write_task(
    store: &mut impl Store,
    project: &str,
    task_slug: &str,
    doc: &Document<Task>,
) -> Result<()> {
    let path = crate::kind::task_path(project, task_slug);
    let content = doc.render()?;
    store.write(&path, content)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::TaskStatus;
    use rdm_kernel::store::MemoryStore;

    fn seed_task(store: &mut MemoryStore, body: &str) {
        let doc = Document {
            frontmatter: Task {
                project: "test".to_string(),
                title: "Fix".to_string(),
                status: TaskStatus::Open,
                priority: rdm_core::model::Priority::Medium,
                created: jiff::civil::date(2026, 5, 1),
                tags: None,
                fingerprints: None,
                completed: None,
                commit: None,
                review_sha: None,
                review_branch: None,
                started_head: None,
                close_reason: None,
                gate_override: None,
            },
            body: body.to_string(),
            unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
        };
        write_task(store, "test", "fix", &doc).unwrap();
    }

    #[test]
    fn write_and_load_task_round_trip() {
        let mut store = MemoryStore::new();
        let doc = Document {
            frontmatter: Task {
                project: "test".to_string(),
                title: "Fix bug".to_string(),
                status: TaskStatus::Open,
                priority: rdm_core::model::Priority::Medium,
                created: jiff::ZonedDateTime::now().date(),
                tags: None,
                fingerprints: None,
                completed: None,
                commit: None,
                review_sha: None,
                review_branch: None,
                started_head: None,
                close_reason: None,
                gate_override: None,
            },
            body: "Task body.".to_string(),
            unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
        };
        write_task(&mut store, "test", "fix-bug", &doc).unwrap();
        let loaded = load_task(&store, "test", "fix-bug").unwrap();
        assert_eq!(loaded.frontmatter.title, "Fix bug");
        assert_eq!(loaded.body, "Task body.\n");
    }

    #[test]
    fn load_task_not_found() {
        let store = MemoryStore::new();
        assert!(matches!(
            load_task(&store, "test", "nonexistent"),
            Err(Error::TaskNotFound(_))
        ));
    }

    #[test]
    fn load_task_at_returns_historical_body() {
        let mut store = MemoryStore::new();
        seed_task(&mut store, "v1-task");
        store.commit().unwrap();
        let old = store.head_sha().unwrap();
        seed_task(&mut store, "v2-task");
        store.commit().unwrap();
        let loaded = load_task_at(&store, "test", "fix", &old).unwrap();
        assert_eq!(loaded.body, "v1-task\n");
    }

    #[test]
    fn load_task_at_revision_unknown() {
        let mut store = MemoryStore::new();
        seed_task(&mut store, "body");
        store.commit().unwrap();
        let err = load_task_at(&store, "test", "fix", "mem-nope").unwrap_err();
        assert!(matches!(
            err,
            Error::Core(CoreError::RevisionUnknown { .. })
        ));
    }

    #[test]
    fn load_task_at_missing_at_revision() {
        let mut store = MemoryStore::new();
        store.commit().unwrap();
        let pre = store.head_sha().unwrap();
        seed_task(&mut store, "body");
        store.commit().unwrap();
        let err = load_task_at(&store, "test", "fix", &pre).unwrap_err();
        assert!(matches!(
            err,
            Error::Core(CoreError::BodyAtRevisionMissing { .. })
        ));
    }

    const PREVIOUS_TASK: &str = "\
---
project: rdm
title: 'Split the\u{2028}  parser'
status: wont-fix
priority: high
created: 2026-03-14
tags:
- parser
close_reason: |
  Superseded by the roadmap.
---

The task.
";

    /// What [`PREVIOUS_TASK`] is read to. Two readings are inherited and
    /// differ from what was written: the U+2028 in the title is a line
    /// break, which a quoted scalar folds to a space, and `close_reason`,
    /// the last value of the frontmatter, has lost its final line break.
    fn previous_task() -> Document<Task> {
        Document {
            frontmatter: Task {
                project: "rdm".to_string(),
                title: "Split the parser".to_string(),
                status: TaskStatus::WontFix,
                priority: rdm_core::model::Priority::High,
                created: "2026-03-14".parse().unwrap(),
                tags: Some(vec!["parser".to_string()]),
                fingerprints: None,
                completed: None,
                commit: None,
                review_sha: None,
                review_branch: None,
                started_head: None,
                close_reason: Some("Superseded by the roadmap.".to_string()),
                gate_override: None,
            },
            body: "The task.\n".to_string(),
            unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
        }
    }

    /// Stores [`PREVIOUS_TASK`], a file the previous writer wrote, and
    /// asserts that it is read to [`previous_task`], that writing what was
    /// read and reading it again gives the same document, and that writing
    /// that a second time leaves the stored bytes as the first write left
    /// them. The file holds single quotes, which the first write, and only
    /// the first, reformats.
    #[test]
    fn a_file_the_previous_writer_wrote_keeps_its_document_through_a_rewrite() {
        let path = crate::kind::task_path("rdm", "split-the-parser");
        let mut store = MemoryStore::new();
        store.write(&path, PREVIOUS_TASK.to_string()).unwrap();

        let loaded = load_task(&store, "rdm", "split-the-parser").unwrap();
        assert_eq!(loaded, previous_task(), "as the previous writer left it");

        write_task(&mut store, "rdm", "split-the-parser", &loaded).unwrap();
        let first = store.read(&path).unwrap();
        let reloaded = load_task(&store, "rdm", "split-the-parser").unwrap();
        assert_eq!(reloaded, previous_task(), "once rewritten\n{first}");
        assert_ne!(first, PREVIOUS_TASK, "rewritten as it was");

        write_task(&mut store, "rdm", "split-the-parser", &reloaded).unwrap();
        assert_eq!(store.read(&path).unwrap(), first, "written a second time");
    }
}
