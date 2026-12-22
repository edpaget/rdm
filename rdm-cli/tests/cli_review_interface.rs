//! What the generated `rdm review` commands keep of their interface that
//! clap introspection cannot show: where the project comes from, that a
//! review's body is never read from stdin, that a value starting with `-`
//! is one value, how a refused anchor stored whole-document is reported,
//! `review source`'s identity pin, and that every command takes all four
//! `--format` values.

use assert_cmd::Command;
use serde_json::Value;
use std::fs;
use std::path::Path;
use tempfile::TempDir;

#[path = "git_test_support.rs"]
mod git_test_support;
use git_test_support::git;

fn rdm(dir: &TempDir) -> Command {
    let mut cmd = Command::cargo_bin("rdm").unwrap();
    // Isolate from host global config (e.g. default_format = "json"), and
    // run outside any checkout of the invoking repository.
    cmd.env("XDG_CONFIG_HOME", "/dev/null/nonexistent")
        .env("RDM_REVIEW_AUTHOR", "tester")
        .env_remove("RDM_PROJECT")
        .env_remove("RDM_FORMAT")
        .env_remove("RDM_ROOT")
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

#[test]
fn a_refused_anchor_stored_whole_document_is_reported() {
    let dir = repo();
    let id = start(&dir, "s");
    let comment = |format: &str| {
        rdm(&dir)
            .args([
                "review",
                "comment",
                &id,
                "--line",
                "99",
                "--on-anchor-failure",
                "whole-document",
                "--body",
                "b",
                "--project",
                "fbm",
                "--format",
                format,
            ])
            .output()
            .unwrap()
    };
    // `--format json`: the stored comment, in the document that carries the
    // refusal as a warning.
    let out = comment("json");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let printed: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(printed["output"]["anchored"], false, "{printed}");
    assert_eq!(printed["output"]["anchor_state"], "line-out-of-range");
    assert_eq!(printed["warnings"][0]["code"], "reviews.anchor-refused");

    // Human: the sentence and the stored anchor state, the refusal on stderr.
    let out = comment("human");
    assert!(out.status.success());
    let stdout = String::from_utf8(out.stdout).unwrap();
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert!(stdout.contains("Added comment 2 to review"), "{stdout}");
    assert!(
        stdout.contains("Anchor state: line-out-of-range"),
        "{stdout}"
    );
    assert!(
        stderr.contains("warning: anchor refused (") && stderr.contains("stored whole-document"),
        "{stderr}"
    );

    // Refused without the fall-back.
    let err = refused(
        &dir,
        &[
            "review",
            "comment",
            &id,
            "--line",
            "99",
            "--body",
            "b",
            "--project",
            "fbm",
        ],
    );
    assert!(!err.is_empty());
}

/// A source repo nested one level inside its `TempDir`, so a worktree
/// `rdm worktree add` places beside it stays inside the `TempDir` too.
fn source_repo() -> (TempDir, std::path::PathBuf) {
    let dir = TempDir::new().unwrap();
    let root = dir.path().join("repo");
    fs::create_dir_all(root.join("src")).unwrap();
    git(&root, &["init", "-b", "main"]);
    fs::write(root.join("src/lib.rs"), "fn one() {}\n").unwrap();
    git(&root, &["add", "."]);
    git(&root, &["commit", "-m", "base"]);
    (dir, root)
}

/// Points project `fbm` at `repo` as its source, in its `project.md`.
fn set_project_source(plan: &Path, repo: &Path) {
    let path = plan.join("projects").join("fbm").join("project.md");
    let content = fs::read_to_string(&path).unwrap();
    let rest = content.strip_prefix("---\n").expect("frontmatter open");
    let end = rest.find("\n---").expect("frontmatter close");
    let (frontmatter, tail) = rest.split_at(end);
    fs::write(
        &path,
        format!(
            "---\n{frontmatter}\nsource:\n  repo: \"{}\"{tail}",
            repo.display()
        ),
    )
    .unwrap();
}

#[test]
fn review_source_pins_the_identity_and_refuses_a_moved_head_without_no_code() {
    let dir = repo();
    let (_source, src) = source_repo();
    set_project_source(dir.path(), &src);
    let in_src = |args: &[&str]| rdm(&dir).current_dir(&src).args(args).output().unwrap();
    let out = in_src(&["worktree", "add", "task/t", "--project", "fbm"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let worktree = String::from_utf8(out.stdout).unwrap().trim().to_string();
    let head = String::from_utf8(git(Path::new(&worktree), &["rev-parse", "HEAD"]).stdout)
        .unwrap()
        .trim()
        .to_string();

    let source = |extra: &[&str]| {
        let mut args = vec![
            "review",
            "source",
            "--on",
            "task/t",
            "--project",
            "fbm",
            "--format",
            "json",
        ];
        args.extend(extra);
        in_src(&args)
    };
    let out = source(&["--no-code"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let identity: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(identity["head"], head.as_str(), "{identity}");
    assert_eq!(identity["noCode"], true);
    assert!(identity["item"].as_str().unwrap().contains("task/t"));
    assert!(identity.get("headMovedFrom").is_none(), "{identity}");

    // A head other than the expected one: reported under `--no-code`,
    // refused without it.
    let other = "0".repeat(40);
    let out = source(&["--no-code", "--expected-head", &other]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let identity: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(identity["headMovedFrom"], other.as_str(), "{identity}");
    assert!(!source(&["--expected-head", &other]).status.success());

    // Text formats print the identity's fields.
    let out = in_src(&[
        "review",
        "source",
        "--on",
        "task/t",
        "--project",
        "fbm",
        "--no-code",
    ]);
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.contains(&format!("Head: {head}")), "{text}");
}

#[test]
fn every_review_command_takes_every_format() {
    let dir = repo();
    for format in ["human", "json", "table", "markdown"] {
        let with_format = |args: &[&str]| {
            let mut args = args.to_vec();
            args.extend(["--format", format, "--project", "fbm"]);
            let out = ok(&dir, &args);
            if format == "json" {
                serde_json::from_str::<Value>(&out)
                    .unwrap_or_else(|err| panic!("rdm {}: {err}\n{out}", args.join(" ")));
            }
        };
        with_format(&["review", "start", "--on", "task/t", "--body", "s"]);
        let id = start(&dir, "s");
        let id = id.as_str();
        let commands: Vec<Vec<&str>> = vec![
            vec!["review", "comment", id, "--body", "c"],
            vec!["review", "comment", id, "--line", "1", "--body", "c"],
            vec!["review", "show", id],
            vec!["review", "show", id, "--no-body"],
            vec!["review", "list"],
            vec![
                "review",
                "list",
                "--on",
                "task/t",
                "--state",
                "draft",
                "--open-comments",
            ],
            vec!["review", "list", "--mine"],
            vec!["review", "requests"],
            vec!["review", "settled", "--on", "task/t"],
            vec!["review", "pending"],
            vec!["review", "restamp"],
            vec!["review", "blocked"],
            vec!["review", "submit", id, "--verdict", "request-changes"],
            vec![
                "review",
                "update",
                id,
                "--comment",
                "1",
                "--status",
                "addressed",
            ],
            vec![
                "review",
                "update",
                id,
                "--comment",
                "2",
                "--status",
                "wont-fix",
            ],
            vec!["review", "update", id, "--state", "addressed"],
            vec!["review", "delete", id, "--force"],
        ];
        for args in commands {
            with_format(&args);
        }
    }
}
