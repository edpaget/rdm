//! Syncing with a git remote through `rdm serve`: who may, what stays
//! refused, what a conflict leaves, who waits for whom, how long a remote is
//! waited for, and that no credential is ever shown.
//!
//! Every test runs a real `rdm serve` in a sandbox ([`Fixture`]). Its remotes
//! are bare repositories beside the plan repo and listeners on `127.0.0.1`
//! that end with the test. How a pull is applied is tested in
//! `rdm-store-git/src/pull.rs`, and how the settings are read beside
//! `rdm serve`.

#[path = "support/ext_fixture.rs"]
mod ext_fixture;
#[path = "common/sandbox.rs"]
mod sandbox;
#[path = "support/serve.rs"]
mod serve;

use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use ext_fixture::{Fixture, path_str};
use serve::{Response, Served};

const USER: &str = "Tailscale-User-Login";
const CAPABILITIES: &str = "Tailscale-App-Capabilities";
const CAPABILITY: &str = "example.com/cap/rdm";
const PULL_BARRIER: &str = "RDM_HARNESS_PULL_BARRIER";
const TASK: &str = "projects/p/tasks/t.md";
const PHASE: &str = "projects/p/roadmaps/r/phase-1-one.md";
/// Well beyond what anything here takes, and less than a hung test may.
const PATIENCE: Duration = Duration::from_secs(60);

/// A plan repo whose default remote, `origin`, is the bare repository
/// `bare`, and somebody else's clone of that, `other`.
struct Remote {
    fx: Fixture,
    bare: PathBuf,
    other: PathBuf,
}

impl Remote {
    fn new() -> Remote {
        let fx = Fixture::new();
        fx.run_ok(&["config", "set", "remote.default", "origin"]);
        fx.run_ok(&["commit", "--all", "-m", "remote"]);
        let (bare, other) = (fx.dir("bare.git"), fx.dir("other"));
        let remote = Remote { fx, bare, other };
        let root = path_str(remote.root()).to_string();
        let bare = path_str(&remote.bare).to_string();
        remote.git(&["clone", "-q", "--bare", &root, &bare]);
        remote.git(&["remote", "add", "origin", &bare]);
        remote.git(&["clone", "-q", &bare, path_str(&remote.other)]);
        remote
    }

    fn root(&self) -> &Path {
        self.fx.root.path()
    }

    /// `git <args>` in `dir`, which must succeed, its output trimmed.
    fn git_in(&self, dir: &Path, args: &[&str]) -> String {
        let said = self.fx.sandbox.git(dir, args).unwrap();
        said.trim_end().to_string()
    }

    /// `git <args>` in the plan repo.
    fn git(&self, args: &[&str]) -> String {
        self.git_in(self.root(), args)
    }

    fn branch(&self) -> String {
        self.git(&["symbolic-ref", "--short", "HEAD"])
    }

    /// The commit the remote's branch is at.
    fn remote_head(&self) -> String {
        let branch = format!("refs/heads/{}", self.branch());
        self.git_in(&self.bare, &["rev-parse", &branch])
    }

    /// Appends `line` to each of `paths` in the working tree `dir` and
    /// commits them there.
    fn commits(&self, dir: &Path, paths: &[&str], line: &str) {
        for path in paths {
            let at = dir.join(path);
            fs::create_dir_all(at.parent().unwrap()).unwrap();
            let text = fs::read_to_string(&at).unwrap_or_default();
            fs::write(&at, format!("{text}\n{line}\n")).unwrap();
            self.git_in(dir, &["add", "--", path]);
        }
        let args = [&["commit", "-q", "-m", line, "--"], paths].concat();
        self.git_in(dir, &args);
    }

    /// Somebody else pushes a commit that appends `line` to `paths`.
    fn others_push(&self, paths: &[&str], line: &str) {
        self.git_in(&self.other, &["pull", "-q", "--ff-only"]);
        self.commits(&self.other, paths, line);
        self.git_in(&self.other, &["push", "-q", "origin", "HEAD"]);
    }

    fn text(&self, path: &str) -> String {
        fs::read_to_string(self.root().join(path)).unwrap_or_default()
    }

    /// Runs `rdm <args>` as terminal session `id`.
    fn session(&self, id: &str, args: &[&str]) {
        let out = self.fx.rdm().env("RDM_SESSION", id).args(args).output();
        let out = out.unwrap();
        assert!(out.status.success(), "{args:?}: {out:?}");
    }

    /// What a refused pull must leave as it was: HEAD, the status, every
    /// file, and what every session has staged.
    fn everything(&self) -> BTreeMap<String, Vec<u8>> {
        let mut found = BTreeMap::new();
        for args in [&["rev-parse", "HEAD"][..], &["status", "--porcelain"]] {
            found.insert(args.join(" "), self.git(args).into_bytes());
        }
        files(self.root(), &mut found);
        files(&self.root().join(".git/rdm/changesets"), &mut found);
        found
    }
}

/// Adds every file below `dir`, but for `.git`, to `found`.
fn files(dir: &Path, found: &mut BTreeMap<String, Vec<u8>>) {
    for entry in fs::read_dir(dir).unwrap() {
        let at = entry.unwrap().path();
        if at.is_dir() {
            if !at.ends_with(".git") {
                files(&at, found);
            }
        } else {
            found.insert(path_str(&at).to_string(), fs::read(&at).unwrap());
        }
    }
}

/// `POST /ops/<op>` with `input`, which must be answered with `status`.
fn op(served: &Served, op: &str, input: Value, status: u16) -> Value {
    let answer = served.post(&format!("/ops/{op}"), &input);
    assert_eq!(answer.status, status, "{op} {input}: {}", answer.body);
    answer.json()
}

/// The output of `op`, which must succeed.
fn output(served: &Served, name: &str, input: Value) -> Value {
    op(served, name, input, 200)["output"].take()
}

/// The `detail` of the refusal of `op`.
fn refusal(served: &Served, name: &str, input: Value, status: u16) -> String {
    let problem = op(served, name, input, status);
    problem["detail"].as_str().unwrap().to_string()
}

fn new_task(slug: &str) -> Value {
    json!({ "project": "p", "slug": slug, "title": slug })
}

/// Every remote operation, with an input it takes.
fn every_operation() -> [(&'static str, Value); 6] {
    [
        ("remote.list", json!({})),
        ("remote.fetch", json!({})),
        ("remote.pull", json!({})),
        ("remote.push", json!({ "name": "origin" })),
        (
            "remote.add",
            json!({ "name": "evil", "url": "/nonexistent" }),
        ),
        ("remote.remove", json!({ "name": "origin" })),
    ]
}

/// Waits until `done` holds.
fn until(what: &str, mut done: impl FnMut() -> bool) {
    let asked = Instant::now();
    while !done() {
        assert!(asked.elapsed() < PATIENCE, "{what} never happened");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// A server on `127.0.0.1` that accepts connections and never answers.
struct Silent {
    port: u16,
    /// Told of each connection once something was sent over it.
    asked: Receiver<()>,
    /// Told of each once the client closed it.
    closed: Receiver<()>,
}

impl Silent {
    fn start() -> Silent {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let ((asking, asked), (closing, closed)) = (channel(), channel());
        // Ends with the test's process.
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let (asking, closing) = (asking.clone(), closing.clone());
                std::thread::spawn(move || {
                    let mut buffer = [0; 4096];
                    while matches!(stream.read(&mut buffer), Ok(read) if read > 0) {
                        let _ = asking.send(());
                    }
                    let _ = closing.send(());
                });
            }
        });
        Silent {
            port,
            asked,
            closed,
        }
    }

    /// Makes it the remote `origin` of `remote`'s plan repo.
    fn is_origin_of(&self, remote: &Remote) {
        let url = format!("http://127.0.0.1:{}/plan.git", self.port);
        remote.git(&["remote", "set-url", "origin", &url]);
        // Whatever proxy the machine that runs the tests has.
        remote.git(&["config", "http.proxy", ""]);
    }
}

/// Shuts the server down when dropped, and kills it when the test has failed:
/// one that fails while a request waits for a remote must not wait with it.
struct EndsWithTheTest<'a>(&'a Served);

impl Drop for EndsWithTheTest<'_> {
    fn drop(&mut self) {
        let failed = std::thread::panicking();
        self.0.signal(if failed { "-KILL" } else { "-TERM" });
    }
}

#[test]
fn without_allow_sync_no_remote_operation_is_served() {
    let remote = Remote::new();
    remote.others_push(&[TASK], "theirs");
    // The plan repo cannot let anybody sync.
    let extra = "[server]\nallow_sync = true\nsync_timeout = 9\n";
    remote.fx.set_rdm_toml_extra(extra);
    let seen = remote.git(&["for-each-ref"]);
    let there = remote.git_in(&remote.bare, &["for-each-ref"]);
    let sync_level = ["--access-user-header", USER, "--access-level", "sync"];
    for flags in [&[][..], &sync_level] {
        let served = Served::start(&remote.fx, flags);
        let said = served.stderr();
        let notice = "WARN: rdm.toml sets server.allow_sync, server.sync_timeout, which have no \
                      effect";
        assert!(said.contains(notice), "{said}");
        for (name, input) in every_operation() {
            let headers = [
                ("Content-Type", "application/json"),
                (USER, "ed@example.com"),
            ];
            let path = format!("/ops/{name}");
            let answer = served.request("POST", &path, &headers, &input.to_string());
            assert_eq!(answer.status, 403, "{name}: {}", answer.body);
            let detail = answer.json()["detail"].as_str().unwrap().to_string();
            let command = format!("rdm {}", name.replace('.', " "));
            assert!(detail.contains(&command), "{name}: {detail}");
            let switch = !matches!(name, "remote.add" | "remote.remove");
            assert_eq!(detail.contains("--allow-sync"), switch, "{name}: {detail}");
        }
    }
    assert_eq!(remote.git(&["for-each-ref"]), seen);
    assert_eq!(remote.git_in(&remote.bare, &["for-each-ref"]), there);
    assert_eq!(remote.git(&["remote"]), "origin");
}

#[test]
fn fetch_pull_and_push_work_over_http() {
    let remote = Remote::new();
    remote.others_push(&[TASK], "theirs");
    let served = Served::start(&remote.fx, &["--allow-sync"]);
    let said = served.stderr();
    assert!(
        said.contains("every request may read, write, commit and sync"),
        "{said}"
    );
    let branch = remote.branch();
    let counts =
        |ahead: u64, behind: u64| json!({ "branch": branch, "ahead": ahead, "behind": behind });

    let listed = output(&served, "remote.list", json!({}));
    assert_eq!(listed[0]["name"], "origin", "{listed}");

    let fetched = output(&served, "remote.fetch", json!({}));
    assert_eq!(fetched["sync"], counts(0, 1));
    assert!(!remote.text(TASK).contains("theirs"));

    // What this server staged and a pull does not touch is kept.
    output(&served, "task.create", new_task("mine"));
    let pulled = output(&served, "remote.pull", json!({ "name": "origin" }));
    assert_eq!(pulled["changed"], true, "{pulled}");
    assert_eq!(pulled["commits_merged"], 1, "{pulled}");
    assert_eq!(pulled["sync"], counts(0, 0));
    assert!(remote.text(TASK).contains("theirs"));
    assert_eq!(remote.git(&["rev-parse", "HEAD"]), remote.remote_head());
    let page = served.get("/projects/p/tasks/t", "application/json");
    assert!(page.body.contains("theirs"), "{}", page.body);

    let committed = output(&served, "repo.commit", json!({ "message": "mine" }));
    assert_ne!(committed["commit"], Value::Null, "{committed}");
    let pushed = output(&served, "remote.push", json!({}));
    assert_eq!(pushed["commits_pushed"], 1, "{pushed}");
    assert_eq!(pushed["sync"], counts(0, 0));
    assert_eq!(remote.git(&["rev-parse", "HEAD"]), remote.remote_head());

    // Nobody can be asked anything, so what cannot be done is said.
    remote.others_push(&[TASK], "more of theirs");
    remote.commits(remote.root(), &[PHASE], "ours");
    let said = refusal(&served, "remote.push", json!({}), 409);
    assert!(said.contains("pull"), "{said}");
    let said = refusal(&served, "remote.fetch", json!({ "name": "nope" }), 404);
    assert!(said.contains("nope"), "{said}");
    let said = refusal(&served, "repo.status", json!({ "fetch": true }), 403);
    assert!(said.contains("remote.fetch"), "{said}");
}

#[test]
fn a_request_without_the_sync_level_is_refused() {
    let remote = Remote::new();
    let user = ["--allow-sync", "--access-user-header", USER];
    let by_capability = [
        "--access-capability-header",
        CAPABILITIES,
        "--access-capability",
        CAPABILITY,
    ];
    let by_capability = Served::start(&remote.fx, &[&user[..], &by_capability].concat());
    let asks = |served: &Served, level: Option<&str>, (name, input): (&str, &Value)| {
        let capabilities = match level {
            Some(level) => json!({ CAPABILITY: [{ "level": level }] }),
            None => json!({}),
        };
        let headers = [
            ("Content-Type", "application/json"),
            (USER, "ed@example.com"),
            (CAPABILITIES, &capabilities.to_string()),
        ];
        served.request(
            "POST",
            &format!("/ops/{name}"),
            &headers,
            &input.to_string(),
        )
    };
    for level in ["read", "write", "commit", "sync"] {
        let flags = [&user[..], &["--access-level", level]].concat();
        let by_level = Served::start(&remote.fx, &flags);
        for (name, input) in &every_operation()[..4] {
            for (served, granted) in [(&by_level, None), (&by_capability, Some(level))] {
                let answer = asks(served, granted, (name, input));
                let what = format!("{name} with {level}, {granted:?}: {}", answer.body);
                if level == "sync" {
                    assert_eq!(answer.status, 200, "{what}");
                } else {
                    assert_eq!(answer.status, 403, "{what}");
                    assert!(answer.body.contains("needs the `sync` level"), "{what}");
                }
            }
        }
    }
    // Nor one the proxy says nothing of.
    let answer = by_capability.post("/ops/remote.fetch", &json!({}));
    assert_eq!(answer.status, 403, "{}", answer.body);
}

#[test]
fn adding_removing_and_forcing_are_refused_with_everything_on() {
    let remote = Remote::new();
    remote.others_push(&[TASK], "theirs");
    remote.commits(remote.root(), &[TASK], "ours");
    let served = Served::start(&remote.fx, &["--allow-sync", "--autocommit"]);
    let (there, remotes) = (remote.remote_head(), remote.git(&["remote", "-v"]));
    for (name, input, command) in [
        (
            "remote.add",
            json!({ "name": "evil", "url": "/nonexistent" }),
            "rdm remote add",
        ),
        (
            "remote.remove",
            json!({ "name": "origin" }),
            "rdm remote remove",
        ),
        (
            "remote.push",
            json!({ "force": true }),
            "rdm remote push --force",
        ),
        (
            "remote.push",
            json!({ "name": "origin", "force": true }),
            "rdm remote push --force",
        ),
    ] {
        let said = refusal(&served, name, input, 403);
        assert!(said.contains(command), "{name}: {said}");
    }
    assert_eq!(remote.remote_head(), there);
    assert_eq!(remote.git(&["remote", "-v"]), remotes);
}

#[test]
fn a_conflicting_pull_changes_nothing_and_names_the_documents() {
    let remote = Remote::new();
    let named = "projects/p/notes/über uns.md";
    let conflicting = [TASK, PHASE, named];
    remote.others_push(&conflicting, "theirs");
    remote.others_push(&["projects/p/notes/fine.md"], "theirs");
    remote.commits(remote.root(), &conflicting, "ours");
    let served = Served::start(&remote.fx, &["--allow-sync"]);
    output(&served, "task.create", new_task("servers"));
    remote.session(
        "terminal",
        &[
            "task",
            "create",
            "terminals",
            "--title",
            "T",
            "--no-edit",
            "--project",
            "p",
        ],
    );
    let before = remote.everything();

    let pulled = output(&served, "remote.pull", json!({}));
    assert_eq!(pulled["conflict"], true, "{pulled}");
    assert_eq!(pulled["changed"], false, "{pulled}");
    assert_eq!(pulled["merge_started"], false, "{pulled}");
    assert_eq!(pulled["sync"]["behind"], 2, "{pulled}");
    let mut documents: Vec<&Value> = pulled["conflicted"].as_array().unwrap().iter().collect();
    documents.sort_by_key(|document| document["path"].as_str());
    let [note, phase, task] = documents[..] else {
        panic!("{pulled}")
    };
    assert_eq!(note["path"], named);
    assert_eq!(
        (&phase["path"], &phase["kind"]),
        (&json!(PHASE), &json!("phase"))
    );
    assert_eq!(phase["id"], "r/phase-1-one", "{phase}");
    assert_eq!(
        (&task["path"], &task["kind"]),
        (&json!(TASK), &json!("task"))
    );
    assert_eq!((&task["id"], &task["project"]), (&json!("t"), &json!("p")));

    assert_eq!(remote.everything(), before);
    assert!(!remote.root().join(".git/MERGE_HEAD").exists());
    // So everybody goes on.
    output(&served, "repo.commit", json!({}));
    remote.session("terminal", &["commit", "-m", "go on"]);
    assert_eq!(remote.git(&["status", "--porcelain"]), "");

    // No merge is left behind either where nothing uncommitted prevents one.
    let before = remote.everything();
    let pulled = output(&served, "remote.pull", json!({}));
    assert_eq!(pulled["conflict"], true, "{pulled}");
    assert_eq!(pulled["merge_started"], false, "{pulled}");
    assert_eq!(remote.everything(), before);
    assert!(!remote.root().join(".git/MERGE_HEAD").exists());
}

#[test]
fn requests_wait_for_a_pull_being_applied() {
    for ends in ["repo.commit", "repo.discard"] {
        let remote = Remote::new();
        remote.others_push(&[TASK], "theirs");
        let marker = remote.fx.dir("pulling");
        let parked = remote.fx.dir("pulling.parked");
        let env = [(PULL_BARRIER, path_str(&marker))];
        let served = Served::start_with_env(&remote.fx, &["--allow-sync"], &env);
        let create = |slug: &str| -> Vec<String> {
            let args = [
                "task",
                "create",
                slug,
                "--title",
                slug,
                "--no-edit",
                "--project",
                "p",
            ];
            args.map(str::to_string).to_vec()
        };
        // Staged before the pull, by the server and by two terminals.
        output(&served, "task.create", new_task("servers"));
        for id in ["commits", "discards"] {
            let args = create(id);
            let args: Vec<&str> = args.iter().map(String::as_str).collect();
            remote.session(id, &args);
        }
        let head = remote.git(&["rev-parse", "HEAD"]);
        let force = match ends {
            "repo.discard" => json!({ "force": true }),
            _ => json!({}),
        };

        std::thread::scope(|scope| {
            let served = &served;
            let post = |name: &'static str, input: Value| {
                scope.spawn(move || served.post(&format!("/ops/{name}"), &input))
            };
            let pull = post("remote.pull", json!({}));
            until("the pull being applied", || parked.exists());

            let requests = [
                post("task.create", new_task("late")),
                post(ends, force.clone()),
            ];
            let mut commands: Vec<Child> = [
                ("writes", create("terminals")),
                (
                    "commits",
                    ["commit", "-m", "theirs too"].map(str::to_string).to_vec(),
                ),
                (
                    "discards",
                    ["discard", "--force"].map(str::to_string).to_vec(),
                ),
            ]
            .into_iter()
            .map(|(id, args)| {
                let mut command = remote.fx.sandbox.rdm();
                command
                    .env("RDM_SESSION", id)
                    .arg("--root")
                    .arg(remote.root());
                command
                    .args(args)
                    .stdout(Stdio::null())
                    .stderr(Stdio::piped());
                command.spawn().unwrap()
            })
            .collect();
            // None can end before the lock is free, however slow this is.
            std::thread::sleep(Duration::from_millis(700));
            let waiting = requests.iter().all(|request| !request.is_finished())
                && commands
                    .iter_mut()
                    .all(|command| command.try_wait().unwrap().is_none());
            // Reading waits for nobody.
            let page = served.get("/projects/p/tasks/t", "application/json");
            let unmoved = remote.git(&["rev-parse", "HEAD"]) == head;

            fs::write(&marker, "").unwrap();
            assert!(waiting, "{ends}: somebody did not wait");
            assert_eq!(page.status, 200, "{}", page.body);
            assert!(unmoved && !page.body.contains("theirs"), "{}", page.body);
            for request in [pull].into_iter().chain(requests) {
                let answer: Response = request.join().unwrap();
                assert_eq!(answer.status, 200, "{ends}: {}", answer.body);
            }
            for command in commands {
                let ended = command.wait_with_output().unwrap();
                assert!(ended.status.success(), "{ends}: {ended:?}");
            }
        });

        assert!(remote.text(TASK).contains("theirs"));
        let pulled = remote.remote_head();
        remote.git(&["merge-base", "--is-ancestor", &pulled, "HEAD"]);
        let landed = |slug: &str| {
            let path = format!("projects/p/tasks/{slug}.md");
            let tree = remote.git(&["ls-tree", "--name-only", "-r", "HEAD"]);
            tree.lines().any(|line| line == path)
        };
        let there = |slug: &str| {
            !remote
                .text(&format!("projects/p/tasks/{slug}.md"))
                .is_empty()
        };
        assert!(landed("commits") && there("commits"));
        assert!(!there("discards"));
        assert!(there("terminals") && !landed("terminals"));
        if ends == "repo.commit" {
            assert!(landed("servers") && there("servers") && there("late"));
        } else {
            // What came first is unknown, but not that both were done.
            assert!(!landed("servers") && !there("servers"));
        }
    }
}

#[test]
fn saves_are_answered_during_a_fetch_that_times_out() {
    let remote = Remote::new();
    let silent = Silent::start();
    silent.is_origin_of(&remote);

    // With an hour to go, the fetch is certainly not over when the saves are.
    let served = Served::start(&remote.fx, &["--allow-sync", "--sync-timeout", "3600"]);
    std::thread::scope(|scope| {
        let _ending = EndsWithTheTest(&served);
        let fetch = scope.spawn(|| served.post("/ops/remote.fetch", &json!({})));
        silent.asked.recv_timeout(PATIENCE).unwrap();
        output(&served, "task.create", new_task("mine"));
        output(&served, "repo.commit", json!({ "message": "mine" }));
        let page = served.get("/projects/p/tasks/mine", "text/html");
        assert_eq!(page.status, 200, "{}", page.body);
        let said = refusal(&served, "remote.push", json!({}), 409);
        assert!(said.contains("another"), "{said}");
        assert!(!fetch.is_finished());
        assert_eq!(remote.git(&["log", "-1", "--format=%s"]), "mine");

        // Shutting down does not wait for it either.
        served.terminate();
        silent.closed.recv_timeout(PATIENCE).unwrap();
        let answer = fetch.join().unwrap();
        assert_eq!(answer.status, 502, "{}", answer.body);
    });
    served.ended(PATIENCE);

    let served = Served::start(&remote.fx, &["--allow-sync", "--sync-timeout", "1"]);
    std::thread::scope(|scope| {
        let _ending = EndsWithTheTest(&served);
        let fetch = scope.spawn(|| refusal(&served, "remote.fetch", json!({}), 502));
        // The program that spoke to the remote is gone.
        silent.closed.recv_timeout(PATIENCE).unwrap();
        let said = fetch.join().unwrap();
        assert!(said.contains("its limit of 1 s"), "{said}");
    });
}

#[test]
fn no_sync_operation_shows_a_token() {
    // As they stand in the URL, and as they are sent.
    const SECRETS: [&str; 4] = [
        "fake-token%2Fnot-real",
        "fake-token/not-real",
        "fake-key%2Bnot-real",
        "fake-key+not-real",
    ];
    let remote = Remote::new();
    let url = "https://x-access-token:fake-token%2Fnot-real@git.example.invalid/plan.git\
               ?key=fake-key%2Bnot-real";
    remote.git(&["remote", "set-url", "origin", url]);
    remote.git(&["config", "http.proxy", ""]);
    let instead = |place: &str| format!("url.{place}.insteadOf");
    let reachable = instead(path_str(&remote.bare));
    remote.git(&["config", &reachable, url]);
    let served = Served::start(&remote.fx, &["--allow-sync"]);
    let mut bodies: Vec<String> = Vec::new();
    let mut ask = |name: &str, input: Value, status: u16| {
        let answer = served.post(&format!("/ops/{name}"), &input);
        assert_eq!(answer.status, status, "{name}: {}", answer.body);
        bodies.push(answer.body.clone());
        answer.json()
    };

    let listed = ask("remote.list", json!({}), 200);
    let shown = listed["output"][0]["url"].as_str().unwrap();
    assert_eq!(shown, "https://git.example.invalid/plan.git");
    remote.others_push(&[TASK], "theirs");
    ask("remote.fetch", json!({}), 200);
    ask("repo.status", json!({}), 200);
    assert_eq!(
        ask("remote.pull", json!({}), 200)["output"]["changed"],
        true
    );
    remote.commits(remote.root(), &[PHASE], "ours");
    assert_eq!(
        ask("remote.push", json!({}), 200)["output"]["changed"],
        true
    );

    // A conflict.
    remote.others_push(&[TASK], "their second");
    remote.commits(remote.root(), &[TASK], "our second");
    assert_eq!(
        ask("remote.pull", json!({}), 200)["output"]["conflict"],
        true
    );

    // A remote that refuses, and says the token.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        let branch = remote.branch();
        remote.git(&["checkout", "-q", "-B", &branch, &format!("origin/{branch}")]);
        remote.commits(remote.root(), &[PHASE], "refused");
        let hook = remote.bare.join("hooks/pre-receive");
        fs::create_dir_all(hook.parent().unwrap()).unwrap();
        let said = SECRETS.map(|secret| format!("echo 'not with {secret}'\n"));
        fs::write(&hook, format!("#!/bin/sh\n{}exit 1\n", said.concat())).unwrap();
        fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
        ask("remote.push", json!({}), 409);
    }

    // One that cannot be reached, whose URL git names.
    let gone = "http://x-access-token:fake-token%2Fnot-real@127.0.0.1:1/plan.git\
                ?key=fake-key%2Bnot-real";
    remote.git(&["remote", "set-url", "origin", gone]);
    for name in ["remote.fetch", "remote.pull", "remote.push"] {
        let said = ask(name, json!({}), 502)["detail"].to_string();
        assert!(said.contains("127.0.0.1"), "it says where: {said}");
        assert!(said.contains("run `rdm remote "), "{said}");
    }
    ask("repo.status", json!({}), 200);

    bodies.push(served.stderr());
    for said in &bodies {
        for secret in SECRETS {
            assert!(!said.contains(secret), "{secret}: {said}");
        }
    }
}
