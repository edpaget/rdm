use assert_cmd::Command;
use predicates::prelude::*;
use std::fs;
use tempfile::TempDir;

#[path = "support/every_status.rs"]
mod every_status;

fn rdm() -> Command {
    let mut cmd = Command::cargo_bin("rdm").unwrap();
    // Isolate from host global config (e.g. default_format = "json").
    cmd.env("XDG_CONFIG_HOME", "/dev/null/nonexistent");
    cmd
}

fn init_with_project(dir: &TempDir) {
    rdm()
        .arg("--root")
        .arg(dir.path())
        .arg("init")
        .assert()
        .success();
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["project", "create", "fbm", "--title", "FBM"])
        .assert()
        .success();
}

/// Without `--format`, `roadmap create` prints exactly the confirmation line.
#[test]
fn roadmap_create_human_output_is_exact() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "create",
            "two-way",
            "--title",
            "Two-Way Players",
            "--no-edit",
            "--project",
            "fbm",
        ])
        .assert()
        .success()
        .stdout(
            "Created roadmap 'two-way' in project 'fbm'.\n\n\
             Next: rdm roadmap show two-way --project fbm\n",
        );
}

#[test]
fn roadmap_create_and_show() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "create",
            "two-way",
            "--title",
            "Two-Way Players",
            "--project",
            "fbm",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("Created roadmap 'two-way'"));

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["roadmap", "show", "two-way", "--project", "fbm"])
        .assert()
        .success()
        .stdout(
            predicate::str::contains("Two-Way Players")
                .and(predicate::str::contains("No phases yet.")),
        );
}

#[test]
fn roadmap_show_with_phases() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "create",
            "two-way",
            "--title",
            "Two-Way Players",
            "--project",
            "fbm",
        ])
        .assert()
        .success();

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "phase",
            "create",
            "core",
            "--title",
            "Core Valuation",
            "--roadmap",
            "two-way",
            "--project",
            "fbm",
        ])
        .assert()
        .success();

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["roadmap", "show", "two-way", "--project", "fbm"])
        .assert()
        .success()
        .stdout(
            predicate::str::contains("0/1 phases done")
                .and(predicate::str::contains("Core Valuation")),
        );
}

#[test]
fn roadmap_list() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "create",
            "two-way",
            "--title",
            "Two-Way Players",
            "--project",
            "fbm",
        ])
        .assert()
        .success();

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "create",
            "draft",
            "--title",
            "Draft Strategy",
            "--project",
            "fbm",
        ])
        .assert()
        .success();

    let assert = rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["roadmap", "list", "--project", "fbm"])
        .assert()
        .success();

    let stdout = String::from_utf8(assert.get_output().stdout.clone()).unwrap();
    assert!(stdout.contains("two-way") && stdout.contains("Two-Way Players"));
    assert!(stdout.contains("draft") && stdout.contains("Draft Strategy"));
}

#[test]
fn roadmap_list_empty() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["roadmap", "list", "--project", "fbm"])
        .assert()
        .success()
        .stdout(predicate::str::contains("No roadmaps found."));
}

#[test]
fn roadmap_list_with_progress() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "create",
            "two-way",
            "--title",
            "Two-Way Players",
            "--project",
            "fbm",
        ])
        .assert()
        .success();

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "phase",
            "create",
            "core",
            "--title",
            "Core",
            "--roadmap",
            "two-way",
            "--project",
            "fbm",
        ])
        .assert()
        .success();

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "phase",
            "create",
            "ui",
            "--title",
            "UI",
            "--roadmap",
            "two-way",
            "--project",
            "fbm",
        ])
        .assert()
        .success();

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "phase",
            "update",
            "1",
            "--status",
            "done",
            "--roadmap",
            "two-way",
            "--project",
            "fbm",
        ])
        .assert()
        .success();

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["roadmap", "list", "--project", "fbm"])
        .assert()
        .success()
        .stdout(predicate::str::contains("1/2 done"));
}

#[test]
fn roadmap_create_with_body_flag() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "create",
            "two-way",
            "--title",
            "Two-Way Players",
            "--project",
            "fbm",
            "--body",
            "Roadmap body content.",
        ])
        .assert()
        .success();

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["roadmap", "show", "two-way", "--project", "fbm"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Roadmap body content."));
}

#[test]
fn roadmap_show_body_and_no_body() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "create",
            "two-way",
            "--title",
            "Two-Way Players",
            "--project",
            "fbm",
        ])
        .assert()
        .success();

    // Append body text to the roadmap file
    let roadmap_file = dir.path().join("projects/fbm/roadmaps/two-way/roadmap.md");
    let content = fs::read_to_string(&roadmap_file).unwrap();
    fs::write(
        &roadmap_file,
        format!("{content}\n## Overview\n\nBody text here.\n"),
    )
    .unwrap();

    // show includes body
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["roadmap", "show", "two-way", "--project", "fbm"])
        .assert()
        .success()
        .stdout(
            predicate::str::contains("Two-Way Players")
                .and(predicate::str::contains("Body text here.")),
        );

    // show --no-body suppresses body
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "show",
            "two-way",
            "--project",
            "fbm",
            "--no-body",
        ])
        .assert()
        .success()
        .stdout(
            predicate::str::contains("Two-Way Players")
                .and(predicate::str::contains("Body text here.").not()),
        );
}

#[test]
fn roadmap_create_missing_project() {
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
        .args(["roadmap", "create", "slug", "--project", "nope"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("project not found"));
}

#[test]
fn roadmap_create_no_edit_skips_editor() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "create",
            "no-edit-rm",
            "--title",
            "No Edit Roadmap",
            "--project",
            "fbm",
            "--no-edit",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("Created roadmap 'no-edit-rm'"));
}

// -- Priority tests --

#[test]
fn roadmap_create_with_priority() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "create",
            "urgent",
            "--title",
            "Urgent Fix",
            "--priority",
            "high",
            "--project",
            "fbm",
            "--no-edit",
        ])
        .assert()
        .success();

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "--format",
            "json",
            "roadmap",
            "show",
            "urgent",
            "--project",
            "fbm",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"priority\": \"high\""));
}

#[test]
fn roadmap_show_displays_priority_human() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "create",
            "urgent",
            "--title",
            "Urgent",
            "--priority",
            "critical",
            "--project",
            "fbm",
            "--no-edit",
        ])
        .assert()
        .success();

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["roadmap", "show", "urgent", "--project", "fbm"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Priority: critical"));
}

#[test]
fn roadmap_update_priority() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "create",
            "alpha",
            "--title",
            "Alpha",
            "--project",
            "fbm",
            "--no-edit",
        ])
        .assert()
        .success();

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "update",
            "alpha",
            "--priority",
            "critical",
            "--no-edit",
            "--project",
            "fbm",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("Updated roadmap 'alpha'"));

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "--format",
            "json",
            "roadmap",
            "show",
            "alpha",
            "--project",
            "fbm",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"priority\": \"critical\""));
}

#[test]
fn roadmap_update_clear_priority() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "create",
            "alpha",
            "--title",
            "Alpha",
            "--priority",
            "high",
            "--project",
            "fbm",
            "--no-edit",
        ])
        .assert()
        .success();

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "update",
            "alpha",
            "--clear-priority",
            "--no-edit",
            "--project",
            "fbm",
        ])
        .assert()
        .success();

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "--format",
            "json",
            "roadmap",
            "show",
            "alpha",
            "--project",
            "fbm",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("priority").not());
}

#[test]
fn roadmap_list_sort_by_priority() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "create",
            "low-rm",
            "--title",
            "Low",
            "--priority",
            "low",
            "--project",
            "fbm",
            "--no-edit",
        ])
        .assert()
        .success();

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "create",
            "high-rm",
            "--title",
            "High",
            "--priority",
            "high",
            "--project",
            "fbm",
            "--no-edit",
        ])
        .assert()
        .success();

    let assert = rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "--format",
            "json",
            "roadmap",
            "list",
            "--sort",
            "priority",
            "--project",
            "fbm",
        ])
        .assert()
        .success();

    let stdout = String::from_utf8(assert.get_output().stdout.clone()).unwrap();
    let high_pos = stdout.find("high-rm").unwrap();
    let low_pos = stdout.find("low-rm").unwrap();
    assert!(high_pos < low_pos, "high priority should sort before low");
}

#[test]
fn roadmap_list_filter_by_priority() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "create",
            "alpha",
            "--title",
            "Alpha",
            "--priority",
            "high",
            "--project",
            "fbm",
            "--no-edit",
        ])
        .assert()
        .success();

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "create",
            "beta",
            "--title",
            "Beta",
            "--priority",
            "low",
            "--project",
            "fbm",
            "--no-edit",
        ])
        .assert()
        .success();

    let assert = rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "--format",
            "json",
            "roadmap",
            "list",
            "--priority",
            "high",
            "--project",
            "fbm",
        ])
        .assert()
        .success();

    let stdout = String::from_utf8(assert.get_output().stdout.clone()).unwrap();
    assert!(stdout.contains("alpha"));
    assert!(!stdout.contains("beta"));
}

#[test]
fn roadmap_list_archived_rejects_sort_and_priority() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "list",
            "--archived",
            "--sort",
            "priority",
            "--project",
            "fbm",
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains(
            "sort and priority are not supported with archived",
        ));
}

// -- Dependency tests --

fn init_with_two_roadmaps(dir: &TempDir) {
    init_with_project(dir);
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "create",
            "alpha",
            "--title",
            "Alpha",
            "--project",
            "fbm",
            "--no-edit",
        ])
        .assert()
        .success();
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "create",
            "beta",
            "--title",
            "Beta",
            "--project",
            "fbm",
            "--no-edit",
        ])
        .assert()
        .success();
}

#[test]
fn roadmap_depend_and_deps() {
    let dir = TempDir::new().unwrap();
    init_with_two_roadmaps(&dir);

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "depend",
            "beta",
            "--on",
            "alpha",
            "--project",
            "fbm",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "Roadmap 'beta' now depends on: alpha.",
        ));

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["roadmap", "deps", "--project", "fbm"])
        .assert()
        .success()
        .stdout(predicate::str::contains("beta     alpha"));
}

#[test]
fn roadmap_undepend() {
    let dir = TempDir::new().unwrap();
    init_with_two_roadmaps(&dir);

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "depend",
            "beta",
            "--on",
            "alpha",
            "--project",
            "fbm",
        ])
        .assert()
        .success();

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "undepend",
            "beta",
            "--on",
            "alpha",
            "--project",
            "fbm",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "Roadmap 'beta' now depends on no roadmap.",
        ));

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["roadmap", "deps", "--project", "fbm"])
        .assert()
        .success()
        .stdout(predicate::str::contains("No dependencies found."));
}

#[test]
fn roadmap_depend_cycle_rejected() {
    let dir = TempDir::new().unwrap();
    init_with_two_roadmaps(&dir);

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "depend",
            "beta",
            "--on",
            "alpha",
            "--project",
            "fbm",
        ])
        .assert()
        .success();

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "depend",
            "alpha",
            "--on",
            "beta",
            "--project",
            "fbm",
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains("cyclic dependency"));
}

#[test]
fn roadmap_depend_nonexistent_target() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "create",
            "alpha",
            "--title",
            "Alpha",
            "--project",
            "fbm",
            "--no-edit",
        ])
        .assert()
        .success();

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "depend",
            "alpha",
            "--on",
            "nonexistent",
            "--project",
            "fbm",
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains("roadmap not found"));
}

#[test]
fn roadmap_deps_empty() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["roadmap", "deps", "--project", "fbm"])
        .assert()
        .success()
        .stdout(predicate::str::contains("No dependencies found."));
}

// -- Delete tests --

#[test]
fn roadmap_delete_with_force() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "create",
            "alpha",
            "--title",
            "Alpha",
            "--project",
            "fbm",
            "--no-edit",
        ])
        .assert()
        .success();

    // Create a phase so we verify the whole directory is removed
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "phase",
            "create",
            "core",
            "--title",
            "Core",
            "--roadmap",
            "alpha",
            "--project",
            "fbm",
            "--no-edit",
        ])
        .assert()
        .success();

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["roadmap", "delete", "alpha", "--force", "--project", "fbm"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Deleted roadmap 'alpha'"));

    // Verify it's gone from listing
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["roadmap", "list", "--project", "fbm"])
        .assert()
        .success()
        .stdout(predicate::str::contains("No roadmaps found."));
}

#[test]
fn roadmap_delete_without_force_fails() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "create",
            "alpha",
            "--title",
            "Alpha",
            "--project",
            "fbm",
            "--no-edit",
        ])
        .assert()
        .success();

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["roadmap", "delete", "alpha", "--project", "fbm"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("pass force to confirm deletion"));
}

#[test]
fn roadmap_delete_nonexistent() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["roadmap", "delete", "nope", "--force", "--project", "fbm"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("roadmap not found"));
}

#[test]
fn roadmap_show_includes_phase_hint() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "create",
            "two-way",
            "--title",
            "Two-Way Players",
            "--project",
            "fbm",
            "--no-edit",
        ])
        .assert()
        .success();

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "phase",
            "create",
            "core",
            "--title",
            "Core",
            "--roadmap",
            "two-way",
            "--project",
            "fbm",
        ])
        .assert()
        .success();

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["roadmap", "show", "two-way", "--project", "fbm"])
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "Next: rdm phase show core --project fbm --roadmap two-way",
        ));
}

#[test]
fn roadmap_delete_cleans_up_dependencies() {
    let dir = TempDir::new().unwrap();
    init_with_two_roadmaps(&dir);

    // beta depends on alpha
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "depend",
            "beta",
            "--on",
            "alpha",
            "--project",
            "fbm",
        ])
        .assert()
        .success();

    // Delete alpha
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["roadmap", "delete", "alpha", "--force", "--project", "fbm"])
        .assert()
        .success();

    // Verify beta's deps are cleaned up
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["roadmap", "deps", "--project", "fbm"])
        .assert()
        .success()
        .stdout(predicate::str::contains("No dependencies found."));
}

fn head_sha(dir: &std::path::Path) -> String {
    let repo = gix::open(dir).unwrap();
    let mut head = repo.head().unwrap();
    head.peel_to_commit().unwrap().id.to_string()
}

#[test]
fn roadmap_show_at_revision_returns_historical_body() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "create",
            "two-way",
            "--title",
            "Two-Way Players",
            "--project",
            "fbm",
            "--body",
            "original-body-marker",
            "--no-edit",
        ])
        .assert()
        .success();

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["commit", "-m", "seed: create roadmap with original body"])
        .assert()
        .success();

    let old_sha = head_sha(dir.path());

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "update",
            "two-way",
            "--project",
            "fbm",
            "--body",
            "new-body-marker",
            "--no-edit",
        ])
        .assert()
        .success();

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["commit", "-m", "feat: update roadmap body"])
        .assert()
        .success();

    let new_sha = head_sha(dir.path());
    assert_ne!(old_sha, new_sha, "the update commit should have moved HEAD");

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "show",
            "two-way",
            "--project",
            "fbm",
            "--at",
            &old_sha,
        ])
        .assert()
        .success()
        .stdout(
            predicate::str::contains("original-body-marker")
                .and(predicate::str::contains(format!("Revision: {old_sha}")))
                .and(predicate::str::contains("new-body-marker").not()),
        );
}

#[test]
fn roadmap_show_at_unknown_revision_errors() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "create",
            "two-way",
            "--title",
            "Two-Way Players",
            "--project",
            "fbm",
            "--no-edit",
        ])
        .assert()
        .success();

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "show",
            "two-way",
            "--project",
            "fbm",
            "--at",
            "deadbeefdeadbeefdeadbeefdeadbeefdeadbeef",
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains("is not known to the store"));
}

#[test]
fn roadmap_show_at_revision_missing_path_errors() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["commit", "-m", "seed: init plan repo and project"])
        .assert()
        .success();

    // Anchor SHA captured before the roadmap exists.
    let pre_sha = head_sha(dir.path());

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "create",
            "two-way",
            "--title",
            "Two-Way Players",
            "--project",
            "fbm",
            "--no-edit",
        ])
        .assert()
        .success();

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "show",
            "two-way",
            "--project",
            "fbm",
            "--at",
            &pre_sha,
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains("is not present at revision"));
}

#[test]
fn roadmap_update_body_flag_beats_stdin() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "create",
            "two-way",
            "--title",
            "Two-Way",
            "--project",
            "fbm",
        ])
        .assert()
        .success();

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "update",
            "two-way",
            "--project",
            "fbm",
            "--body",
            "inline body wins",
        ])
        .write_stdin("piped body loses")
        .assert()
        .success();

    let file = dir.path().join("projects/fbm/roadmaps/two-way/roadmap.md");
    let content = fs::read_to_string(&file).unwrap();
    assert!(
        content.contains("inline body wins"),
        "expected inline body in file, got: {content}"
    );
    assert!(
        !content.contains("piped body loses"),
        "stdin must be ignored when --body is provided, got: {content}"
    );
}

#[test]
fn roadmap_update_tags_ignores_stdin() {
    // Regression: a tags-only roadmap update must not consult stdin — feeding a
    // pipe must not clobber the body (and a never-closing pipe must not hang).
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "create",
            "two-way",
            "--title",
            "Two-Way",
            "--project",
            "fbm",
            "--body",
            "Original roadmap body.",
        ])
        .assert()
        .success();

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "update",
            "two-way",
            "--project",
            "fbm",
            "--tags",
            "audit",
            "--no-edit",
        ])
        .write_stdin("SNEAKY STDIN BODY")
        .assert()
        .success();

    let file = dir.path().join("projects/fbm/roadmaps/two-way/roadmap.md");
    let content = fs::read_to_string(&file).unwrap();
    assert!(
        content.contains("Original roadmap body."),
        "tags-only update must preserve the existing body, got: {content}"
    );
    assert!(
        !content.contains("SNEAKY STDIN BODY"),
        "tags-only update must not read stdin into the body, got: {content}"
    );
}

/// Body content covering the reported hang triggers: backticks, em-dash,
/// curly quotes/ellipsis, shell metacharacters, and a literal `--no-edit`
/// substring embedded in the value (not passed as a separate flag).
const SPECIAL_BODY: &str = r#"backtick `code` em-dash — curly “quotes” ‘single’ ellipsis … shell $!\;|<>*~&& literal --no-edit here"#;

#[test]
fn roadmap_update_with_special_character_body_content() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "create",
            "two-way",
            "--title",
            "Two-Way",
            "--project",
            "fbm",
        ])
        .assert()
        .success();

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "update",
            "two-way",
            "--project",
            "fbm",
            "--body",
            SPECIAL_BODY,
            "--no-edit",
        ])
        .assert()
        .success();

    let file = dir.path().join("projects/fbm/roadmaps/two-way/roadmap.md");
    let content = fs::read_to_string(&file).unwrap();
    assert!(
        content.contains(SPECIAL_BODY),
        "expected special-character body to round-trip verbatim, got: {content}"
    );
}

#[test]
fn roadmap_create_with_special_character_body_content() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "create",
            "two-way",
            "--title",
            "Two-Way Players",
            "--project",
            "fbm",
            "--body",
            SPECIAL_BODY,
            "--no-edit",
        ])
        .assert()
        .success();

    let file = dir.path().join("projects/fbm/roadmaps/two-way/roadmap.md");
    let content = fs::read_to_string(&file).unwrap();
    assert!(
        content.contains(SPECIAL_BODY),
        "expected special-character body to round-trip verbatim, got: {content}"
    );
}

#[test]
fn roadmap_update_empty_body_refuses_clobber() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "create",
            "two-way",
            "--title",
            "Two-Way",
            "--project",
            "fbm",
            "--body",
            "existing content",
            "--no-edit",
        ])
        .assert()
        .success();

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "update",
            "two-way",
            "--project",
            "fbm",
            "--body",
            "",
            "--no-edit",
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains(
            "refusing to overwrite non-empty body with an empty value",
        ));

    let file = dir.path().join("projects/fbm/roadmaps/two-way/roadmap.md");
    let content = fs::read_to_string(&file).unwrap();
    assert!(
        content.contains("existing content"),
        "body should be unchanged after refused clobber, got: {content}"
    );
}

#[test]
fn roadmap_update_clear_body_succeeds() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "create",
            "two-way",
            "--title",
            "Two-Way",
            "--project",
            "fbm",
            "--body",
            "existing content",
            "--no-edit",
        ])
        .assert()
        .success();

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "update",
            "two-way",
            "--project",
            "fbm",
            "--clear-body",
            "--no-edit",
        ])
        .assert()
        .success();

    let file = dir.path().join("projects/fbm/roadmaps/two-way/roadmap.md");
    let content = fs::read_to_string(&file).unwrap();
    assert!(
        !content.contains("existing content"),
        "body should be empty after --clear-body, got: {content}"
    );
}

#[test]
fn roadmap_update_empty_body_ok_when_already_empty() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "create",
            "two-way",
            "--title",
            "Two-Way",
            "--project",
            "fbm",
        ])
        .assert()
        .success();

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "update",
            "two-way",
            "--project",
            "fbm",
            "--body",
            "",
            "--no-edit",
        ])
        .assert()
        .success();
}

#[test]
fn roadmap_update_clear_body_conflicts_with_body_flag() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "create",
            "two-way",
            "--title",
            "Two-Way",
            "--project",
            "fbm",
        ])
        .assert()
        .success();

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "update",
            "two-way",
            "--project",
            "fbm",
            "--body",
            "x",
            "--clear-body",
            "--no-edit",
        ])
        .assert()
        .failure();
}

#[test]
fn roadmap_update_title_renames_in_place() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "create",
            "two-way",
            "--title",
            "Old Title",
            "--project",
            "fbm",
        ])
        .assert()
        .success();

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "update",
            "two-way",
            "--title",
            "New Title",
            "--project",
            "fbm",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("Updated roadmap 'two-way'"));

    // The new title is reflected via `show`; the slug is unchanged.
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["roadmap", "show", "two-way", "--project", "fbm"])
        .assert()
        .success()
        .stdout(predicate::str::contains("New Title").and(predicate::str::contains("two-way")));
}

#[test]
fn roadmap_update_empty_title_rejected() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "create",
            "two-way",
            "--title",
            "Keep Me",
            "--project",
            "fbm",
        ])
        .assert()
        .success();

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "update",
            "two-way",
            "--title",
            "   ",
            "--project",
            "fbm",
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains("title cannot be empty"));

    // Title is untouched after the rejected update.
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["roadmap", "show", "two-way", "--project", "fbm"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Keep Me"));
}

fn create_tagged_roadmap(dir: &TempDir, slug: &str, title: &str, tags: &str) {
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "create",
            slug,
            "--title",
            title,
            "--project",
            "fbm",
            "--tags",
            tags,
            "--no-edit",
        ])
        .assert()
        .success();
}

fn create_plain_roadmap(dir: &TempDir, slug: &str, title: &str) {
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "create",
            slug,
            "--title",
            title,
            "--project",
            "fbm",
            "--no-edit",
        ])
        .assert()
        .success();
}

#[test]
fn roadmap_list_filter_by_tag() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);
    create_tagged_roadmap(&dir, "auth-rm", "Auth", "auth");
    create_plain_roadmap(&dir, "misc-rm", "Misc");

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["roadmap", "list", "--project", "fbm", "--tag", "auth"])
        .assert()
        .success()
        .stdout(predicate::str::contains("auth-rm").and(predicate::str::contains("misc-rm").not()));
}

#[test]
fn roadmap_list_multi_tag_is_and() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);
    create_tagged_roadmap(&dir, "both-rm", "Both", "bug,ui");
    create_tagged_roadmap(&dir, "bug-only-rm", "Bug only", "bug");
    create_tagged_roadmap(&dir, "ui-only-rm", "UI only", "ui");

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "list",
            "--project",
            "fbm",
            "--tag",
            "bug",
            "--tag",
            "ui",
        ])
        .assert()
        .success()
        .stdout(
            predicate::str::contains("both-rm")
                .and(predicate::str::contains("bug-only-rm").not())
                .and(predicate::str::contains("ui-only-rm").not()),
        );
}

#[test]
fn roadmap_list_no_tag_flag_is_noop() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);
    create_tagged_roadmap(&dir, "auth-rm", "Auth", "auth");
    create_plain_roadmap(&dir, "misc-rm", "Misc");

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["roadmap", "list", "--project", "fbm"])
        .assert()
        .success()
        .stdout(predicate::str::contains("auth-rm").and(predicate::str::contains("misc-rm")));
}

#[test]
fn roadmap_list_tag_filter_with_no_match_prints_empty_state() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);
    create_tagged_roadmap(&dir, "auth-rm", "Auth", "auth");

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["roadmap", "list", "--project", "fbm", "--tag", "nope"])
        .assert()
        .success()
        .stdout(predicate::str::contains("No roadmaps found."));
}

#[test]
fn roadmap_list_tag_filter_applies_to_archived() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);
    create_tagged_roadmap(&dir, "auth-rm", "Auth", "auth");
    create_plain_roadmap(&dir, "misc-rm", "Misc");

    for slug in ["auth-rm", "misc-rm"] {
        rdm()
            .arg("--root")
            .arg(dir.path())
            .args(["roadmap", "archive", slug, "--project", "fbm"])
            .assert()
            .success();
    }

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "list",
            "--project",
            "fbm",
            "--archived",
            "--tag",
            "auth",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("auth-rm").and(predicate::str::contains("misc-rm").not()));
}

#[test]
fn roadmap_list_shows_tags_suffix_when_tagged() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);
    create_tagged_roadmap(&dir, "tagged-rm", "Tagged", "bug,ui");
    create_plain_roadmap(&dir, "plain-rm", "Plain");

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["roadmap", "list", "--project", "fbm"])
        .assert()
        .success()
        // The roadmap list is a table: a tags column appears once a listed
        // roadmap is tagged.
        .stdout(predicate::str::contains("Tags").and(predicate::str::contains("bug, ui")));
}

#[test]
fn roadmap_list_markdown_shows_tags_column_when_tagged() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);
    create_tagged_roadmap(&dir, "tagged-rm", "Tagged", "bug,ui");

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "--format",
            "markdown",
            "roadmap",
            "list",
            "--project",
            "fbm",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("Tags").and(predicate::str::contains("bug, ui")));
}

/// The roadmap's tags as read back via `roadmap show --format json`; an
/// absent or null `tags` field reads as no tags.
fn roadmap_tags(dir: &TempDir, slug: &str) -> Vec<String> {
    let output = rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "show",
            slug,
            "--project",
            "fbm",
            "--format",
            "json",
            "--no-body",
        ])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let json: serde_json::Value = serde_json::from_slice(&output).unwrap();
    json.get("tags")
        .and_then(|t| t.as_array())
        .map(|a| a.iter().map(|v| v.as_str().unwrap().to_string()).collect())
        .unwrap_or_default()
}

#[test]
fn roadmap_tags_normalize_on_create_and_edit_incrementally_on_update() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "create",
            "tagged",
            "--title",
            "Tagged",
            "--tags",
            "a, ,b,needs-plan-review",
            "--no-edit",
            "--project",
            "fbm",
        ])
        .assert()
        .success();
    assert_eq!(
        roadmap_tags(&dir, "tagged"),
        ["a", "b", "needs-plan-review"]
    );

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "update",
            "tagged",
            "--add-tag",
            "c",
            "--remove-tag",
            "a,b",
            "--no-edit",
            "--project",
            "fbm",
        ])
        .assert()
        .success();
    assert_eq!(roadmap_tags(&dir, "tagged"), ["needs-plan-review", "c"]);
}

#[test]
fn roadmap_show_json_reports_progress_counting_wont_fix_as_done() {
    let dir = every_status::seed();
    let show = every_status::json(
        dir.path(),
        &[
            "roadmap",
            "show",
            "busy",
            "--project",
            "acme",
            "--format",
            "json",
        ],
    );
    let terminal = every_status::PHASE_STATUSES
        .iter()
        .filter(|s| s.is_terminal())
        .count();
    assert_eq!(
        terminal, 2,
        "the fixture holds one done and one wont-fix phase"
    );
    assert_eq!(show["total_phases"], every_status::PHASE_STATUSES.len());
    assert_eq!(show["done_phases"], terminal);
    assert_eq!(show["progress"], "2/7 done");
}

#[test]
fn roadmap_json_carries_ref_and_review_ref() {
    let dir = every_status::seed();
    let root = dir.path();
    let show = every_status::json(
        root,
        &[
            "roadmap",
            "show",
            "busy",
            "--project",
            "acme",
            "--format",
            "json",
        ],
    );
    assert_eq!(show["ref"], "busy");
    assert_eq!(show["review_ref"], "roadmap/busy");
    let stem = show["phases"][0]["stem"].as_str().unwrap();
    assert_eq!(show["phases"][0]["ref"], format!("busy/{stem}"));
    assert_eq!(
        show["phases"][0]["review_ref"],
        format!("phase/busy/{stem}")
    );

    let list = every_status::json(
        root,
        &["roadmap", "list", "--project", "acme", "--format", "json"],
    );
    let busy = list
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["slug"] == "busy")
        .unwrap();
    assert_eq!(busy["ref"], "busy");
    assert_eq!(busy["review_ref"], "roadmap/busy");

    let created = every_status::json(
        root,
        &[
            "roadmap",
            "create",
            "fresh",
            "--title",
            "Fresh",
            "--project",
            "acme",
            "--no-edit",
            "--format",
            "json",
        ],
    );
    assert_eq!(created["ref"], "fresh");
    assert_eq!(created["review_ref"], "roadmap/fresh");
}
