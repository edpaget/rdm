//! Filing a task once for each fingerprint: which tasks make one known,
//! what is reported about them, and what is refused.

use rdm_core::error::Error as CoreError;
use rdm_ext_tasks::Error;
use rdm_ext_tasks::filing::{Carrier, Filing, file_task};
use rdm_ext_tasks::io::{list_tasks, load_task, write_task};
use rdm_ext_tasks::kind::task_path;
use rdm_ext_tasks::model::TaskStatus;
use rdm_ext_tasks::ops::{CreateTask, create_task, merge_tasks};
use rdm_kernel::store::{MemoryStore, Store};

const PROJECT: &str = "demo";

fn setup() -> MemoryStore {
    let mut store = MemoryStore::new();
    rdm_core::ops::init::init(&mut store).unwrap();
    for project in [PROJECT, "other"] {
        rdm_core::ops::project::create_project(&mut store, project, project).unwrap();
    }
    store
}

fn strings(values: &[&str]) -> Vec<String> {
    values.iter().map(ToString::to_string).collect()
}

fn request<'a>(project: &'a str, slug: &'a str) -> CreateTask<'a> {
    CreateTask {
        project,
        slug,
        title: slug,
        ..CreateTask::default()
    }
}

fn file(store: &mut MemoryStore, slug: &str, fingerprints: &[&str]) -> Result<Filing, Error> {
    file_task(store, request(PROJECT, slug), strings(fingerprints))
}

/// Creates task `slug` with `fingerprints` and `status`.
fn seed(store: &mut MemoryStore, slug: &str, status: TaskStatus, fingerprints: &[&str]) {
    let mut doc = create_task(store, request(PROJECT, slug)).unwrap();
    doc.frontmatter.status = status;
    doc.frontmatter.fingerprints = Some(strings(fingerprints));
    write_task(store, PROJECT, slug, &doc).unwrap();
}

fn carrier(slug: &str, status: TaskStatus, fingerprints: &[&str]) -> Carrier {
    Carrier {
        slug: slug.to_string(),
        title: slug.to_string(),
        status,
        fingerprints: strings(fingerprints),
    }
}

fn slugs(store: &MemoryStore) -> Vec<String> {
    let tasks = list_tasks(store, PROJECT).unwrap();
    tasks.into_iter().map(|(slug, _)| slug).collect()
}

/// The `done` tasks a create names, asserting that it created task `slug`.
fn earlier_of(store: &MemoryStore, slug: &str, filing: Filing) -> Vec<Carrier> {
    let Filing::Created { doc, earlier } = filing else {
        panic!("{slug} was not created: {filing:?}");
    };
    assert_eq!(*doc, load_task(store, PROJECT, slug).unwrap());
    earlier
}

#[test]
fn a_new_fingerprint_creates_a_task_with_every_one_given_once() {
    let mut store = setup();
    let filing = file(&mut store, "a", &["k2", "k1", "k2"]).unwrap();
    assert_eq!(earlier_of(&store, "a", filing), []);
    let doc = load_task(&store, PROJECT, "a").unwrap();
    assert_eq!(doc.frontmatter.fingerprints, Some(strings(&["k2", "k1"])));
}

#[test]
fn no_fingerprints_create_a_task_without_any() {
    let mut store = setup();
    seed(&mut store, "open", TaskStatus::Open, &["k1"]);
    seed(&mut store, "fixed", TaskStatus::Done, &["k2"]);
    let filing = file(&mut store, "a", &[]).unwrap();
    assert_eq!(earlier_of(&store, "a", filing), []);
    let doc = load_task(&store, PROJECT, "a").unwrap();
    assert_eq!(doc.frontmatter.fingerprints, None);
}

#[test]
fn each_carrier_is_reported_with_the_fingerprints_it_has() {
    let mut store = setup();
    seed(&mut store, "one", TaskStatus::Open, &["k1", "not-given"]);
    seed(&mut store, "two", TaskStatus::WontFix, &["k3", "k2"]);
    seed(&mut store, "unrelated", TaskStatus::Open, &["k9"]);

    assert_eq!(
        file(&mut store, "new", &["k2", "k4", "k1", "k3", "k2"]).unwrap(),
        Filing::Exists {
            carriers: vec![
                carrier("one", TaskStatus::Open, &["k1"]),
                carrier("two", TaskStatus::WontFix, &["k2", "k3"]),
            ],
            known: strings(&["k2", "k1", "k3"]),
            unknown: strings(&["k4"]),
        }
    );
    // Nothing was created, and the unknown one was added to neither.
    assert_eq!(slugs(&store), ["one", "two", "unrelated"]);
    let one = load_task(&store, PROJECT, "one").unwrap();
    assert_eq!(
        one.frontmatter.fingerprints,
        Some(strings(&["k1", "not-given"]))
    );
}

#[test]
fn every_status_but_done_suppresses() {
    for status in [
        TaskStatus::Open,
        TaskStatus::InProgress,
        TaskStatus::NeedsReview,
        TaskStatus::Reviewed,
        TaskStatus::Done,
        TaskStatus::Blocked,
        TaskStatus::WontFix,
    ] {
        let mut store = setup();
        seed(&mut store, "old", status, &["k"]);
        let filing = file(&mut store, "new", &["k"]).unwrap();
        let old = vec![carrier("old", status, &["k"])];
        if status == TaskStatus::Done {
            assert_eq!(earlier_of(&store, "new", filing), old);
        } else {
            let Filing::Exists { carriers, .. } = filing else {
                panic!("{status}: {filing:?}");
            };
            assert_eq!(carriers, old);
            assert_eq!(slugs(&store), ["old"], "{status}");
        }
    }
}

#[test]
fn a_done_carrier_is_left_out_beside_one_that_is_not_done() {
    let mut store = setup();
    seed(&mut store, "again", TaskStatus::Open, &["k"]);
    seed(&mut store, "fixed", TaskStatus::Done, &["k", "only-done"]);
    assert_eq!(
        file(&mut store, "new", &["k", "only-done"]).unwrap(),
        Filing::Exists {
            carriers: vec![carrier("again", TaskStatus::Open, &["k"])],
            known: strings(&["k"]),
            unknown: strings(&["only-done"]),
        }
    );
}

#[test]
fn fingerprints_are_compared_exactly() {
    let mut store = setup();
    seed(&mut store, "old", TaskStatus::Open, &["R-1:a.rs:F"]);
    for (slug, fingerprint) in [("lower", "R-1:a.rs:f"), ("spaced", " R-1:a.rs:F")] {
        let filing = file(&mut store, slug, &[fingerprint]).unwrap();
        earlier_of(&store, slug, filing);
    }
}

#[test]
fn a_blank_fingerprint_is_refused_and_nothing_is_written() {
    for blank in ["", " \t"] {
        let mut store = setup();
        let err = file(&mut store, "new", &["k", blank]).unwrap_err();
        assert!(matches!(err, Error::BlankFingerprint), "{err:?}");
        assert_eq!(slugs(&store), [""; 0]);
    }
}

#[test]
fn a_match_wins_over_a_taken_slug() {
    let mut store = setup();
    file(&mut store, "same", &["k"]).unwrap();
    let again = file(&mut store, "same", &["k"]).unwrap();
    assert!(matches!(again, Filing::Exists { .. }), "{again:?}");

    let err = file(&mut store, "same", &["new"]).unwrap_err();
    assert!(
        matches!(err, Error::Core(CoreError::DuplicateSlug(ref slug)) if slug == "same"),
        "{err:?}"
    );
}

#[test]
fn a_task_of_another_project_does_not_match() {
    let mut store = setup();
    file_task(&mut store, request("other", "theirs"), strings(&["k"])).unwrap();
    let filing = file(&mut store, "ours", &["k"]).unwrap();
    assert_eq!(earlier_of(&store, "ours", filing), []);
}

#[test]
fn an_unreadable_task_fails_a_create_with_a_fingerprint_and_no_other() {
    let mut store = setup();
    let broken = task_path(PROJECT, "broken");
    store
        .write(&broken, "---\nproject: demo\n---\n".to_string())
        .unwrap();
    let err = file(&mut store, "new", &["k"]).unwrap_err();
    assert!(err.to_string().contains(broken.as_str()), "{err}");
    assert!(!store.exists(&task_path(PROJECT, "new")));

    create_task(&mut store, request(PROJECT, "new")).unwrap();
}

#[test]
fn a_missing_project_is_refused() {
    let err = file_task(&mut setup(), request("nope", "new"), strings(&["k"])).unwrap_err();
    assert!(
        matches!(err, Error::Core(CoreError::ProjectNotFound(_))),
        "{err:?}"
    );
}

/// What a merge moves is known as long as the survivor is not done. What
/// was dismissed before it stays known, and what was fixed stays unknown.
#[test]
fn after_a_merge_the_survivor_decides_what_its_open_sources_had() {
    let mut store = setup();
    seed(&mut store, "survivor", TaskStatus::Open, &["own"]);
    seed(&mut store, "open", TaskStatus::Open, &["moved"]);
    seed(&mut store, "dismissed", TaskStatus::WontFix, &["dismissed"]);
    seed(&mut store, "fixed", TaskStatus::Done, &["fixed"]);
    let sources = strings(&["open", "dismissed", "fixed"]);
    merge_tasks(&mut store, PROJECT, "survivor", &sources).unwrap();

    let known = |store: &mut MemoryStore, key: &str| -> Option<String> {
        match file(&mut store.clone(), "probe", &[key]).unwrap() {
            Filing::Created { .. } => None,
            Filing::Exists { carriers, .. } => Some(carriers[0].slug.clone()),
        }
    };
    let found = |store: &mut MemoryStore| {
        ["own", "moved", "dismissed", "fixed"].map(|key| known(store, key))
    };
    let survivor = Some("survivor".to_string());
    let dismissed = Some("dismissed".to_string());
    assert_eq!(
        found(&mut store),
        [survivor.clone(), survivor, dismissed.clone(), None]
    );

    let mut doc = load_task(&store, PROJECT, "survivor").unwrap();
    doc.frontmatter.status = TaskStatus::Done;
    write_task(&mut store, PROJECT, "survivor", &doc).unwrap();
    assert_eq!(found(&mut store), [None, None, dismissed, None]);
}
