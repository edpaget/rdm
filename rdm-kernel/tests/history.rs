//! A document's history read across every layout of a made-up kind: each
//! layout's revisions are merged, a move between layouts appears once, clocks
//! that ran backwards reorder no layout's revisions, a single-layout history
//! keeps the store's order, and a deleting revision is a removal.

use rdm_kernel::history::{RevisionText, revisions};
use rdm_kernel::kind::{DocRef, KindHooks, KindRegistry, KindSpec, Layout, Roles};
use rdm_kernel::store::{MemoryStore, RelPath, Store, VersionedStore};

const WIDGET: KindSpec = KindSpec {
    name: "widget",
    id: "{widget}",
    layouts: &[
        Layout {
            name: "active",
            template: "projects/{project}/widgets/{widget}.md",
        },
        Layout {
            name: "archive",
            template: "projects/{project}/archive/widgets/{widget}.md",
        },
    ],
    aliases: &[],
    roles: Roles {
        title: None,
        status: None,
        searchable: false,
        ref_keys: &[],
        commit: None,
        statuses: &[],
    },
    references: &[],
    view_check: None,
    hooks: KindHooks::NONE,
    parts: None,
};

const ACTIVE: &str = "projects/p/widgets/a.md";
const ARCHIVE: &str = "projects/p/archive/widgets/a.md";

fn registry() -> KindRegistry {
    let mut registry = KindRegistry::new();
    registry.register(WIDGET).unwrap();
    registry
}

fn path(path: &str) -> RelPath {
    RelPath::new(path).unwrap()
}

/// Writes `text` at `at` and commits, returning the commit's id.
fn commit_write(store: &mut MemoryStore, at: &str, text: &str) -> String {
    store.write(&path(at), text.to_string()).unwrap();
    store.commit().unwrap();
    store.head_sha().unwrap()
}

/// Moves the document from `from` to `to` in one commit, returning its id.
fn commit_move(store: &mut MemoryStore, from: &str, to: &str) -> String {
    let text = store.read(&path(from)).unwrap();
    store.delete(&path(from)).unwrap();
    store.write(&path(to), text).unwrap();
    store.commit().unwrap();
    store.head_sha().unwrap()
}

/// Each entry as `(sha, Some(text))`, or `(sha, None)` for a removal.
fn summary(history: &[RevisionText]) -> Vec<(String, Option<String>)> {
    history
        .iter()
        .map(|entry| match entry {
            RevisionText::Text { revision, text, .. } => (revision.sha.clone(), Some(text.clone())),
            RevisionText::Removed { revision } => (revision.sha.clone(), None),
        })
        .collect()
}

fn history(store: &MemoryStore) -> Vec<(String, Option<String>)> {
    summary(&revisions(&registry(), store, "p", &DocRef::new("widget", "a")).unwrap())
}

#[test]
fn history_merges_every_layout_of_a_kind() {
    let mut store = MemoryStore::new();
    let first = commit_write(&mut store, ACTIVE, "one\n");
    let moved = commit_move(&mut store, ACTIVE, ARCHIVE);
    let last = commit_write(&mut store, ARCHIVE, "two\n");
    assert_eq!(
        history(&store),
        [
            (first, Some("one\n".to_string())),
            (moved, Some("one\n".to_string())),
            (last, Some("two\n".to_string())),
        ]
    );
    let all = revisions(&registry(), &store, "p", &DocRef::new("widget", "a")).unwrap();
    let paths: Vec<&str> = all
        .iter()
        .map(|entry| match entry {
            RevisionText::Text { path, .. } => path.as_str(),
            RevisionText::Removed { .. } => "",
        })
        .collect();
    assert_eq!(paths, [ACTIVE, ARCHIVE, ARCHIVE]);
}

#[test]
fn a_move_between_layouts_appears_once() {
    let mut store = MemoryStore::new();
    let first = commit_write(&mut store, ACTIVE, "one\n");
    let archived = commit_move(&mut store, ACTIVE, ARCHIVE);
    let restored = commit_move(&mut store, ARCHIVE, ACTIVE);
    // The move into the second layout is its entry there, not also a
    // removal from the first; the move back out of the second layout is a
    // removal from it beside the first layout's entry.
    assert_eq!(
        history(&store),
        [
            (first, Some("one\n".to_string())),
            (archived, Some("one\n".to_string())),
            (restored.clone(), Some("one\n".to_string())),
            (restored, None),
        ]
    );
}

/// Makes the next commit's time `second` seconds past noon.
fn at(store: &mut MemoryStore, second: u32) {
    store.set_next_commit_time(format!("2026-06-01T12:00:{second:02}Z").parse().unwrap());
}

fn shas(store: &MemoryStore) -> Vec<String> {
    history(store).into_iter().map(|(sha, _)| sha).collect()
}

#[test]
fn a_clock_that_ran_backwards_reorders_no_layout() {
    let mut store = MemoryStore::new();
    at(&mut store, 30);
    let first = commit_write(&mut store, ACTIVE, "one\n");
    at(&mut store, 40);
    let archived = commit_move(&mut store, ACTIVE, ARCHIVE);
    // From a machine whose clock is behind.
    at(&mut store, 10);
    let edited = commit_write(&mut store, ARCHIVE, "two\n");
    at(&mut store, 20);
    let last = commit_write(&mut store, ARCHIVE, "three\n");
    // Dates alone would put the edits first. The archiving commit is the last
    // of the active layout, whose last commit is the latest.
    assert_eq!(shas(&store), [edited, last, first, archived]);
}

#[test]
fn an_old_entry_with_a_late_date_does_not_pass_the_newest() {
    let mut store = MemoryStore::new();
    at(&mut store, 50);
    let first = commit_write(&mut store, ACTIVE, "one\n");
    at(&mut store, 10);
    let second = commit_write(&mut store, ACTIVE, "two\n");
    at(&mut store, 20);
    let archived = commit_move(&mut store, ACTIVE, ARCHIVE);
    at(&mut store, 30);
    let last = commit_write(&mut store, ARCHIVE, "three\n");
    assert_eq!(shas(&store), [first, second, archived, last]);
}

#[test]
fn a_move_is_listed_once_at_the_later_of_its_two_places() {
    let mut store = MemoryStore::new();
    at(&mut store, 20);
    let first = commit_write(&mut store, ACTIVE, "one\n");
    at(&mut store, 30);
    let archived = commit_move(&mut store, ACTIVE, ARCHIVE);
    at(&mut store, 10);
    let edited = commit_write(&mut store, ARCHIVE, "two\n");
    // The move's place in the archive is before the edit, and its place in
    // the active layout after everything.
    assert_eq!(
        history(&store),
        [
            (edited, Some("two\n".to_string())),
            (first, Some("one\n".to_string())),
            (archived, Some("one\n".to_string())),
        ]
    );
}

#[test]
fn a_single_layout_history_keeps_store_order() {
    let mut store = MemoryStore::new();
    let shas: Vec<String> = ["one\n", "two\n", "three\n"]
        .iter()
        .map(|text| commit_write(&mut store, ACTIVE, text))
        .collect();
    let expected: Vec<_> = shas
        .iter()
        .zip(["one\n", "two\n", "three\n"])
        .map(|(sha, text)| (sha.clone(), Some(text.to_string())))
        .collect();
    assert_eq!(history(&store), expected);
    assert!(
        revisions(&registry(), &store, "p", &DocRef::new("widget", "b"))
            .unwrap()
            .is_empty()
    );
}

#[test]
fn a_deleting_revision_is_removed() {
    let mut store = MemoryStore::new();
    let first = commit_write(&mut store, ACTIVE, "one\n");
    store.delete(&path(ACTIVE)).unwrap();
    store.commit().unwrap();
    let deleted = store.head_sha().unwrap();
    assert_eq!(
        history(&store),
        [(first, Some("one\n".to_string())), (deleted, None)]
    );
}

#[test]
fn an_unregistered_kind_has_no_path() {
    let store = MemoryStore::new();
    let doc = DocRef::new("gadget", "a");
    assert!(matches!(
        revisions(&registry(), &store, "p", &doc),
        Err(rdm_kernel::Error::InvalidPath(label)) if label == doc.label()
    ));
}

#[test]
fn an_id_that_does_not_fit_the_kind_has_no_revisions() {
    let mut store = MemoryStore::new();
    commit_write(&mut store, ACTIVE, "---\nn: 1\n---\n");
    for id in ["a/b", ""] {
        let doc = DocRef::new("widget", id);
        assert_eq!(
            revisions(&registry(), &store, "p", &doc).unwrap(),
            [],
            "{id:?}"
        );
    }
}
