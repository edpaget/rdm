//! `min_rdm_version` in a plan repo's `rdm.toml`: an rdm older than the
//! declared minimum refuses every command on the repo, a satisfied minimum
//! behaves exactly like no key, and a repo without the key is unchanged.

#[path = "support/every_command.rs"]
mod every_command;

use std::collections::BTreeSet;

use assert_cmd::Command;
use predicates::prelude::*;
use tempfile::TempDir;

use every_command::{listed_subcommands, refusal_table, snapshot};

/// A seeded plan repo plus an isolated global config directory.
struct Fixture {
    root: TempDir,
    xdg: TempDir,
}

impl Fixture {
    fn rdm(&self) -> Command {
        let mut cmd = Command::cargo_bin("rdm").unwrap();
        cmd.env_remove("RDM_ROOT")
            .env_remove("RDM_PROJECT")
            .env_remove("RDM_FORMAT")
            .env("XDG_CONFIG_HOME", self.xdg.path())
            .env("XDG_DATA_HOME", self.xdg.path())
            .arg("--root")
            .arg(self.root.path());
        cmd
    }

    fn run_ok(&self, args: &[&str]) {
        self.rdm().args(args).assert().success();
    }

    fn rdm_toml(&self) -> std::path::PathBuf {
        self.root.path().join("rdm.toml")
    }

    /// Sets `rdm.toml`'s `min_rdm_version` to a raw TOML value, replacing
    /// the line rdm stamped when it wrote the seeded roadmap.
    fn set_min(&self, raw_value: &str) {
        let mut contents: String = std::fs::read_to_string(self.rdm_toml())
            .unwrap_or_default()
            .lines()
            .filter(|line| !line.starts_with("min_rdm_version"))
            .map(|line| format!("{line}\n"))
            .collect();
        contents.push_str(&format!("\nmin_rdm_version = {raw_value}\n"));
        std::fs::write(self.rdm_toml(), contents).unwrap();
    }
}

/// Initializes a plan repo with a project, a roadmap with a phase and a task,
/// all committed.
fn seeded() -> Fixture {
    let fx = Fixture {
        root: TempDir::new().unwrap(),
        xdg: TempDir::new().unwrap(),
    };
    fx.run_ok(&["init"]);
    fx.run_ok(&["project", "create", "p"]);
    fx.run_ok(&[
        "roadmap",
        "create",
        "r",
        "--title",
        "R",
        "--body",
        "Road.",
        "--no-edit",
        "--project",
        "p",
    ]);
    fx.run_ok(&[
        "phase",
        "create",
        "one",
        "--title",
        "One",
        "--number",
        "1",
        "--body",
        "Phase.",
        "--no-edit",
        "--roadmap",
        "r",
        "--project",
        "p",
    ]);
    fx.run_ok(&[
        "task",
        "create",
        "t",
        "--title",
        "T",
        "--body",
        "Task.",
        "--no-edit",
        "--project",
        "p",
    ]);
    fx.run_ok(&["commit", "-m", "seed"]);
    fx
}

#[test]
fn every_command_refuses_a_repo_requiring_newer_rdm() {
    let fx = seeded();
    fx.set_min("\"999.0.0\"");
    let other = TempDir::new().unwrap();
    let mut table = refusal_table(&other.path().join("clone"));
    // `rdm ext` refuses a repo too new for this rdm, unlike unmet required
    // extensions.
    table.push(("ext", vec!["ext".into(), "list".into()]));

    let covered: BTreeSet<String> = table.iter().map(|(c, _)| c.to_string()).collect();
    let missing: Vec<_> = listed_subcommands().difference(&covered).cloned().collect();
    assert!(missing.is_empty(), "subcommands with no row: {missing:?}");

    let before = snapshot(fx.root.path());
    for (_, args) in &table {
        fx.rdm()
            .args(args)
            .timeout(std::time::Duration::from_secs(30))
            .assert()
            .failure()
            .stderr(predicate::str::contains("999.0.0"));
    }
    assert_eq!(snapshot(fx.root.path()), before, "a refused command wrote");
    assert!(!other.path().join("clone").exists(), "bootstrap cloned");

    // Commands that never open a plan repo are exempt.
    fx.rdm().arg("--version").assert().success();
    // Bare `cost` needs no plan repo, but a generated command opens the
    // root it resolves, so a root requiring a newer rdm refuses it too,
    // even with a session to report.
    fx.rdm()
        .env(
            "CLAUDE_CODE_SESSION_ID",
            "00000000-0000-4000-8000-000000000000",
        )
        .arg("cost")
        .assert()
        .code(1)
        .stderr(predicate::str::contains("999.0.0"));
}

#[test]
fn malformed_min_rdm_version_refuses_commands() {
    let fx = seeded();
    fx.set_min("\"latest\"");
    let before = snapshot(fx.root.path());
    for args in [
        &["roadmap", "list", "--project", "p"][..],
        &[
            "task",
            "create",
            "new",
            "--title",
            "N",
            "--body",
            "B",
            "--no-edit",
            "--project",
            "p",
        ][..],
    ] {
        fx.rdm()
            .args(args)
            .assert()
            .failure()
            .stderr(predicate::str::contains(
                "invalid value 'latest' for 'min_rdm_version'",
            ));
    }
    assert_eq!(snapshot(fx.root.path()), before);
}

/// Runs the same mutating-and-reading sequence and returns each step's
/// `(success, stdout, stderr)`.
fn run_sequence(fx: &Fixture) -> Vec<(bool, String, String)> {
    let steps: [&[&str]; 6] = [
        &[
            "roadmap",
            "create",
            "r2",
            "--title",
            "R2",
            "--body",
            "B",
            "--no-edit",
            "--project",
            "p",
        ],
        &[
            "task",
            "create",
            "t2",
            "--title",
            "T2",
            "--body",
            "B",
            "--no-edit",
            "--project",
            "p",
        ],
        &[
            "task",
            "update",
            "t2",
            "--status",
            "done",
            "--no-edit",
            "--project",
            "p",
        ],
        &["roadmap", "list", "--format", "json", "--project", "p"],
        &[
            "task",
            "list",
            "--status",
            "all",
            "--format",
            "json",
            "--project",
            "p",
        ],
        &["task", "show", "t2", "--format", "json", "--project", "p"],
    ];
    steps
        .iter()
        .map(|args| {
            let out = fx.rdm().args(*args).output().unwrap();
            (
                out.status.success(),
                String::from_utf8(out.stdout).unwrap(),
                String::from_utf8(out.stderr).unwrap(),
            )
        })
        .collect()
}

#[test]
fn satisfied_minimum_behaves_as_without_key() {
    let baseline = seeded();
    let equal = seeded();
    equal.set_min(&format!("\"{}\"", env!("CARGO_PKG_VERSION")));
    let lower = seeded();
    lower.set_min("\"0.0.1\"");

    let expected = run_sequence(&baseline);
    assert!(expected.iter().all(|(ok, _, _)| *ok), "{expected:?}");
    for fx in [&equal, &lower] {
        let got = run_sequence(fx);
        for (g, e) in got.iter().zip(&expected) {
            assert_eq!((g.0, &g.1), (e.0, &e.1));
            assert!(!g.2.contains("warning"), "{}", g.2);
        }
    }
}

#[test]
fn config_set_preserves_min_rdm_version() {
    let fx = seeded();
    fx.set_min("\"0.0.1\"");
    fx.run_ok(&["config", "set", "default_format", "json"]);
    let contents = std::fs::read_to_string(fx.rdm_toml()).unwrap();
    assert!(
        contents.contains("min_rdm_version = \"0.0.1\""),
        "{contents}"
    );
    // `rdm config` honours the repo's default format, now `json`.
    fx.rdm()
        .args(["config", "get", "min_rdm_version"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"value\": \"0.0.1\""));
    fx.run_ok(&["config", "set", "min_rdm_version", "0.0.2"]);
    let contents = std::fs::read_to_string(fx.rdm_toml()).unwrap();
    assert!(
        contents.contains("min_rdm_version = \"0.0.2\""),
        "{contents}"
    );
    fx.rdm()
        .args(["config", "get", "min_rdm_version"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"value\": \"0.0.2\""));
    let before = std::fs::read(fx.rdm_toml()).unwrap();
    fx.rdm()
        .args(["config", "set", "min_rdm_version", "latest"])
        .assert()
        .failure()
        .stderr(predicate::str::contains(
            "invalid value 'latest' for 'min_rdm_version'",
        ));
    assert_eq!(std::fs::read(fx.rdm_toml()).unwrap(), before);
}

#[test]
fn config_set_min_rdm_version_newer_than_running_is_refused() {
    let fx = seeded();
    fx.set_min("\"0.0.1\"");
    let before = std::fs::read(fx.rdm_toml()).unwrap();
    fx.rdm()
        .args(["config", "set", "min_rdm_version", "999.0.0"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("999.0.0"))
        .stderr(predicate::str::contains("newer than this rdm"));
    assert_eq!(std::fs::read(fx.rdm_toml()).unwrap(), before);
    fx.run_ok(&["config", "get", "min_rdm_version"]);
    fx.run_ok(&["config", "set", "default_format", "json"]);
}
