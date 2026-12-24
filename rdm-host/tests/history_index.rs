//! [`HistoryIndex`] over a made-up commit log: when the history is walked,
//! what is read again after HEAD moves, and what a failure leaves behind.
//! Its answers over real histories are compared with git's in
//! `rdm-store-git/tests/history_index.rs`.

mod support;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use rdm_host::{Error as HostError, ExtensionHost, HistoryIndex, LastChange, LastChanges, Ports};
use rdm_kernel::commit_log::{CommitLog, LoggedChange, LoggedCommit};
use rdm_kernel::store::{MemoryStore, RelPath, Revision, Store};
use rdm_kernel::{Error, Result};
use serde_json::json;
use support::{
    CountingStore, ScriptedExtension, context, failure, gadget, kinds, widget, widget_doc,
};

/// A door a call waits at while it is shut.
#[derive(Default)]
struct Door {
    shut: Mutex<bool>,
    waiting: Mutex<usize>,
    changed: Condvar,
    came: Condvar,
}

impl Door {
    fn shut(&self) {
        *self.shut.lock().unwrap() = true;
    }

    fn open(&self) {
        *self.shut.lock().unwrap() = false;
        self.changed.notify_all();
    }

    fn pass(&self) {
        *self.waiting.lock().unwrap() += 1;
        self.came.notify_all();
        let mut shut = self.shut.lock().unwrap();
        while *shut {
            shut = self.changed.wait(shut).unwrap();
        }
        drop(shut);
        *self.waiting.lock().unwrap() -= 1;
    }

    /// Returns once a call waits here.
    fn reached(&self) {
        let waiting = self.waiting.lock().unwrap();
        let limit = Duration::from_secs(20);
        let (_waiting, late) = self
            .came
            .wait_timeout_while(waiting, limit, |waiting| *waiting == 0)
            .unwrap();
        assert!(!late.timed_out(), "nothing came to the door");
    }
}

#[derive(Clone)]
struct MadeCommit {
    parents: Vec<String>,
    files: BTreeMap<String, String>,
    at: usize,
}

/// What the next call of a kind does instead of answering.
#[derive(Clone, Copy)]
enum Fault {
    Fails,
    Panics,
}

#[derive(Default)]
struct Repo {
    head: Option<String>,
    /// In the order they were made, so parents come first.
    commits: Vec<(String, MadeCommit)>,
    /// The commits dropped since.
    lost: BTreeSet<String>,
    /// The commit a shallow history ends at: it reads as one without parents.
    cut: Option<String>,
    faults: Vec<Fault>,
    /// Each `is_ancestor` and `commits` call.
    calls: Vec<String>,
}

/// A commit log a test writes. The id of a content is its text.
#[derive(Default)]
struct MadeLog {
    repo: Mutex<Repo>,
    commits_door: Door,
    ancestry_door: Door,
}

impl MadeLog {
    /// Commits `files`, the whole tree, as `sha` on `parents`, and moves HEAD
    /// there.
    fn commit(&self, sha: &str, parents: &[&str], files: &[(&str, &str)]) {
        let mut repo = self.repo.lock().unwrap();
        let commit = MadeCommit {
            parents: parents.iter().map(ToString::to_string).collect(),
            files: files
                .iter()
                .map(|(path, text)| (path.to_string(), text.to_string()))
                .collect(),
            at: repo.commits.len(),
        };
        repo.commits.push((sha.to_string(), commit));
        repo.head = Some(sha.to_string());
    }

    fn set_head(&self, sha: &str) {
        self.repo.lock().unwrap().head = Some(sha.to_string());
    }

    fn lose(&self, sha: &str) {
        self.repo.lock().unwrap().lost.insert(sha.to_string());
    }

    /// Makes the history a shallow one that ends at `sha`.
    fn cut(&self, sha: &str) {
        self.repo.lock().unwrap().cut = Some(sha.to_string());
    }

    /// Brings the commits before the cut.
    fn deepen(&self) {
        self.repo.lock().unwrap().cut = None;
    }

    fn fault(&self, fault: Fault) {
        self.repo.lock().unwrap().faults.push(fault);
    }

    /// The calls since the last time this was asked.
    fn calls(&self) -> Vec<String> {
        std::mem::take(&mut self.repo.lock().unwrap().calls)
    }
}

impl Repo {
    fn get(&self, sha: &str) -> &MadeCommit {
        &self.commits.iter().find(|(id, _)| id == sha).unwrap().1
    }

    /// The parents commit `sha` reads as having.
    fn parents(&self, sha: &str) -> &[String] {
        if self.cut.as_deref() == Some(sha) {
            return &[];
        }
        &self.get(sha).parents
    }

    fn reachable(&self, sha: &str) -> BTreeSet<String> {
        let mut found = BTreeSet::new();
        let mut next = vec![sha.to_string()];
        while let Some(sha) = next.pop() {
            next.extend(self.parents(&sha).iter().cloned());
            found.insert(sha);
        }
        found
    }
}

fn changes(from: &BTreeMap<String, String>, to: &BTreeMap<String, String>) -> Vec<LoggedChange> {
    let paths: BTreeSet<&String> = from.keys().chain(to.keys()).collect();
    paths
        .into_iter()
        .filter(|path| from.get(*path) != to.get(*path))
        .map(|path| LoggedChange {
            path: path.clone(),
            content: to.get(path).cloned(),
        })
        .collect()
}

impl CommitLog for MadeLog {
    fn head(&self) -> Result<Option<String>> {
        Ok(self.repo.lock().unwrap().head.clone())
    }

    fn is_ancestor(&self, ancestor: &str, descendant: &str) -> Result<bool> {
        self.ancestry_door.pass();
        let mut repo = self.repo.lock().unwrap();
        repo.calls
            .push(format!("is_ancestor {ancestor} {descendant}"));
        Ok(!repo.lost.contains(ancestor) && repo.reachable(descendant).contains(ancestor))
    }

    fn commits(&self, head: &str, since: Option<&str>) -> Result<Vec<LoggedCommit>> {
        let fault = {
            let mut repo = self.repo.lock().unwrap();
            let since = since.unwrap_or("the start");
            repo.calls.push(format!("commits {since}..{head}"));
            repo.faults.pop()
        };
        self.commits_door.pass();
        match fault {
            Some(Fault::Fails) => return Err(Error::Git("the disk is on fire".to_string())),
            Some(Fault::Panics) => panic!("the made-up log panics"),
            None => {}
        }
        let repo = self.repo.lock().unwrap();
        let mut wanted = repo.reachable(head);
        for sha in since.map(|since| repo.reachable(since)).unwrap_or_default() {
            wanted.remove(&sha);
        }
        let commits = repo.commits.iter().filter(|(sha, _)| wanted.contains(sha));
        let logged = commits.map(|(sha, commit)| {
            let parents = repo.parents(sha);
            LoggedCommit {
                revision: revision(sha, commit.at),
                parents: parents.to_vec(),
                changes: if parents.is_empty() {
                    vec![changes(&BTreeMap::new(), &commit.files)]
                } else {
                    let parents = parents.iter();
                    parents
                        .map(|parent| changes(&repo.get(parent).files, &commit.files))
                        .collect()
                },
            }
        });
        Ok(logged.collect())
    }

    fn content_id(&self, text: &str) -> Result<String> {
        Ok(text.to_string())
    }
}

/// Commit `sha`, made `at` seconds past noon.
fn revision(sha: &str, at: usize) -> Revision {
    Revision {
        sha: sha.to_string(),
        committed_at: format!("2026-06-01T12:00:{at:02}Z").parse().unwrap(),
        summary: format!("commit {sha}"),
    }
}

fn path(path: &str) -> RelPath {
    RelPath::new(path).unwrap()
}

/// Documents of one layout each.
fn documents(paths: &[&str]) -> Vec<Vec<RelPath>> {
    paths.iter().map(|at| vec![path(at)]).collect()
}

/// A store holding `files`, nothing staged.
fn store(files: &[(&str, &str)]) -> MemoryStore {
    MemoryStore::with_contents(files.to_vec())
}

/// The commit of each answer, `-` for none, with `*` for an uncommitted one.
fn brief(changes: &[LastChange]) -> Vec<String> {
    changes
        .iter()
        .map(|change| {
            let sha = change.commit.as_ref().map_or("-", |commit| &commit.sha);
            let mark = if change.uncommitted { "*" } else { "" };
            format!("{sha}{mark}")
        })
        .collect()
}

/// One read: the answers, or `None` while the history is read.
fn read(index: &HistoryIndex, store: &impl Store, paths: &[&str]) -> Option<Vec<String>> {
    match index.read(store, &documents(paths)).unwrap() {
        LastChanges::Known(changes) => Some(brief(&changes)),
        LastChanges::Reading => None,
        LastChanges::NotIndexed => panic!("an index is there"),
    }
}

/// Reads until the first walk is done.
fn wait(index: &HistoryIndex, store: &impl Store, paths: &[&str]) -> Vec<String> {
    let by = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(answers) = read(index, store, paths) {
            return answers;
        }
        assert!(Instant::now() < by, "the walk never ended");
        thread::sleep(Duration::from_millis(1));
    }
}

/// Reads until one fails, and returns its message.
fn wait_failure(index: &HistoryIndex, store: &impl Store) -> String {
    let by = Instant::now() + Duration::from_secs(20);
    loop {
        match index.read(store, &documents(&["a"])) {
            Err(error) => return error.to_string(),
            Ok(LastChanges::Reading) => {}
            Ok(other) => panic!("{other:?}"),
        }
        assert!(Instant::now() < by, "the walk never failed");
        thread::sleep(Duration::from_millis(1));
    }
}

/// A log of two commits: `one` adds `a` and `b`, `two` edits `b`.
fn two_commits() -> (Arc<MadeLog>, HistoryIndex) {
    let log = Arc::new(MadeLog::default());
    log.commit("one", &[], &[("a", "a1"), ("b", "b1")]);
    log.commit("two", &["one"], &[("a", "a1"), ("b", "b2")]);
    let index = HistoryIndex::new(log.clone());
    (log, index)
}

const TWO: [(&str, &str); 2] = [("a", "a1"), ("b", "b2")];

#[test]
fn starting_returns_at_once_and_concurrent_reads_begin_one_walk() {
    let (log, index) = two_commits();
    log.commits_door.shut();
    index.start();
    index.start();
    log.commits_door.reached();
    let store = store(&TWO);
    thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| assert_eq!(read(&index, &store, &["a"]), None));
        }
    });
    log.commits_door.open();
    assert_eq!(wait(&index, &store, &["a", "b"]), ["one", "two"]);
    assert_eq!(log.calls(), ["commits the start..two"]);
}

#[test]
fn the_first_read_begins_the_walk_when_nothing_did() {
    let (log, index) = two_commits();
    let store = store(&TWO);
    assert_eq!(read(&index, &store, &["a"]), None);
    assert_eq!(wait(&index, &store, &["a", "b"]), ["one", "two"]);
    assert_eq!(log.calls(), ["commits the start..two"]);
}

#[test]
fn while_head_stays_no_read_walks_the_history() {
    let (log, index) = two_commits();
    let store = store(&TWO);
    wait(&index, &store, &["a"]);
    log.calls();
    for _ in 0..50 {
        let answers = read(&index, &store, &["b", "a", "never", "b"]);
        assert_eq!(answers.unwrap(), ["two", "one", "-", "two"]);
    }
    assert_eq!(log.calls(), [""; 0]);
}

#[test]
fn the_next_read_after_a_commit_takes_in_that_commit_alone() {
    let (log, index) = two_commits();
    wait(&index, &store(&TWO), &["a"]);
    log.calls();
    log.commit("three", &["two"], &[("a", "a3"), ("b", "b2")]);
    log.commit("four", &["three"], &[("a", "a3"), ("c", "c4")]);
    let store = store(&[("a", "a3"), ("c", "c4")]);
    let answers = read(&index, &store, &["a", "b", "c"]);
    assert_eq!(answers.unwrap(), ["three", "four", "four"]);
    assert_eq!(log.calls(), ["is_ancestor two four", "commits two..four"]);
}

#[test]
fn reads_that_find_head_moved_together_read_the_new_commits_once() {
    let (log, index) = two_commits();
    wait(&index, &store(&TWO), &["a"]);
    log.calls();
    log.commit("three", &["two"], &[("a", "a3"), ("b", "b2")]);
    let store = store(&[("a", "a3"), ("b", "b2")]);
    log.commits_door.shut();
    thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| assert_eq!(read(&index, &store, &["a"]).unwrap(), ["three"]));
        }
        log.commits_door.reached();
        log.commits_door.open();
    });
    assert_eq!(log.calls(), ["is_ancestor two three", "commits two..three"]);
}

/// A colleague merged `mine` into their line, and HEAD went forward to that
/// merge: a file neither side touched since is then told by their line, and
/// so is one that both had changed to the same text.
#[test]
fn an_older_commit_can_become_the_last_one_after_a_merge() {
    let log = Arc::new(MadeLog::default());
    log.commit("base", &[], &[("a", "a0"), ("b", "b0")]);
    log.commit("theirs", &["base"], &[("a", "a1"), ("b", "b0")]);
    log.commit("mine", &["base"], &[("a", "a1"), ("b", "b0"), ("c", "c1")]);
    let files = [("a", "a1"), ("b", "b0"), ("c", "c1")];
    let index = HistoryIndex::new(log.clone());
    let store = store(&files);
    let paths = ["a", "b", "c"];
    assert_eq!(wait(&index, &store, &paths), ["mine", "base", "mine"]);
    log.calls();
    log.commit("merge", &["theirs", "mine"], &files);
    let answers = read(&index, &store, &paths);
    assert_eq!(answers.unwrap(), ["theirs", "base", "mine"]);
    assert_eq!(
        log.calls(),
        ["is_ancestor mine merge", "commits mine..merge"]
    );
}

#[test]
fn a_head_that_moved_during_the_walk_is_caught_up_with() {
    let (log, index) = two_commits();
    log.commits_door.shut();
    index.start();
    log.commits_door.reached();
    log.commit("three", &["two"], &[("a", "a3"), ("b", "b2")]);
    let store = store(&[("a", "a3"), ("b", "b2")]);
    log.commits_door.open();
    assert_eq!(wait(&index, &store, &["a", "b"]), ["three", "two"]);
    assert_eq!(
        log.calls(),
        [
            "commits the start..two",
            "is_ancestor two three",
            "commits two..three"
        ]
    );
}

#[test]
fn a_head_that_does_not_descend_from_the_old_one_is_walked_afresh() {
    let (log, index) = two_commits();
    wait(&index, &store(&TWO), &["a"]);
    log.calls();
    log.commit("other", &["one"], &[("a", "a1"), ("b", "b9")]);
    let store = store(&[("a", "a1"), ("b", "b9")]);
    assert_eq!(read(&index, &store, &["b"]), None);
    assert_eq!(wait(&index, &store, &["a", "b"]), ["one", "other"]);
    assert_eq!(
        log.calls(),
        ["is_ancestor two other", "commits the start..other"]
    );
    // Back to an ancestor.
    log.set_head("one");
    assert_eq!(read(&index, &store, &["b"]), None);
    assert_eq!(wait(&index, &store, &["a", "b"]), ["one", "one*"]);
}

#[test]
fn an_old_head_the_repository_lost_is_walked_afresh() {
    let (log, index) = two_commits();
    let files = store(&TWO);
    wait(&index, &files, &["a"]);
    log.commit("other", &["one"], &TWO);
    log.lose("two");
    assert_eq!(read(&index, &files, &["b"]), None);
    assert_eq!(wait(&index, &files, &["a", "b"]), ["one", "other"]);
}

/// The history was a shallow one that ended at `three`, and was deepened
/// after the walk. `side` was made on `two`, which the log takes as read with
/// `three` and never gave: the chain of `b` would end there, without a commit.
#[test]
fn a_new_commit_on_one_that_was_never_read_is_walked_afresh() {
    let (log, index) = two_commits();
    log.commit("three", &["two"], &[("a", "a3"), ("b", "b2")]);
    log.cut("three");
    let paths = ["a", "b", "c"];
    let shallow = store(&[("a", "a3"), ("b", "b2")]);
    assert_eq!(wait(&index, &shallow, &paths), ["three", "three", "-"]);
    log.calls();

    log.deepen();
    log.commit("side", &["two"], &[("a", "a1"), ("b", "b2"), ("c", "c1")]);
    let files = [("a", "a3"), ("b", "b2"), ("c", "c1")];
    log.commit("merge", &["side", "three"], &files);
    let store = store(&files);
    assert_eq!(read(&index, &store, &paths), None);
    let answers = wait(&index, &store, &paths);
    assert_eq!(answers, ["three", "two", "side"]);
    assert_eq!(
        log.calls(),
        [
            "is_ancestor three merge",
            "commits three..merge",
            "commits the start..merge"
        ]
    );
    let fresh = HistoryIndex::new(log);
    assert_eq!(wait(&fresh, &store, &paths), answers);
}

/// The first read finds that the history must be walked again while others
/// wait for their turn: they go on without waiting for that walk.
#[test]
fn a_read_waiting_for_its_turn_does_not_wait_for_a_walk() {
    let (log, index) = two_commits();
    let store = store(&TWO);
    wait(&index, &store, &["a"]);
    log.commit("other", &["one"], &TWO);
    log.ancestry_door.shut();
    log.commits_door.shut();
    thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| assert_eq!(read(&index, &store, &["a"]), None));
        }
        log.ancestry_door.reached();
        log.ancestry_door.open();
        // Leaving the scope waits for every read, with the walk held.
    });
    log.commits_door.open();
    assert_eq!(wait(&index, &store, &["b"]), ["other"]);
}

#[test]
fn a_walk_that_fails_is_reported_once_and_tried_again() {
    let (log, index) = two_commits();
    let store = store(&TWO);
    log.fault(Fault::Fails);
    index.start();
    assert!(wait_failure(&index, &store).contains("the disk is on fire"));
    assert_eq!(read(&index, &store, &["a"]), None);
    assert_eq!(wait(&index, &store, &["a"]), ["one"]);
}

#[test]
fn a_walk_that_panics_is_a_failed_walk() {
    let (log, index) = two_commits();
    let store = store(&TWO);
    log.fault(Fault::Panics);
    index.start();
    assert!(wait_failure(&index, &store).contains("a bug in rdm"));
    assert_eq!(wait(&index, &store, &["a"]), ["one"]);
}

#[test]
fn new_commits_that_cannot_be_read_leave_the_index_as_it_was() {
    let (log, index) = two_commits();
    wait(&index, &store(&TWO), &["a"]);
    log.commit("three", &["two"], &[("a", "a3"), ("b", "b2")]);
    let store = store(&[("a", "a3"), ("b", "b2")]);
    log.fault(Fault::Fails);
    index.read(&store, &documents(&["a"])).unwrap_err();
    log.calls();
    assert_eq!(read(&index, &store, &["a", "b"]).unwrap(), ["three", "two"]);
    assert_eq!(log.calls(), ["is_ancestor two three", "commits two..three"]);
}

#[test]
fn before_the_first_commit_nothing_is_walked() {
    let log = Arc::new(MadeLog::default());
    let index = HistoryIndex::new(log.clone());
    index.start();
    let store = store(&[("a", "a1")]);
    assert_eq!(read(&index, &store, &["a", "b"]).unwrap(), ["-*", "-"]);
    assert_eq!(log.calls(), [""; 0]);
    log.commit("one", &[], &[("a", "a1")]);
    assert_eq!(wait(&index, &store, &["a"]), ["one"]);
}

#[test]
fn a_document_that_differs_from_head_is_uncommitted() {
    let (_, index) = two_commits();
    let mut store = store(&[("a", "a1"), ("b", "b1"), ("c", "c1")]);
    let paths = ["a", "b", "c", "d"];
    assert_eq!(wait(&index, &store, &paths), ["one", "two*", "-*", "-"]);
    // What this call staged, too.
    store.delete(&path("a")).unwrap();
    store.write(&path("b"), "b2".to_string()).unwrap();
    store.delete(&path("c")).unwrap();
    assert_eq!(
        read(&index, &store, &paths).unwrap(),
        ["one*", "two", "-", "-"]
    );
}

#[test]
fn a_document_of_several_layouts_has_the_latest_commit_of_them() {
    let log = Arc::new(MadeLog::default());
    log.commit("made", &[], &[("live/x", "x"), ("live/y", "y")]);
    log.commit("archived", &["made"], &[("old/x", "x"), ("live/y", "y")]);
    let index = HistoryIndex::new(log);
    let ask = |index: &HistoryIndex, store: &MemoryStore| {
        let of = |id: &str| vec![path(&format!("live/{id}")), path(&format!("old/{id}"))];
        match index.read(store, &[of("x"), of("y")]).unwrap() {
            LastChanges::Known(changes) => brief(&changes),
            other => panic!("{other:?}"),
        }
    };
    let mut store = store(&[("old/x", "x"), ("live/y", "y")]);
    wait(&index, &store, &["old/x"]);
    assert_eq!(ask(&index, &store), ["archived", "made"]);
    // Moved, not committed: neither path is as HEAD has it.
    store.delete(&path("live/y")).unwrap();
    store.write(&path("old/y"), "y".to_string()).unwrap();
    assert_eq!(ask(&index, &store), ["archived", "made*"]);
}

#[test]
fn a_file_is_read_once_while_it_stays_as_it_is() {
    let (_, index) = two_commits();
    let mut store = CountingStore::new(store(&TWO));
    wait(&index, &store, &["a", "b"]);
    let before = store.reads();
    for _ in 0..5 {
        read(&index, &store, &["a", "b"]).unwrap();
    }
    assert_eq!(store.reads(), before);
    store.write(&path("a"), "a9".to_string()).unwrap();
    store.commit().unwrap();
    assert_eq!(read(&index, &store, &["a", "b"]).unwrap(), ["one*", "two"]);
    assert_eq!(store.reads(), before + 1);
}

/// Of an archived document too. What a call staged is uncommitted for that
/// call, and no other sees it.
#[test]
fn an_operation_asks_through_its_host() {
    let log = Arc::new(MadeLog::default());
    let (live, old) = ("projects/p/widgets/a.md", "projects/p/archive/widgets/c.md");
    let text = "---\ntitle: A\n---\n";
    log.commit("one", &[], &[(live, text), (old, text)]);
    let index = HistoryIndex::new(log);
    let mut files = store(&[(live, text), (old, text)]);
    let extension = ScriptedExtension::new("alpha")
        .op("alpha.ask", false, |_, host| {
            let docs = ["a", "c", "never"].map(widget);
            let known = host.last_changes("p", &docs)?;
            let invalid = host.last_changes("p", &[widget("a"), gadget("g")]);
            assert!(
                matches!(invalid, Err(HostError::InvalidDocRef { doc }) if doc == "gadget/g"),
                "whether or not there is an index"
            );
            Ok(match known {
                LastChanges::Known(changes) => json!(brief(&changes)),
                other => json!(format!("{other:?}")),
            })
        })
        .op("alpha.write", true, |_, host| {
            host.put("p", &widget("a"), &widget_doc("Changed"))?;
            let LastChanges::Known(changes) = host.last_changes("p", &[widget("a")])? else {
                panic!("the walk is done");
            };
            assert_eq!(brief(&changes), ["one*"]);
            Err(failure("it gave up"))
        });
    let kinds = kinds();
    let mut host = ExtensionHost::builder(&kinds)
        .extension(extension.boxed())
        .build();
    let mut ask = |index: Option<&HistoryIndex>, op: &str| {
        let mut ports = Ports::new(&mut files, context());
        if let Some(index) = index {
            ports = ports.with_history(index);
        }
        Ok::<_, HostError>(host.call(ports, op, json!({}))?.output)
    };
    assert_eq!(ask(None, "alpha.ask").unwrap(), "NotIndexed");
    let by = Instant::now() + Duration::from_secs(20);
    while ask(Some(&index), "alpha.ask").unwrap() == "Reading" {
        assert!(Instant::now() < by, "the walk never ended");
    }
    let known = json!(["one", "one", "-"]);
    assert_eq!(ask(Some(&index), "alpha.ask").unwrap(), known);
    ask(Some(&index), "alpha.write").unwrap_err();
    assert_eq!(ask(Some(&index), "alpha.ask").unwrap(), known);
}
