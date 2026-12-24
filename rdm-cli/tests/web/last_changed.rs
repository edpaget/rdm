//! The date of the last commit and the uncommitted marker of roadmaps, phases
//! and tasks, from the index the server keeps of a git plan repo's history.

use crate::sandbox::git_test_support::{git, git_command};
use crate::support;

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rdm_host::HistoryIndex;
use rdm_kernel::commit_log::{CommitLog, LoggedCommit};
use rdm_kernel::store::Store;
use rdm_kernel::{Error, Result as KernelResult};
use rdm_server::state::AppState;
use rdm_store_git::{GitCommitLog, GitStore};
use reqwest::{Client, Response};
use serde_json::{Value, json};
use tempfile::TempDir;

const JSON: &str = "application/json";
const HAL: &str = "application/hal+json";
const HTML: &str = "text/html";

const ROADMAPS: &str = "/projects/demo/roadmaps";
const ALPHA: &str = "/projects/demo/roadmaps/alpha";
const PHASES: &str = "/projects/demo/roadmaps/alpha/phases";
const ONE: &str = "/projects/demo/roadmaps/alpha/phases/one";
const TASKS: &str = "/projects/demo/tasks";
const FIX: &str = "/projects/demo/tasks/fix";

/// Each route that shows an item, and the items it shows.
const ROUTES: [(&str, &[&str]); 6] = [
    (ROADMAPS, &["alpha", "beta"]),
    (ALPHA, &["alpha", "one", "two"]),
    (PHASES, &["one", "two"]),
    (ONE, &["one"]),
    (TASKS, &["chore", "fix"]),
    (FIX, &["fix"]),
];

/// The pages that show when an item last changed, and those items: the list
/// pages in a column, the others of the item they are.
const PAGES: [(&str, &[&str]); 5] = [
    (ROADMAPS, &["alpha", "beta"]),
    (ALPHA, &["alpha"]),
    (ONE, &["one"]),
    (TASKS, &["chore", "fix"]),
    (FIX, &["fix"]),
];

/// When the seed was committed: the next day in UTC.
const SEEDED_AT: &str = "2026-03-01T23:30:00-05:00";
const SEEDED: &str = "2026-03-02";

const LATER_AT: &str = "2026-04-05T12:00:00Z";
const LATER: &str = "2026-04-05";

/// Commits the whole tree at `root`, as of `at`. The author's date is another
/// day than the committer's.
fn commit(root: &Path, at: &str) {
    git(root, &["add", "-A"]);
    let committed = git_command()
        .args(["commit", "-q", "-m", "Change the plan"])
        .env("GIT_AUTHOR_DATE", "2026-02-10T12:00:00Z")
        .env("GIT_COMMITTER_DATE", at)
        .current_dir(root)
        .output()
        .unwrap();
    assert!(committed.status.success(), "{committed:?}");
}

/// A plan repo with roadmap `alpha` of phases `one` and `two`, roadmap `beta`
/// of phase `three`, and tasks `fix` and `chore`, committed at
/// [`SEEDED_AT`].
fn seed() -> TempDir {
    let dir = TempDir::new().unwrap();
    let mut store = GitStore::init(dir.path()).unwrap();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "demo", "Demo").unwrap();
    Store::commit(&mut store).unwrap();
    let create = |op: &str, input: Value| support::call(dir.path(), op, input);
    for (slug, phases) in [("alpha", &["one", "two"][..]), ("beta", &["three"])] {
        create(
            "roadmap.create",
            json!({ "project": "demo", "slug": slug, "title": slug }),
        );
        for phase in phases {
            let input = json!({
                "project": "demo", "roadmap": slug, "slug": phase, "title": phase,
                "body": "As it was.",
            });
            create("phase.create", input);
        }
    }
    for slug in ["fix", "chore"] {
        create(
            "task.create",
            json!({ "project": "demo", "slug": slug, "title": slug }),
        );
    }
    commit(dir.path(), SEEDED_AT);
    dir
}

struct Served {
    dir: TempDir,
    addr: SocketAddr,
    client: Client,
}

impl Served {
    /// Serves the [`seed`] with `configured`'s state.
    async fn start(configured: impl FnOnce(AppState) -> AppState) -> Served {
        let dir = seed();
        let state = configured(AppState {
            host: support::host(),
            plan_root: dir.path().to_path_buf(),
            ..Default::default()
        });
        let app = rdm_server::router::build_router(state);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let client = Client::new();
        Served { dir, addr, client }
    }

    /// Serves the [`seed`] as `rdm serve` does, its history read.
    async fn indexed() -> Served {
        let served = Served::start(AppState::with_history_index).await;
        served.read().await;
        served
    }

    /// Serves the [`seed`] with an index over `log`.
    async fn over(log: impl FnOnce(GitCommitLog) -> TestLog) -> Served {
        Served::start(|state| {
            let git = GitCommitLog::open(&state.plan_root).unwrap();
            let index = HistoryIndex::new(Arc::new(log(git)));
            index.start();
            AppState {
                history: Some(index),
                ..state
            }
        })
        .await
    }

    /// Returns once the history was read.
    async fn read(&self) {
        let by = Instant::now() + Duration::from_secs(20);
        while self.shown(FIX, JSON).await["fix"].is_empty() {
            assert!(Instant::now() < by, "the history was never read");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    async fn get(&self, path: &str, accept: &str) -> Response {
        let request = self.client.get(format!("http://{}{path}", self.addr));
        let answer = request.header("accept", accept).send().await.unwrap();
        assert_eq!(answer.status(), 200, "{path}");
        answer
    }

    async fn json(&self, path: &str, accept: &str) -> Value {
        self.get(path, accept).await.json().await.unwrap()
    }

    /// The last change of every item the resource at `path` shows, by slug or
    /// stem.
    async fn shown(&self, path: &str, accept: &str) -> BTreeMap<String, String> {
        let resource = self.json(path, accept).await;
        let embedded = ["roadmaps", "phases", "tasks"]
            .iter()
            .filter_map(|kind| resource["_embedded"][kind].as_array())
            .flatten();
        [&resource]
            .into_iter()
            .chain(embedded)
            .filter_map(named)
            .collect()
    }

    /// The last change the page at `path` shows of each item it is about, as
    /// [`shown`](Self::shown) gives them, `—` where the page has a dash.
    async fn displayed(&self, path: &str) -> BTreeMap<String, String> {
        let page = self.get(path, HTML).await.text().await.unwrap();
        if let Some((_, entry)) = page.split_once("<dt>Last changed</dt>") {
            let (entry, _) = entry.split_once("</dd>").unwrap();
            let item = path.split('?').next().unwrap();
            let item = item.rsplit('/').next().unwrap();
            return changes(&[(item, &displayed(entry))]);
        }
        let mut rows = page.split("<tr>").skip(1);
        let mut headers = rows.next().unwrap().split("<th").skip(1);
        let column = headers
            .position(|header| header.contains(">Last changed<"))
            .unwrap_or_else(|| panic!("{path} has no such column"));
        rows.map(|row| {
            let cells: Vec<_> = row.split("<td>").skip(1).collect();
            let (_, href) = cells[0].split_once("href=\"").unwrap();
            let (href, _) = href.split_once('"').unwrap();
            let item = href.rsplit('/').next().unwrap();
            (item.to_string(), displayed(cells[column]))
        })
        .collect()
    }

    /// Changes the item at `path`, and returns the answer.
    async fn edit(&self, path: &str) -> Value {
        let request = self.client.patch(format!("http://{}{path}", self.addr));
        let request = request.header("accept", JSON);
        let edit = json!({ "body": "Edited." });
        let answer = request.json(&edit).send().await.unwrap();
        assert_eq!(answer.status(), 200, "{path}");
        answer.json().await.unwrap()
    }

    /// What `POST /ops/{op}` answers.
    async fn op(&self, op: &str, input: Value) -> Value {
        let request = self.client.post(format!("http://{}/ops/{op}", self.addr));
        let answer = request.json(&input).send().await.unwrap();
        let status = answer.status();
        let answer: Value = answer.json().await.unwrap();
        assert_eq!(status, 200, "{op}: {answer}");
        answer
    }

    fn commit(&self, at: &str) {
        commit(self.dir.path(), at);
    }
}

/// `item`'s slug or stem, and its last change: its date, then `*` when it is
/// marked uncommitted.
fn named(item: &Value) -> Option<(String, String)> {
    let name = item["slug"].as_str().or(item["stem"].as_str())?;
    let date = item.get("last_changed").map(|date| date.as_str().unwrap());
    let marked = item.get("uncommitted").inspect(|marker| {
        assert_eq!(**marker, true, "{item}");
    });
    let marker = marked.map_or("", |_| "*");
    Some((
        name.to_string(),
        format!("{}{marker}", date.unwrap_or_default()),
    ))
}

/// The last change `html` shows: its date or dash, then `*` when it has the
/// badge.
fn displayed(html: &str) -> String {
    let date = match html.split_once("<time datetime=\"") {
        Some((_, time)) => {
            let (date, rest) = time.split_once("\">").unwrap();
            assert!(rest.starts_with(&format!("{date}</time>")), "{html}");
            date
        }
        None => {
            assert!(html.contains('—'), "{html}");
            "—"
        }
    };
    let marked = html.contains(r#"<span class="badge badge-uncommitted">uncommitted</span>"#);
    format!("{date}{}", if marked { "*" } else { "" })
}

/// Items with their last changes, as [`Served::shown`] gives them.
fn changes(expected: &[(&str, &str)]) -> BTreeMap<String, String> {
    expected
        .iter()
        .map(|(name, change)| (name.to_string(), change.to_string()))
        .collect()
}

/// Asserts that no resource has either key, and that every page has a dash and
/// no badge.
async fn assert_nothing_known(served: &Served) {
    for (path, items) in ROUTES {
        let blank: Vec<_> = items.iter().map(|item| (*item, "")).collect();
        assert_eq!(served.shown(path, JSON).await, changes(&blank), "{path}");
    }
    for (path, items) in PAGES {
        let dashes: Vec<_> = items.iter().map(|item| (*item, "—")).collect();
        assert_eq!(served.displayed(path).await, changes(&dashes), "{path}");
    }
}

/// Git's log, counted, held up or failing.
struct TestLog {
    git: GitCommitLog,
    /// How often HEAD was looked up.
    heads: Arc<AtomicUsize>,
    /// Whether HEAD cannot be read.
    fails: bool,
    /// What the walk of the whole history waits for.
    gate: Option<Mutex<Receiver<()>>>,
}

impl TestLog {
    fn new(git: GitCommitLog) -> TestLog {
        TestLog {
            git,
            heads: Arc::default(),
            fails: false,
            gate: None,
        }
    }
}

impl CommitLog for TestLog {
    fn head(&self) -> KernelResult<Option<String>> {
        self.heads.fetch_add(1, Ordering::SeqCst);
        if self.fails {
            return Err(Error::Git("the repository is damaged".to_string()));
        }
        self.git.head()
    }

    fn is_ancestor(&self, ancestor: &str, descendant: &str) -> KernelResult<bool> {
        self.git.is_ancestor(ancestor, descendant)
    }

    fn commits(&self, head: &str, since: Option<&str>) -> KernelResult<Vec<LoggedCommit>> {
        if let Some(gate) = &self.gate {
            // Opened by a message, or by the test's end.
            let _ = gate.lock().unwrap().recv();
        }
        self.git.commits(head, since)
    }

    fn content_id(&self, text: &str) -> KernelResult<String> {
        self.git.content_id(text)
    }
}

#[tokio::test]
async fn every_item_has_the_utc_date_of_its_last_commit() {
    let served = Served::indexed().await;
    for (path, items) in ROUTES {
        let seeded: Vec<_> = items.iter().map(|item| (*item, SEEDED)).collect();
        for accept in [JSON, HAL] {
            let shown = served.shown(path, accept).await;
            assert_eq!(shown, changes(&seeded), "{path} {accept}");
        }
    }
    let overview = served.op("roadmap.overview", json!({ "all": true })).await;
    let roadmaps = overview["output"].as_array().unwrap();
    assert_eq!(
        roadmaps
            .iter()
            .filter_map(named)
            .collect::<BTreeMap<_, _>>(),
        changes(&[("alpha", SEEDED), ("beta", SEEDED)])
    );
}

#[tokio::test]
async fn every_page_shows_the_date() {
    let served = Served::indexed().await;
    for (path, items) in PAGES {
        let seeded: Vec<_> = items.iter().map(|item| (*item, SEEDED)).collect();
        assert_eq!(served.displayed(path).await, changes(&seeded), "{path}");
    }
}

#[tokio::test]
async fn a_commit_to_one_phase_dates_it_and_its_roadmap_alone() {
    let served = Served::indexed().await;
    served.edit(ONE).await;
    served.commit(LATER_AT);

    let roadmaps = changes(&[("alpha", LATER), ("beta", SEEDED)]);
    assert_eq!(served.shown(ROADMAPS, JSON).await, roadmaps);
    let alpha = changes(&[("alpha", LATER), ("one", LATER), ("two", SEEDED)]);
    assert_eq!(served.shown(ALPHA, JSON).await, alpha);
    let phases = changes(&[("one", LATER), ("two", SEEDED)]);
    assert_eq!(served.shown(PHASES, JSON).await, phases);
    // The filter is on the phases shown on the page, not on the date.
    let filtered = served.shown(&format!("{ALPHA}?tag=none"), JSON).await;
    assert_eq!(filtered, changes(&[("alpha", LATER)]));
    assert_eq!(
        served.displayed(&format!("{ALPHA}?tag=none")).await,
        changes(&[("alpha", LATER)])
    );
}

#[tokio::test]
async fn an_edited_item_is_marked_until_it_is_committed() {
    let served = Served::indexed().await;
    for path in [ONE, FIX] {
        let answer = served.edit(path).await;
        assert!(answer.get("last_changed").is_none(), "{answer}");
        assert!(answer.get("uncommitted").is_none(), "{answer}");
    }
    let marked = &format!("{SEEDED}*");

    let roadmaps = changes(&[("alpha", marked), ("beta", SEEDED)]);
    assert_eq!(served.shown(ROADMAPS, JSON).await, roadmaps);
    let alpha = changes(&[("alpha", marked), ("one", marked), ("two", SEEDED)]);
    assert_eq!(served.shown(ALPHA, JSON).await, alpha);
    let phases = changes(&[("one", marked), ("two", SEEDED)]);
    assert_eq!(served.shown(PHASES, JSON).await, phases);
    assert_eq!(served.shown(ONE, JSON).await, changes(&[("one", marked)]));
    let tasks = changes(&[("chore", SEEDED), ("fix", marked)]);
    assert_eq!(served.shown(TASKS, JSON).await, tasks);
    assert_eq!(served.shown(FIX, JSON).await, changes(&[("fix", marked)]));

    assert_eq!(served.displayed(ROADMAPS).await, roadmaps);
    assert_eq!(served.displayed(TASKS).await, tasks);
    for path in [ALPHA, ONE, FIX] {
        let item = path.rsplit('/').next().unwrap();
        assert_eq!(served.displayed(path).await, changes(&[(item, marked)]));
    }

    served.commit(LATER_AT);
    let alpha = changes(&[("alpha", LATER), ("one", LATER), ("two", SEEDED)]);
    assert_eq!(served.shown(ALPHA, JSON).await, alpha);
    assert_eq!(served.shown(ONE, JSON).await, changes(&[("one", LATER)]));
    let tasks = changes(&[("chore", SEEDED), ("fix", LATER)]);
    assert_eq!(served.shown(TASKS, JSON).await, tasks);
    assert_eq!(served.displayed(TASKS).await, tasks);
    let roadmaps = changes(&[("alpha", LATER), ("beta", SEEDED)]);
    assert_eq!(served.displayed(ROADMAPS).await, roadmaps);
    for path in [ALPHA, ONE, FIX] {
        let item = path.rsplit('/').next().unwrap();
        assert_eq!(served.displayed(path).await, changes(&[(item, LATER)]));
    }
}

#[tokio::test]
async fn an_item_never_committed_is_marked_and_has_no_date() {
    let served = Served::indexed().await;
    let phase = json!({ "project": "demo", "roadmap": "alpha", "slug": "new", "title": "New" });
    served.op("phase.create", phase).await;
    let task = json!({ "project": "demo", "slug": "new", "title": "New" });
    served.op("task.create", task).await;

    let marked = &format!("{SEEDED}*");
    let alpha = [
        ("alpha", marked.as_str()),
        ("new", "*"),
        ("one", SEEDED),
        ("two", SEEDED),
    ];
    assert_eq!(served.shown(ALPHA, JSON).await, changes(&alpha));
    let tasks = changes(&[("chore", SEEDED), ("fix", SEEDED), ("new", "*")]);
    assert_eq!(served.shown(TASKS, JSON).await, tasks);
    for path in [format!("{PHASES}/new"), format!("{TASKS}/new")] {
        assert_eq!(served.displayed(&path).await, changes(&[("new", "—*")]));
    }
    let tasks = changes(&[("chore", SEEDED), ("fix", SEEDED), ("new", "—*")]);
    assert_eq!(served.displayed(TASKS).await, tasks);
}

#[tokio::test]
async fn removing_a_phase_changes_its_roadmap() {
    let served = Served::indexed().await;
    let phase = json!({ "project": "demo", "roadmap": "alpha", "stem": "two" });
    served.op("phase.remove", phase).await;
    let alpha = changes(&[("alpha", &format!("{SEEDED}*")), ("one", SEEDED)]);
    assert_eq!(served.shown(ALPHA, JSON).await, alpha);

    served.commit(LATER_AT);
    let alpha = changes(&[("alpha", LATER), ("one", SEEDED)]);
    assert_eq!(served.shown(ALPHA, JSON).await, alpha);
}

#[tokio::test]
async fn archiving_a_roadmap_changes_it() {
    let served = Served::indexed().await;
    let archive = json!({ "project": "demo", "slug": "alpha", "force": true });
    served.op("roadmap.archive", archive).await;
    let archived = async || {
        let input = json!({ "project": "demo", "archived": true });
        let listed = served.op("roadmap.list", input).await;
        named(&listed["output"][0]).unwrap()
    };
    let marked = ("alpha".to_string(), format!("{SEEDED}*"));
    assert_eq!(archived().await, marked);

    served.commit(LATER_AT);
    let dated = ("alpha".to_string(), LATER.to_string());
    assert_eq!(archived().await, dated);
}

#[tokio::test]
async fn an_old_body_is_shown_with_what_is_known_now() {
    let served = Served::indexed().await;
    let seeded = git(served.dir.path(), &["rev-parse", "HEAD"]).stdout;
    let seeded = String::from_utf8(seeded).unwrap();
    served.edit(ONE).await;
    served.commit(LATER_AT);
    let title = json!({
        "project": "demo", "roadmap": "alpha", "stem": "one", "title": "Renamed",
    });
    served.op("phase.update", title).await;

    let old = served
        .json(&format!("{ONE}?at={}", seeded.trim()), JSON)
        .await;
    assert_eq!(old["body"].as_str().unwrap().trim(), "As it was.");
    let now = ("one".to_string(), format!("{LATER}*"));
    assert_eq!(named(&old), Some(now));
}

#[tokio::test]
async fn without_an_index_nothing_is_said() {
    let served = Served::start(|state| state).await;
    assert_nothing_known(&served).await;
}

#[tokio::test]
async fn nothing_is_said_while_the_history_is_first_read() {
    let (open, gate) = channel();
    let served = Served::over(|git| TestLog {
        gate: Some(Mutex::new(gate)),
        ..TestLog::new(git)
    })
    .await;
    assert_nothing_known(&served).await;

    drop(open);
    served.read().await;
    assert_eq!(served.shown(FIX, JSON).await, changes(&[("fix", SEEDED)]));
}

#[tokio::test]
async fn an_index_that_fails_is_a_warning() {
    let served = Served::over(|git| TestLog {
        fails: true,
        ..TestLog::new(git)
    })
    .await;
    assert_nothing_known(&served).await;

    let listed = served.op("task.list", json!({ "project": "demo" })).await;
    assert_eq!(listed["output"].as_array().unwrap().len(), 2);
    let warnings = listed["warnings"].as_array().unwrap();
    let codes: Vec<_> = warnings.iter().map(|warning| &warning["code"]).collect();
    assert_eq!(codes, ["tasks.last-changed-unavailable"]);
}

#[tokio::test]
async fn a_whole_list_is_asked_for_in_one_call() {
    let heads = Arc::new(AtomicUsize::new(0));
    let counted = heads.clone();
    let served = Served::over(|git| TestLog {
        heads: counted,
        ..TestLog::new(git)
    })
    .await;
    served.read().await;
    // An index that is up to date looks HEAD up once for each call.
    for path in [ROADMAPS, ALPHA, PHASES, TASKS] {
        heads.store(0, Ordering::SeqCst);
        served.get(path, JSON).await;
        assert_eq!(heads.load(Ordering::SeqCst), 1, "{path}");
    }
}
