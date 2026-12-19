//! What the generated `rdm model …`, `rdm project …` and `rdm config …`
//! keep of their interface that clap introspection cannot show:
//! `model resolve` prints the bare model id a script captures, nothing for
//! an unset step (with a warning on stderr), and stays a bare object under
//! `--format json`; `model` runs with no plan repo; `config get --raw`
//! prints the value alone under every format; `config get --project` is
//! not taken from `RDM_PROJECT`; `config set --global` needs no plan repo
//! and refuses a repo-only key; `config set` writes an `rdm.toml` at a git
//! root and nothing at a root that is not one; and `project` takes every
//! `--format`.

use std::path::Path;

use assert_cmd::Command;
use serde_json::Value;
use tempfile::TempDir;

const FORMATS: [&str; 4] = ["human", "json", "markdown", "table"];

/// `rdm` at `root`, isolated from the environment: no root, project,
/// format, preset or session from it, and its global config under
/// `config`.
fn rdm(root: &Path, config: &Path) -> Command {
    let mut cmd = Command::cargo_bin("rdm").unwrap();
    cmd.env_remove("RDM_ROOT")
        .env_remove("RDM_PROJECT")
        .env_remove("RDM_FORMAT")
        .env_remove("RDM_MODEL_PRESET")
        .env("RDM_SESSION", "cli-model-config-interface-test")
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
    let status = std::process::Command::new("git")
        .args(["init", "-q"])
        .current_dir(dir.path())
        .env_remove("GIT_DIR")
        .env_remove("GIT_INDEX_FILE")
        .env_remove("GIT_WORK_TREE")
        .status()
        .unwrap();
    assert!(status.success());
    dir
}

#[test]
fn model_resolve_prints_the_bare_model_id() {
    let repo = Repo::new();
    for format in ["human", "markdown"] {
        assert_eq!(
            repo.ok(&["model", "resolve", "plan", "--format", format]),
            "opus\n"
        );
    }
}

#[test]
fn an_unset_step_prints_nothing_and_warns() {
    let repo = Repo::new();
    let out = repo
        .cmd()
        .args(["model", "resolve", "review-find-cross"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(String::from_utf8(out.stdout).unwrap(), "");
    assert!(
        String::from_utf8(out.stderr)
            .unwrap()
            .contains("review-find-cross is unset"),
    );
}

#[test]
fn model_resolve_json_is_an_object_beside_an_unknown_models_key() {
    let repo = Repo::new();
    let toml = repo.root.path().join("rdm.toml");
    let mut contents = std::fs::read_to_string(&toml).unwrap();
    contents.push_str("\n[models]\nnot_a_key = 1\n");
    std::fs::write(&toml, contents).unwrap();
    let printed: Value =
        serde_json::from_str(&repo.ok(&["model", "resolve", "plan", "--format", "json"])).unwrap();
    assert_eq!(printed["model"], "opus", "{printed}");
}

#[test]
fn an_unknown_tier_exits_1() {
    let repo = Repo::new();
    stdout_of(
        repo.cmd()
            .args(["model", "resolve", "plan", "--tier", "bogus"]),
        1,
    );
}

#[test]
fn model_runs_with_no_plan_repo() {
    let root = TempDir::new().unwrap();
    let config = TempDir::new().unwrap();
    assert_eq!(
        stdout_of(
            rdm(root.path(), config.path()).args(["model", "resolve", "plan"]),
            0
        ),
        "opus\n"
    );
    stdout_of(rdm(root.path(), config.path()).args(["model", "show"]), 0);
}

#[test]
fn config_get_raw_prints_the_value_alone_in_every_format() {
    let repo = Repo::new();
    repo.ok(&["config", "set", "default_branch", "trunk"]);
    for format in FORMATS {
        assert_eq!(
            repo.ok(&[
                "config",
                "get",
                "default_branch",
                "--raw",
                "--format",
                format
            ]),
            "trunk\n",
            "{format}"
        );
        assert_eq!(
            repo.ok(&[
                "config",
                "get",
                "remote.default",
                "--raw",
                "--format",
                format
            ]),
            "",
            "{format}"
        );
    }
}

#[test]
fn config_get_project_is_not_taken_from_rdm_project() {
    let repo = Repo::new();
    repo.ok(&["config", "set", "max_refutations", "3", "--project", "acme"]);
    let scoped = repo.ok(&[
        "config",
        "get",
        "max_refutations",
        "--raw",
        "--project",
        "acme",
    ]);
    assert_eq!(scoped, "3\n");
    let unscoped = stdout_of(
        repo.cmd()
            .env("RDM_PROJECT", "acme")
            .args(["config", "get", "max_refutations", "--raw"]),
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
        rdm(git.path(), config.path()).args(["config", "set", "max_refutations", "4"]),
        0,
    );
    let written = std::fs::read_to_string(git.path().join("rdm.toml")).unwrap();
    assert!(written.contains("max_refutations = 4"), "{written}");

    let bare = TempDir::new().unwrap();
    stdout_of(
        rdm(bare.path(), config.path()).args(["config", "set", "max_refutations", "4"]),
        1,
    );
    assert_eq!(std::fs::read_dir(bare.path()).unwrap().count(), 0);
}

#[test]
fn project_create_json_prints_the_project() {
    let repo = Repo::new();
    let printed: Value =
        serde_json::from_str(&repo.ok(&["project", "create", "web", "--format", "json"])).unwrap();
    assert_eq!(printed["name"], "web", "{printed}");
}

#[test]
fn every_project_command_takes_every_format() {
    let repo = Repo::new();
    for format in FORMATS {
        repo.ok(&["project", "list", "--format", format]);
        repo.ok(&["project", "show", "acme", "--format", format]);
    }
}
