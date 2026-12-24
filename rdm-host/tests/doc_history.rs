//! `doc.history`: the commits that changed a document of any kind, newest
//! first, across its kind's layouts, each with the change it made to the
//! document's text; paged, and honest about what is not committed.

mod support;

use rdm_host::{Error, ErrorClass, ExtensionError, ExtensionHost, Ports};
use rdm_kernel::store::{MemoryStore, RelPath};
use rdm_kernel::{Store, VersionedStore};
use rdm_store_fs::FsStore;
use serde_json::{Value, json};
use tempfile::TempDir;

const ACTIVE: &str = "projects/p/widgets/a.md";
const ARCHIVE: &str = "projects/p/archive/widgets/a.md";

fn call<S: VersionedStore>(store: &mut S, input: Value) -> Result<Value, ExtensionError> {
    let kinds = support::kinds();
    let mut host = ExtensionHost::builder(&kinds).build();
    host.call(Ports::new(store, support::context()), "doc.history", input)
        .map(|outcome| outcome.output)
        .map_err(|err: Error| ExtensionError::from(err))
}

fn input() -> Value {
    json!({ "project": "p", "kind": "widget", "id": "a" })
}

/// The first page of widget `a`'s history.
fn history(store: &mut MemoryStore) -> Value {
    call(store, input()).unwrap()
}

/// The page after `before`.
fn page_after(store: &mut MemoryStore, before: &Value) -> Result<Value, ExtensionError> {
    let mut input = input();
    input["before"] = before.clone();
    call(store, input)
}

fn revisions(page: &Value) -> &[Value] {
    page["revisions"].as_array().unwrap()
}

/// `key` of every revision of `page`.
fn each<'p>(page: &'p Value, key: &str) -> Vec<&'p Value> {
    revisions(page)
        .iter()
        .map(|revision| &revision[key])
        .collect()
}

fn path(path: &str) -> RelPath {
    RelPath::new(path).unwrap()
}

fn commit(store: &mut MemoryStore) -> String {
    store.commit().unwrap();
    store.head_sha().unwrap()
}

/// Commits `text` at `at`, and returns the commit's id.
fn write(store: &mut MemoryStore, at: &str, text: &str) -> String {
    store.write(&path(at), text.to_string()).unwrap();
    commit(store)
}

fn stage_move(store: &mut MemoryStore, from: &str, to: &str) {
    let text = store.read(&path(from)).unwrap();
    store.delete(&path(from)).unwrap();
    store.write(&path(to), text).unwrap();
}

fn relocate(store: &mut MemoryStore, from: &str, to: &str) -> String {
    stage_move(store, from, to);
    commit(store)
}

fn delete(store: &mut MemoryStore, at: &str) -> String {
    store.delete(&path(at)).unwrap();
    commit(store)
}

/// A widget titled `title` with `body`.
fn widget(title: &str, body: &str) -> String {
    format!("---\ntitle: {title}\n---\n{body}")
}

/// The older text `diff` turns into `new`: its hunks undone.
fn undone(new: &str, diff: &str) -> String {
    let new: Vec<&str> = new.lines().collect();
    let mut old: Vec<&str> = Vec::new();
    let mut at = 0;
    for line in diff.lines() {
        if let Some(header) = line.strip_prefix("@@ ") {
            let added = header.split('+').nth(1).unwrap();
            let (start, rest) = added.split_once(',').unwrap();
            let empty = rest.starts_with("0 ");
            let start = start.parse::<usize>().unwrap() - usize::from(!empty);
            old.extend(&new[at..start]);
            at = start;
        } else {
            let (sign, text) = line.split_at(1);
            assert!(sign != "\\", "the texts of these tests end in a newline");
            if sign != "+" {
                old.push(text);
            }
            if sign != "-" {
                assert_eq!(new[at], text);
                at += 1;
            }
        }
    }
    old.extend(&new[at..]);
    old.iter().map(|line| format!("{line}\n")).collect()
}

#[test]
fn every_change_of_a_document_is_one_entry_with_its_diff() {
    let mut store = MemoryStore::new();
    let created = write(&mut store, ACTIVE, &widget("A", "One.\n"));
    let edited = write(&mut store, ACTIVE, &widget("A", "Two.\n"));
    write(&mut store, "projects/p/widgets/b.md", &widget("B", ""));
    let archived = relocate(&mut store, ACTIVE, ARCHIVE);
    let in_archive = write(&mut store, ARCHIVE, &widget("A", "Two.\nThree.\n"));
    let restored = relocate(&mut store, ARCHIVE, ACTIVE);
    let deleted = delete(&mut store, ACTIVE);
    let recreated = write(&mut store, ACTIVE, &widget("Again", ""));

    let page = history(&mut store);
    assert_eq!(page["kind"], "widget");
    assert_eq!(page["id"], "a");
    assert_eq!(page["path"], ACTIVE);
    assert_eq!(page["uncommitted"], false);
    assert_eq!(page["next"], Value::Null);
    assert_eq!(
        each(&page, "sha"),
        [
            &recreated,
            &deleted,
            &restored,
            &in_archive,
            &archived,
            &edited,
            &created
        ]
    );
    assert_eq!(
        each(&page, "diff"),
        [
            "@@ -0,0 +1,3 @@\n+---\n+title: Again\n+---\n",
            "@@ -1,5 +0,0 @@\n----\n-title: A\n----\n-Two.\n-Three.\n",
            "",
            "@@ -2,3 +2,4 @@\n title: A\n ---\n Two.\n+Three.\n",
            "",
            "@@ -1,4 +1,4 @@\n ---\n title: A\n ---\n-One.\n+Two.\n",
            "@@ -0,0 +1,4 @@\n+---\n+title: A\n+---\n+One.\n",
        ]
    );
    assert_eq!(
        each(&page, "path"),
        [
            &json!(ACTIVE),
            &Value::Null,
            &json!(ACTIVE),
            &json!(ARCHIVE),
            &json!(ARCHIVE),
            &json!(ACTIVE),
            &json!(ACTIVE),
        ]
    );
    let moved: Vec<Option<&Value>> = revisions(&page)
        .iter()
        .map(|revision| revision.get("moved_from"))
        .collect();
    let (active, archive) = (json!(ACTIVE), json!(ARCHIVE));
    assert_eq!(
        moved,
        [None, None, Some(&archive), None, Some(&active), None, None]
    );
    for revision in revisions(&page) {
        assert_eq!(revision.get("problem"), None, "{revision}");
    }
}

#[test]
fn an_edit_after_a_return_shows_its_own_change_whatever_the_clocks_said() {
    // The second of the return, and of the edit after it.
    for (returned, edit) in [(30, 30), (30, 25)] {
        let mut store = MemoryStore::new();
        let at = |second: u32| format!("2026-06-01T12:00:{second}Z").parse().unwrap();
        store.set_next_commit_time(at(10));
        let created = write(&mut store, ACTIVE, &widget("A", "One.\n"));
        store.set_next_commit_time(at(20));
        let archived = relocate(&mut store, ACTIVE, ARCHIVE);
        store.set_next_commit_time(at(returned));
        let restored = relocate(&mut store, ARCHIVE, ACTIVE);
        store.set_next_commit_time(at(edit));
        let edited = write(&mut store, ACTIVE, &widget("A", "Two.\n"));

        let page = history(&mut store);
        assert_eq!(
            each(&page, "sha"),
            [&edited, &restored, &archived, &created]
        );
        assert_eq!(
            each(&page, "diff"),
            [
                "@@ -1,4 +1,4 @@\n ---\n title: A\n ---\n-One.\n+Two.\n",
                "",
                "",
                "@@ -0,0 +1,4 @@\n+---\n+title: A\n+---\n+One.\n",
            ]
        );
        let moved: Vec<Option<&Value>> = revisions(&page)
            .iter()
            .map(|revision| revision.get("moved_from"))
            .collect();
        let (active, archive) = (json!(ACTIVE), json!(ARCHIVE));
        assert_eq!(moved, [None, Some(&archive), Some(&active), None]);
    }
}

#[test]
fn an_entry_has_its_commit_s_date_and_summary() {
    let mut store = MemoryStore::new();
    store.set_next_commit_time("2026-03-02T04:30:00Z".parse().unwrap());
    write(&mut store, ACTIVE, &widget("A", ""));
    let summary = store.revisions_of(&path(ACTIVE)).unwrap()[0]
        .summary
        .clone();
    let page = history(&mut store);
    assert_eq!(each(&page, "committed_at"), ["2026-03-02T04:30:00Z"]);
    assert_eq!(each(&page, "summary"), [&summary]);
}

#[test]
fn a_revision_that_does_not_read_is_listed_with_its_problem() {
    let mut store = MemoryStore::new();
    write(&mut store, ACTIVE, &widget("A", "One.\n"));
    write(&mut store, ACTIVE, "title: A\nOne.\n");
    write(&mut store, ACTIVE, &widget("A", "One.\n"));

    let page = history(&mut store);
    assert_eq!(
        each(&page, "diff"),
        [
            "@@ -1,2 +1,4 @@\n+---\n title: A\n+---\n One.\n",
            "@@ -1,4 +1,2 @@\n----\n title: A\n----\n One.\n",
            "@@ -0,0 +1,4 @@\n+---\n+title: A\n+---\n+One.\n",
        ]
    );
    let problems: Vec<bool> = revisions(&page)
        .iter()
        .map(|revision| revision.get("problem").is_some())
        .collect();
    assert_eq!(problems, [false, true, false]);

    // It is what the document itself answers at that revision.
    let kinds = support::kinds();
    let mut get = input();
    get["at"] = revisions(&page)[1]["sha"].clone();
    let err = ExtensionHost::builder(&kinds)
        .build()
        .call(Ports::new(&mut store, support::context()), "doc.get", get)
        .unwrap_err();
    assert_eq!(
        revisions(&page)[1]["problem"],
        ExtensionError::from(err).message
    );
}

#[test]
fn what_is_not_committed_is_said_and_is_no_entry() {
    let mut store = MemoryStore::new();
    let committed = write(&mut store, ACTIVE, &widget("A", ""));
    assert_eq!(history(&mut store)["uncommitted"], false);

    store
        .write(&path(ACTIVE), widget("A", "Edited.\n"))
        .unwrap();
    let page = history(&mut store);
    assert_eq!(page["uncommitted"], true);
    assert_eq!(each(&page, "sha"), [&committed]);
    store.discard();

    stage_move(&mut store, ACTIVE, ARCHIVE);
    let page = history(&mut store);
    assert_eq!(page["uncommitted"], true);
    assert_eq!(page["path"], ARCHIVE);
    assert_eq!(each(&page, "sha"), [&committed]);
    store.discard();

    store.delete(&path(ACTIVE)).unwrap();
    let page = history(&mut store);
    assert_eq!(page["uncommitted"], true);
    assert_eq!(page["path"], Value::Null);
    store.discard();
    assert_eq!(history(&mut store)["uncommitted"], false);
}

#[test]
fn a_document_never_committed_has_no_revision() {
    let mut store = MemoryStore::new();
    write(&mut store, "projects/p/widgets/b.md", &widget("B", ""));
    store.write(&path(ACTIVE), widget("A", "")).unwrap();
    let page = history(&mut store);
    assert_eq!(page["uncommitted"], true);
    assert_eq!(page["path"], ACTIVE);
    assert_eq!(page["revisions"], json!([]));
    assert_eq!(page["next"], Value::Null);
}

#[test]
fn a_deleted_document_still_has_its_history_and_one_that_never_was_has_none() {
    let mut store = MemoryStore::new();
    write(&mut store, ACTIVE, &widget("A", ""));
    delete(&mut store, ACTIVE);
    let page = history(&mut store);
    assert_eq!(page["path"], Value::Null);
    assert_eq!(page["uncommitted"], false);
    assert_eq!(revisions(&page).len(), 2);

    let never = json!({ "project": "p", "kind": "widget", "id": "never" });
    assert_eq!(call(&mut store, never).unwrap(), Value::Null);
}

#[test]
fn a_reference_that_names_no_document_is_refused() {
    let mut store = MemoryStore::new();
    write(&mut store, ACTIVE, &widget("A", ""));
    for (project, kind, id) in [
        ("p", "widget", "a/b"),
        ("p", "gadget", "a"),
        ("../p", "widget", "a"),
    ] {
        let input = json!({ "project": project, "kind": kind, "id": id });
        let err = call(&mut store, input).unwrap_err();
        assert_eq!(err.class, ErrorClass::InvalidInput, "{err}");
    }
}

#[test]
fn a_store_without_history_has_none() {
    let dir = TempDir::new().unwrap();
    let mut store = FsStore::new(dir.path());
    store.write(&path(ACTIVE), widget("A", "")).unwrap();
    store.commit().unwrap();
    let err = call(&mut store, input()).unwrap_err();
    assert_eq!(err.class, ErrorClass::NotFound);
    assert!(err.message.contains("no history available"), "{err}");
}

#[test]
fn the_pages_of_a_long_history_give_each_revision_once_and_their_diffs_chain() {
    let mut store = MemoryStore::new();
    let mut written: Vec<(String, String)> = (0..45)
        .map(|n| {
            let lines: String = (0..n).map(|line| format!("{line} of {n}\n")).collect();
            let text = widget("A", &lines);
            (write(&mut store, ACTIVE, &text), text)
        })
        .collect();
    written.reverse();

    let mut page = history(&mut store);
    let mut sizes = Vec::new();
    let mut listed = Vec::new();
    loop {
        sizes.push(revisions(&page).len());
        listed.extend(revisions(&page).to_vec());
        if page["next"].is_null() {
            break;
        }
        assert_eq!(page["next"], listed.last().unwrap()["sha"]);
        page = page_after(&mut store, &page["next"]).unwrap();
    }
    assert_eq!(sizes, [20, 20, 5]);
    assert_eq!(listed.len(), written.len());
    for (at, (sha, text)) in written.iter().enumerate() {
        assert_eq!(listed[at]["sha"], **sha);
        let older = written.get(at + 1).map_or("", |(_, text)| text);
        assert_eq!(undone(text, listed[at]["diff"].as_str().unwrap()), older);
    }

    // Nothing is older than the oldest.
    let end = page_after(&mut store, &listed[44]["sha"]).unwrap();
    assert_eq!(end["revisions"], json!([]));
    assert_eq!(end["next"], Value::Null);
}

#[test]
fn large_diffs_end_a_page_early_and_none_is_cut() {
    let mut store = MemoryStore::new();
    // Each revision replaces all lines: a diff of both texts.
    let text = |n: usize, bytes: usize| format!("{n} {}\n", "x".repeat(98)).repeat(bytes / 100);
    let mebibyte = 1024 * 1024;
    let sizes = [100_000, 200_000, 200_000, 200_000, 2 * mebibyte, 100];
    let shas: Vec<String> = sizes
        .iter()
        .enumerate()
        .map(|(n, bytes)| write(&mut store, ACTIVE, &text(n, *bytes)))
        .collect();

    let newest = history(&mut store);
    // Over the limit alone, and a page of its own.
    assert_eq!(each(&newest, "sha"), [&shas[5]]);
    let large = page_after(&mut store, &newest["next"]).unwrap();
    assert_eq!(each(&large, "sha"), [&shas[4]]);
    let diff = revisions(&large)[0]["diff"].as_str().unwrap();
    assert!(diff.len() > 2 * mebibyte, "{}", diff.len());
    let rest = page_after(&mut store, &large["next"]).unwrap();
    assert_eq!(each(&rest, "sha"), [&shas[3], &shas[2]]);
    let last = page_after(&mut store, &rest["next"]).unwrap();
    assert_eq!(each(&last, "sha"), [&shas[1], &shas[0]]);
    assert_eq!(last["next"], Value::Null);
}

#[test]
fn a_page_after_a_commit_that_is_not_the_document_s_is_refused() {
    let mut store = MemoryStore::new();
    write(&mut store, ACTIVE, &widget("A", ""));
    let other = write(&mut store, "projects/p/widgets/b.md", &widget("B", ""));
    for before in [other.as_str(), "--all", ""] {
        let err = page_after(&mut store, &json!(before)).unwrap_err();
        assert_eq!(err.code, "kernel.unknown-revision");
        assert_eq!(err.class, ErrorClass::InvalidInput);
    }
}
