//! A document's history, read through the registry the extensions that
//! declare the kinds assemble.

mod support;

use rdm_core::error::Error;
use rdm_core::kind::DocRef;
use rdm_core::ops::history::*;
use support::kinds;

use rdm_core::model::{Difficulty, Priority};
use rdm_core::store::{MemoryStore, Store, VersionedStore};
use rdm_core::vocabulary::{ARCHIVE, PHASE, ROADMAP, TASK};
use rdm_ext_roadmaps::model::{Phase, PhaseStatus};
use rdm_ext_tasks::model::{Task, TaskStatus};
use rdm_extkit::test_support::seed::{
    SeedPhase, SeedRoadmap, edit_phase, seed_phase, seed_roadmap,
};
use rdm_extkit::test_support::seed::{SeedTask, seed_task};

fn setup() -> MemoryStore {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "acme", "Acme").unwrap();
    seed_roadmap(
        &mut store,
        SeedRoadmap {
            project: "acme",
            slug: "auth",
            title: "Auth",
            ..Default::default()
        },
    )
    .unwrap();
    seed_phase(
        &mut store,
        SeedPhase {
            project: "acme",
            roadmap: "auth",
            slug: "core",
            title: "Core",
            body: Some("original body"),
            ..Default::default()
        },
    )
    .unwrap();
    store.commit().unwrap();
    store
}

fn phase_history(store: &MemoryStore, stem: &str) -> Vec<HistoryEntry<Phase>> {
    let doc = DocRef::new(PHASE, format!("auth/{stem}"));
    history::<Phase>(kinds(), store, "acme", &doc).unwrap()
}

fn task_history(store: &MemoryStore, slug: &str) -> Vec<HistoryEntry<Task>> {
    history::<Task>(kinds(), store, "acme", &DocRef::new(TASK, slug)).unwrap()
}

fn set(store: &mut MemoryStore, status: PhaseStatus, body: Option<&str>) {
    let replace = body.map(|body| move |_: &str| body.to_string());
    edit_phase(
        store,
        kinds(),
        "acme",
        "auth",
        "phase-1-core",
        &[("status", Some(serde_json::json!(status.to_string())))],
        replace.as_ref().map(|edit| edit as &dyn Fn(&str) -> String),
    )
    .unwrap();
    store.commit().unwrap();
}

#[test]
fn phase_history_records_every_status_body_and_difficulty_in_order() {
    let mut store = setup();
    edit_phase(
        &mut store,
        kinds(),
        "acme",
        "auth",
        "phase-1-core",
        &[(
            "difficulty",
            Some(serde_json::json!(Difficulty::Easy.to_string())),
        )],
        None,
    )
    .unwrap();
    store.commit().unwrap();
    set(&mut store, PhaseStatus::InProgress, None);
    set(
        &mut store,
        PhaseStatus::NeedsReview,
        Some("edited mid-flight"),
    );
    set(&mut store, PhaseStatus::InProgress, None);
    set(&mut store, PhaseStatus::Done, None);

    let history = phase_history(&store, "phase-1-core");
    let docs: Vec<_> = history.iter().map(|e| e.document().unwrap()).collect();
    let statuses: Vec<_> = docs.iter().map(|d| d.frontmatter.status).collect();
    assert_eq!(
        statuses,
        [
            PhaseStatus::NotStarted,
            PhaseStatus::NotStarted,
            PhaseStatus::InProgress,
            PhaseStatus::NeedsReview,
            PhaseStatus::InProgress,
            PhaseStatus::Done,
        ]
    );
    let difficulties: Vec<_> = docs.iter().map(|d| d.frontmatter.difficulty).collect();
    assert_eq!(difficulties[0], None);
    assert!(
        difficulties[1..]
            .iter()
            .all(|d| *d == Some(Difficulty::Easy))
    );
    assert_eq!(docs[2].body.trim(), "original body");
    assert_eq!(docs[3].body.trim(), "edited mid-flight");
    assert_eq!(docs[5].body.trim(), "edited mid-flight");
    let times: Vec<_> = history.iter().map(|e| e.revision().committed_at).collect();
    assert!(times.windows(2).all(|w| w[0] < w[1]));
}

#[test]
fn an_unparseable_revision_is_an_entry_not_a_failure() {
    let mut store = setup();
    let path = rdm_ext_roadmaps::kind::phase_path("acme", "auth", "phase-1-core");
    let good = store.read(&path).unwrap();
    store
        .write(&path, "---\nphase: [not a number\n---\nbody\n".to_string())
        .unwrap();
    store.commit().unwrap();
    let bad_sha = store.head_sha().unwrap();
    store.write(&path, good).unwrap();
    store
        .write(&path, store.read(&path).unwrap() + "\nmore\n")
        .unwrap();
    store.commit().unwrap();

    let history = phase_history(&store, "phase-1-core");
    assert_eq!(history.len(), 3);
    assert!(matches!(history[0], HistoryEntry::Parsed { .. }));
    match &history[1] {
        HistoryEntry::Unparseable { error, revision } => {
            assert!(matches!(error, Error::FrontmatterParse(_)), "{error:?}");
            assert_eq!(revision.sha, bad_sha);
        }
        other => panic!("expected Unparseable, got {other:?}"),
    }
    assert!(matches!(history[2], HistoryEntry::Parsed { .. }));
}

#[test]
fn archived_phase_history_joins_live_and_archive_paths() {
    let mut store = setup();
    set(&mut store, PhaseStatus::Done, None);
    for doc in [
        DocRef::new(PHASE, "auth/phase-1-core"),
        DocRef::new(ROADMAP, "auth"),
    ] {
        rdm_core::kernel::relocate::relocate(kinds(), &mut store, "acme", &doc, ARCHIVE).unwrap();
    }
    store.commit().unwrap();

    let history = phase_history(&store, "phase-1-core");
    let statuses: Vec<_> = history
        .iter()
        .map(|e| e.document().expect("no removal entry").frontmatter.status)
        .collect();
    assert_eq!(
        statuses,
        [
            PhaseStatus::NotStarted,
            PhaseStatus::Done,
            PhaseStatus::Done
        ]
    );
}

#[test]
fn a_deleted_task_ends_with_a_removed_entry() {
    let mut store = setup();
    seed_task(
        &mut store,
        SeedTask {
            project: "acme",
            slug: "fix",
            title: "Fix",
            priority: Priority::Low,
            tags: None,
            body: None,
            close_reason: None,
        },
    )
    .unwrap();
    store.commit().unwrap();
    store
        .delete(&rdm_ext_tasks::kind::task_path("acme", "fix"))
        .unwrap();
    store.commit().unwrap();

    let history = task_history(&store, "fix");
    assert_eq!(history.len(), 2);
    assert_eq!(
        history[0].document().unwrap().frontmatter.status,
        TaskStatus::Open
    );
    assert!(matches!(history[1], HistoryEntry::Removed { .. }));
}

#[test]
fn an_untouched_item_has_no_history() {
    let store = setup();
    assert!(task_history(&store, "nope").is_empty());
}
