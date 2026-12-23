//! What the generated `rdm review` commands keep of their interface that
//! clap introspection cannot show: where the project comes from, that a
//! review's body is never read from stdin, and that a value starting with
//! `-` is one value.

use assert_cmd::Command;
use serde_json::Value;
use std::fs;
use tempfile::TempDir;

#[path = "common/sandbox.rs"]
mod sandbox;

fn rdm(dir: &TempDir) -> Command {
    let mut cmd = sandbox::rdm();
    // Run outside any checkout of the invoking repository.
    cmd.env("RDM_REVIEW_AUTHOR", "tester")
        .current_dir(dir.path())
        .arg("--root")
        .arg(dir.path());
    cmd
}

/// A committed plan repo with projects `fbm` and `other`, each with task
/// `t`, whose body is two list items.
fn repo() -> TempDir {
    let dir = TempDir::new().unwrap();
    rdm(&dir).arg("init").assert().success();
    for project in ["fbm", "other"] {
        rdm(&dir)
            .args(["project", "create", project])
            .assert()
            .success();
        rdm(&dir)
            .args([
                "task",
                "create",
                "t",
                "--project",
                project,
                // `task create --body` takes no value starting with `-`
                // unless it is joined to the flag.
                "--body=- first\n- second",
                "--no-edit",
            ])
            .assert()
            .success();
    }
    ok(&dir, &["commit", "-m", "seed"]);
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

/// Starts a review of task `t` in `fbm` with summary `body`: its id.
fn start(dir: &TempDir, body: &str) -> String {
    json(
        dir,
        &[
            "review",
            "start",
            "--on",
            "task/t",
            "--body",
            body,
            "--project",
            "fbm",
        ],
    )["id"]
        .as_str()
        .unwrap()
        .to_string()
}

fn show(dir: &TempDir, id: &str) -> Value {
    json(dir, &["review", "show", id, "--project", "fbm"])
}

#[test]
fn the_project_comes_from_the_flag_rdm_project_or_default_project() {
    let dir = repo();
    let start_on = |extra: &[&str]| {
        let mut args = vec!["review", "start", "--on", "task/t", "--body", "s"];
        args.extend(extra);
        args.iter()
            .map(|arg| (*arg).to_string())
            .collect::<Vec<_>>()
    };
    // No project anywhere: refused.
    let err = refused(&dir, &["review", "start", "--on", "task/t", "--body", "s"]);
    assert!(err.contains("project"), "{err}");

    rdm(&dir)
        .env("RDM_PROJECT", "other")
        .args(start_on(&[]))
        .assert()
        .success();
    fs::write(dir.path().join("rdm.toml"), "default_project = \"fbm\"\n").unwrap();
    rdm(&dir).args(start_on(&[])).assert().success();
    rdm(&dir)
        .args(start_on(&["--project", "other"]))
        .assert()
        .success();

    let count = |project: &str| {
        json(&dir, &["review", "list", "--project", project])
            .as_array()
            .unwrap()
            .len()
    };
    assert_eq!(count("fbm"), 1);
    assert_eq!(count("other"), 2);
    // RDM_PROJECT wins over default_project.
    let listed = rdm(&dir)
        .env("RDM_PROJECT", "other")
        .args(["review", "list", "--format", "json"])
        .output()
        .unwrap();
    let listed: Value = serde_json::from_slice(&listed.stdout).unwrap();
    assert_eq!(listed.as_array().unwrap().len(), 2, "{listed}");
}

#[test]
fn a_review_body_is_never_read_from_stdin() {
    let dir = repo();
    // `review start --no-edit` with a pipe open and no `--body`: no summary.
    let out = rdm(&dir)
        .args([
            "review",
            "start",
            "--on",
            "task/t",
            "--no-edit",
            "--project",
            "fbm",
            "--format",
            "json",
        ])
        .write_stdin("from the pipe\n")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let started: Value = serde_json::from_slice(&out.stdout).unwrap();
    let id = started["id"].as_str().unwrap().to_string();
    assert_eq!(show(&dir, &id)["body"], "");

    // `review comment` has no body without `--body`: refused, and the pipe
    // never becomes one.
    rdm(&dir)
        .args(["review", "comment", &id, "--no-edit", "--project", "fbm"])
        .write_stdin("from the pipe\n")
        .assert()
        .failure();
    assert_eq!(show(&dir, &id)["comments"].as_array().unwrap().len(), 0);

    // `review submit` keeps the summary it has.
    ok(
        &dir,
        &["review", "comment", &id, "--body", "c", "--project", "fbm"],
    );
    rdm(&dir)
        .args([
            "review",
            "submit",
            &id,
            "--verdict",
            "comment",
            "--no-edit",
            "--project",
            "fbm",
        ])
        .write_stdin("from the pipe\n")
        .assert()
        .success();
    let shown = show(&dir, &id);
    assert_eq!(shown["state"], "submitted");
    assert_eq!(shown["body"], "");
}

#[test]
fn a_value_starting_with_a_hyphen_is_one_value() {
    let dir = repo();
    let id = start(&dir, "- a list");
    assert!(
        show(&dir, &id)["body"]
            .as_str()
            .unwrap()
            .starts_with("- a list"),
        "{}",
        show(&dir, &id)
    );
    ok(
        &dir,
        &[
            "review",
            "comment",
            &id,
            "--quote",
            "- second",
            "--body",
            "- why",
            "--project",
            "fbm",
        ],
    );
    ok(
        &dir,
        &[
            "review",
            "submit",
            &id,
            "--verdict",
            "request-changes",
            "--body",
            "- summary",
            "--project",
            "fbm",
        ],
    );
    ok(
        &dir,
        &[
            "review",
            "update",
            &id,
            "--comment",
            "1",
            "--status",
            "addressed",
            "--reply",
            "-done",
            "--project",
            "fbm",
        ],
    );
    let shown = show(&dir, &id);
    let comment = &shown["comments"][0];
    assert_eq!(comment["anchor"]["quote"], "- second", "{shown}");
    assert_eq!(comment["body"], "- why");
    assert_eq!(comment["reply"], "-done");
    assert!(shown["body"].as_str().unwrap().starts_with("- summary"));
}
