//! What the generated `rdm run …` and `rdm cost …` keep of their interface
//! that clap introspection cannot show: `run record` prints the bare id a
//! script captures, warns of a missing session uuid on stderr with its JSON
//! left bare, and takes its uuid from `--session-uuid` over
//! `CLAUDE_CODE_SESSION_ID`; `cost --workflow-run` is not refused for the
//! session that variable names; bare `cost` needs no plan repo; a stop
//! reason may start with `-`; the project resolves from `--project`,
//! `RDM_PROJECT` or `default_project`; and every command takes all four
//! `--format` values.

use std::path::{Path, PathBuf};

use assert_cmd::Command;
use serde_json::Value;
use tempfile::TempDir;

#[path = "common/sandbox.rs"]
mod sandbox;

const FORMATS: [&str; 4] = ["human", "json", "markdown", "table"];

/// A session in the checked-in transcript fixture, with Workflow run `wf_R1`.
const S1: &str = "11111111-2222-4333-8444-555555555555";

/// The checked-in Claude Code data directory `rdm cost` reads.
fn claude_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("rdm-cli has a parent directory")
        .join("tests/fixtures/cost-session/home/.claude")
}

/// `rdm` pointed at the transcript fixture, with state in `state`.
fn rdm(state: &Path) -> Command {
    let mut cmd = sandbox::rdm();
    cmd.env("RDM_SESSION", "cli-run-interface-test")
        .env("XDG_STATE_HOME", state)
        .env("CLAUDE_CONFIG_DIR", claude_dir());
    cmd
}

/// A plan repo with projects `demo` and `other`, each holding roadmap
/// `alpha` with phase 1 `one`.
struct Repo {
    dir: TempDir,
    state: TempDir,
}

impl Repo {
    fn new() -> Repo {
        let repo = Repo {
            dir: TempDir::new().unwrap(),
            state: TempDir::new().unwrap(),
        };
        repo.ok(&["init"]);
        for project in ["demo", "other"] {
            repo.ok(&["project", "create", project]);
            repo.ok(&[
                "roadmap",
                "create",
                "alpha",
                "--title",
                "Alpha",
                "--no-edit",
                "--project",
                project,
            ]);
            repo.ok(&[
                "phase",
                "create",
                "one",
                "--title",
                "One",
                "--number",
                "1",
                "--no-edit",
                "--roadmap",
                "alpha",
                "--project",
                project,
            ]);
        }
        repo.ok(&["commit", "-m", "seed"]);
        repo
    }

    fn cmd(&self) -> Command {
        let mut cmd = rdm(self.state.path());
        cmd.arg("--root").arg(self.dir.path());
        cmd
    }

    /// `rdm <args>`, asserting success: its stdout and stderr.
    fn run(&self, cmd: &mut Command, args: &[&str]) -> (String, String) {
        let out = cmd.args(args).output().unwrap();
        let stderr = String::from_utf8(out.stderr).unwrap();
        assert!(out.status.success(), "rdm {}: {stderr}", args.join(" "));
        (String::from_utf8(out.stdout).unwrap(), stderr)
    }

    fn ok(&self, args: &[&str]) -> String {
        self.run(&mut self.cmd(), args).0
    }

    /// A new run of `demo`'s roadmap `alpha` with session uuid `u1`: its id.
    fn record(&self) -> String {
        self.ok(&[
            "run",
            "record",
            "--driver",
            "autopilot",
            "--roadmap",
            "alpha",
            "--session-uuid",
            "u1",
            "--project",
            "demo",
        ])
        .trim()
        .to_string()
    }

    fn show(&self, id: &str, project: &str) -> Value {
        serde_json::from_str(&self.ok(&[
            "run",
            "show",
            id,
            "--project",
            project,
            "--format",
            "json",
        ]))
        .unwrap()
    }
}

#[test]
fn run_record_prints_the_bare_id_and_json_carries_it() {
    let repo = Repo::new();
    for format in ["human", "markdown"] {
        let printed = repo.ok(&[
            "run",
            "record",
            "--driver",
            "autopilot",
            "--roadmap",
            "alpha",
            "--session-uuid",
            "u1",
            "--project",
            "demo",
            "--format",
            format,
        ]);
        let id = printed.trim_end_matches('\n');
        assert!(
            !id.is_empty() && !id.contains(char::is_whitespace),
            "{format}: {printed:?}"
        );
        assert_eq!(repo.show(id, "demo")["id"], id);
    }
    let json: Value = serde_json::from_str(&repo.ok(&[
        "run",
        "record",
        "--driver",
        "dispatch-phase",
        "--roadmap",
        "alpha",
        "--session-uuid",
        "u1",
        "--project",
        "demo",
        "--format",
        "json",
    ]))
    .unwrap_or_else(|_| panic!("a bare run object"));
    assert!(json["id"].is_string(), "{json}");
}

#[test]
fn a_run_with_no_session_uuid_warns_on_stderr_and_leaves_its_json_bare() {
    let repo = Repo::new();
    let args = [
        "run",
        "record",
        "--driver",
        "autopilot",
        "--roadmap",
        "alpha",
        "--project",
        "demo",
        "--format",
        "json",
    ];
    let (stdout, stderr) = repo.run(&mut repo.cmd(), &args);
    assert!(stderr.contains("cannot be joined to spend"), "{stderr}");
    let run: Value = serde_json::from_str(&stdout).unwrap();
    assert!(run["id"].is_string(), "the run, not an envelope: {run}");
    assert!(run.get("warnings").is_none(), "{run}");
    assert!(run.get("session_uuid").is_none(), "{run}");
}

#[test]
fn the_session_uuid_flag_wins_over_the_variable() {
    let repo = Repo::new();
    let base = [
        "run",
        "record",
        "--driver",
        "autopilot",
        "--roadmap",
        "alpha",
        "--project",
        "demo",
    ];
    let mut cmd = repo.cmd();
    cmd.env("CLAUDE_CODE_SESSION_ID", "from-env");
    let flagged = repo.run(
        &mut cmd,
        &[&base[..], &["--session-uuid", "from-flag"]].concat(),
    );
    let id = flagged.0.trim();
    assert_eq!(repo.show(id, "demo")["session_uuid"], "from-flag");
    let mut cmd = repo.cmd();
    cmd.env("CLAUDE_CODE_SESSION_ID", "from-env");
    let (stdout, stderr) = repo.run(&mut cmd, &base);
    assert!(!stderr.contains("cannot be joined"), "{stderr}");
    assert_eq!(repo.show(stdout.trim(), "demo")["session_uuid"], "from-env");
}

#[test]
fn the_session_uuids_flag_wins_over_the_variable() {
    let repo = Repo::new();
    let id = repo.record();
    let mut cmd = repo.cmd();
    cmd.env("RDM_RUN_SESSION_UUIDS", "from-env");
    let start = ["run", "unit-start", &id, "--unit", "1"];
    let flags = ["--session-uuids", "one,two", "--project", "demo"];
    repo.run(&mut cmd, &[&start[..], &flags].concat());
    let run = repo.show(&id, "demo");
    assert_eq!(run["session_uuids"], serde_json::json!(["one", "two"]));
}

#[test]
fn a_run_with_noted_sessions_does_not_warn() {
    let repo = Repo::new();
    let mut cmd = repo.cmd();
    cmd.env("RDM_RUN_SESSION_UUIDS", "one");
    let record = ["run", "record", "--driver", "autopilot"];
    let target = ["--roadmap", "alpha", "--project", "demo"];
    let (_, stderr) = repo.run(&mut cmd, &[&record[..], &target].concat());
    assert!(!stderr.contains("cannot be joined"), "{stderr}");
}

#[test]
fn a_workflow_run_is_reported_inside_a_claude_code_session() {
    let state = TempDir::new().unwrap();
    let empty = TempDir::new().unwrap();
    let out = rdm(state.path())
        .current_dir(empty.path())
        .arg("--root")
        .arg(empty.path())
        .env("CLAUDE_CODE_SESSION_ID", S1)
        .args(["cost", "--workflow-run", "wf_R1", "--format", "json"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["scope"]["run_id"], "wf_R1");
}

#[test]
fn bare_cost_needs_no_plan_repo() {
    let state = TempDir::new().unwrap();
    let empty = TempDir::new().unwrap();
    for format in FORMATS {
        let out = rdm(state.path())
            .current_dir(empty.path())
            .arg("--root")
            .arg(empty.path())
            .args(["cost", "--session", S1, "--format", format])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(0), "{format}: {out:?}");
        assert!(!out.stdout.is_empty(), "{format}");
    }
    assert!(
        std::fs::read_dir(empty.path()).unwrap().next().is_none(),
        "bare cost wrote nothing"
    );
}

#[test]
fn a_stop_reason_may_start_with_a_dash() {
    let repo = Repo::new();
    let id = repo.record();
    repo.ok(&[
        "run",
        "close",
        &id,
        "--stop-reason",
        "-x",
        "--project",
        "demo",
    ]);
    assert_eq!(repo.show(&id, "demo")["stop_reason"], "-x");
}

#[test]
fn the_project_resolves_from_the_flag_the_variable_or_the_default() {
    let repo = Repo::new();
    let id = repo.record();
    // --project, then RDM_PROJECT, name a project other than the default.
    assert_eq!(repo.show(&id, "demo")["project"], "demo");
    let mut cmd = repo.cmd();
    cmd.env("RDM_PROJECT", "demo");
    let (stdout, _) = repo.run(&mut cmd, &["run", "show", &id, "--format", "json"]);
    assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap()["id"], id);
    // With neither, default_project names it.
    repo.ok(&["config", "set", "default_project", "demo"]);
    let listed: Value =
        serde_json::from_str(&repo.ok(&["run", "list", "--format", "json"])).unwrap();
    assert!(
        listed.as_array().unwrap().iter().any(|run| run["id"] == id),
        "{listed}"
    );
    // A run of another project is not found under this one.
    let out = repo
        .cmd()
        .args(["run", "show", &id, "--project", "other"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
}

#[test]
fn every_run_and_cost_command_takes_all_four_formats() {
    let repo = Repo::new();
    let id = repo.record();
    for format in FORMATS {
        let at = ["--project", "demo", "--format", format];
        for args in [
            &["run", "unit-start", &id, "--unit", "1"][..],
            &[
                "run",
                "round",
                &id,
                "--step",
                "implement",
                "--model",
                "opus",
                "--effort",
                "high",
                "--round",
                "0",
            ][..],
            &["run", "unit-end", &id, "--outcome", "reviewed"][..],
            &["run", "show", &id][..],
            &["run", "list"][..],
            &["run", "list", "--roadmap", "alpha"][..],
            &["cost", "report", "--roadmap", "alpha"][..],
        ] {
            let printed = repo.ok(&[args, &at[..]].concat());
            assert!(!printed.is_empty(), "{args:?} {format}");
        }
    }
    for format in FORMATS {
        let id = repo.record();
        repo.ok(&[
            "run",
            "close",
            &id,
            "--stop-reason",
            "done",
            "--status",
            "abandoned",
            "--project",
            "demo",
            "--format",
            format,
        ]);
        assert_eq!(repo.show(&id, "demo")["status"], "abandoned");
    }
}
