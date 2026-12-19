use assert_cmd::Command;
use predicates::prelude::*;
use std::fs;
use std::path::Path;
use tempfile::TempDir;

#[path = "support/every_status.rs"]
mod every_status;
#[path = "git_test_support.rs"]
mod git_test_support;
use git_test_support::git;

fn rdm() -> Command {
    let mut cmd = Command::cargo_bin("rdm").unwrap();
    // Isolate from host global config (e.g. default_format = "json").
    cmd.env("XDG_CONFIG_HOME", "/dev/null/nonexistent");
    cmd
}

/// A temp source repo whose git root is a **subdirectory** of the `TempDir`.
///
/// `rdm worktree add` places a new worktree at
/// `repo_root.parent()/<name>__worktrees/<item>` — a sibling of the repo
/// root. If the repo root were the `TempDir` itself that sibling would land
/// in the system temp directory, where `TempDir::drop` never reaches it.
/// Rooting the repo one level down keeps the sibling inside the `TempDir`.
struct SourceRepo {
    _dir: TempDir,
    root: std::path::PathBuf,
}

impl SourceRepo {
    fn path(&self) -> &Path {
        &self.root
    }
}

/// A source repo on `main` with one commit — enough for `git rev-parse
/// --show-toplevel` and `rdm worktree add` to work, with nothing else
/// configured (no project `source` binding; resolution goes through the
/// caller's cwd, exactly as `cli_gate.rs`'s fixtures do).
fn init_source_repo() -> SourceRepo {
    let dir = TempDir::new().unwrap();
    let root = dir.path().join("repo");
    fs::create_dir_all(&root).unwrap();
    let p = root.as_path();
    git(p, &["init", "-b", "main"]);
    fs::write(p.join("README.md"), "# source\n").unwrap();
    git(p, &["add", "."]);
    git(p, &["commit", "-m", "initial"]);
    SourceRepo { _dir: dir, root }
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
        .args(["project", "create", "fbm"])
        .assert()
        .success();
}

fn create_task(dir: &TempDir, slug: &str, title: &str) {
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["task", "create", slug, "--title", title, "--project", "fbm"])
        .assert()
        .success();
}

/// Without `--format`, `task create` prints exactly the confirmation line.
#[test]
fn task_create_human_output_is_exact() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "task",
            "create",
            "fix-bug",
            "--title",
            "Fix the bug",
            "--no-edit",
            "--project",
            "fbm",
        ])
        .assert()
        .success()
        .stdout(
            "Created task 'fix-bug' in project 'fbm'.\n\nNext: rdm task show fix-bug --project fbm\n",
        );
}

#[test]
fn task_create_and_show() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "task",
            "create",
            "fix-bug",
            "--title",
            "Fix the bug",
            "--project",
            "fbm",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("Created task 'fix-bug'"));

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["task", "show", "fix-bug", "--project", "fbm"])
        .assert()
        .success()
        .stdout(
            predicate::str::contains("# Fix the bug")
                .and(predicate::str::contains("Slug: fix-bug"))
                .and(predicate::str::contains("Status: open"))
                .and(predicate::str::contains("Priority: medium")),
        );
}

/// A task file whose frontmatter cannot be read fails the command with one
/// line that names the file, the problem and where it is — each once, though
/// the error passes through a chain of contexts on its way to stderr.
#[test]
fn task_show_reports_unreadable_frontmatter_once() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);
    create_task(&dir, "fix-login", "Fix login");

    let file = "projects/fbm/tasks/fix-login.md";
    fs::write(
        dir.path().join(file),
        "---\nproject: fbm\ntitle: Fix login\nstatus: nearly\npriority: medium\n\
         created: 2026-11-11\n---\n",
    )
    .unwrap();

    let output = rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["task", "show", "fix-login", "--project", "fbm"])
        .output()
        .unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap();

    assert!(!output.status.success(), "{stderr}");
    assert!(
        stderr.starts_with(&format!(
            "error: failed to parse frontmatter in {file}: unknown variant `nearly`"
        )),
        "{stderr}"
    );
    assert!(stderr.ends_with(" at line 4, column 9\n"), "{stderr}");
    assert_eq!(stderr.matches(file).count(), 1, "{stderr}");
    assert_eq!(stderr.matches("unknown variant").count(), 1, "{stderr}");
    assert_eq!(stderr.matches(" at line ").count(), 1, "{stderr}");
}

#[test]
fn task_create_with_tags() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "task",
            "create",
            "fix-bug",
            "--title",
            "Fix the bug",
            "--project",
            "fbm",
            "--tags",
            "bug,urgent",
        ])
        .assert()
        .success();

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["task", "show", "fix-bug", "--project", "fbm"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Tags: bug, urgent"));
}

#[test]
fn task_list_default_shows_active_tasks() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);

    create_task(&dir, "open-task", "Open Task");
    create_task(&dir, "in-progress-task", "In Progress Task");
    create_task(&dir, "needs-review-task", "Needs Review Task");
    create_task(&dir, "reviewed-task", "Reviewed Task");
    create_task(&dir, "done-task", "Done Task");
    create_task(&dir, "wont-fix-task", "Wont Fix Task");

    // Set statuses
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "task",
            "update",
            "in-progress-task",
            "--status",
            "in-progress",
            "--project",
            "fbm",
        ])
        .assert()
        .success();

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "task",
            "update",
            "needs-review-task",
            "--status",
            "needs-review",
            "--project",
            "fbm",
        ])
        .assert()
        .success();

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "task",
            "update",
            "reviewed-task",
            "--status",
            "reviewed",
            "--project",
            "fbm",
        ])
        .assert()
        .success();

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "task",
            "update",
            "done-task",
            "--status",
            "done",
            "--project",
            "fbm",
        ])
        .assert()
        .success();

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "task",
            "update",
            "wont-fix-task",
            "--status",
            "wont-fix",
            "--project",
            "fbm",
        ])
        .assert()
        .success();

    // Default list should show active tasks (open, in-progress, needs-review, reviewed)
    // but NOT done or wont-fix tasks
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["task", "list", "--project", "fbm"])
        .assert()
        .success()
        .stdout(
            predicate::str::contains("open-task")
                .and(predicate::str::contains("in-progress-task"))
                .and(predicate::str::contains("needs-review-task"))
                .and(predicate::str::contains("reviewed-task"))
                .and(predicate::str::contains("done-task").not())
                .and(predicate::str::contains("wont-fix-task").not()),
        );
}

#[test]
fn task_list_status_all() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);

    create_task(&dir, "open-task", "Open Task");
    create_task(&dir, "done-task", "Done Task");

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "task",
            "update",
            "done-task",
            "--status",
            "done",
            "--project",
            "fbm",
        ])
        .assert()
        .success();

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["task", "list", "--project", "fbm", "--status", "all"])
        .assert()
        .success()
        .stdout(predicate::str::contains("open-task").and(predicate::str::contains("done-task")));
}

#[test]
fn task_list_filter_by_priority() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "task",
            "create",
            "high-task",
            "--title",
            "High",
            "--project",
            "fbm",
            "--priority",
            "high",
        ])
        .assert()
        .success();

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "task",
            "create",
            "low-task",
            "--title",
            "Low",
            "--project",
            "fbm",
            "--priority",
            "low",
        ])
        .assert()
        .success();

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["task", "list", "--project", "fbm", "--priority", "high"])
        .assert()
        .success()
        .stdout(
            predicate::str::contains("high-task").and(predicate::str::contains("low-task").not()),
        );
}

#[test]
fn task_list_filter_by_tag() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "task",
            "create",
            "tagged-task",
            "--title",
            "Tagged",
            "--project",
            "fbm",
            "--tags",
            "bug",
        ])
        .assert()
        .success();

    create_tagged_task(&dir, "other-task", "Other", "ui");
    create_task(&dir, "untagged-task", "Untagged");

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["task", "list", "--project", "fbm", "--tag", "bug"])
        .assert()
        .success()
        .stdout(
            predicate::str::contains("tagged-task")
                .and(predicate::str::contains("other-task").not())
                .and(predicate::str::contains("untagged-task").not()),
        );
}

fn create_tagged_task(dir: &TempDir, slug: &str, title: &str, tags: &str) {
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
            "--tags",
            tags,
        ])
        .assert()
        .success();
}

#[test]
fn task_list_multi_tag_is_and() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);
    create_tagged_task(&dir, "both-task", "Both", "bug,ui");
    create_tagged_task(&dir, "bug-only-task", "Bug only", "bug");
    create_tagged_task(&dir, "ui-only-task", "UI only", "ui");

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "task",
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
            predicate::str::contains("both-task")
                .and(predicate::str::contains("bug-only-task").not())
                .and(predicate::str::contains("ui-only-task").not()),
        );
}

#[test]
fn task_list_no_tag_flag_is_noop() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);
    create_tagged_task(&dir, "tagged-task", "Tagged", "bug");
    create_task(&dir, "untagged-task", "Untagged");

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["task", "list", "--project", "fbm"])
        .assert()
        .success()
        .stdout(
            predicate::str::contains("tagged-task").and(predicate::str::contains("untagged-task")),
        );
}

#[test]
fn task_list_tag_filter_with_no_match_prints_empty_state() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);
    create_tagged_task(&dir, "tagged-task", "Tagged", "bug");

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["task", "list", "--project", "fbm", "--tag", "nope"])
        .assert()
        .success()
        .stdout(predicate::str::contains("No tasks found."));
}

#[test]
fn task_list_tag_filter_is_case_sensitive() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);
    create_tagged_task(&dir, "tagged-task", "Tagged", "bug");

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["task", "list", "--project", "fbm", "--tag", "Bug"])
        .assert()
        .success()
        .stdout(predicate::str::contains("tagged-task").not());
}

#[test]
fn task_list_shows_tags_column_when_tagged() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);
    create_tagged_task(&dir, "tagged-task", "Tagged", "bug,ui");
    create_task(&dir, "untagged-task", "Untagged");

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["task", "list", "--project", "fbm"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Tags").and(predicate::str::contains("bug, ui")));
}

#[test]
fn task_list_omits_tags_column_when_nothing_tagged() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);
    create_task(&dir, "untagged-task", "Untagged");

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["task", "list", "--project", "fbm"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Tags").not());
}

#[test]
fn task_update_status() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);
    create_task(&dir, "my-task", "My Task");

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "task",
            "update",
            "my-task",
            "--status",
            "done",
            "--project",
            "fbm",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("status: done"));

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["task", "show", "my-task", "--project", "fbm"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Status: done"));
}

#[test]
fn task_update_priority() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);
    create_task(&dir, "my-task", "My Task");

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "task",
            "update",
            "my-task",
            "--priority",
            "critical",
            "--project",
            "fbm",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("priority: critical"));
}

#[test]
fn task_update_tags() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);
    create_task(&dir, "my-task", "My Task");

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "task",
            "update",
            "my-task",
            "--tags",
            "new-tag,other",
            "--project",
            "fbm",
        ])
        .assert()
        .success();

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["task", "show", "my-task", "--project", "fbm"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Tags: new-tag, other"));
}

#[test]
fn task_create_missing_project() {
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
        .args([
            "task",
            "create",
            "my-task",
            "--title",
            "Task",
            "--project",
            "nope",
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains("project not found"));
}

#[test]
fn task_create_duplicate() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);
    create_task(&dir, "my-task", "My Task");

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "task",
            "create",
            "my-task",
            "--title",
            "Dup",
            "--project",
            "fbm",
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains("already exists"));
}

#[test]
fn promote_task_to_roadmap() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);
    create_task(&dir, "big-feature", "Big Feature");

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "promote",
            "big-feature",
            "--roadmap-slug",
            "big-feature-rm",
            "--project",
            "fbm",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "Promoted task 'big-feature' → roadmap 'big-feature-rm'",
        ));

    // Verify roadmap was created
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["roadmap", "show", "big-feature-rm", "--project", "fbm"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Big Feature"));

    // Verify task is gone
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["task", "show", "big-feature", "--project", "fbm"])
        .assert()
        .failure();
}

#[test]
fn promote_nonexistent_task() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "promote",
            "nope",
            "--roadmap-slug",
            "rm-slug",
            "--project",
            "fbm",
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains("task not found"));
}

#[test]
fn promote_into_existing_roadmap() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["roadmap", "create", "theme-rm", "--project", "fbm"])
        .assert()
        .success();
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "phase",
            "create",
            "existing",
            "--roadmap",
            "theme-rm",
            "--project",
            "fbm",
        ])
        .assert()
        .success();
    create_task(&dir, "fold-me", "Fold Me");

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "promote",
            "fold-me",
            "--into",
            "theme-rm",
            "--project",
            "fbm",
        ])
        .assert()
        .success()
        .stdout(
            predicate::str::contains("Consolidated task 'fold-me'")
                .and(predicate::str::contains("theme-rm"))
                .and(predicate::str::contains("as phase 'fold-me'")),
        );

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["phase", "list", "--roadmap", "theme-rm", "--project", "fbm"])
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "2  Fold Me   not-started  -           -      fold-me\n",
        ));

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "phase",
            "show",
            "phase-2-fold-me",
            "--roadmap",
            "theme-rm",
            "--project",
            "fbm",
        ])
        .assert()
        .success()
        .stdout(
            predicate::str::contains("Fold Me")
                .and(predicate::str::contains("Consolidated from task")),
        );

    // Task still exists (not deleted) but is closed with a pointer note.
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["task", "show", "fold-me", "--project", "fbm"])
        .assert()
        .success()
        .stdout(
            predicate::str::contains("Status: done").and(predicate::str::contains("as `fold-me`")),
        );

    // The folded task drops out of the default (active) task list...
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["task", "list", "--project", "fbm"])
        .assert()
        .success()
        .stdout(predicate::str::contains("fold-me").not());

    // ...but remains discoverable with --status all.
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["task", "list", "--status", "all", "--project", "fbm"])
        .assert()
        .success()
        .stdout(predicate::str::contains("fold-me"));
}

#[test]
fn promote_into_missing_roadmap_fails() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);
    create_task(&dir, "orphan-task", "Orphan Task");

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "promote",
            "orphan-task",
            "--into",
            "does-not-exist",
            "--project",
            "fbm",
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains("roadmap not found"));
}

#[test]
fn promote_requires_roadmap_slug_or_into() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);
    create_task(&dir, "no-target-task", "No Target Task");

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["promote", "no-target-task", "--project", "fbm"])
        .assert()
        .code(1)
        .stderr(predicate::str::contains(
            "pass exactly one of roadmap_slug (a new roadmap) or into (an existing one)",
        ));
}

#[test]
fn promote_rejects_both_roadmap_slug_and_into() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);
    create_task(&dir, "both-flags-task", "Both Flags Task");

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "promote",
            "both-flags-task",
            "--roadmap-slug",
            "new-rm",
            "--into",
            "some-rm",
            "--project",
            "fbm",
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains("cannot be used with"));
}

#[test]
fn promote_rejects_body_or_no_edit_on_roadmap_slug_path() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);
    create_task(&dir, "legacy-task", "Legacy Task");

    // --body only applies to --into, not the create-new-roadmap path: a
    // usage error.
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "promote",
            "legacy-task",
            "--roadmap-slug",
            "new-rm",
            "--body",
            "Should be rejected.",
            "--project",
            "fbm",
        ])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("cannot be used with '--body"));

    // --no-edit likewise is rejected on the --roadmap-slug path.
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "promote",
            "legacy-task",
            "--roadmap-slug",
            "new-rm",
            "--no-edit",
            "--project",
            "fbm",
        ])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("cannot be used with '--no-edit'"));
}

#[test]
fn promote_body_override_via_into() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["roadmap", "create", "theme-rm2", "--project", "fbm"])
        .assert()
        .success();
    create_task(&dir, "override-task", "Override Task");

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "promote",
            "override-task",
            "--into",
            "theme-rm2",
            "--body",
            "Custom phase body",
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
            "phase",
            "show",
            "phase-1-override-task",
            "--roadmap",
            "theme-rm2",
            "--project",
            "fbm",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("Custom phase body"));
}

#[test]
fn task_create_with_body_flag() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "task",
            "create",
            "fix-bug",
            "--title",
            "Fix the bug",
            "--project",
            "fbm",
            "--body",
            "Task body content here.",
        ])
        .assert()
        .success();

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["task", "show", "fix-bug", "--project", "fbm"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Task body content here."));
}

#[test]
fn task_update_with_body_flag() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);
    create_task(&dir, "fix-bug", "Fix the bug");

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "task",
            "update",
            "fix-bug",
            "--project",
            "fbm",
            "--body",
            "Updated task body.",
        ])
        .assert()
        .success();

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["task", "show", "fix-bug", "--project", "fbm"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Updated task body."));
}

#[test]
fn task_update_tags_ignores_stdin() {
    // Regression: a tags-only update must not consult stdin at all. Before the
    // fix, `update` unconditionally read stdin when `--body` was absent, so a
    // never-closing pipe (e.g. an inherited one in a subprocess) would hang, and a
    // pipe that did carry bytes would silently clobber the body. Feeding stdin
    // here must leave the existing body untouched.
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "task",
            "create",
            "fix-bug",
            "--title",
            "Fix the bug",
            "--project",
            "fbm",
            "--body",
            "Original body.",
        ])
        .assert()
        .success();

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "task",
            "update",
            "fix-bug",
            "--tags",
            "audit",
            "--no-edit",
            "--project",
            "fbm",
        ])
        .write_stdin("SNEAKY STDIN BODY")
        .assert()
        .success();

    let task_file = dir.path().join("projects/fbm/tasks/fix-bug.md");
    let content = fs::read_to_string(&task_file).unwrap();
    assert!(
        content.contains("Original body."),
        "tags-only update must preserve the existing body, got: {content}"
    );
    assert!(
        !content.contains("SNEAKY STDIN BODY"),
        "tags-only update must not read stdin into the body, got: {content}"
    );
}

#[test]
fn task_update_status_ignores_stdin() {
    // Regression: a status-only update run as a subprocess with an inherited
    // pipe must not read stdin.
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "task",
            "create",
            "fix-bug",
            "--title",
            "Fix the bug",
            "--project",
            "fbm",
            "--body",
            "Original body.",
        ])
        .assert()
        .success();

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "task",
            "update",
            "fix-bug",
            "--status",
            "done",
            "--no-edit",
            "--project",
            "fbm",
        ])
        .write_stdin("SNEAKY STDIN BODY")
        .assert()
        .success();

    let task_file = dir.path().join("projects/fbm/tasks/fix-bug.md");
    let content = fs::read_to_string(&task_file).unwrap();
    assert!(
        content.contains("Original body."),
        "status-only update must preserve the existing body, got: {content}"
    );
    assert!(
        !content.contains("SNEAKY STDIN BODY"),
        "status-only update must not read stdin into the body, got: {content}"
    );
}

#[test]
fn task_create_with_stdin_pipe() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "task",
            "create",
            "fix-bug",
            "--title",
            "Fix the bug",
            "--project",
            "fbm",
        ])
        .write_stdin("piped task body")
        .assert()
        .success();

    let task_file = dir.path().join("projects/fbm/tasks/fix-bug.md");
    let content = fs::read_to_string(&task_file).unwrap();
    assert!(
        content.contains("piped task body"),
        "expected piped content in file, got: {content}"
    );
}

#[test]
fn body_flag_beats_stdin() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "task",
            "create",
            "fix-bug",
            "--title",
            "Fix the bug",
            "--project",
            "fbm",
            "--body",
            "inline body",
        ])
        .write_stdin("piped body")
        .assert()
        .success();

    let task_file = dir.path().join("projects/fbm/tasks/fix-bug.md");
    let content = fs::read_to_string(&task_file).unwrap();
    assert!(
        content.contains("inline body"),
        "expected inline --body content in file, got: {content}"
    );
    assert!(
        !content.contains("piped body"),
        "stdin should be ignored when --body is provided, got: {content}"
    );
}

#[test]
fn task_show_body_and_no_body() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);
    create_task(&dir, "fix-bug", "Fix the bug");

    // Append body text to the task file
    let task_file = dir.path().join("projects/fbm/tasks/fix-bug.md");
    let content = fs::read_to_string(&task_file).unwrap();
    fs::write(
        &task_file,
        format!("{content}\n## Notes\n\nTask body content.\n"),
    )
    .unwrap();

    // show includes body
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["task", "show", "fix-bug", "--project", "fbm"])
        .assert()
        .success()
        .stdout(
            predicate::str::contains("# Fix the bug")
                .and(predicate::str::contains("Task body content.")),
        );

    // show --no-body suppresses body
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["task", "show", "fix-bug", "--project", "fbm", "--no-body"])
        .assert()
        .success()
        .stdout(
            predicate::str::contains("# Fix the bug")
                .and(predicate::str::contains("Task body content.").not()),
        );
}

#[test]
fn task_create_no_edit_skips_editor() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "task",
            "create",
            "no-edit-task",
            "--title",
            "No Edit",
            "--project",
            "fbm",
            "--no-edit",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("Created task 'no-edit-task'"));

    // Verify no body content was written
    let task_file = dir.path().join("projects/fbm/tasks/no-edit-task.md");
    let content = fs::read_to_string(&task_file).unwrap();
    // File should have frontmatter but no body after the closing ---
    let after_frontmatter = content.split("---").nth(2).unwrap_or("");
    assert!(
        after_frontmatter.trim().is_empty(),
        "expected no body, got: {after_frontmatter}"
    );
}

#[test]
fn task_update_no_edit_skips_editor() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);
    create_task(&dir, "my-task", "My Task");

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "task",
            "update",
            "my-task",
            "--status",
            "in-progress",
            "--project",
            "fbm",
            "--no-edit",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("status: in-progress"));
}

#[test]
fn task_create_no_edit_with_body_flag_still_works() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);

    // --no-edit + --body should use the body flag content
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "task",
            "create",
            "both-flags",
            "--title",
            "Both Flags",
            "--project",
            "fbm",
            "--body",
            "Explicit body.",
            "--no-edit",
        ])
        .assert()
        .success();

    let task_file = dir.path().join("projects/fbm/tasks/both-flags.md");
    let content = fs::read_to_string(&task_file).unwrap();
    assert!(
        content.contains("Explicit body."),
        "expected body content, got: {content}"
    );
}

fn head_sha(dir: &std::path::Path) -> String {
    let repo = gix::open(dir).unwrap();
    let mut head = repo.head().unwrap();
    head.peel_to_commit().unwrap().id.to_string()
}

#[test]
fn task_show_at_revision_returns_historical_body() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "task",
            "create",
            "fix-bug",
            "--title",
            "Fix the bug",
            "--project",
            "fbm",
            "--body",
            "original-task-body",
            "--no-edit",
        ])
        .assert()
        .success();

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["commit", "-m", "seed: create task with original body"])
        .assert()
        .success();

    let old_sha = head_sha(dir.path());

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "task",
            "update",
            "fix-bug",
            "--project",
            "fbm",
            "--body",
            "new-task-body",
            "--no-edit",
        ])
        .assert()
        .success();

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["commit", "-m", "feat: update task body"])
        .assert()
        .success();

    let new_sha = head_sha(dir.path());
    assert_ne!(old_sha, new_sha, "the update commit should have moved HEAD");

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "task",
            "show",
            "fix-bug",
            "--project",
            "fbm",
            "--at",
            &old_sha,
        ])
        .assert()
        .success()
        .stdout(
            predicate::str::contains("original-task-body")
                .and(predicate::str::contains(format!("Revision: {old_sha}")))
                .and(predicate::str::contains("new-task-body").not()),
        );
}

#[test]
fn task_show_at_unknown_revision_errors() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);
    create_task(&dir, "fix-bug", "Fix Bug");

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "task",
            "show",
            "fix-bug",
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
fn task_show_at_revision_missing_path_errors() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["commit", "-m", "seed: init plan repo and project"])
        .assert()
        .success();

    // Anchor before task exists.
    let pre_sha = head_sha(dir.path());

    create_task(&dir, "fix-bug", "Fix Bug");

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "task",
            "show",
            "fix-bug",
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
fn task_update_body_flag_beats_stdin() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);
    create_task(&dir, "fix-bug", "Fix the bug");

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "task",
            "update",
            "fix-bug",
            "--project",
            "fbm",
            "--body",
            "inline body wins",
        ])
        .write_stdin("piped body loses")
        .assert()
        .success();

    let task_file = dir.path().join("projects/fbm/tasks/fix-bug.md");
    let content = fs::read_to_string(&task_file).unwrap();
    assert!(
        content.contains("inline body wins"),
        "expected inline body in file, got: {content}"
    );
    assert!(
        !content.contains("piped body loses"),
        "stdin must be ignored when --body is provided, got: {content}"
    );
}

/// Body content covering the reported hang triggers: backticks, em-dash,
/// curly quotes/ellipsis, shell metacharacters, and a literal `--no-edit`
/// substring embedded in the value (not passed as a separate flag).
const SPECIAL_BODY: &str = r#"backtick `code` em-dash — curly “quotes” ‘single’ ellipsis … shell $!\;|<>*~&& literal --no-edit here"#;

#[test]
fn task_update_with_special_character_body_content() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);
    create_task(&dir, "fix-bug", "Fix the bug");

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "task",
            "update",
            "fix-bug",
            "--project",
            "fbm",
            "--body",
            SPECIAL_BODY,
            "--no-edit",
        ])
        .assert()
        .success();

    let task_file = dir.path().join("projects/fbm/tasks/fix-bug.md");
    let content = fs::read_to_string(&task_file).unwrap();
    assert!(
        content.contains(SPECIAL_BODY),
        "expected special-character body to round-trip verbatim, got: {content}"
    );
}

#[test]
fn task_create_with_special_character_body_content() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "task",
            "create",
            "fix-bug",
            "--title",
            "Fix the bug",
            "--project",
            "fbm",
            "--body",
            SPECIAL_BODY,
            "--no-edit",
        ])
        .assert()
        .success();

    let task_file = dir.path().join("projects/fbm/tasks/fix-bug.md");
    let content = fs::read_to_string(&task_file).unwrap();
    assert!(
        content.contains(SPECIAL_BODY),
        "expected special-character body to round-trip verbatim, got: {content}"
    );
}

/// Reproduces the reported hang mechanism directly: an orchestrator that
/// spawns the process with `--body` set but holds stdin open via a pipe
/// that is never written to and never closed. Since `--body` is
/// authoritative, `resolve_body` must never read stdin, so the process
/// must exit promptly regardless of the open pipe.
#[test]
fn task_create_body_flag_no_hang_with_open_stdin_pipe() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);

    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_rdm"))
        .env("XDG_CONFIG_HOME", "/dev/null/nonexistent")
        .arg("--root")
        .arg(dir.path())
        .args([
            "task",
            "create",
            "fix-bug",
            "--title",
            "Fix the bug",
            "--project",
            "fbm",
            "--body",
            SPECIAL_BODY,
            "--no-edit",
        ])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();

    // Keep the child's stdin pipe open (never written, never closed) —
    // dropping it would deliver EOF and defeat the point of this test.
    let _stdin = child.stdin.take();

    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let status = child.wait();
        let _ = tx.send(status);
    });

    let status = rx
        .recv_timeout(std::time::Duration::from_secs(5))
        .expect("rdm task create --body must not hang with stdin held open")
        .unwrap();

    assert!(status.success());
}

#[test]
fn task_update_empty_body_refuses_clobber() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);
    create_task(&dir, "fix-bug", "Fix the bug");

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "task",
            "update",
            "fix-bug",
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
            "task",
            "update",
            "fix-bug",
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

    let task_file = dir.path().join("projects/fbm/tasks/fix-bug.md");
    let content = fs::read_to_string(&task_file).unwrap();
    assert!(
        content.contains("existing content"),
        "body should be unchanged after refused clobber, got: {content}"
    );
}

#[test]
fn task_update_clear_body_succeeds() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);
    create_task(&dir, "fix-bug", "Fix the bug");

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "task",
            "update",
            "fix-bug",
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
            "task",
            "update",
            "fix-bug",
            "--project",
            "fbm",
            "--clear-body",
            "--no-edit",
        ])
        .assert()
        .success();

    let task_file = dir.path().join("projects/fbm/tasks/fix-bug.md");
    let content = fs::read_to_string(&task_file).unwrap();
    assert!(
        !content.contains("existing content"),
        "body should be empty after --clear-body, got: {content}"
    );
}

#[test]
fn task_update_empty_body_ok_when_already_empty() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);
    create_task(&dir, "fix-bug", "Fix the bug");

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "task",
            "update",
            "fix-bug",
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
fn task_update_clear_body_conflicts_with_body_flag() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);
    create_task(&dir, "fix-bug", "Fix the bug");

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "task",
            "update",
            "fix-bug",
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
fn task_update_title_renames_in_place() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "task",
            "create",
            "fix-bug",
            "--title",
            "Old Task Title",
            "--project",
            "fbm",
        ])
        .assert()
        .success();

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "task",
            "update",
            "fix-bug",
            "--title",
            "New Task Title",
            "--project",
            "fbm",
        ])
        .assert()
        .success();

    // New title reflected via `show`; slug unchanged.
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["task", "show", "fix-bug", "--project", "fbm"])
        .assert()
        .success()
        .stdout(
            predicate::str::contains("New Task Title").and(predicate::str::contains("fix-bug")),
        );
}

#[test]
fn task_update_empty_title_rejected() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "task",
            "create",
            "fix-bug",
            "--title",
            "Keep Task Title",
            "--project",
            "fbm",
        ])
        .assert()
        .success();

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "task",
            "update",
            "fix-bug",
            "--title",
            "\t",
            "--project",
            "fbm",
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains("title cannot be empty"));

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["task", "show", "fix-bug", "--project", "fbm"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Keep Task Title"));
}

#[test]
fn task_merge_folds_sources() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "task",
            "create",
            "survivor",
            "--title",
            "Survivor",
            "--project",
            "fbm",
            "--tags",
            "bug",
            "--body",
            "Survivor body.",
        ])
        .assert()
        .success();
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "task",
            "create",
            "dup-a",
            "--title",
            "Dup A",
            "--project",
            "fbm",
            "--tags",
            "ui",
            "--body",
            "Dup A body.",
        ])
        .assert()
        .success();
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "task",
            "create",
            "dup-b",
            "--title",
            "Dup B",
            "--project",
            "fbm",
            "--body",
            "Dup B body.",
        ])
        .assert()
        .success();

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "task",
            "merge",
            "survivor",
            "--from",
            "dup-a,dup-b",
            "--project",
            "fbm",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("Merged 2 task(s) into 'survivor'"));

    // Survivor absorbed tags and bodies.
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["task", "show", "survivor", "--project", "fbm"])
        .assert()
        .success()
        .stdout(
            predicate::str::contains("Tags: bug, ui")
                .and(predicate::str::contains("## Merged from task `dup-a`"))
                .and(predicate::str::contains("Dup A body."))
                .and(predicate::str::contains("## Merged from task `dup-b`")),
        );

    // Sources dropped from the active list.
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["task", "list", "--project", "fbm"])
        .assert()
        .success()
        .stdout(
            predicate::str::contains("dup-a")
                .not()
                .and(predicate::str::contains("dup-b").not()),
        );

    // But remain inspectable with provenance intact.
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["task", "show", "dup-a", "--project", "fbm"])
        .assert()
        .success()
        .stdout(
            predicate::str::contains("Status: wont-fix")
                .and(predicate::str::contains(
                    "Close reason: superseded by task/survivor",
                ))
                .and(predicate::str::contains("Superseded by task `survivor`.")),
        );
}

#[test]
fn task_update_wont_fix_reason_shown() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);
    create_task(&dir, "retire-me", "Retire Me");

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "task",
            "update",
            "retire-me",
            "--status",
            "wont-fix",
            "--reason",
            "obsolete after redesign",
            "--project",
            "fbm",
            "--no-edit",
        ])
        .assert()
        .success();

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["task", "show", "retire-me", "--project", "fbm"])
        .assert()
        .success()
        .stdout(
            predicate::str::contains("Status: wont-fix").and(predicate::str::contains(
                "Close reason: obsolete after redesign",
            )),
        );
}

#[test]
fn task_update_clear_reason() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);
    create_task(&dir, "retire-me", "Retire Me");

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "task",
            "update",
            "retire-me",
            "--status",
            "wont-fix",
            "--reason",
            "temporary",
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
            "task",
            "update",
            "retire-me",
            "--clear-reason",
            "--project",
            "fbm",
            "--no-edit",
        ])
        .assert()
        .success();

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["task", "show", "retire-me", "--project", "fbm"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Close reason:").not());
}

#[test]
fn task_update_reason_and_clear_reason_conflict() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);
    create_task(&dir, "t", "T");

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "task",
            "update",
            "t",
            "--reason",
            "x",
            "--clear-reason",
            "--project",
            "fbm",
            "--no-edit",
        ])
        .assert()
        .failure();
}

#[test]
fn task_merge_self_fails() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);
    create_task(&dir, "survivor", "Survivor");

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "task",
            "merge",
            "survivor",
            "--from",
            "survivor",
            "--project",
            "fbm",
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains("into itself"));
}

#[test]
fn task_merge_unknown_source_fails() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);
    create_task(&dir, "survivor", "Survivor");

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "task",
            "merge",
            "survivor",
            "--from",
            "ghost",
            "--project",
            "fbm",
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains("task not found: ghost"));
}

#[test]
fn task_merge_twice_is_safe() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);
    create_task(&dir, "survivor", "Survivor");
    create_task(&dir, "dup", "Dup");

    for _ in 0..2 {
        rdm()
            .arg("--root")
            .arg(dir.path())
            .args([
                "task",
                "merge",
                "survivor",
                "--from",
                "dup",
                "--project",
                "fbm",
            ])
            .assert()
            .success();
    }

    // Provenance appears exactly once despite the double merge.
    let output = rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["task", "show", "survivor", "--project", "fbm"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let text = String::from_utf8(output).unwrap();
    assert_eq!(text.matches("## Merged from task `dup`").count(), 1);
}

fn task_show_json(dir: &TempDir) -> serde_json::Value {
    let output = rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "task",
            "show",
            "fix-bug",
            "--project",
            "fbm",
            "--format",
            "json",
        ])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    serde_json::from_slice(&output).unwrap()
}

fn stamp_task_in_progress(dir: &TempDir, cwd: &Path) -> assert_cmd::assert::Assert {
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "task",
            "update",
            "fix-bug",
            "--status",
            "in-progress",
            "--no-edit",
            "--project",
            "fbm",
        ])
        .current_dir(cwd)
        .assert()
}

/// The task mirror of
/// `cli_phase.rs::in_progress_status_alone_never_records_started_head`: under
/// `explicit-start-commit`, no status transition records `started_head` on
/// its own. A bare `--status in-progress` stamp (no `--start-commit`)
/// succeeds with no warning and no recording, whether or not a worktree is
/// registered, and repeating it never fills the field in either. `review
/// source` on the still-unstamped task then falls back to the merge-base.
#[test]
fn in_progress_status_alone_never_records_started_head() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);
    create_task(&dir, "fix-bug", "Fix bug");
    let src = init_source_repo();

    // No worktree registered for `task/fix-bug` at all: the stamp still
    // succeeds, with nothing recorded and no warning — there is no automatic
    // resolution left to miss.
    let first_stamp = stamp_task_in_progress(&dir, src.path()).success();
    let first_stderr = String::from_utf8_lossy(&first_stamp.get_output().stderr).to_string();
    assert!(
        !first_stderr.contains("started_head"),
        "a bare in-progress stamp must not warn about started_head: {first_stderr}"
    );
    let json = task_show_json(&dir);
    assert!(
        json.get("started_head").is_none(),
        "a bare --status in-progress must never record started_head: {json}"
    );

    // Register the worktree now, then re-stamp `in-progress` (still with no
    // `--start-commit`) — the field must STAY absent.
    let out = rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["worktree", "add", "task/fix-bug", "--project", "fbm"])
        .current_dir(src.path())
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let wt = std::path::PathBuf::from(String::from_utf8_lossy(&out).trim().to_string());
    stamp_task_in_progress(&dir, src.path()).success();
    let json = task_show_json(&dir);
    assert!(
        json.get("started_head").is_none(),
        "a repeat in-progress stamp must never fill in started_head, even once a worktree resolves: {json}"
    );

    // A real committed change on the worktree branch, so the reviewed range
    // is non-empty and `review source` has something to resolve a base for.
    let merge_base = String::from_utf8_lossy(&git(src.path(), &["rev-parse", "HEAD"]).stdout)
        .trim()
        .to_string();
    fs::write(wt.join("extra.txt"), "task work\n").unwrap();
    git(&wt, &["add", "extra.txt"]);
    git(&wt, &["commit", "-m", "task work"]);

    // With no started_head recorded, `review source` falls back to the
    // merge-base with the default branch.
    let out = rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "review",
            "source",
            "--on",
            "task/fix-bug",
            "--project",
            "fbm",
            "--format",
            "json",
        ])
        .current_dir(src.path())
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let source: serde_json::Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(source["base"], merge_base);
    assert!(
        source["baseNote"]
            .as_str()
            .is_some_and(|n| n.contains("main")),
        "review source must fall back to the merge-base with a note naming 'main': {source}"
    );
}

/// The task mirror of
/// `cli_phase.rs::start_commit_resolution_failures_are_hard_errors_and_write_nothing`:
/// `--start-commit` is an explicit instruction, independent of `--status`, so
/// every resolution failure is a hard error with NOTHING written.
#[test]
fn start_commit_resolution_failures_are_hard_errors_and_write_nothing() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);
    create_task(&dir, "fix-bug", "Fix bug");
    let src = init_source_repo();
    let real_sha = "deadbeefdeadbeefdeadbeefdeadbeefdeadbeef";

    // No worktree registered for `task/fix-bug` at all.
    let assert = rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "task",
            "update",
            "fix-bug",
            "--start-commit",
            real_sha,
            "--no-edit",
            "--project",
            "fbm",
        ])
        .current_dir(src.path())
        .assert()
        .failure();
    let stderr = String::from_utf8_lossy(&assert.get_output().stderr).to_string();
    assert!(
        stderr.contains("no rdm worktree"),
        "an unregistered item must refuse naming the missing worktree: {stderr}"
    );
    let json = task_show_json(&dir);
    assert!(json.get("started_head").is_none());

    let out = rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["worktree", "add", "task/fix-bug", "--project", "fbm"])
        .current_dir(src.path())
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let wt = std::path::PathBuf::from(String::from_utf8_lossy(&out).trim().to_string());

    // A malformed value (not 40 lowercase hex characters) is refused before
    // any existence check.
    let assert = rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "task",
            "update",
            "fix-bug",
            "--start-commit",
            "not-a-sha",
            "--no-edit",
            "--project",
            "fbm",
        ])
        .current_dir(src.path())
        .assert()
        .failure();
    let stderr = String::from_utf8_lossy(&assert.get_output().stderr).to_string();
    assert!(
        stderr.contains("not-a-sha"),
        "a malformed --start-commit must name the rejected value: {stderr}"
    );
    let json = task_show_json(&dir);
    assert!(json.get("started_head").is_none());

    // A well-formed SHA that does not resolve to a commit in the item's
    // worktree.
    let assert = rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "task",
            "update",
            "fix-bug",
            "--start-commit",
            real_sha,
            "--no-edit",
            "--project",
            "fbm",
        ])
        .current_dir(src.path())
        .assert()
        .failure();
    let stderr = String::from_utf8_lossy(&assert.get_output().stderr).to_string();
    assert!(
        stderr.contains(real_sha) && stderr.contains(wt.to_str().unwrap()),
        "a nonexistent commit must name both the SHA and the repo it was checked against: {stderr}"
    );
    let json = task_show_json(&dir);
    assert!(
        json.get("started_head").is_none(),
        "no --start-commit resolution failure may write a partial value: {json}"
    );
}

/// Runs `rdm --root <dir> <args>` and asserts success.
fn run_ok(dir: &TempDir, args: &[&str]) {
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(args)
        .assert()
        .success();
}

/// The task's tags as read back via `task show --format json`; an absent or
/// null `tags` field reads as no tags.
fn task_tags(dir: &TempDir, slug: &str) -> Vec<String> {
    let output = rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "task",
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
fn task_update_add_and_remove_tag_touch_only_named_tags() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);
    create_tagged_task(&dir, "t1", "T1", "b,c,needs-plan-review");

    run_ok(
        &dir,
        &[
            "task",
            "update",
            "t1",
            "--add-tag",
            "a",
            "--remove-tag",
            "b",
            "--no-edit",
            "--project",
            "fbm",
        ],
    );

    assert_eq!(task_tags(&dir, "t1"), ["c", "needs-plan-review", "a"]);
}

#[test]
fn task_update_remove_last_tag_leaves_no_tags() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);
    create_tagged_task(&dir, "t1", "T1", "only");

    run_ok(
        &dir,
        &[
            "task",
            "update",
            "t1",
            "--remove-tag",
            "only",
            "--no-edit",
            "--project",
            "fbm",
        ],
    );

    assert!(task_tags(&dir, "t1").is_empty());
}

#[test]
fn task_tags_are_normalized_on_create_and_update() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);
    create_tagged_task(&dir, "t1", "T1", "a, ,b");
    assert_eq!(task_tags(&dir, "t1"), ["a", "b"]);

    run_ok(
        &dir,
        &[
            "task",
            "update",
            "t1",
            "--tags",
            "x, ,y,x",
            "--no-edit",
            "--project",
            "fbm",
        ],
    );
    assert_eq!(task_tags(&dir, "t1"), ["x", "y"]);
}

#[test]
fn task_update_tags_conflicts_with_add_tag() {
    let dir = TempDir::new().unwrap();
    init_with_project(&dir);
    create_tagged_task(&dir, "t1", "T1", "a");

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "task",
            "update",
            "t1",
            "--tags",
            "x",
            "--add-tag",
            "y",
            "--no-edit",
            "--project",
            "fbm",
        ])
        .assert()
        .failure()
        .code(2);
    assert_eq!(task_tags(&dir, "t1"), ["a"]);
}

#[test]
fn task_list_active_keeps_only_active_work() {
    let dir = every_status::seed();
    let tasks = every_status::json(
        dir.path(),
        &[
            "task",
            "list",
            "--active",
            "--project",
            "acme",
            "--format",
            "json",
        ],
    );
    let mut slugs: Vec<String> = tasks
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["slug"].as_str().unwrap().to_string())
        .collect();
    slugs.sort();
    let mut expected = every_status::active_task_slugs();
    expected.sort();
    assert_eq!(slugs, expected);
}

#[test]
fn task_list_active_conflicts_with_status() {
    let dir = every_status::seed();
    every_status::rdm(dir.path())
        .args([
            "task",
            "list",
            "--active",
            "--status",
            "open",
            "--project",
            "acme",
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains("--status"));
}

#[test]
fn task_json_carries_ref_and_review_ref() {
    let dir = every_status::seed();
    let root = dir.path();
    let list = every_status::json(
        root,
        &["task", "list", "--project", "acme", "--format", "json"],
    );
    let entry = list
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["slug"] == "task-open")
        .unwrap();
    assert_eq!(entry["ref"], "task/task-open");
    assert_eq!(entry["review_ref"], "task/task-open");

    let show = every_status::json(
        root,
        &[
            "task",
            "show",
            "task-open",
            "--project",
            "acme",
            "--format",
            "json",
        ],
    );
    assert_eq!(show["ref"], "task/task-open");
    assert_eq!(show["review_ref"], "task/task-open");

    let created = every_status::json(
        root,
        &[
            "task",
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
    assert_eq!(created["ref"], "task/fresh");
    assert_eq!(created["review_ref"], "task/fresh");
}

#[test]
fn task_history_json_lists_each_status_in_order() {
    let dir = TempDir::new().unwrap();
    let ok = |args: &[&str]| {
        rdm()
            .arg("--root")
            .arg(dir.path())
            .args(args)
            .assert()
            .success();
    };
    ok(&["init"]);
    ok(&["project", "create", "fbm"]);
    ok(&[
        "task",
        "create",
        "fix",
        "--title",
        "Fix",
        "--no-edit",
        "--project",
        "fbm",
    ]);
    ok(&["commit", "-m", "seed"]);
    for status in ["in-progress", "done"] {
        ok(&[
            "task",
            "update",
            "fix",
            "--status",
            status,
            "--no-edit",
            "--project",
            "fbm",
        ]);
        ok(&["commit", "-m", &format!("to {status}")]);
    }

    let out = rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "task",
            "history",
            "fix",
            "--project",
            "fbm",
            "--format",
            "json",
        ])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let entries: serde_json::Value = serde_json::from_slice(&out).unwrap();
    let statuses: Vec<&str> = entries
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["frontmatter"]["status"].as_str().unwrap())
        .collect();
    assert_eq!(statuses, ["open", "in-progress", "done"]);
}

#[test]
fn task_history_of_an_unknown_slug_fails() {
    let dir = TempDir::new().unwrap();
    for args in [&["init"][..], &["project", "create", "fbm"][..]] {
        rdm()
            .arg("--root")
            .arg(dir.path())
            .args(args)
            .assert()
            .success();
    }
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["task", "history", "no-such-task", "--project", "fbm"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("task not found: no-such-task"));
}

#[test]
fn task_history_of_a_staged_only_task_is_empty() {
    let dir = TempDir::new().unwrap();
    let ok = |args: &[&str]| {
        rdm()
            .arg("--root")
            .arg(dir.path())
            .args(args)
            .assert()
            .success()
            .get_output()
            .stdout
            .clone()
    };
    ok(&["init"]);
    ok(&["project", "create", "fbm"]);
    ok(&[
        "task",
        "create",
        "fresh",
        "--title",
        "Fresh",
        "--no-edit",
        "--project",
        "fbm",
    ]);
    let out = ok(&[
        "task",
        "history",
        "fresh",
        "--project",
        "fbm",
        "--format",
        "json",
    ]);
    let entries: serde_json::Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(entries, serde_json::json!([]));
}
