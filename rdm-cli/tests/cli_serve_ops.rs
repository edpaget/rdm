//! `rdm serve` serves every operation of the CLI's host over `/ops`: one
//! of every compiled built-in, every `local` one refused naming a command,
//! a trusted executable's — one process, shared, restarted after a kill,
//! never holding up a built-in, filling the slots of the project pages and
//! showing its own beside them — and `--autocommit`, `--changeset` and
//! `--quick-filter`.
//!
//! Every test runs a real `rdm serve` with its own `HOME` and XDG config,
//! cache and data directories ([`Fixture`]), and speaks raw HTTP/1.1 to it.

#[path = "support/ext_fixture.rs"]
mod ext_fixture;
#[path = "common/sandbox.rs"]
mod sandbox;
#[path = "support/serve.rs"]
mod serve;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use rdm_devtools::ext_fixture::{APP_JS, BOARD_CSS, BOARD_JS, Scenario, SlotDoes, SlotScenario};
use rdm_host::{EventDetail, EventName, Pages, Subscription};
use serde_json::{Value, json};

use ext_fixture::{Fixture, log_of, path_str, starts, trusted_acme};
use sandbox::git_test_support::{git, git_command};
use serve::Served;

/// One non-local read of each built-in extension, and its input, over the
/// fixture's project `p`.
fn reads() -> BTreeMap<&'static str, (&'static str, Value)> {
    let task = json!({ "kind": "task", "slug": "t" });
    BTreeMap::from([
        ("kernel", ("doc.list", json!({ "project": "p" }))),
        ("repo", ("session.id", json!({}))),
        (
            "gates",
            ("gate.check", json!({ "project": "p", "item": task })),
        ),
        ("citations", ("citation.list", json!({ "project": "p" }))),
        ("guidance", ("guidance.list", json!({ "project": "p" }))),
        ("links", ("link.check", json!({ "project": "p" }))),
        ("models", ("model.show", json!({}))),
        ("plans", ("plan.list", json!({ "project": "p" }))),
        ("projects", ("project.list", json!({}))),
        ("reviews", ("review.list", json!({ "project": "p" }))),
        ("roadmaps", ("roadmap.list", json!({ "project": "p" }))),
        ("runs", ("run.list", json!({ "project": "p" }))),
        ("search", ("tag.list", json!({ "project": "p" }))),
        ("tasks", ("task.list", json!({ "project": "p" }))),
        ("web", ("web.tasks", page_request("/projects/p/tasks"))),
        (
            "worktrees",
            ("worktree.status", json!({ "project": "p", "item": task })),
        ),
    ])
}

/// The input of `web`'s operation for `GET path`, a page of project `p`.
fn page_request(path: &str) -> Value {
    json!({
        "method": "GET",
        "path": path,
        "mount": "",
        "params": { "project": "p" },
        "query": [],
        "media_type": "text/html",
        "pages": Pages::fallback("/projects/{project}/docs/{kind}/{id}"),
    })
}

/// Gives the fixture's project `p` a source repository holding one guidance
/// document, which `guidance.list` reads and `citation.list` lists as
/// uncited.
fn attach_source(fx: &Fixture) {
    let source = fx.dir("source");
    create_source(&source);
    fx.run_ok(&["project", "update", "p", "--source-repo", path_str(&source)]);
}

/// Creates a repository at `source` holding one guidance document.
fn create_source(source: &Path) {
    std::fs::create_dir_all(source.join("docs/guidance")).unwrap();
    std::fs::write(
        source.join("docs/guidance/rules.md"),
        "---\ntitle: Rules\nkind: practice\nstages: [review]\n---\n\n### R-1 — One rule\n",
    )
    .unwrap();
    git(source, &["init", "-b", "main"]);
    git(source, &["add", "--all"]);
    git(source, &["commit", "-m", "rules"]);
}

/// The operations `GET /ops` lists.
fn operations(served: &Served) -> Vec<Value> {
    let resp = served.get("/ops", "application/json");
    assert_eq!(resp.status, 200, "{}", resp.body);
    resp.json()["operations"].as_array().unwrap().clone()
}

/// Whether `op`, as `GET /ops` lists it, is `local`.
fn is_local(op: &Value) -> bool {
    op["hints"]["local"] == Value::Bool(true)
}

#[test]
fn every_builtin_extension_answers_over_ops() {
    let fx = Fixture::new();
    attach_source(&fx);
    let served = Served::start(&fx, &[]);
    let reads = reads();

    let mut by_extension: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    for op in operations(&served) {
        by_extension
            .entry(op["extension"].as_str().unwrap().to_string())
            .or_default()
            .push(op);
    }
    for (extension, ops) in &by_extension {
        assert!(
            reads.contains_key(extension.as_str()) || ops.iter().all(is_local),
            "`{extension}` has a non-local operation but no read in the table"
        );
    }

    for (extension, (op, input)) in &reads {
        let resp = served.post(&format!("/ops/{op}"), input);
        assert_eq!(resp.status, 200, "{extension} {op}: {}", resp.body);
        assert!(
            resp.json().get("output").is_some(),
            "{extension} {op}: {}",
            resp.body
        );
    }
}

/// The first line `git <args>` prints in `dir`.
fn git_line(dir: &Path, args: &[&str]) -> String {
    let out = String::from_utf8(git(dir, args).stdout).unwrap();
    out.lines().next().unwrap_or_default().to_string()
}

#[test]
fn a_change_review_submitted_over_ops_keeps_its_commits_and_shows_them_to_nobody() {
    let fx = Fixture::new();
    attach_source(&fx);
    let source = fx.dir("source");
    git(&source, &["checkout", "-q", "-b", "topic"]);
    std::fs::write(source.join("topic.txt"), "topic\n").unwrap();
    git(&source, &["add", "--all"]);
    git(&source, &["commit", "-q", "-m", "topic"]);
    let head = git_line(&source, &["rev-parse", "HEAD"]);
    git(&source, &["checkout", "-q", "main"]);
    let plan = ["plan", "create", "way", "--implements", "task/t"];
    let plan = [&plan[..], &["--title", "Way", "--body", "So.", "--no-edit"]].concat();
    fx.run_ok(&[&plan[..], &["--project", "p"]].concat());

    let served = Served::start(&fx, &[]);
    let start = || {
        let input = json!({
            "project": "p", "on": format!("change/{head}"), "implements": "plan/way",
            "author": "reader"
        });
        served.post("/ops/review.start", &input)
    };
    let started = start();
    assert_eq!(started.status, 200, "{}", started.body);
    let id = started.json()["output"]["id"].as_str().unwrap().to_string();
    let submit = json!({ "project": "p", "review_id": id, "verdict": "approve", "body": "Read." });
    let submitted = served.post("/ops/review.submit", &submit);
    assert_eq!(submitted.status, 200, "{}", submitted.body);
    let kept = format!("refs/rdm/reviews/{id}");
    assert_eq!(git_line(&source, &["rev-parse", &kept]), head);

    git(&source, &["branch", "-q", "-D", "topic"]);
    let hidden = start();
    assert_ne!(hidden.status, 200, "{}", hidden.body);
}

#[test]
fn guidance_for_a_range_is_refused_naming_the_inputs_that_work() {
    let fx = Fixture::new();
    attach_source(&fx);
    let served = Served::start(&fx, &[]);
    for op in ["guidance.list", "guidance.show"] {
        let resp = served.post(
            &format!("/ops/{op}"),
            &json!({ "project": "p", "base": "main", "head": "main" }),
        );
        assert_eq!(resp.status, 409, "{op}: {}", resp.body);
        let detail = resp.json()["detail"].as_str().unwrap().to_string();
        assert!(detail.contains("`paths`"), "{op}: {detail}");

        let resp = served.post(
            &format!("/ops/{op}"),
            &json!({ "project": "p", "paths": ["src/lib.rs"], "at": "main" }),
        );
        assert_eq!(resp.status, 200, "{op}: {}", resp.body);
        let documents = resp.json()["output"]["documents"].clone();
        assert_eq!(documents.as_array().unwrap().len(), 1, "{op}: {documents}");
    }
}

#[test]
fn every_local_operation_is_forbidden_naming_a_command() {
    let fx = Fixture::new();
    let served = Served::start(&fx, &[]);
    let local: Vec<String> = operations(&served)
        .iter()
        .filter(|op| is_local(op))
        .map(|op| op["name"].as_str().unwrap().to_string())
        .collect();
    assert!(!local.is_empty(), "the built-ins declare local operations");
    for name in &local {
        let resp = served.post(&format!("/ops/{name}"), &json!({}));
        assert_eq!(resp.status, 403, "{name}: {}", resp.body);
        let detail = resp.json()["detail"].as_str().unwrap().to_string();
        assert!(detail.contains("`rdm "), "{name}: {detail}");
    }
}

#[test]
fn agent_operations_are_refused() {
    let fx = Fixture::new();
    let served = Served::start(&fx, &[]);
    for (name, input) in [
        ("agent.launch", json!({ "dir": ".", "prompt": "fix it" })),
        ("agent.list", json!({})),
        ("agent.focus", json!({ "session": "fix" })),
        ("agent.stop", json!({ "session": "fix" })),
        ("agent.register", json!({ "dir": ".", "agent": "claude" })),
        ("agent.unregister", json!({ "session": "fix" })),
    ] {
        let resp = served.post(&format!("/ops/{name}"), &input);
        assert_eq!(resp.status, 403, "{name}: {}", resp.body);
        let command = format!("`rdm {}", name.replace('.', " "));
        assert!(resp.body.contains(&command), "{name}: {}", resp.body);
    }
    assert!(!fx.sandbox.xdg_state.join("rdm/agents").exists());
}

/// Installs the fixture `fx` and trusts it in the global config.
fn trusted_fixture(fx: &Fixture) -> PathBuf {
    let exe = fx.install("rdm-ext-fx", Scenario::new("fx"));
    fx.write_global(&format!(
        "[extensions.trusted.fx]\npath = {:?}\n",
        path_str(&exe)
    ));
    exe
}

/// The pid the fixture at `exe` last logged starting with.
fn last_pid(exe: &Path) -> String {
    std::fs::read_to_string(log_of(exe))
        .unwrap()
        .lines()
        .filter_map(|line| line.strip_prefix("start "))
        .next_back()
        .expect("the fixture started")
        .to_string()
}

/// How many `fx.wait` calls the fixture at `exe` has begun.
fn waits_begun(exe: &Path) -> usize {
    std::fs::read_to_string(log_of(exe))
        .unwrap_or_default()
        .lines()
        .filter(|line| *line == "call wait")
        .count()
}

#[cfg(unix)]
#[test]
fn a_trusted_executable_is_served_shared_and_restarted() {
    let fx = Fixture::new();
    let exe = trusted_fixture(&fx);
    let served = Served::start(&fx, &[]);

    let resp = served.post("/ops/fx.echo", &json!({ "text": "hello" }));
    assert_eq!(resp.status, 200, "{}", resp.body);
    assert_eq!(resp.json()["output"]["text"], "hello");
    let running = starts(&exe);

    std::thread::scope(|scope| {
        let calls: Vec<_> = (0..2)
            .map(|_| scope.spawn(|| served.post("/ops/fx.wait", &json!({ "ms": 300 }))))
            .collect();
        for call in calls {
            let resp = call.join().unwrap();
            assert_eq!(resp.status, 200, "{}", resp.body);
        }
    });
    assert_eq!(
        starts(&exe),
        running,
        "both calls were served by one process"
    );

    let killed = std::process::Command::new("kill")
        .args(["-9", &last_pid(&exe)])
        .status()
        .unwrap();
    assert!(killed.success());

    // The first call after the kill may meet the dead child and report the
    // crash; a later one starts a new child.
    let answered = (0..3).any(|_| {
        served
            .post("/ops/fx.echo", &json!({ "text": "again" }))
            .status
            == 200
    });
    assert!(
        answered,
        "no call answered after the kill: {}",
        served.stderr()
    );
    assert_eq!(starts(&exe), running + 1, "one new process");
}

/// What an extension's operation does for an HTTP caller is no more than the
/// caller could ask for by name: the operations it calls are held to the
/// same rules.
#[cfg(unix)]
#[test]
fn an_executable_s_nested_calls_are_held_to_the_http_policy() {
    let fx = Fixture::new();
    trusted_fixture(&fx);
    let local = fx.dir("home");
    let served = Served::start(&fx, &[]);
    let project = || served.post("/ops/project.show", &json!({ "name": "p" }));
    let before = project().json();
    let status = || served.post("/ops/repo.status", &json!({ "all": true }));
    let clean = status().json();

    for (op, input, command) in [
        (
            "project.update",
            json!({ "name": "p", "source_repo": path_str(&local) }),
            "rdm project update",
        ),
        (
            "project.update",
            json!({ "name": "p", "source_repo": "/nowhere/yet" }),
            "rdm project update",
        ),
        (
            "config.set",
            json!({ "key": "gates.reviewed", "value": "true" }),
            "rdm config set",
        ),
    ] {
        let nested = served.post(
            "/ops/fx.nested",
            &json!({ "op": op, "input": input, "strict": true }),
        );
        assert_eq!(nested.status, 403, "{op}: {}", nested.body);
        let detail = nested.json()["detail"].as_str().unwrap().to_string();
        assert!(detail.contains(command), "{op}: {detail}");
        assert_eq!(served.post(&format!("/ops/{op}"), &input).status, 403);
    }
    assert_eq!(project().json(), before);
    assert_eq!(status().json(), clean, "nothing was written");

    let url = "https://example.com/org/repo";
    let resp = served.post(
        "/ops/fx.nested",
        &json!({ "op": "project.update", "input": { "name": "p", "source_repo": url } }),
    );
    assert_eq!(resp.status, 200, "{}", resp.body);
    assert_eq!(project().json()["output"]["source"]["repo"], url);

    // The operator, at a shell, still names a path.
    fx.run_ok(&["project", "update", "p", "--source-repo", path_str(&local)]);
    assert_eq!(
        project().json()["output"]["source"]["repo"],
        path_str(&local)
    );
}

/// A trusted executable's route and asset, declared in its manifest and
/// answered over the protocol: a read, a write that calls a built-in's
/// operation, and one an event subscriber refuses.
#[cfg(unix)]
#[test]
fn a_trusted_executable_s_route_and_asset_are_served_under_x() {
    let fx = Fixture::new();
    let exe = fx.install(
        "rdm-ext-fx",
        Scenario {
            routes: true,
            subscriptions: vec![Subscription {
                event: EventName::Validate,
                kinds: vec!["task".to_string()],
                detail: EventDetail::Full,
            }],
            ..Scenario::new("fx")
        },
    );
    fx.write_global(&format!(
        "[extensions.trusted.fx]\npath = {:?}\n",
        path_str(&exe)
    ));
    let served = Served::start(&fx, &[]);

    let echo = served.request("GET", "/x/fx/echo/a%2Fb", &[("X-Rdm-Actor", "ed")], "");
    assert_eq!(echo.status, 200, "{}", echo.body);
    assert_eq!(
        echo.json(),
        json!({ "text": "a/b", "mount": "/x/fx", "actor": "ed" })
    );
    assert_eq!(echo.header("x-rdm-staged"), None);

    let script = served.get("/x/fx/app.js", "*/*");
    assert_eq!(script.status, 200);
    assert_eq!(script.body, APP_JS);
    assert_eq!(script.header("content-type"), Some("text/javascript"));

    let post = |slug: &str, title: &str| {
        served.post(
            "/x/fx/tasks?project=p",
            &json!({ "slug": slug, "title": title }),
        )
    };
    let show = |slug: &str| served.post("/ops/task.show", &json!({ "project": "p", "slug": slug }));
    let refused = post("no", "forbidden");
    assert_eq!(refused.status, 409, "{}", refused.body);
    assert!(
        refused.body.contains("may not be titled"),
        "{}",
        refused.body
    );
    assert_eq!(refused.header("x-rdm-staged"), None);
    assert_eq!(show("no").status, 404);

    let created = post("yes", "Yes");
    assert_eq!(created.status, 201, "{}", created.body);
    assert!(created.header("x-rdm-staged").is_some());
    let page = created.header("location").unwrap();
    assert_eq!(
        served.get(page, "application/hal+json").status,
        200,
        "{page}"
    );
    assert_eq!(show("yes").json()["output"]["title"], "Yes");
}

#[cfg(unix)]
#[test]
fn contributed_fields_are_in_the_task_s_json_at_both_routes() {
    let fx = Fixture::new();
    trusted_acme(&fx);
    let served = Served::start(&fx, &[]);
    let set = |value: Value| {
        served.post(
            "/ops/acme-dag.set-field",
            &json!({ "project": "p", "doc": "task/t", "field": "acme_weight", "value": value }),
        )
    };
    let shown = |page: &str| {
        let answer = served.get(page, "application/hal+json");
        assert_eq!(answer.status, 200, "{page}: {}", answer.body);
        answer.json()["contributed"].take()
    };
    let pages = ["/projects/p/tasks/t", "/projects/p/docs/task/t"];
    for page in pages {
        assert_eq!(shown(page), Value::Null, "{page}");
    }
    assert_eq!(set(json!(3)).status, 200);
    let refused = set(json!("soon"));
    assert_eq!(refused.status, 400, "{}", refused.body);
    assert!(refused.body.contains("acme_weight"), "{}", refused.body);
    for page in pages {
        assert_eq!(
            shown(page),
            json!([{ "extension": "acme-dag", "field": "acme_weight", "value": 3 }]),
            "{page}"
        );
    }
}

/// A trusted executable's route that calls the operation its request names
/// can reach no more than `/ops` can, and what it may not reach writes
/// nothing.
#[cfg(unix)]
#[test]
fn an_executable_s_route_is_held_to_the_http_policy() {
    let fx = Fixture::new();
    let exe = fx.install(
        "rdm-ext-fx",
        Scenario {
            routes: true,
            ..Scenario::new("fx")
        },
    );
    fx.write_global(&format!(
        "[extensions.trusted.fx]\npath = {:?}\n",
        path_str(&exe)
    ));
    let local = fx.dir("home");
    let served = Served::start(&fx, &[]);
    let project = || {
        served
            .post("/ops/project.show", &json!({ "name": "p" }))
            .json()
    };
    let status = || {
        served
            .post("/ops/repo.status", &json!({ "all": true }))
            .json()
    };
    let (before, clean) = (project(), status());

    let update = |source: &str| json!({ "op": "project.update", "input": { "name": "p", "source_repo": source } });
    for asked in [
        update(path_str(&local)),
        update("/nowhere/yet"),
        json!({ "op": "config.set", "input": { "key": "gates.reviewed", "value": "true" } }),
    ] {
        let answer = served.post("/x/fx/nested", &asked);
        assert_eq!(answer.status, 403, "{asked}: {}", answer.body);
        assert_eq!(answer.header("x-rdm-staged"), None, "{asked}");
    }
    assert_eq!(project(), before);
    assert_eq!(status(), clean, "nothing was written");

    let url = "https://example.com/org/repo";
    let answer = served.post("/x/fx/nested", &update(url));
    assert_eq!(answer.status, 200, "{}", answer.body);
    assert_eq!(project()["output"]["source"]["repo"], url);
}

/// An extension the server's host has not registered is named once, at start.
#[test]
fn serve_names_a_refused_extension_when_it_starts() {
    let fx = Fixture::new();
    let missing = fx.dir("bin").join("rdm-ext-gone");
    fx.write_global(&format!(
        "[extensions.trusted.gone]\npath = {:?}\n",
        path_str(&missing)
    ));
    let served = Served::start(&fx, &[]);
    let boot = served.stderr();
    let named = boot
        .lines()
        .filter(|line| line.starts_with("WARN: ") && line.contains("gone"));
    assert_eq!(named.count(), 1, "{boot}");
}

#[test]
fn a_builtin_request_does_not_wait_on_an_executable() {
    let fx = Fixture::new();
    let exe = trusted_fixture(&fx);
    let served = Served::start(&fx, &[]);
    let ms = 3000;

    std::thread::scope(|scope| {
        let sent = Instant::now();
        let waiting = scope.spawn(|| served.post("/ops/fx.wait", &json!({ "ms": ms })));
        while waits_begun(&exe) == 0 {
            assert!(
                sent.elapsed() < Duration::from_secs(30),
                "the wait call never began: {}",
                served.stderr()
            );
            std::thread::sleep(Duration::from_millis(10));
        }

        let resp = served.post("/ops/task.list", &json!({ "project": "p" }));
        assert_eq!(resp.status, 200, "{}", resp.body);
        assert!(
            !waiting.is_finished(),
            "the built-in answered only after the executable's call"
        );

        let resp = waiting.join().unwrap();
        assert_eq!(resp.status, 200, "{}", resp.body);
        assert!(
            sent.elapsed() >= Duration::from_millis(ms),
            "the wait call returned early"
        );
    });
}

#[test]
fn serve_autocommit_commits_into_the_named_changeset() {
    let fx = Fixture::new();
    let served = Served::start(&fx, &["--autocommit", "--changeset", "cs-x"]);

    let resp = served.post(
        "/ops/task.create",
        &json!({ "project": "p", "slug": "auto", "title": "Auto" }),
    );
    assert_eq!(resp.status, 200, "{}", resp.body);
    assert_eq!(resp.header("x-rdm-changeset"), Some("cs-x"));
    assert_eq!(resp.header("x-rdm-staged"), None);
    drop(served);

    let status = fx.run_json(&["status", "--format", "json"]);
    assert!(
        !status.to_string().contains("tasks/auto.md"),
        "nothing is pending for the task: {status}"
    );
    let log = git(fx.root.path(), &["log", "--name-only", "--format=%H"]);
    let paths: BTreeSet<String> = String::from_utf8(log.stdout)
        .unwrap()
        .lines()
        .map(str::to_string)
        .collect();
    assert!(
        paths.contains("projects/p/tasks/auto.md"),
        "a commit holds the task: {paths:?}"
    );
}

/// The project pages show the quick filters `rdm serve` was given, by flag
/// or by variable, in place of the plan repo's.
#[test]
fn a_quick_filter_given_to_serve_replaces_the_plan_repo_s() {
    let fx = Fixture::new();
    let config = fx.root.path().join("rdm.toml");
    let mut toml = std::fs::read_to_string(&config).unwrap();
    toml.push_str("\n[server]\nquick_filters = [{ label = \"Interface\", tag = \"ui\" }]\n");
    std::fs::write(&config, toml).unwrap();

    let flag = ["--quick-filter", "Bugs:bug"];
    let variable = [("RDM_SERVER_QUICK_FILTERS", "Bugs:bug")];
    for (args, env, shown, hidden) in [
        (&[][..], &[][..], "?tag=ui", "?tag=bug"),
        (&flag[..], &[][..], "?tag=bug", "?tag=ui"),
        (&[][..], &variable[..], "?tag=bug", "?tag=ui"),
    ] {
        let served = Served::start_with_env(&fx, args, env);
        let page = served.get("/projects/p/tasks", "text/html");
        assert_eq!(page.status, 200, "{}", page.body);
        assert!(page.body.contains(shown), "{args:?} {env:?}: {}", page.body);
        assert!(
            !page.body.contains(hidden),
            "{args:?} {env:?}: {}",
            page.body
        );
    }
}

/// Where a repository is, or that there is none, is found anew for each
/// request, never remembered from an earlier one.
#[test]
fn a_repository_created_after_the_server_started_is_found() {
    let fx = Fixture::new();
    let source = fx.dir("source");
    fx.run_ok(&["project", "update", "p", "--source-repo", path_str(&source)]);
    let served = Served::start(&fx, &[]);
    let list = || served.post("/ops/guidance.list", &json!({ "project": "p" }));

    let before = list();
    assert_eq!(before.status, 409, "{}", before.body);

    create_source(&source);

    let after = list();
    assert_eq!(after.status, 200, "{}", after.body);
    let documents = after.json()["output"]["documents"].clone();
    assert_eq!(documents.as_array().unwrap().len(), 1, "{documents}");
}

/// Text that only commits no branch or tag leads to hold.
const SECRET: &str = "// docs/guidance/rules.md#r-1--one-rule\nfn a() { one() } // secret\n\
                      fn b() { one() } // secret\n";

/// `notes.md` as a branch holds it.
const NOTES: &str = "# Public\n\nfiller\n";

/// `notes.md` as only commits no branch or tag leads to hold it: a section in
/// lines 3 to 5 that nobody else can know of.
const SECRET_NOTES: &str = "# Public\n\n## Merger with Acme\n\ntext\n";

/// The source repository of project `p`, with commits that no branch or tag
/// leads to: a stash of an edited and of an untracked file, and one a deleted
/// branch left behind.
struct Hidden {
    source: PathBuf,
    /// The stash.
    stash: String,
    /// The commit of its untracked file, `b.rs`, which is all it holds.
    untracked: String,
    /// What the deleted branch left.
    dangling: String,
}

impl Hidden {
    /// `main` is the guidance document, then `a.rs` and `notes.md`, tagged
    /// `v1`, then `c.rs`, with the message `more`. The stash, whose message is
    /// `merger with Acme`, and the commit of the deleted branch, whose message
    /// is `hidden`, edit the document, `a.rs` and `notes.md`.
    fn new(fx: &Fixture) -> Hidden {
        attach_source(fx);
        let source = fx.dir("source");
        let commit = |message: &str| {
            git(&source, &["add", "--all"]);
            git(&source, &["commit", "-m", message]);
        };
        let hide = || {
            let rules = source.join("docs/guidance/rules.md");
            let mut text = std::fs::read_to_string(&rules).unwrap();
            text.push_str("\nA secret rule.\n");
            std::fs::write(rules, text).unwrap();
            std::fs::write(source.join("a.rs"), SECRET).unwrap();
            std::fs::write(source.join("notes.md"), SECRET_NOTES).unwrap();
        };
        let shown = "fn a() { one() } // here\nfn b() { one() } // there\nfn only() {}\n";
        std::fs::write(source.join("a.rs"), shown).unwrap();
        std::fs::write(source.join("notes.md"), NOTES).unwrap();
        commit("code");
        git(&source, &["tag", "v1"]);
        std::fs::write(source.join("c.rs"), "fn c() {}\n").unwrap();
        commit("more");
        git(&source, &["checkout", "-b", "gone"]);
        hide();
        commit("hidden");
        let dangling = sha_in(&source, "gone");
        git(&source, &["checkout", "main"]);
        git(&source, &["branch", "--delete", "--force", "gone"]);
        hide();
        std::fs::write(source.join("b.rs"), SECRET).unwrap();
        // Later than the rest, so that a search of every ref finds it first.
        let stashed = git_command()
            .current_dir(&source)
            .args(["stash", "push", "--include-untracked"])
            .args(["-m", "merger with Acme"])
            .env("GIT_COMMITTER_DATE", "2099-01-01T00:00:00Z")
            .output()
            .unwrap();
        assert!(stashed.status.success(), "{stashed:?}");
        Hidden {
            stash: sha_in(&source, "stash"),
            untracked: sha_in(&source, "stash^3"),
            dangling,
            source,
        }
    }

    fn sha(&self, rev: &str) -> String {
        sha_in(&self.source, rev)
    }

    /// Every way a client may name one of the commits.
    fn revisions(&self) -> [&str; 6] {
        [
            "stash",
            "stash^3",
            &self.stash,
            &self.untracked,
            &self.dangling,
            &self.dangling[..12],
        ]
    }

    /// The commits, each with a file it holds the hidden text in.
    fn commits(&self) -> [(&str, &'static str); 3] {
        [
            (&self.stash, "a.rs"),
            (&self.untracked, "b.rs"),
            (&self.dangling, "a.rs"),
        ]
    }

    /// What git makes of `rev`: the commit it names, or `None`. git takes a
    /// full ID for a name whether or not there is such an object, so all but a
    /// range and a path is asked for as a commit.
    fn resolved(&self, rev: &str) -> Option<String> {
        let mut args = vec!["rev-parse"];
        let peeled = format!("{rev}^{{object}}");
        if rev.contains("..") {
            args.push(rev);
        } else if rev.contains(':') {
            args.extend(["--verify", "--quiet", rev]);
        } else {
            args.extend(["--verify", "--quiet", &peeled]);
        }
        let mut cmd = git_command();
        let out = cmd.current_dir(&self.source).args(args).output().unwrap();
        let named = String::from_utf8(out.stdout).unwrap().trim().to_string();
        out.status.success().then_some(named)
    }

    /// Pairs of a right and a wrong guess at what the repository hides, which
    /// git tells apart: each right one resolves, and each wrong one to nothing,
    /// or, where the pattern names one too, to a commit of `main`. With each, the
    /// status the policy has for both: `404` where they start from a name or an
    /// ID, and `400` for the expressions a client may not use.
    fn guesses(&self) -> Vec<(String, String, u16)> {
        let gone = self.dangling.as_str();
        let short = &gone[..7];
        let other = (0..16)
            .map(|digit| format!("{}{digit:x}", &gone[..6]))
            .find(|id| self.resolved(id).is_none())
            .unwrap();
        let unused = "f".repeat(40);
        let named = [
            ("stash", "nope"),
            ("stash^3", "stash^4"),
            ("stash~1", "nope~1"),
            ("refs/stash", "refs/nope"),
            (gone, &unused),
            (short, &other),
        ];
        let gone_by = |pattern: &str| format!("{gone}^{{/{pattern}}}");
        let [hidden, not_hidden] = ["hidd", "hidx"].map(gone_by);
        let [hidden_or, not_hidden_or] = ["hidd|^more", "hidx|^more"].map(gone_by);
        let refused = [
            ("stash^{/merger.with.A}", "stash^{/merger.with.B}"),
            (RIGHT_OR_PUBLIC, WRONG_OR_PUBLIC),
            // `:/` takes all that follows it for the pattern, what rdm adds to
            // a revision too, so the last alternative is one nothing matches.
            (":/merger.with.A|zz", ":/merger.with.B|zz"),
            (":/merger.with.A|code|zz", ":/merger.with.B|code|zz"),
            ("stash@{0}", "stash@{9}"),
            ("main..stash", "main..nope"),
            ("stash:a.rs", "nope:a.rs"),
            ("stash^{tree}", "nope^{tree}"),
            (&hidden, &not_hidden),
            (&hidden_or, &not_hidden_or),
        ];
        let pairs: Vec<_> = (named.iter().map(|pair| (pair, 404)))
            .chain(refused.iter().map(|pair| (pair, 400)))
            .map(|(&(right, wrong), status)| (right.to_string(), wrong.to_string(), status))
            .collect();
        for (right, wrong, _) in &pairs {
            let hidden = self.resolved(right);
            assert!(hidden.is_some(), "{right} names nothing");
            let public = [("|^more", "main"), ("|code", "v1")]
                .into_iter()
                .find(|(pattern, _)| wrong.contains(pattern))
                .map(|(_, rev)| self.sha(rev));
            assert_eq!(self.resolved(wrong), public, "{wrong}");
            assert_ne!(hidden, public, "{right}");
        }
        pairs
    }

    /// Requires that `resp`, answering a request that named `rev`, refuses it
    /// with `status` and gives away neither what it holds nor its ID.
    fn assert_refused(&self, resp: &serve::Response, status: u16, rev: &str, asked: &str) {
        assert_eq!(resp.status, status, "{asked}: {}", resp.body);
        assert!(!resp.body.contains("secret"), "{asked}: {}", resp.body);
        for id in [&self.stash, &self.untracked, &self.dangling] {
            let told = id != rev && resp.body.contains(id.as_str());
            assert!(!told, "{asked}: {}", resp.body);
        }
    }
}

/// A right guess at the stash's message, and a wrong one that goes on to a
/// commit of `main`. The stash's other commits hold `more` too, but no line of
/// theirs starts with it, so which one git finds does not depend on their dates.
const RIGHT_OR_PUBLIC: &str = "stash^{/merger.with.A|^more}";
const WRONG_OR_PUBLIC: &str = "stash^{/merger.with.B|^more}";

/// The commit `rev` names in the repository `source`.
fn sha_in(source: &Path, rev: &str) -> String {
    let out = git(source, &["rev-parse", rev]);
    String::from_utf8(out.stdout).unwrap().trim().to_string()
}

/// `POST /ops/<op>`, requiring `200`: its output.
fn answer(served: &Served, op: &str, input: &Value) -> Value {
    let resp = served.post(&format!("/ops/{op}"), input);
    assert_eq!(resp.status, 200, "{op} {input}: {}", resp.body);
    resp.json()["output"].clone()
}

/// `POST /ops/<op>`, requiring that it refuses `rev` with `status`, in a
/// message that holds `named`.
fn refused(
    served: &Served,
    hidden: &Hidden,
    (op, input): (&str, &Value),
    status: u16,
    rev: &str,
    named: &str,
) {
    let resp = served.post(&format!("/ops/{op}"), input);
    let asked = format!("{op} {input}");
    hidden.assert_refused(&resp, status, rev, &asked);
    let detail = resp.json()["detail"].as_str().unwrap().to_string();
    assert!(detail.contains(named), "{asked}: {detail}");
}

/// `text` as a value in a query.
fn in_query(text: &str) -> String {
    text.bytes()
        .map(|byte| match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' => char::from(byte).to_string(),
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

/// The status and the body of `resp`, with what it repeats of `rev` left out.
fn without(resp: &serve::Response, rev: &str) -> String {
    let body = resp.body.replace(rev, "REV").replace(&in_query(rev), "REV");
    format!("{} {body}", resp.status)
}

/// Creates the plan `pl` of task `t`, for change reviews to implement.
fn create_plan(fx: &Fixture) {
    let mut args = vec!["plan", "create", "pl", "--implements", "task/t"];
    args.extend(["--title", "Plan", "--body", "Do it.", "--no-edit"]);
    args.extend(["--project", "p"]);
    fx.run_ok(&args);
}

/// `rdm review start` of the change `base..head` at the command line: its id.
fn start_review(fx: &Fixture, base: &str, head: &str, extra: &[&str]) -> String {
    let on = format!("change/{head}");
    let mut args = vec!["review", "start", "--on", &on, "--base", base];
    args.extend(["--implements", "plan/pl", "--author", "me", "--no-edit"]);
    args.extend(extra);
    args.extend(["--project", "p", "--format", "json"]);
    fx.run_json(&args)["id"].as_str().unwrap().to_string()
}

/// An anchor of `quote`, on line `line` of `path`.
fn file_quote(path: &str, quote: &str, line: u32) -> Value {
    json!({
        "anchor_type": "file-quote", "path": path, "quote": quote, "occurrence": 1,
        "start_line": line, "end_line": line,
    })
}

/// `PATCH` comment 1 of `review` with `fields`.
fn patch_comment(served: &Served, review: &str, fields: &Value) -> serve::Response {
    let path = format!("/projects/p/reviews/{review}/comments/1");
    let json = [("Content-Type", "application/json")];
    served.request("PATCH", &path, &json, &fields.to_string())
}

/// The formats the annotations page answers in.
const FORMATS: [&str; 3] = ["text/html", "application/hal+json", "application/json"];

/// `GET` the annotations page of `target`.
fn annotations(served: &Served, target: &str, media: &str) -> serve::Response {
    let path = format!("/projects/p/annotations?target={}", in_query(target));
    served.get(&path, media)
}

/// `GET` the tour page of the range `base..head`.
fn tour_page(served: &Served, base: &str, head: &str, media: &str) -> serve::Response {
    let (base, head) = (in_query(base), in_query(head));
    let path = "/x/citations/projects/p/tour";
    served.get(&format!("{path}?base={base}&head={head}"), media)
}

/// Whoever may read from the server reads what the repository's branches and tags
/// hold: not a stash, which holds uncommitted work, nor what a deleted branch
/// left behind.
#[test]
fn a_commit_on_no_branch_or_tag_is_not_served() {
    let fx = Fixture::new();
    let hidden = Hidden::new(&fx);
    let served = Served::start(&fx, &[]);
    let page = |base: &str, head: &str, media: &str| tour_page(&served, base, head, media);
    // One operation reading `rev` by each input that names a revision.
    let calls = |rev: &str| {
        [
            ("tour.show", json!({ "project": "p", "head": rev })),
            (
                "tour.show",
                json!({ "project": "p", "base": rev, "head": "main" }),
            ),
            ("citation.list", json!({ "project": "p", "at": rev })),
            (
                "citation.from",
                json!({ "project": "p", "at": rev, "path": "a.rs" }),
            ),
            (
                "citation.to",
                json!({ "project": "p", "at": rev, "target": "docs/guidance/rules.md" }),
            ),
            (
                "guidance.units",
                json!({ "project": "p", "at": rev, "rules": ["R-1"] }),
            ),
        ]
    };
    for rev in hidden.revisions() {
        for media in ["text/html", "application/json"] {
            for (base, head) in [("main", rev), (rev, "main")] {
                let resp = page(base, head, media);
                hidden.assert_refused(&resp, 404, rev, &format!("{base} {head} as {media}"));
            }
        }
        let inputs = ["head", "base", "at", "at", "at", "at"];
        for ((op, input), named) in calls(rev).iter().zip(inputs) {
            let named = format!("`{named}`");
            refused(&served, &hidden, (op, input), 404, rev, &named);
        }
    }
    let form = page("main", "main^{commit}", "text/html");
    assert_eq!(form.status, 400, "{}", form.body);
    for part in ["<form", "a commit ID, with ~"] {
        assert!(form.body.contains(part), "{part}: {}", form.body);
    }
    let first = hidden.sha("main~2");
    for rev in ["main", "HEAD", "v1", "v1^0", &first] {
        for media in ["text/html", "application/json"] {
            let resp = page("main~1", rev, media);
            assert_eq!(resp.status, 200, "{rev}: {}", resp.body);
        }
        // The first commit has no `a.rs`.
        for (op, input) in calls(rev) {
            let resp = served.post(&format!("/ops/{op}"), &input);
            let status = if rev == first && op == "citation.from" {
                404
            } else {
                200
            };
            assert_eq!(resp.status, status, "{op} {input}: {}", resp.body);
        }
    }
}

#[test]
fn older_operations_refuse_a_commit_on_no_branch_or_tag() {
    let fx = Fixture::new();
    let hidden = Hidden::new(&fx);
    create_plan(&fx);
    let served = Served::start(&fx, &[]);
    let refused = |op: &str, input: Value, rev: &str, named: &str| {
        refused(&served, &hidden, (op, &input), 404, rev, named);
    };
    for rev in hidden.revisions() {
        for op in ["guidance.list", "guidance.show"] {
            refused(op, json!({ "project": "p", "at": rev }), rev, "`at`");
            let range =
                |base: &str, head: &str| json!({ "project": "p", "base": base, "head": head });
            refused(op, range(rev, "main"), rev, "`base`");
            refused(op, range("main", rev), rev, "`head`");
        }
        let start = |head: &str, base: &str| {
            json!({
                "project": "p", "on": format!("change/{head}"), "base": base,
                "implements": "plan/pl", "author": "me",
            })
        };
        refused("review.start", start(rev, "main~1"), rev, "`on`");
        refused("review.start", start("main", rev), rev, "`base`");

        let mut targets = vec![format!("rdm:src/a.rs@{rev}")];
        // Only an ID names a commit there.
        if !rev.starts_with("stash") {
            targets.push(format!("rdm:src@{rev}"));
        }
        for target in targets {
            for op in ["link.annotations", "link.backlinks"] {
                let input = json!({ "project": "p", "reference": target });
                refused(op, input, rev, rev);
            }
            for media in FORMATS {
                let resp = annotations(&served, &target, media);
                hidden.assert_refused(&resp, 404, rev, &format!("{target} as {media}"));
            }
        }
    }
    let started = answer(&served, "review.list", &json!({ "project": "p" }));
    assert_eq!(started, json!([]));
}

/// A review started at the command line may be of any commit in the
/// repository, so what a comment is told of the commit is held to the rule too.
#[test]
fn a_review_of_an_unreachable_commit_is_not_read_from_its_repository() {
    let fx = Fixture::new();
    let hidden = Hidden::new(&fx);
    create_plan(&fx);
    // Each review with the commit to refuse, and a file of the change with a
    // quote that is in it twice.
    let mut reviews = Vec::new();
    for (commit, path) in hidden.commits() {
        reviews.push((start_review(&fx, "main~1", commit, &[]), commit, path));
        reviews.push((start_review(&fx, commit, "main", &[]), commit, "a.rs"));
    }
    let served = Served::start(&fx, &[]);
    for (id, commit, path) in &reviews {
        let on_review = |fields: Value| {
            let mut input = json!({ "project": "p", "review_id": id });
            let fields = fields.as_object().unwrap().clone();
            input.as_object_mut().unwrap().extend(fields);
            input
        };
        // The review names the commit, so the refusal may too.
        let refused = |op: &str, fields: Value| {
            let input = on_review(fields);
            let named = "`review_id`";
            refused(&served, &hidden, (op, &input), 404, commit, named);
        };
        let comments = || {
            let shown = answer(&served, "review.show", &on_review(json!({})));
            shown["comments"].clone()
        };

        let quote = json!({ "body": "x", "quote": "one()", "path": path });
        refused("review.comment", quote.clone());
        let mut whole = quote;
        whole["on_anchor_failure"] = json!("whole-document");
        refused("review.comment", whole);
        let intended = json!({ "body": "x", "intended_path": path });
        refused("review.comment", intended.clone());
        refused("review.add-comment", intended);
        let anchor = file_quote(path, "one()", 2);
        refused(
            "review.add-comment",
            json!({ "body": "x", "anchor": anchor }),
        );
        assert_eq!(comments(), json!([]));

        let whole = on_review(json!({ "body": "On all of it." }));
        answer(&served, "review.comment", &whole);
        let before = comments();
        assert_eq!(before.as_array().unwrap().len(), 1, "{before}");
        refused(
            "review.edit-comment",
            json!({ "comment": 1, "anchor": anchor }),
        );
        assert_eq!(comments(), before);
        let reworded = json!({ "comment": 1, "anchor": null, "body": "Reworded." });
        answer(&served, "review.edit-comment", &on_review(reworded));
        assert_eq!(comments()[0]["body"], "Reworded.");
    }
}

#[test]
fn a_recorded_guidance_revision_is_held_to_the_same_rule() {
    let fx = Fixture::new();
    let hidden = Hidden::new(&fx);
    create_plan(&fx);
    let gone = hidden.dangling.as_str();
    let mut list = vec!["guidance", "list", "--at", gone, "--project", "p"];
    list.extend(["--format", "json"]);
    let recorded = fx.run_ok(&list);
    let review = start_review(&fx, "main~1", "main", &["--guidance", &recorded]);
    let mut show = vec!["guidance", "show", "--at-review", &review];
    show.extend(["--project", "p"]);
    let shown = fx.run_ok(&show);
    assert!(shown.contains("A secret rule."), "{shown}");

    let served = Served::start(&fx, &[]);
    for op in ["guidance.list", "guidance.show"] {
        let input = json!({ "project": "p", "at_review": review });
        refused(&served, &hidden, (op, &input), 404, gone, "`at_review`");
    }
}

/// A submitted review of `main` with one comment that asks for a change: its
/// id.
fn review_to_apply(fx: &Fixture) -> String {
    let review = start_review(fx, "main~1", "main", &[]);
    let mut comment = vec!["review", "comment", &review, "--body", "Fix it."];
    comment.extend(["--no-edit", "--project", "p"]);
    fx.run_ok(&comment);
    let mut submit = vec!["review", "submit", &review, "--verdict", "request-changes"];
    submit.extend(["--body", "No.", "--no-edit", "--project", "p"]);
    fx.run_ok(&submit);
    review
}

#[test]
fn an_applied_commit_has_to_be_reachable() {
    let fx = Fixture::new();
    let hidden = Hidden::new(&fx);
    create_plan(&fx);
    let review = review_to_apply(&fx);
    let review = review.as_str();

    let served = Served::start(&fx, &[]);
    let input = |rev: &str| json!({ "project": "p", "review_id": review, "comment": 1, "applied_commit": rev });
    let patch = |rev: &str| patch_comment(&served, review, &json!({ "applied_commit": rev }));
    let applied = || {
        let shown = json!({ "project": "p", "review_id": review });
        answer(&served, "review.show", &shown)["comments"][0]["applied_commit"].clone()
    };
    for rev in hidden.revisions() {
        for op in ["review.update", "review.edit-comment"] {
            let input = input(rev);
            refused(&served, &hidden, (op, &input), 400, rev, "`applied_commit`");
            refused(&served, &hidden, (op, &input), 400, rev, "over a server");
        }
        let resp = patch(rev);
        hidden.assert_refused(&resp, 400, rev, &format!("PATCH {rev}"));
        assert!(resp.body.contains("`applied_commit`"), "{}", resp.body);
    }
    assert_eq!(applied(), Value::Null);

    for (op, rev) in [("review.update", "main"), ("review.edit-comment", "main~1")] {
        answer(&served, op, &input(rev));
        assert_eq!(applied(), hidden.sha(rev), "{op}");
    }
    let resp = patch("v1");
    assert_eq!(resp.status, 200, "{}", resp.body);
    assert_eq!(applied(), hidden.sha("v1"));
}

/// Whether an answer is `404`, `409` or `200` tells as much as a text does: a
/// client that can tell a right guess from a wrong one reads a hidden commit's
/// message, or its ID, one letter at a time. Which of them both guesses get is
/// what the policy says for the way they are written.
#[test]
fn an_answer_does_not_tell_a_hidden_commit_from_none() {
    let fx = Fixture::new();
    let hidden = Hidden::new(&fx);
    create_plan(&fx);
    let review = review_to_apply(&fx);
    let served = Served::start(&fx, &[]);
    // Every request that names `rev`: what it is, and its status and text.
    let ask = |rev: &str| {
        let mut calls = Vec::new();
        for op in ["guidance.list", "guidance.show"] {
            calls.push((op, "at", json!({ "at": rev })));
            calls.push((op, "base", json!({ "base": rev, "head": "main" })));
            calls.push((op, "head", json!({ "base": "main", "head": rev })));
        }
        let units = json!({ "at": rev, "rules": ["R-1"] });
        calls.push(("guidance.units", "at", units));
        calls.push(("tour.show", "base", json!({ "base": rev, "head": "main" })));
        calls.push(("tour.show", "head", json!({ "head": rev })));
        calls.push(("citation.list", "at", json!({ "at": rev })));
        let from = json!({ "at": rev, "path": "a.rs" });
        calls.push(("citation.from", "at", from));
        let to = json!({ "at": rev, "target": "docs/guidance/rules.md" });
        calls.push(("citation.to", "at", to));
        let [path, commit] = [format!("rdm:src/a.rs@{rev}"), format!("rdm:src@{rev}")];
        for op in ["link.annotations", "link.backlinks"] {
            calls.push((op, "path", json!({ "reference": path })));
            calls.push((op, "commit", json!({ "reference": commit })));
        }
        let start = |head: &str, base: &str| {
            json!({
                "on": format!("change/{head}"), "base": base, "implements": "plan/pl",
                "author": "me",
            })
        };
        calls.push(("review.start", "on", start(rev, "main~1")));
        calls.push(("review.start", "base", start("main", rev)));
        let applied = json!({ "review_id": review, "comment": 1, "applied_commit": rev });
        calls.push(("review.edit-comment", "applied_commit", applied.clone()));
        calls.push(("review.update", "applied_commit", applied));
        let mut told: Vec<(String, u16, String)> = calls
            .into_iter()
            .map(|(op, what, mut input)| {
                input["project"] = json!("p");
                let resp = served.post(&format!("/ops/{op}"), &input);
                (format!("{op} {what}"), resp.status, without(&resp, rev))
            })
            .collect();
        let applied = json!({ "applied_commit": rev });
        for (what, resp) in [
            (
                "comment route applied_commit",
                patch_comment(&served, &review, &applied),
            ),
            (
                "tour page base",
                tour_page(&served, rev, "main", "application/json"),
            ),
            (
                "tour page head",
                tour_page(&served, "main", rev, "application/json"),
            ),
            (
                "annotations page",
                annotations(&served, &path, "application/json"),
            ),
        ] {
            told.push((what.to_string(), resp.status, without(&resp, rev)));
        }
        told
    };
    // The status `what` gives `rev`, which the policy has `status` for.
    let expected = |what: &str, rev: &str, status: u16| match what {
        // What is not found is bad input there.
        _ if what.ends_with("applied_commit") => 400,
        // `rdm:src@<sha>` takes no name.
        "link.annotations commit" | "link.backlinks commit"
            if !rev.chars().all(|c| c.is_ascii_hexdigit()) =>
        {
            400
        }
        // `change/<rev>` takes no further `/`.
        "review.start on" if rev.contains('/') => 400,
        _ => status,
    };
    let mut wrongly = Vec::new();
    for (right, wrong, status) in hidden.guesses() {
        for ((what, got, of_right), (_, _, of_wrong)) in ask(&right).into_iter().zip(ask(&wrong)) {
            let status = expected(&what, &right, status);
            if got != status || of_right != of_wrong {
                wrongly.push(format!(
                    "{what}, not {status}: {right}: {of_right}\n  {wrong}: {of_wrong}"
                ));
            }
        }
    }
    assert!(
        wrongly.is_empty(),
        "{}\n{}",
        wrongly.len(),
        wrongly.join("\n")
    );
}

/// A review and the guidance it records name a commit without the client's
/// writing it, so for a hidden one and for one the repository lost since, the
/// client is told the same too.
#[test]
fn a_recorded_commit_that_is_hidden_is_answered_as_a_lost_one() {
    let fx = Fixture::new();
    let hidden = Hidden::new(&fx);
    create_plan(&fx);
    let source = &hidden.source;
    git(source, &["checkout", "-b", "lost"]);
    std::fs::write(source.join("a.rs"), SECRET).unwrap();
    git(source, &["commit", "--all", "-m", "lost"]);
    let lost = sha_in(source, "lost");
    git(source, &["checkout", "main"]);
    git(source, &["branch", "--delete", "--force", "lost"]);
    let gone = hidden.dangling.as_str();
    let mut list = vec!["guidance", "list", "--at", gone, "--project", "p"];
    list.extend(["--format", "json"]);
    let guidance = fx.run_ok(&list);
    // For each commit, a review it is the head of, one it is the base of, and
    // one that records guidance read at it.
    let reviews = [gone, &lost].map(|commit| {
        let read = guidance.replace(gone, commit);
        [
            start_review(&fx, "main~1", commit, &[]),
            start_review(&fx, commit, "main", &[]),
            start_review(&fx, "main~1", "main", &["--guidance", &read]),
        ]
    });
    let object = format!(".git/objects/{}/{}", &lost[..2], &lost[2..]);
    std::fs::remove_file(source.join(object)).unwrap();
    assert_eq!(hidden.resolved(&lost), None);

    let served = Served::start(&fx, &[]);
    // Every request that is given a place in the reviewed commits, or asks for
    // the recorded guidance: what it is, and its status and text.
    let ask = |[head, base, guided]: &[String; 3], commit: &str| {
        let mut told = Vec::new();
        for (side, id) in [("head", head), ("base", base)] {
            let whole = json!({ "project": "p", "review_id": id, "body": "On all of it." });
            answer(&served, "review.comment", &whole);
            let quote = json!({ "body": "x", "path": "a.rs", "quote": "one()" });
            let intended = json!({ "body": "x", "intended_path": "a.rs" });
            let anchor = file_quote("a.rs", "one()", 2);
            let anchored = json!({ "body": "x", "anchor": anchor });
            let moved = json!({ "comment": 1, "anchor": anchor });
            for (op, what, fields) in [
                ("review.comment", "quote", &quote),
                ("review.comment", "intended_path", &intended),
                ("review.add-comment", "anchor", &anchored),
                ("review.add-comment", "intended_path", &intended),
                ("review.edit-comment", "anchor", &moved),
            ] {
                let mut input = fields.clone();
                input["project"] = json!("p");
                input["review_id"] = json!(id);
                let resp = served.post(&format!("/ops/{op}"), &input);
                told.push((format!("{op} {what} {side}"), id, resp));
            }
            let route = format!("/projects/p/reviews/{id}/comments");
            for (what, fields) in [("anchor", &anchored), ("intended_path", &intended)] {
                let resp = served.post(&route, fields);
                told.push((format!("comments route {what} {side}"), id, resp));
            }
            let resp = patch_comment(&served, id, &json!({ "anchor": anchor }));
            told.push((format!("comment route anchor {side}"), id, resp));
        }
        for op in ["guidance.list", "guidance.show"] {
            let input = json!({ "project": "p", "at_review": guided });
            let resp = served.post(&format!("/ops/{op}"), &input);
            told.push((format!("{op} at_review"), guided, resp));
        }
        told.into_iter()
            .map(|(what, id, resp)| {
                let text = without(&resp, commit).replace(id.as_str(), "REVIEW");
                (what, resp.status, text)
            })
            .collect::<Vec<_>>()
    };
    let [of_hidden, of_lost] = &reviews;
    for ((what, status, of_hidden), (_, _, of_lost)) in
        ask(of_hidden, gone).into_iter().zip(ask(of_lost, &lost))
    {
        assert_eq!(status, 404, "{what}: {of_hidden}");
        assert_eq!(of_hidden, of_lost, "{what}");
    }
}

/// Creates task `slug`, whose body links `target`, as a client.
fn create_linking_task(served: &Served, slug: &str, target: &str) {
    let body = format!("See [x]({target}).");
    let input = json!({ "project": "p", "slug": slug, "title": slug, "body": body });
    answer(served, "task.create", &input);
}

/// The names of `listed` that `op` lists for the location `reference`.
fn listed_at(served: &Served, op: &str, reference: &str, listed: &[&str]) -> Vec<String> {
    let input = json!({ "project": "p", "reference": reference });
    let found = answer(served, op, &input).to_string();
    let listed = listed.iter().map(ToString::to_string);
    listed
        .filter(|name| found.contains(&format!("{name}\"")))
        .collect()
}

/// A client writes the revision into a document, and asks what the document
/// refers to.
#[test]
fn a_written_link_does_not_probe_a_hidden_commit() {
    let fx = Fixture::new();
    let hidden = Hidden::new(&fx);
    hidden.guesses();
    let served = Served::start(&fx, &[]);
    for (slug, rest) in [
        ("right-heading", "@stash#merger-with-acme".to_string()),
        ("wrong-heading", "@stash#merger-with-other".to_string()),
        ("right-message", format!("@{RIGHT_OR_PUBLIC}")),
        ("wrong-message", format!("@{WRONG_OR_PUBLIC}")),
        ("before-stash", "@stash~1".to_string()),
        ("on-main", "@main".to_string()),
        ("right-public", "@v1#public".to_string()),
        ("wrong-public", "@v1#private".to_string()),
    ] {
        create_linking_task(&served, slug, &format!("rdm:src/notes.md{rest}"));
    }
    let headings = ["task/right-heading", "task/wrong-heading"];
    let commits = [
        "task/right-message",
        "task/wrong-message",
        "task/before-stash",
        "task/on-main",
    ];
    let public = ["task/right-public", "task/wrong-public"];
    let mut wrong = Vec::new();
    for op in ["link.annotations", "link.backlinks"] {
        let mut check = |query: &str, asked: &[&str], expected: &[&str]| {
            let query = format!("rdm:src/notes.md{query}");
            let listed = listed_at(&served, op, &query, asked);
            if listed != expected {
                wrong.push(format!("{op} {query}: {listed:?}, not {expected:?}"));
            }
        };
        // A line in the hidden section, and one outside.
        check("#L3", &headings, &headings);
        check("#L1", &headings, &headings);
        check("@main", &commits, &["task/on-main"]);
        check("#L1", &public, &["task/right-public"]);
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// At the command line the stash is the user's own, and rdm says what is in it.
#[test]
fn the_command_line_tells_what_a_hidden_commit_holds() {
    let fx = Fixture::new();
    Hidden::new(&fx);
    let served = Served::start(&fx, &[]);
    for (slug, heading) in [
        ("right", "merger-with-acme"),
        ("wrong", "merger-with-other"),
    ] {
        let target = format!("rdm:src/notes.md@stash#{heading}");
        create_linking_task(&served, slug, &target);
    }
    drop(served);
    let mut args = vec!["backlinks", "rdm:src/notes.md#L3", "--project", "p"];
    args.extend(["--format", "json"]);
    let found = fx.run_json(&args).to_string();
    assert!(found.contains("task/right"), "{found}");
    assert!(!found.contains("task/wrong"), "{found}");

    for (rev, way_out) in [("stash", "create a branch"), ("nope", "fetch it")] {
        let mut cmd = fx.rdm();
        cmd.args(["tour", "--head", rev, "--project", "p"]);
        let out = cmd.output().unwrap();
        assert!(!out.status.success(), "{rev}");
        let said = String::from_utf8(out.stderr).unwrap();
        assert!(said.contains(way_out), "{rev}: {said}");
    }
}

/// A review of the commit the deleted branch left, started at the command line
/// with a comment on the heading that only hidden commits have: its id.
fn review_of_hidden_notes(fx: &Fixture, hidden: &Hidden) -> String {
    create_plan(fx);
    let review = start_review(fx, "main~1", &hidden.dangling, &[]);
    let mut comment = vec!["review", "comment", &review, "--body", "Not yet."];
    comment.extend(["--path", "notes.md", "--quote", "## Merger with Acme"]);
    comment.extend(["--no-edit", "--project", "p"]);
    fx.run_ok(&comment);
    review
}

/// The review is of a commit that was rebased away, and what it says is on
/// record. The client chooses the heading it asks for.
#[test]
fn a_queried_heading_does_not_probe_a_reviewed_hidden_commit() {
    let fx = Fixture::new();
    let hidden = Hidden::new(&fx);
    let review = review_of_hidden_notes(&fx, &hidden);
    let served = Served::start(&fx, &[]);
    let mut wrong = Vec::new();
    for op in ["link.annotations", "link.backlinks"] {
        for heading in ["merger-with-acme", "merger-with-other"] {
            let reference = format!("rdm:src/notes.md#{heading}");
            let input = json!({ "project": "p", "reference": reference });
            let resp = served.post(&format!("/ops/{op}"), &input);
            if resp.status != 200 || !resp.body.contains(&review) {
                wrong.push(format!("{op} {heading}: {} {}", resp.status, resp.body));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// What a review of a change that was rebased away says is on record, its quotes
/// too. A client can add none to it, so it is still told where they stand.
#[test]
fn a_review_of_a_hidden_commit_tells_a_client_where_its_comments_stand() {
    let fx = Fixture::new();
    let hidden = Hidden::new(&fx);
    let review = review_of_hidden_notes(&fx, &hidden);
    let served = Served::start(&fx, &[]);
    let located = |what: &str, shown: &Value| {
        let shown = shown.as_array().map_or(shown, |list| &list[0]);
        assert_eq!(shown["id"], review.as_str(), "{what}: {shown}");
        let comment = &shown["comments"][0];
        let resolution = &comment["resolution"];
        // Drifted, as the source's `HEAD` has no such line.
        assert_eq!(resolution["state"], "drifted", "{what}: {shown}");
        assert_eq!(resolution["quote"], "## Merger with Acme", "{what}");
        let start = SECRET_NOTES.find("## Merger").unwrap();
        assert_eq!(resolution["range_start"], start, "{what}: {shown}");
        assert_eq!(comment["target"]["unverified"], false, "{what}: {shown}");
    };
    let project = json!({ "project": "p" });
    let one = json!({ "project": "p", "review_id": review });
    located("show", &answer(&served, "review.show", &one));
    located("list", &answer(&served, "review.list", &project));
    let mut submit = one;
    submit["verdict"] = json!("request-changes");
    submit["body"] = json!("No.");
    located("submit", &answer(&served, "review.submit", &submit));
    located("requests", &answer(&served, "review.requests", &project));
    let on_task = json!({ "project": "p", "on": "task/t" });
    let on_task = answer(&served, "review.on-document", &on_task);
    located("on-document", &on_task);

    let query = json!({ "path": "notes.md" });
    let asked = json!({ "project": "p", "query": query });
    let found = answer(&served, "review.annotations", &asked);
    let target = &found["parts"][0]["target"];
    assert_eq!(target["level"], "range", "{found}");
    assert_eq!(target["unverified"], false, "{found}");
}

/// A client may set the branch that an operation starts from when its call
/// names no revision.
#[test]
fn a_project_s_source_branch_does_not_probe_a_hidden_commit() {
    let fx = Fixture::new();
    let hidden = Hidden::new(&fx);
    hidden.guesses();
    create_plan(&fx);
    let source = &hidden.source;
    git(source, &["checkout", "-b", "ahead"]);
    std::fs::write(source.join("d.rs"), "fn d() {}\n").unwrap();
    git(source, &["add", "--all"]);
    git(source, &["commit", "-m", "ahead"]);
    let served = Served::start(&fx, &[]);
    let ask = |branch: &str| {
        let update = json!({ "name": "p", "source_branch": branch });
        answer(&served, "project.update", &update);
        let page = "/x/citations/projects/p/tour?head=ahead";
        let page = ("tour page", served.get(page, "application/json"));
        let calls = [
            ("tour.show", json!({ "project": "p" })),
            (
                "review.start",
                json!({
                    "project": "p", "on": "change/ahead", "implements": "plan/pl", "author": "me",
                }),
            ),
            ("guidance.list", json!({ "project": "p" })),
            ("guidance.show", json!({ "project": "p" })),
            ("guidance.units", json!({ "project": "p" })),
        ];
        let answers = calls.map(|(op, input)| (op, served.post(&format!("/ops/{op}"), &input)));
        std::iter::once(page).chain(answers)
    };
    let mut wrongly = Vec::new();
    // A branch that is not there has each operation's own status, and an
    // expression, which is no branch, `400`.
    for (right, wrong, statuses) in [
        ("stash", "nope", [409, 409, 400, 404, 404, 404]),
        ("stash^{/merger.with.A}", "stash^{/merger.with.B}", [400; 6]),
        (RIGHT_OR_PUBLIC, WRONG_OR_PUBLIC, [400; 6]),
        ("main@{0}", "nope@{0}", [400; 6]),
    ] {
        let asked = ask(right).zip(ask(wrong)).zip(statuses);
        for (((op, of_right), (_, of_wrong)), status) in asked {
            let got = of_right.status;
            let [of_right, of_wrong] = [without(&of_right, right), without(&of_wrong, wrong)];
            if got != status || of_right != of_wrong {
                wrongly.push(format!(
                    "{op}, not {status}: {right}: {of_right}\n  {wrong}: {of_wrong}"
                ));
            }
        }
    }
    assert!(wrongly.is_empty(), "{}", wrongly.join("\n"));
    for (op, resp) in ask("main") {
        assert_eq!(resp.status, 200, "{op}: {}", resp.body);
    }
}

#[test]
fn older_operations_accept_what_a_branch_or_tag_leads_to() {
    let fx = Fixture::new();
    let hidden = Hidden::new(&fx);
    create_plan(&fx);
    let served = Served::start(&fx, &[]);
    let older = hidden.sha("main~1");
    for rev in ["main", "HEAD", "v1", "main~1", &older] {
        let commit = hidden.sha(rev);
        for op in ["guidance.list", "guidance.show"] {
            let read = answer(&served, op, &json!({ "project": "p", "at": rev }));
            assert_eq!(read["revision"], commit, "{op} {rev}");
        }

        let start = json!({
            "project": "p", "on": format!("change/{rev}"), "base": "main~2",
            "implements": "plan/pl", "author": "me",
        });
        let review = answer(&served, "review.start", &start)["id"].clone();
        let gained = json!({
            "project": "p", "review_id": review, "body": "x", "quote": "fn only() {}",
            "path": "a.rs",
        });
        let added = answer(&served, "review.comment", &gained);
        assert_eq!(added["anchored"], true, "{rev}: {added}");
        let anchor = file_quote("a.rs", "fn only() {}", 3);
        let stored = json!({ "project": "p", "review_id": review, "body": "x", "anchor": anchor });
        let shown = answer(&served, "review.add-comment", &stored);
        for comment in shown["comments"].as_array().unwrap() {
            assert_eq!(
                comment["resolution"]["state"], "resolved",
                "{rev}: {comment}"
            );
        }
        let mut twice = gained;
        twice["quote"] = json!("one()");
        let resp = served.post("/ops/review.comment", &twice);
        assert_eq!(resp.status, 400, "{rev}: {}", resp.body);
        assert!(resp.body.contains("here"), "{rev}: {}", resp.body);

        let mut targets = vec![format!("rdm:src/a.rs@{rev}")];
        if rev == older {
            targets.push(format!("rdm:src@{rev}"));
        }
        for target in targets {
            let input = json!({ "project": "p", "reference": target });
            answer(&served, "link.annotations", &input);
            answer(&served, "link.backlinks", &input);
            for media in FORMATS {
                let resp = annotations(&served, &target, media);
                assert_eq!(resp.status, 200, "{target} as {media}: {}", resp.body);
            }
        }
    }
}

#[test]
fn the_tour_page_shows_the_commands_tour() {
    let fx = Fixture::new();
    attach_source(&fx);
    let source = fx.dir("source");
    std::fs::create_dir(source.join("src")).unwrap();
    let land = "// docs/guidance/rules.md\n\n// docs/guidance/rules.md#r-1--one-rule\n\
                fn refuse() { 1 }\n";
    let other = "fn other() -> Vec<u8> {\n    old()\n}\n";
    std::fs::write(source.join("src/land.rs"), land).unwrap();
    std::fs::write(source.join("src/other.rs"), other).unwrap();
    git(&source, &["add", "--all"]);
    git(&source, &["commit", "-m", "land"]);
    let rules = "---\ntitle: Rules\nkind: practice\nstages: [review]\n---\n\n\
                 ### R-0 — Another\n\n### R-1 — One rule\n";
    std::fs::write(source.join("docs/guidance/rules.md"), rules).unwrap();
    std::fs::write(source.join("src/land.rs"), land.replace("{ 1 }", "{ 2 }")).unwrap();
    std::fs::write(source.join("src/other.rs"), other.replace("old", "new")).unwrap();
    git(&source, &["commit", "--all", "-m", "change"]);

    let served = Served::start(&fx, &[]);
    let page = "/x/citations/projects/p/tour";
    let range = format!("{page}?base=main~1&head=main");
    let command = [
        "tour",
        "--base",
        "main~1",
        "--head",
        "main",
        "--project",
        "p",
        "--format",
        "json",
    ];
    let tour = fx.run_json(&command);
    let answer = served.get(&range, "application/json");
    assert_eq!(answer.status, 200, "{}", answer.body);
    assert_eq!(answer.json(), tour);

    let html = served.get(&range, "text/html");
    assert_eq!(html.status, 200, "{}", html.body);
    let stops = tour["stops"].as_array().unwrap();
    assert_eq!(stops.len(), 2, "{tour:#}");
    let mut rest = html.body.as_str();
    for (n, stop) in (1..).zip(stops) {
        let section = format!("<section id=\"stop-{n}\">");
        rest = rest.split_once(&section).expect("the stops in order").1;
        let title = rest.split("</h2>").next().unwrap();
        let [document, heading] = ["document", "heading"].map(|key| stop[key].as_str().unwrap());
        let name = format!(">{document}#{heading}</a>");
        assert!(title.contains(&name), "{name}: {title}");
    }
    // What no citation covers: its file, its item and its lines.
    for text in [
        ">src/other.rs: function other (1-3)</a>",
        ">-2</a>      old()\n",
        ">+2</a>      new()\n",
    ] {
        assert!(html.body.contains(text), "{text}: {}", html.body);
    }
    // The page is in the navigation of the project's other pages.
    let tasks = served.get("/projects/p/tasks", "text/html");
    assert!(
        tasks.body.contains(&format!("href=\"{page}\"")),
        "{}",
        tasks.body
    );

    let refused = served.get(&format!("{page}?base=nowhere"), "text/html");
    assert_eq!(refused.status, 404, "{}", refused.body);
    assert!(refused.body.contains("`nowhere`"), "{}", refused.body);
}

/// The fixture `fx` that fills `slots` and, with `pages`, has pages of its
/// own; trusted, and served.
#[cfg(unix)]
fn served_with_ui(fx: &Fixture, slots: Vec<SlotScenario>, pages: bool) -> (PathBuf, Served) {
    let exe = fx.install(
        "rdm-ext-fx",
        Scenario {
            slots,
            pages,
            ..Scenario::new("fx")
        },
    );
    fx.write_global(&format!(
        "[extensions.trusted.fx]\npath = {:?}\n",
        path_str(&exe)
    ));
    let served = Served::start(fx, &[]);
    (exe, served)
}

/// What stands in each fragment of extension `fx` on `page`.
#[cfg(unix)]
fn wrapped(page: &str) -> Vec<&str> {
    page.split("<section class=\"ext-fragment\" data-ext=\"fx\"")
        .skip(1)
        .map(|rest| &rest[..rest.find("</section>").unwrap()])
        .collect()
}

#[cfg(unix)]
#[test]
fn a_trusted_executable_s_fragment_is_on_the_task_page() {
    let fx = Fixture::new();
    let slots = vec![SlotScenario::new(
        "task.aside",
        SlotDoes::Html("beside".to_string()),
    )];
    let (_, served) = served_with_ui(&fx, slots, false);
    // What it was sent: the slot, the project, the document, no revision.
    let fragment = "<p>beside [task.aside p task/t -]</p>";
    let page = served.page_with("fx", "/projects/p/tasks/t", fragment);
    let wrapped = wrapped(&page);
    assert_eq!(wrapped.len(), 1, "{page}");
    assert!(wrapped[0].contains(fragment), "{page}");
    assert!(
        wrapped[0].contains("aria-label=\"From extension fx\""),
        "{page}"
    );
    assert!(wrapped[0].contains(">fx</p>"), "its name shows: {page}");
}

#[cfg(unix)]
#[test]
fn a_trusted_executable_s_page_is_in_the_layout_and_the_navigation() {
    let fx = Fixture::new();
    let (_, served) = served_with_ui(&fx, Vec::new(), true);
    let all = "<a href=\"/x/fx/board\" title=\"fx\"";
    let own = "<a href=\"/x/fx/projects/p/board\" title=\"fx\"";
    for (path, title, heading) in [
        ("/x/fx/board", "Board", "Board of every project"),
        ("/x/fx/projects/p/board", "Project board - p", "Board of p"),
    ] {
        let page = served.get(path, "text/html");
        assert_eq!(page.status, 200, "{}", page.body);
        assert_eq!(
            page.header("content-type"),
            Some("text/html; charset=utf-8")
        );
        for part in [
            &format!("<title>{title} - rdm</title>"),
            &format!("<h1>{heading}</h1>"),
            "href=\"/static/styles.css\"",
            "<nav class=\"ext-nav\"",
            all,
        ] {
            assert!(page.body.contains(part), "no {part}: {}", page.body);
        }
    }
    // Listed on the first-party pages: the project's own where there is one.
    for (path, has_project) in [("/", false), ("/projects/p/tasks/t", true)] {
        let page = served.get(path, "text/html").body;
        assert!(page.contains(all), "{path}: {page}");
        assert_eq!(page.contains(own), has_project, "{path}: {page}");
    }
}

#[cfg(unix)]
#[test]
fn a_trusted_executable_s_assets_are_served_under_assets() {
    let fx = Fixture::new();
    let (_, served) = served_with_ui(&fx, Vec::new(), true);
    for (path, media_type, content) in [
        ("/x/fx/assets/board.js", "text/javascript", BOARD_JS),
        ("/x/fx/assets/board.css", "text/css", BOARD_CSS),
    ] {
        let asset = served.get(path, "*/*");
        assert_eq!(asset.status, 200, "{path}: {}", asset.body);
        assert_eq!(asset.header("content-type"), Some(media_type));
        assert_eq!(asset.body, content);
    }
}

/// Checks that a task's page whose `task.aside` `does` fills is whole and
/// holds `notice` in that place, and gives the server.
#[cfg(unix)]
fn task_page_with_a_notice(does: SlotDoes, notice: &str) -> (Fixture, Served) {
    let fx = Fixture::new();
    let slots = vec![SlotScenario::new("task.aside", does)];
    let (_, served) = served_with_ui(&fx, slots, false);
    let notice = format!("<p class=\"ext-notice\" role=\"status\">fx {notice}.</p>");
    let page = served.page_with("fx", "/projects/p/tasks/t", &notice);
    assert!(page.contains("<h1>T</h1>"), "{page}");
    assert!(page.contains("Task."), "{page}");
    let wrapped = wrapped(&page);
    assert_eq!(wrapped.len(), 1, "{page}");
    assert!(wrapped[0].contains(&notice), "{page}");
    (fx, served)
}

#[cfg(unix)]
#[test]
fn a_page_renders_with_a_notice_when_a_slot_extension_fails() {
    let (_fx, served) = task_page_with_a_notice(SlotDoes::Fail, "answered with an error");
    // The operator is told why; the page is not. The line is written before
    // the page is answered, but read by another thread of the harness.
    let warned = Instant::now();
    let why = |line: &str| {
        line.starts_with("WARN: web.task: extension `fx` did not fill slot `task.aside`")
            && line.contains("fails on purpose")
    };
    while !served.stderr().lines().any(why) {
        assert!(
            warned.elapsed() < Duration::from_secs(60),
            "no warning: {}",
            served.stderr()
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    task_page_with_a_notice(SlotDoes::Crash, "stopped working when this page asked it");
}

#[cfg(unix)]
#[test]
fn a_page_renders_with_a_notice_when_a_slot_extension_is_too_slow() {
    // Far longer than a page waits, and than this test's client does.
    task_page_with_a_notice(SlotDoes::Sleep(60_000), "did not answer in time");
}

#[cfg(unix)]
#[test]
fn an_extension_with_no_slot_is_not_started_for_a_page() {
    let fx = Fixture::new();
    let (exe, served) = served_with_ui(&fx, Vec::new(), true);
    let before = starts(&exe);
    for path in [
        "/",
        "/projects/p/roadmaps",
        "/projects/p/roadmaps/r",
        "/projects/p/roadmaps/r/phases/one",
        "/projects/p/tasks/t",
        "/projects/p/search?q=t",
    ] {
        let page = served.get(path, "text/html");
        assert_eq!(page.status, 200, "{path}: {}", page.body);
        assert!(wrapped(&page.body).is_empty(), "{path}: {}", page.body);
    }
    assert_eq!(starts(&exe), before);
}
