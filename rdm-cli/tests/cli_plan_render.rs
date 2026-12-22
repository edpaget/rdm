//! Every `rdm plan` command, and the plan rows `phase show`, `task show`
//! and `review submit` produce, pinned byte for byte against goldens under
//! `tests/fixtures/plan-render/expected/`.
//!
//! The plan items and reviews are hand-written files with fixed dates and
//! ids, committed to the plan repo with a fixed identity and fixed dates,
//! so `--at` has a revision to read. Each case runs its steps, in order,
//! against a plan repo freshly written for it, so a mutating step never
//! leaks into another case. Each golden records every step's command, exit
//! status, stdout and stderr, with the temporary root replaced by
//! `<root>`, the fixture commit by `<fixture>`, a timestamp a write stamps
//! by `<now>` and today's date by `<today>`. The goldens are written only by the ignored
//! [`bless_plan_render_goldens`] case, which runs the binary.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command as StdCommand;

use assert_cmd::Command;
use tempfile::TempDir;

const BLESS: &str = "cargo nextest run -p rdm-cli --test cli_plan_render --run-ignored only -E 'test(=bless_plan_render_goldens)'";

/// A draft review on `plan/plan-b` with one comment.
const DRAFT_ON_B: &str = "2026-01-10-1000-aaaa";
/// A draft review on the superseded `plan/plan-old` with one comment.
const DRAFT_ON_OLD: &str = "2026-01-10-1100-bbbb";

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
status: in-progress
---

Build the parser.
",
    ),
    (
        "roadmaps/alpha/phase-2-two.md",
        "---
phase: 2
title: Two
status: not-started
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
---

Fix the bug in the lexer.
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
    (
        "plans/plan-old.md",
        "---
project: test
plan: plan-old
title: Old plan
implements: rdm:phase/alpha/phase-1-one
status: superseded
created: 2026-01-04
updated: 2026-01-06
---

The first attempt.
",
    ),
    (
        "plans/plan-b.md",
        "---
project: test
plan: plan-b
title: Plan B
implements: rdm:phase/alpha/phase-1-one
supersedes: rdm:plan/plan-old
status: draft
created: 2026-01-06
updated: 2026-01-07
---

Parse with a hand-written lexer.

Then test the parser.
",
    ),
    (
        "reviews/2026-01-10-1000-aaaa.md",
        "---
id: 2026-01-10-1000-aaaa
author: tester
target:
  kind: plan
  slug: plan-b
state: draft
created: 2026-01-10T10:00:00Z
comments:
- id: 1
  status: open
  anchor_state: whole-document
  body: Looks fine.
---
",
    ),
    (
        "reviews/2026-01-10-1100-bbbb.md",
        "---
id: 2026-01-10-1100-bbbb
author: tester
target:
  kind: plan
  slug: plan-old
state: draft
created: 2026-01-10T11:00:00Z
comments:
- id: 1
  status: open
  anchor_state: whole-document
  body: Late approval.
---
",
    ),
    (
        "reviews/2026-01-09-1000-cccc.md",
        "---
id: 2026-01-09-1000-cccc
author: someone-else
target:
  kind: plan
  slug: plan-b
state: submitted
verdict: comment
created: 2026-01-09T10:00:00Z
submitted: 2026-01-09T10:05:00Z
comments:
- id: 1
  status: open
  anchor_state: whole-document
  body: Name the lexer.
---

A thought.
",
    ),
    (
        "reviews/2026-01-09-1100-dddd.md",
        "---
id: 2026-01-09-1100-dddd
author: tester
target:
  kind: change
  head: a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1
  base: b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2
state: submitted
verdict: approve
created: 2026-01-09T11:00:00Z
submitted: 2026-01-09T11:05:00Z
implements: rdm:plan/plan-b
change_branch: main
comments: []
---

Ships the parser.
",
    ),
    (
        "reviews/2026-01-09-1200-eeee.md",
        "---
id: 2026-01-09-1200-eeee
author: tester
target:
  kind: change
  head: c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3
  base: a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1
state: draft
created: 2026-01-09T12:00:00Z
implements: rdm:plan/plan-b
comments: []
---
",
    ),
];

/// One pinned sequence of runs of the binary, against a fresh plan repo.
struct Case {
    /// The golden's file stem.
    name: String,
    /// Each step's arguments after `rdm --root <root>`; `{fixture}` is the
    /// fixture commit. `--project test` is appended unless the step names
    /// a project itself.
    steps: Vec<Vec<String>>,
}

fn steps(name: impl Into<String>, steps: &[&[&str]]) -> Case {
    Case {
        name: name.into(),
        steps: steps
            .iter()
            .map(|args| args.iter().map(ToString::to_string).collect())
            .collect(),
    }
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

#[allow(clippy::too_many_lines)]
fn cases() -> Vec<Case> {
    let mut cases = Vec::new();
    // `plan create`.
    for format in ["human", "json"] {
        cases.push(steps(
            format!("create.{format}"),
            &[
                &[
                    "plan",
                    "create",
                    "plan-new",
                    "--title",
                    "New plan",
                    "--implements",
                    "task/other",
                    "--body",
                    "The new plan.",
                    "--no-edit",
                    "--format",
                    format,
                ],
                &["plan", "show", "plan-new", "--format", "json"],
            ],
        ));
    }
    cases.push(steps(
        "create-numeric-phase",
        &[
            &[
                "plan",
                "create",
                "plan-new",
                "--implements",
                "phase/alpha/2",
                "--no-edit",
                "--format",
                "json",
            ],
            &["plan", "list", "--implements", "phase/alpha/phase-2-two"],
        ],
    ));
    cases.push(steps(
        "create-supersedes",
        &[
            &[
                "plan",
                "create",
                "plan-new",
                "--title",
                "Third try",
                "--implements",
                "phase/alpha/phase-1-one",
                "--supersedes",
                "plan/plan-b",
                "--no-edit",
            ],
            &["plan", "list"],
            &["plan", "show", "plan-b", "--format", "json", "--no-body"],
        ],
    ));
    for (name, args) in [
        (
            "refuse-create-implements-missing",
            &["plan-new", "--implements", "task/nope"][..],
        ),
        (
            "refuse-create-implements-roadmap",
            &["plan-new", "--implements", "roadmap/alpha"][..],
        ),
        (
            "refuse-create-implements-plan",
            &["plan-new", "--implements", "plan/plan-a"][..],
        ),
        (
            "refuse-create-implements-malformed",
            &["plan-new", "--implements", "nonsense"][..],
        ),
        (
            "refuse-create-supersedes-task",
            &[
                "plan-new",
                "--implements",
                "task/other",
                "--supersedes",
                "task/fix-it",
            ][..],
        ),
        (
            "refuse-create-supersedes-self",
            &[
                "plan-new",
                "--implements",
                "task/other",
                "--supersedes",
                "plan/plan-new",
            ][..],
        ),
        (
            "refuse-create-supersedes-missing",
            &[
                "plan-new",
                "--implements",
                "task/other",
                "--supersedes",
                "plan/nope",
            ][..],
        ),
        (
            "refuse-create-duplicate",
            &["plan-a", "--implements", "task/other"][..],
        ),
        (
            "refuse-create-unknown-project",
            &[
                "plan-new",
                "--implements",
                "task/other",
                "--project",
                "nope",
            ][..],
        ),
    ] {
        let mut full = vec!["plan", "create"];
        full.extend_from_slice(args);
        full.push("--no-edit");
        cases.push(case(name, &full));
    }
    // `plan show`.
    for (name, plan) in [("show-a", "plan-a"), ("show-b", "plan-b")] {
        cases.extend(formats(
            name,
            &["plan", "show", plan],
            &["human", "markdown", "json"],
        ));
    }
    cases.extend(formats(
        "show-b-no-body",
        &["plan", "show", "plan-b", "--no-body"],
        &["human", "markdown", "json"],
    ));
    cases.push(case(
        "show-numbered",
        &["plan", "show", "plan-b", "--numbered"],
    ));
    cases.push(case(
        "show-table",
        &["plan", "show", "plan-b", "--format", "table"],
    ));
    cases.push(case("show-missing", &["plan", "show", "nope"]));
    for format in ["human", "markdown", "json"] {
        cases.push(steps(
            format!("show-at.{format}"),
            &[
                &[
                    "plan",
                    "update",
                    "plan-b",
                    "--body",
                    "A rewritten plan.",
                    "--no-edit",
                ],
                &[
                    "plan",
                    "show",
                    "plan-b",
                    "--at",
                    "{fixture}",
                    "--format",
                    format,
                ],
                &["plan", "show", "plan-b", "--format", format],
            ],
        ));
    }
    cases.push(case(
        "show-at-unknown",
        &["plan", "show", "plan-b", "--at", "deadbeef"],
    ));
    // `plan list`.
    cases.extend(formats(
        "list",
        &["plan", "list"],
        &["human", "table", "markdown", "json"],
    ));
    for (name, args) in [
        (
            "list-implements-number",
            &["--implements", "phase/alpha/1"][..],
        ),
        (
            "list-implements-stem",
            &["--implements", "phase/alpha/phase-1-one"][..],
        ),
        ("list-implements-task", &["--implements", "task/fix-it"][..]),
        (
            "list-implements-change",
            &["--implements", "change/a1a1a1a"][..],
        ),
        ("list-status", &["--status", "superseded"][..]),
        ("list-empty", &["--status", "rejected"][..]),
    ] {
        let mut full = vec!["plan", "list"];
        full.extend_from_slice(args);
        cases.extend(formats(name, &full, &["human", "json"]));
    }
    cases.push(case(
        "refuse-list-implements-malformed",
        &["plan", "list", "--implements", "nonsense"],
    ));
    // `plan update`.
    cases.push(steps(
        "update-title",
        &[
            &["plan", "update", "plan-b", "--title", "Plan B, renamed"],
            &["plan", "show", "plan-b", "--format", "json"],
        ],
    ));
    cases.push(steps(
        "update-body",
        &[
            &["plan", "update", "plan-a", "--body", "A new body."],
            &["plan", "show", "plan-a"],
        ],
    ));
    cases.push(steps(
        "update-clear-body",
        &[
            &["plan", "update", "plan-a", "--clear-body"],
            &["plan", "show", "plan-a", "--format", "json"],
        ],
    ));
    cases.push(case(
        "refuse-update-clobber",
        &["plan", "update", "plan-a", "--body", ""],
    ));
    cases.push(case(
        "refuse-update-missing",
        &["plan", "update", "nope", "--title", "X"],
    ));
    cases.push(case(
        "refuse-update-empty-title",
        &["plan", "update", "plan-a", "--title", " "],
    ));
    // `plan delete`.
    cases.push(steps(
        "delete-force",
        &[&["plan", "delete", "plan-a", "--force"], &["plan", "list"]],
    ));
    cases.push(case(
        "refuse-delete-unforced",
        &["plan", "delete", "plan-a"],
    ));
    cases.push(case(
        "refuse-delete-missing",
        &["plan", "delete", "nope", "--force"],
    ));
    // `phase show` and `task show` list the plans implementing them.
    cases.extend(formats(
        "phase-show",
        &["phase", "show", "1", "--roadmap", "alpha"],
        &["human", "markdown", "json"],
    ));
    cases.extend(formats(
        "task-show",
        &["task", "show", "fix-it"],
        &["human", "markdown", "json"],
    ));
    // A review's verdict derives the plan's status.
    for (name, verdict, review, plan) in [
        ("submit-approve", "approve", DRAFT_ON_B, "plan-b"),
        (
            "submit-request-changes",
            "request-changes",
            DRAFT_ON_B,
            "plan-b",
        ),
        ("submit-comment", "comment", DRAFT_ON_B, "plan-b"),
        (
            "submit-approve-superseded",
            "approve",
            DRAFT_ON_OLD,
            "plan-old",
        ),
    ] {
        cases.push(steps(
            name,
            &[
                &[
                    "review",
                    "submit",
                    review,
                    "--verdict",
                    verdict,
                    "--no-edit",
                ],
                &["plan", "show", plan, "--format", "json"],
                &["plan", "show", plan],
            ],
        ));
    }
    cases
}

fn expected_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("rdm-cli has a parent directory")
        .join("tests/fixtures/plan-render/expected")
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
/// cleared, the review author fixed, and state and config in temp dirs.
fn rdm(root: &Path, config: &Path, state: &Path) -> Command {
    let mut cmd = Command::cargo_bin("rdm").expect("rdm binary");
    cmd.env_remove("RDM_ROOT")
        .env_remove("RDM_PROJECT")
        .env_remove("RDM_FORMAT")
        .env_remove("CLAUDE_CODE_SESSION_ID")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env("TZ", "UTC")
        .env("RDM_REVIEW_AUTHOR", "tester")
        .env("RDM_SESSION", "cli-plan-render-test")
        .env("XDG_STATE_HOME", state)
        .env("XDG_CONFIG_HOME", config)
        .arg("--root")
        .arg(root);
    cmd
}

/// Replaces the temporary root (its canonical form too, longest first),
/// the fixture commit, a timestamp stamped today with `<now>`, and today's
/// date with their placeholders.
fn normalize(text: &str, root: &Path, fixture: &str, today: &str) -> String {
    let mut roots = vec![root.display().to_string()];
    if let Ok(canonical) = root.canonicalize() {
        roots.push(canonical.display().to_string());
    }
    roots.sort_by_key(|path| std::cmp::Reverse(path.len()));
    let mut text = text.to_string();
    for path in roots {
        text = text.replace(&path, "<root>");
    }
    let now = regex::Regex::new(&format!(r"{today}T\d{{2}}:\d{{2}}:\d{{2}}(\.\d+)?Z"))
        .expect("a valid timestamp pattern");
    let text = now.replace_all(&text, "<now>");
    text.replace(fixture, "<fixture>").replace(today, "<today>")
}

/// The goldens, captured from the binary over the hand-written plan repo.
fn capture() -> Vec<(String, String)> {
    let outside = TempDir::new().expect("temp cwd");
    let mut goldens = Vec::new();
    for case in cases() {
        let root = TempDir::new().expect("temp plan root");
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
        let today = jiff::Timestamp::now()
            .to_zoned_datetime(jiff::tz::TimeZone::UTC)
            .date()
            .to_string();

        let mut text = String::new();
        for step in &case.steps {
            let args: Vec<String> = step
                .iter()
                .map(|arg| arg.replace("{fixture}", &fixture))
                .collect();
            let mut cmd = rdm(root.path(), config.path(), state.path());
            cmd.args(&args);
            let shown = if args.iter().any(|arg| arg == "--project") {
                args.join(" ")
            } else {
                cmd.args(["--project", "test"]);
                format!("{} --project test", args.join(" "))
            };
            let out = cmd.current_dir(outside.path()).output().expect("run rdm");
            let status = out
                .status
                .code()
                .map_or_else(|| "signal".to_string(), |code| code.to_string());
            text.push_str(&format!(
                "$ rdm {shown}\nstatus: {status}\n--- stdout\n{}--- stderr\n{}",
                String::from_utf8(out.stdout).expect("stdout is UTF-8"),
                String::from_utf8(out.stderr).expect("stderr is UTF-8"),
            ));
        }
        let text = normalize(&text, root.path(), &fixture, &today);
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
            "rdm plan output drifted from {}.\n--- captured ---\n{captured}\n--- committed ---\n{committed}\nIf the change is intentional, re-bless with:\n  {BLESS}\nand review `git diff tests/fixtures/plan-render/expected/`.",
            path.display()
        );
    }
}

/// Rewrites the goldens from the binary. Run deliberately (see [`BLESS`]),
/// then review the diff.
#[test]
#[ignore = "writes tests/fixtures/plan-render/expected/; run deliberately to re-bless"]
fn bless_plan_render_goldens() {
    let dir = expected_dir();
    if dir.is_dir() {
        fs::remove_dir_all(&dir).expect("clear expected dir");
    }
    fs::create_dir_all(&dir).expect("create expected dir");
    for (name, text) in capture() {
        fs::write(dir.join(name), text).expect("write golden");
    }
}
