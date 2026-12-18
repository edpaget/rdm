//! What the generated `rdm task` commands keep of their interface that clap
//! introspection cannot show: where the project comes from, which command
//! reads a piped body, the adapter's own flags (`--numbered`,
//! `--override-gate`, the ignored ones), and that every command takes all
//! four `--format` values.

use assert_cmd::Command;
use serde_json::Value;
use std::fs;
use tempfile::TempDir;

fn rdm(dir: &TempDir) -> Command {
    let mut cmd = Command::cargo_bin("rdm").unwrap();
    // Isolate from host global config (e.g. default_format = "json").
    cmd.env("XDG_CONFIG_HOME", "/dev/null/nonexistent")
        .env_remove("RDM_PROJECT")
        .env_remove("RDM_FORMAT")
        .env("RDM_REVIEW_AUTHOR", "tester")
        .arg("--root")
        .arg(dir.path());
    cmd
}

/// A plan repo with projects `fbm` and `other`.
fn repo() -> TempDir {
    let dir = TempDir::new().unwrap();
    rdm(&dir).arg("init").assert().success();
    for project in ["fbm", "other"] {
        rdm(&dir)
            .args(["project", "create", project])
            .assert()
            .success();
    }
    dir
}

/// `rdm <args>`, asserting success: its stdout.
fn ok(dir: &TempDir, args: &[&str]) -> String {
    let out = rdm(dir).args(args).output().unwrap();
    assert!(
        out.status.success(),
        "rdm {}: {}",
        args.join(" "),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

/// `rdm <args>`, asserting failure: its stderr.
fn refused(dir: &TempDir, args: &[&str]) -> String {
    let out = rdm(dir).args(args).output().unwrap();
    assert!(!out.status.success(), "rdm {} succeeded", args.join(" "));
    String::from_utf8(out.stderr).unwrap()
}

fn json(dir: &TempDir, args: &[&str]) -> Value {
    let mut args = args.to_vec();
    args.extend(["--format", "json"]);
    serde_json::from_str(&ok(dir, &args)).unwrap()
}

#[test]
fn the_project_comes_from_the_flag_rdm_project_or_default_project() {
    let dir = repo();
    // No project anywhere: refused.
    let err = refused(&dir, &["task", "create", "a", "--no-edit"]);
    assert!(err.contains("project"), "{err}");

    rdm(&dir)
        .env("RDM_PROJECT", "other")
        .args(["task", "create", "from-env", "--no-edit"])
        .assert()
        .success();
    fs::write(dir.path().join("rdm.toml"), "default_project = \"fbm\"\n").unwrap();
    ok(&dir, &["task", "create", "from-config", "--no-edit"]);
    ok(
        &dir,
        &[
            "task",
            "create",
            "from-flag",
            "--project",
            "other",
            "--no-edit",
        ],
    );

    let slugs = |project: &str| -> Vec<String> {
        json(&dir, &["task", "list", "--project", project])
            .as_array()
            .unwrap()
            .iter()
            .map(|task| task["slug"].as_str().unwrap().to_string())
            .collect()
    };
    assert_eq!(slugs("fbm"), ["from-config"]);
    assert_eq!(slugs("other"), ["from-env", "from-flag"]);
    // RDM_PROJECT wins over default_project.
    let listed = rdm(&dir)
        .env("RDM_PROJECT", "other")
        .args(["task", "list", "--format", "json"])
        .output()
        .unwrap();
    let listed: Value = serde_json::from_slice(&listed.stdout).unwrap();
    assert_eq!(listed.as_array().unwrap().len(), 2, "{listed}");
}

#[test]
fn create_reads_a_piped_body_and_update_never_does() {
    let dir = repo();
    rdm(&dir)
        .args(["task", "create", "piped", "--project", "fbm"])
        .write_stdin("From the pipe.\n\n")
        .assert()
        .success();
    let shown = json(&dir, &["task", "show", "piped", "--project", "fbm"]);
    assert_eq!(shown["body"], "From the pipe.\n");
    // `--body` is authoritative: stdin is not read.
    rdm(&dir)
        .args([
            "task",
            "create",
            "flagged",
            "--project",
            "fbm",
            "--body",
            "From the flag.",
        ])
        .write_stdin("ignored\n")
        .assert()
        .success();
    let shown = json(&dir, &["task", "show", "flagged", "--project", "fbm"]);
    assert_eq!(shown["body"], "From the flag.\n");

    // An update with a pipe open on stdin leaves the body alone.
    rdm(&dir)
        .args([
            "task",
            "update",
            "piped",
            "--project",
            "fbm",
            "--status",
            "in-progress",
            "--no-edit",
        ])
        .write_stdin("stray bytes\n")
        .assert()
        .success();
    let shown = json(&dir, &["task", "show", "piped", "--project", "fbm"]);
    assert_eq!(shown["body"], "From the pipe.\n");
    assert_eq!(shown["status"], "in-progress");
}

#[test]
fn numbered_prints_the_numbered_body_and_is_refused_with_json_or_table() {
    let dir = repo();
    ok(
        &dir,
        &[
            "task",
            "create",
            "n",
            "--project",
            "fbm",
            "--body",
            "one\ntwo",
            "--no-plan-review",
        ],
    );
    assert_eq!(
        ok(
            &dir,
            &["task", "show", "n", "--project", "fbm", "--numbered"]
        ),
        "     1\tone\n     2\ttwo\n"
    );
    for format in ["json", "table"] {
        let err = refused(
            &dir,
            &[
                "task",
                "show",
                "n",
                "--project",
                "fbm",
                "--numbered",
                "--format",
                format,
            ],
        );
        assert!(
            err.contains(&format!("--numbered prints the plain numbered body and cannot be combined with --format {format}")),
            "{err}"
        );
    }
    let err = refused(
        &dir,
        &[
            "task",
            "show",
            "n",
            "--project",
            "fbm",
            "--numbered",
            "--no-body",
        ],
    );
    assert!(err.contains("cannot be used with"), "{err}");
}

#[test]
fn override_gate_reaches_the_gate_and_needs_status_reviewed() {
    let dir = repo();
    ok(
        &dir,
        &["task", "create", "g", "--project", "fbm", "--no-edit"],
    );
    let err = refused(
        &dir,
        &[
            "task",
            "update",
            "g",
            "--project",
            "fbm",
            "--override-gate",
            "why",
        ],
    );
    assert!(
        err.contains("can only be used with status reviewed"),
        "{err}"
    );

    let out = rdm(&dir)
        .env("RDM_GATES_REVIEWED", "true")
        .args([
            "task",
            "update",
            "g",
            "--project",
            "fbm",
            "--status",
            "reviewed",
            "--override-gate",
            "reviewed by hand",
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let shown = json(&dir, &["task", "show", "g", "--project", "fbm"]);
    assert_eq!(shown["status"], "reviewed");
    assert_eq!(shown["gate_override"]["reason"], "reviewed by hand");
    assert_eq!(shown["gate_override"]["actor"], "tester");
}

#[test]
fn every_task_command_takes_every_format() {
    let dir = repo();
    ok(
        &dir,
        &["task", "create", "f", "--project", "fbm", "--no-edit"],
    );
    ok(
        &dir,
        &["task", "create", "dup", "--project", "fbm", "--no-edit"],
    );
    for format in ["human", "json", "table", "markdown"] {
        let commands: [Vec<&str>; 6] = [
            vec!["task", "list", "--project", "fbm"],
            vec!["task", "show", "f", "--project", "fbm"],
            vec!["task", "history", "f", "--project", "fbm"],
            vec![
                "task",
                "update",
                "f",
                "--project",
                "fbm",
                "--priority",
                "high",
            ],
            vec!["task", "merge", "f", "--from", "dup", "--project", "fbm"],
            vec![
                "task",
                "create",
                "made-in-each",
                "--project",
                "fbm",
                "--no-edit",
            ],
        ];
        for mut args in commands {
            if args[1] == "create" {
                args[2] = match format {
                    "human" => "made-human",
                    "json" => "made-json",
                    "table" => "made-table",
                    _ => "made-markdown",
                };
            }
            args.extend(["--format", format]);
            let out = ok(&dir, &args);
            if format == "json" {
                serde_json::from_str::<Value>(&out)
                    .unwrap_or_else(|err| panic!("rdm {}: {err}\n{out}", args.join(" ")));
            }
        }
    }
}
