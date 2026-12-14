//! The task operations' behaviour over a [`MemoryStore`]: create, update
//! (with its transition stamping), promote, consolidate, close reasons and
//! merge. These moved here from `rdm-core`'s `tests/ops.rs` with the task
//! logic.

use chrono::NaiveDate;
use rdm_core::document::Document;
use rdm_core::error::Error as CoreError;
use rdm_core::model::*;
use rdm_core::store::{MemoryStore, Store};
use rdm_ext_tasks::Error;

// -- Task tests --

fn setup_with_project() -> MemoryStore {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "fbm", "FBM").unwrap();
    store
}
/// A [`Store`] wrapper that records every `write` path, so tests can assert the
/// number of writes a single op performs. Delegates all other behavior to an
/// inner [`MemoryStore`].
struct CountingStore {
    inner: MemoryStore,
    writes: Vec<String>,
}

impl CountingStore {
    fn new(inner: MemoryStore) -> Self {
        Self {
            inner,
            writes: Vec::new(),
        }
    }

    /// Number of `write` calls recorded for paths whose string contains
    /// `needle`.
    fn writes_matching(&self, needle: &str) -> usize {
        self.writes.iter().filter(|p| p.contains(needle)).count()
    }
}

impl Store for CountingStore {
    fn read(&self, path: &rdm_core::store::RelPath) -> rdm_core::kernel::Result<String> {
        self.inner.read(path)
    }

    fn exists(&self, path: &rdm_core::store::RelPath) -> bool {
        self.inner.exists(path)
    }

    fn list(
        &self,
        path: &rdm_core::store::RelPath,
    ) -> rdm_core::kernel::Result<Vec<rdm_core::store::DirEntry>> {
        self.inner.list(path)
    }

    fn write(
        &mut self,
        path: &rdm_core::store::RelPath,
        content: String,
    ) -> rdm_core::kernel::Result<()> {
        self.writes.push(path.as_str().to_string());
        self.inner.write(path, content)
    }

    fn delete(&mut self, path: &rdm_core::store::RelPath) -> rdm_core::kernel::Result<()> {
        self.inner.delete(path)
    }

    fn commit(&mut self) -> rdm_core::kernel::Result<()> {
        self.inner.commit()
    }

    fn discard(&mut self) {
        self.inner.discard();
    }
}

#[test]
fn create_task_success() {
    let mut store = setup_with_project();
    let doc = rdm_ext_tasks::ops::create_task(
        &mut store,
        rdm_ext_tasks::ops::CreateTask {
            project: "fbm",
            slug: "fix-bug",
            title: "Fix the bug",
            priority: Priority::High,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(doc.frontmatter.title, "Fix the bug");
    assert_eq!(doc.frontmatter.status, TaskStatus::Open);
    assert_eq!(doc.frontmatter.priority, Priority::High);
    assert!(doc.frontmatter.tags.is_none());

    // Should be loadable
    let loaded = rdm_core::io::load_task(&store, "fbm", "fix-bug").unwrap();
    assert_eq!(loaded.frontmatter, doc.frontmatter);
}

#[test]
fn create_task_default_priority_is_medium() {
    // CreateTask has a hand-written Default (Priority has no Default derive); omitting
    // `priority` must fall back to Medium. Pins that default so a future change to the
    // impl can't silently alter it.
    let mut store = setup_with_project();
    let doc = rdm_ext_tasks::ops::create_task(
        &mut store,
        rdm_ext_tasks::ops::CreateTask {
            project: "fbm",
            slug: "no-priority",
            title: "No explicit priority",
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(doc.frontmatter.priority, Priority::Medium);
}

#[test]
fn create_task_with_tags() {
    let mut store = setup_with_project();
    let doc = rdm_ext_tasks::ops::create_task(
        &mut store,
        rdm_ext_tasks::ops::CreateTask {
            project: "fbm",
            slug: "fix-bug",
            title: "Fix the bug",
            priority: Priority::High,
            tags: Some(vec!["bug".to_string(), "urgent".to_string()]),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(
        doc.frontmatter.tags,
        Some(vec!["bug".to_string(), "urgent".to_string()])
    );
}

#[test]
fn create_task_with_body() {
    let mut store = setup_with_project();
    let body = "## Notes\n\nSome detailed task notes.\n";
    let doc = rdm_ext_tasks::ops::create_task(
        &mut store,
        rdm_ext_tasks::ops::CreateTask {
            project: "fbm",
            slug: "fix-bug",
            title: "Fix",
            priority: Priority::High,
            tags: None,
            body: Some(body),
        },
    )
    .unwrap();
    assert_eq!(doc.body, body);

    let loaded = rdm_core::io::load_task(&store, "fbm", "fix-bug").unwrap();
    assert_eq!(loaded.body, body);
}

#[test]
fn create_task_project_not_found() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    let result = rdm_ext_tasks::ops::create_task(
        &mut store,
        rdm_ext_tasks::ops::CreateTask {
            project: "nope",
            slug: "slug",
            title: "Title",
            priority: Priority::Low,
            ..Default::default()
        },
    );
    assert!(matches!(
        result,
        Err(Error::Core(CoreError::ProjectNotFound(_)))
    ));
}

#[test]
fn create_task_duplicate() {
    let mut store = setup_with_project();
    rdm_ext_tasks::ops::create_task(
        &mut store,
        rdm_ext_tasks::ops::CreateTask {
            project: "fbm",
            slug: "fix-bug",
            title: "Fix",
            priority: Priority::Low,
            ..Default::default()
        },
    )
    .unwrap();
    let result = rdm_ext_tasks::ops::create_task(
        &mut store,
        rdm_ext_tasks::ops::CreateTask {
            project: "fbm",
            slug: "fix-bug",
            title: "Dup",
            priority: Priority::Low,
            ..Default::default()
        },
    );
    assert!(matches!(
        result,
        Err(Error::Core(CoreError::DuplicateSlug(_)))
    ));
}

#[test]
fn list_tasks_sorted() {
    let mut store = setup_with_project();
    rdm_ext_tasks::ops::create_task(
        &mut store,
        rdm_ext_tasks::ops::CreateTask {
            project: "fbm",
            slug: "zzz-task",
            title: "Z",
            priority: Priority::Low,
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_tasks::ops::create_task(
        &mut store,
        rdm_ext_tasks::ops::CreateTask {
            project: "fbm",
            slug: "aaa-task",
            title: "A",
            priority: Priority::High,
            ..Default::default()
        },
    )
    .unwrap();
    let tasks = rdm_core::io::list_tasks(&store, "fbm").unwrap();
    assert_eq!(tasks.len(), 2);
    assert_eq!(tasks[0].0, "aaa-task");
    assert_eq!(tasks[1].0, "zzz-task");
}

#[test]
fn update_task_status() {
    let mut store = setup_with_project();
    rdm_ext_tasks::ops::create_task(
        &mut store,
        rdm_ext_tasks::ops::CreateTask {
            project: "fbm",
            slug: "fix-bug",
            title: "Fix",
            priority: Priority::Low,
            ..Default::default()
        },
    )
    .unwrap();
    let updated = rdm_ext_tasks::ops::update_task(
        &mut store,
        "fbm",
        "fix-bug",
        Some(TaskStatus::Done),
        None,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    assert_eq!(updated.frontmatter.status, TaskStatus::Done);

    let loaded = rdm_core::io::load_task(&store, "fbm", "fix-bug").unwrap();
    assert_eq!(loaded.frontmatter.status, TaskStatus::Done);
}

#[test]
fn update_task_priority() {
    let mut store = setup_with_project();
    rdm_ext_tasks::ops::create_task(
        &mut store,
        rdm_ext_tasks::ops::CreateTask {
            project: "fbm",
            slug: "fix-bug",
            title: "Fix",
            priority: Priority::Low,
            ..Default::default()
        },
    )
    .unwrap();
    let updated = rdm_ext_tasks::ops::update_task(
        &mut store,
        "fbm",
        "fix-bug",
        None,
        Some(Priority::Critical),
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    assert_eq!(updated.frontmatter.priority, Priority::Critical);
}

#[test]
fn update_task_tags() {
    let mut store = setup_with_project();
    rdm_ext_tasks::ops::create_task(
        &mut store,
        rdm_ext_tasks::ops::CreateTask {
            project: "fbm",
            slug: "fix-bug",
            title: "Fix",
            priority: Priority::Low,
            ..Default::default()
        },
    )
    .unwrap();
    let updated = rdm_ext_tasks::ops::update_task(
        &mut store,
        "fbm",
        "fix-bug",
        None,
        None,
        rdm_core::ops::TagsUpdate::Set(vec!["new-tag".to_string()]),
        rdm_core::ops::BodyUpdate::Keep,
        None,
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    assert_eq!(updated.frontmatter.tags, Some(vec!["new-tag".to_string()]));
}

#[test]
fn update_task_body_replaces_existing() {
    let mut store = setup_with_project();
    rdm_ext_tasks::ops::create_task(
        &mut store,
        rdm_ext_tasks::ops::CreateTask {
            project: "fbm",
            slug: "fix-bug",
            title: "Fix",
            priority: Priority::Low,
            tags: None,
            body: Some("Original.\n"),
        },
    )
    .unwrap();
    let updated = rdm_ext_tasks::ops::update_task(
        &mut store,
        "fbm",
        "fix-bug",
        None,
        None,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Set("Replaced.\n".to_string()),
        None,
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    assert_eq!(updated.body, "Replaced.\n");

    let loaded = rdm_core::io::load_task(&store, "fbm", "fix-bug").unwrap();
    assert_eq!(loaded.body, "Replaced.\n");
}

#[test]
fn update_task_none_body_preserves_existing() {
    let mut store = setup_with_project();
    rdm_ext_tasks::ops::create_task(
        &mut store,
        rdm_ext_tasks::ops::CreateTask {
            project: "fbm",
            slug: "fix-bug",
            title: "Fix",
            priority: Priority::Low,
            tags: None,
            body: Some("Keep this.\n"),
        },
    )
    .unwrap();
    let updated = rdm_ext_tasks::ops::update_task(
        &mut store,
        "fbm",
        "fix-bug",
        Some(TaskStatus::Done),
        None,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    assert_eq!(updated.body, "Keep this.\n");
}

#[test]
fn update_task_not_found() {
    let mut store = setup_with_project();
    let result = rdm_ext_tasks::ops::update_task(
        &mut store,
        "fbm",
        "nope",
        Some(TaskStatus::Done),
        None,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    );
    assert!(matches!(
        result,
        Err(Error::Core(CoreError::TaskNotFound(_)))
    ));
}

#[test]
fn update_task_done_sets_completed_and_commit() {
    let mut store = setup_with_project();
    rdm_ext_tasks::ops::create_task(
        &mut store,
        rdm_ext_tasks::ops::CreateTask {
            project: "fbm",
            slug: "fix-bug",
            title: "Fix",
            priority: Priority::Low,
            ..Default::default()
        },
    )
    .unwrap();
    let updated = rdm_ext_tasks::ops::update_task(
        &mut store,
        "fbm",
        "fix-bug",
        Some(TaskStatus::Done),
        None,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        Some("abc123".to_string()),
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    assert_eq!(updated.frontmatter.status, TaskStatus::Done);
    assert!(updated.frontmatter.completed.is_some());
    assert_eq!(updated.frontmatter.commit, Some("abc123".to_string()));

    // Verify persisted
    let loaded = rdm_core::io::load_task(&store, "fbm", "fix-bug").unwrap();
    assert_eq!(loaded.frontmatter.commit, Some("abc123".to_string()));
    assert!(loaded.frontmatter.completed.is_some());
}

#[test]
fn update_task_to_needs_review_stamps_review_sha() {
    let mut store = setup_with_project();
    rdm_ext_tasks::ops::create_task(
        &mut store,
        rdm_ext_tasks::ops::CreateTask {
            project: "fbm",
            slug: "fix-bug",
            title: "Fix",
            priority: Priority::Low,
            ..Default::default()
        },
    )
    .unwrap();
    let updated = rdm_ext_tasks::ops::update_task(
        &mut store,
        "fbm",
        "fix-bug",
        Some(TaskStatus::NeedsReview),
        None,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        Some("deadbeef".to_string()),
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    assert_eq!(updated.frontmatter.status, TaskStatus::NeedsReview);
    assert_eq!(updated.frontmatter.review_sha, Some("deadbeef".to_string()));

    let loaded = rdm_core::io::load_task(&store, "fbm", "fix-bug").unwrap();
    assert_eq!(loaded.frontmatter.review_sha, Some("deadbeef".to_string()));
}

#[test]
fn update_task_leaving_needs_review_clears_review_sha() {
    let mut store = setup_with_project();
    rdm_ext_tasks::ops::create_task(
        &mut store,
        rdm_ext_tasks::ops::CreateTask {
            project: "fbm",
            slug: "fix-bug",
            title: "Fix",
            priority: Priority::Low,
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_tasks::ops::update_task(
        &mut store,
        "fbm",
        "fix-bug",
        Some(TaskStatus::NeedsReview),
        None,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        Some("deadbeef".to_string()),
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    let updated = rdm_ext_tasks::ops::update_task(
        &mut store,
        "fbm",
        "fix-bug",
        Some(TaskStatus::Done),
        None,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    assert_eq!(updated.frontmatter.review_sha, None);
}

#[test]
fn update_task_already_needs_review_restamps_on_reapply() {
    let mut store = setup_with_project();
    rdm_ext_tasks::ops::create_task(
        &mut store,
        rdm_ext_tasks::ops::CreateTask {
            project: "fbm",
            slug: "fix-bug",
            title: "Fix",
            priority: Priority::Low,
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_tasks::ops::update_task(
        &mut store,
        "fbm",
        "fix-bug",
        Some(TaskStatus::NeedsReview),
        None,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        Some("sha1".to_string()),
        Some("branch-a".to_string()),
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    // Re-applying NeedsReview overwrites the stamp (the restamp refresh path).
    let updated = rdm_ext_tasks::ops::update_task(
        &mut store,
        "fbm",
        "fix-bug",
        Some(TaskStatus::NeedsReview),
        None,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        Some("sha2".to_string()),
        Some("branch-b".to_string()),
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    assert_eq!(updated.frontmatter.review_sha, Some("sha2".to_string()));
    assert_eq!(
        updated.frontmatter.review_branch,
        Some("branch-b".to_string())
    );
    let loaded = rdm_core::io::load_task(&store, "fbm", "fix-bug").unwrap();
    assert_eq!(loaded.frontmatter.review_sha, Some("sha2".to_string()));
    assert_eq!(
        loaded.frontmatter.review_branch,
        Some("branch-b".to_string())
    );
}

#[test]
fn update_task_status_none_preserves_review_sha() {
    let mut store = setup_with_project();
    rdm_ext_tasks::ops::create_task(
        &mut store,
        rdm_ext_tasks::ops::CreateTask {
            project: "fbm",
            slug: "fix-bug",
            title: "Fix",
            priority: Priority::Low,
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_tasks::ops::update_task(
        &mut store,
        "fbm",
        "fix-bug",
        Some(TaskStatus::NeedsReview),
        None,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        Some("deadbeef".to_string()),
        Some("feature/x".to_string()),
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    let updated = rdm_ext_tasks::ops::update_task(
        &mut store,
        "fbm",
        "fix-bug",
        None,
        Some(Priority::High),
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    assert_eq!(updated.frontmatter.review_sha, Some("deadbeef".to_string()));
    assert_eq!(
        updated.frontmatter.review_branch,
        Some("feature/x".to_string())
    );
}

#[test]
fn update_task_to_needs_review_stamps_review_branch() {
    let mut store = setup_with_project();
    rdm_ext_tasks::ops::create_task(
        &mut store,
        rdm_ext_tasks::ops::CreateTask {
            project: "fbm",
            slug: "fix-bug",
            title: "Fix",
            priority: Priority::Low,
            ..Default::default()
        },
    )
    .unwrap();
    let updated = rdm_ext_tasks::ops::update_task(
        &mut store,
        "fbm",
        "fix-bug",
        Some(TaskStatus::NeedsReview),
        None,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        Some("deadbeef".to_string()),
        Some("feature/x".to_string()),
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    assert_eq!(
        updated.frontmatter.review_branch,
        Some("feature/x".to_string())
    );

    // Verify persistence
    let loaded = rdm_core::io::load_task(&store, "fbm", "fix-bug").unwrap();
    assert_eq!(
        loaded.frontmatter.review_branch,
        Some("feature/x".to_string())
    );
}

#[test]
fn update_task_leaving_needs_review_clears_review_branch() {
    let mut store = setup_with_project();
    rdm_ext_tasks::ops::create_task(
        &mut store,
        rdm_ext_tasks::ops::CreateTask {
            project: "fbm",
            slug: "fix-bug",
            title: "Fix",
            priority: Priority::Low,
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_tasks::ops::update_task(
        &mut store,
        "fbm",
        "fix-bug",
        Some(TaskStatus::NeedsReview),
        None,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        Some("deadbeef".to_string()),
        Some("feature/x".to_string()),
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    // Transition to a different status clears the branch stamp in lockstep.
    let updated = rdm_ext_tasks::ops::update_task(
        &mut store,
        "fbm",
        "fix-bug",
        Some(TaskStatus::Done),
        None,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    assert_eq!(updated.frontmatter.review_branch, None);
}

/// `--start-commit`'s core primitive: `started_head` is recorded whenever
/// `Some` is supplied, independent of `status` — here with no `status` at
/// all (the CLI's "`--start-commit` alone" form).
#[test]
fn update_task_start_commit_records_started_head_independent_of_status() {
    let mut store = setup_with_project();
    rdm_ext_tasks::ops::create_task(
        &mut store,
        rdm_ext_tasks::ops::CreateTask {
            project: "fbm",
            slug: "fix-bug",
            title: "Fix",
            priority: Priority::Low,
            ..Default::default()
        },
    )
    .unwrap();
    let updated = rdm_ext_tasks::ops::update_task(
        &mut store,
        "fbm",
        "fix-bug",
        None,
        None,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        None,
        None,
        Some("deadbeef".to_string()),
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    assert_eq!(
        updated.frontmatter.started_head,
        Some("deadbeef".to_string())
    );
    assert_eq!(updated.frontmatter.status, TaskStatus::Open);

    // Verify persistence.
    let loaded = rdm_core::io::load_task(&store, "fbm", "fix-bug").unwrap();
    assert_eq!(
        loaded.frontmatter.started_head,
        Some("deadbeef".to_string())
    );
}

/// `--start-commit` may also be combined with a `--status` transition in the
/// same call — both apply.
#[test]
fn update_task_start_commit_combines_with_status_transition() {
    let mut store = setup_with_project();
    rdm_ext_tasks::ops::create_task(
        &mut store,
        rdm_ext_tasks::ops::CreateTask {
            project: "fbm",
            slug: "fix-bug",
            title: "Fix",
            priority: Priority::Low,
            ..Default::default()
        },
    )
    .unwrap();
    let updated = rdm_ext_tasks::ops::update_task(
        &mut store,
        "fbm",
        "fix-bug",
        Some(TaskStatus::InProgress),
        None,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        None,
        None,
        Some("deadbeef".to_string()),
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    assert_eq!(updated.frontmatter.status, TaskStatus::InProgress);
    assert_eq!(
        updated.frontmatter.started_head,
        Some("deadbeef".to_string())
    );
}

/// A second `--start-commit` against an item that already has a recorded
/// value is refused with the write-once error, and the original value is
/// left completely unchanged.
#[test]
fn update_task_start_commit_refuses_to_overwrite() {
    let mut store = setup_with_project();
    rdm_ext_tasks::ops::create_task(
        &mut store,
        rdm_ext_tasks::ops::CreateTask {
            project: "fbm",
            slug: "fix-bug",
            title: "Fix",
            priority: Priority::Low,
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_tasks::ops::update_task(
        &mut store,
        "fbm",
        "fix-bug",
        None,
        None,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        None,
        None,
        Some("deadbeef".to_string()),
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    let err = rdm_ext_tasks::ops::update_task(
        &mut store,
        "fbm",
        "fix-bug",
        None,
        None,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        None,
        None,
        Some("cafef00d".to_string()),
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap_err();
    assert!(matches!(
        err,
        Error::Core(CoreError::StartHeadAlreadyRecorded { ref existing }) if existing == "deadbeef"
    ));

    // The original value is untouched, both on disk and via a fresh load.
    let loaded = rdm_core::io::load_task(&store, "fbm", "fix-bug").unwrap();
    assert_eq!(
        loaded.frontmatter.started_head,
        Some("deadbeef".to_string()),
        "a refused overwrite must never move an already-recorded started_head"
    );
}

#[test]
fn update_task_started_head_none_supplied_leaves_field_untouched() {
    let mut store = setup_with_project();
    rdm_ext_tasks::ops::create_task(
        &mut store,
        rdm_ext_tasks::ops::CreateTask {
            project: "fbm",
            slug: "fix-bug",
            title: "Fix",
            priority: Priority::Low,
            ..Default::default()
        },
    )
    .unwrap();
    let updated = rdm_ext_tasks::ops::update_task(
        &mut store,
        "fbm",
        "fix-bug",
        Some(TaskStatus::InProgress),
        None,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    assert_eq!(updated.frontmatter.status, TaskStatus::InProgress);
    assert_eq!(updated.frontmatter.started_head, None);
}

/// No status transition records `started_head` on its own: cycling a task
/// through every transition that used to be coupled to the write (the first
/// `open -> in-progress` entry, a `reviewed -> in-progress` rework, a
/// `blocked -> in-progress` unpark, and a plain `in-progress -> in-progress`
/// re-stamp such as the dispatch skill's step 3) with no `--start-commit`
/// leaves the field `None` throughout.
#[test]
fn update_task_status_transitions_alone_never_touch_started_head() {
    let mut store = setup_with_project();
    rdm_ext_tasks::ops::create_task(
        &mut store,
        rdm_ext_tasks::ops::CreateTask {
            project: "fbm",
            slug: "fix-bug",
            title: "Fix",
            priority: Priority::Low,
            ..Default::default()
        },
    )
    .unwrap();
    for status in [
        TaskStatus::InProgress, // first entry, from open
        TaskStatus::InProgress, // plain re-stamp
        TaskStatus::NeedsReview,
        TaskStatus::Reviewed,
        TaskStatus::InProgress, // reviewed -> in-progress rework
        TaskStatus::Blocked,
        TaskStatus::InProgress, // blocked -> in-progress unpark
    ] {
        let updated = rdm_ext_tasks::ops::update_task(
            &mut store,
            "fbm",
            "fix-bug",
            Some(status),
            None,
            rdm_core::ops::TagsUpdate::Keep,
            rdm_core::ops::BodyUpdate::Keep,
            None,
            None,
            None,
            None,
            rdm_core::ops::TitleUpdate::Keep,
        )
        .unwrap();
        assert_eq!(
            updated.frontmatter.started_head, None,
            "transitioning to {status} with no --start-commit must never touch started_head"
        );
    }
}

#[test]
fn update_task_done_sets_completed_without_commit() {
    let mut store = setup_with_project();
    rdm_ext_tasks::ops::create_task(
        &mut store,
        rdm_ext_tasks::ops::CreateTask {
            project: "fbm",
            slug: "fix-bug",
            title: "Fix",
            priority: Priority::Low,
            ..Default::default()
        },
    )
    .unwrap();
    let updated = rdm_ext_tasks::ops::update_task(
        &mut store,
        "fbm",
        "fix-bug",
        Some(TaskStatus::Done),
        None,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    assert_eq!(updated.frontmatter.status, TaskStatus::Done);
    assert!(updated.frontmatter.completed.is_some());
    assert_eq!(updated.frontmatter.commit, None);
}

#[test]
fn update_task_idempotent_done_updates_commit() {
    let mut store = setup_with_project();
    rdm_ext_tasks::ops::create_task(
        &mut store,
        rdm_ext_tasks::ops::CreateTask {
            project: "fbm",
            slug: "fix-bug",
            title: "Fix",
            priority: Priority::Low,
            ..Default::default()
        },
    )
    .unwrap();
    let first = rdm_ext_tasks::ops::update_task(
        &mut store,
        "fbm",
        "fix-bug",
        Some(TaskStatus::Done),
        None,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        Some("sha1".to_string()),
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    let first_completed = first.frontmatter.completed;

    // Re-mark as done with a new commit
    let second = rdm_ext_tasks::ops::update_task(
        &mut store,
        "fbm",
        "fix-bug",
        Some(TaskStatus::Done),
        None,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        Some("sha2".to_string()),
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    assert_eq!(second.frontmatter.status, TaskStatus::Done);
    assert_eq!(second.frontmatter.commit, Some("sha2".to_string()));
    // completed date preserved
    assert_eq!(second.frontmatter.completed, first_completed);
}

#[test]
fn update_task_reopen_clears_completed_and_commit() {
    let mut store = setup_with_project();
    rdm_ext_tasks::ops::create_task(
        &mut store,
        rdm_ext_tasks::ops::CreateTask {
            project: "fbm",
            slug: "fix-bug",
            title: "Fix",
            priority: Priority::Low,
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_tasks::ops::update_task(
        &mut store,
        "fbm",
        "fix-bug",
        Some(TaskStatus::Done),
        None,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        Some("abc123".to_string()),
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();

    // Reopen the task
    let reopened = rdm_ext_tasks::ops::update_task(
        &mut store,
        "fbm",
        "fix-bug",
        Some(TaskStatus::InProgress),
        None,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    assert_eq!(reopened.frontmatter.status, TaskStatus::InProgress);
    assert_eq!(reopened.frontmatter.completed, None);
    assert_eq!(reopened.frontmatter.commit, None);
}

#[test]
fn update_task_wont_fix_sets_completed() {
    let mut store = setup_with_project();
    rdm_ext_tasks::ops::create_task(
        &mut store,
        rdm_ext_tasks::ops::CreateTask {
            project: "fbm",
            slug: "fix-bug",
            title: "Fix",
            priority: Priority::Low,
            ..Default::default()
        },
    )
    .unwrap();
    let updated = rdm_ext_tasks::ops::update_task(
        &mut store,
        "fbm",
        "fix-bug",
        Some(TaskStatus::WontFix),
        None,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        Some("sha-wf".to_string()),
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    assert_eq!(updated.frontmatter.status, TaskStatus::WontFix);
    // WontFix is terminal, so it must stamp a completed date and the commit.
    assert!(updated.frontmatter.completed.is_some());
    assert_eq!(updated.frontmatter.commit, Some("sha-wf".to_string()));
}

#[test]
fn promote_task_to_roadmap() {
    let mut store = setup_with_project();
    let task = Document {
        frontmatter: Task {
            project: "fbm".to_string(),
            title: "Big Feature".to_string(),
            status: TaskStatus::Open,
            priority: Priority::High,
            created: NaiveDate::from_ymd_opt(2026, 3, 15).unwrap(),
            tags: Some(vec!["infra".to_string()]),
            completed: None,
            commit: None,
            review_sha: None,
            review_branch: None,
            started_head: None,
            close_reason: None,
            gate_override: None,
        },
        body: "Task body content.\n".to_string(),
        unknown: rdm_core::document::UnknownKeys::default(),
    };
    rdm_core::io::write_task(&mut store, "fbm", "big-feature", &task).unwrap();

    let roadmap_doc =
        rdm_ext_tasks::ops::promote_task(&mut store, "fbm", "big-feature", "big-feature-rm")
            .unwrap();
    assert_eq!(roadmap_doc.frontmatter.title, "Big Feature");
    assert_eq!(roadmap_doc.frontmatter.roadmap, "big-feature-rm");
    assert_eq!(roadmap_doc.frontmatter.phases, vec!["phase-1-big-feature"]);

    // Task file should be removed
    assert!(!store.exists(&rdm_core::paths::task_path("fbm", "big-feature")));

    // Roadmap should preserve task metadata in body
    let loaded_rm = rdm_core::io::load_roadmap(&store, "fbm", "big-feature-rm").unwrap();
    assert_eq!(loaded_rm.frontmatter.title, "Big Feature");
    assert!(loaded_rm.body.contains("priority: high"));
    assert!(loaded_rm.body.contains("created: 2026-03-15"));
    assert!(loaded_rm.body.contains("tags: infra"));

    let loaded_phase =
        rdm_core::io::load_phase(&store, "fbm", "big-feature-rm", "phase-1-big-feature").unwrap();
    assert_eq!(loaded_phase.frontmatter.title, "Big Feature");
    assert_eq!(loaded_phase.body, "Task body content.\n");
    // Promotion should also carry task tags onto the seed phase frontmatter.
    assert_eq!(
        loaded_phase.frontmatter.tags,
        Some(vec!["infra".to_string()])
    );
}

#[test]
fn promote_task_not_found() {
    let mut store = setup_with_project();
    let result = rdm_ext_tasks::ops::promote_task(&mut store, "fbm", "nope", "rm-slug");
    assert!(matches!(
        result,
        Err(Error::Core(CoreError::TaskNotFound(_)))
    ));
}

#[test]
fn promote_task_duplicate_roadmap() {
    let mut store = setup_with_project();
    rdm_ext_tasks::ops::create_task(
        &mut store,
        rdm_ext_tasks::ops::CreateTask {
            project: "fbm",
            slug: "my-task",
            title: "Task",
            priority: Priority::Low,
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "existing-rm",
            title: "Existing",
            ..Default::default()
        },
    )
    .unwrap();
    let result = rdm_ext_tasks::ops::promote_task(&mut store, "fbm", "my-task", "existing-rm");
    assert!(matches!(
        result,
        Err(Error::Core(CoreError::DuplicateSlug(_)))
    ));
}

// -- consolidate_task_into_roadmap tests --

#[test]
fn consolidate_appends_phase_with_number_body_tags_and_provenance() {
    let mut store = setup_with_project();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "theme-rm",
            title: "Theme Roadmap",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_core::ops::phase::create_phase(
        &mut store,
        rdm_core::ops::phase::CreatePhase {
            project: "fbm",
            roadmap: "theme-rm",
            slug: "existing",
            title: "Existing Phase",
            ..Default::default()
        },
    )
    .unwrap();

    let task = Document {
        frontmatter: Task {
            project: "fbm".to_string(),
            title: "Fold Me".to_string(),
            status: TaskStatus::Open,
            priority: Priority::Medium,
            created: NaiveDate::from_ymd_opt(2026, 3, 15).unwrap(),
            tags: Some(vec!["infra".to_string()]),
            completed: None,
            commit: None,
            review_sha: None,
            review_branch: None,
            started_head: None,
            close_reason: None,
            gate_override: None,
        },
        body: "Original task body.".to_string(),
        unknown: rdm_core::document::UnknownKeys::default(),
    };
    rdm_core::io::write_task(&mut store, "fbm", "fold-me", &task).unwrap();

    let (phase_doc, task_doc) = rdm_ext_tasks::ops::consolidate_task_into_roadmap(
        &mut store, "fbm", "fold-me", "theme-rm", None,
    )
    .unwrap();

    assert_eq!(phase_doc.frontmatter.phase, 2);
    assert_eq!(phase_doc.frontmatter.title, "Fold Me");
    assert_eq!(phase_doc.frontmatter.tags, Some(vec!["infra".to_string()]));
    assert!(phase_doc.body.contains("Consolidated from task `fold-me`"));
    assert!(phase_doc.body.contains("Original task body."));

    let loaded_rm = rdm_core::io::load_roadmap(&store, "fbm", "theme-rm").unwrap();
    assert_eq!(
        loaded_rm.frontmatter.phases,
        vec![
            "phase-1-existing".to_string(),
            "phase-2-fold-me".to_string()
        ]
    );

    assert_eq!(task_doc.frontmatter.status, TaskStatus::Done);
    assert!(task_doc.frontmatter.completed.is_some());
    assert!(task_doc.body.contains("Original task body."));
    assert!(task_doc.body.contains("phase-2-fold-me"));
    assert!(task_doc.body.contains("theme-rm"));

    let reloaded_task = rdm_core::io::load_task(&store, "fbm", "fold-me").unwrap();
    assert_eq!(reloaded_task.frontmatter.status, TaskStatus::Done);
    assert!(reloaded_task.frontmatter.completed.is_some());
    assert!(reloaded_task.body.contains("Original task body."));
    assert!(reloaded_task.body.contains("phase-2-fold-me"));
}

#[test]
fn consolidate_into_empty_roadmap_creates_phase_1() {
    let mut store = setup_with_project();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "empty-rm",
            title: "Empty Roadmap",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_tasks::ops::create_task(
        &mut store,
        rdm_ext_tasks::ops::CreateTask {
            project: "fbm",
            slug: "solo-task",
            title: "Solo Task",
            priority: Priority::Low,
            body: Some("Body."),
            ..Default::default()
        },
    )
    .unwrap();

    let (phase_doc, _) = rdm_ext_tasks::ops::consolidate_task_into_roadmap(
        &mut store,
        "fbm",
        "solo-task",
        "empty-rm",
        None,
    )
    .unwrap();
    assert_eq!(phase_doc.frontmatter.phase, 1);
}

#[test]
fn consolidate_with_body_override() {
    let mut store = setup_with_project();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "theme-rm",
            title: "Theme Roadmap",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_tasks::ops::create_task(
        &mut store,
        rdm_ext_tasks::ops::CreateTask {
            project: "fbm",
            slug: "override-task",
            title: "Override Task",
            priority: Priority::Low,
            body: Some("Original body."),
            ..Default::default()
        },
    )
    .unwrap();

    let (phase_doc, _) = rdm_ext_tasks::ops::consolidate_task_into_roadmap(
        &mut store,
        "fbm",
        "override-task",
        "theme-rm",
        Some("Custom."),
    )
    .unwrap();
    assert!(phase_doc.body.contains("Custom."));
    assert!(!phase_doc.body.contains("Original body."));
    assert!(
        phase_doc
            .body
            .contains("Consolidated from task `override-task`")
    );
}

#[test]
fn consolidate_preserves_no_tags() {
    let mut store = setup_with_project();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "theme-rm",
            title: "Theme Roadmap",
            ..Default::default()
        },
    )
    .unwrap();
    rdm_ext_tasks::ops::create_task(
        &mut store,
        rdm_ext_tasks::ops::CreateTask {
            project: "fbm",
            slug: "no-tags-task",
            title: "No Tags Task",
            priority: Priority::Low,
            ..Default::default()
        },
    )
    .unwrap();

    let (phase_doc, _) = rdm_ext_tasks::ops::consolidate_task_into_roadmap(
        &mut store,
        "fbm",
        "no-tags-task",
        "theme-rm",
        None,
    )
    .unwrap();
    assert_eq!(phase_doc.frontmatter.tags, None);
}

#[test]
fn consolidate_missing_task_errors() {
    let mut store = setup_with_project();
    rdm_core::ops::roadmap::create_roadmap(
        &mut store,
        rdm_core::ops::roadmap::CreateRoadmap {
            project: "fbm",
            slug: "theme-rm",
            title: "Theme Roadmap",
            ..Default::default()
        },
    )
    .unwrap();

    let result = rdm_ext_tasks::ops::consolidate_task_into_roadmap(
        &mut store, "fbm", "nope", "theme-rm", None,
    );
    assert!(matches!(
        result,
        Err(Error::Core(CoreError::TaskNotFound(_)))
    ));

    let loaded_rm = rdm_core::io::load_roadmap(&store, "fbm", "theme-rm").unwrap();
    assert!(loaded_rm.frontmatter.phases.is_empty());
}

#[test]
fn consolidate_missing_roadmap_errors() {
    let mut store = setup_with_project();
    rdm_ext_tasks::ops::create_task(
        &mut store,
        rdm_ext_tasks::ops::CreateTask {
            project: "fbm",
            slug: "untouched-task",
            title: "Untouched Task",
            priority: Priority::Low,
            body: Some("Keep me."),
            ..Default::default()
        },
    )
    .unwrap();

    let result = rdm_ext_tasks::ops::consolidate_task_into_roadmap(
        &mut store,
        "fbm",
        "untouched-task",
        "does-not-exist",
        None,
    );
    assert!(matches!(
        result,
        Err(Error::Core(CoreError::RoadmapNotFound(_)))
    ));

    let reloaded = rdm_core::io::load_task(&store, "fbm", "untouched-task").unwrap();
    assert_eq!(reloaded.frontmatter.status, TaskStatus::Open);
    assert!(reloaded.body.contains("Keep me."));
}

#[test]
fn consolidate_already_terminal_task_errors() {
    for status in [TaskStatus::Done, TaskStatus::WontFix] {
        let mut store = setup_with_project();
        rdm_core::ops::roadmap::create_roadmap(
            &mut store,
            rdm_core::ops::roadmap::CreateRoadmap {
                project: "fbm",
                slug: "theme-rm",
                title: "Theme Roadmap",
                ..Default::default()
            },
        )
        .unwrap();
        let task = Document {
            frontmatter: Task {
                project: "fbm".to_string(),
                title: "Terminal Task".to_string(),
                status,
                priority: Priority::Medium,
                created: NaiveDate::from_ymd_opt(2026, 3, 15).unwrap(),
                tags: None,
                completed: Some(NaiveDate::from_ymd_opt(2026, 3, 16).unwrap()),
                commit: None,
                review_sha: None,
                review_branch: None,
                started_head: None,
                close_reason: None,
                gate_override: None,
            },
            body: "Body.".to_string(),
            unknown: rdm_core::document::UnknownKeys::default(),
        };
        rdm_core::io::write_task(&mut store, "fbm", "terminal-task", &task).unwrap();

        let result = rdm_ext_tasks::ops::consolidate_task_into_roadmap(
            &mut store,
            "fbm",
            "terminal-task",
            "theme-rm",
            None,
        );
        assert!(
            matches!(result, Err(Error::TaskAlreadyConsolidated(_))),
            "expected TaskAlreadyConsolidated for status {status:?}, got {result:?}"
        );

        let loaded_rm = rdm_core::io::load_roadmap(&store, "fbm", "theme-rm").unwrap();
        assert!(loaded_rm.frontmatter.phases.is_empty());
        assert!(!store.exists(&rdm_core::paths::phase_path(
            "fbm",
            "theme-rm",
            "phase-1-terminal-task"
        )));
    }
}

#[test]
fn mutate_writes_only_the_entity_path() {
    let mut store = CountingStore::new(setup_with_project());
    rdm_ext_tasks::ops::create_task(
        &mut store,
        rdm_ext_tasks::ops::CreateTask {
            project: "fbm",
            slug: "fix-bug",
            title: "Fix the bug",
            ..Default::default()
        },
    )
    .unwrap();
    store.commit().unwrap();

    // Measure only the transaction under test.
    store.writes.clear();

    rdm_core::ops::mutate_with(&mut store, |s| {
        rdm_ext_tasks::ops::update_task(
            s,
            "fbm",
            "fix-bug",
            Some(TaskStatus::InProgress),
            None,
            rdm_core::ops::TagsUpdate::Keep,
            rdm_core::ops::BodyUpdate::Keep,
            None,
            None,
            None,
            None,
            rdm_core::ops::TitleUpdate::Keep,
        )
    })
    .unwrap();

    assert_eq!(
        store.writes,
        vec!["projects/fbm/tasks/fix-bug.md".to_string()],
        "a status-only task update must write exactly the one task file; writes: {:?}",
        store.writes
    );
    assert_eq!(
        store.writes_matching("INDEX.md"),
        0,
        "ops::mutate must write no INDEX.md path; writes: {:?}",
        store.writes
    );
}

#[test]
fn update_task_empty_body_refused_when_existing_nonempty() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "fbm", "FBM").unwrap();
    rdm_ext_tasks::ops::create_task(
        &mut store,
        rdm_ext_tasks::ops::CreateTask {
            project: "fbm",
            slug: "fix-bug",
            title: "Fix Bug",
            priority: rdm_core::model::Priority::Medium,
            tags: None,
            body: Some("Existing body."),
        },
    )
    .unwrap();
    let result = rdm_ext_tasks::ops::update_task(
        &mut store,
        "fbm",
        "fix-bug",
        None,
        None,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Set(String::new()),
        None,
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    );
    assert!(matches!(
        result,
        Err(Error::Core(CoreError::BodyClobberRefused))
    ));
    let loaded = rdm_core::io::load_task(&store, "fbm", "fix-bug").unwrap();
    assert_eq!(loaded.body, "Existing body.\n");
}

#[test]
fn update_task_empty_body_allowed_with_flag() {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "fbm", "FBM").unwrap();
    rdm_ext_tasks::ops::create_task(
        &mut store,
        rdm_ext_tasks::ops::CreateTask {
            project: "fbm",
            slug: "fix-bug",
            title: "Fix Bug",
            priority: rdm_core::model::Priority::Medium,
            tags: None,
            body: Some("Existing body."),
        },
    )
    .unwrap();
    let updated = rdm_ext_tasks::ops::update_task(
        &mut store,
        "fbm",
        "fix-bug",
        None,
        None,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Clear,
        None,
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    assert!(updated.body.is_empty());
}

fn setup_with_task() -> MemoryStore {
    let mut store = setup_with_project();
    rdm_ext_tasks::ops::create_task(
        &mut store,
        rdm_ext_tasks::ops::CreateTask {
            project: "fbm",
            slug: "fix-bug",
            title: "Fix the bug",
            priority: Priority::High,
            ..Default::default()
        },
    )
    .unwrap();
    store
}

#[test]
fn update_task_title_updates_in_place() {
    let mut store = setup_with_task();
    let updated = rdm_ext_tasks::ops::update_task(
        &mut store,
        "fbm",
        "fix-bug",
        None,
        None,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Set("Renamed Task".to_string()),
    )
    .unwrap();
    assert_eq!(updated.frontmatter.title, "Renamed Task");
    let loaded = rdm_core::io::load_task(&store, "fbm", "fix-bug").unwrap();
    assert_eq!(loaded.frontmatter.title, "Renamed Task");
}

#[test]
fn update_task_title_empty_rejected_leaves_title_untouched() {
    let mut store = setup_with_task();
    let err = rdm_ext_tasks::ops::update_task(
        &mut store,
        "fbm",
        "fix-bug",
        None,
        None,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Set("\t\n ".to_string()),
    )
    .unwrap_err();
    assert!(matches!(err, Error::Core(CoreError::EmptyTitle)));
    let loaded = rdm_core::io::load_task(&store, "fbm", "fix-bug").unwrap();
    assert_eq!(loaded.frontmatter.title, "Fix the bug");
}

#[test]
fn update_task_keep_title_preserves_existing() {
    let mut store = setup_with_task();
    rdm_ext_tasks::ops::update_task(
        &mut store,
        "fbm",
        "fix-bug",
        Some(rdm_core::model::TaskStatus::InProgress),
        None,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    let loaded = rdm_core::io::load_task(&store, "fbm", "fix-bug").unwrap();
    assert_eq!(loaded.frontmatter.title, "Fix the bug");
}

// -- merge_tasks / set_task_close_reason tests --

/// Seeds a task in project `fbm` with the given tags and body via the create op.
fn seed_merge_task(store: &mut MemoryStore, slug: &str, tags: &[&str], body: &str) {
    rdm_ext_tasks::ops::create_task(
        store,
        rdm_ext_tasks::ops::CreateTask {
            project: "fbm",
            slug,
            title: slug,
            priority: Priority::Medium,
            tags: if tags.is_empty() {
                None
            } else {
                Some(tags.iter().map(|s| s.to_string()).collect())
            },
            body: Some(body),
        },
    )
    .unwrap();
}

#[test]
fn merge_unions_tags_appends_bodies_and_closes_sources() {
    let mut store = setup_with_project();
    seed_merge_task(&mut store, "survivor", &["bug"], "Survivor body.");
    seed_merge_task(&mut store, "dup-a", &["bug", "ui"], "Dup A body.");
    seed_merge_task(&mut store, "dup-b", &["backend"], "Dup B body.");

    let (survivor, closed) = rdm_ext_tasks::ops::merge_tasks(
        &mut store,
        "fbm",
        "survivor",
        &["dup-a".to_string(), "dup-b".to_string()],
    )
    .unwrap();

    // Tags union survivor-first, then encounter order, no duplicates.
    assert_eq!(
        survivor.frontmatter.tags,
        Some(vec![
            "bug".to_string(),
            "ui".to_string(),
            "backend".to_string()
        ])
    );
    // Attributed bodies appended in --from order.
    assert!(survivor.frontmatter.status == TaskStatus::Open);
    assert!(survivor.body.contains("Survivor body."));
    assert!(survivor.body.contains("## Merged from task `dup-a`"));
    assert!(survivor.body.contains("Dup A body."));
    assert!(survivor.body.contains("## Merged from task `dup-b`"));
    assert!(survivor.body.contains("Dup B body."));
    let a_pos = survivor.body.find("Merged from task `dup-a`").unwrap();
    let b_pos = survivor.body.find("Merged from task `dup-b`").unwrap();
    assert!(a_pos < b_pos, "sources appended in --from order");

    // Sources closed wont-fix with superseded pointer + close_reason.
    assert_eq!(closed.len(), 2);
    for (doc, slug) in closed.iter().zip(["dup-a", "dup-b"]) {
        assert_eq!(doc.frontmatter.status, TaskStatus::WontFix);
        assert_eq!(
            doc.frontmatter.close_reason.as_deref(),
            Some("superseded by task/survivor")
        );
        assert!(doc.body.contains("Superseded by task `survivor`."));
        let reloaded = rdm_core::io::load_task(&store, "fbm", slug).unwrap();
        assert_eq!(reloaded.frontmatter.status, TaskStatus::WontFix);
        assert_eq!(
            reloaded.frontmatter.close_reason.as_deref(),
            Some("superseded by task/survivor")
        );
    }
}

#[test]
fn merge_single_source() {
    let mut store = setup_with_project();
    seed_merge_task(&mut store, "survivor", &[], "Survivor.");
    seed_merge_task(&mut store, "dup", &["x"], "Dup.");

    let (survivor, closed) =
        rdm_ext_tasks::ops::merge_tasks(&mut store, "fbm", "survivor", &["dup".to_string()])
            .unwrap();
    assert_eq!(survivor.frontmatter.tags, Some(vec!["x".to_string()]));
    assert_eq!(closed.len(), 1);
    assert!(survivor.body.contains("## Merged from task `dup`"));
}

#[test]
fn merge_empty_source_body_appends_heading_only() {
    let mut store = setup_with_project();
    seed_merge_task(&mut store, "survivor", &[], "Survivor.");
    seed_merge_task(&mut store, "empty", &[], "");

    let (survivor, _) =
        rdm_ext_tasks::ops::merge_tasks(&mut store, "fbm", "survivor", &["empty".to_string()])
            .unwrap();
    assert!(survivor.body.contains("## Merged from task `empty`"));
    // Only the heading, no trailing body content section for the empty source.
    let after = survivor
        .body
        .split("## Merged from task `empty`")
        .nth(1)
        .unwrap();
    assert!(after.trim().is_empty());
}

#[test]
fn update_wont_fix_with_reason_persists() {
    let mut store = setup_with_project();
    seed_merge_task(&mut store, "retire-me", &[], "Body.");

    rdm_ext_tasks::ops::update_task(
        &mut store,
        "fbm",
        "retire-me",
        Some(TaskStatus::WontFix),
        None,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    let doc = rdm_ext_tasks::ops::set_task_close_reason(
        &mut store,
        "fbm",
        "retire-me",
        rdm_core::ops::ReasonUpdate::Set("obsolete after redesign".to_string()),
    )
    .unwrap();
    assert_eq!(
        doc.frontmatter.close_reason.as_deref(),
        Some("obsolete after redesign")
    );

    let reloaded = rdm_core::io::load_task(&store, "fbm", "retire-me").unwrap();
    assert_eq!(reloaded.frontmatter.status, TaskStatus::WontFix);
    assert_eq!(
        reloaded.frontmatter.close_reason.as_deref(),
        Some("obsolete after redesign")
    );
}

#[test]
fn merge_into_self_errors() {
    let mut store = setup_with_project();
    seed_merge_task(&mut store, "survivor", &[], "Body.");
    seed_merge_task(&mut store, "dup", &[], "Body.");
    let err = rdm_ext_tasks::ops::merge_tasks(
        &mut store,
        "fbm",
        "survivor",
        &["dup".to_string(), "survivor".to_string()],
    )
    .unwrap_err();
    assert!(matches!(err, Error::TaskMergeIntoSelf(ref s) if s == "survivor"));
}

#[test]
fn merge_unknown_survivor_errors() {
    let mut store = setup_with_project();
    seed_merge_task(&mut store, "dup", &[], "Body.");
    let err = rdm_ext_tasks::ops::merge_tasks(&mut store, "fbm", "ghost", &["dup".to_string()])
        .unwrap_err();
    assert!(matches!(err, Error::Core(CoreError::TaskNotFound(ref s)) if s == "ghost"));
}

#[test]
fn merge_unknown_source_errors() {
    let mut store = setup_with_project();
    seed_merge_task(&mut store, "survivor", &[], "Body.");
    let err =
        rdm_ext_tasks::ops::merge_tasks(&mut store, "fbm", "survivor", &["ghost".to_string()])
            .unwrap_err();
    assert!(matches!(err, Error::Core(CoreError::TaskNotFound(ref s)) if s == "ghost"));
    // Validate-before-mutate: the survivor is untouched.
    let survivor = rdm_core::io::load_task(&store, "fbm", "survivor").unwrap();
    assert_eq!(survivor.frontmatter.status, TaskStatus::Open);
}

#[test]
fn merge_empty_sources_errors() {
    let mut store = setup_with_project();
    seed_merge_task(&mut store, "survivor", &[], "Body.");
    let err = rdm_ext_tasks::ops::merge_tasks(&mut store, "fbm", "survivor", &[]).unwrap_err();
    assert!(matches!(err, Error::TaskMergeNoSources));
}

#[test]
fn merged_sources_leave_active_list() {
    let mut store = setup_with_project();
    seed_merge_task(&mut store, "survivor", &[], "Survivor.");
    seed_merge_task(&mut store, "dup", &[], "Dup.");
    rdm_ext_tasks::ops::merge_tasks(&mut store, "fbm", "survivor", &["dup".to_string()]).unwrap();

    let all = rdm_core::io::list_tasks(&store, "fbm").unwrap();
    let active =
        rdm_ext_tasks::ops::filter_tasks(all.clone(), &rdm_ext_tasks::ops::TaskFilter::default());
    let active_slugs: Vec<&str> = active.iter().map(|(s, _)| s.as_str()).collect();
    assert!(active_slugs.contains(&"survivor"));
    assert!(!active_slugs.contains(&"dup"));
    // But the retired source remains inspectable with provenance intact.
    let dup = rdm_core::io::load_task(&store, "fbm", "dup").unwrap();
    assert_eq!(dup.frontmatter.status, TaskStatus::WontFix);
    assert_eq!(
        dup.frontmatter.close_reason.as_deref(),
        Some("superseded by task/survivor")
    );
}

#[test]
fn merge_is_idempotent() {
    let mut store = setup_with_project();
    seed_merge_task(&mut store, "survivor", &["bug"], "Survivor.");
    seed_merge_task(&mut store, "dup", &["ui"], "Dup.");

    rdm_ext_tasks::ops::merge_tasks(&mut store, "fbm", "survivor", &["dup".to_string()]).unwrap();
    let after_first = rdm_core::io::load_task(&store, "fbm", "survivor").unwrap();

    // Re-running the same merge is a no-op: no re-append, no tag re-union.
    let (survivor, closed) =
        rdm_ext_tasks::ops::merge_tasks(&mut store, "fbm", "survivor", &["dup".to_string()])
            .unwrap();
    assert!(closed.is_empty(), "already-merged source is skipped");
    assert_eq!(survivor.body, after_first.body);
    assert_eq!(survivor.frontmatter.tags, after_first.frontmatter.tags);
    assert_eq!(
        survivor.body.matches("## Merged from task `dup`").count(),
        1
    );
}

#[test]
fn re_retire_preserves_completed_and_reason() {
    let mut store = setup_with_project();
    seed_merge_task(&mut store, "survivor", &[], "Survivor.");
    seed_merge_task(&mut store, "dup", &[], "Dup.");
    rdm_ext_tasks::ops::merge_tasks(&mut store, "fbm", "survivor", &["dup".to_string()]).unwrap();
    let first = rdm_core::io::load_task(&store, "fbm", "dup").unwrap();
    let completed = first.frontmatter.completed;

    // Re-close the already-terminal source: completed date and reason survive.
    rdm_ext_tasks::ops::update_task(
        &mut store,
        "fbm",
        "dup",
        Some(TaskStatus::WontFix),
        None,
        rdm_core::ops::TagsUpdate::Keep,
        rdm_core::ops::BodyUpdate::Keep,
        None,
        None,
        None,
        None,
        rdm_core::ops::TitleUpdate::Keep,
    )
    .unwrap();
    let after = rdm_core::io::load_task(&store, "fbm", "dup").unwrap();
    assert_eq!(after.frontmatter.completed, completed);
    assert_eq!(
        after.frontmatter.close_reason.as_deref(),
        Some("superseded by task/survivor")
    );
}

#[test]
fn merge_source_superseded_by_different_survivor_is_not_skipped() {
    let mut store = setup_with_project();
    seed_merge_task(&mut store, "survivor-one", &[], "One.");
    seed_merge_task(&mut store, "survivor-two", &[], "Two.");
    seed_merge_task(&mut store, "dup", &["x"], "Dup.");

    // First fold dup into survivor-one.
    rdm_ext_tasks::ops::merge_tasks(&mut store, "fbm", "survivor-one", &["dup".to_string()])
        .unwrap();
    // Folding the same (now terminal) dup into a different survivor re-closes it
    // with the new pointer rather than skipping.
    let (survivor_two, closed) =
        rdm_ext_tasks::ops::merge_tasks(&mut store, "fbm", "survivor-two", &["dup".to_string()])
            .unwrap();
    assert_eq!(closed.len(), 1);
    assert!(survivor_two.body.contains("## Merged from task `dup`"));
    let dup = rdm_core::io::load_task(&store, "fbm", "dup").unwrap();
    assert_eq!(
        dup.frontmatter.close_reason.as_deref(),
        Some("superseded by task/survivor-two")
    );
}
