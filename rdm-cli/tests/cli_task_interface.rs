//! What the generated `rdm task` commands keep of their interface that clap
//! introspection cannot show: where the project comes from, which command
//! reads a piped body, the adapter's own `--override-gate`, and what
//! `--fingerprint` creates, finds and reports.

use assert_cmd::Command;
use serde_json::Value;
use std::fs;
use tempfile::TempDir;

#[path = "common/sandbox.rs"]
mod sandbox;

fn rdm(dir: &TempDir) -> Command {
    let mut cmd = sandbox::rdm();
    cmd.env("RDM_REVIEW_AUTHOR", "tester")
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

/// `rdm task create <slug> --project fbm --no-edit` with a `--fingerprint`
/// for each of `fingerprints`, asserting success: its stdout and stderr.
fn file(dir: &TempDir, slug: &str, fingerprints: &[&str]) -> (String, String) {
    let mut args = vec!["task", "create", slug, "--project", "fbm", "--no-edit"];
    for fingerprint in fingerprints {
        args.extend(["--fingerprint", fingerprint]);
    }
    let out = rdm(dir).args(&args).output().unwrap();
    let text = |bytes: Vec<u8>| String::from_utf8(bytes).unwrap();
    let (stdout, stderr) = (text(out.stdout), text(out.stderr));
    assert!(out.status.success(), "rdm {}: {stderr}", args.join(" "));
    (stdout, stderr)
}

/// The slugs of every task of project `fbm`, whatever its status.
fn every_slug(dir: &TempDir) -> Vec<String> {
    json(
        dir,
        &["task", "list", "--status", "all", "--project", "fbm"],
    )
    .as_array()
    .unwrap()
    .iter()
    .map(|task| task["slug"].as_str().unwrap().to_string())
    .collect()
}

const COMMIT: &str = "RULE-1:src/store.rs:Store::commit";
const GET: &str = "RULE-1:src/map.rs:Map<K, V>::get";
const FMT: &str = "RULE-1:src/store.rs:Store::fmt";

#[test]
fn a_created_task_carries_every_given_fingerprint() {
    let dir = repo();
    let (stdout, stderr) = file(&dir, "store-io", &[COMMIT, GET]);
    assert!(stdout.contains("Created task 'store-io'"), "{stdout}");
    assert!(stderr.contains("staged in this session"), "{stderr}");

    let show = ["task", "show", "store-io", "--project", "fbm"];
    let shown = ok(&dir, &show);
    for fingerprint in [COMMIT, GET] {
        let row = format!("Fingerprint: {fingerprint}");
        assert!(shown.lines().any(|line| line == row), "{shown}");
    }
    let expected = serde_json::json!([COMMIT, GET]);
    assert_eq!(json(&dir, &show)["fingerprints"], expected);
    let listed = json(&dir, &["task", "list", "--project", "fbm"]);
    assert_eq!(listed[0]["fingerprints"], expected, "{listed}");
}

#[test]
fn a_known_fingerprint_creates_no_task() {
    let dir = repo();
    file(&dir, "store-io", &[COMMIT, GET]);

    let (stdout, stderr) = file(&dir, "again", &[COMMIT, FMT]);
    for line in [
        format!("store-io (open): {COMMIT}"),
        format!("Known: {COMMIT}"),
        format!("Unknown: {FMT}"),
    ] {
        assert!(stdout.lines().any(|l| l == line), "{line}\n{stdout}");
    }
    assert_eq!(stderr, "", "nothing was staged");
    assert_eq!(every_slug(&dir), ["store-io"]);
}

#[test]
fn a_dismissed_deviation_is_not_filed_again() {
    let dir = repo();
    file(&dir, "store-io", &[COMMIT]);
    ok(
        &dir,
        &[
            "task",
            "update",
            "store-io",
            "--status",
            "wont-fix",
            "--reason",
            "accepted",
            "--no-edit",
            "--project",
            "fbm",
        ],
    );
    let (stdout, _) = file(&dir, "again", &[COMMIT]);
    assert!(
        stdout.contains(&format!("\nstore-io (wont-fix): {COMMIT}\n")),
        "{stdout}"
    );
    assert_eq!(every_slug(&dir), ["store-io"]);
}

#[test]
fn a_deviation_that_came_back_is_filed_once_more() {
    let dir = repo();
    file(&dir, "store-io", &[COMMIT]);
    ok(
        &dir,
        &[
            "task",
            "update",
            "store-io",
            "--status",
            "done",
            "--no-edit",
            "--project",
            "fbm",
        ],
    );
    let (stdout, _) = file(&dir, "store-io-2", &[COMMIT]);
    assert!(stdout.contains("Created task 'store-io-2'"), "{stdout}");
    assert!(
        stdout.contains(&format!("\nstore-io (done): {COMMIT}\n")),
        "{stdout}"
    );

    let (stdout, _) = file(&dir, "store-io-3", &[COMMIT]);
    assert!(
        stdout.contains(&format!("\nstore-io-2 (open): {COMMIT}\n")),
        "{stdout}"
    );
    assert!(!stdout.contains("store-io ("), "{stdout}");
    assert_eq!(every_slug(&dir), ["store-io", "store-io-2"]);
}
