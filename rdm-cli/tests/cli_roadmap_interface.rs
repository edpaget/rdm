//! What the generated `rdm roadmap` commands keep of their interface that
//! clap introspection cannot show: where the project comes from, which
//! command reads a piped body, `roadmap show --numbered`, and that every
//! command takes all four `--format` values.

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
    let err = refused(&dir, &["roadmap", "create", "a", "--no-edit"]);
    assert!(err.contains("project"), "{err}");

    rdm(&dir)
        .env("RDM_PROJECT", "other")
        .args(["roadmap", "create", "from-env", "--no-edit"])
        .assert()
        .success();
    fs::write(dir.path().join("rdm.toml"), "default_project = \"fbm\"\n").unwrap();
    ok(&dir, &["roadmap", "create", "from-config", "--no-edit"]);
    ok(
        &dir,
        &[
            "roadmap",
            "create",
            "from-flag",
            "--project",
            "other",
            "--no-edit",
        ],
    );

    let slugs = |project: &str| -> Vec<String> {
        json(&dir, &["roadmap", "list", "--project", project])
            .as_array()
            .unwrap()
            .iter()
            .map(|roadmap| roadmap["slug"].as_str().unwrap().to_string())
            .collect()
    };
    assert_eq!(slugs("fbm"), ["from-config"]);
    assert_eq!(slugs("other"), ["from-env", "from-flag"]);
    // RDM_PROJECT wins over default_project.
    let listed = rdm(&dir)
        .env("RDM_PROJECT", "other")
        .args(["roadmap", "list", "--format", "json"])
        .output()
        .unwrap();
    let listed: Value = serde_json::from_slice(&listed.stdout).unwrap();
    assert_eq!(listed.as_array().unwrap().len(), 2, "{listed}");
}

#[test]
fn create_reads_a_piped_body_and_update_never_does() {
    let dir = repo();
    rdm(&dir)
        .args(["roadmap", "create", "piped", "--project", "fbm"])
        .write_stdin("From the pipe.\n\n")
        .assert()
        .success();
    let shown = json(&dir, &["roadmap", "show", "piped", "--project", "fbm"]);
    assert_eq!(shown["body"], "From the pipe.\n");
    // `--body` is authoritative: stdin is not read.
    rdm(&dir)
        .args([
            "roadmap",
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
    let shown = json(&dir, &["roadmap", "show", "flagged", "--project", "fbm"]);
    assert_eq!(shown["body"], "From the flag.\n");

    // An update with a pipe open on stdin leaves the body alone.
    rdm(&dir)
        .args([
            "roadmap",
            "update",
            "piped",
            "--project",
            "fbm",
            "--priority",
            "high",
            "--no-edit",
        ])
        .write_stdin("stray bytes\n")
        .assert()
        .success();
    let shown = json(&dir, &["roadmap", "show", "piped", "--project", "fbm"]);
    assert_eq!(shown["body"], "From the pipe.\n");
    assert_eq!(shown["priority"], "high");
}

#[test]
fn numbered_prints_the_numbered_body_and_is_refused_with_json_or_table() {
    let dir = repo();
    ok(
        &dir,
        &[
            "roadmap",
            "create",
            "n",
            "--project",
            "fbm",
            "--body",
            "one\ntwo",
        ],
    );
    let numbered = &["roadmap", "show", "n", "--project", "fbm", "--numbered"];
    assert_eq!(ok(&dir, numbered), "     1\tone\n     2\ttwo\n");
    // With `--at`, the body as it was at that revision.
    ok(&dir, &["commit", "-m", "seed"]);
    let head = std::process::Command::new("git")
        .arg("-C")
        .arg(dir.path())
        .args(["rev-parse", "HEAD"])
        .env_remove("GIT_DIR")
        .env_remove("GIT_INDEX_FILE")
        .env_remove("GIT_WORK_TREE")
        .output()
        .unwrap();
    let seed = String::from_utf8(head.stdout).unwrap().trim().to_string();
    ok(
        &dir,
        &[
            "roadmap",
            "update",
            "n",
            "--project",
            "fbm",
            "--body",
            "changed",
        ],
    );
    assert_eq!(ok(&dir, numbered), "     1\tchanged\n");
    let mut at = numbered.to_vec();
    at.extend(["--at", &seed]);
    assert_eq!(ok(&dir, &at), "     1\tone\n     2\ttwo\n");
    for format in ["json", "table"] {
        let mut args = numbered.to_vec();
        args.extend(["--format", format]);
        let err = refused(&dir, &args);
        assert!(
            err.contains(&format!(
                "--numbered prints the plain numbered body and cannot be combined with --format {format}"
            )),
            "{err}"
        );
    }
    let mut args = numbered.to_vec();
    args.push("--no-body");
    let err = refused(&dir, &args);
    assert!(err.contains("cannot be used with"), "{err}");
}

#[test]
fn every_roadmap_command_takes_every_format() {
    let dir = repo();
    for slug in ["base", "source"] {
        ok(
            &dir,
            &["roadmap", "create", slug, "--project", "fbm", "--no-edit"],
        );
    }
    // One phase split off per format, and one that stays behind.
    for slug in ["one", "two", "three", "four", "stays"] {
        ok(
            &dir,
            &[
                "phase",
                "create",
                slug,
                "--title",
                slug,
                "--roadmap",
                "source",
                "--project",
                "fbm",
                "--no-edit",
            ],
        );
    }
    for format in ["human", "json", "table", "markdown"] {
        let made = format!("made-{format}");
        let split = format!("split-{format}");
        let phase = match format {
            "human" => "one",
            "json" => "two",
            "table" => "three",
            _ => "four",
        };
        let commands: Vec<Vec<&str>> = vec![
            vec!["roadmap", "create", &made, "--project", "fbm", "--no-edit"],
            vec!["roadmap", "show", &made, "--project", "fbm"],
            vec!["roadmap", "list", "--project", "fbm"],
            vec![
                "roadmap",
                "update",
                &made,
                "--priority",
                "high",
                "--project",
                "fbm",
            ],
            vec![
                "roadmap",
                "depend",
                &made,
                "--on",
                "base",
                "--project",
                "fbm",
            ],
            vec!["roadmap", "deps", "--project", "fbm"],
            vec![
                "roadmap",
                "undepend",
                &made,
                "--on",
                "base",
                "--project",
                "fbm",
            ],
            vec![
                "roadmap",
                "split",
                "source",
                "--phases",
                phase,
                "--into",
                &split,
                "--title",
                "Split",
                "--project",
                "fbm",
            ],
            vec!["roadmap", "archive", &split, "--force", "--project", "fbm"],
            vec!["roadmap", "unarchive", &split, "--project", "fbm"],
            vec!["roadmap", "delete", &split, "--force", "--project", "fbm"],
        ];
        for mut args in commands {
            args.extend(["--format", format]);
            let out = ok(&dir, &args);
            if format == "json" {
                serde_json::from_str::<Value>(&out)
                    .unwrap_or_else(|err| panic!("rdm {}: {err}\n{out}", args.join(" ")));
            }
        }
    }
}
