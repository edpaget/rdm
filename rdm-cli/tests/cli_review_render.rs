//! Every `rdm review` command, pinned byte for byte against goldens under
//! `tests/fixtures/review-render/expected/`.
//!
//! The plan items and reviews are hand-written files with fixed dates and
//! ids, and the source repository is committed with a fixed identity and
//! fixed dates, so its SHAs, and so the output, depend on neither the clock
//! nor the machine. Each case runs its steps, in order, against a plan repo
//! freshly written for it, so a mutating step never leaks into another
//! case. Each golden records every step's command, exit status, stdout and
//! stderr, with the temporary paths replaced by `<root>` and `<source>`,
//! and the id of a review a step started replaced by `<started>`. A step
//! runs from a directory outside any checkout unless the case says
//! otherwise. The goldens are written only by the ignored
//! [`bless_review_render_goldens`] case, which runs the binary.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command as StdCommand;

use assert_cmd::Command;
use tempfile::TempDir;

const BLESS: &str = "cargo nextest run -p rdm-cli --test cli_review_render --run-ignored only -E 'test(=bless_review_render_goldens)'";

/// The source repository's first commit's `src/lib.rs`.
const LIB_V1: &str =
    "fn one() {}\nfn two() {}\nfn three() {}\nfn four() {}\nfn five() {}\nfn six() {}\n";

/// The second commit's `src/lib.rs`.
const LIB_V2: &str =
    "fn one() {}\nfn two() {}\nfn three() {}\nfn four_renamed() {}\nfn five() {}\nfn six() {}\n";

/// A draft review on `task/fix-it`, with no comments.
const DRAFT_TASK: &str = "2026-01-10-1000-aaaa";
/// A draft review on `roadmap/alpha`, with no comments.
const DRAFT_ROADMAP: &str = "2026-01-10-1100-bbbb";
/// A draft review on the source repository's second commit.
const DRAFT_CHANGE: &str = "2026-01-10-1200-cccc";
/// A submitted review on `task/fix-it` requesting changes, two open
/// comments.
const SUBMITTED_TASK: &str = "2026-01-11-1000-dddd";
/// A submitted review on the source repository's second commit.
const SUBMITTED_CHANGE: &str = "2026-01-11-1100-eeee";

/// The plan files, relative to `projects/test/`. `{first}` and `{second}`
/// are the source repository's two commits, `{source}` its path.
const FILES: &[(&str, &str)] = &[
    (
        "project.md",
        "---
name: test
title: Test
source:
  repo: \"{source}\"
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
status: needs-review
review_sha: {first}
review_branch: main
---

Build the parser.
Then test the parser.
",
    ),
    (
        "roadmaps/alpha/phase-2-two.md",
        "---
phase: 2
title: Two
status: blocked
blocked_reason: Waiting on the vendor.
---

Ship it.
",
    ),
    (
        "tasks/fix-it.md",
        "---
project: test
title: Fix it
status: needs-review
priority: high
created: 2026-01-02
review_sha: {first}
---

Fix the bug in the lexer.

The lexer drops tokens.
The lexer drops tokens again.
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
        "reviews/2026-01-10-1000-aaaa.md",
        "---
id: 2026-01-10-1000-aaaa
author: tester
target:
  kind: task
  slug: fix-it
state: draft
created: 2026-01-10T10:00:00Z
comments: []
---
",
    ),
    (
        "reviews/2026-01-10-1100-bbbb.md",
        "---
id: 2026-01-10-1100-bbbb
author: tester
target:
  kind: roadmap
  roadmap: alpha
state: draft
created: 2026-01-10T11:00:00Z
comments: []
---
",
    ),
    (
        "reviews/2026-01-10-1200-cccc.md",
        "---
id: 2026-01-10-1200-cccc
author: tester
target:
  kind: change
  head: {second}
  base: {first}
state: draft
created: 2026-01-10T12:00:00Z
change_branch: main
comments: []
---
",
    ),
    (
        "reviews/2026-01-11-1000-dddd.md",
        "---
id: 2026-01-11-1000-dddd
author: tester
target:
  kind: task
  slug: fix-it
state: submitted
verdict: request-changes
created: 2026-01-11T10:00:00Z
submitted: 2026-01-11T10:05:00Z
comments:
- id: 1
  status: open
  anchor:
    anchor_type: text-quote
    quote: Fix the bug
    prefix: ''
    suffix: ' in the lexer.'
  body: Which bug?
- id: 2
  status: open
  anchor_state: whole-document
  body: Add a test.
---

Needs work.
",
    ),
    (
        "reviews/2026-01-11-1100-eeee.md",
        "---
id: 2026-01-11-1100-eeee
author: tester
target:
  kind: change
  head: {second}
  base: {first}
state: submitted
verdict: comment
created: 2026-01-11T11:00:00Z
submitted: 2026-01-11T11:05:00Z
change_branch: main
comments:
- id: 1
  status: open
  anchor:
    anchor_type: file-quote
    path: src/lib.rs
    quote: fn four_renamed() {}
    occurrence: 1
    start_line: 4
    end_line: 4
  body: Rename it back.
- id: 2
  status: addressed
  anchor_state: whole-document
  applied_commit: {second}
  applied_commit_repo: source
  body: Looks right otherwise.
---

The change.
",
    ),
    (
        "reviews/2026-01-09-1000-ffff.md",
        "---
id: 2026-01-09-1000-ffff
author: someone-else
target:
  kind: task
  slug: other
state: addressed
verdict: approve
created: 2026-01-09T10:00:00Z
submitted: 2026-01-09T10:05:00Z
comments:
- id: 1
  status: addressed
  anchor_state: whole-document
  body: Tidy the wording.
  reply: Done.
---

Fine.
",
    ),
];

/// Where a case runs.
#[derive(Clone, Copy)]
enum Cwd {
    /// A directory outside any checkout.
    Outside,
    /// The source repository's checkout.
    Source,
}

/// One pinned sequence of runs of the binary, against a fresh plan repo.
struct Case {
    /// The golden's file stem.
    name: String,
    /// Each step's arguments after `rdm --root <root>`; `{first}` and
    /// `{second}` are the source repository's commits.
    steps: Vec<Vec<String>>,
    /// Where the steps run.
    cwd: Cwd,
}

fn steps(name: impl Into<String>, steps: &[&[&str]]) -> Case {
    Case {
        name: name.into(),
        steps: steps
            .iter()
            .map(|args| args.iter().map(ToString::to_string).collect())
            .collect(),
        cwd: Cwd::Outside,
    }
}

fn case(name: impl Into<String>, args: &[&str]) -> Case {
    steps(name, &[args])
}

/// `case` in `human`, `markdown` and `json`.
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
    // `review start`.
    cases.push(case(
        "start-task",
        &[
            "review",
            "start",
            "--on",
            "task/fix-it",
            "--author",
            "tester",
            "--no-edit",
        ],
    ));
    cases.push(case(
        "start-roadmap",
        &[
            "review",
            "start",
            "--on",
            "roadmap/alpha",
            "--author",
            "tester",
            "--body",
            "Overall.",
            "--no-edit",
        ],
    ));
    cases.push(case(
        "start-change",
        &[
            "review",
            "start",
            "--on",
            "change/{second}",
            "--base",
            "{first}",
            "--implements",
            "plan/plan-a",
            "--author",
            "tester",
            "--no-edit",
        ],
    ));
    // `review comment`, each followed by the review as stored.
    for (name, args, review) in [
        (
            "comment-quote",
            &[
                "--quote",
                "drops tokens",
                "--occurrence",
                "2",
                "--body",
                "Which tokens?",
            ][..],
            DRAFT_TASK,
        ),
        (
            "comment-near-line",
            &[
                "--quote",
                "drops tokens",
                "--near-line",
                "4",
                "--body",
                "Near four.",
            ][..],
            DRAFT_TASK,
        ),
        (
            "comment-line",
            &["--line", "3-4", "--body", "These two lines."][..],
            DRAFT_TASK,
        ),
        (
            "comment-whole-document",
            &["--body", "In general."][..],
            DRAFT_TASK,
        ),
        (
            "comment-file-quote",
            &[
                "--path",
                "src/lib.rs",
                "--quote",
                "fn four_renamed() {}",
                "--body",
                "Rename it back.",
            ][..],
            DRAFT_CHANGE,
        ),
        (
            "comment-intended-path",
            &[
                "--intended-path",
                "src/lib.rs",
                "--anchor-state",
                "outside-hunk",
                "--body",
                "Elsewhere in the file.",
            ][..],
            DRAFT_CHANGE,
        ),
        (
            "comment-change-document",
            &["--document", "task/fix-it", "--body", "The task, too."][..],
            DRAFT_CHANGE,
        ),
        (
            "comment-doc-phase",
            &[
                "--doc",
                "phase/1",
                "--quote",
                "Then test",
                "--body",
                "Test what?",
            ][..],
            DRAFT_ROADMAP,
        ),
        (
            "comment-on-anchor-failure",
            &[
                "--quote",
                "not in the body",
                "--on-anchor-failure",
                "whole-document",
                "--body",
                "Falls back.",
            ][..],
            DRAFT_TASK,
        ),
        (
            "comment-on-anchor-failure-change",
            &[
                "--path",
                "src/lib.rs",
                "--quote",
                "fn seven() {}",
                "--on-anchor-failure",
                "whole-document",
                "--body",
                "Falls back.",
            ][..],
            DRAFT_CHANGE,
        ),
    ] {
        let mut comment = vec!["review", "comment", review];
        comment.extend_from_slice(args);
        comment.push("--no-edit");
        cases.push(steps(
            name,
            &[
                &comment,
                &["review", "show", review, "--format", "json"],
                &["review", "show", review],
            ],
        ));
    }
    // `review comment` refusals.
    for (name, args, review) in [
        (
            "refuse-quote-not-found",
            &["--quote", "no such text", "--body", "x"][..],
            DRAFT_TASK,
        ),
        (
            "refuse-quote-ambiguous",
            &["--quote", "drops tokens", "--body", "x"][..],
            DRAFT_TASK,
        ),
        (
            "refuse-quote-occurrence",
            &[
                "--quote",
                "drops tokens",
                "--occurrence",
                "3",
                "--body",
                "x",
            ][..],
            DRAFT_TASK,
        ),
        ("refuse-not-draft", &["--body", "late"][..], SUBMITTED_TASK),
        (
            "refuse-change-quote-needs-path",
            &["--quote", "fn one() {}", "--body", "x"][..],
            DRAFT_CHANGE,
        ),
        (
            "refuse-change-path-only",
            &["--anchor-state", "outside-hunk", "--body", "x"][..],
            DRAFT_TASK,
        ),
        (
            "refuse-doc-not-roadmap",
            &["--doc", "phase/1", "--body", "x"][..],
            DRAFT_TASK,
        ),
        (
            "refuse-line-out-of-range",
            &["--line", "40", "--body", "x"][..],
            DRAFT_TASK,
        ),
        (
            "refuse-line-on-change",
            &["--line", "2", "--body", "x"][..],
            DRAFT_CHANGE,
        ),
        ("refuse-empty-body", &["--body", "  "][..], DRAFT_TASK),
    ] {
        let mut comment = vec!["review", "comment", review];
        comment.extend_from_slice(args);
        comment.push("--no-edit");
        cases.push(case(name, &comment));
    }
    // `review submit`.
    cases.push(steps(
        "submit",
        &[
            &[
                "review",
                "comment",
                DRAFT_TASK,
                "--body",
                "One thing.",
                "--no-edit",
            ],
            &[
                "review",
                "submit",
                DRAFT_TASK,
                "--verdict",
                "approve",
                "--no-edit",
            ],
        ],
    ));
    cases.push(case(
        "submit-summary-only",
        &[
            "review",
            "submit",
            DRAFT_TASK,
            "--verdict",
            "comment",
            "--body",
            "Just a summary.",
            "--no-edit",
        ],
    ));
    cases.push(case(
        "refuse-submit-empty",
        &[
            "review",
            "submit",
            DRAFT_TASK,
            "--verdict",
            "approve",
            "--no-edit",
        ],
    ));
    cases.push(case(
        "refuse-submit-blank-body",
        &[
            "review",
            "submit",
            DRAFT_TASK,
            "--verdict",
            "approve",
            "--body",
            " ",
            "--no-edit",
        ],
    ));
    cases.push(case(
        "refuse-submit-submitted",
        &[
            "review",
            "submit",
            SUBMITTED_TASK,
            "--verdict",
            "approve",
            "--no-edit",
        ],
    ));
    // `review list`.
    cases.extend(formats(
        "list",
        &["review", "list"],
        &["human", "markdown", "json", "table"],
    ));
    for (name, args) in [
        ("list-state", &["--state", "submitted"][..]),
        ("list-verdict", &["--verdict", "approve"][..]),
        ("list-author", &["--author", "someone-else"][..]),
        ("list-mine", &["--mine"][..]),
        ("list-open-comments", &["--open-comments"][..]),
        ("list-on-task", &["--on", "task/fix-it"][..]),
        ("list-on-change", &["--on", "change/{second}"][..]),
    ] {
        let mut full = vec!["review", "list"];
        full.extend_from_slice(args);
        cases.extend(formats(name, &full, &["human", "json"]));
    }
    // `review requests`.
    cases.extend(formats(
        "requests",
        &["review", "requests"],
        &["human", "markdown", "json"],
    ));
    // `review show`.
    for (name, review) in [
        ("show-task", SUBMITTED_TASK),
        ("show-change", SUBMITTED_CHANGE),
        ("show-addressed", "2026-01-09-1000-ffff"),
        ("show-draft", DRAFT_TASK),
    ] {
        cases.extend(formats(
            name,
            &["review", "show", review],
            &["human", "markdown", "json"],
        ));
    }
    cases.extend(formats(
        "show-task-no-body",
        &["review", "show", SUBMITTED_TASK, "--no-body"],
        &["human", "json"],
    ));
    cases.push(case(
        "show-table",
        &["review", "show", SUBMITTED_TASK, "--format", "table"],
    ));
    cases.push(case(
        "show-missing",
        &["review", "show", "2026-01-01-0000-zzzz"],
    ));
    // `review update`.
    cases.push(steps(
        "update-comments",
        &[
            &[
                "review",
                "update",
                SUBMITTED_TASK,
                "--comment",
                "2",
                "--status",
                "addressed",
                "--reply",
                "Added.",
            ],
            &[
                "review",
                "update",
                SUBMITTED_TASK,
                "--comment",
                "1",
                "--status",
                "addressed",
                "--applied-commit",
                "{second}",
                "--format",
                "json",
            ],
            &["review", "update", SUBMITTED_TASK, "--state", "addressed"],
            &["review", "show", SUBMITTED_TASK],
        ],
    ));
    cases.push(steps(
        "update-wont-fix-dismiss",
        &[
            &[
                "review",
                "update",
                SUBMITTED_TASK,
                "--comment",
                "1",
                "--status",
                "wont-fix",
                "--reply",
                "Out of scope.",
            ],
            &["review", "update", SUBMITTED_TASK, "--state", "dismissed"],
        ],
    ));
    for (name, args) in [
        ("refuse-update-open-comments", &["--state", "addressed"][..]),
        ("refuse-update-nothing", &[][..]),
        ("refuse-update-comment-only", &["--comment", "1"][..]),
        (
            "refuse-update-missing-comment",
            &["--comment", "9", "--status", "addressed"][..],
        ),
        (
            "refuse-update-bad-commit",
            &["--comment", "1", "--applied-commit", "deadbeef0"][..],
        ),
    ] {
        let mut full = vec!["review", "update", SUBMITTED_TASK];
        full.extend_from_slice(args);
        cases.push(case(name, &full));
    }
    cases.push(case(
        "refuse-update-draft-state",
        &["review", "update", DRAFT_TASK, "--state", "addressed"],
    ));
    // `review delete`.
    cases.push(steps(
        "delete-draft",
        &[
            &["review", "delete", DRAFT_TASK],
            &["review", "list", "--format", "json"],
        ],
    ));
    cases.push(case(
        "refuse-delete-submitted",
        &["review", "delete", SUBMITTED_TASK],
    ));
    cases.push(case(
        "delete-submitted-force",
        &["review", "delete", SUBMITTED_TASK, "--force"],
    ));
    // `review blocked`, `review pending` and `review restamp`.
    cases.extend(formats(
        "blocked",
        &["review", "blocked"],
        &["human", "json"],
    ));
    for (name, args) in [
        ("pending", &["review", "pending"][..]),
        ("restamp", &["review", "restamp"][..]),
    ] {
        for mut c in formats(name, args, &["human", "json"]) {
            c.cwd = Cwd::Source;
            cases.push(c);
        }
    }
    cases.push(steps(
        "restamp-then-pending",
        &[
            &["review", "restamp"],
            &["review", "pending", "--format", "json"],
        ],
    ));
    if let Some(last) = cases.last_mut() {
        last.cwd = Cwd::Source;
    }
    cases.extend(formats(
        "pending-outside",
        &["review", "pending"],
        &["human", "json"],
    ));
    cases
}

fn expected_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("rdm-cli has a parent directory")
        .join("tests/fixtures/review-render/expected")
}

/// `git` in `dir`, with a fixed identity and dates and no user or system
/// config, so a commit's SHA is the same on every machine.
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
        .env("GIT_AUTHOR_DATE", "2026-01-01T00:00:00Z")
        .env("GIT_COMMITTER_NAME", "Fixture")
        .env("GIT_COMMITTER_EMAIL", "fixture@example.com")
        .env("GIT_COMMITTER_DATE", "2026-01-01T00:00:00Z")
        .output()
        .expect("run git");
    assert!(
        out.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).expect("git output is UTF-8")
}

/// The source repository: two commits on `main`. Returns its two SHAs.
fn source_repo(dir: &Path) -> (String, String) {
    git(dir, &["init", "-q", "-b", "main"]);
    fs::create_dir_all(dir.join("src")).expect("create src");
    fs::write(dir.join("src/lib.rs"), LIB_V1).expect("write lib.rs");
    git(dir, &["add", "."]);
    git(dir, &["commit", "-q", "-m", "first"]);
    let first = git(dir, &["rev-parse", "HEAD"]).trim().to_string();
    fs::write(dir.join("src/lib.rs"), LIB_V2).expect("write lib.rs");
    git(dir, &["commit", "-q", "-am", "second"]);
    let second = git(dir, &["rev-parse", "HEAD"]).trim().to_string();
    (first, second)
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
        .env("RDM_SESSION", "cli-review-render-test")
        .env("XDG_STATE_HOME", state)
        .env("XDG_CONFIG_HOME", config)
        .arg("--root")
        .arg(root);
    cmd
}

/// Replaces each temporary path in `text` with its placeholder, the
/// canonical form too, longest first, then each started review's id with
/// `<started>`.
fn normalize(text: &str, paths: &[(&Path, &str)], started: &BTreeSet<String>) -> String {
    let mut pairs: Vec<(String, &str)> = Vec::new();
    for (path, placeholder) in paths {
        pairs.push((path.display().to_string(), placeholder));
        if let Ok(canonical) = path.canonicalize() {
            pairs.push((canonical.display().to_string(), placeholder));
        }
    }
    pairs.sort_by_key(|(path, _)| std::cmp::Reverse(path.len()));
    let mut text = text.to_string();
    for (path, placeholder) in pairs {
        text = text.replace(&path, placeholder);
    }
    for id in started {
        text = text.replace(id, "<started>");
    }
    text
}

/// The review ids on disk in `project`.
fn review_ids(project: &Path) -> BTreeSet<String> {
    let Ok(entries) = fs::read_dir(project.join("reviews")) else {
        return BTreeSet::new();
    };
    entries
        .filter_map(|entry| {
            let name = entry.ok()?.file_name().into_string().ok()?;
            name.strip_suffix(".md").map(str::to_string)
        })
        .collect()
}

/// The goldens, captured from the binary over the hand-written plan repo.
fn capture() -> Vec<(String, String)> {
    let source = TempDir::new().expect("temp source repo");
    let outside = TempDir::new().expect("temp cwd");
    let (first, second) = source_repo(source.path());
    let source_text = source.path().display().to_string();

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
            let text = text
                .replace("{first}", &first)
                .replace("{second}", &second)
                .replace("{source}", &source_text);
            fs::write(path, text).expect("write plan file");
        }
        let fixture_ids = review_ids(&project);
        let cwd = match case.cwd {
            Cwd::Outside => outside.path(),
            Cwd::Source => source.path(),
        };

        let mut text = String::new();
        for step in &case.steps {
            let args: Vec<String> = step
                .iter()
                .map(|arg| arg.replace("{first}", &first).replace("{second}", &second))
                .collect();
            let out = rdm(root.path(), config.path(), state.path())
                .args(&args)
                .args(["--project", "test"])
                .current_dir(cwd)
                .output()
                .expect("run rdm");
            let status = out
                .status
                .code()
                .map_or_else(|| "signal".to_string(), |code| code.to_string());
            text.push_str(&format!(
                "$ rdm {} --project test\nstatus: {status}\n--- stdout\n{}--- stderr\n{}",
                args.join(" "),
                String::from_utf8(out.stdout).expect("stdout is UTF-8"),
                String::from_utf8(out.stderr).expect("stderr is UTF-8"),
            ));
        }
        let started: BTreeSet<String> = review_ids(&project)
            .difference(&fixture_ids)
            .cloned()
            .collect();
        let text = normalize(
            &text,
            &[(root.path(), "<root>"), (source.path(), "<source>")],
            &started,
        );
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
            "rdm review output drifted from {}.\n--- captured ---\n{captured}\n--- committed ---\n{committed}\nIf the change is intentional, re-bless with:\n  {BLESS}\nand review `git diff tests/fixtures/review-render/expected/`.",
            path.display()
        );
    }
}

/// Rewrites the goldens from the binary. Run deliberately (see [`BLESS`]),
/// then review the diff.
#[test]
#[ignore = "writes tests/fixtures/review-render/expected/; run deliberately to re-bless"]
fn bless_review_render_goldens() {
    let dir = expected_dir();
    if dir.is_dir() {
        fs::remove_dir_all(&dir).expect("clear expected dir");
    }
    fs::create_dir_all(&dir).expect("create expected dir");
    for (name, text) in capture() {
        fs::write(dir.join(name), text).expect("write golden");
    }
}
