//! The line of the default remote on every page of the `web` extension, and
//! the script behind its controls, which fetches, pulls and pushes through
//! `/ops`. The remotes are bare repositories beside the plan repo. What the
//! server does with a remote is tested in `cli_serve_sync`, and what the page
//! makes of what it is told in `rdm-ext-web/tests/pages.rs`.

use crate::extension_ui::{Contributor, host_of};
use crate::page::Page;
use crate::sandbox::git_test_support::git;
use crate::support;

use std::future::Future;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use axum::response::IntoResponse;
use rdm_host::adapter::AccessLevel;
use rdm_kernel::store::Store;
use rdm_kernel::store::repo::Unattended;
use rdm_server::access::AccessPolicy;
use rdm_server::state::AppState;
use rdm_store_git::GitStore;
use reqwest::Client;
use serde_json::{Value, json};
use tempfile::TempDir;

/// What the line is labelled, so what a page without one does not hold.
const LINE: &str = "aria-label=\"Remote\"";

const TASK: &str = "/projects/demo/tasks/t";
const TASK_FILE: &str = "projects/demo/tasks/t.md";

// The elements of the line, by the attribute that marks each.
const STATE: &str = "data-rdm-sync-state";
const CONTROLS: &str = "data-rdm-sync-controls";
const FETCH: &str = "data-rdm-fetch";
const PULL: &str = "data-rdm-pull";
const PUSH: &str = "data-rdm-push";
const OUTCOME: &str = "data-rdm-sync-outcome";
/// Who looks at the pages, as their cookie says.
const VIEWER: &str = "viewer";
/// The task's text, being edited.
const BODY: &str = "rows";

/// Runs `test` with nothing of the configuration of whoever runs the tests:
/// the server under test runs `git` in this process's environment.
fn isolated(test: impl Future<Output = ()>) {
    let home = TempDir::new().unwrap();
    // SAFETY: nextest runs each test in a process of its own, and no other
    // thread of this one runs yet.
    unsafe {
        std::env::set_var("GIT_CONFIG_GLOBAL", "/dev/null");
        std::env::set_var("GIT_CONFIG_SYSTEM", "/dev/null");
        for name in ["HOME", "XDG_CONFIG_HOME"] {
            std::env::set_var(name, home.path());
        }
    }
    let runtime = tokio::runtime::Builder::new_multi_thread();
    let runtime = { runtime }.enable_all().build().unwrap();
    runtime.block_on(test);
}

/// A server over a plan repo whose default remote is `origin`, on `main`,
/// which nobody has fetched yet, and somebody else's clone of that.
struct Site {
    dir: TempDir,
    addr: SocketAddr,
}

impl Site {
    async fn start() -> Site {
        Site::with(|state| state).await
    }

    /// The server with its state as `adjust` makes it.
    async fn with(adjust: impl FnOnce(AppState) -> AppState) -> Site {
        let dir = plan_repo();
        let app = rdm_server::router::build_router(adjust(state(&dir)));
        Site::serving(dir, app).await
    }

    async fn serving(dir: TempDir, app: axum::Router) -> Site {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        Site { dir, addr }
    }

    fn at(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    /// What `git` prints in the plan repo.
    fn git(&self, args: &[&str]) -> String {
        printed(&self.at("plan"), args)
    }

    /// Appends `line` to `path` in `clone` and commits it there.
    fn commits(&self, clone: &str, path: &str, line: &str) {
        let at = self.at(clone).join(path);
        let text = std::fs::read_to_string(&at).unwrap_or_default();
        std::fs::write(&at, format!("{text}\n{line}\n")).unwrap();
        git(&self.at(clone), &["add", "--", path]);
        git(&self.at(clone), &["commit", "-q", "-m", line, "--", path]);
    }

    /// Somebody else pushes a commit that appends `line` to `path`.
    fn others_push(&self, path: &str, line: &str) {
        git(&self.at("other"), &["pull", "-q", "--ff-only"]);
        self.commits("other", path, line);
        git(&self.at("other"), &["push", "-q", "origin", "HEAD"]);
    }

    fn text(&self, path: &str) -> String {
        std::fs::read_to_string(self.at("plan").join(path)).unwrap()
    }

    async fn get(&self, path: &str) -> String {
        let request = Client::new().get(format!("http://{}{path}", self.addr));
        let request = request.header("cookie", format!("rdm_author={VIEWER}"));
        let answer = request.header("accept", "text/html,*/*").send().await;
        let answer = answer.unwrap();
        assert_eq!(answer.status(), 200, "{path}");
        answer.text().await.unwrap()
    }

    /// The task's page in a browser, its script run.
    async fn open(&self) -> Page {
        self.open_at(&format!("http://{}", self.addr)).await
    }

    /// The task's page, its script run with its requests going to `origin`.
    async fn open_at(&self, origin: &str) -> Page {
        let script = self.get("/static/sync.js").await;
        Page::open(&self.get(TASK).await, &script, origin)
    }
}

/// The plan repo `plan`, its remote `bare` and the clone `other`.
fn plan_repo() -> TempDir {
    let dir = TempDir::new().unwrap();
    let plan = dir.path().join("plan");
    std::fs::create_dir(&plan).unwrap();
    git(&plan, &["init", "-q", "-b", "main"]);
    for (key, value) in [("user.name", "plan"), ("user.email", "plan@example.com")] {
        git(&plan, &["config", key, value]);
    }
    let mut store = GitStore::new(&plan).unwrap();
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "demo", "Demo").unwrap();
    Store::commit(&mut store).unwrap();
    let task = json!({ "project": "demo", "slug": "t", "title": "Task", "body": "Text." });
    support::call(&plan, "task.create", task);
    default_remote(&plan, Some("origin"));
    git(&plan, &["add", "."]);
    git(&plan, &["commit", "-q", "-m", "seed"]);
    git(dir.path(), &["clone", "-q", "--bare", "plan", "bare"]);
    git(dir.path(), &["clone", "-q", "bare", "other"]);
    let bare = dir.path().join("bare");
    git(&plan, &["remote", "add", "origin", bare.to_str().unwrap()]);
    dir
}

/// Makes `name` the default remote of the plan repo at `plan`.
fn default_remote(plan: &Path, name: Option<&str>) {
    let at = plan.join("rdm.toml");
    let text = std::fs::read_to_string(&at).unwrap();
    let kept = text.split("\n[remote]").next().unwrap().to_string();
    let set = name.map(|name| format!("\n[remote]\ndefault = \"{name}\"\n"));
    std::fs::write(at, kept + &set.unwrap_or_default()).unwrap();
}

/// The state of a server over the plan repo in `dir`, whose requests may
/// sync.
fn state(dir: &TempDir) -> AppState {
    AppState {
        host: support::host(),
        plan_root: dir.path().join("plan"),
        access: AccessPolicy::Open(AccessLevel::Sync),
        sync: Some(Unattended {
            limit: Duration::from_secs(60),
            stop: Default::default(),
        }),
        ..Default::default()
    }
    .with_resolved_changeset(Some("server-cs".to_string()))
}

fn printed(dir: &Path, args: &[&str]) -> String {
    let out = git(dir, args).stdout;
    String::from_utf8(out).unwrap().trim().to_string()
}

/// The operations `page` has asked `/ops` for, each on the remote `origin`.
fn asked(page: &mut Page) -> Vec<String> {
    page.requests()
        .iter()
        .map(|request| {
            assert_eq!(request["method"], "POST");
            assert_eq!(request["headers"]["Content-Type"], "application/json");
            let input: Value = serde_json::from_str(request["body"].as_str().unwrap()).unwrap();
            assert_eq!(input, json!({ "name": "origin" }));
            let path = request["path"].as_str().unwrap();
            path.strip_prefix("/ops/remote.").unwrap().to_string()
        })
        .collect()
}

/// The controls are shown and work.
fn is_ready(page: &mut Page) {
    assert!(page.shown(CONTROLS));
    for button in [FETCH, PULL, PUSH] {
        assert!(!page.disabled(button), "{button}");
    }
}

#[test]
fn pages_say_nothing_of_a_remote_unless_sync_is_on() {
    isolated(async {
        let acme = Contributor::new("acme").page("/board", "Board");
        let pages = ["/projects", "/projects/demo/tasks", TASK, "/x/acme/board"];
        for on in [false, true] {
            let site = Site::with(|state| {
                let sync = state.sync.clone().filter(|_| on);
                let state = state.with_host(host_of(&[&acme]));
                AppState { sync, ..state }
            })
            .await;
            for path in pages {
                let html = site.get(path).await;
                let lines = usize::from(on);
                assert_eq!(html.matches(LINE).count(), lines, "{path}: {html}");
                for markup in ["data-rdm-remote", ">Fetch<", ">Pull<", ">Push<"] {
                    assert_eq!(html.contains(markup), on, "{markup}: {path}");
                }
            }
        }

        // Nor without a repository to sync.
        let dir = TempDir::new().unwrap();
        std::fs::create_dir(dir.path().join("plan")).unwrap();
        let mut store = rdm_store_fs::FsStore::new(dir.path().join("plan"));
        rdm_core::ops::init::init(&mut store).unwrap();
        Store::commit(&mut store).unwrap();
        let app = rdm_server::router::build_router(state(&dir));
        let site = Site::serving(dir, app).await;
        assert!(!site.get("/projects").await.contains(LINE));
    });
}

#[test]
fn the_line_says_what_is_known_of_the_remote() {
    isolated(async {
        let site = Site::start().await;
        let plan = site.at("plan");
        let unknown = "How far this is from <code>origin</code> is not known yet";
        assert!(site.get(TASK).await.contains(unknown));

        git(&plan, &["fetch", "-q"]);
        site.commits("plan", "mine.md", "mine");
        let known = "<code>origin/main</code>: 1 ahead, 0 behind, as of the last fetch";
        assert!(site.get(TASK).await.contains(known));
        // What the remote has now is only known once somebody fetches.
        site.others_push("theirs.md", "theirs");
        assert!(site.get(TASK).await.contains(known));
        git(&plan, &["fetch", "-q"]);
        let known = "<code>origin/main</code>: 1 ahead, 1 behind, as of the last fetch";
        assert!(site.get(TASK).await.contains(known));

        git(&plan, &["checkout", "-q", "--detach"]);
        assert!(site.get(TASK).await.contains(unknown));
        git(&plan, &["checkout", "-q", "main"]);

        for (name, says) in [
            (None, "has no default remote"),
            (Some("gone"), "could not be read"),
        ] {
            default_remote(&plan, name);
            let html = site.get(TASK).await;
            assert!(html.contains(LINE) && html.contains(says), "{html}");
            assert!(!html.contains(CONTROLS), "{html}");
        }

        let site = Site::with(|state| AppState {
            access: AccessPolicy::Open(AccessLevel::Commit),
            ..state
        })
        .await;
        let html = site.get(TASK).await;
        assert!(html.contains(unknown), "{html}");
        assert!(!html.contains(CONTROLS), "{html}");
    });
}

#[test]
fn the_page_shows_the_counts_and_its_buttons_fetch_pull_and_push() {
    isolated(async {
        let site = Site::start().await;
        site.others_push(TASK_FILE, "theirs");
        site.commits("plan", "mine.md", "mine");

        let mut page = site.open().await;
        is_ready(&mut page);
        assert!(asked(&mut page).is_empty(), "opening it asks nothing");
        page.click(&[FETCH]);
        assert_eq!(asked(&mut page), ["fetch"]);
        assert_eq!(page.text(OUTCOME), "Fetched from origin.");
        let counts = "origin/main: 1 ahead, 1 behind, as of the last fetch";
        assert_eq!(page.text(STATE), counts);
        is_ready(&mut page);
        assert_eq!(page.reloads(), 0);
        // The server writes it the same.
        assert_eq!(site.open().await.text(STATE), counts);
        assert!(!site.text(TASK_FILE).contains("theirs"));

        page.click(&[PULL]);
        assert_eq!(asked(&mut page), ["fetch", "pull"]);
        assert_eq!(page.reloads(), 1, "it shows the text from before");
        assert!(site.text(TASK_FILE).contains("theirs"));

        let mut page = site.open().await;
        assert_eq!(
            page.text(STATE),
            "origin/main: 2 ahead, 0 behind, as of the last fetch"
        );
        page.click(&[PUSH]);
        assert_eq!(page.text(OUTCOME), "Pushed 2 commit(s) to origin/main.");
        assert_eq!(
            page.text(STATE),
            "origin/main: 0 ahead, 0 behind, as of the last fetch"
        );
        let there = printed(&site.at("bare"), &["rev-parse", "main"]);
        assert_eq!(site.git(&["rev-parse", "HEAD"]), there);

        page.click(&[PUSH]);
        assert_eq!(page.text(OUTCOME), "origin/main already has every commit.");
        page.click(&[PULL]);
        assert_eq!(page.text(OUTCOME), "Already up to date with origin/main.");
        assert_eq!(page.reloads(), 0);
    });
}

/// Nor what was chosen: the task's page also has its status, and the verdict
/// of the viewer's review of it.
#[test]
fn a_pull_does_not_lose_what_was_typed() {
    isolated(async {
        let site = Site::start().await;
        let review = json!({ "project": "demo", "on": "task/t", "author": VIEWER });
        support::call(&site.at("plan"), "review.start", review);
        let edits: [fn(&mut Page); 3] = [
            |page| page.fill(BODY, "My own words."),
            |page| page.choose("value=done"),
            |page| page.choose("value=approve"),
        ];
        for (at, edit) in edits.into_iter().enumerate() {
            let line = format!("theirs {at}");
            site.others_push(TASK_FILE, &line);
            let mut page = site.open().await;
            edit(&mut page);
            page.click(&[PULL]);
            assert!(site.text(TASK_FILE).contains(&line));
            assert_eq!(page.reloads(), 0, "{at}");
            let said = page.text(OUTCOME);
            assert!(said.contains("Copy what you typed, and reload"), "{said}");
            is_ready(&mut page);
            if at == 0 {
                assert_eq!(page.value(BODY), "My own words.");
            }
        }

        // The same page, with nothing changed in it.
        site.others_push(TASK_FILE, "theirs at last");
        let mut page = site.open().await;
        page.click(&[PULL]);
        assert_eq!(page.reloads(), 1);
    });
}

#[test]
fn a_conflict_names_the_documents_and_what_to_run() {
    isolated(async {
        let site = Site::start().await;
        let odd = "<b>\"it's\"&amp;.md";
        for path in [TASK_FILE, odd] {
            site.others_push(path, "theirs");
            site.commits("plan", path, "ours");
        }
        let head = site.git(&["rev-parse", "HEAD"]);
        let mut page = site.open().await;
        page.click(&[PULL]);
        let said = page.text(OUTCOME);
        for part in [
            "nothing was changed",
            "task/t (projects/demo/tasks/t.md)",
            odd,
            "`rdm remote pull origin`",
            "`rdm resolve <file>`",
        ] {
            assert!(said.contains(part), "{part}: {said}");
        }
        assert_eq!(page.reloads(), 0);
        is_ready(&mut page);
        assert_eq!(site.git(&["rev-parse", "HEAD"]), head);
        assert_eq!(site.git(&["status", "--porcelain"]), "");
    });
}

#[test]
fn a_refusal_is_shown_as_the_server_words_it() {
    isolated(async {
        let site = Site::start().await;
        site.others_push(TASK_FILE, "theirs");
        let path = site.at("plan").join(TASK_FILE);
        let edited = site.text(TASK_FILE) + "\nmine\n";
        std::fs::write(&path, &edited).unwrap();
        let mut page = site.open().await;
        page.click(&[PULL]);
        let said = page.text(OUTCOME);
        assert!(said.contains("in the way of the pull"), "{said}");
        assert!(said.contains("Nothing was changed"), "{said}");
        assert!(!said.contains("may still"), "{said}");
        assert_eq!(page.reloads(), 0);
        is_ready(&mut page);
        assert_eq!(site.text(TASK_FILE), edited);
    });
}

/// The remote takes the push, and its hook then keeps git waiting until the
/// server stops it.
#[cfg(unix)]
#[test]
fn a_push_stopped_at_the_limit_is_not_shown_as_one_that_did_not_happen() {
    use std::os::unix::fs::PermissionsExt;
    isolated(async {
        // The first limit is enough unless the machine is very busy.
        for limit in [3, 30] {
            let limit = Duration::from_secs(limit);
            let site = Site::with(|state| {
                let sync = state.sync.clone().map(|sync| Unattended { limit, ..sync });
                AppState { sync, ..state }
            })
            .await;
            site.commits("plan", "mine.md", "mine");
            // It ends with the test's directory, if nothing ends it before.
            let [took, hold] = ["took", "hold"].map(|name| site.at(name));
            std::fs::write(&hold, "").unwrap();
            let hook = site.at("bare").join("hooks/post-receive");
            let script = format!(
                "#!/bin/sh\n: > '{}'\nwhile [ -e '{}' ]; do sleep 0.05; done\n",
                took.display(),
                hold.display()
            );
            std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
            std::fs::write(&hook, script).unwrap();
            std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();

            let mut page = site.open().await;
            page.click(&[FETCH]);
            page.click(&[PUSH]);
            if !took.exists() {
                continue;
            }
            let there = printed(&site.at("bare"), &["rev-parse", "main"]);
            assert_eq!(site.git(&["rev-parse", "HEAD"]), there);
            let said = page.text(OUTCOME);
            for part in [
                &format!("limit of {} s", limit.as_secs()),
                "The remote may already have the commits",
                "a fetch shows",
                "--sync-timeout",
            ] {
                assert!(said.contains(part), "{part}: {said}");
            }
            let known =
                |ahead| format!("origin/main: {ahead} ahead, 0 behind, as of the last fetch");
            assert_eq!(page.text(STATE), known(1));
            is_ready(&mut page);
            page.click(&[FETCH]);
            assert_eq!(page.text(STATE), known(0));
            return;
        }
        panic!("no push reached the remote within its limit");
    });
}

/// A proxy that gave up, and no answer at all: what was asked for may have
/// happened.
#[test]
fn without_the_server_s_answer_the_page_does_not_say_that_nothing_happened() {
    isolated(async {
        let dir = plan_repo();
        let app = rdm_server::router::build_router(state(&dir)).layer(axum::middleware::from_fn(
            |request: axum::extract::Request, next: axum::middleware::Next| async move {
                if request.uri().path().starts_with("/ops/") {
                    return axum::http::StatusCode::GATEWAY_TIMEOUT.into_response();
                }
                next.run(request).await
            },
        ));
        let site = Site::serving(dir, app).await;
        let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let nobody = format!("http://{}", closed.local_addr().unwrap());
        drop(closed);
        for (mut page, says) in [
            (site.open().await, "did not arrive (status 504)"),
            (site.open_at(&nobody).await, "did not answer"),
        ] {
            for (button, name) in [(FETCH, "fetch"), (PULL, "pull"), (PUSH, "push")] {
                page.click(&[button]);
                let said = page.text(OUTCOME);
                assert!(said.contains(says), "{said}");
                let unsure = format!("The {name} may still have happened");
                assert!(said.contains(&unsure), "{said}");
                assert!(said.contains("reload the page to see"), "{said}");
                is_ready(&mut page);
            }
            assert_eq!(page.reloads(), 0);
        }
    });
}

#[test]
fn a_press_while_a_request_runs_sends_nothing() {
    isolated(async {
        let site = Site::start().await;
        let mut page = site.open().await;
        page.click(&[FETCH, FETCH, PULL, PUSH]);
        assert_eq!(asked(&mut page), ["fetch"]);
        is_ready(&mut page);
    });
}
