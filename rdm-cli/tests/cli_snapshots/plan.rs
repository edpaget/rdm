//! Every `rdm plan` command, and the plan rows `phase show`, `task show`
//! and `review submit` produce.
//!
//! The plan items and reviews are hand-written files with fixed dates and
//! ids, committed to the plan repo with a fixed identity and fixed dates,
//! so `--at` has a revision to read.

use crate::harness::{Case, Suite, case, formats, steps, write};

const SUITE: Suite = Suite {
    name: "plan",
    env: &[("RDM_REVIEW_AUTHOR", "tester")],
    template: |world, _| {
        world.rdm(&["init"]);
        world.write_plan("projects/test", FILES);
        world.commit_plan();
    },
    masks: |world| {
        world
            .mask_paths(&[("{plan}", "<root>")])
            .text(world.value("fixture"), "<fixture>")
            .dates(&world.today)
    },
};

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

#[test]
fn create() {
    let mut cases = Vec::new();
    for format in ["human", "json"] {
        cases.push(steps(
            &format!("create.{format}"),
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
    cases.extend([
        steps(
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
        ),
        steps(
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
        ),
    ]);
    SUITE.check(&cases);
}

#[test]
fn refuse_create() {
    let mut cases = Vec::new();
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
    SUITE.check(&cases);
}

#[test]
fn show() {
    let mut cases = Vec::new();
    for (name, plan) in [("show-a", "plan-a"), ("show-b", "plan-b")] {
        cases.extend(formats(
            name,
            &["plan", "show", plan],
            &["human", "markdown", "json"],
        ));
    }
    cases.extend([
        case("show-numbered", &["plan", "show", "plan-b", "--numbered"]),
        case(
            "show-table",
            &["plan", "show", "plan-b", "--format", "table"],
        ),
        case("show-missing", &["plan", "show", "nope"]),
    ]);
    SUITE.check(&cases);
}

#[test]
fn show_numbered() {
    let show = ["plan", "show", "plan-b", "--numbered"];
    let numbered = |extra: &[&'static str]| [&show[..], extra].concat();
    SUITE.check(&[
        steps(
            "show-numbered-at",
            &[
                &[
                    "plan",
                    "update",
                    "plan-b",
                    "--body",
                    "A rewritten plan.",
                    "--no-edit",
                ],
                &show,
                &numbered(&["--at", "{fixture}"]),
            ],
        ),
        steps(
            "refuse-show-numbered",
            &[
                &numbered(&["--format", "json"]),
                &numbered(&["--format", "table"]),
                &numbered(&["--no-body"]),
            ],
        ),
    ]);
}

#[test]
fn show_no_body() {
    SUITE.check(&formats(
        "show-b-no-body",
        &["plan", "show", "plan-b", "--no-body"],
        &["human", "markdown", "json"],
    ));
}

#[test]
fn show_at() {
    let mut cases = Vec::new();
    for format in ["human", "markdown", "json"] {
        cases.push(steps(
            &format!("show-at.{format}"),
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
    SUITE.check(&cases);
}

#[test]
fn refuse_show_at() {
    SUITE.check(&[
        case(
            "refuse-show-at-unknown-revision",
            &[
                "plan",
                "show",
                "plan-b",
                "--at",
                "deadbeefdeadbeefdeadbeefdeadbeefdeadbeef",
            ],
        ),
        steps(
            "refuse-show-at-before-created",
            &[
                &[
                    "plan",
                    "create",
                    "later",
                    "--implements",
                    "task/other",
                    "--no-edit",
                ],
                &["plan", "show", "later", "--at", "{fixture}"],
            ],
        ),
    ]);
}

/// `plan list` with each filter, by snapshot stem.
fn list_by(filters: &[(&str, &[&str])]) -> Vec<Case> {
    let mut cases = Vec::new();
    for (name, filter) in filters {
        let mut args = vec!["plan", "list"];
        args.extend_from_slice(filter);
        cases.extend(formats(name, &args, &["human", "json"]));
    }
    cases
}

#[test]
fn list() {
    let mut cases = formats(
        "list",
        &["plan", "list"],
        &["human", "table", "markdown", "json"],
    );
    cases.extend(list_by(&[
        ("list-status", &["--status", "superseded"]),
        ("list-empty", &["--status", "rejected"]),
    ]));
    cases.push(case(
        "refuse-list-implements-malformed",
        &["plan", "list", "--implements", "nonsense"],
    ));
    cases.push(case(
        "list-status-none",
        &[
            "plan",
            "list",
            "--status",
            "changes-requested",
            "--format",
            "json",
        ],
    ));
    SUITE.check(&cases);
}

#[test]
fn list_implements() {
    SUITE.check(&list_by(&[
        ("list-implements-number", &["--implements", "phase/alpha/1"]),
        (
            "list-implements-stem",
            &["--implements", "phase/alpha/phase-1-one"],
        ),
        ("list-implements-task", &["--implements", "task/fix-it"]),
        (
            "list-implements-change",
            &["--implements", "change/a1a1a1a"],
        ),
    ]));
}

#[test]
fn update() {
    SUITE.check(&[
        steps(
            "update-title",
            &[
                &["plan", "update", "plan-b", "--title", "Plan B, renamed"],
                &["plan", "show", "plan-b", "--format", "json"],
            ],
        ),
        steps(
            "update-body",
            &[
                &["plan", "update", "plan-a", "--body", "A new body."],
                &["plan", "show", "plan-a"],
            ],
        ),
        steps(
            "update-clear-body",
            &[
                &["plan", "update", "plan-a", "--clear-body"],
                &["plan", "show", "plan-a", "--format", "json"],
            ],
        ),
        case(
            "refuse-update-clobber",
            &["plan", "update", "plan-a", "--body", ""],
        ),
        case(
            "refuse-update-missing",
            &["plan", "update", "nope", "--title", "X"],
        ),
        case(
            "refuse-update-empty-title",
            &["plan", "update", "plan-a", "--title", " "],
        ),
    ]);
}

#[test]
fn delete() {
    SUITE.check(&[
        steps(
            "delete-force",
            &[&["plan", "delete", "plan-a", "--force"], &["plan", "list"]],
        ),
        case("refuse-delete-unforced", &["plan", "delete", "plan-a"]),
        case(
            "refuse-delete-missing",
            &["plan", "delete", "nope", "--force"],
        ),
    ]);
}

/// `phase show` and `task show` list the plans implementing them.
#[test]
fn implemented_item() {
    let mut cases = formats(
        "phase-show",
        &["phase", "show", "1", "--roadmap", "alpha"],
        &["human", "markdown", "json"],
    );
    cases.extend(formats(
        "task-show",
        &["task", "show", "fix-it"],
        &["human", "markdown", "json"],
    ));
    SUITE.check(&cases);
}

/// Submits a draft review with a verdict, and shows the status its plan
/// derives from it.
fn submit(name: &str, verdict: &str, review: &str, plan: &str) -> Case {
    steps(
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
    )
}

#[test]
fn verdict_on_plan() {
    SUITE.check(&[
        submit("submit-approve", "approve", DRAFT_ON_B, "plan-b"),
        submit(
            "submit-request-changes",
            "request-changes",
            DRAFT_ON_B,
            "plan-b",
        ),
        submit("submit-comment", "comment", DRAFT_ON_B, "plan-b"),
    ]);
}

#[test]
fn verdict_on_superseded_plan() {
    SUITE.check(&[submit(
        "submit-approve-superseded",
        "approve",
        DRAFT_ON_OLD,
        "plan-old",
    )]);
}

#[test]
fn review_of_a_plan() {
    SUITE.check(&[
        case(
            "refuse-review-start-missing-plan",
            &["review", "start", "--on", "plan/nope", "--no-edit"],
        ),
        steps(
            "comment-quote-on-plan",
            &[
                &[
                    "review",
                    "comment",
                    DRAFT_ON_B,
                    "--quote",
                    "echo",
                    "--body",
                    "x",
                    "--no-edit",
                ],
                &[
                    "review",
                    "comment",
                    DRAFT_ON_B,
                    "--quote",
                    "echo",
                    "--occurrence",
                    "2",
                    "--body",
                    "The second one.",
                    "--no-edit",
                ],
                &["review", "show", DRAFT_ON_B, "--format", "json"],
            ],
        )
        .after(write(
            "{plan}/projects/test/plans/plan-b.md",
            "---
project: test
plan: plan-b
title: Plan B
implements: rdm:phase/alpha/phase-1-one
status: draft
created: 2026-01-06
updated: 2026-01-07
---

An echo here, and an echo there.
",
        )),
        case(
            "refuse-comment-doc-on-plan",
            &[
                "review",
                "comment",
                DRAFT_ON_B,
                "--doc",
                "phase/1",
                "--body",
                "x",
                "--no-edit",
            ],
        ),
    ]);
}

/// A task linking a plan: the link resolves, the plan lists it as a
/// backlink, and `link check` counts it as sound.
#[test]
fn links_to_a_plan() {
    SUITE.check(&[steps(
        "links-to-plan",
        &[
            &["link", "resolve", "rdm:plan/plan-a", "--format", "json"],
            &["backlinks", "plan/plan-a", "--format", "json"],
            &["link", "check"],
        ],
    )
    .after(write(
        "{plan}/projects/test/tasks/refers.md",
        "---
project: test
title: Refers
status: open
priority: medium
created: 2026-01-02
---

See [the plan](rdm:plan/plan-a).
",
    ))]);
}

/// The commands no other case runs with these formats.
#[test]
fn every_format() {
    let mut cases = Vec::new();
    for format in ["json", "table", "markdown"] {
        cases.push(steps(
            &format!("every-command.{format}"),
            &[
                &[
                    "plan",
                    "create",
                    "plan-new",
                    "--implements",
                    "task/other",
                    "--no-edit",
                    "--format",
                    format,
                ],
                &[
                    "plan", "update", "plan-new", "--title", "Renamed", "--format", format,
                ],
                &["plan", "delete", "plan-new", "--force", "--format", format],
            ],
        ));
    }
    SUITE.check(&cases);
}
