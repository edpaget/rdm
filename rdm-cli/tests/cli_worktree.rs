//! Integration tests for `rdm worktree` against separate temp plan + project
//! repos. Commands are run with `.current_dir(project_repo)` so the project
//! repo is discovered from CWD, the way a user would invoke them.

use assert_cmd::Command;
use predicates::prelude::*;
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

#[path = "common/sandbox.rs"]
mod sandbox;
use sandbox::git_test_support::{self, git};
use sandbox::rdm_with_host_git_config as rdm;

#[path = "cli_worktree/keeping.rs"]
mod keeping;
#[path = "cli_worktree/landing.rs"]
mod landing;
#[path = "cli_worktree/removing.rs"]
mod removing;
#[path = "cli_worktree/shared.rs"]
mod shared;

/// A plan repo with a project, one roadmap and one phase, plus a task.
fn init_plan_repo() -> TempDir {
    let dir = TempDir::new().unwrap();
    rdm()
        .arg("--root")
        .arg(dir.path())
        .arg("init")
        .assert()
        .success();
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["project", "create", "demo"])
        .assert()
        .success();
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "create",
            "my-roadmap",
            "--title",
            "My Roadmap",
            "--project",
            "demo",
        ])
        .assert()
        .success();
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "phase",
            "create",
            "foo",
            "--title",
            "Phase One",
            "--number",
            "1",
            "--no-edit",
            "--roadmap",
            "my-roadmap",
            "--project",
            "demo",
        ])
        .assert()
        .success();
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "task",
            "create",
            "fix-bug",
            "--title",
            "Fix bug",
            "--no-edit",
            "--project",
            "demo",
        ])
        .assert()
        .success();
    dir
}

/// A temp project repo whose git root is a **subdirectory** of the `TempDir`.
///
/// `rdm worktree add` places a worktree at
/// `repo_root.parent()/<name>__worktrees/<item>` — a sibling of the repo. If
/// the repo root were the `TempDir` itself that sibling would land in the
/// system temp directory and outlive `TempDir::drop`, leaking a populated git
/// worktree on every run. Rooting the repo one level down keeps the sibling
/// inside the `TempDir`, so it is removed with everything else.
struct SourceRepo {
    _dir: TempDir,
    root: PathBuf,
}

impl SourceRepo {
    fn path(&self) -> &Path {
        &self.root
    }
}

/// A project (code) repo with one commit on `main`.
fn init_project_repo() -> SourceRepo {
    let dir = TempDir::new().unwrap();
    let root = dir.path().join("repo");
    fs::create_dir_all(&root).unwrap();
    git(&root, &["init", "-b", "main"]);
    fs::write(root.join("README.md"), "# project").unwrap();
    git(&root, &["add", "."]);
    git(&root, &["commit", "-m", "initial"]);
    SourceRepo { _dir: dir, root }
}

/// Builds an `rdm worktree` command rooted at `plan`, running in `project`.
fn worktree_cmd(plan: &TempDir, project: &SourceRepo) -> Command {
    let mut cmd = rdm();
    cmd.arg("--root")
        .arg(plan.path())
        .current_dir(project.path())
        .arg("worktree");
    cmd
}

/// Builds an `rdm worktree` command rooted at `plan`, running in an arbitrary
/// `cwd` — used when the invoking checkout is a linked worktree rather than
/// the project's main working tree.
fn worktree_cmd_at(plan: &TempDir, cwd: &Path) -> Command {
    let mut cmd = rdm();
    cmd.arg("--root")
        .arg(plan.path())
        .current_dir(cwd)
        .arg("worktree");
    cmd
}

#[test]
fn add_prints_path_and_is_idempotent() {
    let plan = init_plan_repo();
    let project = init_project_repo();

    let assert = worktree_cmd(&plan, &project)
        .args(["add", "task/fix-bug", "--project", "demo"])
        .assert()
        .success();
    let path = String::from_utf8_lossy(&assert.get_output().stdout)
        .trim()
        .to_string();
    assert!(Path::new(&path).exists(), "printed path should exist");

    // Second add is idempotent: same path, exit 0.
    worktree_cmd(&plan, &project)
        .args(["add", "task/fix-bug", "--project", "demo"])
        .assert()
        .success()
        .stdout(predicate::str::contains(&path));
}

#[test]
fn current_reports_item_from_inside_worktree() {
    let plan = init_plan_repo();
    let project = init_project_repo();

    let assert = worktree_cmd(&plan, &project)
        .args(["add", "task/fix-bug", "--project", "demo"])
        .assert()
        .success();
    let wt_path = String::from_utf8_lossy(&assert.get_output().stdout)
        .trim()
        .to_string();

    // `worktree current` run from INSIDE the created worktree reports the item.
    let assert = rdm()
        .arg("--root")
        .arg(plan.path())
        .current_dir(&wt_path)
        .args(["worktree", "current", "--format", "json"])
        .assert()
        .success();
    let v: serde_json::Value =
        serde_json::from_slice(&assert.get_output().stdout).expect("valid json");
    assert_eq!(v["item"], "task/fix-bug");
    assert_eq!(v["branch"], "task/fix-bug");
    assert_eq!(v["rdm_managed"], true);
}

#[test]
fn current_is_null_from_main_checkout() {
    let plan = init_plan_repo();
    let project = init_project_repo();

    // Text: main checkout on `main` is not an item context.
    worktree_cmd(&plan, &project)
        .args(["current"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Not in an rdm worktree."));

    // JSON: null, machine-clean.
    let assert = worktree_cmd(&plan, &project)
        .args(["current", "--format", "json"])
        .assert()
        .success();
    let v: serde_json::Value =
        serde_json::from_slice(&assert.get_output().stdout).expect("valid json");
    assert!(v.is_null(), "expected null, got {v}");
}

#[test]
fn add_json_format_parses() {
    let plan = init_plan_repo();
    let project = init_project_repo();

    let assert = worktree_cmd(&plan, &project)
        .args([
            "add",
            "task/fix-bug",
            "--project",
            "demo",
            "--format",
            "json",
        ])
        .assert()
        .success();
    let v: serde_json::Value =
        serde_json::from_slice(&assert.get_output().stdout).expect("valid json");
    assert_eq!(v["item"], "task/fix-bug");
    assert_eq!(v["branch"], "task/fix-bug");
    assert_eq!(v["created"], true);
    assert!(v["path"].as_str().unwrap().contains("__worktrees"));
}

#[test]
fn add_resolves_phase_by_number() {
    let plan = init_plan_repo();
    let project = init_project_repo();

    worktree_cmd(&plan, &project)
        .args([
            "add",
            "my-roadmap/1",
            "--project",
            "demo",
            "--format",
            "json",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"my-roadmap/foo\""))
        .stdout(predicate::str::contains("phase/my-roadmap/foo"));
}

#[test]
fn add_unknown_item_fails_cleanly() {
    let plan = init_plan_repo();
    let project = init_project_repo();

    worktree_cmd(&plan, &project)
        .args(["add", "my-roadmap/nope", "--project", "demo"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("not found"));

    // No worktree should have been created.
    worktree_cmd(&plan, &project)
        .arg("list")
        .assert()
        .success()
        .stdout(predicate::str::contains("No rdm worktrees"));
}

#[test]
fn list_shows_dirty_flag() {
    let plan = init_plan_repo();
    let project = init_project_repo();

    let assert = worktree_cmd(&plan, &project)
        .args(["add", "task/fix-bug", "--project", "demo"])
        .assert()
        .success();
    let path = String::from_utf8_lossy(&assert.get_output().stdout)
        .trim()
        .to_string();

    // Clean worktree.
    worktree_cmd(&plan, &project)
        .args(["list", "--format", "json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"dirty\": false"));

    // Dirty it.
    fs::write(Path::new(&path).join("scratch.txt"), "wip").unwrap();
    worktree_cmd(&plan, &project)
        .args(["list", "--format", "json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"dirty\": true"));
}

#[test]
fn remove_guards_dirty_then_force() {
    let plan = init_plan_repo();
    let project = init_project_repo();

    let assert = worktree_cmd(&plan, &project)
        .args(["add", "task/fix-bug", "--project", "demo"])
        .assert()
        .success();
    let path = String::from_utf8_lossy(&assert.get_output().stdout)
        .trim()
        .to_string();
    fs::write(Path::new(&path).join("scratch.txt"), "wip").unwrap();

    // Dirty remove refused.
    worktree_cmd(&plan, &project)
        .args(["remove", "task/fix-bug", "--project", "demo"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("uncommitted changes"));
    assert!(Path::new(&path).exists());

    // Forced remove succeeds.
    worktree_cmd(&plan, &project)
        .args(["remove", "task/fix-bug", "--force", "--project", "demo"])
        .assert()
        .success();
    assert!(!Path::new(&path).exists());
}

#[test]
fn remove_delete_branch() {
    let plan = init_plan_repo();
    let project = init_project_repo();

    worktree_cmd(&plan, &project)
        .args(["add", "task/fix-bug", "--project", "demo"])
        .assert()
        .success();
    worktree_cmd(&plan, &project)
        .args([
            "remove",
            "task/fix-bug",
            "--delete-branch",
            "--project",
            "demo",
        ])
        .assert()
        .success();

    // Branch is gone.
    let out = git_test_support::git(project.path(), &["branch", "--list", "task/fix-bug"]);
    assert!(out.stdout.is_empty(), "branch should be deleted");
}

#[test]
fn remove_by_phase_number() {
    let plan = init_plan_repo();
    let project = init_project_repo();

    // Add by stem, then remove by the phase-number shorthand.
    worktree_cmd(&plan, &project)
        .args(["add", "my-roadmap/phase-1-foo", "--project", "demo"])
        .assert()
        .success();
    worktree_cmd(&plan, &project)
        .args(["remove", "my-roadmap/1", "--project", "demo"])
        .assert()
        .success();
    worktree_cmd(&plan, &project)
        .arg("list")
        .assert()
        .success()
        .stdout(predicate::str::contains("No rdm worktrees"));
}

#[test]
fn remove_by_legacy_stem_of_a_bare_phase() {
    let plan = init_plan_repo();
    let project = init_project_repo();

    // Phase 1 is stored as `foo.md`: add it by its stem, then remove it by
    // the legacy `phase-<n>-<slug>` spelling.
    worktree_cmd(&plan, &project)
        .args(["add", "my-roadmap/foo", "--project", "demo"])
        .assert()
        .success();
    worktree_cmd(&plan, &project)
        .args(["remove", "my-roadmap/phase-1-foo", "--project", "demo"])
        .assert()
        .success();
    worktree_cmd(&plan, &project)
        .arg("list")
        .assert()
        .success()
        .stdout(predicate::str::contains("No rdm worktrees"));
}

#[test]
fn prune_removes_done_keeps_open() {
    let plan = init_plan_repo();
    let project = init_project_repo();

    // Add a second phase and mark phase 1 done.
    rdm()
        .arg("--root")
        .arg(plan.path())
        .args([
            "phase",
            "create",
            "bar",
            "--title",
            "Phase Two",
            "--number",
            "2",
            "--no-edit",
            "--roadmap",
            "my-roadmap",
            "--project",
            "demo",
        ])
        .assert()
        .success();
    rdm()
        .arg("--root")
        .arg(plan.path())
        .args([
            "phase",
            "update",
            "phase-1-foo",
            "--status",
            "done",
            "--no-edit",
            "--roadmap",
            "my-roadmap",
            "--project",
            "demo",
        ])
        .assert()
        .success();

    // Stand up a worktree for each phase.
    worktree_cmd(&plan, &project)
        .args(["add", "my-roadmap/phase-1-foo", "--project", "demo"])
        .assert()
        .success();
    worktree_cmd(&plan, &project)
        .args(["add", "my-roadmap/phase-2-bar", "--project", "demo"])
        .assert()
        .success();

    // Batch prune removes only the done phase's worktree.
    worktree_cmd(&plan, &project)
        .args(["prune", "--project", "demo"])
        .assert()
        .success()
        .stdout(predicate::str::contains("my-roadmap/foo"));

    // The done one is gone; the open one remains.
    worktree_cmd(&plan, &project)
        .arg("list")
        .assert()
        .success()
        .stdout(predicate::str::contains("my-roadmap/bar"))
        .stdout(predicate::str::contains("my-roadmap/foo").not());
}

/// Stands up a done-phase worktree carrying an unmerged commit on its branch,
/// then returns `(plan, project)`. The done phase is `foo` / branch
/// `phase/my-roadmap/foo`.
fn setup_done_worktree_with_unmerged_branch() -> (TempDir, SourceRepo) {
    let plan = init_plan_repo();
    let project = init_project_repo();

    rdm()
        .arg("--root")
        .arg(plan.path())
        .args([
            "phase",
            "update",
            "phase-1-foo",
            "--status",
            "done",
            "--no-edit",
            "--roadmap",
            "my-roadmap",
            "--project",
            "demo",
        ])
        .assert()
        .success();

    let assert = worktree_cmd(&plan, &project)
        .args(["add", "my-roadmap/phase-1-foo", "--project", "demo"])
        .assert()
        .success();
    let wt_path = String::from_utf8_lossy(&assert.get_output().stdout)
        .trim()
        .to_string();

    // Unmerged commit on the worktree's branch → `git branch -d` will refuse.
    fs::write(Path::new(&wt_path).join("feature.txt"), "work").unwrap();
    git(Path::new(&wt_path), &["add", "."]);
    git(Path::new(&wt_path), &["commit", "-m", "feature work"]);

    (plan, project)
}

#[test]
fn prune_reports_branch_kept_for_unmerged() {
    let (plan, project) = setup_done_worktree_with_unmerged_branch();

    // Prune with --delete-branch (force off): worktree removed, branch retained.
    worktree_cmd(&plan, &project)
        .args(["prune", "--delete-branch", "--project", "demo"])
        .assert()
        .success()
        .stdout(predicate::str::contains("branch kept"))
        .stdout(predicate::str::contains("1 branch kept"));

    // The worktree is gone...
    worktree_cmd(&plan, &project)
        .arg("list")
        .assert()
        .success()
        .stdout(predicate::str::contains("my-roadmap/foo").not());

    // ...but the branch survives.
    let out = git_test_support::git(
        project.path(),
        &["branch", "--list", "phase/my-roadmap/foo"],
    );
    assert!(
        !String::from_utf8_lossy(&out.stdout).trim().is_empty(),
        "unmerged branch should be retained"
    );
}

#[test]
fn prune_json_reports_branch_kept() {
    let (plan, project) = setup_done_worktree_with_unmerged_branch();

    let assert = worktree_cmd(&plan, &project)
        .args([
            "prune",
            "--delete-branch",
            "--project",
            "demo",
            "--format",
            "json",
        ])
        .assert()
        .success();
    let stdout = String::from_utf8_lossy(&assert.get_output().stdout);
    let json: serde_json::Value = serde_json::from_str(&stdout).unwrap();

    assert_eq!(json["branch_kept"], 1);
    assert_eq!(json["removed"], 0);
    assert_eq!(json["results"][0]["action"], "removed-branch-kept");
    let reason = json["results"][0]["reason"].as_str().unwrap();
    assert!(!reason.is_empty(), "per-result reason should be present");
}

#[test]
fn not_a_git_repo_errors() {
    let plan = init_plan_repo();
    // A non-git directory as CWD.
    let bare = TempDir::new().unwrap();

    let mut cmd = rdm();
    cmd.arg("--root")
        .arg(plan.path())
        .current_dir(bare.path())
        .args(["worktree", "add", "task/fix-bug", "--project", "demo"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("not inside a git repository"));
}

#[test]
fn inside_plan_repo_errors() {
    let plan = init_plan_repo();

    // Run from inside the plan repo itself — should be refused.
    let mut cmd = rdm();
    cmd.arg("--root")
        .arg(plan.path())
        .current_dir(plan.path())
        .args(["worktree", "add", "task/fix-bug", "--project", "demo"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("plan repo"));
}

/// Stands up a project repo with a second linked worktree on branch
/// `feature-x` that has diverged from `main` by one commit (`feature.txt`).
/// Returns `(plan, project, wt_dir, feature_path)`; `wt_dir` must be kept
/// alive by the caller for the duration of the test (its `Drop` cleans up
/// the linked worktree's directory).
fn setup_diverged_feature_worktree() -> (TempDir, SourceRepo, TempDir, std::path::PathBuf) {
    let plan = init_plan_repo();
    let project = init_project_repo();

    let wt_dir = TempDir::new().unwrap();
    let feature_path = wt_dir.path().join("feature-wt");

    git(
        project.path(),
        &[
            "worktree",
            "add",
            "-b",
            "feature-x",
            feature_path.to_str().unwrap(),
            "main",
        ],
    );
    fs::write(feature_path.join("feature.txt"), "wip").unwrap();
    git(&feature_path, &["add", "."]);
    git(&feature_path, &["commit", "-m", "feature work"]);

    (plan, project, wt_dir, feature_path)
}

#[test]
fn add_defaults_base_to_invoking_checkout_branch() {
    let (plan, _project, _wt_dir, feature_path) = setup_diverged_feature_worktree();

    // No --base: the new worktree should be based on feature-x, not main, so
    // it should inherit feature.txt.
    let assert = worktree_cmd_at(&plan, &feature_path)
        .args(["add", "task/fix-bug", "--project", "demo"])
        .assert()
        .success();
    let path = String::from_utf8_lossy(&assert.get_output().stdout)
        .trim()
        .to_string();
    assert!(
        Path::new(&path).join("feature.txt").exists(),
        "new worktree should be based on the invoking checkout's branch (feature-x), \
         not main — feature.txt should be present"
    );
}

#[test]
fn add_base_flag_overrides_invoking_branch() {
    let (plan, _project, _wt_dir, feature_path) = setup_diverged_feature_worktree();

    // Explicit --base main should win over the invoking checkout's branch.
    let assert = worktree_cmd_at(&plan, &feature_path)
        .args(["add", "task/fix-bug", "--project", "demo", "--base", "main"])
        .assert()
        .success();
    let path = String::from_utf8_lossy(&assert.get_output().stdout)
        .trim()
        .to_string();
    assert!(
        !Path::new(&path).join("feature.txt").exists(),
        "--base main should override the invoking branch default"
    );
}

#[test]
fn add_detached_head_falls_back_to_head_default() {
    let plan = init_plan_repo();
    let project = init_project_repo();

    let wt_dir = TempDir::new().unwrap();
    let detached_path = wt_dir.path().join("detached-wt");

    git(
        project.path(),
        &[
            "worktree",
            "add",
            "--detach",
            detached_path.to_str().unwrap(),
            "main",
        ],
    );

    // Advance `main` past the detached checkout's commit so the fallback ref
    // (HEAD at the main working tree) is distinguishable from the detached
    // SHA: only a worktree based on the fallback contains `main-only.txt`.
    fs::write(project.path().join("main-only.txt"), "post-detach").unwrap();
    git(project.path(), &["add", "."]);
    git(
        project.path(),
        &["commit", "-m", "advance main past detach"],
    );

    let assert = worktree_cmd_at(&plan, &detached_path)
        .args(["add", "task/fix-bug", "--project", "demo"])
        .assert()
        .success();
    let path = String::from_utf8_lossy(&assert.get_output().stdout)
        .trim()
        .to_string();
    assert!(
        Path::new(&path).join("main-only.txt").exists(),
        "detached HEAD should fall back to the prior default (HEAD at the \
         main working tree), not the detached checkout's own commit"
    );
}

#[test]
fn add_unborn_invoking_branch_falls_back_to_head_default() {
    let plan = init_plan_repo();
    let project = init_project_repo();

    let wt_dir = TempDir::new().unwrap();
    let orphan_path = wt_dir.path().join("orphan-wt");

    // An orphan linked worktree: `git symbolic-ref HEAD` reports the branch
    // name (`scratch`) even though it has no commits, so it cannot be used
    // as a base ref — the add must fall back to the prior HEAD default
    // instead of failing with `fatal: invalid reference: scratch`.
    git(
        project.path(),
        &[
            "worktree",
            "add",
            "--orphan",
            "-b",
            "scratch",
            orphan_path.to_str().unwrap(),
        ],
    );

    let assert = worktree_cmd_at(&plan, &orphan_path)
        .args(["add", "task/fix-bug", "--project", "demo"])
        .assert()
        .success();
    let path = String::from_utf8_lossy(&assert.get_output().stdout)
        .trim()
        .to_string();
    assert!(
        Path::new(&path).join("README.md").exists(),
        "unborn invoking branch should fall back to the prior HEAD default"
    );
}

/// Runs `rdm worktree <args> --format json` rooted at `plan` in `cwd` and
/// parses its stdout.
fn worktree_json(plan: &TempDir, cwd: &Path, args: &[&str]) -> serde_json::Value {
    let assert = worktree_cmd_at(plan, cwd)
        .args(args)
        .args(["--format", "json"])
        .assert()
        .success();
    serde_json::from_slice(&assert.get_output().stdout).expect("valid json")
}

#[test]
fn json_carries_structured_item_fields() {
    let plan = init_plan_repo();
    let project = init_project_repo();

    let task = worktree_json(
        &plan,
        project.path(),
        &["add", "task/fix-bug", "--project", "demo"],
    );
    assert_eq!(task["kind"], "task");
    assert_eq!(task["slug"], "fix-bug");
    assert_eq!(task["ref"], "task/fix-bug");
    assert_eq!(task["review_ref"], "task/fix-bug");
    assert_eq!(task["item"], "task/fix-bug");
    assert_eq!(task["created"], true);

    let roadmap = worktree_json(
        &plan,
        project.path(),
        &["add", "my-roadmap", "--project", "demo"],
    );
    assert_eq!(roadmap["kind"], "roadmap");
    assert_eq!(roadmap["roadmap"], "my-roadmap");
    assert_eq!(roadmap["ref"], "my-roadmap");
    assert_eq!(roadmap["review_ref"], "roadmap/my-roadmap");

    let phase = worktree_json(
        &plan,
        project.path(),
        &["add", "my-roadmap/1", "--project", "demo"],
    );
    assert_eq!(phase["kind"], "phase");
    assert_eq!(phase["roadmap"], "my-roadmap");
    assert_eq!(phase["stem"], "foo");
    assert_eq!(phase["ref"], "my-roadmap/foo");
    assert_eq!(phase["review_ref"], "phase/my-roadmap/foo");

    let list = worktree_json(&plan, project.path(), &["list"]);
    let list = list.as_array().expect("list is an array");
    assert_eq!(list.len(), 3);
    for entry in list {
        assert_eq!(entry["ref"], entry["item"]);
        assert!(entry["kind"].is_string());
        assert_eq!(entry["dirty"], false);
    }

    let wt = PathBuf::from(task["path"].as_str().unwrap());
    let current = worktree_json(&plan, &wt, &["current"]);
    assert_eq!(current["kind"], "task");
    assert_eq!(current["slug"], "fix-bug");
    assert_eq!(current["ref"], "task/fix-bug");
    assert_eq!(current["review_ref"], "task/fix-bug");
    assert_eq!(current["rdm_managed"], true);
}

#[test]
fn current_reports_status_with_a_project() {
    let plan = init_plan_repo();
    let project = init_project_repo();

    let task = worktree_json(
        &plan,
        project.path(),
        &["add", "task/fix-bug", "--project", "demo"],
    );
    let wt = PathBuf::from(task["path"].as_str().unwrap());
    let current = worktree_json(&plan, &wt, &["current", "--project", "demo"]);
    assert_eq!(current["status"], "open");
    assert!(current.get("total_phases").is_none());

    let roadmap = worktree_json(
        &plan,
        project.path(),
        &["add", "my-roadmap", "--project", "demo"],
    );
    let wt = PathBuf::from(roadmap["path"].as_str().unwrap());
    let current = worktree_json(&plan, &wt, &["current", "--project", "demo"]);
    assert_eq!(current["total_phases"], 1);
    assert_eq!(current["done_phases"], 0);
    assert_eq!(current["progress"], "0/1 done");
    assert!(current.get("status").is_none());
}

#[test]
fn current_without_a_project_omits_status() {
    let plan = init_plan_repo();
    let project = init_project_repo();

    let task = worktree_json(
        &plan,
        project.path(),
        &["add", "task/fix-bug", "--project", "demo"],
    );
    let wt = PathBuf::from(task["path"].as_str().unwrap());
    let current = worktree_json(&plan, &wt, &["current"]);
    assert_eq!(current["ref"], "task/fix-bug");
    assert!(current.get("status").is_none());
    assert!(current.get("progress").is_none());
}

#[test]
fn remove_json_prints_the_removed_worktree() {
    let plan = init_plan_repo();
    let project = init_project_repo();

    let added = worktree_json(
        &plan,
        project.path(),
        &["add", "task/fix-bug", "--project", "demo"],
    );
    let removed = worktree_json(
        &plan,
        project.path(),
        &[
            "remove",
            "task/fix-bug",
            "--delete-branch",
            "--project",
            "demo",
        ],
    );
    assert_eq!(removed["item"], "task/fix-bug");
    assert_eq!(removed["ref"], "task/fix-bug");
    assert_eq!(removed["kind"], "task");
    assert_eq!(removed["branch"], "task/fix-bug");
    assert_eq!(removed["branch_deleted"], true);
    let removed_path = PathBuf::from(removed["path"].as_str().unwrap());
    let added_path = PathBuf::from(added["path"].as_str().unwrap());
    assert_eq!(removed_path.file_name(), added_path.file_name());
    assert!(!added_path.exists());

    // As text, what was removed and its branch.
    worktree_cmd(&plan, &project)
        .args(["add", "task/fix-bug", "--project", "demo"])
        .assert()
        .success();
    worktree_cmd(&plan, &project)
        .args(["remove", "task/fix-bug", "--project", "demo"])
        .assert()
        .success()
        .stdout("Removed worktree for task/fix-bug (branch task/fix-bug)\n");
}

/// Frontmatter that does not parse as any document.
const UNPARSEABLE: &str = "---\nphase: [unclosed\n---\n";

/// Writes a plan into `plan`'s `demo` project whose file does not parse,
/// and which names no item a worktree command reads.
fn break_a_plan(plan: &TempDir) {
    let plans = plan.path().join("projects/demo/plans");
    fs::create_dir_all(&plans).unwrap();
    fs::write(plans.join("broken.md"), UNPARSEABLE).unwrap();
}

/// Writes phase 2 of `my-roadmap` (`phase-2-broken`) and a plan, neither of
/// which parses, beside the documents the tests read.
fn break_a_sibling_phase_and_a_plan(plan: &TempDir) {
    fs::write(
        plan.path()
            .join("projects/demo/roadmaps/my-roadmap/phase-2-broken.md"),
        UNPARSEABLE,
    )
    .unwrap();
    break_a_plan(plan);
}

/// `rdm` rooted at `plan`, run in `cwd`.
fn rdm_at(plan: &TempDir, cwd: &Path) -> Command {
    let mut cmd = rdm();
    cmd.arg("--root").arg(plan.path()).current_dir(cwd);
    cmd
}

/// The full HEAD SHA of the checkout at `dir`.
fn head_of(dir: &Path) -> String {
    String::from_utf8(git(dir, &["rev-parse", "HEAD"]).stdout)
        .unwrap()
        .trim()
        .to_string()
}

/// Commits a new `file` in the checkout at `dir`.
fn commit_file(dir: &Path, file: &str) {
    fs::write(dir.join(file), format!("{file}\n")).unwrap();
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-q", "-m", file]);
}

/// `rdm verify run --item <item>` rooted at `plan` in `cwd`, running `pwd`.
fn verify_item(plan: &TempDir, cwd: &Path, item: &str) -> assert_cmd::assert::Assert {
    rdm_at(plan, cwd)
        .env("RDM_DISPATCH_VERIFY", "pwd")
        .args(["verify", "run", "--item", item, "--project", "demo"])
        .assert()
}

#[test]
fn worktree_commands_read_only_the_item_beside_a_malformed_sibling_phase_and_plan() {
    let plan = init_plan_repo();
    let project = init_project_repo();
    rdm_at(&plan, project.path())
        .args([
            "task",
            "update",
            "fix-bug",
            "--status",
            "done",
            "--no-edit",
            "--project",
            "demo",
        ])
        .assert()
        .success();
    break_a_sibling_phase_and_a_plan(&plan);

    for item in ["my-roadmap/phase-1-foo", "my-roadmap"] {
        worktree_cmd(&plan, &project)
            .args(["add", item, "--project", "demo"])
            .assert()
            .success();
    }
    let task = worktree_json(
        &plan,
        project.path(),
        &["add", "task/fix-bug", "--project", "demo"],
    );
    let wt = PathBuf::from(task["path"].as_str().unwrap());
    let current = worktree_json(&plan, &wt, &["current", "--project", "demo"]);
    assert_eq!(current["status"], "done");

    verify_item(&plan, project.path(), "task/fix-bug").success();
    verify_item(&plan, project.path(), "phase/my-roadmap/phase-1-foo").success();

    // The done task is pruned; the roadmap, one of whose phases does not
    // parse, is not done, and neither is its phase 1.
    worktree_cmd(&plan, &project)
        .args(["prune", "--project", "demo"])
        .assert()
        .success()
        .stdout(predicate::str::contains("task/fix-bug"));
    worktree_cmd(&plan, &project)
        .arg("list")
        .assert()
        .success()
        .stdout(predicate::str::contains("task/fix-bug").not())
        .stdout(predicate::str::contains("my-roadmap/foo"));
}

#[test]
fn a_malformed_plan_does_not_break_a_phase_addressed_by_number() {
    let plan = init_plan_repo();
    let project = init_project_repo();
    break_a_plan(&plan);

    let added = worktree_json(
        &plan,
        project.path(),
        &["add", "my-roadmap/1", "--project", "demo"],
    );
    assert_eq!(added["stem"], "foo");
    worktree_cmd(&plan, &project)
        .args(["add", "my-roadmap", "--project", "demo"])
        .assert()
        .success();
    verify_item(&plan, project.path(), "my-roadmap/1").success();
}

#[test]
fn review_source_keeps_the_items_started_head_beside_a_malformed_sibling_phase_and_plan() {
    let plan = init_plan_repo();
    let project = init_project_repo();
    let added = worktree_json(
        &plan,
        project.path(),
        &["add", "my-roadmap", "--project", "demo"],
    );
    let wt = PathBuf::from(added["path"].as_str().unwrap());
    commit_file(&wt, "earlier.rs");
    let started = head_of(&wt);
    rdm_at(&plan, project.path())
        .args([
            "phase",
            "update",
            "1",
            "--roadmap",
            "my-roadmap",
            "--status",
            "in-progress",
            "--start-commit",
            &started,
            "--no-edit",
            "--project",
            "demo",
        ])
        .assert()
        .success();
    commit_file(&wt, "parser.rs");
    break_a_sibling_phase_and_a_plan(&plan);

    let out = rdm_at(&plan, project.path())
        .args([
            "review",
            "source",
            "--on",
            "phase/my-roadmap/phase-1-foo",
            "--project",
            "demo",
            "--format",
            "json",
        ])
        .assert()
        .success();
    let source: serde_json::Value = serde_json::from_slice(&out.get_output().stdout).unwrap();
    assert_eq!(source["base"], started.as_str(), "{source}");
    assert!(source.get("baseNote").is_none(), "{source}");
    assert_eq!(source["changedFiles"], serde_json::json!(["parser.rs"]));
}

#[test]
fn an_item_that_does_not_parse_reports_its_own_error_not_not_found() {
    let plan = init_plan_repo();
    let project = init_project_repo();
    break_a_sibling_phase_and_a_plan(&plan);
    fs::write(
        plan.path().join("projects/demo/tasks/broken-task.md"),
        UNPARSEABLE,
    )
    .unwrap();

    for (item, file) in [
        ("my-roadmap/phase-2-broken", "phase-2-broken.md"),
        // A number is resolved against every phase of its roadmap, one of
        // which does not parse.
        ("my-roadmap/1", "phase-2-broken.md"),
        ("task/broken-task", "broken-task.md"),
    ] {
        worktree_cmd(&plan, &project)
            .args(["add", item, "--project", "demo"])
            .assert()
            .failure()
            .stderr(predicate::str::contains(file))
            .stderr(predicate::str::contains("not found").not())
            .stderr(predicate::str::contains("unknown item").not());
        verify_item(&plan, project.path(), item)
            .code(3)
            .stderr(predicate::str::contains(file))
            .stderr(predicate::str::contains("not found").not());
    }
}

/// `rdm worktree throwaway <id> --head <head> --source <source>` run from
/// `cwd`; its JSON.
fn throwaway_json(
    plan: &TempDir,
    cwd: &Path,
    id: &str,
    head: &str,
    source: &Path,
) -> serde_json::Value {
    let source = source.to_str().unwrap();
    worktree_json(
        plan,
        cwd,
        &["throwaway", id, "--head", head, "--source", source],
    )
}

#[test]
fn throwaway_creates_resets_and_removes_a_worktree_at_a_commit() {
    let plan = init_plan_repo();
    let project = init_project_repo();
    let first = head_of(project.path());
    commit_file(project.path(), "later.txt");

    // Run from outside any repository: `--source` names the project's.
    let elsewhere = TempDir::new().unwrap();
    let made = throwaway_json(&plan, elsewhere.path(), "review-1", &first, project.path());
    assert_eq!(made["id"], "review-1");
    assert_eq!(made["head"], first.as_str());
    assert_eq!(made["created"], true);
    let path = PathBuf::from(made["path"].as_str().unwrap());
    assert_eq!(head_of(&path), first);
    assert!(!path.join("later.txt").exists());

    // The text output is the path alone, here from the current directory.
    fs::write(path.join("README.md"), "edited").unwrap();
    worktree_cmd(&plan, &project)
        .args(["throwaway", "review-1", "--head", &first])
        .assert()
        .success()
        .stdout(format!("{}\n", path.display()));
    assert_eq!(
        fs::read_to_string(path.join("README.md")).unwrap(),
        "# project"
    );

    let remove = |cwd: &Path| worktree_json(&plan, cwd, &["throwaway-remove", "review-1"]);
    // The source may be the throwaway worktree itself.
    assert_eq!(
        remove(&path),
        serde_json::json!({ "id": "review-1", "removed": true })
    );
    assert!(!path.exists());
    assert_eq!(
        remove(project.path()),
        serde_json::json!({ "id": "review-1", "removed": false })
    );
}

#[test]
fn throwaway_refuses_a_bad_id_a_partial_commit_and_the_plan_repo() {
    let plan = init_plan_repo();
    let project = init_project_repo();
    let head = head_of(project.path());
    for (args, message) in [
        (
            ["throwaway", "../x", "--head", &head],
            "not a throwaway worktree id",
        ),
        (
            ["throwaway", "x", "--head", "main"],
            "not the full id of a commit",
        ),
    ] {
        worktree_cmd(&plan, &project)
            .args(args)
            .assert()
            .failure()
            .stderr(predicate::str::contains(message));
    }
    git(plan.path(), &["commit", "--allow-empty", "-m", "seed"]);
    let head = head_of(plan.path());
    for args in [
        &["throwaway", "x", "--head", &head][..],
        &["throwaway-remove", "x"],
    ] {
        worktree_cmd_at(&plan, plan.path())
            .args(args)
            .assert()
            .failure()
            .stderr(predicate::str::contains("is the plan repo"));
    }
}

#[test]
fn a_throwaway_worktree_is_invisible_to_the_other_worktree_commands() {
    let plan = init_plan_repo();
    let project = init_project_repo();
    let item = worktree_json(
        &plan,
        project.path(),
        &["add", "task/fix-bug", "--project", "demo"],
    );
    let item = PathBuf::from(item["path"].as_str().unwrap());
    commit_file(&item, "fix.txt");
    let head = head_of(&item);
    let listed = worktree_json(&plan, project.path(), &["list"]);
    let made = throwaway_json(&plan, &item, "review-1", &head, &item);
    let path = PathBuf::from(made["path"].as_str().unwrap());

    assert_eq!(worktree_json(&plan, project.path(), &["list"]), listed);
    assert!(worktree_json(&plan, &path, &["current"]).is_null());
    worktree_cmd(&plan, &project)
        .args(["remove", path.to_str().unwrap(), "--force"])
        .args(["--project", "demo"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("is not an rdm-managed worktree"));

    // The item's own worktree is still the one a review of it binds.
    let out = rdm_at(&plan, project.path())
        .args(["review", "source", "--on", "task/fix-bug"])
        .args(["--base", "main", "--project", "demo", "--format", "json"])
        .assert()
        .success();
    let source: serde_json::Value = serde_json::from_slice(&out.get_output().stdout).unwrap();
    assert_eq!(source["head"], head.as_str());
    assert_eq!(
        Path::new(source["path"].as_str().unwrap())
            .canonicalize()
            .unwrap(),
        item.canonicalize().unwrap()
    );

    // With the item done, a prune removes its worktree and no other.
    rdm_at(&plan, project.path())
        .args(["task", "update", "fix-bug", "--status", "done"])
        .args(["--no-edit", "--project", "demo"])
        .assert()
        .success();
    let pruned = worktree_json(
        &plan,
        project.path(),
        &["prune", "--force", "--project", "demo"],
    );
    assert_eq!(pruned["results"].as_array().map(Vec::len), Some(1));
    assert_eq!(pruned["removed"], 1);
    assert!(!item.exists());
    assert_eq!(head_of(&path), head);
}
