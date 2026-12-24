//! What the generated `rdm config …` commands keep of their interface that
//! clap introspection cannot show: `config get --project` is not taken from
//! `RDM_PROJECT`; `config set --global` needs no plan repo and refuses a
//! repo-only key; and `config set` writes an `rdm.toml` at a git root and
//! nothing at a root that is not one.

use std::path::Path;

use assert_cmd::Command;
use tempfile::TempDir;

#[path = "common/sandbox.rs"]
mod sandbox;
use sandbox::git_test_support::git;

/// `rdm` at `root`, with its global config under `config`.
fn rdm(root: &Path, config: &Path) -> Command {
    let mut cmd = sandbox::rdm();
    cmd.env("RDM_SESSION", "cli-model-config-interface-test")
        .env("XDG_CONFIG_HOME", config)
        .env("XDG_STATE_HOME", config)
        .arg("--root")
        .arg(root);
    cmd
}

/// A plan repo with project `acme`, and an empty global config directory.
struct Repo {
    root: TempDir,
    config: TempDir,
}

impl Repo {
    fn new() -> Repo {
        let repo = Repo {
            root: TempDir::new().unwrap(),
            config: TempDir::new().unwrap(),
        };
        repo.ok(&["init"]);
        repo.ok(&["project", "create", "acme"]);
        repo.ok(&["commit", "-m", "seed"]);
        repo
    }

    fn cmd(&self) -> Command {
        rdm(self.root.path(), self.config.path())
    }

    /// `rdm <args>`, asserting success: its stdout.
    fn ok(&self, args: &[&str]) -> String {
        stdout_of(self.cmd().args(args), 0)
    }
}

/// The stdout of `cmd`, asserting it exits `code`.
fn stdout_of(cmd: &mut Command, code: i32) -> String {
    let out = cmd.output().unwrap();
    assert_eq!(
        out.status.code(),
        Some(code),
        "{cmd:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

/// A git checkout with no `rdm.toml`.
fn git_root() -> TempDir {
    let dir = TempDir::new().unwrap();
    git(dir.path(), &["init", "-q"]);
    dir
}

#[test]
fn config_get_project_is_not_taken_from_rdm_project() {
    let repo = Repo::new();
    repo.ok(&[
        "config",
        "set",
        "default_branch",
        "trunk",
        "--project",
        "acme",
    ]);
    let scoped = repo.ok(&[
        "config",
        "get",
        "default_branch",
        "--raw",
        "--project",
        "acme",
    ]);
    assert_eq!(scoped, "trunk\n");
    let unscoped = stdout_of(
        repo.cmd()
            .env("RDM_PROJECT", "acme")
            .args(["config", "get", "default_branch", "--raw"]),
        0,
    );
    assert_ne!(unscoped, scoped);
}

#[test]
fn config_set_global_needs_no_plan_repo_and_refuses_a_repo_only_key() {
    let root = TempDir::new().unwrap();
    let config = TempDir::new().unwrap();
    stdout_of(
        rdm(root.path(), config.path()).args([
            "config",
            "set",
            "default_project",
            "fbm",
            "--global",
        ]),
        0,
    );
    let global = std::fs::read_to_string(config.path().join("rdm/config.toml")).unwrap();
    assert!(global.contains("default_project = \"fbm\""), "{global}");
    stdout_of(
        rdm(root.path(), config.path()).args(["config", "set", "dispatch.verify", "x", "--global"]),
        1,
    );
    assert!(!root.path().join("rdm.toml").exists());
}

#[test]
fn config_set_writes_an_rdm_toml_only_at_a_git_root() {
    let config = TempDir::new().unwrap();
    let git = git_root();
    stdout_of(
        rdm(git.path(), config.path()).args(["config", "set", "default_branch", "trunk"]),
        0,
    );
    let written = std::fs::read_to_string(git.path().join("rdm.toml")).unwrap();
    assert!(written.contains("default_branch = \"trunk\""), "{written}");

    let bare = TempDir::new().unwrap();
    stdout_of(
        rdm(bare.path(), config.path()).args(["config", "set", "default_branch", "trunk"]),
        1,
    );
    assert_eq!(std::fs::read_dir(bare.path()).unwrap().count(), 0);
}
