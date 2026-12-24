//! Every `rdm review` command.
//!
//! The plan items and reviews are hand-written files with fixed dates and
//! ids, and the source repository is committed with a fixed identity and
//! fixed dates, so its SHAs, and so the output, depend on neither the clock
//! nor the machine. A case runs from a directory outside any checkout unless
//! it says otherwise.

use std::fs;

use crate::harness::{Case, Files, Masks, Suite, World, formats_of, in_project, write};

const SUITE: Suite = Suite {
    name: "review",
    env: &[("RDM_REVIEW_AUTHOR", "tester")],
    template,
    masks,
};

/// The plan repo, uncommitted, and the source repo's two commits, `{first}`
/// and `{second}`.
fn template(world: &mut World, _: Files<'_>) {
    let date = "2026-01-01T00:00:00Z";
    world.git("{repo}", date, &["init", "-q", "-b", "main"]);
    for (name, text) in [("first", LIB_V1), ("second", LIB_V2)] {
        world.write_repo(&[("src/lib.rs", text)]);
        world.commit("{repo}", date, name);
        world.set(name, world.head("{repo}"));
    }
    world.rdm(&["init"]);
    world.write_plan("projects/test", FILES);
}

/// Masks the temporary paths, and the id of each review a step started.
fn masks(world: &World) -> Masks {
    let mut masks = world.mask_paths(&[("{plan}", "<root>"), ("{repo}", "<source>")]);
    let reviews = world.path("{plan}/projects/test/reviews");
    for entry in fs::read_dir(reviews).expect("read the reviews") {
        let name = entry.expect("a directory entry").file_name();
        let name = name.to_str().expect("a review's file name is UTF-8");
        if !FILES.iter().any(|(path, _)| path.ends_with(name)) {
            masks = masks.text(name.trim_end_matches(".md"), "<started>");
        }
    }
    // After the ids, which begin with a date.
    masks
        .dates(&world.today)
        // A table pads a timestamp by its length, which varies.
        .pattern("<now> +│", "<now> │")
}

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

/// The project, whose source repo is a path only the case knows.
const PROJECT: &str = "---
name: test
title: Test
source:
  repo: \"{repo}\"
---
";

/// The other plan files, relative to `projects/test/`.
const FILES: &[(&str, &str)] = &[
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

/// The runs `steps` in order, each in the directory `cwd`.
fn steps_in(cwd: &str, name: &str, steps: &[&[&str]]) -> Case {
    let run = |args: &&[&str]| in_project(cwd, args).into();
    Case::new(name, steps.iter().map(run).collect())
        .after(write("{plan}/projects/test/project.md", PROJECT))
}

fn steps(name: &str, steps: &[&[&str]]) -> Case {
    steps_in("{outside}", name, steps)
}

fn case(name: &str, args: &[&str]) -> Case {
    steps(name, &[args])
}

/// `case` once per format.
fn formats(name: &str, args: &[&str], formats: &[&str]) -> Vec<Case> {
    formats_of(case, name, args, formats)
}

/// `case`, in the source repo's checkout.
fn case_in_source(name: &str, args: &[&str]) -> Case {
    steps_in("{repo}", name, &[args])
}

#[test]
fn start() {
    SUITE.check(&[
        case(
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
        ),
        case(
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
        ),
        case(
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
        ),
    ]);
}

/// `review comment` with each set of arguments, by snapshot stem, followed by
/// the review as stored.
fn comments(comments: &[(&str, &[&str], &str)]) -> Vec<Case> {
    let mut cases = Vec::new();
    for (name, args, review) in comments {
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
    cases
}

#[test]
fn comment_on_text() {
    SUITE.check(&comments(&[
        (
            "comment-quote",
            &[
                "--quote",
                "drops tokens",
                "--occurrence",
                "2",
                "--body",
                "Which tokens?",
            ],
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
            ],
            DRAFT_TASK,
        ),
        (
            "comment-line",
            &["--line", "3-4", "--body", "These two lines."],
            DRAFT_TASK,
        ),
    ]));
}

#[test]
fn comment_on_document() {
    SUITE.check(&comments(&[
        (
            "comment-whole-document",
            &["--body", "In general."],
            DRAFT_TASK,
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
            ],
            DRAFT_ROADMAP,
        ),
    ]));
}

#[test]
fn comment_on_change() {
    SUITE.check(&comments(&[
        (
            "comment-file-quote",
            &[
                "--path",
                "src/lib.rs",
                "--quote",
                "fn four_renamed() {}",
                "--body",
                "Rename it back.",
            ],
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
            ],
            DRAFT_CHANGE,
        ),
        (
            "comment-change-document",
            &["--document", "task/fix-it", "--body", "The task, too."],
            DRAFT_CHANGE,
        ),
    ]));
}

#[test]
fn comment_on_anchor_failure() {
    SUITE.check(&comments(&[
        (
            "comment-on-anchor-failure",
            &[
                "--quote",
                "not in the body",
                "--on-anchor-failure",
                "whole-document",
                "--body",
                "Falls back.",
            ],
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
            ],
            DRAFT_CHANGE,
        ),
    ]));
}

/// A refused line stored whole-document: the JSON carries the refusal as a
/// warning, the text prints it on stderr.
#[test]
fn comment_on_line_out_of_range() {
    let comment = |format| {
        [
            "review",
            "comment",
            DRAFT_TASK,
            "--line",
            "99",
            "--on-anchor-failure",
            "whole-document",
            "--body",
            "Falls back.",
            "--no-edit",
            "--format",
            format,
        ]
    };
    SUITE.check(&[steps(
        "comment-line-out-of-range",
        &[&comment("json"), &comment("human")],
    )]);
}

#[test]
fn refuse_comment() {
    let mut cases = Vec::new();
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
        cases.push(refused_comment(name, args, review));
    }
    SUITE.check(&cases);
}

/// `review comment` with `args`, alone.
fn refused_comment(name: &str, args: &[&str], review: &str) -> Case {
    let mut comment = vec!["review", "comment", review];
    comment.extend_from_slice(args);
    comment.push("--no-edit");
    case(name, &comment)
}

#[test]
fn refuse_comment_arguments() {
    SUITE.check(&[
        refused_comment(
            "refuse-near-line-with-occurrence",
            &[
                "--quote",
                "drops tokens",
                "--near-line",
                "4",
                "--occurrence",
                "1",
                "--body",
                "x",
            ],
            DRAFT_TASK,
        ),
        refused_comment(
            "refuse-occurrence-without-quote",
            &["--occurrence", "1", "--body", "x"],
            DRAFT_TASK,
        ),
        refused_comment(
            "refuse-doc-missing-phase",
            &["--doc", "phase/nope", "--body", "x"],
            DRAFT_ROADMAP,
        ),
        refused_comment("refuse-missing-body", &[], DRAFT_TASK),
        refused_comment(
            "refuse-line-with-quote",
            &["--line", "3", "--quote", "lexer", "--body", "x"],
            DRAFT_TASK,
        ),
    ]);
}

#[test]
fn refuse_start_and_list() {
    SUITE.check(&[
        case(
            "refuse-start-missing-target",
            &["review", "start", "--on", "task/nope", "--no-edit"],
        ),
        case(
            "refuse-start-malformed",
            &["review", "start", "--on", "not-a-ref", "--no-edit"],
        ),
        case(
            "refuse-list-mine-with-author",
            &["review", "list", "--mine", "--author", "x"],
        ),
    ]);
}

/// A draft review on `task/fix-it` holding a summary and one comment, for the
/// cases that write it.
const DRAFT_WITH_COMMENT: &str = "---
id: 2026-01-12-1000-abcd
author: tester
target:
  kind: task
  slug: fix-it
state: draft
created: 2026-01-12T10:00:00Z
comments:
- id: 1
  status: open
  anchor_state: whole-document
  body: One thing.
---

A summary.
";

/// A submitted review whose anchor is of a type this `rdm` does not know.
const UNKNOWN_ANCHOR: &str = "---
id: 2026-01-12-1100-abcd
author: tester
target:
  kind: task
  slug: fix-it
state: submitted
verdict: request-changes
created: 2026-01-12T11:00:00Z
submitted: 2026-01-12T11:05:00Z
comments:
- id: 1
  status: open
  anchor:
    anchor_type: heading-path
    start: 3
    end: 7
  body: From a newer rdm.
---
";

/// A submitted review on a phase, with no comments.
const ON_PHASE: &str = "---
id: 2026-01-12-1200-abcd
author: tester
target:
  kind: phase
  roadmap: alpha
  stem: phase-1-one
state: submitted
verdict: comment
created: 2026-01-12T12:00:00Z
submitted: 2026-01-12T12:05:00Z
comments: []
---

Fine.
";

/// `case`, over a plan repo that also holds the review `id`.
fn with_review(case: Case, id: &str, text: &str) -> Case {
    case.after(write(
        &format!("{{plan}}/projects/test/reviews/{id}.md"),
        text,
    ))
}

#[test]
fn written_reviews() {
    let draft = "2026-01-12-1000-abcd";
    let anchor = "2026-01-12-1100-abcd";
    let phase = "2026-01-12-1200-abcd";
    SUITE.check(&[
        with_review(
            case(
                "refuse-submit-clobber-summary",
                &[
                    "review",
                    "submit",
                    draft,
                    "--verdict",
                    "approve",
                    "--body",
                    "",
                    "--no-edit",
                ],
            ),
            draft,
            DRAFT_WITH_COMMENT,
        ),
        with_review(
            case(
                "refuse-update-comment-on-draft",
                &[
                    "review",
                    "update",
                    draft,
                    "--comment",
                    "1",
                    "--status",
                    "addressed",
                ],
            ),
            draft,
            DRAFT_WITH_COMMENT,
        ),
        with_review(
            case(
                "show-unknown-anchor",
                &["review", "show", anchor, "--format", "json"],
            ),
            anchor,
            UNKNOWN_ANCHOR,
        ),
        with_review(
            case(
                "show-phase-target",
                &["review", "show", phase, "--format", "json"],
            ),
            phase,
            ON_PHASE,
        ),
    ]);
}

/// The commands no other case runs with `format`.
fn check_commands(format: &str, commands: &[&[&str]]) {
    let commands: Vec<Vec<&str>> = commands
        .iter()
        .map(|args| [*args, &["--format", format]].concat())
        .collect();
    let commands: Vec<&[&str]> = commands.iter().map(Vec::as_slice).collect();
    SUITE.check(&[steps(&format!("every-command.{format}"), &commands)]);
}

const START: &[&str] = &["review", "start", "--on", "task/other", "--no-edit"];
const COMMENT: &[&str] = &[
    "review",
    "comment",
    DRAFT_TASK,
    "--body",
    "One.",
    "--no-edit",
];
const SETTLED: &[&str] = &["review", "settled", "--on", "task/fix-it"];
const GATING: &[&str] = &["review", "gating", "--on", "task/fix-it"];
const SUBMIT: &[&str] = &[
    "review",
    "submit",
    DRAFT_TASK,
    "--verdict",
    "request-changes",
    "--no-edit",
];
const UPDATE: &[&str] = &[
    "review",
    "update",
    DRAFT_TASK,
    "--comment",
    "1",
    "--status",
    "addressed",
];
const DELETE: &[&str] = &["review", "delete", DRAFT_TASK, "--force"];

#[test]
fn commands_in_human_and_json() {
    SUITE.check(&[
        case("settled.human", &[SETTLED, &["--format", "human"]].concat()),
        case("gating.human", &[GATING, &["--format", "human"]].concat()),
    ]);
    check_commands("json", &[START, COMMENT, SETTLED, GATING, SUBMIT, DELETE]);
}

/// Every command but `list` and `show`.
const COMMANDS: &[&[&str]] = &[
    START,
    COMMENT,
    &["review", "requests"],
    SETTLED,
    GATING,
    &["review", "pending"],
    &["review", "restamp"],
    &["review", "blocked"],
    SUBMIT,
    UPDATE,
    DELETE,
];

#[test]
fn commands_in_table() {
    check_commands("table", COMMANDS);
}

#[test]
fn commands_in_markdown() {
    check_commands("markdown", COMMANDS);
}

#[test]
fn submit() {
    SUITE.check(&[
        steps(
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
        ),
        case(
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
        ),
        case(
            "refuse-submit-empty",
            &[
                "review",
                "submit",
                DRAFT_TASK,
                "--verdict",
                "approve",
                "--no-edit",
            ],
        ),
        case(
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
        ),
        case(
            "refuse-submit-no-verdict",
            &["review", "submit", DRAFT_TASK, "--no-edit"],
        ),
        case(
            "refuse-submit-submitted",
            &[
                "review",
                "submit",
                SUBMITTED_TASK,
                "--verdict",
                "approve",
                "--no-edit",
            ],
        ),
    ]);
}

/// `review list` with each filter, by snapshot stem.
fn list_by(filters: &[(&str, &[&str])]) -> Vec<Case> {
    let mut cases = Vec::new();
    for (name, filter) in filters {
        let mut args = vec!["review", "list"];
        args.extend_from_slice(filter);
        cases.extend(formats(name, &args, &["human", "json"]));
    }
    cases
}

#[test]
fn list_and_requests() {
    let mut cases = formats(
        "list",
        &["review", "list"],
        &["human", "markdown", "json", "table"],
    );
    cases.extend(formats(
        "requests",
        &["review", "requests"],
        &["human", "markdown", "json"],
    ));
    SUITE.check(&cases);
}

#[test]
fn list_by_review() {
    SUITE.check(&list_by(&[
        ("list-state", &["--state", "submitted"]),
        ("list-verdict", &["--verdict", "approve"]),
        ("list-author", &["--author", "someone-else"]),
        ("list-mine", &["--mine"]),
        ("list-open-comments", &["--open-comments"]),
    ]));
}

#[test]
fn list_by_target() {
    SUITE.check(&list_by(&[
        ("list-on-task", &["--on", "task/fix-it"]),
        ("list-on-change", &["--on", "change/{second}"]),
        (
            "list-on-task-open-comments",
            &["--on", "task/fix-it", "--open-comments"],
        ),
        ("list-author-none", &["--author", "nobody"]),
    ]));
}

/// `review show` of each review in every format, by snapshot stem.
fn show(reviews: &[(&str, &str)]) -> Vec<Case> {
    let mut cases = Vec::new();
    for (name, review) in reviews {
        cases.extend(formats(
            name,
            &["review", "show", review],
            &["human", "markdown", "json"],
        ));
    }
    cases
}

#[test]
fn show_submitted() {
    let mut cases = show(&[
        ("show-task", SUBMITTED_TASK),
        ("show-change", SUBMITTED_CHANGE),
    ]);
    cases.extend(formats(
        "show-task-no-body",
        &["review", "show", SUBMITTED_TASK, "--no-body"],
        &["human", "json"],
    ));
    cases.extend([
        case(
            "show-table",
            &["review", "show", SUBMITTED_TASK, "--format", "table"],
        ),
        case("show-missing", &["review", "show", "2026-01-01-0000-zzzz"]),
    ]);
    SUITE.check(&cases);
}

#[test]
fn show_addressed_and_draft() {
    SUITE.check(&show(&[
        ("show-addressed", "2026-01-09-1000-ffff"),
        ("show-draft", DRAFT_TASK),
    ]));
}

#[test]
fn update() {
    SUITE.check(&[
        steps(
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
        ),
        steps(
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
        ),
        case(
            "update-dismiss-draft",
            &[
                "review",
                "update",
                DRAFT_TASK,
                "--state",
                "dismissed",
                "--format",
                "json",
            ],
        ),
    ]);
}

#[test]
fn refuse_update() {
    let mut cases = Vec::new();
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
    SUITE.check(&cases);
}

#[test]
fn delete() {
    SUITE.check(&[
        steps(
            "delete-draft",
            &[
                &["review", "delete", DRAFT_TASK],
                &["review", "list", "--format", "json"],
            ],
        ),
        case(
            "refuse-delete-submitted",
            &["review", "delete", SUBMITTED_TASK],
        ),
        case(
            "delete-submitted-force",
            &["review", "delete", SUBMITTED_TASK, "--force"],
        ),
    ]);
}

/// `pending` and `restamp` read the checkout they run in.
#[test]
fn blocked_pending_and_restamp() {
    let mut cases = formats("blocked", &["review", "blocked"], &["human", "json"]);
    cases.extend(formats_of(
        case_in_source,
        "pending",
        &["review", "pending"],
        &["human", "json"],
    ));
    cases.extend(formats_of(
        case_in_source,
        "restamp",
        &["review", "restamp"],
        &["human", "json"],
    ));
    cases.push(steps_in(
        "{repo}",
        "restamp-then-pending",
        &[
            &["review", "restamp"],
            &["review", "pending", "--format", "json"],
        ],
    ));
    cases.extend(formats(
        "pending-outside",
        &["review", "pending"],
        &["human", "json"],
    ));
    SUITE.check(&cases);
}

/// `case_in_source`, over a plan repo with nothing in `needs-review`.
fn case_with_nothing_pending(name: &str, args: &[&str]) -> Case {
    case_in_source(name, args)
        .after(write(
            "{plan}/projects/test/tasks/fix-it.md",
            "---\nproject: test\ntitle: Fix it\nstatus: open\npriority: high\ncreated: 2026-01-02\n---\n",
        ))
        .after(write(
            "{plan}/projects/test/roadmaps/alpha/phase-1-one.md",
            "---\nphase: 1\ntitle: One\nstatus: in-progress\n---\n",
        ))
}

#[test]
fn pending_none() {
    SUITE.check(&formats_of(
        case_with_nothing_pending,
        "pending-none",
        &["review", "pending"],
        &["human", "json"],
    ));
}
