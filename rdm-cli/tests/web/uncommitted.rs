//! The banner of what the server has staged and not committed, on every page
//! of the `web` extension, and the script behind its controls, which commits
//! and discards through `/ops`. How the server learns what is staged is
//! tested in `rdm-server/tests/uncommitted.rs`, and what the page makes of it
//! in `rdm-ext-web/tests/pages.rs`.

use crate::support;

use std::net::SocketAddr;
use std::path::Path;

use rdm_server::state::AppState;
use reqwest::{Client, Method};
use serde_json::{Value, json};
use tempfile::TempDir;

/// The changeset the server is pinned to.
const SERVER_CS: &str = "server-cs";

/// What the banner is labelled, so what a page without one does not hold.
const BANNER: &str = "aria-label=\"Uncommitted changes\"";

const TASK: &str = "/projects/demo/tasks/t";
const TASK_FILE: &str = "projects/demo/tasks/t.md";

/// A server bound to loopback, over a plan repo.
struct Site {
    dir: TempDir,
    addr: SocketAddr,
    client: Client,
}

/// Seeds the plan repo at `root` with roadmap `r`, its phase `one`, task `t`
/// and a draft review of `t`, whose id it returns.
fn seed(root: &Path) -> String {
    let create = |op: &str, mut input: Value| {
        input["project"] = json!("demo");
        support::call(root, op, input)
    };
    create("roadmap.create", json!({ "slug": "r", "title": "Road" }));
    let phase = json!({ "roadmap": "r", "slug": "one", "title": "One", "number": 1 });
    create("phase.create", phase);
    create("task.create", json!({ "slug": "t", "title": "Task" }));
    let review = create("review.start", json!({ "on": "task/t", "author": "ed" }));
    review["id"].as_str().unwrap().to_string()
}

impl Site {
    /// A server over the plan repo of `dir`, its state as `adjust` makes it.
    async fn over(dir: TempDir, adjust: impl FnOnce(AppState) -> AppState) -> Site {
        let state = AppState {
            host: support::host(),
            plan_root: dir.path().to_path_buf(),
            ..Default::default()
        }
        .with_resolved_changeset(Some(SERVER_CS.to_string()));
        Site::serving(dir, rdm_server::router::build_router(adjust(state))).await
    }

    async fn serving(dir: TempDir, app: axum::Router) -> Site {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let redirect = reqwest::redirect::Policy::none();
        let client = Client::builder().redirect(redirect).build().unwrap();
        Site { dir, addr, client }
    }

    fn origin(&self) -> String {
        format!("http://{}", self.addr)
    }

    /// The answer to `GET path` as `accept`, a 200.
    async fn get(&self, path: &str, accept: &str) -> String {
        let request = self.client.get(format!("{}{path}", self.origin()));
        let answer = request.header("accept", accept).send().await.unwrap();
        assert_eq!(answer.status(), 200, "{path}");
        answer.text().await.unwrap()
    }

    async fn html(&self, path: &str) -> String {
        self.get(path, "text/html").await
    }

    /// Sends `body` to `path` as another client does.
    async fn send(&self, method: Method, path: &str, body: Value) -> Value {
        let request = self
            .client
            .request(method, format!("{}{path}", self.origin()));
        let request = request.header("accept", "application/json").json(&body);
        let answer = request.send().await.unwrap();
        assert!(answer.status().is_success(), "{path}: {answer:?}");
        let text = answer.text().await.unwrap();
        serde_json::from_str(&text).unwrap_or(Value::Null)
    }

    /// Stages an edit of the task.
    async fn edit_task(&self, body: &str) {
        let edit = json!({ "body": body });
        self.send(Method::PATCH, TASK, edit).await;
    }
}

#[tokio::test]
async fn a_plan_root_without_git_has_no_banner() {
    let dir = TempDir::new().unwrap();
    let mut store = rdm_store_fs::FsStore::new(dir.path());
    rdm_core::ops::init::init(&mut store).unwrap();
    rdm_core::ops::project::create_project(&mut store, "demo", "Demo").unwrap();
    rdm_kernel::store::Store::commit(&mut store).unwrap();
    seed(dir.path());
    let site = Site::over(dir, |state| state).await;
    site.edit_task("edited").await;
    let file = std::fs::read_to_string(site.dir.path().join(TASK_FILE)).unwrap();
    assert!(file.contains("edited"), "{file}");
    let html = site.html(TASK).await;
    for markup in [BANNER, "Commit changes", "Discard changes"] {
        assert!(!html.contains(markup), "{markup}: {html}");
    }
}

/// The tests over a git plan repo.
#[cfg(feature = "git")]
mod over_git {
    use super::*;
    use crate::extension_ui::{Contributor, host_of};
    use crate::page::Page;
    use crate::sandbox::git_test_support::{git, git_command};

    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use axum::response::IntoResponse;
    use rdm_host::adapter::AccessLevel;
    use rdm_kernel::session::SessionId;
    use rdm_kernel::store::{RelPath, Store};
    use rdm_server::access::AccessPolicy;
    use rdm_server::host::ServerHost;
    use rdm_server::state::MutationPolicy;
    use rdm_store_git::GitStore;

    /// A committed git plan repo holding what [`seed`] makes, and the id of
    /// its review.
    fn git_plan_repo() -> (TempDir, String) {
        let dir = TempDir::new().unwrap();
        let mut store = GitStore::init(dir.path()).unwrap();
        rdm_core::ops::init::init(&mut store).unwrap();
        rdm_core::ops::project::create_project(&mut store, "demo", "Demo").unwrap();
        Store::commit(&mut store).unwrap();
        let review = seed(dir.path());
        store.commit_whole_tree("seed").unwrap();
        (dir, review)
    }

    /// The controls are offered to a request that may commit, which needs
    /// them, and not to one the server would refuse.
    #[tokio::test]
    async fn the_controls_are_for_a_request_that_may_commit() {
        let at = |level, policy| {
            Site::over(git_plan_repo().0, move |state| AppState {
                access: AccessPolicy::Open(level),
                mutation_policy: policy,
                ..state
            })
        };
        for (level, policy, offered) in [
            (AccessLevel::Read, MutationPolicy::StagingOnly, false),
            (AccessLevel::Write, MutationPolicy::StagingOnly, false),
            (AccessLevel::Commit, MutationPolicy::StagingOnly, true),
            (AccessLevel::Write, MutationPolicy::Autocommit, false),
            (AccessLevel::Commit, MutationPolicy::Autocommit, true),
        ] {
            let what = format!("{level} under {policy:?}");
            let site = at(level, policy).await;
            // Staged by the server's changeset, whoever may ask for it now.
            let edited = format!("{}\nedited\n", site.read(TASK_FILE));
            site.write_as(SERVER_CS, TASK_FILE, &edited);
            let html = site.html(TASK).await;
            assert!(html.contains("1 uncommitted file(s)"), "{what}: {html}");
            assert!(html.contains(TASK_FILE), "{what}: {html}");
            for markup in ["data-rdm-uncommitted", "Commit changes", "Discard changes"] {
                assert_eq!(html.contains(markup), offered, "{markup}: {what}");
            }
            let commit = site
                .client
                .post(format!("{}/ops/repo.commit", site.origin()));
            let answer = commit.json(&json!({})).send().await.unwrap();
            let expected = if offered { 200 } else { 403 };
            assert_eq!(answer.status(), expected, "{what}");
        }
    }

    impl Site {
        /// A server over [`git_plan_repo`].
        async fn start() -> Site {
            Site::over(git_plan_repo().0, |state| state).await
        }

        /// A server of `host` over it, and the id of its review.
        async fn of(host: ServerHost) -> (Site, String) {
            let (dir, review) = git_plan_repo();
            let site = Site::over(dir, |state| state.with_host(host)).await;
            (site, review)
        }

        fn root(&self) -> &Path {
            self.dir.path()
        }

        /// The task's page in a browser, its script run.
        async fn open(&self) -> Page {
            self.open_at(&self.origin()).await
        }

        /// The task's page, its script run with its requests going to
        /// `origin`.
        async fn open_at(&self, origin: &str) -> Page {
            let html = self.html(TASK).await;
            let script = self.get("/static/uncommitted.js", "*/*").await;
            Page::open(&html, &script, origin)
        }

        async fn op(&self, op: &str, input: Value) -> Value {
            self.send(Method::POST, &format!("/ops/{op}"), input).await["output"].take()
        }

        /// The paths of the server's changeset, and of those only.
        async fn staged(&self) -> Vec<String> {
            let status = self.op("repo.status", json!({})).await;
            let files = status["changes"]["user"].as_array().unwrap().clone();
            files
                .iter()
                .map(|file| file["path"].as_str().unwrap().to_string())
                .collect()
        }

        fn git(&self, args: &[&str]) -> String {
            let out = git(self.root(), args).stdout;
            String::from_utf8(out).unwrap().trim().to_string()
        }

        fn commits(&self) -> usize {
            self.git(&["rev-list", "--count", "HEAD"]).parse().unwrap()
        }

        fn read(&self, path: &str) -> String {
            std::fs::read_to_string(self.root().join(path)).unwrap()
        }

        /// Writes `path` in changeset `id`, journaled there.
        fn write_as(&self, id: &str, path: &str, text: &str) {
            let mut store = GitStore::new(self.root())
                .unwrap()
                .with_session_id(SessionId::new(id).unwrap());
            Store::write(&mut store, &RelPath::new(path).unwrap(), text.to_string()).unwrap();
            Store::commit(&mut store).unwrap();
        }
    }

    /// What `page` has asked `/ops` for, each request's operation and input.
    fn asked(page: &mut Page) -> Vec<(String, Value)> {
        page.requests()
            .iter()
            .map(|request| {
                assert_eq!(request["method"], "POST");
                assert_eq!(request["headers"]["Content-Type"], "application/json");
                let op = request["path"].as_str().unwrap().strip_prefix("/ops/");
                let input = serde_json::from_str(request["body"].as_str().unwrap());
                (op.unwrap().to_string(), input.unwrap())
            })
            .collect()
    }

    /// One request of [`asked`].
    fn request(op: &str, input: Value) -> (String, Value) {
        (op.to_string(), input)
    }

    // The elements of the banner, by the attribute that marks each.
    const COUNT: &str = "data-rdm-count";
    const FILES: &str = "data-rdm-files";
    const CONTROLS: &str = "data-rdm-controls";
    const FORM: &str = "data-rdm-commit";
    const MESSAGE: &str = "data-rdm-message";
    const COMMIT: &str = "data-rdm-commit-button";
    const DISCARD: &str = "data-rdm-discard";
    const CONFIRM: &str = "data-rdm-confirm";
    const REALLY: &str = "data-rdm-discard-confirm";
    const KEEP: &str = "data-rdm-keep";
    const OUTCOME: &str = "data-rdm-outcome";

    /// The controls are shown and work, and no confirmation is asked for.
    fn is_ready(page: &mut Page) {
        assert!(page.shown(CONTROLS) && !page.shown(CONFIRM));
        assert!(!page.disabled(COMMIT) && !page.disabled(DISCARD));
    }

    #[tokio::test]
    async fn every_page_lists_what_the_server_staged() {
        let acme = Contributor::new("acme").page("/board", "Board");
        let (site, review) = Site::of(host_of(&[&acme])).await;
        let pages = [
            "/",
            "/projects",
            "/projects/demo/roadmaps",
            "/projects/demo/roadmaps/r",
            "/projects/demo/roadmaps/r/phases/one",
            "/projects/demo/tasks",
            TASK,
            "/projects/demo/search?q=task",
            "/projects/demo/annotations?target=src/lib.rs",
            "/x/acme/board",
        ];
        for path in pages {
            let html = site.html(path).await;
            assert!(!html.contains(BANNER), "{path}: {html}");
        }

        site.edit_task("edited").await;
        let new = json!({ "slug": "new", "title": "New" });
        site.send(Method::POST, "/projects/demo/tasks", new).await;
        let review_path = format!("/projects/demo/reviews/{review}");
        site.send(Method::DELETE, &review_path, json!({})).await;

        let staged = [
            ("deleted", format!("projects/demo/reviews/{review}.md")),
            ("added", "projects/demo/tasks/new.md".to_string()),
            ("modified", TASK_FILE.to_string()),
        ];
        for path in pages {
            let html = site.html(path).await;
            assert_eq!(html.matches(BANNER).count(), 1, "{path}: {html}");
            assert!(html.contains("3 uncommitted file(s)"), "{path}: {html}");
            // Without it the controls stay hidden.
            let script = "<script src=\"/static/uncommitted.js\" defer>";
            assert!(html.contains(script), "{path}: {html}");
            for (change, file) in &staged {
                let row = format!("{change}</span> <code>{file}</code>");
                assert!(html.contains(&row), "{path}: {row}: {html}");
            }
        }
    }

    #[tokio::test]
    async fn another_session_s_files_are_not_in_the_banner() {
        let site = Site::start().await;
        site.write_as("another", "theirs.md", "theirs");
        assert!(!site.html(TASK).await.contains(BANNER));
        site.edit_task("edited").await;
        let html = site.html(TASK).await;
        assert!(html.contains("1 uncommitted file(s)"), "{html}");
        assert!(!html.contains("theirs.md"), "{html}");
    }

    #[tokio::test]
    async fn json_and_hal_answers_carry_no_banner() {
        let site = Site::start().await;
        let types = ["application/json", "application/hal+json"];
        let mut before = Vec::new();
        for accept in types {
            before.push(site.get("/projects/demo/roadmaps/r", accept).await);
        }
        site.edit_task("edited").await;
        for (accept, before) in types.iter().zip(before) {
            let after = site.get("/projects/demo/roadmaps/r", accept).await;
            assert_eq!(after, before, "{accept}");
        }
    }

    #[tokio::test]
    async fn a_server_that_commits_every_mutation_has_no_banner() {
        let site = Site::over(git_plan_repo().0, |mut state| {
            state.mutation_policy = MutationPolicy::Autocommit;
            state
        })
        .await;
        let before = site.commits();
        site.edit_task("edited").await;
        assert_eq!(site.commits(), before + 1);
        let html = site.html(TASK).await;
        assert!(html.contains("edited"), "{html}");
        assert!(!html.contains(BANNER), "{html}");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_page_without_a_banner_does_nothing() {
        let site = Site::start().await;
        assert!(site.open().await.requests().is_empty());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_commit_button_lands_one_commit_with_the_message() {
        let site = Site::start().await;
        site.write_as("another", "theirs.md", "theirs");
        site.edit_task("edited").await;
        let before = site.commits();

        let mut page = site.open().await;
        is_ready(&mut page);
        assert!(asked(&mut page).is_empty(), "opening it asks nothing");
        page.fill(MESSAGE, "Edit the \"task\"");
        page.click(&[COMMIT]);

        assert_eq!(
            asked(&mut page),
            [
                request("repo.commit", json!({ "message": "Edit the \"task\"" })),
                request("repo.status", json!({})),
            ]
        );
        assert_eq!(site.commits(), before + 1);
        assert_eq!(site.git(&["log", "-1", "--format=%B"]), "Edit the \"task\"");
        let files = site.git(&["show", "--name-only", "--format=", "HEAD"]);
        assert_eq!(files, TASK_FILE);
        assert!(site.staged().await.is_empty());

        let sha = site.git(&["rev-parse", "HEAD"]);
        let said = format!(
            "Committed 1 file(s) as {}. Reload the page to see their new dates.",
            &sha[..12]
        );
        assert_eq!(page.text(OUTCOME), said);
        assert!(page.shown(OUTCOME));
        assert!(!page.shown(FILES) && !page.shown(CONTROLS));
        assert_eq!(page.value(MESSAGE), "");
        assert_eq!(page.reloads(), 0, "an edit being typed is not lost");
        assert!(!site.html(TASK).await.contains(BANNER));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_blank_message_uses_the_generated_summary() {
        let site = Site::start().await;
        for (text, typed) in [("one", ""), ("two", "  \t")] {
            site.edit_task(text).await;
            let mut page = site.open().await;
            page.fill(MESSAGE, typed);
            page.submit(FORM);
            assert_eq!(asked(&mut page)[0], request("repo.commit", json!({})));
            let subject = site.git(&["log", "-1", "--format=%s"]);
            assert_eq!(subject, format!("rdm: update {TASK_FILE}"), "{typed:?}");
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_commit_names_the_files_it_left_out() {
        let site = Site::start().await;
        site.edit_task("edited").await;
        site.write_as(SERVER_CS, "gone.md", "gone");
        let mut page = site.open().await;
        std::fs::remove_file(site.root().join("gone.md")).unwrap();
        page.click(&[COMMIT]);
        let said = page.text(OUTCOME);
        assert!(said.starts_with("Committed 1 file(s) as "), "{said}");
        let note = "Not committed, no longer on disk: gone.md.";
        assert!(said.ends_with(note), "{said}");

        // Nothing else is staged: no commit at all.
        site.write_as(SERVER_CS, "gone.md", "gone");
        let mut page = site.open().await;
        std::fs::remove_file(site.root().join("gone.md")).unwrap();
        let before = site.commits();
        page.click(&[COMMIT]);
        assert_eq!(page.text(OUTCOME), format!("Nothing was committed. {note}"));
        assert_eq!(site.commits(), before);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_commit_after_another_tab_s_finds_nothing_left() {
        let site = Site::start().await;
        site.edit_task("edited").await;
        let mut page = site.open().await;
        site.op("repo.commit", json!({})).await;
        let before = site.commits();
        page.click(&[COMMIT]);
        assert_eq!(page.text(OUTCOME), "Nothing was left to commit.");
        assert!(!page.shown(FILES) && !page.shown(CONTROLS));
        assert_eq!(site.commits(), before);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn discard_asks_before_it_sends_force() {
        let site = Site::start().await;
        let committed = site.read(TASK_FILE);
        site.edit_task("edited").await;
        let mut page = site.open().await;
        assert!(!page.shown(CONFIRM));

        page.click(&[DISCARD]);
        assert!(page.shown(CONFIRM) && !page.shown(CONTROLS));
        page.click(&[KEEP]);
        is_ready(&mut page);
        assert_eq!(asked(&mut page), [request("repo.status", json!({}))]);
        assert_eq!(site.staged().await, [TASK_FILE]);

        page.click(&[DISCARD]);
        page.click(&[REALLY]);
        assert_eq!(
            asked(&mut page)[1..],
            [
                request("repo.status", json!({})),
                request("repo.discard", json!({ "force": true })),
            ]
        );
        assert_eq!(page.reloads(), 1);
        assert_eq!(site.read(TASK_FILE), committed);
        assert!(!site.html(TASK).await.contains(BANNER));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_confirmation_is_for_what_is_staged_when_it_is_asked() {
        let site = Site::start().await;
        site.edit_task("edited").await;
        let mut page = site.open().await;
        assert_eq!(page.text(COUNT), "1 uncommitted file(s)");
        let new = json!({ "slug": "new", "title": "New" });
        site.send(Method::POST, "/projects/demo/tasks", new).await;
        page.click(&[DISCARD]);
        assert_eq!(page.text(COUNT), "2 uncommitted file(s)");
        assert_eq!(page.text(REALLY), "Discard 2 file(s)");
        let files = page.text(FILES);
        assert!(
            files.contains("added projects/demo/tasks/new.md"),
            "{files}"
        );
        assert!(files.contains(&format!("modified {TASK_FILE}")), "{files}");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_discard_after_another_tab_s_finds_nothing_left() {
        let site = Site::start().await;
        let nothing = "Nothing is left to discard.";

        // Before it is asked for.
        site.edit_task("edited").await;
        let mut page = site.open().await;
        site.op("repo.commit", json!({})).await;
        page.click(&[DISCARD]);
        assert_eq!(page.text(OUTCOME), nothing);
        assert!(!page.shown(CONFIRM) && !page.shown(CONTROLS) && !page.shown(FILES));

        // Before it is confirmed.
        site.edit_task("edited again").await;
        let mut page = site.open().await;
        page.click(&[DISCARD]);
        site.op("repo.discard", json!({ "force": true })).await;
        page.click(&[REALLY]);
        assert_eq!(page.text(OUTCOME), nothing);
        assert!(!page.shown(CONFIRM) && !page.shown(CONTROLS) && !page.shown(FILES));
        assert_eq!(page.reloads(), 0);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_discard_names_the_files_it_left_and_does_not_reload() {
        let site = Site::start().await;
        site.edit_task("edited").await;
        site.write_as(SERVER_CS, "shared.md", "ours");
        let mut page = site.open().await;
        page.click(&[DISCARD]);
        site.write_as("another", "shared.md", "theirs");
        page.click(&[REALLY]);
        assert_eq!(
            page.text(OUTCOME),
            "Discarded 1 file(s). Left in place, changed by another session: shared.md. \
             Reload the page before you edit it."
        );
        assert_eq!(page.reloads(), 0, "the message stays");
        assert!(!page.shown(CONFIRM));
        assert_eq!(site.read("shared.md"), "theirs");
    }

    /// Leaves the plan repo of `site` mid-merge, `conflict.md` unresolved, as
    /// an operator's conflicting pull would.
    fn start_conflicting_merge(site: &Site) {
        site.git(&["reset", "-q"]);
        site.git(&["checkout", "-q", "-b", "side"]);
        for (branch, text) in [("side", "side\n"), ("-", "main\n")] {
            if branch == "-" {
                site.git(&["checkout", "-q", "-"]);
            }
            std::fs::write(site.root().join("conflict.md"), text).unwrap();
            site.git(&["add", "conflict.md"]);
            site.git(&["commit", "-q", "-m", branch]);
        }
        let merge = git_command()
            .args(["merge", "side"])
            .current_dir(site.root())
            .output()
            .unwrap();
        assert!(!merge.status.success(), "it was to conflict: {merge:?}");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_refused_discard_is_shown_and_leaves_the_change() {
        let site = Site::start().await;
        site.edit_task("edited").await;
        start_conflicting_merge(&site);
        let mut page = site.open().await;
        page.click(&[DISCARD]);
        page.click(&[REALLY]);
        let said = page.text(OUTCOME);
        assert!(said.contains("rdm discard --force"), "{said}");
        is_ready(&mut page);
        assert_eq!(page.reloads(), 0);

        assert!(site.root().join(".git/MERGE_HEAD").exists());
        assert!(site.read(TASK_FILE).contains("edited"));
        assert!(site.staged().await.contains(&TASK_FILE.to_string()));
        let html = site.html(TASK).await;
        assert!(html.contains(BANNER), "{html}");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_conflict_is_shown_and_leaves_the_change() {
        let site = Site::start().await;
        let path = "<b>\"it's\"&amp;.md";
        site.write_as(SERVER_CS, "<b>\"it's\"&amp;.md", "ours");
        let mut page = site.open().await;
        site.write_as("another", path, "theirs");
        let before = site.commits();
        page.fill(MESSAGE, "Keep this message");
        page.click(&[COMMIT]);
        let said = page.text(OUTCOME);
        assert!(said.contains(path), "the detail as text: {said}");
        is_ready(&mut page);
        assert_eq!(page.value(MESSAGE), "Keep this message");
        assert_eq!(site.commits(), before);
        assert_eq!(site.staged().await, [path]);
        assert!(site.html(TASK).await.contains(BANNER));

        // And the path, in the list the script makes.
        page.click(&[DISCARD]);
        let files = page.text(FILES);
        assert!(files.contains(&format!("added {path}")), "{files}");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_server_that_is_gone_is_said_to_be() {
        let site = Site::start().await;
        site.edit_task("edited").await;
        let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let origin = format!("http://{}", closed.local_addr().unwrap());
        drop(closed);
        let mut page = site.open_at(&origin).await;
        for button in [COMMIT, DISCARD] {
            page.click(&[button]);
            assert_eq!(page.text(OUTCOME), "The server could not be reached.");
            is_ready(&mut page);
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_press_while_a_request_runs_sends_nothing() {
        let site = Site::start().await;
        site.edit_task("edited").await;
        let mut page = site.open().await;
        page.click(&[DISCARD, DISCARD, COMMIT]);
        assert_eq!(asked(&mut page), [request("repo.status", json!({}))]);
        page.click(&[REALLY, REALLY, KEEP]);
        let sent = asked(&mut page);
        assert_eq!(sent.len(), 2, "{sent:?}");

        site.edit_task("edited").await;
        let mut page = site.open().await;
        page.click(&[COMMIT, COMMIT, DISCARD]);
        let sent = asked(&mut page);
        let ops: Vec<&str> = sent.iter().map(|(op, _)| op.as_str()).collect();
        assert_eq!(ops, ["repo.commit", "repo.status"]);
    }

    /// A server whose `repo.status` fails while the flag is set, without a
    /// problem to say why.
    async fn failing_status() -> (Site, Arc<AtomicBool>) {
        let (dir, _) = git_plan_repo();
        let state = AppState {
            host: support::host(),
            plan_root: dir.path().to_path_buf(),
            ..Default::default()
        }
        .with_resolved_changeset(Some(SERVER_CS.to_string()));
        let fails = Arc::new(AtomicBool::new(false));
        let failing = fails.clone();
        let app = rdm_server::router::build_router(state).layer(axum::middleware::from_fn(
            move |request: axum::extract::Request, next: axum::middleware::Next| {
                let fail =
                    failing.load(Ordering::SeqCst) && request.uri().path() == "/ops/repo.status";
                async move {
                    if fail {
                        return axum::http::StatusCode::BAD_GATEWAY.into_response();
                    }
                    next.run(request).await
                }
            },
        ));
        (Site::serving(dir, app).await, fails)
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_action_that_worked_is_not_undone_by_a_list_that_cannot_be_read() {
        let (site, fails) = failing_status().await;
        let stale = "The list could not be refreshed.";

        site.edit_task("edited").await;
        let mut page = site.open().await;
        fails.store(true, Ordering::SeqCst);
        // Without a problem, the status is all there is to say.
        page.click(&[DISCARD]);
        assert_eq!(page.text(OUTCOME), "Error 502");
        is_ready(&mut page);
        page.click(&[COMMIT]);
        let said = page.text(OUTCOME);
        assert!(said.starts_with("Committed 1 file(s) as "), "{said}");
        assert!(said.ends_with(stale), "{said}");
        is_ready(&mut page);

        fails.store(false, Ordering::SeqCst);
        site.edit_task("edited again").await;
        site.write_as(SERVER_CS, "shared.md", "ours");
        let mut page = site.open().await;
        page.click(&[DISCARD]);
        site.write_as("another", "shared.md", "theirs");
        fails.store(true, Ordering::SeqCst);
        page.click(&[REALLY]);
        let said = page.text(OUTCOME);
        assert!(said.starts_with("Discarded 1 file(s)."), "{said}");
        assert!(said.ends_with(stale), "{said}");
        assert_eq!(page.reloads(), 0);
    }
}
