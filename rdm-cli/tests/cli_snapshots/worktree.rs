//! Every `rdm worktree` command, `rdm review source`, `rdm verify run` and
//! the worktree side of a `phase update`/`task update` status write.
//!
//! The commits of the plan repo and the source repo carry a fixed identity
//! and fixed dates, so every SHA is the same on every run. Only the `rdm`
//! steps of a case are recorded; its `git` steps and the files it writes are
//! not. A recorded command shows where it ran and what it had set, with the
//! placeholders of a [`World`](crate::harness::World) as written.

use crate::harness::{Case, DATE, Step, Suite, file, git, rdm, write};

const SUITE: Suite = Suite {
    name: "worktree",
    env: &[
        ("RDM_REVIEW_AUTHOR", "tester"),
        ("GIT_AUTHOR_DATE", DATE),
        ("GIT_COMMITTER_DATE", DATE),
    ],
    template: |world, _| {
        world.rdm(&["init"]);
        world.write_plan("projects/test", FILES);
        world.commit_plan();
        world.git("{repo}", DATE, &["init", "-q", "-b", "main"]);
        world.write_repo(&[("README.md", "# project\n")]);
        world.commit("{repo}", DATE, "initial");
    },
    masks: |world| {
        world
            .mask_paths(&[
                ("{plan}", "<plan>"),
                ("{source}", "<source>"),
                ("{outside}", "<outside>"),
            ])
            .dates(&world.today)
    },
};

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

/// `rdm <args>` in the source repo.
fn rdm_step(args: &[&str]) -> Step {
    rdm_in("{repo}", args)
}

/// `rdm <args>` in `cwd`.
fn rdm_in(cwd: &str, args: &[&str]) -> Step {
    rdm(cwd, args)
        .heading(format!("$ (in {cwd}) rdm {}", args.join(" ")))
        .into()
}

/// `rdm <args>` in `cwd` with the variable `key` set.
fn rdm_env(cwd: &str, (key, value): (&str, &str), args: &[&str]) -> Step {
    rdm(cwd, args)
        .env(key, value)
        .heading(format!(
            "$ (in {cwd}) {key}={value:?} rdm {}",
            args.join(" ")
        ))
        .into()
}

fn git_in(cwd: &str, args: &[&str]) -> Step {
    git(cwd, args).unrecorded().into()
}

/// Commits `file` with `text` in the checkout `cwd`.
fn commit_in(cwd: &str, file: &str, text: &str, message: &str) -> Vec<Step> {
    vec![
        write(&format!("{cwd}/{file}"), text),
        git_in(cwd, &["add", "-A"]),
        git_in(cwd, &["commit", "-q", "-m", message]),
    ]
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
        (
            VERIFY,
            "cat {plan}/projects/test/roadmaps/alpha/phase-1-one.md",
        ),
        &["verify", "run", "--project", "test"],
    )
}

/// The `fix-it` task as written, printed through `rdm verify run`.
fn task_file() -> Step {
    rdm_env(
        "{repo}",
        (VERIFY, "cat {plan}/projects/test/tasks/fix-it.md"),
        &["verify", "run", "--project", "test"],
    )
}

/// The source repo's branches, printed through `rdm verify run`.
fn branches() -> Step {
    rdm_env(
        "{repo}",
        (VERIFY, "git branch --list"),
        &["verify", "run", "--project", "test"],
    )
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

#[test]
fn worktree_add() {
    let mut cases = Vec::new();
    for (name, item) in [
        ("add-roadmap", "alpha"),
        ("add-phase-number", "alpha/1"),
        ("add-phase-stem", "alpha/phase-1-one"),
        ("add-task", "task/fix-it"),
    ] {
        cases.push(Case::new(
            name,
            vec![
                add(item),
                rdm_step(&["worktree", "list", "--format", "json"]),
            ],
        ));
    }
    cases.push(Case::new(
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
    SUITE.check(&cases);
}

/// The base: an explicit `--base`, the invoking branch, and the worktree's own
/// branch (which falls back to HEAD).
#[test]
fn worktree_add_existing_and_base() {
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
            (VERIFY, "git log --format=%s"),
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
            (VERIFY, "git log --format=%s"),
            &["verify", "run", "--item", "alpha", "--project", "test"],
        ),
    ]);
    SUITE.check(&[
        Case::new("add-existing", vec![add("alpha"), add("alpha")]),
        Case::new("add-base", base),
    ]);
}

#[test]
fn refuse_worktree_add() {
    let mut cases = Vec::new();
    for (name, item) in [
        ("refuse-add-unknown-phase-number", "alpha/9"),
        ("refuse-add-missing-stem", "alpha/phase-9-nope"),
        ("refuse-add-missing-task", "task/nope"),
        ("refuse-add-missing-roadmap", "nope"),
    ] {
        cases.push(Case::new(name, vec![add(item)]));
    }
    cases.extend([
        Case::new(
            "refuse-add-in-plan-repo",
            vec![rdm_in(
                "{plan}",
                &["worktree", "add", "alpha", "--project", "test"],
            )],
        ),
        Case::new(
            "refuse-add-outside-git",
            vec![rdm_in(
                "{outside}",
                &["worktree", "add", "alpha", "--project", "test"],
            )],
        ),
    ]);
    SUITE.check(&cases);
}

#[test]
fn worktree_list() {
    SUITE.check(&[
        Case::new(
            "list-empty",
            vec![
                rdm_step(&["worktree", "list"]),
                rdm_step(&["worktree", "list", "--format", "table"]),
                rdm_step(&["worktree", "list", "--format", "json"]),
            ],
        ),
        Case::new(
            "list",
            vec![
                add("alpha"),
                add("task/fix-it"),
                write("{wt:task-fix-it}/dirty.txt", "dirty\n"),
                rdm_step(&["worktree", "list"]),
                rdm_step(&["worktree", "list", "--format", "json"]),
            ],
        ),
    ]);
}

#[test]
fn worktree_current() {
    SUITE.check(&[Case::new(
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
    )]);
}

#[test]
fn worktree_current_done_and_inferred() {
    SUITE.check(&[
        Case::new(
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
        ),
        Case::new(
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
        ),
    ]);
}

#[test]
fn worktree_remove() {
    SUITE.check(&[
        Case::new(
            "remove-item",
            vec![
                add("alpha"),
                rdm_step(&["worktree", "remove", "alpha", "--project", "test"]),
                rdm_step(&["worktree", "list"]),
                branches(),
            ],
        ),
        Case::new(
            "remove-phase-number",
            vec![
                add("alpha/1"),
                rdm_step(&["worktree", "remove", "alpha/1", "--project", "test"]),
                rdm_step(&["worktree", "list"]),
            ],
        ),
        Case::new(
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
        ),
    ]);
}

#[test]
fn worktree_remove_delete_branch_dirty_and_unknown() {
    SUITE.check(&[
        Case::new(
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
        ),
        Case::new(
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
        ),
        Case::new(
            "refuse-remove-unknown",
            vec![
                rdm_step(&["worktree", "remove", "task/nope", "--project", "test"]),
                rdm_step(&["worktree", "remove", "alpha/9", "--project", "test"]),
            ],
        ),
    ]);
}

/// By a phase that has no worktree of its own: refused for what has not
/// landed and for another phase in work, and else that of the roadmap.
#[test]
fn worktree_remove_shared_by_a_phase() {
    let remove = |item: &str| {
        rdm_step(&[
            "worktree",
            "remove",
            item,
            "--delete-branch",
            "--project",
            "test",
        ])
    };
    let mut steps = alpha_with_work();
    steps.extend([
        remove("alpha/2"),
        git_in("{repo}", &["merge", "-q", "--ff-only", "roadmap/alpha"]),
        remove("alpha/2"),
        remove("alpha/1"),
        rdm_step(&["worktree", "list"]),
        branches(),
    ]);
    SUITE.check(&[Case::new("remove-shared-by-phase", steps)]);
}

/// The approving review `id` of `{repo}..{wt:roadmap-alpha}` as they are at
/// this step, which implements `implements`.
fn approval(id: &str, implements: &str) -> Step {
    write(
        &format!("{{plan}}/projects/test/reviews/{id}.md"),
        &format!(
            "---
id: {id}
author: tester
target:
  kind: change
  head: {{head:wt:roadmap-alpha}}
  base: {{head:repo}}
state: submitted
verdict: approve
created: 2026-01-04T10:00:00Z
submitted: 2026-01-04T11:00:00Z
implements: rdm:{implements}
comments: []
---

Read.
"
        ),
    )
}

/// `alpha` with its first phase `reviewed`, approved with one commit.
fn alpha_approved() -> Vec<Step> {
    let mut steps = alpha_with_work();
    steps.extend([
        write(
            "{plan}/projects/test/plans/parser.md",
            "---
project: test
plan: parser
title: Write the parser
implements: rdm:phase/alpha/phase-1-one
status: approved
created: 2026-01-04
updated: 2026-01-04
---

By hand.
",
        ),
        approval("r1", "plan/parser"),
        reviewed("1"),
    ]);
    steps
}

/// Sets a phase of `alpha` to `reviewed`.
fn reviewed(phase: &str) -> Step {
    rdm(
        "{repo}",
        &[
            "phase",
            "update",
            phase,
            "--status",
            "reviewed",
            "--no-edit",
            "--roadmap",
            "alpha",
            "--project",
            "test",
        ],
    )
    .unrecorded()
    .into()
}

fn land_check(item: &str) -> Step {
    rdm_step(&["worktree", "land-check", item, "--project", "test"])
}

fn land_check_json(item: &str) -> Step {
    let args = ["worktree", "land-check", item, "--project", "test"];
    rdm_step(&[&args[..], &["--format", "json"]].concat())
}

/// A branch that can land, also when it has to be rebased first.
#[test]
fn land_check_passes() {
    let mut steps = alpha_approved();
    steps.extend([land_check("alpha/1"), land_check_json("alpha")]);
    steps.extend(commit_in("{repo}", "other.rs", "", "other"));
    steps.push(land_check("alpha"));
    SUITE.check(&[Case::new("land-check", steps)]);
}

/// Each kind of thing in the way.
#[test]
fn land_check_is_blocked() {
    let mut unapproved = alpha_with_work();
    unapproved.extend([reviewed("1"), land_check("alpha/2")]);
    let mut unreviewed = alpha_approved();
    unreviewed.extend(commit_in("{wt:roadmap-alpha}", "early.rs", "", "early"));
    unreviewed.extend([land_check("alpha"), land_check_json("alpha")]);
    let mut rebased = alpha_approved();
    rebased.extend([
        write("{wt:roadmap-alpha}/parser.rs", "fn parse() { todo!() }\n"),
        git_in(
            "{wt:roadmap-alpha}",
            &["commit", "-q", "-a", "--amend", "--no-edit"],
        ),
        land_check("alpha"),
        land_check_json("alpha"),
        approval("r2", "roadmap/alpha"),
        land_check("alpha"),
    ]);
    SUITE.check(&[
        Case::new("land-check-unapproved", unapproved),
        Case::new("land-check-unreviewed", unreviewed),
        Case::new("land-check-rebased", rebased),
    ]);
}

#[test]
fn refuse_land_check() {
    SUITE.check(&[Case::new(
        "refuse-land-check",
        vec![
            land_check("task/fix-it"),
            land_check("alpha"),
            land_check("alpha/9"),
            land_check("nope"),
            reviewed("1"),
            land_check("alpha"),
            write(
                "{plan}/projects/test/roadmaps/alpha/phase-2-two.md",
                "no frontmatter\n",
            ),
            land_check("alpha"),
            land_check("alpha/phase-1-one"),
            git_in("{repo}", &["branch", "-m", "main", "trunk"]),
            land_check("alpha"),
        ],
    )]);
}

fn record(item: &str, base: &str) -> Step {
    rdm_step(&[
        "worktree",
        "land-record",
        item,
        "--base",
        base,
        "--project",
        "test",
    ])
}

/// What a landing leaves in the phase, and each way of asking for it that
/// is refused.
#[test]
fn land_record() {
    let mut refused = alpha_approved();
    refused.extend([record("alpha", "main"), record("alpha", "nope")]);
    let mut recorded = alpha_approved();
    recorded.push(git_in(
        "{repo}",
        &["merge", "-q", "--ff-only", "roadmap/alpha"],
    ));
    recorded.push(record("alpha", "main"));
    recorded.extend(commit_in("{repo}", "other.rs", "", "other"));
    recorded.push(record("alpha", "main"));
    let show = ["phase", "show", "1", "--roadmap", "alpha", "--no-body"];
    let show = [&show[..], &["--project", "test"]].concat();
    recorded.extend([
        record("alpha", "main~2"),
        file(
            "the phase",
            "{plan}/projects/test/roadmaps/alpha/phase-1-one.md",
        ),
        rdm_step(&show),
        rdm_step(&[&show[..], &["--format", "json"]].concat()),
        record("alpha", "main~2"),
    ]);
    SUITE.check(&[
        Case::new("land-record", recorded),
        Case::new("refuse-land-record", refused),
    ]);
}

/// Five worktrees. The items of three are finished; one of those holds
/// unmerged work.
fn worktrees_to_prune() -> Vec<Step> {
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
}

#[test]
fn worktree_prune_dry_run_and_empty() {
    let mut steps = worktrees_to_prune();
    steps.extend([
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
    SUITE.check(&[
        Case::new("prune-dry-run", steps),
        Case::new(
            "prune-empty",
            vec![
                rdm_step(&["worktree", "prune", "--project", "test"]),
                rdm_step(&["worktree", "prune", "--project", "test", "--format", "json"]),
            ],
        ),
    ]);
}

#[test]
fn worktree_prune() {
    let mut steps = worktrees_to_prune();
    steps.extend([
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
    SUITE.check(&[Case::new("prune", steps)]);
}

#[test]
fn source_phase() {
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
    SUITE.check(&[
        Case::new("source-phase-default-base", alpha_with_work())
            .then(source("phase/alpha/phase-1-one", &[])),
        Case::new("source-phase-started-head", steps),
        Case::new("source-phase-base", alpha_with_work()).then(source(
            "phase/alpha/phase-1-one",
            &["--base", "{head:repo}"],
        )),
        Case::new("source-phase-number", alpha_with_work()).then(source("phase/alpha/1", &[])),
    ]);
}

#[test]
fn source_task() {
    SUITE.check(&[
        Case::new("source-task-explicit", task_with_work()).then(source(
            "task/fix-it",
            &["--source", "{wt:task-fix-it}", "--base", "{head:repo}"],
        )),
        Case::new("refuse-source-task-without-base", task_with_work())
            .then(source("task/fix-it", &["--source", "{wt:task-fix-it}"])),
    ]);
}

#[test]
fn source_moved_head() {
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
    SUITE.check(&[
        Case::new("source-no-code-moved-head", steps),
        Case::new("refuse-source-moved", alpha_with_work())
            .then(source(
                "phase/alpha/phase-1-one",
                &["--expected-head", "{head:repo}"],
            ))
            .then(source(
                "phase/alpha/phase-1-one",
                &["--expected-branch", "main"],
            )),
    ]);
}

/// The JSON of `review source --no-code`, at the expected head and at another.
#[test]
fn source_no_code_json() {
    SUITE.check(&[Case::new(
        "source-no-code-json",
        vec![
            add("task/fix-it"),
            source("task/fix-it", &["--no-code", "--format", "json"]),
            source(
                "task/fix-it",
                &[
                    "--no-code",
                    "--expected-head",
                    "deadbeefdeadbeefdeadbeefdeadbeefdeadbeef",
                    "--format",
                    "json",
                ],
            ),
        ],
    )]);
}

#[test]
fn refuse_source() {
    SUITE.check(&[
        Case::new("refuse-source-plan", vec![source("plan/x", &[])]),
        Case::new("refuse-source-malformed", vec![source("nonsense", &[])]),
        Case::new(
            "refuse-source-unknown-phase-number",
            vec![source("phase/alpha/9", &[])],
        ),
        Case::new(
            "refuse-source-unknown-roadmap-number",
            vec![source("phase/nope/1", &[])],
        ),
        Case::new(
            "refuse-source-no-checkout",
            vec![source("task/fix-it", &[])],
        ),
        Case::new(
            "refuse-source-empty-range",
            vec![add("task/fix-it"), source("task/fix-it", &[])],
        ),
        Case::new("refuse-source-unregistered-path", alpha_with_work()).then(source(
            "phase/alpha/phase-1-one",
            &["--source", "{wt:task-fix-it}"],
        )),
    ]);
}

#[test]
fn status_phase() {
    SUITE.check(&[
        Case::new("status-phase-source", alpha_with_work())
            .then(rdm_step(&[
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
            ]))
            .then(rdm_step(&[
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
            ]))
            .then(phase_file()),
        Case::new("status-phase-checkout-stamp", vec![add("alpha")])
            .then(rdm_in(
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
            ))
            .then(rdm_step(&[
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
            ]))
            .then(phase_file()),
    ]);
}

#[test]
fn status_task() {
    SUITE.check(&[
        Case::new("status-task-source", task_with_work())
            .then(rdm_step(&[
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
            ]))
            .then(rdm_step(&[
                "task",
                "show",
                "fix-it",
                "--format",
                "json",
                "--no-body",
                "--project",
                "test",
            ]))
            .then(task_file()),
        Case::new(
            "status-task-start-commit",
            vec![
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
            ],
        ),
    ]);
}

#[test]
fn status_start_commit() {
    SUITE.check(&[
        Case::new("status-task-source-start-commit", task_with_work())
            .then(rdm_step(&[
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
            ]))
            .then(rdm_step(&[
                "task",
                "show",
                "fix-it",
                "--format",
                "json",
                "--no-body",
                "--project",
                "test",
            ]))
            .then(task_file()),
        Case::new(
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
        ),
        Case::new(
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
        ),
        Case::new(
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
        ),
    ]);
}

#[test]
fn refuse_status_source() {
    SUITE.check(&[
        Case::new(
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
        ),
        Case::new("refuse-status-task-source-without-base", task_with_work()).then(rdm_step(&[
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
        ])),
        Case::new("refuse-status-moved-head", alpha_with_work()).then(rdm_step(&[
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
        ])),
    ]);
}

#[test]
fn status_gate_observes_dirty_worktree() {
    SUITE.check(&[
        Case::new("status-gate-observes-dirty-worktree", alpha_with_work())
            .then(write("{wt:roadmap-alpha}/dirty.txt", "dirty\n"))
            .then(rdm_env(
                "{repo}",
                ("RDM_GATES_REVIEWED", "true"),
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
            ))
            .then(rdm_env(
                "{repo}",
                ("RDM_GATES_REVIEWED", "true"),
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
            ))
            .then(git_in("{wt:roadmap-alpha}", &["clean", "-fq"]))
            .then(rdm_env(
                "{repo}",
                ("RDM_GATES_REVIEWED", "true"),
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
            ))
            .then(phase_file()),
    ]);
}

#[test]
fn verify() {
    SUITE.check(&[
        Case::new(
            "verify-unresolved",
            vec![
                rdm_step(&["verify", "run", "--project", "test"]),
                rdm_step(&["verify", "run", "--project", "test", "--format", "json"]),
            ],
        ),
        Case::new(
            "verify-pass",
            vec![
                rdm_env(
                    "{repo}",
                    (VERIFY, "echo all good"),
                    &["verify", "run", "--project", "test"],
                ),
                rdm_env(
                    "{repo}",
                    (VERIFY, "echo all good"),
                    &["verify", "run", "--project", "test", "--format", "json"],
                ),
                rdm_env(
                    "{repo}",
                    (VERIFY, "true"),
                    &["verify", "run", "--project", "test"],
                ),
            ],
        ),
        Case::new(
            "verify-fail",
            vec![
                rdm_env(
                    "{repo}",
                    (VERIFY, "echo out; echo err >&2; exit 4"),
                    &["verify", "run", "--project", "test"],
                ),
                rdm_env(
                    "{repo}",
                    (VERIFY, "echo out; echo err >&2; exit 4"),
                    &["verify", "run", "--project", "test", "--format", "json"],
                ),
            ],
        ),
        Case::new(
            "refuse-verify-multi-line",
            vec![rdm_env(
                "{repo}",
                (VERIFY, "cargo fmt --check\ncargo test"),
                &["verify", "run", "--project", "test"],
            )],
        ),
    ]);
}

#[test]
fn verify_item() {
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
            (VERIFY, "pwd"),
            &["verify", "run", "--item", item, "--project", "test"],
        ));
    }
    steps.push(rdm_env(
        "{repo}",
        (VERIFY, "pwd"),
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
    SUITE.check(&[Case::new("verify-item", steps)]);
}

#[test]
fn refuse_verify_item() {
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
            (VERIFY, "pwd"),
            &["verify", "run", "--item", item, "--project", "test"],
        ));
    }
    steps.push(rdm_env(
        "{repo}",
        (VERIFY, "pwd"),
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
        (VERIFY, "pwd"),
        &["verify", "run", "--item", "alpha", "--project", "test"],
    ));
    SUITE.check(&[Case::new("refuse-verify-item", steps)]);
}
