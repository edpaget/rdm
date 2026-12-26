//! `rdm run` — run records, driven through the real binary against a temp
//! plan repo.
//!
//! Every invocation clears `RDM_ROOT`/`RDM_PROJECT` (the plan repo is always
//! the test's own `--root`), pins the changeset session with an explicit
//! `RDM_SESSION`, keeps session state in a temp `XDG_STATE_HOME`, and sets or
//! removes `CLAUDE_CODE_SESSION_ID` explicitly — the suite itself often runs
//! inside a Claude Code session, whose id would otherwise leak into
//! `session_uuid`. The test about pi's `PI_SESSION_ID` sets that one alone.

use std::process::Output;

use assert_cmd::Command;
use serde_json::Value;
use tempfile::TempDir;

#[path = "common/sandbox.rs"]
mod sandbox;

/// A seeded, committed plan repo: project `test`, roadmaps `alpha` (phases 1
/// and 2) and `beta` (phase 1), and task `fix-bug`.
struct Repo {
    dir: TempDir,
    state: TempDir,
}

/// What `CLAUDE_CODE_SESSION_ID` is for one invocation.
#[derive(Clone, Copy)]
enum Session<'a> {
    Unset,
    Set(&'a str),
}

impl Repo {
    fn new() -> Self {
        let repo = Repo {
            dir: TempDir::new().unwrap(),
            state: TempDir::new().unwrap(),
        };
        repo.ok(&["init"]);
        repo.ok(&["project", "create", "test", "--title", "Test"]);
        for slug in ["alpha", "beta"] {
            repo.ok(&[
                "roadmap",
                "create",
                slug,
                "--title",
                slug,
                "--no-edit",
                "--project",
                "test",
            ]);
        }
        for (roadmap, n, slug) in [
            ("alpha", "1", "one"),
            ("alpha", "2", "two"),
            ("beta", "1", "uno"),
        ] {
            repo.ok(&[
                "phase",
                "create",
                slug,
                "--title",
                slug,
                "--number",
                n,
                "--no-edit",
                "--roadmap",
                roadmap,
                "--project",
                "test",
            ]);
        }
        repo.ok(&[
            "task",
            "create",
            "fix-bug",
            "--title",
            "Fix bug",
            "--no-edit",
            "--project",
            "test",
        ]);
        repo.ok(&["commit", "-m", "seed"]);
        repo
    }

    fn cmd(&self, session: Session<'_>) -> Command {
        let mut cmd = sandbox::rdm();
        cmd.env("RDM_SESSION", "cli-run-test")
            .env("XDG_STATE_HOME", self.state.path());
        if let Session::Set(v) = session {
            cmd.env("CLAUDE_CODE_SESSION_ID", v);
        }
        cmd.arg("--root").arg(self.dir.path());
        cmd
    }

    fn run_with(&self, session: Session<'_>, args: &[&str]) -> Output {
        self.cmd(session).args(args).output().unwrap()
    }

    /// Runs `args` with `CLAUDE_CODE_SESSION_ID` removed and asserts success,
    /// returning stdout.
    fn ok(&self, args: &[&str]) -> String {
        self.ok_with(Session::Unset, args)
    }

    fn ok_with(&self, session: Session<'_>, args: &[&str]) -> String {
        let out = self.run_with(session, args);
        assert!(
            out.status.success(),
            "rdm {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    }

    fn json(&self, args: &[&str]) -> Value {
        let mut full = args.to_vec();
        full.extend(["--format", "json", "--project", "test"]);
        serde_json::from_str(&self.ok(&full)).expect("stdout is JSON")
    }

    /// `rdm run record` (human) with the given session, returning the id.
    fn record(&self, session: Session<'_>, target: &[&str]) -> String {
        let mut args = vec![
            "run",
            "record",
            "--driver",
            "autopilot",
            "--project",
            "test",
        ];
        args.extend(target);
        self.ok_with(session, &args).trim().to_string()
    }

    /// Runs `args` for project `test` as a host does that noted `sessions`,
    /// joined with commas.
    fn noting(&self, sessions: &str, args: &[&str]) -> Output {
        self.cmd(Session::Unset)
            .env("RDM_RUN_SESSION_UUIDS", sessions)
            .args(args)
            .args(["--project", "test"])
            .output()
            .unwrap()
    }

    fn show(&self, id: &str) -> Value {
        self.json(&["run", "show", id])
    }

    fn human(&self, args: &[&str]) -> String {
        let mut full = args.to_vec();
        full.extend(["--project", "test", "--format", "human"]);
        self.ok(&full)
    }

    /// The `added:`/`modified:` lines of `rdm status`.
    fn status_lines(&self) -> Vec<String> {
        self.ok(&["status"])
            .lines()
            .filter(|l| l.starts_with("  added:") || l.starts_with("  modified:"))
            .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
            .collect()
    }
}

fn parse_time(v: &Value) -> rdm_kernel::Timestamp {
    v.as_str()
        .expect("timestamp is a string")
        .parse()
        .expect("timestamp is RFC 3339")
}

#[test]
fn record_prints_the_minted_id_in_human_and_json_form() {
    let repo = Repo::new();

    let out = repo.run_with(
        Session::Unset,
        &[
            "run",
            "record",
            "--driver",
            "autopilot",
            "--roadmap",
            "alpha",
            "--project",
            "test",
        ],
    );
    assert!(out.status.success());
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert_eq!(
        stdout.lines().count(),
        1,
        "human stdout is only the id: {stdout:?}"
    );
    let id = stdout.trim();
    assert_eq!(repo.show(id)["id"], id);

    let j = repo.json(&[
        "run",
        "record",
        "--driver",
        "dispatch-phase",
        "--task",
        "fix-bug",
    ]);
    let json_id = j["id"].as_str().unwrap();
    assert_eq!(repo.show(json_id)["task"], "fix-bug");
    let listed: Vec<Value> = repo.json(&["run", "list"]).as_array().unwrap().clone();
    let ids: Vec<&str> = listed.iter().map(|r| r["id"].as_str().unwrap()).collect();
    assert!(ids.contains(&id) && ids.contains(&json_id), "{ids:?}");
}

#[test]
fn record_needs_exactly_one_target() {
    let repo = Repo::new();
    for target in [&[][..], &["--roadmap", "alpha", "--task", "fix-bug"][..]] {
        let mut args = vec![
            "run",
            "record",
            "--driver",
            "autopilot",
            "--project",
            "test",
        ];
        args.extend(target);
        assert!(!repo.run_with(Session::Unset, &args).status.success());
    }
}

#[test]
fn record_stores_the_session_env_verbatim_the_flag_wins_and_neither_stores_none() {
    let repo = Repo::new();
    let sentinel = "0f3c9a1e-aaaa-4bbb-8ccc-dddddddddddd";

    let from_env = repo.record(Session::Set(sentinel), &["--roadmap", "alpha"]);
    assert_eq!(repo.show(&from_env)["session_uuid"], sentinel);

    let from_flag = repo.record(
        Session::Set(sentinel),
        &["--roadmap", "alpha", "--session-uuid", "other"],
    );
    assert_eq!(repo.show(&from_flag)["session_uuid"], "other");

    let out = repo.run_with(
        Session::Unset,
        &[
            "run",
            "record",
            "--driver",
            "autopilot",
            "--roadmap",
            "alpha",
            "--project",
            "test",
        ],
    );
    assert!(out.status.success());
    let none = String::from_utf8(out.stdout).unwrap().trim().to_string();
    assert!(repo.show(&none).get("session_uuid").is_none());
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("cannot be joined to spend"),
        "a run with no session uuid says so on stderr"
    );
}

#[test]
fn unit_start_then_end_records_one_complete_entry() {
    let repo = Repo::new();
    let id = repo.record(Session::Unset, &["--roadmap", "alpha"]);

    let started = repo.human(&["run", "unit-start", &id, "--unit", "1"]);
    assert!(started.contains("Started one (attempt 1)"), "{started}");
    let ended = repo.human(&["run", "unit-end", &id, "--outcome", "reviewed"]);
    assert!(ended.contains("Ended one (attempt 1): reviewed"), "{ended}");

    let run = repo.show(&id);
    let units = run["units"].as_array().unwrap();
    assert_eq!(units.len(), 1);
    let unit = &units[0];
    assert_eq!(unit["unit"], "one");
    assert_eq!(unit["attempt"], 1);
    assert_eq!(unit["outcome"], "reviewed");
    assert_eq!(unit["complete"], true);
    assert!(parse_time(&unit["started"]) <= parse_time(&unit["ended"]));

    let show = repo.human(&["run", "show", &id]);
    assert!(show.contains("one (attempt 1)"), "{show}");
    assert!(show.contains("reviewed"), "{show}");
}

#[test]
fn two_attempts_of_one_stem_then_close_yields_ordinals_one_and_two() {
    let repo = Repo::new();
    let id = repo.record(Session::Unset, &["--roadmap", "alpha"]);
    for outcome in ["rework", "reviewed"] {
        repo.ok(&[
            "run",
            "unit-start",
            &id,
            "--unit",
            "phase-1-one",
            "--project",
            "test",
        ]);
        repo.ok(&[
            "run",
            "unit-end",
            &id,
            "--outcome",
            outcome,
            "--project",
            "test",
        ]);
    }
    repo.ok(&[
        "run",
        "close",
        &id,
        "--stop-reason",
        "done",
        "--project",
        "test",
    ]);

    let run = repo.show(&id);
    assert_eq!(run["status"], "closed");
    let units = run["units"].as_array().unwrap();
    assert_eq!(units.len(), 2);
    assert!(units.iter().all(|u| u["unit"] == "one"));
    let attempts: Vec<u64> = units
        .iter()
        .map(|u| u["attempt"].as_u64().unwrap())
        .collect();
    assert_eq!(attempts, vec![1, 2]);
}

#[test]
fn close_sets_end_time_stop_reason_and_closed_or_abandoned() {
    let repo = Repo::new();
    let closed = repo.record(Session::Unset, &["--roadmap", "alpha"]);
    let out = repo.human(&["run", "close", &closed, "--stop-reason", "done"]);
    assert!(
        out.contains(&format!("Closed run {closed} (closed)")),
        "{out}"
    );
    let run = repo.show(&closed);
    assert_eq!(run["status"], "closed");
    assert_eq!(run["stop_reason"], "done");
    assert!(parse_time(&run["started"]) <= parse_time(&run["ended"]));
    assert_eq!(run["complete"], true);

    let abandoned = repo.record(Session::Unset, &["--task", "fix-bug"]);
    repo.ok(&[
        "run",
        "close",
        &abandoned,
        "--status",
        "abandoned",
        "--stop-reason",
        "interrupted",
        "--project",
        "test",
    ]);
    let run = repo.show(&abandoned);
    assert_eq!(run["status"], "abandoned");
    assert_eq!(run["stop_reason"], "interrupted");
    assert!(run.get("ended").is_some());

    // A terminal run takes no further writes, and says what to do instead.
    let again = repo.run_with(
        Session::Unset,
        &[
            "run",
            "close",
            &closed,
            "--stop-reason",
            "again",
            "--project",
            "test",
        ],
    );
    assert!(!again.status.success());
    assert!(String::from_utf8_lossy(&again.stderr).contains("rdm run record"));
}

#[test]
fn a_run_is_recorded_from_shells_that_have_only_pi_session_id() {
    let repo = Repo::new();
    // Each command runs in a shell of its own that ends with it, as pi's tool
    // calls do. The `:` keeps the shell from becoming rdm.
    let rdm = |args: &[&str]| {
        let out = Command::from_std(sandbox::Sandbox::detached().command("sh"))
            .args(["-c", "\"$@\"; status=$?; :; exit $status", "sh"])
            .arg(sandbox::rdm_bin())
            .arg("--root")
            .arg(repo.dir.path())
            .args(args)
            .env("XDG_STATE_HOME", repo.state.path())
            .env("PI_SESSION_ID", "019b-pi")
            .output()
            .unwrap();
        assert!(out.status.success(), "rdm {args:?} failed: {out:?}");
        String::from_utf8(out.stdout).unwrap()
    };
    let run = |args: &[&str]| rdm(&[&["run"], args, &["--project", "test"]].concat());

    let given = "alpha --max-phases 2";
    let recorded = run(&[
        "record",
        "--driver",
        "autopilot",
        "--roadmap",
        "alpha",
        "--args",
        given,
        "--format",
        "json",
    ]);
    let recorded: Value = serde_json::from_str(&recorded).unwrap();
    let id = recorded["id"].as_str().unwrap();
    for (unit, outcome) in [("one", "reviewed"), ("two", "escalated")] {
        run(&["unit-start", id, "--unit", unit]);
        run(&["unit-end", id, "--outcome", outcome]);
    }
    run(&["close", id, "--stop-reason", "escalated (two)"]);
    rdm(&["commit", "-m", "chore(plan): close run"]);

    let shown: Value = serde_json::from_str(&run(&["show", id, "--format", "json"])).unwrap();
    assert_eq!(shown["args"], given);
    assert_eq!(shown["status"], "closed");
    assert_eq!(shown["stop_reason"], "escalated (two)");
    assert!(shown.get("session_uuid").is_none(), "{shown}");
    let units: Vec<_> = shown["units"]
        .as_array()
        .unwrap()
        .iter()
        .map(|unit| (unit["unit"].as_str(), unit["outcome"].as_str()))
        .collect();
    assert_eq!(
        units,
        [
            (Some("one"), Some("reviewed")),
            (Some("two"), Some("escalated"))
        ]
    );
    let text = run(&["show", id]);
    for part in [
        given,
        "one (attempt 1)",
        "reviewed",
        "two (attempt 1)",
        "Stop reason: escalated (two)",
    ] {
        assert!(text.contains(part), "{part}: {text}");
    }
    assert_eq!(rdm(&["status"]).trim(), "No uncommitted changes.");
}

#[test]
fn a_never_closed_run_loads_open_and_is_labelled_incomplete() {
    let repo = Repo::new();
    let id = repo.record(Session::Unset, &["--roadmap", "alpha"]);
    repo.ok(&["run", "unit-start", &id, "--unit", "2", "--project", "test"]);

    let run = repo.show(&id);
    assert_eq!(run["status"], "open");
    assert_eq!(run["complete"], false);
    assert_eq!(run["units"][0]["complete"], false);

    let show = repo.human(&["run", "show", &id]);
    assert!(
        show.contains("Status: open — incomplete (never closed)"),
        "{show}"
    );
    assert!(show.contains("two (attempt 1)"), "{show}");
    assert!(show.contains("— incomplete"), "{show}");
    let list = repo.human(&["run", "list"]);
    assert!(list.contains("open (incomplete)"), "{list}");
}

#[test]
fn list_by_roadmap_in_human_and_json() {
    let repo = Repo::new();
    let a = repo.record(Session::Unset, &["--roadmap", "alpha"]);
    let b = repo.record(Session::Unset, &["--roadmap", "beta"]);
    let t = repo.record(Session::Unset, &["--task", "fix-bug"]);

    let listed = repo.json(&["run", "list", "--roadmap", "alpha"]);
    let ids: Vec<&str> = listed
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, vec![a.as_str()]);

    let human = repo.human(&["run", "list", "--roadmap", "alpha"]);
    assert!(human.contains(&a), "{human}");
    assert!(!human.contains(&b) && !human.contains(&t), "{human}");

    let tasks = repo.json(&["run", "list", "--task", "fix-bug"]);
    assert_eq!(tasks.as_array().unwrap().len(), 1);
    assert_eq!(tasks[0]["id"], t.as_str());
}

#[test]
fn a_run_whose_roadmap_was_deleted_still_loads() {
    let repo = Repo::new();
    let id = repo.record(Session::Unset, &["--roadmap", "alpha"]);
    repo.ok(&["roadmap", "delete", "alpha", "--force", "--project", "test"]);

    assert_eq!(repo.show(&id)["roadmap"], "alpha");
    let listed = repo.json(&["run", "list", "--roadmap", "alpha"]);
    assert_eq!(listed.as_array().unwrap().len(), 1);
    assert_eq!(listed[0]["id"], id.as_str());
}

#[test]
fn a_path_escaping_run_id_is_reported_not_found_without_a_panic() {
    let repo = Repo::new();
    for args in [
        vec!["run", "show", "../x"],
        vec!["run", "unit-start", "../x", "--unit", "1"],
        vec!["run", "unit-end", "../x", "--outcome", "reviewed"],
        vec!["run", "close", "../x", "--stop-reason", "done"],
    ] {
        let mut full = args.clone();
        full.extend(["--project", "test"]);
        let out = repo.run_with(Session::Unset, &full);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(1), "rdm {full:?}: {stderr}");
        assert!(!stderr.contains("panicked"), "rdm {full:?}: {stderr}");
        assert!(
            stderr.contains("run not found: ../x") && stderr.contains("rdm run list"),
            "rdm {full:?}: {stderr}"
        );
    }
}

#[test]
fn a_path_escaping_unit_is_rejected_without_a_panic() {
    let repo = Repo::new();
    let roadmap_run = repo.record(Session::Unset, &["--roadmap", "alpha"]);
    let task_run = repo.record(Session::Unset, &["--task", "fix-bug"]);
    for (id, expected) in [
        (&roadmap_run, "phase not found"),
        (&task_run, "is not part of run"),
    ] {
        let args = [
            "run",
            "unit-start",
            id.as_str(),
            "--unit",
            "../x",
            "--project",
            "test",
        ];
        let out = repo.run_with(Session::Unset, &args);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(1), "rdm {args:?}: {stderr}");
        assert!(!stderr.contains("panicked"), "rdm {args:?}: {stderr}");
        assert!(
            stderr.to_lowercase().contains(expected),
            "rdm {args:?}: {stderr}"
        );
        assert!(repo.show(id)["units"].as_array().unwrap().is_empty());
    }
}

#[test]
fn close_rejects_an_empty_stop_reason() {
    let repo = Repo::new();
    let id = repo.record(Session::Unset, &["--roadmap", "alpha"]);
    for reason in ["", "   "] {
        let args = [
            "run",
            "close",
            id.as_str(),
            "--stop-reason",
            reason,
            "--project",
            "test",
        ];
        let out = repo.run_with(Session::Unset, &args);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(1), "rdm {args:?}: {stderr}");
        assert!(
            stderr.contains("stop reason cannot be empty") && stderr.contains("--stop-reason"),
            "rdm {args:?}: {stderr}"
        );
    }
    let run = repo.show(&id);
    assert_eq!(run["status"], "open");
    assert!(run.get("stop_reason").is_none(), "{run}");
}

#[test]
fn list_as_a_table_labels_open_runs_incomplete_and_show_takes_table() {
    let repo = Repo::new();
    let open = repo.record(Session::Unset, &["--roadmap", "alpha"]);
    let closed = repo.record(Session::Unset, &["--task", "fix-bug"]);
    repo.ok(&[
        "run",
        "close",
        &closed,
        "--stop-reason",
        "done",
        "--project",
        "test",
    ]);

    let table = repo.ok(&["run", "list", "--format", "table", "--project", "test"]);
    let header = table
        .lines()
        .find(|l| l.contains("Id"))
        .unwrap_or_else(|| panic!("no header row: {table}"));
    for column in ["Id", "Driver", "Target", "Status", "Started", "Units"] {
        assert!(header.contains(column), "missing {column}: {table}");
    }
    let row = |id: &str| {
        table
            .lines()
            .find(|l| l.contains(id))
            .unwrap_or_else(|| panic!("no row for {id}: {table}"))
            .to_string()
    };
    let open_row = row(&open);
    assert!(open_row.contains("open (incomplete)"), "{open_row}");
    let closed_row = row(&closed);
    assert!(closed_row.contains("closed"), "{closed_row}");
    assert!(!closed_row.contains("incomplete"), "{closed_row}");

    let out = repo.run_with(
        Session::Unset,
        &[
            "run",
            "show",
            &open,
            "--format",
            "table",
            "--project",
            "test",
        ],
    );
    // Every generated command takes all four formats.
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    assert!(String::from_utf8_lossy(&out.stdout).contains(&open));
}

#[test]
fn unit_errors_name_the_next_command() {
    let repo = Repo::new();
    let id = repo.record(Session::Unset, &["--roadmap", "alpha"]);
    let out = repo.run_with(
        Session::Unset,
        &[
            "run",
            "unit-end",
            &id,
            "--outcome",
            "reviewed",
            "--project",
            "test",
        ],
    );
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("rdm run unit-start"));

    repo.ok(&["run", "unit-start", &id, "--unit", "1", "--project", "test"]);
    let out = repo.run_with(
        Session::Unset,
        &["run", "unit-start", &id, "--unit", "2", "--project", "test"],
    );
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("rdm run unit-end"));
}

#[test]
fn every_run_mutation_is_staged_and_listed_by_status() {
    let repo = Repo::new();
    assert!(repo.status_lines().is_empty(), "seeded repo starts clean");

    let id = repo.record(Session::Unset, &["--roadmap", "alpha"]);
    let path = format!("projects/test/runs/{id}.md");
    assert_eq!(repo.status_lines(), vec![format!("added: {path}")]);
    repo.ok(&["commit", "-m", "record run"]);

    let steps: [&[&str]; 4] = [
        &["run", "unit-start", &id, "--unit", "1", "--project", "test"],
        &[
            "run",
            "round",
            &id,
            "--step",
            "implement",
            "--model",
            "opus",
            "--effort",
            "medium",
            "--round",
            "0",
            "--project",
            "test",
        ],
        &[
            "run",
            "unit-end",
            &id,
            "--outcome",
            "reviewed",
            "--project",
            "test",
        ],
        &[
            "run",
            "close",
            &id,
            "--stop-reason",
            "done",
            "--project",
            "test",
        ],
    ];
    for step in steps {
        repo.ok(step);
        assert_eq!(
            repo.status_lines(),
            vec![format!("modified: {path}")],
            "after {step:?}"
        );
        repo.ok(&["commit", "-m", "run step"]);
    }
}

/// What `run` names in `session_uuids`.
fn noted(run: &Value) -> Vec<&str> {
    let ids = run["session_uuids"].as_array();
    ids.into_iter()
        .flatten()
        .map(|id| id.as_str().unwrap())
        .collect()
}

#[test]
fn each_run_command_adds_the_sessions_of_the_variable() {
    let repo = Repo::new();
    let noting = |sessions: &str, args: &[&str]| {
        let out = repo.noting(sessions, args);
        assert!(out.status.success(), "rdm {args:?} failed: {out:?}");
        String::from_utf8(out.stdout).unwrap()
    };
    let record = ["run", "record", "--driver", "autopilot"];
    let record = [&record[..], &["--roadmap", "alpha"]].concat();
    let other = repo.record(Session::Unset, &["--roadmap", "alpha"]);
    repo.ok(&["commit", "-m", "another open run"]);

    let id = noting("main", &record).trim().to_string();
    assert_eq!(noted(&repo.show(&id)), ["main"]);
    let round = round_args(&id, "implement", "opus", "medium", "0");
    let steps: [(&str, &[&str]); 4] = [
        ("main,a", &["run", "unit-start", &id, "--unit", "1"]),
        ("main,a,b", &round),
        (
            "main,a,b,c",
            &["run", "unit-end", &id, "--outcome", "reviewed"],
        ),
        (
            "main,a,b,c,d",
            &["run", "close", &id, "--stop-reason", "done"],
        ),
    ];
    for (sessions, args) in steps {
        noting(sessions, args);
        let named = noted(&repo.show(&id)).join(",");
        assert_eq!(named, sessions, "after {args:?}");
    }
    let run = repo.show(&id);
    assert_eq!(run["status"], "closed");
    assert_eq!(run["units"][0]["rounds"][0]["step"], "implement");

    // Only the run that the commands named has them, and its file is all that
    // the session changed.
    assert!(repo.show(&other).get("session_uuids").is_none());
    assert_eq!(
        repo.status_lines(),
        [format!("added: projects/test/runs/{id}.md")]
    );

    let late = repo.noting("late", &["run", "unit-start", &id, "--unit", "2"]);
    assert!(!late.status.success());
    assert_eq!(repo.show(&id), run);
}

#[test]
fn sessions_of_the_variable_join_an_older_record() {
    let repo = Repo::new();
    let id = repo.record(Session::Set("old"), &["--roadmap", "alpha"]);
    repo.human(&["run", "unit-start", &id, "--unit", "1"]);
    let run = repo.show(&id);
    assert_eq!(run["session_uuid"], "old");
    assert!(run.get("session_uuids").is_none(), "{run}");

    let round = round_args(&id, "implement", "opus", "medium", "0");
    assert!(repo.noting("old,new", &round).status.success());
    let run = repo.show(&id);
    assert_eq!(run["session_uuid"], "old");
    assert_eq!(noted(&run), ["new"]);
    repo.human(&["run", "unit-end", &id, "--outcome", "reviewed"]);
    let run = repo.show(&id);
    assert_eq!(run["session_uuid"], "old");
    assert_eq!(noted(&run), ["new"]);

    // As when Claude Code was started from a command of pi.
    let recorded = repo
        .cmd(Session::Set("claude"))
        .env("RDM_RUN_SESSION_UUIDS", "pi-1,pi-2")
        .args(["run", "record", "--driver", "autopilot"])
        .args(["--roadmap", "alpha", "--project", "test"])
        .output()
        .unwrap();
    assert!(recorded.status.success(), "{recorded:?}");
    let run = repo.show(String::from_utf8(recorded.stdout).unwrap().trim());
    assert_eq!(run["session_uuid"], "claude");
    assert_eq!(noted(&run), ["pi-1", "pi-2"]);
}

#[test]
fn a_wrong_id_does_not_fail_the_command() {
    let repo = Repo::new();
    let record = ["run", "record", "--driver", "autopilot"];
    let record = [&record[..], &["--roadmap", "alpha"]].concat();
    for (sessions, named) in [("../x,,ok", &["../x", "ok"][..]), ("", &[])] {
        let out = repo.noting(sessions, &record);
        assert!(out.status.success(), "{sessions:?}: {out:?}");
        let id = String::from_utf8(out.stdout).unwrap();
        assert_eq!(noted(&repo.show(id.trim())), named, "{sessions:?}");
    }
}

/// The `rdm run round` arguments for one entry, without `--project`.
fn round_args<'a>(
    id: &'a str,
    step: &'a str,
    model: &'a str,
    effort: &'a str,
    round: &'a str,
) -> Vec<&'a str> {
    vec![
        "run", "round", id, "--step", step, "--model", model, "--effort", effort, "--round", round,
    ]
}

#[test]
fn round_entries_list_step_model_effort_and_round_in_json() {
    let repo = Repo::new();
    let id = repo.record(Session::Unset, &["--roadmap", "alpha"]);
    repo.ok(&["run", "unit-start", &id, "--unit", "1", "--project", "test"]);

    let recorded = repo.human(&round_args(&id, "implement", "opus", "medium", "0"));
    assert!(
        recorded.contains("Recorded implement round 0 (opus @ medium) on one (attempt 1)"),
        "{recorded}"
    );
    let mut rework = round_args(&id, "implement-rework", "fable", "high", "1");
    rework.extend(["--provider", "anthropic"]);
    repo.human(&rework);

    let run = repo.show(&id);
    assert_eq!(
        run["units"][0]["rounds"],
        serde_json::json!([
            {"step": "implement", "model": "opus", "effort": "medium", "round": 0},
            {
                "step": "implement-rework",
                "model": "fable",
                "effort": "high",
                "round": 1,
                "provider": "anthropic"
            },
        ])
    );

    let show = repo.human(&["run", "show", &id]);
    assert!(show.contains("round 0 implement: opus @ medium"), "{show}");
    assert!(
        show.contains("round 1 implement-rework: fable @ high (provider: anthropic)"),
        "{show}"
    );
}

#[test]
fn recording_a_round_without_an_open_unit_fails() {
    let repo = Repo::new();
    let id = repo.record(Session::Unset, &["--roadmap", "alpha"]);
    let mut args = round_args(&id, "implement", "opus", "medium", "0");
    args.extend(["--project", "test"]);

    let out = repo.run_with(Session::Unset, &args);
    assert!(!out.status.success(), "a fresh run has no open unit");
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("rdm run unit-start"),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );

    repo.ok(&["run", "unit-start", &id, "--unit", "1", "--project", "test"]);
    repo.ok(&[
        "run",
        "unit-end",
        &id,
        "--outcome",
        "reviewed",
        "--project",
        "test",
    ]);
    let out = repo.run_with(Session::Unset, &args);
    assert!(!out.status.success(), "the only unit has ended");

    repo.ok(&["run", "unit-start", &id, "--unit", "2", "--project", "test"]);
    repo.ok(&[
        "run",
        "close",
        &id,
        "--stop-reason",
        "done",
        "--project",
        "test",
    ]);
    let out = repo.run_with(Session::Unset, &args);
    assert!(!out.status.success(), "a closed run refuses round entries");
    assert!(
        repo.show(&id)["units"][1]["rounds"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn a_run_recorded_before_round_entries_still_loads_and_shows() {
    let repo = Repo::new();
    let id = "2026-09-24-1530-a1b2";
    let runs = repo.dir.path().join("projects/test/runs");
    std::fs::create_dir_all(&runs).unwrap();
    std::fs::write(
        runs.join(format!("{id}.md")),
        "---\n\
         id: 2026-09-24-1530-a1b2\n\
         project: test\n\
         driver: autopilot\n\
         roadmap: alpha\n\
         session_uuid: 0f3c9a1e-1111-4222-8333-444455556666\n\
         status: closed\n\
         started: 2026-09-24T15:30:12.345Z\n\
         ended: 2026-09-24T16:40:00.001Z\n\
         stop_reason: all phases reviewed\n\
         units:\n\
         - unit: phase-1-one\n  \
           attempt: 1\n  \
           started: 2026-09-24T15:31:00Z\n  \
           ended: 2026-09-24T15:58:10Z\n  \
           outcome: rework\n\
         - unit: phase-1-one\n  \
           attempt: 2\n  \
           started: 2026-09-24T15:59:02Z\n  \
           ended: 2026-09-24T16:20:44Z\n  \
           outcome: reviewed\n\
         ---\n",
    )
    .unwrap();

    let run = repo.show(id);
    let units = run["units"].as_array().unwrap();
    assert_eq!(units.len(), 2);
    for unit in units {
        assert_eq!(unit["rounds"], serde_json::json!([]));
    }
    assert_eq!(units[1]["outcome"], "reviewed");

    let show = repo.human(&["run", "show", id]);
    assert!(show.contains("phase-1-one (attempt 1)"), "{show}");
    assert!(show.contains("phase-1-one (attempt 2)"), "{show}");

    let list = repo.json(&["run", "list"]);
    assert!(
        list.as_array().unwrap().iter().any(|r| r["id"] == id),
        "{list}"
    );
}

#[test]
fn round_rejects_an_unknown_step_an_unknown_effort_and_an_empty_model() {
    let repo = Repo::new();
    let id = repo.record(Session::Unset, &["--roadmap", "alpha"]);
    repo.ok(&["run", "unit-start", &id, "--unit", "1", "--project", "test"]);
    let before = repo.show(&id);

    for (step, model, effort) in [
        ("implment", "opus", "medium"),
        ("implement", "opus", "extreme"),
        ("implement", "  ", "medium"),
    ] {
        let mut args = round_args(&id, step, model, effort, "0");
        args.extend(["--project", "test"]);
        let out = repo.run_with(Session::Unset, &args);
        assert!(
            !out.status.success(),
            "{step}/{model}/{effort} should be refused"
        );
    }
    assert_eq!(repo.show(&id), before, "the run file is unchanged");
}

/// A never-closed run with no session uuid and an open unit.
const OPEN_ID: &str = "2026-09-25-0900-c3d4";
const OPEN: &str = "---
id: 2026-09-25-0900-c3d4
project: test
driver: dispatch-phase
task: fix-bug
status: open
started: 2026-09-25T09:00:00Z
units:
- unit: fix-bug
  attempt: 1
  started: 2026-09-25T09:01:30.5Z
---
";

/// `run.round`'s input for a round of the open run on `step`.
fn round_input(step: &str) -> String {
    serde_json::json!({
        "project": "test",
        "id": OPEN_ID,
        "step": step,
        "model": "opus",
        "effort": "high",
        "round": 0
    })
    .to_string()
}

/// `run.round` refuses an unknown step as invalid input, before it writes
/// anything. It checks the step through the models extension's
/// `model.step`, so the host carries both.
#[test]
fn run_round_refuses_an_unknown_step_as_invalid_input() {
    let kinds = rdm_core::vocabulary::base_registry();
    let mut host = rdm_host::ExtensionHost::builder(kinds)
        .extension(Box::new(rdm_ext_runs::RunsExtension::new()))
        .extension(Box::new(rdm_ext_models::ModelsExtension::new()))
        .build();
    let run_path = format!("projects/test/runs/{OPEN_ID}.md");
    let mut store = rdm_kernel::store::MemoryStore::with_contents(vec![(run_path.as_str(), OPEN)]);
    let context = rdm_host::CallContext::new(None);

    let err = host
        .call(
            rdm_host::Ports::new(&mut store, &context),
            "run.round",
            serde_json::from_str(&round_input("bogus")).expect("round input is JSON"),
        )
        .unwrap_err();

    assert_eq!(err.class(), rdm_host::ErrorClass::InvalidInput, "{err}");
    let run = rdm_kernel::store::RelPath::new(&run_path).expect("run path");
    assert_eq!(
        rdm_kernel::store::Store::read(&store, &run).expect("run file"),
        OPEN
    );
}
