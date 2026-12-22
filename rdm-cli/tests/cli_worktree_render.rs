//! Every `rdm worktree` command, `rdm review source`, `rdm verify run` and
//! the worktree side of a `phase update`/`task update` status write, pinned
//! byte for byte against goldens under
//! `tests/fixtures/worktree-render/expected/`.
//!
//! Each case gets a fresh plan repo (hand-written plan files) and a fresh
//! source repo whose commits carry a fixed identity and fixed dates, so
//! every SHA is the same on every run. A case is a sequence of steps: the
//! `rdm` steps are recorded (command, exit status, stdout, stderr); the
//! setup steps (`git`, writing a file) are not. The plan root is replaced
//! by `<plan>`, the source repo's temporary parent by `<source>`, the
//! directory outside every repo by `<outside>`, a timestamp stamped today
//! by `<now>` and today's date by `<today>`. The goldens are written only
//! by the ignored [`bless_worktree_render_goldens`] case, which runs the
//! binary.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command as StdCommand;

use assert_cmd::Command;
use tempfile::TempDir;

const BLESS: &str = "cargo nextest run -p rdm-cli --test cli_worktree_render --run-ignored only -E 'test(=bless_worktree_render_goldens)'";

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
status: done
---

Ship it.
",
    ),
    (
        "roadmaps/beta/roadmap.md",
        "---
project: test
roadmap: beta
title: Beta
phases:
- rdm:phase/beta/phase-1-only
---

The beta roadmap.
",
    ),
    (
        "roadmaps/beta/phase-1-only.md",
        "---
phase: 1
title: Only
status: done
---

All done.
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
        "tasks/shipped.md",
        "---
project: test
title: Shipped
status: done
priority: low
created: 2026-01-03
---

Already shipped.
",
    ),
];

/// Where a step runs, or a path a step names.
///
/// `{repo}` is the source repo's root, `{source}` its temporary parent,
/// `{wt:<dir>}` the worktree directory `<dir>` beside it, `{plan}` the plan
/// root and `{outside}` a directory in no git repo. In an argument,
/// `{head:<where>}` is the full HEAD SHA of the checkout `<where>` names
/// (`repo` or `wt:<dir>`), read when the step runs.
#[derive(Clone)]
enum Step {
    /// `rdm` in `cwd` with `env` set, recorded.
    Rdm {
        cwd: String,
        env: Vec<(String, String)>,
        args: Vec<String>,
    },
    /// `git` in `cwd`, not recorded.
    Git { cwd: String, args: Vec<String> },
    /// Writes `text` to `path`, not recorded.
    Write { path: String, text: String },
}

/// One pinned sequence of steps, against a fresh plan repo and source repo.
struct Case {
    /// The golden's file stem.
    name: String,
    steps: Vec<Step>,
}

fn strings(args: &[&str]) -> Vec<String> {
    args.iter().map(ToString::to_string).collect()
}

/// `rdm <args>` in the source repo.
fn rdm_step(args: &[&str]) -> Step {
    rdm_in("{repo}", args)
}

/// `rdm <args>` in `cwd`.
fn rdm_in(cwd: &str, args: &[&str]) -> Step {
    Step::Rdm {
        cwd: cwd.to_string(),
        env: Vec::new(),
        args: strings(args),
    }
}

/// `rdm <args>` in `cwd` with `env` set.
fn rdm_env(cwd: &str, env: &[(&str, &str)], args: &[&str]) -> Step {
    Step::Rdm {
        cwd: cwd.to_string(),
        env: env
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect(),
        args: strings(args),
    }
}

fn git_in(cwd: &str, args: &[&str]) -> Step {
    Step::Git {
        cwd: cwd.to_string(),
        args: strings(args),
    }
}

fn write(path: &str, text: &str) -> Step {
    Step::Write {
        path: path.to_string(),
        text: text.to_string(),
    }
}

/// Commits `file` with `text` in the checkout `cwd`.
fn commit_in(cwd: &str, file: &str, text: &str, message: &str) -> Vec<Step> {
    vec![
        write(&format!("{cwd}/{file}"), text),
        git_in(cwd, &["add", "-A"]),
        git_in(cwd, &["commit", "-q", "-m", message]),
    ]
}

fn case(name: &str, steps: Vec<Step>) -> Case {
    Case {
        name: name.to_string(),
        steps,
    }
}

fn add(item: &str) -> Step {
    rdm_step(&["worktree", "add", item, "--project", "test"])
}

const VERIFY: &str = "RDM_DISPATCH_VERIFY";

/// Phase 1 of `alpha` as written, printed through `rdm verify run`, so the
/// stamped fields `phase show` leaves out are pinned too.
fn phase_file() -> Step {
    rdm_env(
        "{repo}",
        &[(
            VERIFY,
            "cat {plan}/projects/test/roadmaps/alpha/phase-1-one.md",
        )],
        &["verify", "run", "--project", "test"],
    )
}

/// The `fix-it` task as written, printed through `rdm verify run`.
fn task_file() -> Step {
    rdm_env(
        "{repo}",
        &[(VERIFY, "cat {plan}/projects/test/tasks/fix-it.md")],
        &["verify", "run", "--project", "test"],
    )
}

/// The source repo's branches, printed through `rdm verify run`.
fn branches() -> Step {
    rdm_env(
        "{repo}",
        &[(VERIFY, "git branch --list")],
        &["verify", "run", "--project", "test"],
    )
}

#[allow(clippy::too_many_lines)]
fn worktree_cases() -> Vec<Case> {
    let mut cases = Vec::new();
    // `worktree add`.
    for (name, item) in [
        ("add-roadmap", "alpha"),
        ("add-phase-number", "alpha/1"),
        ("add-phase-stem", "alpha/phase-1-one"),
        ("add-task", "task/fix-it"),
    ] {
        cases.push(case(
            name,
            vec![
                add(item),
                rdm_step(&["worktree", "list", "--format", "json"]),
            ],
        ));
    }
    cases.push(case(
        "add-json",
        vec![
            rdm_step(&[
                "worktree",
                "add",
                "alpha",
                "--project",
                "test",
                "--format",
                "json",
            ]),
            rdm_step(&[
                "worktree",
                "add",
                "alpha",
                "--project",
                "test",
                "--format",
                "json",
            ]),
        ],
    ));
    cases.push(case("add-existing", vec![add("alpha"), add("alpha")]));
    // The base: an explicit `--base`, the invoking branch, and the
    // worktree's own branch (which falls back to HEAD).
    let mut base = vec![git_in("{repo}", &["checkout", "-q", "-b", "feature"])];
    base.extend(commit_in(
        "{repo}",
        "feature.txt",
        "feature\n",
        "feature work",
    ));
    base.extend([
        add("task/fix-it"),
        rdm_step(&[
            "worktree",
            "add",
            "alpha",
            "--base",
            "main",
            "--project",
            "test",
        ]),
        rdm_env(
            "{repo}",
            &[(VERIFY, "git log --format=%s")],
            &[
                "verify",
                "run",
                "--item",
                "task/fix-it",
                "--project",
                "test",
            ],
        ),
        rdm_env(
            "{repo}",
            &[(VERIFY, "git log --format=%s")],
            &["verify", "run", "--item", "alpha", "--project", "test"],
        ),
    ]);
    cases.push(case("add-base", base));
    for (name, item) in [
        ("refuse-add-unknown-phase-number", "alpha/9"),
        ("refuse-add-missing-stem", "alpha/phase-9-nope"),
        ("refuse-add-missing-task", "task/nope"),
        ("refuse-add-missing-roadmap", "nope"),
    ] {
        cases.push(case(name, vec![add(item)]));
    }
    cases.push(case(
        "refuse-add-in-plan-repo",
        vec![rdm_in(
            "{plan}",
            &["worktree", "add", "alpha", "--project", "test"],
        )],
    ));
    cases.push(case(
        "refuse-add-outside-git",
        vec![rdm_in(
            "{outside}",
            &["worktree", "add", "alpha", "--project", "test"],
        )],
    ));
    // `worktree list`.
    cases.push(case(
        "list-empty",
        vec![
            rdm_step(&["worktree", "list"]),
            rdm_step(&["worktree", "list", "--format", "table"]),
            rdm_step(&["worktree", "list", "--format", "json"]),
        ],
    ));
    cases.push(case(
        "list",
        vec![
            add("alpha"),
            add("task/fix-it"),
            write("{wt:task-fix-it}/dirty.txt", "dirty\n"),
            rdm_step(&["worktree", "list"]),
            rdm_step(&["worktree", "list", "--format", "json"]),
        ],
    ));
    // `worktree current`.
    cases.push(case(
        "current",
        vec![
            add("alpha"),
            add("alpha/1"),
            add("task/fix-it"),
            rdm_in("{wt:roadmap-alpha}", &["worktree", "current"]),
            rdm_in(
                "{wt:roadmap-alpha}",
                &[
                    "worktree",
                    "current",
                    "--project",
                    "test",
                    "--format",
                    "json",
                ],
            ),
            rdm_in(
                "{wt:roadmap-alpha}",
                &["worktree", "current", "--format", "json"],
            ),
            rdm_in(
                "{wt:phase-alpha-phase-1-one}",
                &[
                    "worktree",
                    "current",
                    "--project",
                    "test",
                    "--format",
                    "json",
                ],
            ),
            rdm_in(
                "{wt:task-fix-it}",
                &[
                    "worktree",
                    "current",
                    "--project",
                    "test",
                    "--format",
                    "json",
                ],
            ),
            rdm_in("{repo}", &["worktree", "current"]),
            rdm_in("{repo}", &["worktree", "current", "--format", "json"]),
        ],
    ));
    cases.push(case(
        "current-roadmap-done",
        vec![
            add("beta"),
            rdm_in(
                "{wt:roadmap-beta}",
                &[
                    "worktree",
                    "current",
                    "--project",
                    "test",
                    "--format",
                    "json",
                ],
            ),
        ],
    ));
    cases.push(case(
        "current-inferred",
        vec![
            git_in("{repo}", &["checkout", "-q", "-b", "task/fix-it"]),
            rdm_step(&["worktree", "current"]),
            rdm_step(&[
                "worktree",
                "current",
                "--project",
                "test",
                "--format",
                "json",
            ]),
        ],
    ));
    // `worktree remove`.
    cases.push(case(
        "remove-item",
        vec![
            add("alpha"),
            rdm_step(&["worktree", "remove", "alpha", "--project", "test"]),
            rdm_step(&["worktree", "list"]),
            branches(),
        ],
    ));
    cases.push(case(
        "remove-phase-number",
        vec![
            add("alpha/1"),
            rdm_step(&["worktree", "remove", "alpha/1", "--project", "test"]),
            rdm_step(&["worktree", "list"]),
        ],
    ));
    cases.push(case(
        "remove-path",
        vec![
            add("task/fix-it"),
            rdm_step(&[
                "worktree",
                "remove",
                "{wt:task-fix-it}",
                "--project",
                "test",
            ]),
            rdm_step(&["worktree", "list"]),
        ],
    ));
    cases.push(case(
        "remove-json-delete-branch",
        vec![
            add("task/fix-it"),
            rdm_step(&[
                "worktree",
                "remove",
                "task/fix-it",
                "--delete-branch",
                "--project",
                "test",
                "--format",
                "json",
            ]),
            branches(),
        ],
    ));
    cases.push(case(
        "remove-dirty",
        vec![
            add("alpha"),
            write("{wt:roadmap-alpha}/dirty.txt", "dirty\n"),
            rdm_step(&["worktree", "remove", "alpha", "--project", "test"]),
            rdm_step(&[
                "worktree",
                "remove",
                "alpha",
                "--force",
                "--project",
                "test",
            ]),
            rdm_step(&["worktree", "list"]),
        ],
    ));
    cases.push(case(
        "refuse-remove-unknown",
        vec![
            rdm_step(&["worktree", "remove", "task/nope", "--project", "test"]),
            rdm_step(&["worktree", "remove", "alpha/9", "--project", "test"]),
        ],
    ));
    // `worktree prune`.
    let prune_setup = || {
        let mut steps = vec![
            add("alpha"),
            add("alpha/2"),
            add("beta"),
            add("task/fix-it"),
            add("task/shipped"),
        ];
        steps.extend(commit_in(
            "{wt:task-shipped}",
            "shipped.txt",
            "unmerged\n",
            "unmerged work",
        ));
        steps
    };
    let mut dry = prune_setup();
    dry.extend([
        rdm_step(&["worktree", "prune", "--dry-run", "--project", "test"]),
        rdm_step(&[
            "worktree",
            "prune",
            "--dry-run",
            "--project",
            "test",
            "--format",
            "json",
        ]),
        rdm_step(&["worktree", "list"]),
    ]);
    cases.push(case("prune-dry-run", dry));
    let mut real = prune_setup();
    real.extend([
        write("{wt:roadmap-beta}/dirty.txt", "dirty\n"),
        rdm_step(&["worktree", "prune", "--delete-branch", "--project", "test"]),
        rdm_step(&["worktree", "list"]),
        branches(),
        rdm_step(&[
            "worktree",
            "prune",
            "--delete-branch",
            "--force",
            "--project",
            "test",
            "--format",
            "json",
        ]),
        rdm_step(&["worktree", "list"]),
        branches(),
        rdm_step(&["worktree", "prune", "--project", "test"]),
    ]);
    cases.push(case("prune", real));
    cases.push(case(
        "prune-empty",
        vec![
            rdm_step(&["worktree", "prune", "--project", "test"]),
            rdm_step(&["worktree", "prune", "--project", "test", "--format", "json"]),
        ],
    ));
    cases
}

fn source(on: &str, extra: &[&str]) -> Step {
    let mut args = vec!["review", "source", "--on", on];
    args.extend_from_slice(extra);
    args.extend_from_slice(&["--project", "test"]);
    rdm_step(&args)
}

/// The shared roadmap worktree with one committed change.
fn alpha_with_work() -> Vec<Step> {
    let mut steps = vec![add("alpha")];
    steps.extend(commit_in(
        "{wt:roadmap-alpha}",
        "parser.rs",
        "fn parse() {}\n",
        "parser",
    ));
    steps
}

/// The task's worktree with one committed change.
fn task_with_work() -> Vec<Step> {
    let mut steps = vec![add("task/fix-it")];
    steps.extend(commit_in(
        "{wt:task-fix-it}",
        "lexer.rs",
        "fn lex() {}\n",
        "lexer",
    ));
    steps
}

#[allow(clippy::too_many_lines)]
fn source_cases() -> Vec<Case> {
    let mut cases = Vec::new();
    let mut steps = alpha_with_work();
    steps.push(source("phase/alpha/phase-1-one", &[]));
    cases.push(case("source-phase-default-base", steps));

    let mut steps = vec![add("alpha")];
    steps.extend(commit_in(
        "{wt:roadmap-alpha}",
        "earlier.rs",
        "fn earlier() {}\n",
        "an earlier phase",
    ));
    steps.push(rdm_step(&[
        "phase",
        "update",
        "1",
        "--roadmap",
        "alpha",
        "--status",
        "in-progress",
        "--start-commit",
        "{head:wt:roadmap-alpha}",
        "--no-edit",
        "--project",
        "test",
    ]));
    steps.extend(commit_in(
        "{wt:roadmap-alpha}",
        "parser.rs",
        "fn parse() {}\n",
        "parser",
    ));
    steps.push(source("phase/alpha/phase-1-one", &[]));
    steps.push(source(
        "phase/alpha/phase-1-one",
        &["--base", "{head:repo}"],
    ));
    cases.push(case("source-phase-started-head", steps));

    let mut steps = alpha_with_work();
    steps.push(source(
        "phase/alpha/phase-1-one",
        &["--base", "{head:repo}"],
    ));
    cases.push(case("source-phase-base", steps));

    let mut steps = alpha_with_work();
    steps.push(source("phase/alpha/1", &[]));
    cases.push(case("source-phase-number", steps));

    let mut steps = task_with_work();
    steps.push(source(
        "task/fix-it",
        &["--source", "{wt:task-fix-it}", "--base", "{head:repo}"],
    ));
    cases.push(case("source-task-explicit", steps));

    let mut steps = vec![add("alpha")];
    steps.push(rdm_step(&[
        "phase",
        "update",
        "1",
        "--roadmap",
        "alpha",
        "--status",
        "in-progress",
        "--start-commit",
        "{head:wt:roadmap-alpha}",
        "--no-edit",
        "--project",
        "test",
    ]));
    steps.push(source(
        "phase/alpha/phase-1-one",
        &["--no-code", "--expected-head", "{head:wt:roadmap-alpha}"],
    ));
    steps.extend(commit_in(
        "{wt:roadmap-alpha}",
        "parser.rs",
        "fn parse() {}\n",
        "parser",
    ));
    steps.push(source(
        "phase/alpha/phase-1-one",
        &["--no-code", "--expected-head", "{head:repo}"],
    ));
    cases.push(case("source-no-code-moved-head", steps));

    let mut steps = task_with_work();
    steps.push(source("task/fix-it", &["--source", "{wt:task-fix-it}"]));
    cases.push(case("refuse-source-task-without-base", steps));
    cases.push(case("refuse-source-plan", vec![source("plan/x", &[])]));
    cases.push(case(
        "refuse-source-malformed",
        vec![source("nonsense", &[])],
    ));
    cases.push(case(
        "refuse-source-unknown-phase-number",
        vec![source("phase/alpha/9", &[])],
    ));
    cases.push(case(
        "refuse-source-unknown-roadmap-number",
        vec![source("phase/nope/1", &[])],
    ));
    cases.push(case(
        "refuse-source-no-checkout",
        vec![source("task/fix-it", &[])],
    ));
    let mut steps = alpha_with_work();
    steps.push(source(
        "phase/alpha/phase-1-one",
        &["--expected-head", "{head:repo}"],
    ));
    steps.push(source(
        "phase/alpha/phase-1-one",
        &["--expected-branch", "main"],
    ));
    cases.push(case("refuse-source-moved", steps));
    cases.push(case(
        "refuse-source-empty-range",
        vec![add("task/fix-it"), source("task/fix-it", &[])],
    ));
    let mut steps = alpha_with_work();
    steps.push(source(
        "phase/alpha/phase-1-one",
        &["--source", "{wt:task-fix-it}"],
    ));
    cases.push(case("refuse-source-unregistered-path", steps));
    cases
}

#[allow(clippy::too_many_lines)]
fn status_write_cases() -> Vec<Case> {
    let mut cases = Vec::new();
    let mut steps = alpha_with_work();
    steps.extend([
        rdm_step(&[
            "phase",
            "update",
            "1",
            "--roadmap",
            "alpha",
            "--status",
            "needs-review",
            "--source",
            "{wt:roadmap-alpha}",
            "--base",
            "{head:repo}",
            "--no-edit",
            "--project",
            "test",
        ]),
        rdm_step(&[
            "phase",
            "show",
            "1",
            "--roadmap",
            "alpha",
            "--format",
            "json",
            "--no-body",
            "--project",
            "test",
        ]),
        phase_file(),
    ]);
    cases.push(case("status-phase-source", steps));

    let mut steps = vec![add("alpha")];
    steps.extend([rdm_in(
        "{wt:roadmap-alpha}",
        &[
            "phase",
            "update",
            "1",
            "--roadmap",
            "alpha",
            "--status",
            "needs-review",
            "--no-edit",
            "--project",
            "test",
        ],
    )]);
    steps.push(rdm_step(&[
        "phase",
        "show",
        "1",
        "--roadmap",
        "alpha",
        "--format",
        "json",
        "--no-body",
        "--project",
        "test",
    ]));
    steps.push(phase_file());
    cases.push(case("status-phase-checkout-stamp", steps));

    let mut steps = task_with_work();
    steps.extend([
        rdm_step(&[
            "task",
            "update",
            "fix-it",
            "--status",
            "needs-review",
            "--source",
            "{wt:task-fix-it}",
            "--base",
            "{head:repo}",
            "--expected-branch",
            "task/fix-it",
            "--no-edit",
            "--project",
            "test",
        ]),
        rdm_step(&[
            "task",
            "show",
            "fix-it",
            "--format",
            "json",
            "--no-body",
            "--project",
            "test",
        ]),
        task_file(),
    ]);
    cases.push(case("status-task-source", steps));

    let steps = vec![
        add("task/fix-it"),
        rdm_step(&[
            "task",
            "update",
            "fix-it",
            "--start-commit",
            "{head:wt:task-fix-it}",
            "--no-edit",
            "--project",
            "test",
        ]),
        rdm_step(&[
            "task",
            "show",
            "fix-it",
            "--format",
            "json",
            "--no-body",
            "--project",
            "test",
        ]),
        task_file(),
    ];
    cases.push(case("status-task-start-commit", steps));

    let mut steps = task_with_work();
    steps.extend([
        rdm_step(&[
            "task",
            "update",
            "fix-it",
            "--status",
            "in-progress",
            "--source",
            "{wt:task-fix-it}",
            "--base",
            "{head:repo}",
            "--start-commit",
            "{head:repo}",
            "--no-edit",
            "--project",
            "test",
        ]),
        rdm_step(&[
            "task",
            "show",
            "fix-it",
            "--format",
            "json",
            "--no-body",
            "--project",
            "test",
        ]),
        task_file(),
    ]);
    cases.push(case("status-task-source-start-commit", steps));

    cases.push(case(
        "refuse-status-source-without-status",
        vec![rdm_step(&[
            "task",
            "update",
            "fix-it",
            "--source",
            "{repo}",
            "--no-edit",
            "--project",
            "test",
        ])],
    ));
    cases.push(case(
        "refuse-status-invalid-start-commit",
        vec![rdm_step(&[
            "task",
            "update",
            "fix-it",
            "--start-commit",
            "nothex",
            "--no-edit",
            "--project",
            "test",
        ])],
    ));
    cases.push(case(
        "refuse-status-start-commit-not-in-worktree",
        vec![
            add("task/fix-it"),
            rdm_step(&[
                "task",
                "update",
                "fix-it",
                "--start-commit",
                "0123456789abcdef0123456789abcdef01234567",
                "--no-edit",
                "--project",
                "test",
            ]),
        ],
    ));
    cases.push(case(
        "refuse-status-start-commit-no-worktree",
        vec![rdm_step(&[
            "phase",
            "update",
            "1",
            "--roadmap",
            "alpha",
            "--start-commit",
            "{head:repo}",
            "--no-edit",
            "--project",
            "test",
        ])],
    ));
    let mut steps = task_with_work();
    steps.push(rdm_step(&[
        "task",
        "update",
        "fix-it",
        "--status",
        "needs-review",
        "--source",
        "{wt:task-fix-it}",
        "--no-edit",
        "--project",
        "test",
    ]));
    cases.push(case("refuse-status-task-source-without-base", steps));
    let mut steps = alpha_with_work();
    steps.push(rdm_step(&[
        "phase",
        "update",
        "1",
        "--roadmap",
        "alpha",
        "--status",
        "needs-review",
        "--source",
        "{wt:roadmap-alpha}",
        "--expected-head",
        "{head:repo}",
        "--no-code",
        "--no-edit",
        "--project",
        "test",
    ]));
    cases.push(case("refuse-status-moved-head", steps));
    // The gate's worktree observation.
    let mut steps = alpha_with_work();
    steps.extend([
        write("{wt:roadmap-alpha}/dirty.txt", "dirty\n"),
        rdm_env(
            "{repo}",
            &[("RDM_GATES_REVIEWED", "true")],
            &[
                "phase",
                "update",
                "1",
                "--roadmap",
                "alpha",
                "--status",
                "reviewed",
                "--override-gate",
                "no plan yet",
                "--no-edit",
                "--project",
                "test",
            ],
        ),
        rdm_env(
            "{repo}",
            &[("RDM_GATES_REVIEWED", "true")],
            &[
                "phase",
                "update",
                "1",
                "--roadmap",
                "alpha",
                "--status",
                "reviewed",
                "--source",
                "{wt:roadmap-alpha}",
                "--base",
                "{head:repo}",
                "--override-gate",
                "no plan yet",
                "--no-edit",
                "--project",
                "test",
            ],
        ),
        git_in("{wt:roadmap-alpha}", &["clean", "-fq"]),
        rdm_env(
            "{repo}",
            &[("RDM_GATES_REVIEWED", "true")],
            &[
                "phase",
                "update",
                "1",
                "--roadmap",
                "alpha",
                "--status",
                "reviewed",
                "--override-gate",
                "no plan yet",
                "--no-edit",
                "--project",
                "test",
            ],
        ),
        phase_file(),
    ]);
    cases.push(case("status-gate-observes-dirty-worktree", steps));
    cases
}

#[allow(clippy::too_many_lines, clippy::vec_init_then_push)]
fn verify_cases() -> Vec<Case> {
    let mut cases = Vec::new();
    cases.push(case(
        "verify-unresolved",
        vec![
            rdm_step(&["verify", "run", "--project", "test"]),
            rdm_step(&["verify", "run", "--project", "test", "--format", "json"]),
        ],
    ));
    cases.push(case(
        "verify-pass",
        vec![
            rdm_env(
                "{repo}",
                &[(VERIFY, "echo all good")],
                &["verify", "run", "--project", "test"],
            ),
            rdm_env(
                "{repo}",
                &[(VERIFY, "echo all good")],
                &["verify", "run", "--project", "test", "--format", "json"],
            ),
            rdm_env(
                "{repo}",
                &[(VERIFY, "true")],
                &["verify", "run", "--project", "test"],
            ),
        ],
    ));
    cases.push(case(
        "verify-fail",
        vec![
            rdm_env(
                "{repo}",
                &[(VERIFY, "echo out; echo err >&2; exit 4")],
                &["verify", "run", "--project", "test"],
            ),
            rdm_env(
                "{repo}",
                &[(VERIFY, "echo out; echo err >&2; exit 4")],
                &["verify", "run", "--project", "test", "--format", "json"],
            ),
        ],
    ));
    cases.push(case(
        "refuse-verify-multi-line",
        vec![rdm_env(
            "{repo}",
            &[(VERIFY, "cargo fmt --check\ncargo test")],
            &["verify", "run", "--project", "test"],
        )],
    ));
    let mut steps = vec![add("alpha"), add("task/fix-it")];
    for item in [
        "alpha/1",
        "phase/alpha/phase-1-one",
        "phase/alpha/1",
        "roadmap/alpha",
        "alpha",
        "task/fix-it",
    ] {
        steps.push(rdm_env(
            "{repo}",
            &[(VERIFY, "pwd")],
            &["verify", "run", "--item", item, "--project", "test"],
        ));
    }
    steps.push(rdm_env(
        "{repo}",
        &[(VERIFY, "pwd")],
        &[
            "verify",
            "run",
            "--item",
            "task/fix-it",
            "--project",
            "test",
            "--format",
            "json",
        ],
    ));
    cases.push(case("verify-item", steps));
    let mut steps = vec![add("task/fix-it")];
    for item in [
        "plan/x",
        "change/HEAD",
        "task/a/b",
        "phase/alpha",
        "roadmap/a/b",
        "alpha/phase-9-nope",
        "alpha/9",
        "task/nope",
        "nope",
        "alpha",
        "task/shipped",
    ] {
        steps.push(rdm_env(
            "{repo}",
            &[(VERIFY, "pwd")],
            &["verify", "run", "--item", item, "--project", "test"],
        ));
    }
    steps.push(rdm_env(
        "{repo}",
        &[(VERIFY, "pwd")],
        &[
            "verify",
            "run",
            "--item",
            "alpha",
            "--project",
            "test",
            "--format",
            "json",
        ],
    ));
    steps.push(rdm_env(
        "{outside}",
        &[(VERIFY, "pwd")],
        &["verify", "run", "--item", "alpha", "--project", "test"],
    ));
    cases.push(case("refuse-verify-item", steps));
    cases
}

fn cases() -> Vec<Case> {
    let mut cases = worktree_cases();
    cases.extend(source_cases());
    cases.extend(status_write_cases());
    cases.extend(verify_cases());
    cases
}

fn expected_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("rdm-cli has a parent directory")
        .join("tests/fixtures/worktree-render/expected")
}

/// `git` in `dir`, with a fixed identity and dates and no user or system
/// config.
fn git(dir: &Path, args: &[&str]) -> String {
    let mut cmd = StdCommand::new("git");
    isolate_git(&mut cmd);
    let out = cmd.args(args).current_dir(dir).output().expect("run git");
    assert!(
        out.status.success(),
        "git {args:?} in {} failed: {}",
        dir.display(),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).expect("git output is UTF-8")
}

/// Clears the inherited variables that would point git elsewhere, and
/// fixes git's config, identity and dates.
fn isolate_git(cmd: &mut StdCommand) {
    for (key, _) in std::env::vars_os() {
        if key.to_string_lossy().starts_with("GIT_") {
            cmd.env_remove(key);
        }
    }
    cmd.envs(GIT_ENV.iter().copied());
}

/// Git's config, identity and dates in every fixture and `rdm` run.
const GIT_ENV: &[(&str, &str)] = &[
    ("GIT_CONFIG_GLOBAL", "/dev/null"),
    ("GIT_CONFIG_SYSTEM", "/dev/null"),
    ("GIT_CONFIG_NOSYSTEM", "1"),
    ("GIT_AUTHOR_NAME", "Fixture"),
    ("GIT_AUTHOR_EMAIL", "fixture@example.com"),
    ("GIT_AUTHOR_DATE", "2026-01-08T00:00:00Z"),
    ("GIT_COMMITTER_NAME", "Fixture"),
    ("GIT_COMMITTER_EMAIL", "fixture@example.com"),
    ("GIT_COMMITTER_DATE", "2026-01-08T00:00:00Z"),
];

/// `rdm` against `plan`, with the host's plan-repo, session, gate and
/// verify variables cleared, git isolated, and state and config in temp
/// dirs.
fn rdm(plan: &Path, config: &Path, state: &Path) -> Command {
    let mut cmd = Command::cargo_bin("rdm").expect("rdm binary");
    for (key, _) in std::env::vars_os() {
        if key.to_string_lossy().starts_with("GIT_") {
            cmd.env_remove(key);
        }
    }
    for (key, value) in GIT_ENV {
        cmd.env(key, value);
    }
    cmd.env_remove("RDM_ROOT")
        .env_remove("RDM_PROJECT")
        .env_remove("RDM_FORMAT")
        .env_remove("RDM_DISPATCH_VERIFY")
        .env_remove("RDM_GATES_REVIEWED")
        .env_remove("RDM_DEFAULT_BRANCH")
        .env_remove("CLAUDE_CODE_SESSION_ID")
        .env("TZ", "UTC")
        .env("RDM_REVIEW_AUTHOR", "tester")
        .env("RDM_SESSION", "cli-worktree-render-test")
        .env("XDG_STATE_HOME", state)
        .env("XDG_CONFIG_HOME", config)
        .arg("--root")
        .arg(plan);
    cmd
}

/// The fixed places one case runs in.
struct Places {
    plan: PathBuf,
    source: PathBuf,
    outside: PathBuf,
}

impl Places {
    fn repo(&self) -> PathBuf {
        self.source.join("repo")
    }

    /// `template` with `{repo}`, `{source}`, `{plan}`, `{outside}`,
    /// `{wt:<dir>}` and `{head:<where>}` filled in.
    fn expand(&self, template: &str) -> String {
        let place = regex::Regex::new(r"\{(head:)?(repo|source|plan|outside|wt:[^}]+)\}")
            .expect("a valid placeholder pattern");
        place
            .replace_all(template, |caps: &regex::Captures<'_>| {
                let path = match &caps[2] {
                    "repo" => self.repo(),
                    "source" => self.source.clone(),
                    "plan" => self.plan.clone(),
                    "outside" => self.outside.clone(),
                    wt => self
                        .source
                        .join("repo__worktrees")
                        .join(wt.trim_start_matches("wt:")),
                };
                if caps.get(1).is_some() {
                    git(&path, &["rev-parse", "HEAD"]).trim().to_string()
                } else {
                    path.display().to_string()
                }
            })
            .into_owned()
    }

    /// Replaces every temporary path (its canonical form too, longest
    /// first), a timestamp stamped today and today's date with their
    /// placeholders.
    fn normalize(&self, text: &str, today: &str) -> String {
        let mut paths = Vec::new();
        for (path, name) in [
            (&self.plan, "<plan>"),
            (&self.source, "<source>"),
            (&self.outside, "<outside>"),
        ] {
            paths.push((path.display().to_string(), name));
            if let Ok(canonical) = path.canonicalize() {
                paths.push((canonical.display().to_string(), name));
            }
        }
        paths.sort_by_key(|(path, _)| std::cmp::Reverse(path.len()));
        let mut text = text.to_string();
        for (path, name) in paths {
            text = text.replace(&path, name);
        }
        let now = regex::Regex::new(&format!(r"{today}T\d{{2}}:\d{{2}}:\d{{2}}(\.\d+)?Z"))
            .expect("a valid timestamp pattern");
        now.replace_all(&text, "<now>").replace(today, "<today>")
    }
}

/// A fresh plan repo and source repo for one case.
fn fixture(root: &TempDir, config: &Path, state: &Path) -> Places {
    let places = Places {
        plan: root.path().join("plan"),
        source: root.path().join("source"),
        outside: root.path().join("outside"),
    };
    for dir in [&places.plan, &places.outside, &places.repo()] {
        fs::create_dir_all(dir).expect("create fixture dir");
    }
    let out = rdm(&places.plan, config, state)
        .arg("init")
        .current_dir(&places.outside)
        .output()
        .expect("run rdm init");
    assert!(
        out.status.success(),
        "rdm init failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let project = places.plan.join("projects/test");
    for (path, text) in FILES {
        let path = project.join(path);
        fs::create_dir_all(path.parent().expect("a file has a parent")).expect("create dir");
        fs::write(path, text).expect("write plan file");
    }
    git(&places.plan, &["add", "-A"]);
    git(&places.plan, &["commit", "-q", "-m", "fixture"]);

    let repo = places.repo();
    git(&repo, &["init", "-q", "-b", "main"]);
    fs::write(repo.join("README.md"), "# project\n").expect("write readme");
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "initial"]);
    places
}

/// The goldens, captured from the binary.
fn capture() -> Vec<(String, String)> {
    let mut goldens = Vec::new();
    let today = jiff::Timestamp::now()
        .to_zoned_datetime(jiff::tz::TimeZone::UTC)
        .date()
        .to_string();
    for case in cases() {
        // Canonical, so the outside dir is in no repo and the source's
        // sibling worktrees land inside the temp dir.
        let root = TempDir::new().expect("temp root");
        let config = TempDir::new().expect("temp config home");
        let state = TempDir::new().expect("temp state dir");
        let places = fixture(&root, config.path(), state.path());

        let mut text = String::new();
        for step in &case.steps {
            match step {
                Step::Git { cwd, args } => {
                    let args: Vec<String> = args.iter().map(|a| places.expand(a)).collect();
                    let args: Vec<&str> = args.iter().map(String::as_str).collect();
                    git(Path::new(&places.expand(cwd)), &args);
                }
                Step::Write { path, text } => {
                    fs::write(places.expand(path), text).expect("write fixture file");
                }
                Step::Rdm { cwd, env, args } => {
                    let mut cmd = rdm(&places.plan, config.path(), state.path());
                    for (key, value) in env {
                        cmd.env(key, places.expand(value));
                    }
                    cmd.args(args.iter().map(|a| places.expand(a)));
                    let out = cmd
                        .current_dir(places.expand(cwd))
                        .output()
                        .expect("run rdm");
                    let status = out
                        .status
                        .code()
                        .map_or_else(|| "signal".to_string(), |code| code.to_string());
                    let shown_env: String =
                        env.iter().map(|(k, v)| format!("{k}={v:?} ")).collect();
                    text.push_str(&format!(
                        "$ (in {cwd}) {shown_env}rdm {}\nstatus: {status}\n--- stdout\n{}--- stderr\n{}",
                        args.join(" "),
                        String::from_utf8(out.stdout).expect("stdout is UTF-8"),
                        String::from_utf8(out.stderr).expect("stderr is UTF-8"),
                    ));
                }
            }
        }
        let text = places.normalize(&text, &today);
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
            "worktree output drifted from {}.\n--- captured ---\n{captured}\n--- committed ---\n{committed}\nIf the change is intentional, re-bless with:\n  {BLESS}\nand review `git diff tests/fixtures/worktree-render/expected/`.",
            path.display()
        );
    }
}

/// Rewrites the goldens from the binary. Run deliberately (see [`BLESS`]),
/// then review the diff.
#[test]
#[ignore = "writes tests/fixtures/worktree-render/expected/; run deliberately to re-bless"]
fn bless_worktree_render_goldens() {
    let dir = expected_dir();
    if dir.is_dir() {
        fs::remove_dir_all(&dir).expect("clear expected dir");
    }
    fs::create_dir_all(&dir).expect("create expected dir");
    for (name, text) in capture() {
        fs::write(dir.join(name), text).expect("write golden");
    }
}
