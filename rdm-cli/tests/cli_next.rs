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

fn create_roadmap(dir: &TempDir, slug: &str) {
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "create",
            slug,
            "--title",
            slug,
            "--project",
            "fbm",
        ])
        .assert()
        .success();
}

fn create_phase(dir: &TempDir, roadmap: &str, slug: &str) {
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "phase",
            "create",
            slug,
            "--title",
            slug,
            "--roadmap",
            roadmap,
            "--project",
            "fbm",
        ])
        .assert()
        .success();
}

fn create_phase_with_estimate(
    dir: &TempDir,
    roadmap: &str,
    slug: &str,
    difficulty: &str,
    model: &str,
) {
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "phase",
            "create",
            slug,
            "--title",
            slug,
            "--roadmap",
            roadmap,
            "--project",
            "fbm",
            "--difficulty",
            difficulty,
            "--model",
            model,
        ])
        .assert()
        .success();
}

fn set_phase_status(dir: &TempDir, roadmap: &str, stem: &str, status: &str) {
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "phase",
            "update",
            stem,
            "--status",
            status,
            "--roadmap",
            roadmap,
            "--project",
            "fbm",
            "--no-edit",
        ])
        .assert()
        .success();
}

#[test]
fn next_fresh_roadmap_prints_phase_one() {
    let dir = TempDir::new().unwrap();
    init(&dir);
    create_roadmap(&dir, "two-way");
    create_phase(&dir, "two-way", "core");

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["next", "--roadmap", "two-way", "--project", "fbm"])
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "Phase: 1 core\nStatus: not-started\n",
        ));
}

#[test]
fn next_fresh_roadmap_json() {
    let dir = TempDir::new().unwrap();
    init(&dir);
    create_roadmap(&dir, "two-way");
    create_phase(&dir, "two-way", "core");

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "next",
            "--roadmap",
            "two-way",
            "--project",
            "fbm",
            "--format",
            "json",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"result\": \"phase\""))
        .stdout(predicate::str::contains("\"stem\": \"core\""))
        .stdout(predicate::str::contains("\"number\": 1"));
}

#[test]
fn next_complete_roadmap_nothing_actionable() {
    let dir = TempDir::new().unwrap();
    init(&dir);
    create_roadmap(&dir, "two-way");
    create_phase(&dir, "two-way", "core");
    set_phase_status(&dir, "two-way", "phase-1-core", "done");

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["next", "--roadmap", "two-way", "--project", "fbm"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Nothing actionable."));

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "next",
            "--roadmap",
            "two-way",
            "--project",
            "fbm",
            "--format",
            "json",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"result\": \"nothing\""));
}

/// Parks a phase with a reason.
fn park(dir: &TempDir, roadmap: &str, stem: &str, reason: &str) {
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["phase", "update", stem, "--status", "blocked"])
        .args(["--reason", reason, "--no-edit"])
        .args(["--roadmap", roadmap, "--project", "fbm"])
        .assert()
        .success();
}

/// What `rdm next` prints for `roadmap` in `format`.
fn next(dir: &TempDir, roadmap: &str, format: &str) -> String {
    let assert = rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["next", "--roadmap", roadmap, "--project", "fbm"])
        .args(["--format", format])
        .assert()
        .success();
    String::from_utf8(assert.get_output().stdout.clone()).unwrap()
}

fn next_json(dir: &TempDir, roadmap: &str) -> serde_json::Value {
    serde_json::from_str(&next(dir, roadmap, "json")).unwrap()
}

/// A plan repo with the roadmap `r`: phase `one` parked, `two` not started.
fn parked_first_phase() -> TempDir {
    let dir = TempDir::new().unwrap();
    init(&dir);
    create_roadmap(&dir, "r");
    create_phase(&dir, "r", "one");
    create_phase(&dir, "r", "two");
    park(&dir, "r", "one", "[code] two tests fail");
    dir
}

#[test]
fn next_stops_at_a_parked_phase() {
    let dir = parked_first_phase();

    assert_eq!(
        next_json(&dir, "r"),
        serde_json::json!({
            "result": "stopped-at-parked-phase",
            "parked": [
                { "number": 1, "stem": "one", "blocked_reason": "[code] two tests fail" }
            ]
        })
    );
    assert_eq!(
        next(&dir, "r", "text"),
        "Stopped at a parked phase.\n\n\
         Parked: 1 one\nBlocked reason: [code] two tests fail\n"
    );
}

#[test]
fn next_goes_on_after_the_parked_phase_is_closed_or_resumed() {
    for (status, number, stem, next_status) in [
        ("wont-fix", 2, "two", "not-started"),
        ("in-progress", 1, "one", "in-progress"),
    ] {
        let dir = parked_first_phase();
        set_phase_status(&dir, "r", "one", status);
        assert_eq!(
            next_json(&dir, "r"),
            serde_json::json!({
                "result": "phase", "roadmap": "r", "number": number, "stem": stem,
                "status": next_status
            }),
            "after {status}"
        );
    }
}

#[test]
fn next_offers_a_phase_that_stands_before_the_parked_one() {
    let dir = TempDir::new().unwrap();
    init(&dir);
    create_roadmap(&dir, "r");
    create_phase(&dir, "r", "one");
    create_phase(&dir, "r", "two");
    park(&dir, "r", "two", "[code] two tests fail");

    assert_eq!(
        next_json(&dir, "r"),
        serde_json::json!({
            "result": "phase", "roadmap": "r", "number": 1, "stem": "one",
            "status": "not-started"
        })
    );
}

#[test]
fn next_blocked_on_unmet_dependency() {
    let dir = TempDir::new().unwrap();
    init(&dir);
    // Dependency roadmap with an open phase.
    create_roadmap(&dir, "dep");
    create_phase(&dir, "dep", "groundwork");
    // Dependent roadmap.
    create_roadmap(&dir, "two-way");
    create_phase(&dir, "two-way", "core");
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "depend",
            "two-way",
            "--on",
            "dep",
            "--project",
            "fbm",
        ])
        .assert()
        .success();

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "next",
            "--roadmap",
            "two-way",
            "--project",
            "fbm",
            "--format",
            "json",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "\"result\": \"blocked-on-dependencies\"",
        ))
        .stdout(predicate::str::contains("dep"));
}

#[test]
fn next_surfaces_difficulty_and_model() {
    let dir = TempDir::new().unwrap();
    init(&dir);
    create_roadmap(&dir, "two-way");
    create_phase_with_estimate(&dir, "two-way", "core", "hard", "large");

    // Text output includes the difficulty/model lines.
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["next", "--roadmap", "two-way", "--project", "fbm"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Difficulty: hard"))
        .stdout(predicate::str::contains("Model: large"));

    // JSON output includes the difficulty/model keys and values.
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "next",
            "--roadmap",
            "two-way",
            "--project",
            "fbm",
            "--format",
            "json",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"difficulty\": \"hard\""))
        .stdout(predicate::str::contains("\"model\": \"large\""));
}

#[test]
fn next_markdown_format_succeeds() {
    let dir = TempDir::new().unwrap();
    init(&dir);
    create_roadmap(&dir, "two-way");
    create_phase(&dir, "two-way", "core");

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "next",
            "--roadmap",
            "two-way",
            "--project",
            "fbm",
            "--format",
            "markdown",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "- **Phase:** 1 core\n- **Status:** not-started\n",
        ));
}

#[test]
fn next_table_format_prints_the_result_as_a_table() {
    let dir = TempDir::new().unwrap();
    init(&dir);
    create_roadmap(&dir, "two-way");
    create_phase(&dir, "two-way", "core");

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "next",
            "--roadmap",
            "two-way",
            "--project",
            "fbm",
            "--format",
            "table",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("core"));
}

#[test]
fn next_without_roadmap_flag_fails() {
    let dir = TempDir::new().unwrap();
    init(&dir);

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["next", "--project", "fbm"])
        .assert()
        .failure()
        // clap's required-argument error, not a project-wide scan.
        .stderr(predicate::str::contains("--roadmap"))
        .stderr(predicate::str::contains("scan").not());
}
