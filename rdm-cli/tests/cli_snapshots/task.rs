//! Every `rdm task` command, `rdm promote`, and the task side of `rdm tree`.
//!
//! The plan items are hand-written files with fixed dates, committed to the
//! plan repo with a fixed identity and fixed dates, so `--at` has a revision
//! to read. A step may run inside a source checkout, a git repository on a
//! `feature` branch cut from `main` with no commit of its own, for the
//! needs-review warning and `--start-commit`.

use crate::harness::{ALL_FORMATS, Case, Step, Suite, case, formats, in_project, steps, write};

const SUITE: Suite = Suite {
    name: "task",
    env: &[("RDM_REVIEW_AUTHOR", "tester")],
    template: |world, _| {
        world.rdm(&["init"]);
        world.write_plan("projects/test", FILES);
        world.commit_plan();
        world.source_checkout();
    },
    masks: |world| {
        world
            .mask_paths(&[("{plan}", "<root>"), ("{repo}", "<source>")])
            .dates(&world.today)
            .commit(world.value("fixture"), "<fixture>")
            .commit(world.value("source-head"), "<source-head>")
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

/// A task with one tag whose review passed; only the cases that name it write it.
const PASSED: &str = "---
project: test
title: Passed
status: reviewed
priority: medium
created: 2026-01-05
tags:
- lexer
---

Awaiting its merge.
";

/// A blocked task; only the case that names it writes it.
const STUCK: &str = "---
project: test
title: Stuck
status: blocked
priority: medium
created: 2026-01-05
---
";

/// A task with no body.
const BODILESS: &str = "---
project: test
title: Bodiless
status: open
priority: medium
created: 2026-01-05
---
";

/// A well-formed revision the plan repo does not hold.
const UNKNOWN_REVISION: &str = "deadbeefdeadbeefdeadbeefdeadbeefdeadbeef";

/// A run outside any checkout.
fn outside(args: &[&str]) -> Step {
    in_project("{outside}", args).into()
}

/// A run in the source checkout.
fn in_source(args: &[&str]) -> Step {
    in_project("{repo}", args).place("(in <source>) ").into()
}

#[test]
fn create() {
    let mut cases = Vec::new();
    for format in ["human", "json"] {
        cases.push(steps(
            &format!("create.{format}"),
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
    cases.push(case(
        "refuse-create-unknown-project",
        &[
            "task",
            "create",
            "new-task",
            "--no-edit",
            "--project",
            "nope",
        ],
    ));
    SUITE.check(&cases);
}

/// Two tasks with a fingerprint each, one done and one dismissed; only the
/// cases that name them write them.
const FILED: &[(&str, &str)] = &[
    (
        "{plan}/projects/test/tasks/came-back.md",
        "---
project: test
title: Came back
status: done
priority: low
created: 2026-01-01
fingerprints:
- RULE-1:src/lexer.rs:Lexer::next
completed: 2026-01-05
---
",
    ),
    (
        "{plan}/projects/test/tasks/accepted.md",
        "---
project: test
title: Accepted
status: wont-fix
priority: low
created: 2026-01-01
fingerprints:
- RULE-2:src/lexer.rs:Lexer::peek
- RULE-2:docs/lexer.md:Tokens
completed: 2026-01-05
---
",
    ),
];

/// `task create <slug>` with one `--fingerprint` for each of `fingerprints`.
fn file(slug: &str, fingerprints: &[&str], format: &str) -> Step {
    let mut args = vec!["task", "create", slug, "--no-edit", "--format", format];
    for fingerprint in fingerprints {
        args.extend(["--fingerprint", fingerprint]);
    }
    outside(&args)
}

#[test]
fn create_with_fingerprints() {
    const NEXT: &str = "RULE-1:src/lexer.rs:Lexer::next";
    const NEW: &str = "RULE-1:src/lexer.rs:Lexer::new";
    const PEEK: &str = "RULE-2:src/lexer.rs:Lexer::peek";
    const TOKENS: &str = "RULE-2:docs/lexer.md:Tokens";
    let mut cases = Vec::new();
    for format in ["human", "json"] {
        // A create that names the done task, then the same command again.
        let mut filed = Case::new(
            &format!("create-fingerprint.{format}"),
            vec![
                file("next-again", &[NEXT, NEW], format),
                file("next-again", &[NEXT, NEW], format),
            ],
        );
        let mut two = Case::new(
            &format!("create-fingerprint-two-carriers.{format}"),
            vec![
                file("next-again", &[NEXT], format),
                file("lexer", &[NEXT, PEEK, NEW, TOKENS], format),
            ],
        );
        for (path, text) in FILED {
            filed = filed.after(write(path, text));
            two = two.after(write(path, text));
        }
        cases.extend([filed, two]);
    }
    cases.push(Case::new(
        "refuse-create-blank-fingerprint",
        vec![file("blank", &[NEW, " "], "human")],
    ));
    SUITE.check(&cases);
}

#[test]
fn list() {
    let mut cases = formats("list", &["task", "list"], ALL_FORMATS);
    cases.extend(formats(
        "list-status-all",
        &["task", "list", "--status", "all"],
        ALL_FORMATS,
    ));
    cases.extend([
        case(
            "list-untagged",
            &["task", "list", "--status", "needs-review"],
        ),
        case(
            "refuse-list-active-status",
            &["task", "list", "--active", "--status", "done"],
        ),
    ]);
    SUITE.check(&cases);
}

#[test]
fn list_active_and_by_priority() {
    let mut cases = formats("list-active", &["task", "list", "--active"], ALL_FORMATS);
    cases.extend(formats(
        "list-priority",
        &["task", "list", "--priority", "high"],
        ALL_FORMATS,
    ));
    cases.push(
        steps(
            "list-reviewed-and-blocked",
            &[&["task", "list"], &["task", "list", "--active"]],
        )
        .after(write("{plan}/projects/test/tasks/passed.md", PASSED))
        .after(write("{plan}/projects/test/tasks/stuck.md", STUCK)),
    );
    SUITE.check(&cases);
}

#[test]
fn list_by_tag_and_empty() {
    let mut cases = formats(
        "list-tag",
        &["task", "list", "--status", "all", "--tag", "bug"],
        ALL_FORMATS,
    );
    cases.extend(formats(
        "list-empty",
        &["task", "list", "--status", "blocked"],
        ALL_FORMATS,
    ));
    cases.extend([
        case(
            "list-two-tags",
            &["task", "list", "--tag", "bug", "--tag", "lexer"],
        )
        .after(write("{plan}/projects/test/tasks/passed.md", PASSED)),
        case("list-tag-case", &["task", "list", "--tag", "Bug"]),
    ]);
    SUITE.check(&cases);
}

/// `task show` of each task in every format, by snapshot stem.
fn show_each(tasks: &[(&str, &str)]) -> Vec<Case> {
    let mut cases = Vec::new();
    for (name, slug) in tasks {
        cases.extend(formats(
            name,
            &["task", "show", slug],
            &["human", "markdown", "json"],
        ));
    }
    cases
}

#[test]
fn show_open_and_done() {
    SUITE.check(&show_each(&[
        ("show-fix-it", "fix-it"),
        ("show-finished", "finished"),
    ]));
}

#[test]
fn show_dropped_and_reviewing() {
    SUITE.check(&show_each(&[
        ("show-dropped", "dropped"),
        ("show-reviewing", "reviewing"),
    ]));
}

#[test]
fn show_options() {
    let mut cases = formats(
        "show-no-body",
        &["task", "show", "fix-it", "--no-body"],
        &["human", "markdown", "json"],
    );
    cases.extend([
        case("show-numbered", &["task", "show", "fix-it", "--numbered"]),
        case(
            "refuse-show-table",
            &["task", "show", "fix-it", "--format", "table"],
        ),
        case("refuse-show-missing", &["task", "show", "nope"]),
        case("refuse-show-unreadable", &["task", "show", "broken"]).after(write(
            "{plan}/projects/test/tasks/broken.md",
            "---\nproject: test\ntitle: Broken\nstatus: nearly\npriority: low\ncreated: 2026-01-02\n---\n",
        )),
        steps(
            "refuse-show-numbered",
            &[
                &["task", "show", "fix-it", "--numbered", "--format", "json"],
                &["task", "show", "fix-it", "--numbered", "--format", "table"],
                &["task", "show", "fix-it", "--numbered", "--no-body"],
            ],
        ),
    ]);
    SUITE.check(&cases);
}

#[test]
fn refuse_show_at() {
    SUITE.check(&[
        case(
            "refuse-show-at-unknown-revision",
            &["task", "show", "fix-it", "--at", UNKNOWN_REVISION],
        ),
        steps(
            "refuse-show-at-before-created",
            &[
                &["task", "create", "later", "--body", "Later.", "--no-edit"],
                &["task", "show", "later", "--at", "{fixture}"],
            ],
        ),
    ]);
}

#[test]
fn show_at() {
    let mut cases = Vec::new();
    for format in ["human", "markdown", "json"] {
        cases.push(steps(
            &format!("show-at.{format}"),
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
    SUITE.check(&cases);
}

#[test]
fn history() {
    let mut cases = formats(
        "history",
        &["task", "history", "fix-it"],
        &["human", "json"],
    );
    for format in ["human", "json"] {
        cases.push(steps(
            &format!("history-staged.{format}"),
            &[
                &["task", "create", "staged", "--title", "Staged", "--no-edit"],
                &["task", "history", "staged", "--format", format],
            ],
        ));
    }
    cases.push(case("refuse-history-missing", &["task", "history", "nope"]));
    SUITE.check(&cases);
}

#[test]
fn update_status() {
    let mut cases = vec![steps(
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
    )];
    for format in ["human", "json"] {
        cases.push(steps(
            &format!("update-done.{format}"),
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
    cases.extend([
        steps(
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
        ),
        steps(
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
        ),
    ]);
    SUITE.check(&cases);
}

#[test]
fn update_reason() {
    SUITE.check(&[
        steps(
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
        ),
        steps(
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
        ),
    ]);
}

#[test]
fn update_in_source_checkout() {
    SUITE.check(&[
        Case::new(
            "update-needs-review",
            vec![
                in_source(&[
                    "task",
                    "update",
                    "fix-it",
                    "--status",
                    "needs-review",
                    "--no-edit",
                ]),
                outside(&["task", "show", "fix-it", "--format", "json"]),
            ],
        ),
        Case::new(
            "refuse-update-second-start-commit",
            vec![
                in_source(&["worktree", "add", "task/other"]),
                in_source(&[
                    "task",
                    "update",
                    "other",
                    "--start-commit",
                    "{source-head}",
                    "--no-edit",
                ]),
                outside(&["task", "show", "other", "--format", "json"]),
                in_source(&[
                    "task",
                    "update",
                    "other",
                    "--start-commit",
                    "{source-head}",
                    "--no-edit",
                ]),
            ],
        ),
    ]);
}

#[test]
fn update_fields() {
    SUITE.check(&[
        steps(
            "update-tags",
            &[
                &["task", "update", "fix-it", "--tags", "one,two", "--no-edit"],
                &["task", "show", "fix-it", "--no-body"],
            ],
        ),
        steps(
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
        ),
        steps(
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
        ),
        steps(
            "update-clear-body",
            &[
                &["task", "update", "fix-it", "--clear-body", "--no-edit"],
                &["task", "show", "fix-it", "--format", "json"],
            ],
        ),
        case(
            "update-empty-body-when-empty",
            &["task", "update", "bodiless", "--body", "", "--no-edit"],
        )
        .after(write("{plan}/projects/test/tasks/bodiless.md", BODILESS)),
    ]);
}

#[test]
fn refuse_update() {
    SUITE.check(&[
        case(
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
        ),
        case(
            "refuse-update-clobber",
            &["task", "update", "fix-it", "--body", "", "--no-edit"],
        ),
        case(
            "refuse-update-clear-body-conflict",
            &[
                "task",
                "update",
                "fix-it",
                "--body",
                "x",
                "--clear-body",
                "--no-edit",
            ],
        ),
        case(
            "refuse-update-reason-conflict",
            &[
                "task",
                "update",
                "fix-it",
                "--reason",
                "x",
                "--clear-reason",
                "--no-edit",
            ],
        ),
        case(
            "refuse-update-empty-title",
            &["task", "update", "fix-it", "--title", " ", "--no-edit"],
        ),
        case(
            "refuse-update-missing",
            &["task", "update", "nope", "--status", "done", "--no-edit"],
        ),
        case(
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
        ),
    ]);
}

#[test]
fn merge() {
    let mut cases = Vec::new();
    for format in ["human", "json"] {
        cases.push(steps(
            &format!("merge.{format}"),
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
    SUITE.check(&cases);
}

#[test]
fn refuse_merge() {
    SUITE.check(&[
        case(
            "refuse-merge-into-self",
            &["task", "merge", "fix-it", "--from", "fix-it", "--no-edit"],
        ),
        case(
            "refuse-merge-missing-source",
            &["task", "merge", "fix-it", "--from", "nope", "--no-edit"],
        ),
    ]);
}

#[test]
fn promote_to_roadmap() {
    let mut cases = Vec::new();
    for format in ["human", "json"] {
        cases.push(steps(
            &format!("promote-roadmap.{format}"),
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
    }
    SUITE.check(&cases);
}

#[test]
fn promote_into_roadmap() {
    let mut cases = Vec::new();
    for format in ["human", "json"] {
        cases.push(steps(
            &format!("promote-into.{format}"),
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
    SUITE.check(&cases);
}

#[test]
fn promote_body_and_refusals() {
    SUITE.check(&[
        steps(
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
        ),
        steps(
            "refuse-promote-consolidated",
            &[
                &["promote", "other", "--into", "alpha", "--no-edit"],
                &["promote", "other", "--into", "alpha", "--no-edit"],
            ],
        ),
        case(
            "refuse-promote-missing",
            &["promote", "nope", "--roadmap-slug", "nope-roadmap"],
        ),
        case(
            "refuse-promote-duplicate-roadmap",
            &["promote", "other", "--roadmap-slug", "alpha"],
        ),
        case(
            "refuse-promote-into-missing-roadmap",
            &["promote", "other", "--into", "nope", "--no-edit"],
        ),
    ]);
}

#[test]
fn refuse_promote_arguments() {
    SUITE.check(&[
        case("refuse-promote-no-target", &["promote", "other"]),
        case(
            "refuse-promote-both-targets",
            &[
                "promote",
                "other",
                "--roadmap-slug",
                "new",
                "--into",
                "alpha",
            ],
        ),
        steps(
            "refuse-promote-into-only-flags",
            &[
                &["promote", "other", "--roadmap-slug", "new", "--body", "x"],
                &["promote", "other", "--roadmap-slug", "new", "--no-edit"],
            ],
        ),
    ]);
}

/// The commands no other case runs with `--format table` or `markdown`.
#[test]
fn table_and_markdown() {
    let mut cases = Vec::new();
    for format in ["table", "markdown"] {
        cases.push(steps(
            &format!("every-command.{format}"),
            &[
                &[
                    "task",
                    "create",
                    "new-task",
                    "--no-edit",
                    "--format",
                    format,
                ],
                &["task", "history", "other", "--format", format],
                &[
                    "task",
                    "update",
                    "other",
                    "--priority",
                    "high",
                    "--no-edit",
                    "--format",
                    format,
                ],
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
            ],
        ));
    }
    SUITE.check(&cases);
}

/// `rdm tree` prints the task leaves.
#[test]
fn tree() {
    let mut cases = formats("tree", &["tree"], &["human", "json", "markdown"]);
    cases.extend(formats(
        "tree-active",
        &["tree", "--active"],
        &["human", "json", "markdown"],
    ));
    SUITE.check(&cases);
}
