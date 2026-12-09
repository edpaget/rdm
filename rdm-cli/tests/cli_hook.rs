use assert_cmd::Command;
use predicates::prelude::*;
use std::fs;
use std::path::Path;
use tempfile::TempDir;

fn rdm() -> Command {
    let mut cmd = Command::cargo_bin("rdm").unwrap();
    // Isolate from host global config (e.g. default_format = "json").
    cmd.env("XDG_CONFIG_HOME", "/dev/null/nonexistent");
    cmd
}

/// Runs a git command with GIT_DIR/GIT_WORK_TREE/GIT_INDEX_FILE cleared
/// to avoid inheriting env vars from parent git hooks. Sets author/committer
/// identity so commits work on CI without global gitconfig.
fn git_cmd() -> std::process::Command {
    let mut cmd = std::process::Command::new("git");
    cmd.env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env("GIT_AUTHOR_NAME", "test")
        .env("GIT_AUTHOR_EMAIL", "test@test.com")
        .env("GIT_COMMITTER_NAME", "test")
        .env("GIT_COMMITTER_EMAIL", "test@test.com");
    cmd
}

/// Create a separate git repo to act as the project (code) repo.
fn init_project_repo(dir: &TempDir) {
    let out = git_cmd()
        .args(["init", "-b", "main"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(out.status.success(), "git init failed");
    // Need an initial commit so HEAD exists.
    fs::write(dir.path().join("README.md"), "# project").unwrap();
    let out = git_cmd()
        .args(["add", "."])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(out.status.success(), "git add failed");
    let out = git_cmd()
        .args(["commit", "-m", "initial commit"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git commit failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// The shims an older rdm's `rdm hook install` wrote, byte for byte, so the
/// uninstall tests exercise exactly what exists in users' repositories.
const LEGACY_SHIMS: &[(&str, &str)] = &[
    (
        "post-merge",
        "#!/usr/bin/env bash\nGIT_DIR_PATH=$(git rev-parse --git-dir 2>/dev/null)\nLOG=\"${GIT_DIR_PATH:-.git}/rdm-hook.log\"\n{ rdm hook post-merge; } >>\"$LOG\" 2>&1 || true\n",
    ),
    (
        "post-commit",
        "#!/usr/bin/env bash\nGIT_DIR_PATH=$(git rev-parse --git-dir 2>/dev/null)\nLOG=\"${GIT_DIR_PATH:-.git}/rdm-hook.log\"\n{ rdm hook post-commit; } >>\"$LOG\" 2>&1 || true\n",
    ),
];

/// Writes one legacy shim into `hooks_dir` with mode 0755.
fn write_legacy_shim(hooks_dir: &Path, name: &str) {
    let (_, shim) = LEGACY_SHIMS
        .iter()
        .find(|(n, _)| *n == name)
        .expect("a known legacy shim name");
    fs::create_dir_all(hooks_dir).unwrap();
    let path = hooks_dir.join(name);
    fs::write(&path, shim).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    }
}

/// Writes both legacy shims into `hooks_dir`.
fn write_legacy_shims(hooks_dir: &Path) {
    for (name, _) in LEGACY_SHIMS {
        write_legacy_shim(hooks_dir, name);
    }
}

#[test]
fn hook_help_lists_only_uninstall() {
    let out = rdm().args(["hook", "--help"]).output().unwrap();
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    let commands: Vec<&str> = stdout
        .lines()
        .skip_while(|line| !line.starts_with("Commands:"))
        .skip(1)
        .take_while(|line| !line.trim().is_empty())
        .filter_map(|line| line.split_whitespace().next())
        .collect();
    assert_eq!(commands, ["uninstall", "help"], "{stdout}");
}

#[test]
fn hook_uninstall_respects_hooks_path() {
    let project_dir = TempDir::new().unwrap();
    init_project_repo(&project_dir);

    // Set core.hooksPath and put the legacy shims there.
    let out = git_cmd()
        .args(["config", "core.hooksPath", ".githooks"])
        .current_dir(project_dir.path())
        .output()
        .unwrap();
    assert!(out.status.success(), "git config failed");
    let custom_dir = project_dir.path().join(".githooks");
    write_legacy_shims(&custom_dir);

    // Uninstall should remove from .githooks/.
    rdm()
        .args(["hook", "uninstall"])
        .current_dir(project_dir.path())
        .assert()
        .success()
        .stdout(predicate::str::contains("Removed post-merge hook"))
        .stdout(predicate::str::contains("Removed post-commit hook"));

    assert!(!custom_dir.join("post-merge").exists());
    assert!(!custom_dir.join("post-commit").exists());
}

#[test]
fn hook_uninstall_removes_hooks() {
    let project_dir = TempDir::new().unwrap();
    init_project_repo(&project_dir);
    write_legacy_shims(&project_dir.path().join(".git/hooks"));

    rdm()
        .args(["hook", "uninstall"])
        .current_dir(project_dir.path())
        .assert()
        .success()
        .stdout(predicate::str::contains("Removed post-merge hook"))
        .stdout(predicate::str::contains("Removed post-commit hook"));

    assert!(!project_dir.path().join(".git/hooks/post-merge").exists());
    assert!(!project_dir.path().join(".git/hooks/post-commit").exists());
}

#[test]
fn hook_uninstall_refuses_foreign_hook() {
    let project_dir = TempDir::new().unwrap();
    init_project_repo(&project_dir);

    // Write a foreign post-merge hook that doesn't contain "rdm hook post-merge".
    let hooks_dir = project_dir.path().join(".git/hooks");
    fs::create_dir_all(&hooks_dir).unwrap();
    fs::write(hooks_dir.join("post-merge"), "#!/bin/sh\necho custom\n").unwrap();

    rdm()
        .args(["hook", "uninstall"])
        .current_dir(project_dir.path())
        .assert()
        .failure()
        .stderr(predicate::str::contains("not installed by rdm"));
}

#[test]
fn hook_uninstall_removes_rdm_shim_and_leaves_foreign_hook() {
    let project_dir = TempDir::new().unwrap();
    init_project_repo(&project_dir);

    // A foreign post-merge (checked first) next to an rdm post-commit shim.
    let hooks_dir = project_dir.path().join(".git/hooks");
    fs::create_dir_all(&hooks_dir).unwrap();
    let foreign = "#!/bin/sh\necho custom\n";
    fs::write(hooks_dir.join("post-merge"), foreign).unwrap();
    write_legacy_shim(&hooks_dir, "post-commit");

    rdm()
        .args(["hook", "uninstall"])
        .current_dir(project_dir.path())
        .assert()
        .success()
        .stdout(predicate::str::contains("Removed post-commit hook"))
        .stderr(predicate::str::contains("post-merge hook at"))
        .stderr(predicate::str::contains("left untouched"));

    assert!(!hooks_dir.join("post-commit").exists());
    assert_eq!(
        fs::read_to_string(hooks_dir.join("post-merge")).unwrap(),
        foreign
    );
}

#[test]
fn hook_uninstall_skips_non_utf8_foreign_hook_and_removes_rdm_shim() {
    let project_dir = TempDir::new().unwrap();
    init_project_repo(&project_dir);

    // A non-UTF-8 foreign post-merge (checked first) next to an rdm
    // post-commit shim.
    let hooks_dir = project_dir.path().join(".git/hooks");
    fs::create_dir_all(&hooks_dir).unwrap();
    let foreign: &[u8] = b"#!/bin/sh\necho \xff\xfe custom\n";
    fs::write(hooks_dir.join("post-merge"), foreign).unwrap();
    write_legacy_shim(&hooks_dir, "post-commit");

    rdm()
        .args(["hook", "uninstall"])
        .current_dir(project_dir.path())
        .assert()
        .success()
        .stdout(predicate::str::contains("Removed post-commit hook"))
        .stderr(predicate::str::contains("left untouched"));

    assert!(!hooks_dir.join("post-commit").exists());
    assert_eq!(fs::read(hooks_dir.join("post-merge")).unwrap(), foreign);
}
