use predicates::prelude::*;
use std::fs;
use tempfile::TempDir;

#[path = "common/sandbox.rs"]
mod sandbox;
use sandbox::rdm;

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
