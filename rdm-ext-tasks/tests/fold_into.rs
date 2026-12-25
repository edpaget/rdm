//! `task.fold-into` marks a task done as consolidated into a phase: what
//! `rdm promote --into` writes to the task once the roadmaps extension has
//! created the phase.

use rdm_core::document::Document;
use rdm_core::model::Priority;
use rdm_ext_tasks::TasksExtension;
use rdm_ext_tasks::model::{Task, TaskStatus};
use rdm_extkit::items::{PlanItems, TopLevel};
use rdm_host::{CallContext, ExtensionHost};
use rdm_kernel::store::{MemoryStore, Store};

const PROJECT: &str = "demo";

/// A project with task `fix`, in review, committed.
fn seed() -> MemoryStore {
    let mut store = MemoryStore::new();
    rdm_core::ops::project::create_project(&mut store, PROJECT, "Demo").unwrap();
    let doc = Document {
        frontmatter: Task {
            project: PROJECT.to_string(),
            title: "Fix".to_string(),
            status: TaskStatus::NeedsReview,
            priority: Priority::High,
            created: "2026-01-02".parse().unwrap(),
            tags: Some(vec!["bug".to_string()]),
            fingerprints: None,
            completed: None,
            commit: None,
            review_sha: Some("abc123".to_string()),
            review_branch: Some("feature".to_string()),
            started_head: None,
            close_reason: None,
            gate_override: None,
        },
        body: "Fix it.\n".to_string(),
        unknown: rdm_kernel::frontmatter::UnknownKeys::default(),
    };
    rdm_ext_tasks::io::write_task(&mut store, PROJECT, "fix", &doc).unwrap();
    store.commit().unwrap();
    store
}

fn host() -> ExtensionHost<'static> {
    let host = ExtensionHost::builder(rdm_core::vocabulary::base_registry())
        .extension(Box::new(TasksExtension::new()))
        .build();
    assert!(host.refusals().is_empty(), "{:?}", host.refusals());
    host
}

#[test]
fn a_folded_task_is_done_and_points_at_its_phase() {
    let mut store = seed();
    let mut host = host();
    let mut calls = TopLevel::new(&mut host, &mut store, CallContext::new(None));
    let record = PlanItems::new(&mut calls)
        .fold_task_into(PROJECT, "fix", "rm", "phase-3-fix")
        .unwrap();
    drop(calls);

    assert_eq!(record.status, TaskStatus::Done.to_string());
    let task = rdm_ext_tasks::io::load_task(&store, PROJECT, "fix").unwrap();
    assert_eq!(
        task.body,
        "Fix it.\n\n\nConsolidated into roadmap `rm` as `phase-3-fix`.\n"
    );
    assert_eq!(task.frontmatter.status, TaskStatus::Done);
    assert!(task.frontmatter.completed.is_some());
    assert_eq!(task.frontmatter.review_sha, None);
    assert_eq!(task.frontmatter.review_branch, None);
    assert_eq!(task.frontmatter.tags, Some(vec!["bug".to_string()]));
    assert_eq!(record.body.trim_end(), task.body.trim_end());
}

#[test]
fn folding_a_missing_task_is_the_extensions_task_not_found() {
    let mut store = seed();
    let mut host = host();
    let mut calls = TopLevel::new(&mut host, &mut store, CallContext::new(None));
    let err = PlanItems::new(&mut calls)
        .fold_task_into(PROJECT, "nope", "rm", "phase-3-nope")
        .unwrap_err();
    assert_eq!(err.code, "tasks.task-not-found");
    drop(calls);
    assert!(!store.exists(&rdm_ext_tasks::kind::task_path(PROJECT, "nope")));
}
