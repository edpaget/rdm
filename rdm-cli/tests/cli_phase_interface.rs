//! What the generated `rdm phase` commands keep of their interface that
//! clap introspection cannot show: where the project comes from, which
//! command reads a piped body, and the adapter's own `--override-gate`.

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

/// A plan repo with projects `fbm` and `other`, each holding roadmap `r`.
fn repo() -> TempDir {
    let dir = TempDir::new().unwrap();
    rdm(&dir).arg("init").assert().success();
    for project in ["fbm", "other"] {
        rdm(&dir)
            .args(["project", "create", project])
            .assert()
            .success();
        rdm(&dir)
            .args(["roadmap", "create", "r", "--project", project, "--no-edit"])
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

/// Creates phase `slug` of roadmap `r` in project `fbm`, with no body.
fn phase(dir: &TempDir, slug: &str) {
    ok(
        dir,
        &[
            "phase",
            "create",
            slug,
            "--roadmap",
            "r",
            "--project",
            "fbm",
            "--no-edit",
        ],
    );
}

/// The stems `phase list` prints for roadmap `r`, in order.
fn stems(listed: &Value) -> Vec<String> {
    listed
        .as_array()
        .unwrap()
        .iter()
        .map(|phase| phase["stem"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn the_project_comes_from_the_flag_rdm_project_or_default_project() {
    let dir = repo();
    // No project anywhere: refused.
    let err = refused(&dir, &["phase", "list", "--roadmap", "r"]);
    assert!(err.contains("project"), "{err}");

    rdm(&dir)
        .env("RDM_PROJECT", "other")
        .args(["phase", "create", "from-env", "--roadmap", "r", "--no-edit"])
        .assert()
        .success();
    fs::write(dir.path().join("rdm.toml"), "default_project = \"fbm\"\n").unwrap();
    ok(
        &dir,
        &[
            "phase",
            "create",
            "from-config",
            "--roadmap",
            "r",
            "--no-edit",
        ],
    );
    assert_eq!(
        stems(&json(&dir, &["phase", "list", "--roadmap", "r"])),
        ["from-config"]
    );
    assert_eq!(
        stems(&json(
            &dir,
            &["phase", "list", "--roadmap", "r", "--project", "other"]
        )),
        ["from-env"]
    );
    // RDM_PROJECT wins over default_project.
    let listed = rdm(&dir)
        .env("RDM_PROJECT", "other")
        .args(["phase", "list", "--roadmap", "r", "--format", "json"])
        .output()
        .unwrap();
    let listed: Value = serde_json::from_slice(&listed.stdout).unwrap();
    assert_eq!(stems(&listed), ["from-env"]);
}

#[test]
fn create_and_split_read_a_piped_body_and_update_never_does() {
    let dir = repo();
    rdm(&dir)
        .args([
            "phase",
            "create",
            "piped",
            "--roadmap",
            "r",
            "--project",
            "fbm",
        ])
        .write_stdin("From the pipe.\n\n")
        .assert()
        .success();
    let show = |stem: &str| {
        json(
            &dir,
            &["phase", "show", stem, "--roadmap", "r", "--project", "fbm"],
        )
    };
    assert_eq!(show("piped")["body"], "From the pipe.\n");
    // `--body` is authoritative: stdin is not read.
    rdm(&dir)
        .args([
            "phase",
            "create",
            "flagged",
            "--roadmap",
            "r",
            "--project",
            "fbm",
            "--body",
            "From the flag.",
        ])
        .write_stdin("ignored\n")
        .assert()
        .success();
    assert_eq!(show("flagged")["body"], "From the flag.\n");

    rdm(&dir)
        .args([
            "phase",
            "split",
            "piped",
            "--slug",
            "split-off",
            "--title",
            "Split off",
            "--roadmap",
            "r",
            "--project",
            "fbm",
        ])
        .write_stdin("Split from the pipe.\n")
        .assert()
        .success();
    assert_eq!(show("split-off")["body"], "Split from the pipe.\n");
    assert_eq!(show("piped")["body"], "From the pipe.\n");

    // An update with a pipe open on stdin leaves the body alone.
    rdm(&dir)
        .args([
            "phase",
            "update",
            "piped",
            "--roadmap",
            "r",
            "--project",
            "fbm",
            "--status",
            "in-progress",
            "--no-edit",
        ])
        .write_stdin("stray bytes\n")
        .assert()
        .success();
    let shown = show("piped");
    assert_eq!(shown["body"], "From the pipe.\n");
    assert_eq!(shown["status"], "in-progress");
}

#[test]
fn override_gate_reaches_the_gate_and_needs_status_reviewed() {
    let dir = repo();
    phase(&dir, "g");
    fn update<'a>(extra: &[&'a str]) -> Vec<&'a str> {
        let mut args = vec!["phase", "update", "g", "--roadmap", "r", "--project", "fbm"];
        args.extend(extra);
        args
    }
    let err = refused(&dir, &update(&["--override-gate", "why"]));
    assert!(
        err.contains("can only be used with status reviewed"),
        "{err}"
    );

    // With the gate enabled, `--status reviewed` reaches the gate, which
    // refuses a phase no approved plan implements.
    let out = rdm(&dir)
        .env("RDM_GATES_REVIEWED", "true")
        .args(update(&["--status", "reviewed"]))
        .output()
        .unwrap();
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("no approved implementation plan implements it"),
        "{err}"
    );

    // `--override-gate` waives that check, and the override is recorded.
    let out = rdm(&dir)
        .env("RDM_GATES_REVIEWED", "true")
        .args(update(&[
            "--status",
            "reviewed",
            "--override-gate",
            "reviewed by hand",
        ]))
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let shown = json(
        &dir,
        &["phase", "show", "g", "--roadmap", "r", "--project", "fbm"],
    );
    assert_eq!(shown["status"], "reviewed");
    assert_eq!(shown["gate_override"]["reason"], "reviewed by hand");
    assert_eq!(shown["gate_override"]["actor"], "tester");
}
