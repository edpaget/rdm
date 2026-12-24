use predicates::prelude::*;
use tempfile::TempDir;

#[path = "common/sandbox.rs"]
mod sandbox;
use sandbox::git_test_support::git_command;
use sandbox::rdm;

/// Points a freshly-initialized, still-unborn `HEAD` at `refs/heads/main`.
///
/// Call immediately after `rdm init`, before the first commit — at that point
/// the branch has no commits, so this is a rename rather than a history move.
/// `rdm init` inherits the ambient `init.defaultBranch`, which is `master` on
/// a stock CI runner, while `bootstrap`'s fast-forward path and rdm's own
/// `default_branch` both name `main`.
fn pin_branch_to_main(root: &std::path::Path) {
    let status = git_command()
        .args(["-C"])
        .arg(root)
        .args(["symbolic-ref", "HEAD", "refs/heads/main"])
        .status()
        .unwrap();
    assert!(status.success(), "failed to pin the fixture branch to main");
}

/// Creates a source plan repo and a bare clone of it.
/// Returns (source_dir, bare_dir) — use `bare_dir.path()` as the `--plan-repo` url.
fn make_plan_repo_with_bare() -> (TempDir, TempDir) {
    let source = TempDir::new().unwrap();
    rdm()
        .arg("--root")
        .arg(source.path())
        .arg("init")
        .assert()
        .success();
    pin_branch_to_main(source.path());
    rdm()
        .arg("--root")
        .arg(source.path())
        .args(["commit", "-m", "seed: init plan repo"])
        .assert()
        .success();

    let bare = TempDir::new().unwrap();
    let status = git_command()
        .args(["clone", "--bare"])
        .arg(source.path())
        .arg(bare.path())
        .status()
        .unwrap();
    assert!(status.success());

    (source, bare)
}

/// Creates a bare git repo with no rdm.toml (so it can't be recognized as a plan repo).
fn make_empty_bare_repo() -> TempDir {
    let source = TempDir::new().unwrap();
    let bare = TempDir::new().unwrap();
    // Init the source and add a single commit so bare clone has a branch.
    git_command()
        .args(["init"])
        .arg(source.path())
        .status()
        .unwrap();
    std::fs::write(source.path().join("README.md"), "hi").unwrap();
    git_command()
        .args(["-C"])
        .arg(source.path())
        .args(["add", "README.md"])
        .status()
        .unwrap();
    git_command()
        .args(["-C"])
        .arg(source.path())
        .args(["commit", "-m", "init"])
        .status()
        .unwrap();
    git_command()
        .args(["clone", "--bare"])
        .arg(source.path())
        .arg(bare.path())
        .status()
        .unwrap();
    bare
}

#[test]
fn bootstrap_clones_into_custom_path() {
    let (_source, bare) = make_plan_repo_with_bare();
    let target_parent = TempDir::new().unwrap();
    let target = target_parent.path().join("plan");

    rdm()
        .arg("bootstrap")
        .arg("--plan-repo")
        .arg(bare.path())
        .arg("--path")
        .arg(&target)
        .assert()
        .success()
        .stdout(predicate::str::contains("Plan repo ready at"))
        .stdout(predicate::str::contains("export RDM_ROOT="));

    assert!(target.join(".git").exists());
    assert!(target.join("rdm.toml").exists());
}

#[test]
fn bootstrap_is_idempotent() {
    let (_source, bare) = make_plan_repo_with_bare();
    let target_parent = TempDir::new().unwrap();
    let target = target_parent.path().join("plan");

    rdm()
        .arg("bootstrap")
        .arg("--plan-repo")
        .arg(bare.path())
        .arg("--path")
        .arg(&target)
        .assert()
        .success();

    // Re-run: should fast-forward no-op.
    rdm()
        .arg("bootstrap")
        .arg("--plan-repo")
        .arg(bare.path())
        .arg("--path")
        .arg(&target)
        .assert()
        .success()
        .stdout(predicate::str::contains("Already up to date"));
}

#[test]
#[cfg(feature = "ext-projects")]
fn bootstrap_fast_forwards_new_commits() {
    let (source, bare) = make_plan_repo_with_bare();
    let target_parent = TempDir::new().unwrap();
    let target = target_parent.path().join("plan");

    rdm()
        .arg("bootstrap")
        .arg("--plan-repo")
        .arg(bare.path())
        .arg("--path")
        .arg(&target)
        .assert()
        .success();

    // Add a new commit in the source and push it to the bare.
    rdm()
        .arg("--root")
        .arg(source.path())
        .arg("project")
        .arg("create")
        .arg("demo")
        .assert()
        .success();
    rdm()
        .arg("--root")
        .arg(source.path())
        .args(["commit", "-m", "feat: add demo project"])
        .assert()
        .success();
    let status = git_command()
        .args(["-C"])
        .arg(source.path())
        .args(["push", "origin", "HEAD"])
        .status();
    // Source repo from `rdm init` has no "origin" by default; push via the bare url directly.
    if !status.map(|s| s.success()).unwrap_or(false) {
        let s = git_command()
            .args(["-C"])
            .arg(source.path())
            .args(["push"])
            .arg(bare.path())
            .arg("HEAD:refs/heads/main")
            .status()
            .unwrap();
        assert!(s.success(), "failed to push new commit to bare repo");
    }

    // Re-run bootstrap: should pull the new commit.
    rdm()
        .arg("bootstrap")
        .arg("--plan-repo")
        .arg(bare.path())
        .arg("--path")
        .arg(&target)
        .assert()
        .success()
        .stdout(predicate::str::contains("Fast-forwarded"));
}

#[test]
fn bootstrap_without_init_fails_on_non_plan_repo() {
    let bare = make_empty_bare_repo();
    let target_parent = TempDir::new().unwrap();
    let target = target_parent.path().join("plan");

    rdm()
        .arg("bootstrap")
        .arg("--plan-repo")
        .arg(bare.path())
        .arg("--path")
        .arg(&target)
        .assert()
        .failure()
        .stderr(predicate::str::contains("not a plan repo"));
}

#[test]
fn bootstrap_with_init_initializes_empty_remote() {
    let bare = make_empty_bare_repo();
    let target_parent = TempDir::new().unwrap();
    let target = target_parent.path().join("plan");

    rdm()
        .arg("bootstrap")
        .arg("--plan-repo")
        .arg(bare.path())
        .arg("--path")
        .arg(&target)
        .arg("--init")
        .assert()
        .success()
        .stdout(predicate::str::contains("Plan repo ready at"));

    assert!(target.join("rdm.toml").exists());
}

#[test]
fn bootstrap_rejects_non_empty_non_git_target() {
    let (_source, bare) = make_plan_repo_with_bare();
    let target_parent = TempDir::new().unwrap();
    let target = target_parent.path().join("plan");
    std::fs::create_dir_all(&target).unwrap();
    std::fs::write(target.join("blocker.txt"), "hi").unwrap();

    rdm()
        .arg("bootstrap")
        .arg("--plan-repo")
        .arg(bare.path())
        .arg("--path")
        .arg(&target)
        .assert()
        .failure()
        .stderr(predicate::str::contains("not empty"));
}

#[test]
fn bootstrap_with_branch_checks_out_that_branch() {
    let (source, bare) = make_plan_repo_with_bare();

    // Add a feature branch to the source and push it to the bare.
    let s = git_command()
        .args(["-C"])
        .arg(source.path())
        .args(["checkout", "-b", "feature-x"])
        .status()
        .unwrap();
    assert!(s.success());
    std::fs::write(source.path().join("feature.txt"), "x").unwrap();
    let s = git_command()
        .args(["-C"])
        .arg(source.path())
        .args(["add", "feature.txt"])
        .status()
        .unwrap();
    assert!(s.success());
    let s = git_command()
        .args(["-C"])
        .arg(source.path())
        .args(["commit", "-m", "feature"])
        .status()
        .unwrap();
    assert!(s.success());
    let s = git_command()
        .args(["-C"])
        .arg(source.path())
        .args(["push"])
        .arg(bare.path())
        .arg("feature-x:refs/heads/feature-x")
        .status()
        .unwrap();
    assert!(s.success());

    let target_parent = TempDir::new().unwrap();
    let target = target_parent.path().join("plan");

    rdm()
        .arg("bootstrap")
        .arg("--plan-repo")
        .arg(bare.path())
        .arg("--path")
        .arg(&target)
        .arg("--branch")
        .arg("feature-x")
        .assert()
        .success();

    assert!(target.join("feature.txt").exists());
}

// ----------------------------------------------------------------------------
// Token handling
// ----------------------------------------------------------------------------

const SECRET: &str = "HUNTER2SECRETTOKENVALUE";

#[test]
fn bootstrap_token_flag_is_not_echoed_on_failure() {
    let target_parent = TempDir::new().unwrap();
    let target = target_parent.path().join("plan");

    let output = rdm()
        .arg("bootstrap")
        .arg("--plan-repo")
        .arg("https://127.0.0.1:1/foo.git")
        .arg("--token")
        .arg(SECRET)
        .arg("--path")
        .arg(&target)
        .output()
        .unwrap();

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "expected failure");
    assert!(!stdout.contains(SECRET), "token leaked to stdout: {stdout}");
    assert!(!stderr.contains(SECRET), "token leaked to stderr: {stderr}");
}

#[test]
fn bootstrap_token_env_is_not_echoed_on_failure() {
    let target_parent = TempDir::new().unwrap();
    let target = target_parent.path().join("plan");

    let output = rdm()
        .env("RDM_PLAN_REPO_TOKEN", SECRET)
        .arg("bootstrap")
        .arg("--plan-repo")
        .arg("https://127.0.0.1:1/foo.git")
        .arg("--path")
        .arg(&target)
        .output()
        .unwrap();

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "expected failure");
    assert!(!stdout.contains(SECRET), "token leaked to stdout: {stdout}");
    assert!(!stderr.contains(SECRET), "token leaked to stderr: {stderr}");
}

/// Nothing listens on the port, so the clone fails at once.
#[test]
fn a_token_in_the_url_itself_is_not_echoed() {
    let parent = TempDir::new().unwrap();
    for args in [&["bootstrap"] as &[&str], &["bootstrap", "doctor"]] {
        let output = rdm()
            .args(args)
            .arg("--plan-repo")
            .arg("http://user:T0K3N@127.0.0.1:9/x.git?key=S3CR3T")
            .env("RDM_ROOT", parent.path().join("plan"))
            .output()
            .unwrap();
        assert!(!output.status.success());
        let said = [output.stdout, output.stderr].concat();
        let said = String::from_utf8(said).unwrap();
        assert!(said.contains("http://127.0.0.1:9/x.git"), "{said}");
        assert!(
            !said.contains("T0K3N") && !said.contains("S3CR3T"),
            "{said}"
        );
    }
}

#[test]
fn bootstrap_rejects_token_over_plain_http() {
    let target_parent = TempDir::new().unwrap();
    let target = target_parent.path().join("plan");

    rdm()
        .arg("bootstrap")
        .arg("--plan-repo")
        .arg("http://example.com/foo.git")
        .arg("--token")
        .arg(SECRET)
        .arg("--path")
        .arg(&target)
        .assert()
        .failure()
        .stderr(predicate::str::contains("http://"));
}

#[test]
fn bootstrap_ssh_url_with_token_warns_and_proceeds() {
    let target_parent = TempDir::new().unwrap();
    let target = target_parent.path().join("plan");

    let output = rdm()
        .arg("bootstrap")
        .arg("--plan-repo")
        .arg("git@example.invalid:foo/bar.git")
        .arg("--token")
        .arg(SECRET)
        .arg("--path")
        .arg(&target)
        .output()
        .unwrap();

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("ignored for SSH URLs"),
        "expected SSH warning, got: {stderr}"
    );
    assert!(!stderr.contains(SECRET), "token leaked to stderr: {stderr}");
}

// ----------------------------------------------------------------------------
// Doctor
// ----------------------------------------------------------------------------

#[test]
fn doctor_reports_missing_plan_repo_url() {
    let xdg = TempDir::new().unwrap();
    let output = rdm()
        .env("XDG_CONFIG_HOME", xdg.path())
        .env("HOME", xdg.path())
        .arg("bootstrap")
        .arg("doctor")
        .output()
        .unwrap();

    assert!(!output.status.success());
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        combined.contains("no plan repo URL"),
        "expected missing-URL message, got: {combined}"
    );
}

#[test]
fn doctor_reports_missing_token_for_github_https_url() {
    let xdg = TempDir::new().unwrap();
    let output = rdm()
        .env("XDG_CONFIG_HOME", xdg.path())
        .env("HOME", xdg.path())
        .env("RDM_PLAN_REPO", "https://github.com/example/private.git")
        .arg("bootstrap")
        .arg("doctor")
        .output()
        .unwrap();

    assert!(!output.status.success());
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        combined.contains("no token"),
        "expected missing-token message, got: {combined}"
    );
    assert!(
        combined.contains("RDM_PLAN_REPO_TOKEN"),
        "expected fix referencing env var, got: {combined}"
    );
}

#[test]
fn doctor_ssh_url_reports_no_token_needed() {
    let xdg = TempDir::new().unwrap();
    let output = rdm()
        .env("XDG_CONFIG_HOME", xdg.path())
        .env("HOME", xdg.path())
        .env("RDM_PLAN_REPO", "git@github.com:example/private.git")
        .arg("bootstrap")
        .arg("doctor")
        .output()
        .unwrap();

    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        combined.contains("SSH URL"),
        "expected SSH-no-token message, got: {combined}"
    );
}

// ----------------------------------------------------------------------------
// --print-root / --format json / precedence
// ----------------------------------------------------------------------------

#[test]
fn bootstrap_print_root_prints_only_path_to_stdout() {
    let (_source, bare) = make_plan_repo_with_bare();
    let target_parent = TempDir::new().unwrap();
    let target = target_parent.path().join("plan");

    let output = rdm()
        .arg("bootstrap")
        .arg("--plan-repo")
        .arg(bare.path())
        .arg("--path")
        .arg(&target)
        .arg("--print-root")
        .output()
        .unwrap();

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert_eq!(stdout.trim(), target.display().to_string());
    assert!(!stdout.contains("Cloning"), "stdout leaked: {stdout}");
    assert!(
        !stdout.contains("Plan repo ready"),
        "stdout leaked: {stdout}"
    );
    assert!(
        stderr.contains("Plan repo ready at"),
        "expected banner on stderr, got: {stderr}"
    );
    assert!(
        stderr.contains("export RDM_ROOT="),
        "expected export line on stderr, got: {stderr}"
    );
}

#[test]
#[cfg(feature = "ext-projects")]
fn bootstrap_print_root_fast_forward_reports_only_path() {
    let (source, bare) = make_plan_repo_with_bare();
    let target_parent = TempDir::new().unwrap();
    let target = target_parent.path().join("plan");

    rdm()
        .arg("bootstrap")
        .arg("--plan-repo")
        .arg(bare.path())
        .arg("--path")
        .arg(&target)
        .assert()
        .success();

    // Add a new commit in the source and push it to the bare.
    rdm()
        .arg("--root")
        .arg(source.path())
        .arg("project")
        .arg("create")
        .arg("demo")
        .assert()
        .success();
    rdm()
        .arg("--root")
        .arg(source.path())
        .args(["commit", "-m", "feat: add demo project"])
        .assert()
        .success();
    let status = git_command()
        .args(["-C"])
        .arg(source.path())
        .args(["push", "origin", "HEAD"])
        .status();
    if !status.map(|s| s.success()).unwrap_or(false) {
        let s = git_command()
            .args(["-C"])
            .arg(source.path())
            .args(["push"])
            .arg(bare.path())
            .arg("HEAD:refs/heads/main")
            .status()
            .unwrap();
        assert!(s.success(), "failed to push new commit to bare repo");
    }

    let output = rdm()
        .arg("bootstrap")
        .arg("--plan-repo")
        .arg(bare.path())
        .arg("--path")
        .arg(&target)
        .arg("--print-root")
        .output()
        .unwrap();

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(stdout.trim(), target.display().to_string());
    assert!(
        stderr.contains("Fast-forwarded"),
        "expected fast-forward note on stderr, got: {stderr}"
    );
}

#[test]
fn bootstrap_format_json_emits_structured_status_for_fresh_clone() {
    let (_source, bare) = make_plan_repo_with_bare();
    let target_parent = TempDir::new().unwrap();
    let target = target_parent.path().join("plan");

    let output = rdm()
        .arg("bootstrap")
        .arg("--plan-repo")
        .arg(bare.path())
        .arg("--path")
        .arg(&target)
        .arg("--format")
        .arg("json")
        .output()
        .unwrap();

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    let json: serde_json::Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|e| panic!("stdout not valid JSON: {e}\nstdout: {stdout}"));
    assert_eq!(json["status"], "cloned");
    assert_eq!(json["path"], target.display().to_string());
    assert!(json["commits_merged"].is_null());
}

#[test]
fn bootstrap_format_json_reports_initialized_for_empty_remote_with_init() {
    let bare = make_empty_bare_repo();
    let target_parent = TempDir::new().unwrap();
    let target = target_parent.path().join("plan");

    let output = rdm()
        .arg("bootstrap")
        .arg("--plan-repo")
        .arg(bare.path())
        .arg("--path")
        .arg(&target)
        .arg("--init")
        .arg("--format")
        .arg("json")
        .output()
        .unwrap();

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    let json: serde_json::Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|e| panic!("stdout not valid JSON: {e}\nstdout: {stdout}"));
    assert_eq!(json["status"], "initialized");
    assert_eq!(json["path"], target.display().to_string());
}

#[test]
#[cfg(feature = "ext-projects")]
fn bootstrap_format_json_reports_fast_forwarded_with_commits_merged() {
    let (source, bare) = make_plan_repo_with_bare();
    let target_parent = TempDir::new().unwrap();
    let target = target_parent.path().join("plan");

    rdm()
        .arg("bootstrap")
        .arg("--plan-repo")
        .arg(bare.path())
        .arg("--path")
        .arg(&target)
        .assert()
        .success();

    rdm()
        .arg("--root")
        .arg(source.path())
        .arg("project")
        .arg("create")
        .arg("demo")
        .assert()
        .success();
    rdm()
        .arg("--root")
        .arg(source.path())
        .args(["commit", "-m", "feat: add demo project"])
        .assert()
        .success();
    let status = git_command()
        .args(["-C"])
        .arg(source.path())
        .args(["push", "origin", "HEAD"])
        .status();
    if !status.map(|s| s.success()).unwrap_or(false) {
        let s = git_command()
            .args(["-C"])
            .arg(source.path())
            .args(["push"])
            .arg(bare.path())
            .arg("HEAD:refs/heads/main")
            .status()
            .unwrap();
        assert!(s.success(), "failed to push new commit to bare repo");
    }

    let output = rdm()
        .arg("bootstrap")
        .arg("--plan-repo")
        .arg(bare.path())
        .arg("--path")
        .arg(&target)
        .arg("--format")
        .arg("json")
        .output()
        .unwrap();

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    let json: serde_json::Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|e| panic!("stdout not valid JSON: {e}\nstdout: {stdout}"));
    assert_eq!(json["status"], "fast-forwarded");
    assert_eq!(json["path"], target.display().to_string());
    assert_eq!(
        json["commits_merged"].as_u64(),
        Some(1),
        "expected exactly one merged commit, got: {json}"
    );
}

#[test]
fn bootstrap_format_json_reports_up_to_date() {
    let (_source, bare) = make_plan_repo_with_bare();
    let target_parent = TempDir::new().unwrap();
    let target = target_parent.path().join("plan");

    rdm()
        .arg("bootstrap")
        .arg("--plan-repo")
        .arg(bare.path())
        .arg("--path")
        .arg(&target)
        .assert()
        .success();

    let output = rdm()
        .arg("bootstrap")
        .arg("--plan-repo")
        .arg(bare.path())
        .arg("--path")
        .arg(&target)
        .arg("--format")
        .arg("json")
        .output()
        .unwrap();

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    let json: serde_json::Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|e| panic!("stdout not valid JSON: {e}\nstdout: {stdout}"));
    assert_eq!(json["status"], "up-to-date");
    assert_eq!(json["path"], target.display().to_string());
    assert!(json["commits_merged"].is_null());
}

/// A plan repo that was just created: its remote has no branch at all, so
/// there is nothing to pull from.
#[test]
fn bootstrap_again_before_anything_is_pushed_is_up_to_date() {
    let bare = TempDir::new().unwrap();
    git(bare.path(), &["init", "-q", "--bare"]);
    let target_parent = TempDir::new().unwrap();
    let target = target_parent.path().join("plan");
    for (args, status) in [
        (&["--format", "json", "--init"][..], "initialized"),
        (&["--format", "json"], "up-to-date"),
    ] {
        let output = bootstrap(bare.path(), &target).args(args).output().unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{status}: {stderr}");
        let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(json["status"], status);
    }
}

/// `rdm bootstrap` of `url` at `target`.
fn bootstrap(url: &std::path::Path, target: &std::path::Path) -> assert_cmd::Command {
    let mut command = rdm();
    command.arg("bootstrap").arg("--plan-repo").arg(url);
    command.arg("--path").arg(target);
    command
}

/// What `git` prints for `args` in `dir`, trimmed.
#[track_caller]
fn git(dir: &std::path::Path, args: &[&str]) -> String {
    let output = git_command().arg("-C").arg(dir).args(args).output();
    let output = output.unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "git {args:?}: {stderr}");
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}

/// Whether there is a merge to resolve depends on whether the plan repo has
/// uncommitted changes, and what the message says to do has to work.
#[test]
fn bootstrap_says_what_to_do_about_a_conflict() {
    let (source, bare) = make_plan_repo_with_bare();
    let target_parent = TempDir::new().unwrap();
    let target = target_parent.path().join("plan");
    bootstrap(bare.path(), &target).assert().success();
    for (clone, text) in [(source.path(), "theirs"), (&target, "ours")] {
        std::fs::write(clone.join("notes.md"), text).unwrap();
        git(clone, &["add", "notes.md"]);
        git(clone, &["commit", "-q", "-m", text]);
    }
    let at = format!("rdm --root \"{}\"", target.display());
    let url = bare.path().to_str().unwrap();
    git(source.path(), &["push", "-q", url, "HEAD:refs/heads/main"]);
    let ours = git(&target, &["rev-parse", "HEAD"]);
    std::fs::write(target.join("draft.md"), "draft").unwrap();

    // What is uncommitted keeps the merge from starting, every time.
    for _ in 0..2 {
        bootstrap(bare.path(), &target)
            .assert()
            .failure()
            .stderr(predicate::str::contains("notes.md"))
            .stderr(predicate::str::contains("Nothing was changed"))
            .stderr(predicate::str::contains("commit or discard"))
            .stderr(predicate::str::contains(format!(
                "`{at} remote pull origin`"
            )));
        assert_eq!(git(&target, &["status", "--porcelain"]), "?? draft.md");
        assert_eq!(git(&target, &["rev-parse", "HEAD"]), ours);
    }

    std::fs::remove_file(target.join("draft.md")).unwrap();
    bootstrap(bare.path(), &target)
        .assert()
        .failure()
        .stderr(predicate::str::contains("notes.md"))
        .stderr(predicate::str::contains("Nothing was changed").not())
        .stderr(predicate::str::contains(format!("`{at} resolve <file>`")));
    assert_eq!(git(&target, &["status", "--porcelain"]), "AA notes.md");
    std::fs::write(target.join("notes.md"), "both").unwrap();
    rdm()
        .arg("--root")
        .arg(&target)
        .args(["resolve", "notes.md"])
        .assert()
        .success();
    bootstrap(bare.path(), &target)
        .assert()
        .success()
        .stdout(predicate::str::contains("Already up to date"));
}

#[test]
fn bootstrap_format_json_reports_no_remote() {
    let target_parent = TempDir::new().unwrap();
    let target = target_parent.path().join("plan");

    rdm()
        .arg("--root")
        .arg(&target)
        .arg("init")
        .assert()
        .success();

    let output = rdm()
        .arg("bootstrap")
        .arg("--plan-repo")
        .arg("https://example.invalid/unused.git")
        .arg("--path")
        .arg(&target)
        .arg("--format")
        .arg("json")
        .output()
        .unwrap();

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    let json: serde_json::Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|e| panic!("stdout not valid JSON: {e}\nstdout: {stdout}"));
    assert_eq!(json["status"], "no-remote");
    assert_eq!(json["path"], target.display().to_string());
    assert!(json["commits_merged"].is_null());
}

#[test]
fn bootstrap_format_table_rejected() {
    let target_parent = TempDir::new().unwrap();
    let target = target_parent.path().join("plan");

    rdm()
        .arg("bootstrap")
        .arg("--plan-repo")
        .arg("https://example.invalid/unused.git")
        .arg("--path")
        .arg(&target)
        .arg("--format")
        .arg("table")
        .assert()
        .failure()
        .stderr(predicate::str::contains("not supported for 'bootstrap'"))
        .stderr(predicate::str::contains("--format json"));
}

#[test]
fn bootstrap_format_markdown_rejected() {
    let target_parent = TempDir::new().unwrap();
    let target = target_parent.path().join("plan");

    rdm()
        .arg("bootstrap")
        .arg("--plan-repo")
        .arg("https://example.invalid/unused.git")
        .arg("--path")
        .arg(&target)
        .arg("--format")
        .arg("markdown")
        .assert()
        .failure()
        .stderr(predicate::str::contains("not supported for 'bootstrap'"))
        .stderr(predicate::str::contains("--format json"));
}

#[test]
#[cfg(feature = "ext-projects")]
fn bootstrap_ambient_global_default_format_table_does_not_reject_unflagged_run() {
    let (_source, bare) = make_plan_repo_with_bare();
    let xdg = TempDir::new().unwrap();
    let target_parent = TempDir::new().unwrap();
    let target = target_parent.path().join("plan");

    // Write default_format = "table" into global config via `config set --global`.
    rdm()
        .env("HOME", xdg.path())
        .env("XDG_CONFIG_HOME", xdg.path())
        .args(["config", "set", "default_format", "table", "--global"])
        .assert()
        .success();

    // Unflagged bootstrap invocation — no --format on the command line, no
    // --root — the ambient root falls back to the sandbox's default data dir,
    // unrelated to --path/target. Must NOT trigger the table/markdown rejection.
    rdm()
        .env("HOME", xdg.path())
        .env("XDG_CONFIG_HOME", xdg.path())
        .arg("bootstrap")
        .arg("--plan-repo")
        .arg(bare.path())
        .arg("--path")
        .arg(&target)
        .assert()
        .success()
        .stdout(predicate::str::contains("Plan repo ready at"));
}

#[test]
fn bootstrap_ambient_env_rdm_format_table_does_not_reject_unflagged_run() {
    let (_source, bare) = make_plan_repo_with_bare();
    let xdg = TempDir::new().unwrap();
    let target_parent = TempDir::new().unwrap();
    let target = target_parent.path().join("plan");

    rdm()
        .env("HOME", xdg.path())
        .env("XDG_CONFIG_HOME", xdg.path())
        .env("RDM_FORMAT", "table")
        .arg("bootstrap")
        .arg("--plan-repo")
        .arg(bare.path())
        .arg("--path")
        .arg(&target)
        .assert()
        .success()
        .stdout(predicate::str::contains("Plan repo ready at"));
}

#[test]
fn bootstrap_print_root_overrides_format_json() {
    let (_source, bare) = make_plan_repo_with_bare();
    let target_parent = TempDir::new().unwrap();
    let target = target_parent.path().join("plan");

    let output = rdm()
        .arg("bootstrap")
        .arg("--plan-repo")
        .arg(bare.path())
        .arg("--path")
        .arg(&target)
        .arg("--print-root")
        .arg("--format")
        .arg("json")
        .output()
        .unwrap();

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(stdout.trim(), target.display().to_string());
    assert!(!stdout.trim_start().starts_with('{'));
    assert!(serde_json::from_str::<serde_json::Value>(stdout.trim()).is_err());
}

#[test]
fn bootstrap_print_root_overrides_format_table() {
    let (_source, bare) = make_plan_repo_with_bare();
    let target_parent = TempDir::new().unwrap();
    let target = target_parent.path().join("plan");

    let output = rdm()
        .arg("bootstrap")
        .arg("--plan-repo")
        .arg(bare.path())
        .arg("--path")
        .arg(&target)
        .arg("--print-root")
        .arg("--format")
        .arg("table")
        .output()
        .unwrap();

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(stdout.trim(), target.display().to_string());
}

#[test]
fn bootstrap_doctor_ignores_print_root_and_format_flags() {
    let xdg = TempDir::new().unwrap();
    let output = rdm()
        .env("XDG_CONFIG_HOME", xdg.path())
        .env("XDG_DATA_HOME", xdg.path())
        .env("HOME", xdg.path())
        .arg("bootstrap")
        .arg("--print-root")
        .arg("--format")
        .arg("json")
        .arg("doctor")
        .output()
        .unwrap();

    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        combined.contains("rdm bootstrap doctor"),
        "expected doctor checklist output, got: {combined}"
    );
    assert!(
        serde_json::from_str::<serde_json::Value>(&combined).is_err(),
        "doctor output should not be JSON, got: {combined}"
    );
}

/// `bootstrap --init` must work with no ambient git identity at all — a CI
/// runner, a fresh container. The repo it commits into came from `git clone`,
/// so unlike an `rdm init` repo it carries no local `[user]` fallback in
/// `.git/config`; the identity has to come from rdm itself. `gix`'s plain
/// `edit_reference` resolves the reflog committer from git config alone and
/// fails the whole HEAD update with "the reflog could not be created or
/// updated" when nothing is set, which is exactly how this reached CI.
#[test]
fn bootstrap_init_commits_with_no_ambient_git_identity() {
    let bare = make_empty_bare_repo();
    let target_parent = TempDir::new().unwrap();
    let target = target_parent.path().join("plan");

    let mut cmd = rdm();
    // The sandbox already hides both git config files; its identity is the
    // only other source of one.
    cmd.env_remove("GIT_AUTHOR_NAME")
        .env_remove("GIT_AUTHOR_EMAIL")
        .env_remove("GIT_COMMITTER_NAME")
        .env_remove("GIT_COMMITTER_EMAIL");
    let output = cmd
        .arg("bootstrap")
        .arg("--plan-repo")
        .arg(bare.path())
        .arg("--path")
        .arg(&target)
        .arg("--init")
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "bootstrap --init failed without an ambient git identity: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(target.join("rdm.toml").exists());

    // The reflog is the half that used to fail, so assert it actually moved
    // and carries rdm's own fallback identity.
    let entries = std::fs::read_to_string(target.join(".git/logs/HEAD")).unwrap();
    assert!(
        entries.contains("rdm: initialize plan repo via bootstrap --init"),
        "HEAD reflog missing the bootstrap commit entry: {entries}"
    );
    assert!(
        entries.contains("rdm@localhost"),
        "reflog entry not attributed to rdm's fallback identity: {entries}"
    );
}
