//! Every `rdm task` command, `rdm promote`, and the task leaves `rdm tree`
//! prints, pinned byte for byte against goldens under
//! `tests/fixtures/task-render/expected/`.
//!
//! The plan items are hand-written files with fixed dates, committed to the
//! plan repo with a fixed identity and fixed dates, so `--at` has a revision
//! to read. Each case runs its steps, in order, against a plan repo freshly
//! written for it, so a mutating step never leaks into another case. A step
//! may run inside a source checkout — a git repository on a `feature` branch
//! cut from `main` with no commit of its own — for the needs-review warning
//! and `--start-commit`. Each golden records every step's command, exit
//! status, stdout and stderr, with the temporary root replaced by `<root>`,
//! the source checkout by `<source>`, the fixture commit by `<fixture>`, the
//! source checkout's HEAD by `<source-head>` (full or abbreviated), a timestamp a write stamps by
//! `<now>` and today's date by `<today>`. The goldens are written only by the
//! ignored [`bless_task_render_goldens`] case, which runs the binary.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command as StdCommand;

use assert_cmd::Command;
use tempfile::TempDir;

const BLESS: &str = "cargo nextest run -p rdm-cli --test cli_task_render --run-ignored only -E 'test(=bless_task_render_goldens)'";

/// The plan files, relative to `projects/test/`.
const FILES: &[(&str, &str)] = &[
    (
        "project.md",
        "---
name: test
title: Test
---
",
    ),
    (
        "roadmaps/alpha/roadmap.md",
        "---
project: test
roadmap: alpha
title: Alpha
phases:
- rdm:phase/alpha/phase-1-one
- rdm:phase/alpha/phase-2-two
---

The alpha roadmap.
",
    ),
    (
        "roadmaps/alpha/phase-1-one.md",
        "---
phase: 1
title: One
status: done
completed: 2026-01-04
---

Build the parser.
",
    ),
    (
        "roadmaps/alpha/phase-2-two.md",
        "---
phase: 2
title: Two
status: in-progress
---

Ship it.
",
    ),
    (
        "tasks/fix-it.md",
        "---
project: test
title: Fix it
status: in-progress
priority: high
created: 2026-01-02
tags:
- bug
- lexer
---

Fix the bug in the lexer.

It drops the last token.
",
    ),
    (
        "tasks/other.md",
        "---
project: test
title: Other
status: open
priority: low
created: 2026-01-03
---

Another task.
",
    ),
    (
        "tasks/dup.md",
        "---
project: test
title: Duplicate of fix it
status: open
priority: medium
created: 2026-01-04
tags:
- bug
---

The lexer drops a token.
",
    ),
    (
        "tasks/reviewing.md",
        "---
project: test
title: Reviewing
status: needs-review
priority: medium
created: 2026-01-04
review_sha: a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1
review_branch: task/reviewing
---

Awaiting review.
",
    ),
    (
        "tasks/finished.md",
        "---
project: test
title: Finished
status: done
priority: critical
created: 2026-01-01
completed: 2026-01-05
commit: b2b2b2b2
---

All done.
",
    ),
    (
        "tasks/dropped.md",
        "---
project: test
title: Dropped
status: wont-fix
priority: low
created: 2026-01-01
completed: 2026-01-06
close_reason: no longer needed
tags:
- cleanup
---

Not worth it.
",
    ),
    (
        "plans/plan-a.md",
        "---
project: test
plan: plan-a
title: Plan A
implements: rdm:task/fix-it
status: approved
created: 2026-01-05
updated: 2026-01-05
---

Fix the lexer.
",
    ),
];

/// Where a step runs.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Cwd {
    /// A directory outside any git repository.
    Outside,
    /// The source checkout (see the module docs).
    Source,
}

/// One pinned sequence of runs of the binary, against a fresh plan repo.
struct Case {
    /// The golden's file stem.
    name: String,
    /// Each step's working directory and arguments after `rdm --root
    /// <root>`; `{fixture}` is the fixture commit and `{source-head}` the
    /// source checkout's HEAD. `--project test` is appended unless the step
    /// names a project itself.
    steps: Vec<(Cwd, Vec<String>)>,
}

fn steps_in(name: impl Into<String>, steps: &[(Cwd, &[&str])]) -> Case {
    Case {
        name: name.into(),
        steps: steps
            .iter()
            .map(|(cwd, args)| (*cwd, args.iter().map(ToString::to_string).collect()))
            .collect(),
    }
}

fn steps(name: impl Into<String>, steps: &[&[&str]]) -> Case {
    let steps: Vec<(Cwd, &[&str])> = steps.iter().map(|args| (Cwd::Outside, *args)).collect();
    steps_in(name, &steps)
}

fn case(name: impl Into<String>, args: &[&str]) -> Case {
    steps(name, &[args])
}

/// `case` once per format.
fn formats(name: &str, args: &[&str], formats: &[&str]) -> Vec<Case> {
    formats
        .iter()
        .map(|format| {
            let mut full = args.to_vec();
            full.extend_from_slice(&["--format", format]);
            case(format!("{name}.{format}"), &full)
        })
        .collect()
}

const ALL_FORMATS: &[&str] = &["human", "json", "markdown", "table"];

#[allow(clippy::too_many_lines)]
fn cases() -> Vec<Case> {
    let mut cases = Vec::new();
    // `task create`.
    for format in ["human", "json"] {
        cases.push(steps(
            format!("create.{format}"),
            &[
                &[
                    "task",
                    "create",
                    "new-task",
                    "--title",
                    "New task",
                    "--priority",
                    "high",
                    "--tags",
                    "bug,ui",
                    "--body",
                    "The new task.",
                    "--no-edit",
                    "--format",
                    format,
                ],
                &["task", "show", "new-task", "--format", "json"],
            ],
        ));
    }
    cases.push(case(
        "refuse-create-duplicate",
        &["task", "create", "fix-it", "--title", "Again", "--no-edit"],
    ));
    // `task list`.
    cases.extend(formats("list", &["task", "list"], ALL_FORMATS));
    cases.extend(formats(
        "list-status-all",
        &["task", "list", "--status", "all"],
        ALL_FORMATS,
    ));
    cases.extend(formats(
        "list-active",
        &["task", "list", "--active"],
        ALL_FORMATS,
    ));
    cases.extend(formats(
        "list-priority",
        &["task", "list", "--priority", "high"],
        ALL_FORMATS,
    ));
    cases.extend(formats(
        "list-tag",
        &["task", "list", "--status", "all", "--tag", "bug"],
        ALL_FORMATS,
    ));
    cases.extend(formats(
        "list-empty",
        &["task", "list", "--status", "blocked"],
        ALL_FORMATS,
    ));
    // `task show`.
    for (name, slug) in [
        ("show-fix-it", "fix-it"),
        ("show-finished", "finished"),
        ("show-dropped", "dropped"),
        ("show-reviewing", "reviewing"),
    ] {
        cases.extend(formats(
            name,
            &["task", "show", slug],
            &["human", "markdown", "json"],
        ));
    }
    cases.extend(formats(
        "show-no-body",
        &["task", "show", "fix-it", "--no-body"],
        &["human", "markdown", "json"],
    ));
    cases.push(case(
        "show-numbered",
        &["task", "show", "fix-it", "--numbered"],
    ));
    cases.push(case(
        "refuse-show-table",
        &["task", "show", "fix-it", "--format", "table"],
    ));
    cases.push(case("refuse-show-missing", &["task", "show", "nope"]));
    for format in ["human", "markdown", "json"] {
        cases.push(steps(
            format!("show-at.{format}"),
            &[
                &[
                    "task",
                    "update",
                    "other",
                    "--body",
                    "A rewritten task.",
                    "--no-edit",
                ],
                &[
                    "task",
                    "show",
                    "other",
                    "--at",
                    "{fixture}",
                    "--format",
                    format,
                ],
                &["task", "show", "other", "--format", format],
            ],
        ));
    }
    // `task history`.
    cases.extend(formats(
        "history",
        &["task", "history", "fix-it"],
        &["human", "json"],
    ));
    for format in ["human", "json"] {
        cases.push(steps(
            format!("history-staged.{format}"),
            &[
                &["task", "create", "staged", "--title", "Staged", "--no-edit"],
                &["task", "history", "staged", "--format", format],
            ],
        ));
    }
    cases.push(case("refuse-history-missing", &["task", "history", "nope"]));
    // `task update`: status transitions.
    cases.push(steps(
        "update-in-progress",
        &[
            &[
                "task",
                "update",
                "other",
                "--status",
                "in-progress",
                "--no-edit",
            ],
            &["task", "show", "other", "--format", "json"],
        ],
    ));
    for format in ["human", "json"] {
        cases.push(steps(
            format!("update-done.{format}"),
            &[
                &[
                    "task",
                    "update",
                    "fix-it",
                    "--status",
                    "done",
                    "--commit",
                    "c3c3c3c3",
                    "--no-edit",
                    "--format",
                    format,
                ],
                &["task", "show", "fix-it", "--format", "json"],
            ],
        ));
    }
    cases.push(steps(
        "update-redone",
        &[
            &[
                "task",
                "update",
                "finished",
                "--status",
                "done",
                "--commit",
                "d4d4d4d4",
                "--no-edit",
            ],
            &["task", "show", "finished", "--format", "json"],
        ],
    ));
    cases.push(steps(
        "update-reopen",
        &[
            &[
                "task",
                "update",
                "finished",
                "--status",
                "open",
                "--no-edit",
            ],
            &["task", "show", "finished", "--format", "json"],
        ],
    ));
    cases.push(steps_in(
        "update-needs-review",
        &[
            (
                Cwd::Source,
                &[
                    "task",
                    "update",
                    "fix-it",
                    "--status",
                    "needs-review",
                    "--no-edit",
                ],
            ),
            (
                Cwd::Outside,
                &["task", "show", "fix-it", "--format", "json"],
            ),
        ],
    ));
    cases.push(steps(
        "update-wont-fix-reason",
        &[
            &[
                "task",
                "update",
                "other",
                "--status",
                "wont-fix",
                "--reason",
                "superseded elsewhere",
                "--no-edit",
            ],
            &["task", "show", "other"],
        ],
    ));
    cases.push(steps(
        "update-clear-reason",
        &[
            &[
                "task",
                "update",
                "dropped",
                "--status",
                "open",
                "--clear-reason",
                "--no-edit",
            ],
            &["task", "show", "dropped", "--format", "json"],
        ],
    ));
    // `task update`: fields.
    cases.push(steps(
        "update-tags",
        &[
            &["task", "update", "fix-it", "--tags", "one,two", "--no-edit"],
            &["task", "show", "fix-it", "--no-body"],
        ],
    ));
    cases.push(steps(
        "update-add-remove-tag",
        &[
            &[
                "task",
                "update",
                "fix-it",
                "--add-tag",
                "parser",
                "--remove-tag",
                "lexer",
                "--no-edit",
            ],
            &["task", "show", "fix-it", "--no-body"],
        ],
    ));
    cases.push(case(
        "refuse-update-tags-conflict",
        &[
            "task",
            "update",
            "fix-it",
            "--tags",
            "one",
            "--add-tag",
            "two",
            "--no-edit",
        ],
    ));
    cases.push(steps(
        "update-title-priority",
        &[
            &[
                "task",
                "update",
                "other",
                "--title",
                "Other, renamed",
                "--priority",
                "critical",
                "--no-edit",
            ],
            &["task", "list"],
        ],
    ));
    cases.push(case(
        "refuse-update-clobber",
        &["task", "update", "fix-it", "--body", "", "--no-edit"],
    ));
    cases.push(steps(
        "update-clear-body",
        &[
            &["task", "update", "fix-it", "--clear-body", "--no-edit"],
            &["task", "show", "fix-it", "--format", "json"],
        ],
    ));
    cases.push(case(
        "refuse-update-empty-title",
        &["task", "update", "fix-it", "--title", " ", "--no-edit"],
    ));
    cases.push(case(
        "refuse-update-missing",
        &["task", "update", "nope", "--status", "done", "--no-edit"],
    ));
    cases.push(case(
        "refuse-update-override-without-reviewed",
        &[
            "task",
            "update",
            "fix-it",
            "--status",
            "done",
            "--override-gate",
            "because",
            "--no-edit",
        ],
    ));
    cases.push(steps_in(
        "refuse-update-second-start-commit",
        &[
            (Cwd::Source, &["worktree", "add", "task/other"]),
            (
                Cwd::Source,
                &[
                    "task",
                    "update",
                    "other",
                    "--start-commit",
                    "{source-head}",
                    "--no-edit",
                ],
            ),
            (Cwd::Outside, &["task", "show", "other", "--format", "json"]),
            (
                Cwd::Source,
                &[
                    "task",
                    "update",
                    "other",
                    "--start-commit",
                    "{source-head}",
                    "--no-edit",
                ],
            ),
        ],
    ));
    // `task merge`.
    for format in ["human", "json"] {
        cases.push(steps(
            format!("merge.{format}"),
            &[
                &[
                    "task",
                    "merge",
                    "fix-it",
                    "--from",
                    "dup",
                    "--no-edit",
                    "--format",
                    format,
                ],
                &["task", "show", "fix-it"],
                &["task", "show", "dup", "--format", "json"],
            ],
        ));
    }
    cases.push(steps(
        "merge-rerun",
        &[
            &["task", "merge", "fix-it", "--from", "dup", "--no-edit"],
            &["task", "merge", "fix-it", "--from", "dup", "--no-edit"],
            &["task", "show", "fix-it"],
        ],
    ));
    cases.push(case(
        "refuse-merge-into-self",
        &["task", "merge", "fix-it", "--from", "fix-it", "--no-edit"],
    ));
    cases.push(case(
        "refuse-merge-missing-source",
        &["task", "merge", "fix-it", "--from", "nope", "--no-edit"],
    ));
    // `rdm promote`.
    for format in ["human", "json"] {
        cases.push(steps(
            format!("promote-roadmap.{format}"),
            &[
                &[
                    "promote",
                    "other",
                    "--roadmap-slug",
                    "other-roadmap",
                    "--format",
                    format,
                ],
                &["roadmap", "show", "other-roadmap"],
                &["task", "list", "--status", "all"],
            ],
        ));
        cases.push(steps(
            format!("promote-into.{format}"),
            &[
                &[
                    "promote",
                    "other",
                    "--into",
                    "alpha",
                    "--no-edit",
                    "--format",
                    format,
                ],
                &["phase", "list", "--roadmap", "alpha"],
                &["phase", "show", "3", "--roadmap", "alpha"],
                &["task", "show", "other", "--format", "json"],
            ],
        ));
    }
    cases.push(steps(
        "promote-into-body",
        &[
            &[
                "promote",
                "other",
                "--into",
                "alpha",
                "--body",
                "A phase body.",
                "--no-edit",
            ],
            &["phase", "show", "3", "--roadmap", "alpha"],
        ],
    ));
    cases.push(steps(
        "refuse-promote-consolidated",
        &[
            &["promote", "other", "--into", "alpha", "--no-edit"],
            &["promote", "other", "--into", "alpha", "--no-edit"],
        ],
    ));
    cases.push(case(
        "refuse-promote-missing",
        &["promote", "nope", "--roadmap-slug", "nope-roadmap"],
    ));
    cases.push(case(
        "refuse-promote-duplicate-roadmap",
        &["promote", "other", "--roadmap-slug", "alpha"],
    ));
    // `rdm tree` prints the task leaves.
    cases.extend(formats("tree", &["tree"], &["human", "json", "markdown"]));
    cases.extend(formats(
        "tree-active",
        &["tree", "--active"],
        &["human", "json", "markdown"],
    ));
    cases
}

fn expected_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("rdm-cli has a parent directory")
        .join("tests/fixtures/task-render/expected")
}

/// `git` in `dir`, with a fixed identity and dates and no user or system
/// config.
fn git(dir: &Path, args: &[&str]) -> String {
    let out = StdCommand::new("git")
        .args(args)
        .current_dir(dir)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "Fixture")
        .env("GIT_AUTHOR_EMAIL", "fixture@example.com")
        .env("GIT_AUTHOR_DATE", "2026-01-08T00:00:00Z")
        .env("GIT_COMMITTER_NAME", "Fixture")
        .env("GIT_COMMITTER_EMAIL", "fixture@example.com")
        .env("GIT_COMMITTER_DATE", "2026-01-08T00:00:00Z")
        .output()
        .expect("run git");
    assert!(
        out.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).expect("git output is UTF-8")
}

/// `rdm` against `root`, with the host's plan-repo and session variables
/// cleared, and state and config in temp dirs.
fn rdm(root: &Path, config: &Path, state: &Path) -> Command {
    let mut cmd = Command::cargo_bin("rdm").expect("rdm binary");
    cmd.env_remove("RDM_ROOT")
        .env_remove("RDM_PROJECT")
        .env_remove("RDM_FORMAT")
        .env_remove("CLAUDE_CODE_SESSION_ID")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("TZ", "UTC")
        .env("RDM_REVIEW_AUTHOR", "tester")
        .env("RDM_SESSION", "cli-task-render-test")
        .env("XDG_STATE_HOME", state)
        .env("XDG_CONFIG_HOME", config)
        .arg("--root")
        .arg(root);
    cmd
}

/// A source checkout: one commit on `main`, then a `feature` branch cut
/// from it with nothing of its own. Returns its HEAD.
fn source_checkout(dir: &Path) -> String {
    git(dir, &["init", "-q", "-b", "main"]);
    fs::write(dir.join("README"), "source\n").expect("write source file");
    git(dir, &["add", "README"]);
    git(dir, &["commit", "-q", "-m", "initial"]);
    git(dir, &["checkout", "-q", "-b", "feature"]);
    git(dir, &["rev-parse", "HEAD"]).trim().to_string()
}

/// Every form of `path` the binary may print, longest first.
fn forms(path: &Path) -> Vec<String> {
    let mut forms = vec![path.display().to_string()];
    if let Ok(canonical) = path.canonicalize() {
        forms.push(canonical.display().to_string());
    }
    forms.sort_by_key(|form| std::cmp::Reverse(form.len()));
    forms
}

/// Replaces the temporary root and source checkout, the fixture and source
/// commits, a timestamp stamped today with `<now>`, and today's date with
/// their placeholders.
fn normalize(
    text: &str,
    root: &Path,
    source: &Path,
    fixture: &str,
    source_head: &str,
    today: &str,
) -> String {
    let mut text = text.to_string();
    for path in forms(root) {
        text = text.replace(&path, "<root>");
    }
    for path in forms(source) {
        text = text.replace(&path, "<source>");
    }
    let now = regex::Regex::new(&format!(r"{today}T\d{{2}}:\d{{2}}:\d{{2}}(\.\d+)?Z"))
        .expect("a valid timestamp pattern");
    let text = now.replace_all(&text, "<now>");
    text.replace(fixture, "<fixture>")
        .replace(&fixture[..7], "<fixture>")
        .replace(source_head, "<source-head>")
        .replace(&source_head[..7], "<source-head>")
        .replace(today, "<today>")
}

/// The goldens, captured from the binary over the hand-written plan repo.
fn capture() -> Vec<(String, String)> {
    let outside = TempDir::new().expect("temp cwd");
    let mut goldens = Vec::new();
    for case in cases() {
        let root = TempDir::new().expect("temp plan root");
        // The source checkout sits one level down, so the worktrees `rdm
        // worktree add` creates beside it stay inside the temp dir.
        let source_parent = TempDir::new().expect("temp source parent");
        let source = source_parent.path().join("src");
        fs::create_dir(&source).expect("create source checkout");
        let config = TempDir::new().expect("temp config home");
        let state = TempDir::new().expect("temp state dir");
        let out = rdm(root.path(), config.path(), state.path())
            .arg("init")
            .current_dir(outside.path())
            .output()
            .expect("run rdm init");
        assert!(
            out.status.success(),
            "rdm init failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let project = root.path().join("projects/test");
        for (path, text) in FILES {
            let path = project.join(path);
            fs::create_dir_all(path.parent().expect("a file has a parent")).expect("create dir");
            fs::write(path, text).expect("write plan file");
        }
        git(root.path(), &["add", "-A"]);
        git(root.path(), &["commit", "-q", "-m", "fixture"]);
        let fixture = git(root.path(), &["rev-parse", "HEAD"]).trim().to_string();
        let source_head = source_checkout(&source);
        let today = jiff::Timestamp::now()
            .to_zoned_datetime(jiff::tz::TimeZone::UTC)
            .date()
            .to_string();

        let mut text = String::new();
        for (cwd, step) in &case.steps {
            let args: Vec<String> = step
                .iter()
                .map(|arg| {
                    arg.replace("{fixture}", &fixture)
                        .replace("{source-head}", &source_head)
                })
                .collect();
            let mut cmd = rdm(root.path(), config.path(), state.path());
            cmd.args(&args);
            let shown = if args.iter().any(|arg| arg == "--project") {
                args.join(" ")
            } else {
                cmd.args(["--project", "test"]);
                format!("{} --project test", args.join(" "))
            };
            let dir = match cwd {
                Cwd::Outside => outside.path(),
                Cwd::Source => &source,
            };
            let out = cmd.current_dir(dir).output().expect("run rdm");
            let status = out
                .status
                .code()
                .map_or_else(|| "signal".to_string(), |code| code.to_string());
            let place = match cwd {
                Cwd::Outside => "",
                Cwd::Source => "(in <source>) ",
            };
            text.push_str(&format!(
                "{place}$ rdm {shown}\nstatus: {status}\n--- stdout\n{}--- stderr\n{}",
                String::from_utf8(out.stdout).expect("stdout is UTF-8"),
                String::from_utf8(out.stderr).expect("stderr is UTF-8"),
            ));
        }
        let text = normalize(&text, root.path(), &source, &fixture, &source_head, &today);
        goldens.push((format!("{}.txt", case.name), text));
    }
    goldens
}

#[test]
fn output_matches_committed_goldens() {
    for (name, captured) in capture() {
        let path = expected_dir().join(&name);
        let committed = fs::read_to_string(&path).unwrap_or_default();
        assert!(
            captured == committed,
            "rdm task output drifted from {}.\n--- captured ---\n{captured}\n--- committed ---\n{committed}\nIf the change is intentional, re-bless with:\n  {BLESS}\nand review `git diff tests/fixtures/task-render/expected/`.",
            path.display()
        );
    }
}

/// Rewrites the goldens from the binary. Run deliberately (see [`BLESS`]),
/// then review the diff.
#[test]
#[ignore = "writes tests/fixtures/task-render/expected/; run deliberately to re-bless"]
fn bless_task_render_goldens() {
    let dir = expected_dir();
    if dir.is_dir() {
        fs::remove_dir_all(&dir).expect("clear expected dir");
    }
    fs::create_dir_all(&dir).expect("create expected dir");
    for (name, text) in capture() {
        fs::write(dir.join(name), text).expect("write golden");
    }
}
