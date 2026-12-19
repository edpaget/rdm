//! What the generated `rdm worktree …` and `rdm verify …` keep of their
//! interface that clap introspection cannot show: `worktree add` prints the
//! bare path a script captures, and adding again warns on stderr while its
//! JSON stays a bare object; `worktree list --format json` is an array;
//! `worktree current` outside a worktree prints its sentence and JSON
//! `null`; and `verify run` keeps its exit codes — the command's own, 2
//! unconfigured, 3 for an `--item` with no worktree, 1 for a multi-line
//! command — under every `--format`, its `status` the exit code.

use std::path::{Path, PathBuf};

use assert_cmd::Command;
use serde_json::{Value, json};
use tempfile::TempDir;

#[path = "git_test_support.rs"]
mod git_test_support;
use git_test_support::git;

const FORMATS: [&str; 4] = ["human", "json", "markdown", "table"];

/// A plan repo with project `demo` and roadmap `auth`, and a source repo
/// beside it whose root is one level down its own temp directory, so the
/// worktrees `rdm worktree add` creates beside it stay inside that
/// directory.
struct Repos {
    plan: TempDir,
    _source: TempDir,
    source: PathBuf,
    config: TempDir,
}

impl Repos {
    fn new() -> Repos {
        let source_dir = TempDir::new().unwrap();
        let source = source_dir.path().join("repo");
        std::fs::create_dir_all(&source).unwrap();
        git(&source, &["init", "-b", "main"]);
        std::fs::write(source.join("README.md"), "# project\n").unwrap();
        git(&source, &["add", "."]);
        git(&source, &["commit", "-m", "initial"]);
        let repos = Repos {
            plan: TempDir::new().unwrap(),
            _source: source_dir,
            source,
            config: TempDir::new().unwrap(),
        };
        repos.ok(&["init"]);
        repos.ok(&["project", "create", "demo"]);
        repos.ok(&[
            "roadmap",
            "create",
            "auth",
            "--title",
            "Auth",
            "--no-edit",
            "--project",
            "demo",
        ]);
        repos
    }

    /// `rdm <args>` against the plan repo, run in the source repo and
    /// isolated from the environment.
    fn cmd(&self, args: &[&str]) -> Command {
        let mut cmd = Command::cargo_bin("rdm").unwrap();
        cmd.env_remove("RDM_ROOT")
            .env_remove("RDM_PROJECT")
            .env_remove("RDM_FORMAT")
            .env_remove("RDM_DISPATCH_VERIFY")
            .env("RDM_SESSION", "cli-worktree-interface-test")
            .env("XDG_CONFIG_HOME", self.config.path())
            .env("XDG_STATE_HOME", self.config.path())
            .current_dir(&self.source)
            .arg("--root")
            .arg(self.plan.path())
            .args(args);
        cmd
    }

    /// `rdm <args>`: its exit code, stdout and stderr.
    fn run(&self, args: &[&str]) -> (Option<i32>, String, String) {
        let out = self.cmd(args).output().unwrap();
        (
            out.status.code(),
            String::from_utf8(out.stdout).unwrap(),
            String::from_utf8(out.stderr).unwrap(),
        )
    }

    /// `rdm <args>`, asserting success: its stdout.
    fn ok(&self, args: &[&str]) -> String {
        let (code, stdout, stderr) = self.run(args);
        assert_eq!(code, Some(0), "rdm {args:?}: {stderr}");
        stdout
    }

    fn set_verify(&self, command: &str) {
        self.ok(&["config", "set", "dispatch.verify", command]);
    }
}

fn json_of(stdout: &str) -> Value {
    serde_json::from_str(stdout).unwrap_or_else(|e| panic!("{e}: {stdout}"))
}

#[test]
fn worktree_add_prints_the_bare_path_and_warns_when_it_exists() {
    let repos = Repos::new();
    let path = repos.ok(&["worktree", "add", "auth", "--project", "demo"]);
    let path = path.strip_suffix('\n').expect("one line");
    assert!(!path.contains('\n') && Path::new(path).is_dir(), "{path}");

    // Adding again creates nothing: a warning on stderr, the JSON a bare
    // object with `created: false`.
    let (code, stdout, stderr) = repos.run(&[
        "worktree",
        "add",
        "auth",
        "--project",
        "demo",
        "--format",
        "json",
    ]);
    assert_eq!(code, Some(0), "{stderr}");
    let added = json_of(&stdout);
    assert_eq!(added["created"], json!(false));
    assert_eq!(added["path"], json!(path));
    assert!(added.get("warnings").is_none(), "{added}");
    assert!(
        stderr.contains("warning: (existing worktree — nothing to create)"),
        "{stderr}"
    );
    let (_, stdout, stderr) = repos.run(&["worktree", "add", "auth", "--project", "demo"]);
    assert_eq!(stdout, format!("{path}\n"));
    assert!(stderr.contains("existing worktree"), "{stderr}");
}

#[test]
fn worktree_list_and_current_keep_their_json_shapes() {
    let repos = Repos::new();
    let listed = json_of(&repos.ok(&["worktree", "list", "--format", "json"]));
    assert_eq!(listed, json!([]));
    repos.ok(&["worktree", "add", "auth", "--project", "demo"]);
    let listed = json_of(&repos.ok(&["worktree", "list", "--format", "json"]));
    assert_eq!(listed.as_array().map(Vec::len), Some(1), "{listed}");
    assert_eq!(listed[0]["item"], json!("auth"));
    assert_eq!(listed[0]["dirty"], json!(false));

    // The source repo's own checkout is on `main`: no rdm worktree.
    assert_eq!(
        repos.ok(&["worktree", "current"]),
        "Not in an rdm worktree.\n"
    );
    assert_eq!(
        json_of(&repos.ok(&["worktree", "current", "--format", "json"])),
        Value::Null
    );
    for format in FORMATS {
        repos.ok(&["worktree", "list", "--format", format]);
        repos.ok(&["worktree", "current", "--format", format]);
    }
}

#[test]
fn verify_run_exits_with_the_commands_status_in_every_format() {
    let repos = Repos::new();
    for (command, status) in [("true", 0), ("exit 7", 7)] {
        repos.set_verify(command);
        for format in FORMATS {
            let (code, stdout, stderr) =
                repos.run(&["verify", "run", "--project", "demo", "--format", format]);
            assert_eq!(code, Some(status), "{command} {format}: {stderr}");
            if format == "json" {
                let report = json_of(&stdout);
                assert_eq!(report["resolved"], json!(true));
                assert_eq!(report["exit"], json!(status));
                assert_eq!(report["status"], json!(status));
                assert_eq!(report["command"], json!(command));
            } else {
                assert!(stdout.contains(command), "{format}: {stdout}");
            }
        }
    }
}

#[test]
fn verify_run_exits_2_when_nothing_is_configured() {
    let repos = Repos::new();
    for format in FORMATS {
        let (code, stdout, _) =
            repos.run(&["verify", "run", "--project", "demo", "--format", format]);
        assert_eq!(code, Some(2), "{format}");
        if format == "json" {
            let report = json_of(&stdout);
            assert_eq!(report["resolved"], json!(false));
            assert_eq!(report["status"], json!(2));
        } else if format != "table" {
            assert!(stdout.contains("unresolved"), "{format}: {stdout}");
        }
    }
}

#[test]
fn verify_run_exits_3_for_an_item_with_no_worktree() {
    let repos = Repos::new();
    repos.set_verify("true");
    for format in FORMATS {
        let (code, stdout, stderr) = repos.run(&[
            "verify",
            "run",
            "--item",
            "auth",
            "--project",
            "demo",
            "--format",
            format,
        ]);
        assert_eq!(code, Some(3), "{format}: {stderr}");
        assert!(
            stderr.contains("rdm worktree add auth"),
            "{format}: {stderr}"
        );
        if format == "json" {
            let report = json_of(&stdout);
            assert_eq!(report["resolved"], json!(true));
            assert_eq!(report["exit"], Value::Null);
            assert_eq!(report["status"], json!(3));
            assert!(report.get("warnings").is_none(), "{report}");
        }
    }
}

#[test]
fn verify_run_refuses_a_multi_line_command() {
    let repos = Repos::new();
    repos.set_verify("true");
    let (code, _, stderr) = {
        let mut cmd = repos.cmd(&["verify", "run", "--project", "demo"]);
        let out = cmd
            .env("RDM_DISPATCH_VERIFY", "true\nfalse")
            .output()
            .unwrap();
        (
            out.status.code(),
            String::from_utf8(out.stdout).unwrap(),
            String::from_utf8(out.stderr).unwrap(),
        )
    };
    assert_eq!(code, Some(1), "{stderr}");
    assert!(stderr.contains("multi-line"), "{stderr}");
}
