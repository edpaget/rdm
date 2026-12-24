//! `rdm_host::HistoryIndex` over real git histories: its answers are the ones
//! `git log` gives path by path, whatever the shape of the history and
//! however HEAD came to where it is, and it reads no commit twice.

#[path = "../../rdm-git/src/git_test_support.rs"]
mod git_test_support;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use git_test_support::{git, git_command};
use rdm_host::{HistoryIndex, LastChange, LastChanges};
use rdm_kernel::commit_log::{CommitLog, LoggedCommit};
use rdm_kernel::history::revisions;
use rdm_kernel::kind::{DocRef, KindHooks, KindRegistry, KindSpec, Layout, Roles};
use rdm_kernel::store::repo::PullOutcome;
use rdm_kernel::store::{RelPath, Revision, Store, VersionedStore};
use rdm_kernel::{Result, SessionId};
use rdm_store_git::{GitCommitLog, GitStore};
use tempfile::TempDir;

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

fn active(id: &str) -> String {
    format!("projects/p/widgets/{id}.md")
}

fn archived(id: &str) -> String {
    format!("projects/p/archive/widgets/{id}.md")
}

fn rel(path: &str) -> RelPath {
    RelPath::new(path).unwrap()
}

/// A plan repo in a directory, one level below its `TempDir`.
struct Repo {
    _dir: TempDir,
    root: PathBuf,
}

impl Repo {
    fn at(root: PathBuf, dir: TempDir) -> Repo {
        for (key, value) in [("user.name", "test"), ("user.email", "test@test.com")] {
            git(&root, &["config", key, value]);
        }
        git(&root, &["config", "commit.gpgSign", "false"]);
        Repo { _dir: dir, root }
    }

    fn new() -> Repo {
        let dir = TempDir::new().unwrap();
        let root = dir.path().join("plan");
        std::fs::create_dir(&root).unwrap();
        git(&root, &["init", "-b", "main"]);
        Repo::at(root, dir)
    }

    /// A clone of `origin`, whose pushes go there.
    fn clone_of(origin: &Path) -> Repo {
        let dir = TempDir::new().unwrap();
        let origin = origin.to_str().unwrap();
        git(dir.path(), &["clone", origin, "plan"]);
        let root = dir.path().join("plan");
        Repo::at(root, dir)
    }

    /// A clone of `origin` that has its last commit alone. The URL is what
    /// makes git heed the depth of a clone from a directory.
    fn shallow_clone_of(origin: &Path) -> Repo {
        let dir = TempDir::new().unwrap();
        let origin = format!("file://{}", origin.display());
        git(dir.path(), &["clone", "--depth", "1", &origin, "plan"]);
        let root = dir.path().join("plan");
        Repo::at(root, dir)
    }

    fn git(&self, args: &[&str]) -> String {
        let output = git(&self.root, args);
        String::from_utf8(output.stdout).unwrap().trim().to_string()
    }

    /// The store of session `id`.
    fn session(&self, id: &str) -> GitStore {
        let id = SessionId::new(id).unwrap();
        GitStore::new(&self.root).unwrap().with_session_id(id)
    }

    fn store(&self) -> GitStore {
        self.session("reader")
    }

    fn write(&self, path: &str, text: &str) {
        let at = self.root.join(path);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, text).unwrap();
    }

    fn remove(&self, path: &str) {
        std::fs::remove_file(self.root.join(path)).unwrap();
    }

    fn rename(&self, from: &str, to: &str) {
        let text = std::fs::read_to_string(self.root.join(from)).unwrap();
        self.remove(from);
        self.write(to, &text);
    }

    /// Commits the whole working tree and returns the commit's id.
    fn commit(&self, message: &str) -> String {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-m", message]);
        self.git(&["rev-parse", "HEAD"])
    }

    fn commit_file(&self, path: &str, text: &str) -> String {
        self.write(path, text);
        self.commit(&format!("write {path}"))
    }

    fn log(&self) -> Arc<ReadLog> {
        Arc::new(ReadLog {
            git: GitCommitLog::open(&self.root).unwrap(),
            read: Mutex::default(),
        })
    }

    /// An index that has read the whole history, and its log.
    fn index(&self) -> (HistoryIndex, Arc<ReadLog>) {
        let log = self.log();
        let index = HistoryIndex::new(log.clone());
        wait(&index, &self.store(), &[]);
        log.read();
        (index, log)
    }
}

/// The git log, which records how many commits each read returned.
struct ReadLog {
    git: GitCommitLog,
    read: Mutex<Vec<usize>>,
}

impl ReadLog {
    /// How many commits each read since the last time returned.
    fn read(&self) -> Vec<usize> {
        std::mem::take(&mut self.read.lock().unwrap())
    }
}

impl CommitLog for ReadLog {
    fn head(&self) -> Result<Option<String>> {
        self.git.head()
    }

    fn is_ancestor(&self, ancestor: &str, descendant: &str) -> Result<bool> {
        self.git.is_ancestor(ancestor, descendant)
    }

    fn commits(&self, head: &str, since: Option<&str>) -> Result<Vec<LoggedCommit>> {
        let commits = self.git.commits(head, since)?;
        self.read.lock().unwrap().push(commits.len());
        Ok(commits)
    }

    fn content_id(&self, text: &str) -> Result<String> {
        self.git.content_id(text)
    }
}

/// The paths of widgets `ids`, as the index is asked for them.
fn widgets(ids: &[&str]) -> Vec<Vec<RelPath>> {
    ids.iter()
        .map(|id| vec![rel(&active(id)), rel(&archived(id))])
        .collect()
}

/// One read for widgets `ids`; `None` while the history is walked.
fn ask(index: &HistoryIndex, store: &impl Store, ids: &[&str]) -> Option<Vec<LastChange>> {
    match index.read(store, &widgets(ids)).unwrap() {
        LastChanges::Known(changes) => Some(changes),
        LastChanges::Reading => None,
        LastChanges::NotIndexed => panic!("an index is there"),
    }
}

/// Reads until the walk is done.
fn wait(index: &HistoryIndex, store: &impl Store, ids: &[&str]) -> Vec<LastChange> {
    let by = Instant::now() + Duration::from_secs(60);
    loop {
        if let Some(changes) = ask(index, store, ids) {
            return changes;
        }
        assert!(Instant::now() < by, "the walk never ended");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// The commit ids of `changes`, `-` for none, with `*` for an uncommitted
/// document.
fn brief(changes: &[LastChange]) -> Vec<String> {
    changes
        .iter()
        .map(|change| {
            let sha = change.commit.as_ref().map_or("-", |commit| &commit.sha);
            format!("{sha}{}", if change.uncommitted { "*" } else { "" })
        })
        .collect()
}

/// The newest entry of widget `id`'s own history.
fn newest(store: &GitStore, id: &str) -> Option<Revision> {
    let mut kinds = KindRegistry::new();
    kinds.register(WIDGET).unwrap();
    let history = revisions(&kinds, store, "p", &DocRef::new("widget", id)).unwrap();
    history.last().map(|entry| entry.revision().clone())
}

/// Requires that `index` has, for each of widgets `ids`, the newest entry of
/// the document's own history.
fn agrees(index: &HistoryIndex, store: &GitStore, ids: &[&str], case: &str) {
    let known = wait(index, store, ids);
    for (id, change) in ids.iter().zip(known) {
        assert_eq!(change.commit, newest(store, id), "{case}, widget {id}");
        assert!(!change.uncommitted, "{case}, widget {id}");
    }
}

// Every shape of history.

/// The `splitmix64` generator.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn below(&mut self, bound: usize) -> usize {
        usize::try_from(self.next() % bound as u64).unwrap()
    }

    fn one_in(&mut self, chances: usize) -> bool {
        self.below(chances) == 0
    }

    fn of<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len())]
    }
}

type Tree = BTreeMap<String, String>;

const IDS: [&str; 5] = ["a", "b", "c", "d", "e"];
/// Few, so that a change is often a change back.
const TEXTS: [&str; 3] = ["one\n", "two\n", "three\n"];

/// Changes `tree` at one widget: writes it, deletes it, or moves it between
/// its layouts.
fn change(random: &mut Random, tree: &mut Tree) {
    let id = *random.of(&IDS);
    let (here, there) = (active(id), archived(id));
    match random.below(5) {
        0 => {
            tree.remove(&here);
            tree.remove(&there);
        }
        1 | 2 if tree.contains_key(&here) || tree.contains_key(&there) => {
            if let Some(text) = tree.remove(&here) {
                tree.insert(there, text);
            } else if let Some(text) = tree.remove(&there) {
                tree.insert(here, text);
            }
        }
        _ => {
            let at = if tree.contains_key(&there) {
                there
            } else {
                here
            };
            tree.insert(at, random.of(&TEXTS).to_string());
        }
    }
}

/// A history of 50 commits as a `git fast-import` stream onto `main`: a third
/// are merges of two to four parents, each of whose paths is as one of the
/// parents has it or as none does; a few but the last begin a line of their
/// own; and one date in four is not after the one before.
fn random_history(seed: u64) -> String {
    let mut random = Random(seed);
    let mut stream = String::new();
    let mut trees: Vec<Tree> = Vec::new();
    let mut date = 1_700_000_000_u64;
    for mark in 1..=50_usize {
        let mut parents: Vec<usize> = Vec::new();
        if mark == 50 || (mark > 1 && !random.one_in(20)) {
            let count = if random.one_in(3) {
                2 + random.below(3)
            } else {
                1
            };
            for _ in 0..count {
                // The commits of late, so that several lines stay open.
                let parent = mark - 1 - random.below((mark - 1).min(6));
                if !parents.contains(&parent) {
                    parents.push(parent);
                }
            }
        }
        let tree = match &parents[..] {
            [] => {
                let mut tree = Tree::new();
                change(&mut random, &mut tree);
                tree
            }
            [parent] => {
                let mut tree = trees[parent - 1].clone();
                for _ in 0..random.below(3) {
                    change(&mut random, &mut tree);
                }
                tree
            }
            several => {
                let mut tree = Tree::new();
                for id in IDS {
                    let from = &trees[random.of(several) - 1];
                    for path in [active(id), archived(id)] {
                        if let Some(text) = from.get(&path) {
                            tree.insert(path, text.clone());
                        }
                    }
                }
                if random.one_in(3) {
                    change(&mut random, &mut tree);
                }
                tree
            }
        };
        match random.below(8) {
            0 => {}
            1 => date -= 100,
            _ => date += random.next() % 40,
        }
        stream.push_str(&format!(
            "reset refs/heads/main\ncommit refs/heads/main\nmark :{mark}\n\
             committer T <t@example.com> {date} +0000\ndata <<E\ncommit {mark}\nE\n"
        ));
        for (n, parent) in parents.iter().enumerate() {
            let word = if n == 0 { "from" } else { "merge" };
            stream.push_str(&format!("{word} :{parent}\n"));
        }
        stream.push_str("deleteall\n");
        for (path, text) in &tree {
            stream.push_str(&format!(
                "M 100644 inline {path}\ndata {}\n{text}\n",
                text.len()
            ));
        }
        trees.push(tree);
    }
    stream
}

fn import(repo: &Repo, stream: &str) {
    let input = repo.root.join(".git/stream");
    std::fs::write(&input, stream).unwrap();
    let imported = git_command()
        .args(["fast-import", "--quiet"])
        .stdin(std::fs::File::open(&input).unwrap())
        .current_dir(&repo.root)
        .status()
        .unwrap();
    assert!(imported.success());
    repo.git(&["reset", "--hard", "main"]);
}

/// Each history is read twice: at once, and from an earlier commit on, so that
/// the answers of a kept index are compared as well.
#[test]
fn the_last_commit_is_the_newest_of_the_document_s_own_history() {
    for seed in 0..8 {
        let repo = Repo::new();
        import(&repo, &random_history(seed));
        let store = repo.store();
        let case = format!("seed {seed}");
        let (index, _) = repo.index();
        agrees(&index, &store, &IDS, &case);
        for id in IDS {
            for path in [active(id), archived(id)] {
                let LastChanges::Known(found) = index.read(&store, &[vec![rel(&path)]]).unwrap()
                else {
                    panic!("HEAD has not moved");
                };
                let newest = store.revisions_of(&rel(&path)).unwrap().pop();
                assert_eq!(found[0].commit, newest, "{case}, {path}");
            }
        }

        let tip = repo.git(&["rev-parse", "HEAD"]);
        let reachable = repo.git(&["rev-list", "HEAD"]);
        let reachable: Vec<&str> = reachable.lines().collect();
        repo.git(&["reset", "--hard", reachable[reachable.len() / 2]]);
        let (index, log) = repo.index();
        repo.git(&["reset", "--hard", &tip]);
        assert!(ask(&index, &store, &IDS).is_some(), "{case}");
        let [read] = log.read()[..] else {
            panic!("one read: {case}");
        };
        assert!(read < reachable.len(), "{case}");
        agrees(&index, &store, &IDS, &format!("{case}, read on"));
    }
}

#[test]
fn an_archived_and_a_restored_document_have_their_last_commit_wherever_it_was() {
    let repo = Repo::new();
    for id in ["archived", "edited", "restored", "deleted", "again"] {
        repo.write(&active(id), "one\n");
    }
    let made = repo.commit("make them");
    for id in ["archived", "edited", "restored"] {
        repo.rename(&active(id), &archived(id));
    }
    repo.remove(&active("deleted"));
    repo.remove(&active("again"));
    let moved = repo.commit("archive three, delete two");
    repo.write(&archived("edited"), "two\n");
    repo.rename(&archived("restored"), &active("restored"));
    repo.write(&active("again"), "one\n");
    let last = repo.commit("edit, restore, make again");
    let (index, _) = repo.index();
    let store = repo.store();
    let ids = [
        "archived", "edited", "restored", "deleted", "again", "never",
    ];
    assert_eq!(
        brief(&wait(&index, &store, &ids)),
        [&*moved, &last, &last, &moved, &last, "-"]
    );
    assert_ne!(made, moved);
    agrees(&index, &store, &ids, "by hand");
}

// HEAD goes forward.

#[test]
fn a_commit_of_another_session_is_read_by_the_next_answer() {
    let repo = Repo::new();
    repo.write(&active("a"), "one\n");
    let first = repo.commit_file(&active("b"), "one\n");
    let (index, log) = repo.index();
    let store = repo.store();
    let mut other = repo.session("other");
    for (text, read) in [("two\n", [1]), ("three\n", [1])] {
        other.write(&rel(&active("a")), text.to_string()).unwrap();
        other.commit().unwrap();
        other.commit_changeset(Some("edit a"), &[]).unwrap();
        let head = repo.git(&["rev-parse", "HEAD"]);
        let changes = ask(&index, &store, &["a", "b"]).unwrap();
        assert_eq!(brief(&changes), [&*head, &first]);
        assert_eq!(changes[0].commit.as_ref().unwrap().summary, "edit a");
        assert_eq!(log.read(), read);
    }
    assert!(ask(&index, &store, &["a"]).is_some());
    assert_eq!(log.read(), [0; 0], "HEAD has not moved");
}

/// A repo with widgets `a`, `b` and `c`, pushed to a bare origin, and a
/// colleague's clone of it.
fn shared() -> (Repo, Repo, TempDir) {
    let repo = Repo::new();
    for id in ["a", "b", "c"] {
        repo.write(&active(id), "one\n");
    }
    repo.commit("make them");
    let origin = TempDir::new().unwrap();
    git(origin.path(), &["init", "--bare", "-b", "main"]);
    let url = origin.path().to_str().unwrap();
    repo.git(&["remote", "add", "origin", url]);
    repo.git(&["push", "-u", "origin", "main"]);
    let colleague = Repo::clone_of(origin.path());
    (repo, colleague, origin)
}

fn pull(repo: &Repo) {
    let mut store = repo.store();
    match store.plan_repo().unwrap().pull("origin").unwrap() {
        PullOutcome::Success(result) => assert!(result.changed),
        PullOutcome::Conflict(_) => panic!("a conflict"),
    }
}

#[test]
fn a_pull_that_goes_forward_reads_what_it_brought() {
    let (repo, colleague, _origin) = shared();
    let (index, log) = repo.index();
    colleague.commit_file(&active("a"), "two\n");
    let theirs = colleague.commit_file(&active("b"), "two\n");
    colleague.git(&["push"]);
    pull(&repo);
    let store = repo.store();
    let changes = ask(&index, &store, &["b"]).unwrap();
    assert_eq!(brief(&changes), [theirs]);
    assert_eq!(log.read(), [2]);
    agrees(&index, &store, &["a", "b", "c"], "a fast-forward");
}

#[test]
fn a_pull_that_merges_reads_their_commits_and_the_merge() {
    let (repo, colleague, _origin) = shared();
    let mine = repo.commit_file(&active("a"), "mine\n");
    let (index, log) = repo.index();
    let theirs = colleague.commit_file(&active("b"), "two\n");
    colleague.git(&["push"]);
    pull(&repo);
    let store = repo.store();
    let changes = ask(&index, &store, &["a", "b"]).unwrap();
    assert_eq!(brief(&changes), [mine, theirs]);
    assert_eq!(log.read(), [2]);
    agrees(&index, &store, &["a", "b", "c"], "a merge");
}

/// The merge has the old HEAD as its second parent, so the files neither side
/// changed are followed down the colleague's line: every one of them, and `c`,
/// which both changed alike, gets its last commit from there.
#[test]
fn a_pull_of_a_merge_of_the_old_head_follows_their_line() {
    let (repo, colleague, _origin) = shared();
    repo.write(&active("a"), "mine\n");
    repo.write(&active("c"), "alike\n");
    let mine = repo.commit("mine");
    repo.git(&["push"]);
    let (index, log) = repo.index();
    let store = repo.store();
    let before = ask(&index, &store, &["c"]).unwrap();
    assert_eq!(brief(&before), [&*mine]);

    let theirs = colleague.commit_file(&active("c"), "alike\n");
    colleague.git(&["fetch"]);
    colleague.git(&["merge", "-m", "merge theirs", "origin/main"]);
    colleague.git(&["push"]);
    pull(&repo);
    let changes = ask(&index, &store, &["a", "c"]).unwrap();
    assert_eq!(brief(&changes), [mine, theirs]);
    assert_eq!(log.read(), [2], "their commit and the merge");
    agrees(&index, &store, &["a", "b", "c"], "a merge of the old HEAD");
}

// HEAD goes elsewhere.

/// Reads after HEAD went to a commit that does not descend from the old one:
/// `old` is never an answer, and in the end the answers are a new index's.
fn afresh(repo: &Repo, index: &HistoryIndex, old: &str) {
    let ids = ["a", "b", "c"];
    let store = repo.store();
    let by = Instant::now() + Duration::from_secs(60);
    let changes = loop {
        if let Some(changes) = ask(index, &store, &ids) {
            break changes;
        }
        assert!(Instant::now() < by, "the walk never ended");
    };
    assert!(brief(&changes).iter().all(|sha| sha != old));
    let (fresh, _) = repo.index();
    assert_eq!(changes, wait(&fresh, &store, &ids));
    agrees(index, &store, &ids, "after HEAD went elsewhere");
}

/// Three commits: `a` and `b`, an edit of `a`, an edit of `b`. Returns the
/// last one.
fn three_commits(repo: &Repo) -> String {
    repo.write(&active("a"), "one\n");
    repo.commit_file(&active("b"), "one\n");
    repo.commit_file(&active("a"), "two\n");
    repo.commit_file(&active("b"), "two\n")
}

#[test]
fn a_head_reset_to_an_earlier_commit_is_read_afresh() {
    let repo = Repo::new();
    let old = three_commits(&repo);
    let (index, log) = repo.index();
    repo.git(&["reset", "--hard", "HEAD~1"]);
    assert_eq!(ask(&index, &repo.store(), &["b"]), None);
    afresh(&repo, &index, &old);
    assert_eq!(log.read(), [2]);
}

#[test]
fn an_amended_commit_is_read_afresh() {
    let repo = Repo::new();
    let old = three_commits(&repo);
    let (index, log) = repo.index();
    repo.write(&active("b"), "amended\n");
    repo.git(&["commit", "-a", "--amend", "-m", "amended"]);
    afresh(&repo, &index, &old);
    assert_eq!(log.read(), [3]);
}

#[test]
fn an_unrelated_branch_is_read_afresh() {
    let repo = Repo::new();
    let old = three_commits(&repo);
    let (index, _) = repo.index();
    repo.git(&["checkout", "--orphan", "other"]);
    repo.commit_file(&active("c"), "one\n");
    afresh(&repo, &index, &old);
    // Before its first commit, a branch has none of them.
    repo.git(&["checkout", "--orphan", "empty"]);
    let changes = ask(&index, &repo.store(), &["a", "never"]).unwrap();
    assert_eq!(brief(&changes), ["-*", "-"]);
}

/// The old HEAD was amended away and then pruned, so git can no longer say
/// what descends from it.
#[test]
fn a_head_whose_old_commit_git_no_longer_has_is_read_afresh() {
    let repo = Repo::new();
    let old = three_commits(&repo);
    let (index, _) = repo.index();
    repo.write(&active("b"), "amended\n");
    repo.git(&["commit", "-a", "--amend", "-m", "amended"]);
    let _ = std::fs::remove_file(repo.root.join(".git/ORIG_HEAD"));
    repo.git(&["reflog", "expire", "--expire=now", "--all"]);
    repo.git(&["gc", "--prune=now", "--quiet"]);
    let gone = git_command()
        .args(["cat-file", "-e", &old])
        .current_dir(&repo.root)
        .output()
        .unwrap();
    assert!(!gone.status.success(), "the old HEAD is still there");
    afresh(&repo, &index, &old);
}

/// The commits before the old HEAD came after it was read. One of them is the
/// parent of a new commit, and git leaves it out of what is new.
#[test]
fn a_merge_from_before_a_shallow_history_s_end_is_read_afresh() {
    let origin = Repo::new();
    for id in ["a", "b", "c"] {
        origin.write(&active(id), "one\n");
    }
    let made = origin.commit("make them");
    origin.commit_file(&active("a"), "two\n");
    let old = origin.commit_file(&active("b"), "two\n");
    let repo = Repo::shallow_clone_of(&origin.root);
    let (index, log) = repo.index();
    let store = repo.store();
    let ids = ["a", "b", "c"];
    let shallow = ask(&index, &store, &ids).unwrap();
    assert_eq!(brief(&shallow), [&*old, &old, &old]);

    repo.git(&["fetch", "--unshallow"]);
    repo.git(&["checkout", "-b", "side", "HEAD~1"]);
    let side = repo.commit_file(&active("a"), "three\n");
    repo.git(&["checkout", "main"]);
    repo.git(&["merge", "-m", "merge the side", "side"]);
    assert_eq!(ask(&index, &store, &ids), None);
    let changes = wait(&index, &store, &ids);
    assert_eq!(brief(&changes), [side, old, made]);
    assert_eq!(log.read(), [2, 5], "the new commits, then all of them");
    agrees(&index, &store, &ids, "after a shallow history was deepened");
    let (fresh, _) = repo.index();
    assert_eq!(wait(&fresh, &store, &ids), changes);
}

// What is not committed.

#[test]
fn an_uncommitted_change_is_reported_whoever_made_it() {
    let repo = Repo::new();
    let ids = [
        "kept", "staged", "written", "deleted", "archived", "same", "new", "touched",
    ];
    for id in ids {
        if id != "new" {
            repo.write(&active(id), "one\n");
        }
    }
    let made = repo.commit("make them");
    let (index, _) = repo.index();
    let store = repo.store();
    let committed = [&*made, &made, &made, &made, &made, &made, "-", &made];
    assert_eq!(brief(&wait(&index, &store, &ids)), committed);

    let mut other = repo.session("other");
    other
        .write(&rel(&active("staged")), "two two\n".to_string())
        .unwrap();
    other.commit().unwrap();
    repo.write(&active("written"), "written\n");
    repo.remove(&active("deleted"));
    repo.rename(&active("archived"), &archived("archived"));
    // As long as before, and written at once after the last read.
    repo.write(&active("same"), "eno\n");
    repo.write(&active("new"), "new\n");
    repo.write(&active("touched"), "one\n");
    let uncommitted: Vec<bool> = ask(&index, &store, &ids)
        .unwrap()
        .iter()
        .map(|change| change.uncommitted)
        .collect();
    assert_eq!(
        uncommitted,
        [false, true, true, true, true, true, true, false]
    );

    let last = repo.commit("all of it");
    let changes = brief(&ask(&index, &store, &ids).unwrap());
    assert_eq!(
        changes,
        [&*made, &last, &last, &last, &last, &last, &last, &made]
    );
}
