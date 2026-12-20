//! The interface of the commands generated from the host's plan-repo
//! operations — `rdm status`, `commit`, `discard`, `conflicts`, `resolve`,
//! `remote …` and `session …` — as scripts and the dispatch lane use it:
//! short flags, bare JSON documents, shell capture, exit statuses and the
//! two default-remote rules. Every assertion runs the real binary.

use std::path::Path;

use assert_cmd::Command;
use serde_json::Value;
use tempfile::TempDir;

/// `rdm` isolated from the host's global config, `RDM_*` and session
/// environment.
fn rdm() -> Command {
    let mut cmd = Command::cargo_bin("rdm").unwrap();
    cmd.env("XDG_CONFIG_HOME", "/dev/null/nonexistent")
        .env_remove("RDM_ROOT")
        .env_remove("RDM_PROJECT")
        .env_remove("RDM_SESSION")
        .env_remove("RDM_FORMAT");
    cmd
}

/// `rdm --root <dir> <args>`.
fn at(dir: &Path, args: &[&str]) -> Command {
    let mut cmd = rdm();
    cmd.arg("--root").arg(dir).args(args);
    cmd
}

/// `rdm --root <dir> <args>` as session `session`.
fn as_session(dir: &Path, session: &str, args: &[&str]) -> Command {
    let mut cmd = at(dir, args);
    cmd.env("RDM_SESSION", session);
    cmd
}

/// A git command at `dir`, its ambient git environment scrubbed (the
/// pre-commit hook exports `GIT_DIR` and friends).
fn git(dir: &Path, args: &[&str]) -> std::process::Output {
    std::process::Command::new("git")
        .args(args)
        .current_dir(dir)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env_remove("GIT_COMMON_DIR")
        .env_remove("GIT_OBJECT_DIRECTORY")
        .output()
        .unwrap()
}

/// A committed plan repo with project `test`.
fn init_repo() -> TempDir {
    let dir = TempDir::new().unwrap();
    at(dir.path(), &["init"]).assert().success();
    at(
        dir.path(),
        &["project", "create", "test", "--title", "Test Project"],
    )
    .assert()
    .success();
    at(
        dir.path(),
        &[
            "config",
            "set",
            "min_rdm_version",
            env!("CARGO_PKG_VERSION"),
        ],
    )
    .assert()
    .success();
    at(dir.path(), &["commit", "--all", "-m", "seed"])
        .assert()
        .success();
    dir
}

/// Stages task `slug` in session `session`.
fn stage_task(dir: &Path, session: &str, slug: &str) {
    as_session(
        dir,
        session,
        &[
            "task",
            "create",
            slug,
            "--title",
            "A Task",
            "--project",
            "test",
            "--no-edit",
        ],
    )
    .assert()
    .success();
}

/// HEAD's message.
fn head_message(dir: &Path) -> String {
    let out = git(dir, &["log", "-1", "--pretty=%s"]);
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// The paths HEAD changed.
fn head_files(dir: &Path) -> Vec<String> {
    let out = git(dir, &["show", "--name-only", "--pretty=format:", "HEAD"]);
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|line| !line.is_empty())
        .map(str::to_string)
        .collect()
}

/// A command's stdout, parsed as JSON.
fn json_of(cmd: &mut Command) -> Value {
    let out = cmd.assert().success().get_output().stdout.clone();
    serde_json::from_slice(&out).unwrap_or_else(|err| {
        panic!("{err}: {}", String::from_utf8_lossy(&out));
    })
}

#[test]
fn commit_takes_its_message_as_a_short_flag_and_lands_only_its_session() {
    let dir = init_repo();
    stage_task(dir.path(), "a", "from-a");
    stage_task(dir.path(), "b", "from-b");

    as_session(dir.path(), "a", &["commit", "-m", "x"])
        .assert()
        .success();
    assert_eq!(head_message(dir.path()), "x");
    assert_eq!(head_files(dir.path()), ["projects/test/tasks/from-a.md"]);

    as_session(dir.path(), "b", &["commit", "-my"])
        .assert()
        .success();
    assert_eq!(head_message(dir.path()), "y");
    assert_eq!(head_files(dir.path()), ["projects/test/tasks/from-b.md"]);
}

#[test]
fn status_commit_and_discard_print_bare_json_documents() {
    let dir = init_repo();
    stage_task(dir.path(), "s", "one");

    let status = json_of(&mut as_session(
        dir.path(),
        "s",
        &["status", "--format", "json"],
    ));
    let keys: Vec<&str> = status
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(keys, ["changes", "merge", "sync"], "{status}");

    let commit = json_of(&mut as_session(
        dir.path(),
        "s",
        &["commit", "-m", "one", "--format", "json"],
    ));
    assert!(commit["commit"].is_string(), "{commit}");
    assert_eq!(commit["changeset"], "s", "{commit}");

    stage_task(dir.path(), "s", "two");
    let discard = json_of(&mut as_session(
        dir.path(),
        "s",
        &["discard", "--force", "--format", "json"],
    ));
    assert_eq!(discard["merge_aborted"], false, "{discard}");
    assert!(discard["restored"].is_array(), "{discard}");
}

#[test]
fn a_failed_fetch_is_warned_on_stderr_and_the_status_document_stays_bare() {
    let dir = init_repo();
    at(
        dir.path(),
        &["remote", "add", "origin", "/nonexistent/rdm-remote"],
    )
    .assert()
    .success();
    at(dir.path(), &["config", "set", "remote.default", "origin"])
        .assert()
        .success();

    let out = at(dir.path(), &["status", "--fetch", "--format", "json"])
        .assert()
        .success()
        .get_output()
        .clone();
    let status: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(status.get("changes").is_some(), "{status}");
    assert!(status.get("warnings").is_none(), "{status}");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("fetch failed"), "{stderr}");
}

#[test]
fn session_id_captures_bare_and_reports_its_rung_in_json() {
    let dir = init_repo();
    let out = as_session(dir.path(), "captured", &["session", "id"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    assert_eq!(String::from_utf8_lossy(&out), "captured\n");

    let id = json_of(&mut as_session(
        dir.path(),
        "captured",
        &["session", "id", "--format", "json"],
    ));
    assert_eq!(id["id"], "captured");
    assert!(id["rung"].is_u64(), "{id}");
}

#[test]
fn session_journal_prints_its_id_and_paths() {
    let dir = init_repo();
    stage_task(dir.path(), "j", "journaled");
    let journal = json_of(&mut as_session(
        dir.path(),
        "j",
        &["session", "journal", "--format", "json"],
    ));
    assert_eq!(journal["id"], "j");
    let paths = journal["paths"].as_array().unwrap();
    assert!(
        paths
            .iter()
            .any(|entry| entry["path"] == "projects/test/tasks/journaled.md"),
        "{journal}"
    );
}

#[test]
fn the_destructive_commands_refuse_without_force_and_change_nothing() {
    let dir = init_repo();
    stage_task(dir.path(), "d", "kept");

    as_session(dir.path(), "d", &["discard"]).assert().code(1);
    assert!(dir.path().join("projects/test/tasks/kept.md").exists());

    as_session(dir.path(), "d", &["session", "discard", "d"])
        .assert()
        .code(1);
    let journal = json_of(&mut as_session(
        dir.path(),
        "d",
        &["session", "journal", "--format", "json"],
    ));
    assert!(
        !journal["paths"].as_array().unwrap().is_empty(),
        "{journal}"
    );
}

#[test]
fn usage_errors_exit_2() {
    let dir = init_repo();
    at(dir.path(), &["commit", "--all", "--changeset", "x"])
        .assert()
        .code(2);
    at(dir.path(), &["status", "--project", "p"])
        .assert()
        .code(2);
}

#[test]
fn a_fetch_with_no_remote_named_or_configured_exits_1_naming_remote_default() {
    let dir = init_repo();
    let out = at(dir.path(), &["remote", "fetch"])
        .assert()
        .code(1)
        .get_output()
        .stderr
        .clone();
    let stderr = String::from_utf8_lossy(&out);
    assert!(stderr.contains("remote.default"), "{stderr}");
}

#[test]
fn a_global_default_remote_serves_fetch_and_never_status() {
    let dir = init_repo();
    let bare = TempDir::new().unwrap();
    assert!(git(bare.path(), &["init", "--bare", "-q"]).status.success());
    at(
        dir.path(),
        &["remote", "add", "origin", bare.path().to_str().unwrap()],
    )
    .assert()
    .success();
    at(dir.path(), &["remote", "push", "origin"])
        .assert()
        .success();

    let config = TempDir::new().unwrap();
    std::fs::create_dir_all(config.path().join("rdm")).unwrap();
    std::fs::write(
        config.path().join("rdm/config.toml"),
        "[remote]\ndefault = \"origin\"\n",
    )
    .unwrap();

    let fetched = json_of(
        at(dir.path(), &["remote", "fetch", "--format", "json"])
            .env("XDG_CONFIG_HOME", config.path()),
    );
    assert_eq!(fetched["remote"], "origin");

    let status = json_of(
        at(dir.path(), &["status", "--fetch", "--format", "json"])
            .env("XDG_CONFIG_HOME", config.path()),
    );
    assert_eq!(status["sync"], Value::Null, "{status}");
}

#[test]
fn every_command_runs_in_every_format() {
    let dir = init_repo();
    for format in ["human", "json", "table", "markdown"] {
        stage_task(dir.path(), "f", &format!("task-{format}"));
        for args in [
            &["status"][..],
            &["status", "--all"],
            &["conflicts"],
            &["session", "id"],
            &["session", "journal"],
            &["session", "list"],
            &["session", "gc"],
            &["remote", "list"],
            &["commit", "-m", "formats"],
            &["discard", "--force"],
        ] {
            as_session(dir.path(), "f", args)
                .args(["--format", format])
                .assert()
                .success();
        }
    }
}

#[test]
fn the_session_commands_need_a_git_plan_repo() {
    let dir = init_repo();
    std::fs::remove_dir_all(dir.path().join(".git")).unwrap();
    at(dir.path(), &["session", "journal"]).assert().code(1);
}
