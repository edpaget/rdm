use predicates::prelude::*;
use tempfile::TempDir;

#[path = "common/sandbox.rs"]
mod sandbox;
use sandbox::rdm;

fn init(dir: &TempDir) {
    rdm()
        .arg("--root")
        .arg(dir.path())
        .arg("init")
        .assert()
        .success();
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["project", "create", "fbm"])
        .assert()
        .success();
}

fn create_task(dir: &TempDir, slug: &str, title: &str) {
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "task",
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
fn performs_zero_writes() {
    let dir = TempDir::new().unwrap();
    init(&dir);
    create_task(&dir, "some-task", "Some Task");

    // Land the setup so `status` starts clean.
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["commit", "-m", "chore(plan): create some-task"])
        .assert()
        .success();

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["backlog", "report", "--project", "fbm"])
        .assert()
        .success();

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["status"])
        .assert()
        .success()
        .stdout(predicate::str::contains("No uncommitted changes."));
}
