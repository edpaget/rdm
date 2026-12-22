//! Every `rdm roadmap` and `rdm phase` command, `rdm next`, `rdm list` and
//! the roadmap side of `rdm tree`, pinned byte for byte against goldens
//! under `tests/fixtures/roadmap-render/expected/`.
//!
//! The plan items are hand-written files with fixed dates, committed to the
//! plan repo with a fixed identity and fixed dates, so `--at` has a revision
//! to read. Each case runs its steps, in order, against a plan repo freshly
//! written for it, so a mutating step never leaks into another case. A case
//! may add files of its own before the fixture commit. A step may run
//! inside a source checkout — a git repository on a `feature` branch cut
//! from `main` with no commit of its own — for the needs-review warning and
//! `--start-commit`, and a step may run `git` in the plan repo. Each golden
//! records every step's command, exit status, stdout and stderr, with the
//! temporary root replaced by `<root>`, the source checkout by `<source>`,
//! the fixture commit by `<fixture>`, the source checkout's HEAD by
//! `<source-head>` (full or abbreviated), phase 2 of `alpha`'s estimate
//! snapshot by `<snapshot>`, any other estimate snapshot by `<digest>`, the
//! commit `rdm commit` makes by `<commit>`, a timestamp a write stamps by
//! `<now>` and today's date by `<today>`. The goldens are written only by
//! the ignored [`bless_roadmap_render_goldens`] case, which runs the binary.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command as StdCommand;

use assert_cmd::Command;
use tempfile::TempDir;

const BLESS: &str = "cargo nextest run -p rdm-cli --test cli_roadmap_render --run-ignored only -E 'test(=bless_roadmap_render_goldens)'";

/// The plan files, relative to `projects/`.
const FILES: &[(&str, &str)] = &[
    (
        "test/project.md",
        "---
name: test
title: Test
---
",
    ),
    (
        "empty/project.md",
        "---
name: empty
title: Empty
---
",
    ),
    (
        "test/roadmaps/alpha/roadmap.md",
        "---
project: test
roadmap: alpha
title: Alpha
phases:
- rdm:phase/alpha/phase-1-one
- rdm:phase/alpha/phase-2-two
- rdm:phase/alpha/phase-3-three
- rdm:phase/alpha/phase-4-four
priority: high
tags:
- core
---

The alpha roadmap.

It has four phases.
",
    ),
    (
        "test/roadmaps/alpha/phase-1-one.md",
        "---
phase: 1
title: One
status: done
completed: 2026-01-04
commit: b2b2b2b2
---

Build the parser.
",
    ),
    (
        "test/roadmaps/alpha/phase-2-two.md",
        "---
phase: 2
title: Two
status: in-progress
tags:
- parser
---

Ship it.

Then tell everyone.
",
    ),
    (
        "test/roadmaps/alpha/phase-3-three.md",
        "---
phase: 3
title: Three
status: not-started
difficulty: moderate
model: large
---

Polish.
",
    ),
    (
        "test/roadmaps/alpha/phase-4-four.md",
        "---
phase: 4
title: Four
status: blocked
blocked_reason: waiting on upstream
---

Wait.
",
    ),
    (
        "test/roadmaps/beta/roadmap.md",
        "---
project: test
roadmap: beta
title: Beta
phases:
- rdm:phase/beta/phase-1-start
dependencies:
- alpha
priority: low
---

The beta roadmap.
",
    ),
    (
        "test/roadmaps/beta/phase-1-start.md",
        "---
phase: 1
title: Start
status: not-started
---

Start beta.
",
    ),
    (
        "test/roadmaps/gamma/roadmap.md",
        "---
project: test
roadmap: gamma
title: Gamma
phases:
- rdm:phase/gamma/phase-1-first
- rdm:phase/gamma/phase-2-second
tags:
- cleanup
---

The gamma roadmap.
",
    ),
    (
        "test/roadmaps/gamma/phase-1-first.md",
        "---
phase: 1
title: First
status: done
completed: 2026-01-05
---

First of gamma.
",
    ),
    (
        "test/roadmaps/gamma/phase-2-second.md",
        "---
phase: 2
title: Second
status: done
completed: 2026-01-06
---

Second of gamma.
",
    ),
    ("test/roadmaps/gamma/notes.txt", "Notes beside gamma.\n"),
    (
        "test/archive/roadmaps/old/roadmap.md",
        "---
project: test
roadmap: old
title: Old
phases:
- rdm:phase/old/phase-1-first
- rdm:phase/old/phase-2-second
---

The old roadmap.
",
    ),
    (
        "test/archive/roadmaps/old/phase-1-first.md",
        "---
phase: 1
title: First
status: done
completed: 2025-12-01
---

The first old phase.
",
    ),
    (
        "test/archive/roadmaps/old/phase-2-second.md",
        "---
phase: 2
title: Second
status: done
completed: 2025-12-02
---

The second old phase.
",
    ),
    (
        "test/plans/plan-a.md",
        "---
project: test
plan: plan-a
title: Plan A
implements: rdm:phase/alpha/phase-2-two
status: approved
created: 2026-01-05
updated: 2026-01-05
---

Ship phase two.
",
    ),
];

/// An archived roadmap with a phase whose frontmatter does not parse,
/// relative to `projects/`; only the cases that name it write it.
const CORRUPT: &[(&str, &str)] = &[
    (
        "test/archive/roadmaps/corrupt/roadmap.md",
        "---
project: test
roadmap: corrupt
title: Corrupt
phases:
- rdm:phase/corrupt/phase-1-ok
- rdm:phase/corrupt/phase-2-bad
---

A roadmap with a broken phase.
",
    ),
    (
        "test/archive/roadmaps/corrupt/phase-1-ok.md",
        "---
phase: 1
title: Ok
status: done
---

Fine.
",
    ),
    (
        "test/archive/roadmaps/corrupt/phase-2-bad.md",
        "---
phase: two
title: Bad
status: done
---

Broken.
",
    ),
];

/// A task linking two of `alpha`'s phases and a submitted review of one of
/// them, relative to `projects/`; only the case that splits under them
/// writes them.
const REFERENCES: &[(&str, &str)] = &[
    (
        "test/tasks/refers.md",
        "---
project: test
title: Refers
status: open
priority: medium
created: 2026-01-02
---

See [three](rdm:phase/alpha/phase-3-three) and [two](rdm:phase/alpha/phase-2-two).
",
    ),
    (
        "test/reviews/2026-01-11-1000-aaaa.md",
        "---
id: 2026-01-11-1000-aaaa
author: tester
target:
  kind: phase
  roadmap: alpha
  stem: phase-3-three
state: submitted
verdict: comment
created: 2026-01-11T10:00:00Z
submitted: 2026-01-11T10:05:00Z
comments: []
---

Looks fine.
",
    ),
];

/// A roadmap holding a legacy `phase-1-legacy.md` beside a bare `bare.md`
/// (phase 3), relative to `projects/`; only the cases that resolve legacy
/// identifiers write it.
const MIXED: &[(&str, &str)] = &[
    (
        "test/roadmaps/mixed/roadmap.md",
        "---
project: test
roadmap: mixed
title: Mixed
phases:
- rdm:phase/mixed/phase-1-legacy
- rdm:phase/mixed/bare
---

A roadmap holding both phase file names.
",
    ),
    (
        "test/roadmaps/mixed/phase-1-legacy.md",
        "---
phase: 1
title: Legacy
status: done
completed: 2026-01-03
---

A phase under its legacy file name.
",
    ),
    (
        "test/roadmaps/mixed/bare.md",
        "---
phase: 3
title: Bare
status: not-started
---

A phase under its bare file name.
",
    ),
];

/// A task linking phases of `alpha` and of [`MIXED`] by stem — bare,
/// exact legacy, and a legacy alias of the bare `bare.md` — and submitted
/// reviews of `alpha`'s phases 2 and 3, relative to `projects/`; only the
/// cases that reorganize phases under them write them, beside [`MIXED`]
/// (see [`reorg_references`]).
const REORG_REFERENCES: &[(&str, &str)] = &[
    (
        "test/tasks/reorg-refers.md",
        "---
project: test
title: Reorg refers
status: open
priority: medium
created: 2026-01-02
---

See [two](rdm:phase/alpha/phase-2-two), [three](rdm:phase/alpha/phase-3-three),
[legacy](rdm:phase/mixed/phase-1-legacy), [bare](rdm:phase/mixed/bare) and
[alias](rdm:phase/mixed/phase-5-bare).
",
    ),
    (
        "test/reviews/2026-01-11-1000-aaaa.md",
        "---
id: 2026-01-11-1000-aaaa
author: tester
target:
  kind: phase
  roadmap: alpha
  stem: phase-3-three
state: submitted
verdict: comment
created: 2026-01-11T10:00:00Z
submitted: 2026-01-11T10:05:00Z
comments: []
---

Looks fine.
",
    ),
    (
        "test/reviews/2026-01-11-1100-bbbb.md",
        "---
id: 2026-01-11-1100-bbbb
author: tester
target:
  kind: phase
  roadmap: alpha
  stem: phase-2-two
state: submitted
verdict: request-changes
created: 2026-01-11T11:00:00Z
submitted: 2026-01-11T11:05:00Z
comments: []
---

Split this one.
",
    ),
];

/// [`MIXED`] and [`REORG_REFERENCES`] together.
fn reorg_references() -> &'static [(&'static str, &'static str)] {
    Box::leak([MIXED, REORG_REFERENCES].concat().into_boxed_slice())
}

/// `link resolve` of every stem-spelled link [`REORG_REFERENCES`]'s task
/// holds.
const REORG_LINKS: &[&str] = &[
    "rdm:phase/alpha/phase-2-two",
    "rdm:phase/alpha/phase-3-three",
    "rdm:phase/mixed/phase-1-legacy",
    "rdm:phase/mixed/bare",
    "rdm:phase/mixed/phase-5-bare",
];

/// `link resolve` steps for each of [`REORG_LINKS`].
fn resolve_reorg_links() -> Vec<Vec<&'static str>> {
    REORG_LINKS
        .iter()
        .map(|link| vec!["link", "resolve", link])
        .collect()
}

/// `case` steps around a reorganizing command: it, then the roadmap's
/// phases, `status`, a commit and the commit's changed paths.
fn reorganized(name: &str, run: &[&str], roadmap: &str) -> Case {
    steps_in(
        name,
        &[
            (Cwd::Outside, run),
            (Cwd::Outside, &["phase", "list", "--roadmap", roadmap]),
            (Cwd::Outside, &["status"]),
            (Cwd::Outside, &["commit", "-m", "reorganize"]),
            (Cwd::Git, &["show", "--name-status", "--format=%s", "HEAD"]),
        ],
    )
}

/// An archived roadmap holding a legacy `phase-1-a.md` beside a bare
/// `b.md` (phase 2), relative to `projects/`.
const OLDMIX: &[(&str, &str)] = &[
    (
        "test/archive/roadmaps/oldmix/roadmap.md",
        "---
project: test
roadmap: oldmix
title: Old mix
phases:
- rdm:phase/oldmix/phase-1-a
- rdm:phase/oldmix/b
---

An archived roadmap holding both phase file names.
",
    ),
    (
        "test/archive/roadmaps/oldmix/phase-1-a.md",
        "---
phase: 1
title: A
status: done
completed: 2025-12-01
---

The legacy phase.
",
    ),
    (
        "test/archive/roadmaps/oldmix/b.md",
        "---
phase: 2
title: B
status: done
completed: 2025-12-02
---

The bare phase.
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
    /// `git` (not `rdm`) in the plan repo.
    Git,
}

/// One pinned sequence of runs of the binary, against a fresh plan repo.
struct Case {
    /// The golden's file stem.
    name: String,
    /// Files, relative to `projects/`, written beside [`FILES`] before the
    /// fixture commit.
    extra: &'static [(&'static str, &'static str)],
    /// Each step's working directory and arguments after `rdm --root
    /// <root>`; `{fixture}` is the fixture commit, `{source-head}` the
    /// source checkout's HEAD and `{snapshot}` phase 2 of `alpha`'s
    /// estimate snapshot. `--project test` is appended unless the step
    /// names a project itself or its command takes none.
    steps: Vec<(Cwd, Vec<String>)>,
}

fn steps_in(name: impl Into<String>, steps: &[(Cwd, &[&str])]) -> Case {
    Case {
        name: name.into(),
        extra: &[],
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

/// Commands that take no `--project`.
const PROJECTLESS: &[&str] = &["status", "commit"];

#[allow(clippy::too_many_lines)]
fn roadmap_cases() -> Vec<Case> {
    let mut cases = Vec::new();
    // `roadmap create`.
    for format in ["human", "json"] {
        cases.push(steps(
            format!("roadmap-create.{format}"),
            &[
                &[
                    "roadmap",
                    "create",
                    "delta",
                    "--title",
                    "Delta",
                    "--priority",
                    "medium",
                    "--tags",
                    "new,ui",
                    "--body",
                    "The delta roadmap.",
                    "--no-edit",
                    "--format",
                    format,
                ],
                &["roadmap", "show", "delta", "--format", "json"],
            ],
        ));
    }
    cases.push(case(
        "refuse-roadmap-create-reserved",
        &["roadmap", "create", "task", "--title", "Task", "--no-edit"],
    ));
    cases.push(case(
        "refuse-roadmap-create-duplicate",
        &[
            "roadmap",
            "create",
            "alpha",
            "--title",
            "Again",
            "--no-edit",
        ],
    ));
    // `roadmap show`.
    for slug in ["alpha", "beta", "gamma"] {
        cases.extend(formats(
            &format!("roadmap-show-{slug}"),
            &["roadmap", "show", slug],
            &["human", "json", "markdown"],
        ));
    }
    cases.extend(formats(
        "roadmap-show-no-body",
        &["roadmap", "show", "alpha", "--no-body"],
        &["human", "json", "markdown"],
    ));
    for format in ["human", "json", "markdown"] {
        cases.push(steps(
            format!("roadmap-show-at.{format}"),
            &[
                &[
                    "roadmap",
                    "update",
                    "alpha",
                    "--body",
                    "A rewritten roadmap.",
                    "--no-edit",
                ],
                &[
                    "roadmap",
                    "show",
                    "alpha",
                    "--at",
                    "{fixture}",
                    "--format",
                    format,
                ],
                &["roadmap", "show", "alpha", "--format", format],
            ],
        ));
    }
    cases.push(case(
        "roadmap-show-numbered",
        &["roadmap", "show", "alpha", "--numbered"],
    ));
    cases.push(case(
        "refuse-roadmap-show-table",
        &["roadmap", "show", "alpha", "--format", "table"],
    ));
    cases.push(case(
        "refuse-roadmap-show-missing",
        &["roadmap", "show", "nope"],
    ));
    // `roadmap update`.
    for format in ["human", "json"] {
        cases.push(steps(
            format!("roadmap-update-title-priority.{format}"),
            &[
                &[
                    "roadmap",
                    "update",
                    "beta",
                    "--title",
                    "Beta, renamed",
                    "--priority",
                    "critical",
                    "--no-edit",
                    "--format",
                    format,
                ],
                &["roadmap", "show", "beta", "--no-body"],
            ],
        ));
    }
    cases.push(steps(
        "roadmap-update-clear-priority",
        &[
            &[
                "roadmap",
                "update",
                "alpha",
                "--clear-priority",
                "--no-edit",
            ],
            &["roadmap", "show", "alpha", "--format", "json", "--no-body"],
        ],
    ));
    cases.push(steps(
        "roadmap-update-tags",
        &[
            &[
                "roadmap",
                "update",
                "alpha",
                "--tags",
                "one,two",
                "--no-edit",
            ],
            &["roadmap", "show", "alpha", "--no-body"],
        ],
    ));
    cases.push(steps(
        "roadmap-update-add-remove-tag",
        &[
            &[
                "roadmap",
                "update",
                "alpha",
                "--add-tag",
                "parser",
                "--remove-tag",
                "core",
                "--no-edit",
            ],
            &["roadmap", "show", "alpha", "--no-body"],
        ],
    ));
    cases.push(case(
        "refuse-roadmap-update-tags-conflict",
        &[
            "roadmap",
            "update",
            "alpha",
            "--tags",
            "one",
            "--add-tag",
            "two",
            "--no-edit",
        ],
    ));
    cases.push(case(
        "refuse-roadmap-update-clobber",
        &["roadmap", "update", "alpha", "--body", "", "--no-edit"],
    ));
    cases.push(steps(
        "roadmap-update-clear-body",
        &[
            &["roadmap", "update", "alpha", "--clear-body", "--no-edit"],
            &["roadmap", "show", "alpha", "--format", "json"],
        ],
    ));
    cases.push(case(
        "refuse-roadmap-update-empty-title",
        &["roadmap", "update", "alpha", "--title", " ", "--no-edit"],
    ));
    cases.push(case(
        "refuse-roadmap-update-missing",
        &["roadmap", "update", "nope", "--title", "Nope", "--no-edit"],
    ));
    // `roadmap list`.
    cases.extend(formats("roadmap-list", &["roadmap", "list"], ALL_FORMATS));
    cases.extend(formats(
        "roadmap-list-sort-priority",
        &["roadmap", "list", "--sort", "priority"],
        ALL_FORMATS,
    ));
    cases.extend(formats(
        "roadmap-list-priority",
        &["roadmap", "list", "--priority", "high"],
        ALL_FORMATS,
    ));
    cases.extend(formats(
        "roadmap-list-tag",
        &["roadmap", "list", "--tag", "core"],
        ALL_FORMATS,
    ));
    cases.extend(formats(
        "roadmap-list-archived",
        &["roadmap", "list", "--archived"],
        ALL_FORMATS,
    ));
    cases.push(case(
        "refuse-roadmap-list-archived-sort",
        &["roadmap", "list", "--archived", "--sort", "priority"],
    ));
    cases.extend(formats(
        "roadmap-list-empty",
        &["roadmap", "list", "--project", "empty"],
        ALL_FORMATS,
    ));
    // `roadmap depend`, `undepend`, `deps`.
    for format in ["human", "json"] {
        cases.push(steps(
            format!("roadmap-depend.{format}"),
            &[
                &[
                    "roadmap", "depend", "gamma", "--on", "alpha", "--format", format,
                ],
                &["roadmap", "deps"],
            ],
        ));
        cases.push(steps(
            format!("roadmap-undepend.{format}"),
            &[
                &[
                    "roadmap", "undepend", "beta", "--on", "alpha", "--format", format,
                ],
                &["roadmap", "deps"],
            ],
        ));
    }
    cases.push(case(
        "refuse-roadmap-depend-cycle",
        &["roadmap", "depend", "alpha", "--on", "beta"],
    ));
    cases.push(case(
        "refuse-roadmap-depend-missing",
        &["roadmap", "depend", "alpha", "--on", "nope"],
    ));
    cases.push(case("roadmap-deps", &["roadmap", "deps"]));
    cases.push(case(
        "refuse-roadmap-deps-json",
        &["roadmap", "deps", "--format", "json"],
    ));
    // `roadmap delete`.
    cases.push(case(
        "refuse-roadmap-delete-unforced",
        &["roadmap", "delete", "gamma"],
    ));
    for format in ["human", "json"] {
        cases.push(steps(
            format!("roadmap-delete.{format}"),
            &[
                &["roadmap", "delete", "gamma", "--force", "--format", format],
                &["roadmap", "list"],
                &["status"],
            ],
        ));
    }
    cases.push(case(
        "refuse-roadmap-delete-missing",
        &["roadmap", "delete", "nope", "--force"],
    ));
    // `roadmap split`.
    for format in ["human", "json"] {
        cases.push(steps(
            format!("roadmap-split-numbers.{format}"),
            &[
                &[
                    "roadmap",
                    "split",
                    "alpha",
                    "--phases",
                    "3",
                    "4",
                    "--into",
                    "delta",
                    "--title",
                    "Delta",
                    "--depends-on",
                    "--format",
                    format,
                ],
                &["phase", "list", "--roadmap", "alpha"],
                &["phase", "list", "--roadmap", "delta"],
                &["roadmap", "show", "delta", "--format", "json"],
                &["status"],
            ],
        ));
    }
    cases.push(steps(
        "roadmap-split-stems",
        &[
            &[
                "roadmap",
                "split",
                "alpha",
                "--phases",
                "phase-2-two",
                "phase-4-four",
                "--into",
                "delta",
                "--title",
                "Delta",
            ],
            &["phase", "list", "--roadmap", "alpha"],
            &["phase", "list", "--roadmap", "delta"],
            &["roadmap", "deps"],
        ],
    ));
    // References to a phase that stays behind survive a split; one to an
    // extracted phase is not rewritten.
    cases.push(Case {
        extra: REFERENCES,
        ..steps(
            "roadmap-split-keeps-references",
            &[
                &[
                    "roadmap", "split", "alpha", "--phases", "2", "--into", "delta", "--title",
                    "Delta",
                ],
                &["status"],
                &["link", "resolve", "rdm:phase/alpha/phase-3-three"],
                &["link", "resolve", "rdm:phase/delta/phase-2-two"],
                &["link", "resolve", "rdm:phase/alpha/phase-2-two"],
                &["link", "check"],
                &["review", "list", "--on", "phase/alpha/phase-3-three"],
                &["phase", "list", "--roadmap", "alpha"],
            ],
        )
    });
    cases.push(case(
        "refuse-roadmap-split-all",
        &[
            "roadmap", "split", "alpha", "--phases", "1", "2", "3", "4", "--into", "delta",
            "--title", "Delta",
        ],
    ));
    cases.push(case(
        "refuse-roadmap-split-duplicate",
        &[
            "roadmap", "split", "alpha", "--phases", "3", "--into", "beta", "--title", "Beta",
        ],
    ));
    // `roadmap archive`.
    cases.push(case(
        "refuse-roadmap-archive-incomplete",
        &["roadmap", "archive", "alpha"],
    ));
    for format in ["human", "json"] {
        cases.push(steps_in(
            format!("roadmap-archive-force.{format}"),
            &[
                (
                    Cwd::Outside,
                    &["roadmap", "archive", "alpha", "--force", "--format", format],
                ),
                (Cwd::Outside, &["status"]),
                (Cwd::Outside, &["roadmap", "list", "--archived"]),
                (Cwd::Outside, &["commit", "-m", "archive alpha"]),
                (Cwd::Git, &["show", "--name-status", "--format=%s", "HEAD"]),
            ],
        ));
    }
    cases.push(steps_in(
        "roadmap-archive-done",
        &[
            (Cwd::Outside, &["roadmap", "archive", "gamma"]),
            (Cwd::Outside, &["status"]),
            (Cwd::Outside, &["commit", "-m", "archive gamma"]),
            (Cwd::Git, &["show", "--name-status", "--format=%s", "HEAD"]),
            (Cwd::Outside, &["roadmap", "show", "gamma"]),
        ],
    ));
    cases.push(case(
        "refuse-roadmap-archive-missing",
        &["roadmap", "archive", "nope"],
    ));
    // `roadmap unarchive`.
    for format in ["human", "json"] {
        cases.push(steps(
            format!("roadmap-unarchive.{format}"),
            &[
                &["roadmap", "unarchive", "old", "--format", format],
                &["status"],
                &["roadmap", "list"],
                &["phase", "list", "--roadmap", "old"],
            ],
        ));
    }
    cases.push(steps(
        "refuse-roadmap-unarchive-active",
        &[
            &["roadmap", "archive", "gamma"],
            &[
                "roadmap",
                "create",
                "gamma",
                "--title",
                "Gamma again",
                "--no-edit",
            ],
            &["roadmap", "unarchive", "gamma"],
        ],
    ));
    cases.push(case(
        "refuse-roadmap-unarchive-missing",
        &["roadmap", "unarchive", "nope"],
    ));
    cases
}

#[allow(clippy::too_many_lines)]
fn phase_cases() -> Vec<Case> {
    let mut cases = Vec::new();
    // `phase create`.
    for format in ["human", "json"] {
        cases.push(steps(
            format!("phase-create.{format}"),
            &[
                &[
                    "phase",
                    "create",
                    "five",
                    "--title",
                    "Five",
                    "--roadmap",
                    "alpha",
                    "--tags",
                    "new",
                    "--difficulty",
                    "easy",
                    "--model",
                    "small",
                    "--body",
                    "The fifth phase.",
                    "--no-edit",
                    "--format",
                    format,
                ],
                &["phase", "list", "--roadmap", "alpha"],
                &["roadmap", "show", "alpha", "--format", "json", "--no-body"],
            ],
        ));
    }
    cases.push(steps(
        "phase-create-number",
        &[
            &[
                "phase",
                "create",
                "nine",
                "--title",
                "Nine",
                "--roadmap",
                "beta",
                "--number",
                "9",
                "--no-edit",
            ],
            &["phase", "list", "--roadmap", "beta"],
        ],
    ));
    cases.push(case(
        "refuse-phase-create-duplicate",
        &[
            "phase",
            "create",
            "one",
            "--title",
            "One again",
            "--roadmap",
            "alpha",
            "--number",
            "1",
            "--no-edit",
        ],
    ));
    // A new phase's file is its bare slug.
    cases.push(steps(
        "phase-create-file",
        &[
            &[
                "phase",
                "create",
                "five",
                "--title",
                "Five",
                "--roadmap",
                "alpha",
                "--no-edit",
            ],
            &["status"],
        ],
    ));
    for (name, slug) in [
        ("refuse-phase-create-reserved", "roadmap"),
        ("refuse-phase-create-nested", "a/b"),
        ("refuse-phase-create-legacy-shaped", "phase-2-bar"),
        ("refuse-phase-create-number", "7"),
    ] {
        cases.push(case(
            name,
            &[
                "phase",
                "create",
                slug,
                "--title",
                "X",
                "--roadmap",
                "alpha",
                "--no-edit",
            ],
        ));
    }
    cases.push(steps(
        "refuse-phase-create-duplicate-bare",
        &[
            &[
                "phase",
                "create",
                "five",
                "--title",
                "Five",
                "--roadmap",
                "alpha",
                "--no-edit",
            ],
            &[
                "phase",
                "create",
                "five",
                "--title",
                "Five",
                "--roadmap",
                "alpha",
                "--no-edit",
            ],
        ],
    ));
    cases.push(case(
        "refuse-phase-create-missing-roadmap",
        &[
            "phase",
            "create",
            "one",
            "--title",
            "One",
            "--roadmap",
            "nope",
            "--no-edit",
        ],
    ));
    // `phase list`.
    cases.extend(formats(
        "phase-list",
        &["phase", "list", "--roadmap", "alpha"],
        ALL_FORMATS,
    ));
    cases.extend(formats(
        "phase-list-active",
        &["phase", "list", "--roadmap", "alpha", "--active"],
        ALL_FORMATS,
    ));
    cases.push(case(
        "refuse-phase-list-missing",
        &["phase", "list", "--roadmap", "nope"],
    ));
    // `phase show`.
    for (name, id) in [
        ("phase-show-stem", "phase-2-two"),
        ("phase-show-number", "2"),
        ("phase-show-done", "1"),
        ("phase-show-estimated", "3"),
        ("phase-show-blocked", "4"),
    ] {
        cases.extend(formats(
            name,
            &["phase", "show", id, "--roadmap", "alpha"],
            &["human", "json", "markdown"],
        ));
    }
    cases.extend(formats(
        "phase-show-no-body",
        &["phase", "show", "2", "--roadmap", "alpha", "--no-body"],
        &["human", "json", "markdown"],
    ));
    for format in ["human", "json", "markdown"] {
        cases.push(steps(
            format!("phase-show-at.{format}"),
            &[
                &[
                    "phase",
                    "update",
                    "2",
                    "--roadmap",
                    "alpha",
                    "--body",
                    "A rewritten phase.",
                    "--no-edit",
                ],
                &[
                    "phase",
                    "show",
                    "2",
                    "--roadmap",
                    "alpha",
                    "--at",
                    "{fixture}",
                    "--format",
                    format,
                ],
                &[
                    "phase",
                    "show",
                    "2",
                    "--roadmap",
                    "alpha",
                    "--format",
                    format,
                ],
            ],
        ));
    }
    cases.push(case(
        "phase-show-numbered",
        &["phase", "show", "2", "--roadmap", "alpha", "--numbered"],
    ));
    cases.push(case(
        "refuse-phase-show-table",
        &[
            "phase",
            "show",
            "2",
            "--roadmap",
            "alpha",
            "--format",
            "table",
        ],
    ));
    cases.push(case(
        "refuse-phase-show-missing-number",
        &["phase", "show", "9", "--roadmap", "alpha"],
    ));
    cases.push(case(
        "refuse-phase-show-missing-stem",
        &["phase", "show", "phase-9-nine", "--roadmap", "alpha"],
    ));
    cases.push(case(
        "refuse-phase-show-missing-roadmap",
        &["phase", "show", "1", "--roadmap", "nope"],
    ));
    // A legacy identifier names a bare file, silently; never the reverse.
    let show_in_mixed = |id: &'static str| -> [&'static str; 6] {
        ["phase", "show", id, "--roadmap", "mixed", "--no-body"]
    };
    for (name, ids) in [
        (
            "phase-show-legacy-alias",
            &["bare", "phase-1-bare", "phase-9-bare", "3"][..],
        ),
        ("phase-show-legacy-stem", &["phase-1-legacy", "1"][..]),
        ("refuse-phase-show-bare-of-legacy", &["legacy"][..]),
    ] {
        let runs: Vec<[&str; 6]> = ids.iter().map(|id| show_in_mixed(id)).collect();
        let runs: Vec<&[&str]> = runs.iter().map(|run| &run[..]).collect();
        cases.push(Case {
            extra: MIXED,
            ..steps(name, &runs)
        });
    }
    cases.push(steps(
        "refuse-phase-show-reserved",
        &[
            &["phase", "show", "roadmap", "--roadmap", "alpha"],
            &["phase", "show", "phase-1-roadmap", "--roadmap", "alpha"],
        ],
    ));
    // `phase history`.
    for (name, id, roadmap) in [
        ("phase-history-stem", "phase-2-two", "alpha"),
        ("phase-history-number", "2", "alpha"),
        ("phase-history-archived-stem", "phase-2-second", "old"),
        ("phase-history-archived-number", "2", "old"),
    ] {
        cases.extend(formats(
            name,
            &["phase", "history", id, "--roadmap", roadmap],
            &["human", "json"],
        ));
    }
    cases.push(case(
        "refuse-phase-history-archived-unknown-number",
        &["phase", "history", "9", "--roadmap", "old"],
    ));
    cases.push(Case {
        extra: OLDMIX,
        ..steps(
            "phase-history-archived-legacy-alias",
            &[
                &["phase", "history", "phase-5-b", "--roadmap", "oldmix"],
                &["phase", "history", "2", "--roadmap", "oldmix"],
            ],
        )
    });
    for (name, id) in [
        ("phase-history-corrupt-number", "1"),
        ("phase-history-corrupt-stem", "phase-1-ok"),
    ] {
        cases.push(Case {
            extra: CORRUPT,
            ..case(name, &["phase", "history", id, "--roadmap", "corrupt"])
        });
    }
    cases.push(case(
        "refuse-phase-history-missing-roadmap",
        &["phase", "history", "1", "--roadmap", "nope"],
    ));
    // `phase update`: status transitions.
    for format in ["human", "json"] {
        cases.push(steps(
            format!("phase-update-in-progress.{format}"),
            &[
                &[
                    "phase",
                    "update",
                    "3",
                    "--roadmap",
                    "alpha",
                    "--status",
                    "in-progress",
                    "--no-edit",
                    "--format",
                    format,
                ],
                &[
                    "phase",
                    "show",
                    "3",
                    "--roadmap",
                    "alpha",
                    "--format",
                    "json",
                ],
            ],
        ));
    }
    cases.push(steps(
        "phase-update-done",
        &[
            &[
                "phase",
                "update",
                "2",
                "--roadmap",
                "alpha",
                "--status",
                "done",
                "--no-edit",
            ],
            &[
                "phase",
                "show",
                "2",
                "--roadmap",
                "alpha",
                "--format",
                "json",
            ],
            &["roadmap", "list"],
        ],
    ));
    cases.push(steps(
        "phase-update-done-commit",
        &[
            &[
                "phase",
                "update",
                "2",
                "--roadmap",
                "alpha",
                "--status",
                "done",
                "--commit",
                "c3c3c3c3",
                "--no-edit",
            ],
            &[
                "phase",
                "show",
                "2",
                "--roadmap",
                "alpha",
                "--format",
                "json",
            ],
        ],
    ));
    cases.push(steps(
        "phase-update-not-started",
        &[
            &[
                "phase",
                "update",
                "1",
                "--roadmap",
                "alpha",
                "--status",
                "not-started",
                "--no-edit",
            ],
            &[
                "phase",
                "show",
                "1",
                "--roadmap",
                "alpha",
                "--format",
                "json",
            ],
        ],
    ));
    cases.push(case(
        "refuse-phase-update-commit-without-terminal",
        &[
            "phase",
            "update",
            "2",
            "--roadmap",
            "alpha",
            "--commit",
            "c3c3c3c3",
            "--no-edit",
        ],
    ));
    cases.push(steps(
        "phase-update-blocked-reason",
        &[
            &[
                "phase",
                "update",
                "3",
                "--roadmap",
                "alpha",
                "--status",
                "blocked",
                "--reason",
                "needs a decision",
                "--no-edit",
            ],
            &["phase", "show", "3", "--roadmap", "alpha"],
            &[
                "phase",
                "update",
                "3",
                "--roadmap",
                "alpha",
                "--clear-reason",
                "--no-edit",
            ],
            &[
                "phase",
                "show",
                "3",
                "--roadmap",
                "alpha",
                "--format",
                "json",
            ],
        ],
    ));
    cases.push(steps(
        "phase-update-difficulty-model",
        &[
            &[
                "phase",
                "update",
                "2",
                "--roadmap",
                "alpha",
                "--difficulty",
                "hard",
                "--model",
                "frontier",
                "--no-edit",
            ],
            &["phase", "show", "2", "--roadmap", "alpha", "--no-body"],
            &[
                "phase",
                "update",
                "2",
                "--roadmap",
                "alpha",
                "--clear-difficulty",
                "--clear-model",
                "--no-edit",
            ],
            &[
                "phase",
                "show",
                "2",
                "--roadmap",
                "alpha",
                "--format",
                "json",
            ],
        ],
    ));
    cases.push(steps(
        "phase-update-estimate-snapshot",
        &[
            &[
                "phase",
                "update",
                "2",
                "--roadmap",
                "alpha",
                "--difficulty",
                "easy",
                "--expected-estimate-snapshot",
                "{snapshot}",
                "--body",
                "Estimated.",
                "--no-edit",
            ],
            &[
                "phase",
                "show",
                "2",
                "--roadmap",
                "alpha",
                "--format",
                "json",
            ],
        ],
    ));
    cases.push(case(
        "refuse-phase-update-estimate-snapshot-conflict",
        &[
            "phase",
            "update",
            "2",
            "--roadmap",
            "alpha",
            "--difficulty",
            "easy",
            "--expected-estimate-snapshot",
            "stale",
            "--no-edit",
        ],
    ));
    cases.push(case(
        "refuse-phase-update-estimate-snapshot-estimated",
        &[
            "phase",
            "update",
            "3",
            "--roadmap",
            "alpha",
            "--difficulty",
            "easy",
            "--expected-estimate-snapshot",
            "{snapshot}",
            "--no-edit",
        ],
    ));
    // `phase update`: fields.
    cases.push(steps(
        "phase-update-title-tags",
        &[
            &[
                "phase",
                "update",
                "2",
                "--roadmap",
                "alpha",
                "--title",
                "Two, renamed",
                "--tags",
                "one,two",
                "--no-edit",
            ],
            &["phase", "show", "2", "--roadmap", "alpha", "--no-body"],
        ],
    ));
    cases.push(steps(
        "phase-update-add-remove-tag",
        &[
            &[
                "phase",
                "update",
                "2",
                "--roadmap",
                "alpha",
                "--add-tag",
                "lexer",
                "--remove-tag",
                "parser",
                "--no-edit",
            ],
            &["phase", "show", "2", "--roadmap", "alpha", "--no-body"],
        ],
    ));
    cases.push(case(
        "refuse-phase-update-tags-conflict",
        &[
            "phase",
            "update",
            "2",
            "--roadmap",
            "alpha",
            "--tags",
            "one",
            "--add-tag",
            "two",
            "--no-edit",
        ],
    ));
    cases.push(case(
        "refuse-phase-update-clobber",
        &[
            "phase",
            "update",
            "2",
            "--roadmap",
            "alpha",
            "--body",
            "",
            "--no-edit",
        ],
    ));
    cases.push(steps(
        "phase-update-clear-body",
        &[
            &[
                "phase",
                "update",
                "2",
                "--roadmap",
                "alpha",
                "--clear-body",
                "--no-edit",
            ],
            &[
                "phase",
                "show",
                "2",
                "--roadmap",
                "alpha",
                "--format",
                "json",
            ],
        ],
    ));
    cases.push(case(
        "refuse-phase-update-empty-title",
        &[
            "phase",
            "update",
            "2",
            "--roadmap",
            "alpha",
            "--title",
            " ",
            "--no-edit",
        ],
    ));
    cases.push(case(
        "refuse-phase-update-missing",
        &[
            "phase",
            "update",
            "9",
            "--roadmap",
            "alpha",
            "--status",
            "done",
            "--no-edit",
        ],
    ));
    cases.push(case(
        "refuse-phase-update-override-without-reviewed",
        &[
            "phase",
            "update",
            "2",
            "--roadmap",
            "alpha",
            "--status",
            "done",
            "--override-gate",
            "because",
            "--no-edit",
        ],
    ));
    cases.push(steps_in(
        "refuse-phase-update-second-start-commit",
        &[
            (Cwd::Source, &["worktree", "add", "alpha"]),
            (
                Cwd::Source,
                &[
                    "phase",
                    "update",
                    "2",
                    "--roadmap",
                    "alpha",
                    "--start-commit",
                    "{source-head}",
                    "--no-edit",
                ],
            ),
            (
                Cwd::Outside,
                &[
                    "phase",
                    "show",
                    "2",
                    "--roadmap",
                    "alpha",
                    "--format",
                    "json",
                ],
            ),
            (
                Cwd::Source,
                &[
                    "phase",
                    "update",
                    "2",
                    "--roadmap",
                    "alpha",
                    "--start-commit",
                    "{source-head}",
                    "--no-edit",
                ],
            ),
        ],
    ));
    // `phase update --status needs-review`: the warning.
    cases.push(steps_in(
        "phase-update-needs-review-sibling",
        &[
            (
                Cwd::Outside,
                &[
                    "phase",
                    "update",
                    "1",
                    "--roadmap",
                    "alpha",
                    "--status",
                    "done",
                    "--commit",
                    "{source-head}",
                    "--no-edit",
                ],
            ),
            (
                Cwd::Source,
                &[
                    "phase",
                    "update",
                    "2",
                    "--roadmap",
                    "alpha",
                    "--status",
                    "needs-review",
                    "--no-edit",
                ],
            ),
            (
                Cwd::Outside,
                &[
                    "phase",
                    "show",
                    "2",
                    "--roadmap",
                    "alpha",
                    "--format",
                    "json",
                ],
            ),
        ],
    ));
    cases.push(steps_in(
        "phase-update-needs-review-default-branch",
        &[
            (
                Cwd::Source,
                &[
                    "phase",
                    "update",
                    "1",
                    "--roadmap",
                    "beta",
                    "--status",
                    "needs-review",
                    "--no-edit",
                ],
            ),
            (
                Cwd::Outside,
                &[
                    "phase",
                    "show",
                    "1",
                    "--roadmap",
                    "beta",
                    "--format",
                    "json",
                ],
            ),
        ],
    ));
    cases.push(steps_in(
        "phase-update-needs-review-unknown-sibling",
        &[
            (
                Cwd::Source,
                &[
                    "phase",
                    "update",
                    "2",
                    "--roadmap",
                    "alpha",
                    "--status",
                    "needs-review",
                    "--no-edit",
                ],
            ),
            (
                Cwd::Outside,
                &[
                    "phase",
                    "show",
                    "2",
                    "--roadmap",
                    "alpha",
                    "--format",
                    "json",
                ],
            ),
        ],
    ));
    cases.push(steps(
        "phase-update-needs-review-no-checkout",
        &[
            &[
                "phase",
                "update",
                "2",
                "--roadmap",
                "alpha",
                "--status",
                "needs-review",
                "--no-edit",
            ],
            &[
                "phase",
                "show",
                "2",
                "--roadmap",
                "alpha",
                "--format",
                "json",
            ],
        ],
    ));
    // `phase remove`.
    for format in ["human", "json"] {
        cases.push(steps(
            format!("phase-remove.{format}"),
            &[
                &[
                    "phase",
                    "remove",
                    "4",
                    "--roadmap",
                    "alpha",
                    "--format",
                    format,
                ],
                &["phase", "list", "--roadmap", "alpha"],
                &["roadmap", "show", "alpha", "--format", "json", "--no-body"],
            ],
        ));
    }
    cases.push(case(
        "refuse-phase-remove-missing",
        &["phase", "remove", "9", "--roadmap", "alpha"],
    ));
    // `phase renumber`: only `phase:` fields and the `phases` list change.
    for format in ["human", "json"] {
        cases.push(reorganized(
            &format!("phase-renumber-later.{format}"),
            &[
                "phase",
                "renumber",
                "1",
                "--to",
                "3",
                "--roadmap",
                "alpha",
                "--format",
                format,
            ],
            "alpha",
        ));
    }
    cases.push(reorganized(
        "phase-renumber-earlier",
        &[
            "phase",
            "renumber",
            "phase-4-four",
            "--to",
            "1",
            "--roadmap",
            "alpha",
        ],
        "alpha",
    ));
    cases.push(reorganized(
        "phase-renumber-order",
        &[
            "phase",
            "renumber",
            "--order",
            "4",
            "3",
            "2",
            "1",
            "--roadmap",
            "alpha",
        ],
        "alpha",
    ));
    // Every stem-spelled link and review target names the same phase
    // before and after.
    let mut keeps = resolve_reorg_links();
    keeps.push(vec![
        "phase",
        "renumber",
        "1",
        "--to",
        "4",
        "--roadmap",
        "alpha",
    ]);
    keeps.push(vec![
        "phase",
        "renumber",
        "bare",
        "--to",
        "1",
        "--roadmap",
        "mixed",
    ]);
    keeps.extend(resolve_reorg_links());
    keeps.push(vec!["link", "check"]);
    keeps.push(vec!["review", "list", "--on", "phase/alpha/phase-3-three"]);
    keeps.push(vec!["phase", "list", "--roadmap", "alpha"]);
    keeps.push(vec!["phase", "list", "--roadmap", "mixed"]);
    keeps.push(vec!["status"]);
    let keeps: Vec<&[&str]> = keeps.iter().map(Vec::as_slice).collect();
    cases.push(Case {
        extra: reorg_references(),
        ..steps("phase-renumber-keeps-references", &keeps)
    });
    for (name, order) in [
        ("refuse-phase-renumber-order-missing", &["1", "2", "3"][..]),
        (
            "refuse-phase-renumber-order-unknown",
            &["1", "2", "3", "4", "nope"][..],
        ),
        (
            "refuse-phase-renumber-order-duplicate",
            &["1", "2", "2", "3", "4"][..],
        ),
    ] {
        let mut run = vec!["phase", "renumber", "--order"];
        run.extend_from_slice(order);
        run.extend_from_slice(&["--roadmap", "alpha"]);
        cases.push(steps(name, &[&run, &["status"]]));
    }
    cases.push(steps(
        "refuse-phase-renumber-out-of-range",
        &[
            &["phase", "renumber", "2", "--to", "5", "--roadmap", "alpha"],
            &["status"],
        ],
    ));
    // `phase create --number` on an occupied number inserts there.
    let mut inserts = resolve_reorg_links();
    inserts.push(vec![
        "phase",
        "create",
        "mid",
        "--title",
        "Mid",
        "--number",
        "2",
        "--roadmap",
        "alpha",
        "--no-edit",
    ]);
    inserts.push(vec!["phase", "list", "--roadmap", "alpha"]);
    inserts.push(vec![
        "roadmap",
        "show",
        "alpha",
        "--format",
        "json",
        "--no-body",
    ]);
    inserts.extend(resolve_reorg_links());
    inserts.push(vec!["link", "check"]);
    inserts.push(vec!["review", "list", "--on", "phase/alpha/phase-2-two"]);
    inserts.push(vec!["status"]);
    let inserts: Vec<&[&str]> = inserts.iter().map(Vec::as_slice).collect();
    cases.push(Case {
        extra: reorg_references(),
        ..steps("phase-create-inserts", &inserts)
    });
    // `phase split`: phase 2 of five; reviews and links of the source stay
    // on it, and the new phase has none.
    for format in ["human", "json"] {
        let mut split: Vec<(Cwd, Vec<&str>)> = vec![
            (
                Cwd::Outside,
                vec![
                    "phase",
                    "create",
                    "five",
                    "--title",
                    "Five",
                    "--roadmap",
                    "alpha",
                    "--no-edit",
                ],
            ),
            (Cwd::Outside, vec!["commit", "-m", "five"]),
        ];
        split.extend(resolve_reorg_links().into_iter().map(|s| (Cwd::Outside, s)));
        split.push((
            Cwd::Outside,
            vec![
                "phase",
                "split",
                "2",
                "--slug",
                "two-b",
                "--title",
                "Two B",
                "--body",
                "Second half.",
                "--no-edit",
                "--roadmap",
                "alpha",
                "--format",
                format,
            ],
        ));
        split.push((Cwd::Outside, vec!["phase", "list", "--roadmap", "alpha"]));
        split.push((
            Cwd::Outside,
            vec!["phase", "show", "two-b", "--roadmap", "alpha"],
        ));
        split.extend(resolve_reorg_links().into_iter().map(|s| (Cwd::Outside, s)));
        split.push((
            Cwd::Outside,
            vec!["review", "list", "--on", "phase/alpha/phase-2-two"],
        ));
        split.push((
            Cwd::Outside,
            vec!["review", "list", "--on", "phase/alpha/two-b"],
        ));
        split.push((Cwd::Outside, vec!["link", "check"]));
        split.push((Cwd::Outside, vec!["status"]));
        split.push((Cwd::Outside, vec!["commit", "-m", "split"]));
        split.push((
            Cwd::Git,
            vec!["show", "--name-status", "--format=%s", "HEAD"],
        ));
        let split: Vec<(Cwd, &[&str])> = split.iter().map(|(c, s)| (*c, s.as_slice())).collect();
        cases.push(Case {
            extra: reorg_references(),
            ..steps_in(format!("phase-split.{format}"), &split)
        });
    }
    cases.push(steps(
        "phase-split-before",
        &[
            &[
                "phase",
                "split",
                "2",
                "--slug",
                "two-a",
                "--title",
                "Two A",
                "--body",
                "First half.",
                "--source-body",
                "Second half.",
                "--before",
                "--no-edit",
                "--roadmap",
                "alpha",
            ],
            &["phase", "list", "--roadmap", "alpha"],
            &["phase", "show", "two-a", "--roadmap", "alpha"],
            &["phase", "show", "phase-2-two", "--roadmap", "alpha"],
            &["status"],
        ],
    ));
    for (name, stem, slug, source_body) in [
        ("refuse-phase-split-done", "1", "one-b", None),
        (
            "refuse-phase-split-source-body-clobber",
            "2",
            "two-b",
            Some(""),
        ),
        ("refuse-phase-split-reserved-slug", "2", "roadmap", None),
    ] {
        let mut run = vec![
            "phase", "split", stem, "--slug", slug, "--title", "X", "--body", "Y",
        ];
        if let Some(source_body) = source_body {
            run.extend_from_slice(&["--source-body", source_body]);
        }
        run.extend_from_slice(&["--no-edit", "--roadmap", "alpha"]);
        cases.push(steps(name, &[&run, &["status"]]));
    }
    cases
}

fn other_cases() -> Vec<Case> {
    let mut cases = Vec::new();
    // `rdm next`.
    for (name, roadmap) in [
        ("next-phase", "alpha"),
        ("next-blocked", "beta"),
        ("next-none", "gamma"),
    ] {
        cases.extend(formats(
            name,
            &["next", "--roadmap", roadmap],
            &["human", "json", "markdown"],
        ));
    }
    cases.push(case(
        "refuse-next-table",
        &["next", "--roadmap", "alpha", "--format", "table"],
    ));
    cases.push(case("refuse-next-missing", &["next", "--roadmap", "nope"]));
    // `rdm list`.
    cases.extend(formats("list", &["list"], ALL_FORMATS));
    cases.extend(formats("list-all", &["list", "--all"], ALL_FORMATS));
    cases.extend(formats("list-tag", &["list", "--tag", "core"], ALL_FORMATS));
    // `rdm tree`.
    cases.extend(formats("tree", &["tree"], &["human", "json", "markdown"]));
    cases.extend(formats(
        "tree-active",
        &["tree", "--active"],
        &["human", "json", "markdown"],
    ));
    cases
}

fn cases() -> Vec<Case> {
    let mut cases = roadmap_cases();
    cases.extend(phase_cases());
    cases.extend(other_cases());
    cases
}

fn expected_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("rdm-cli has a parent directory")
        .join("tests/fixtures/roadmap-render/expected")
}

/// `git` in `dir`, with a fixed identity and dates and no user or system
/// config.
fn git_output(dir: &Path, args: &[&str]) -> std::process::Output {
    StdCommand::new("git")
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
        .expect("run git")
}

/// [`git_output`], which must succeed; its stdout.
fn git(dir: &Path, args: &[&str]) -> String {
    let out = git_output(dir, args);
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
        .env("GIT_AUTHOR_NAME", "Fixture")
        .env("GIT_AUTHOR_EMAIL", "fixture@example.com")
        .env("GIT_COMMITTER_NAME", "Fixture")
        .env("GIT_COMMITTER_EMAIL", "fixture@example.com")
        .env("TZ", "UTC")
        .env("RDM_REVIEW_AUTHOR", "tester")
        .env("RDM_SESSION", "cli-roadmap-render-test")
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

/// What [`normalize`] replaces.
struct Redact<'a> {
    root: &'a Path,
    source: &'a Path,
    fixture: &'a str,
    source_head: &'a str,
    snapshot: &'a str,
    today: &'a str,
}

/// Replaces the temporary root and source checkout, the fixture and source
/// commits, the estimate snapshot, a timestamp stamped today with `<now>`,
/// and today's date with their placeholders.
fn normalize(text: &str, redact: &Redact<'_>) -> String {
    let mut text = text.to_string();
    for path in forms(redact.root) {
        text = text.replace(&path, "<root>");
    }
    for path in forms(redact.source) {
        text = text.replace(&path, "<source>");
    }
    let today = redact.today;
    let now = regex::Regex::new(&format!(r"{today}T\d{{2}}:\d{{2}}:\d{{2}}(\.\d+)?Z"))
        .expect("a valid timestamp pattern");
    let text = now.replace_all(&text, "<now>");
    let text = text.replace(redact.snapshot, "<snapshot>");
    // A write's estimate snapshot digests a date it stamps.
    let digest = regex::Regex::new(r"\b[0-9a-f]{64}\b").expect("a valid digest pattern");
    let text = digest.replace_all(&text, "<digest>");
    let commit = regex::Regex::new(r"(?m)^  commit: [0-9a-f]+$").expect("a valid commit pattern");
    commit
        .replace_all(&text, "  commit: <commit>")
        .replace(redact.fixture, "<fixture>")
        .replace(&redact.fixture[..7], "<fixture>")
        .replace(redact.source_head, "<source-head>")
        .replace(&redact.source_head[..7], "<source-head>")
        .replace(today, "<today>")
}

/// Phase 2 of `alpha`'s estimate snapshot, as `phase show --format json`
/// prints it.
fn snapshot(root: &Path, config: &Path, state: &Path, cwd: &Path) -> String {
    let out = rdm(root, config, state)
        .args([
            "phase",
            "show",
            "2",
            "--roadmap",
            "alpha",
            "--format",
            "json",
            "--project",
            "test",
        ])
        .current_dir(cwd)
        .output()
        .expect("run rdm phase show");
    let json: serde_json::Value =
        serde_json::from_slice(&out.stdout).expect("phase show prints JSON");
    json["estimate_snapshot"]
        .as_str()
        .expect("phase show prints an estimate snapshot")
        .to_string()
}

/// The goldens, captured from the binary over the hand-written plan repo.
#[allow(clippy::too_many_lines)]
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
        let projects = root.path().join("projects");
        for (path, text) in FILES.iter().chain(case.extra) {
            let path = projects.join(path);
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
        let snapshot = snapshot(root.path(), config.path(), state.path(), outside.path());

        let mut text = String::new();
        for (cwd, step) in &case.steps {
            let args: Vec<String> = step
                .iter()
                .map(|arg| {
                    arg.replace("{fixture}", &fixture)
                        .replace("{source-head}", &source_head)
                        .replace("{snapshot}", &snapshot)
                })
                .collect();
            let (shown, out) = if *cwd == Cwd::Git {
                let args: Vec<&str> = args.iter().map(String::as_str).collect();
                (
                    format!("$ git {}", args.join(" ")),
                    git_output(root.path(), &args),
                )
            } else {
                let mut cmd = rdm(root.path(), config.path(), state.path());
                cmd.args(&args);
                let shown = if args.iter().any(|arg| arg == "--project")
                    || PROJECTLESS.contains(&args[0].as_str())
                {
                    args.join(" ")
                } else {
                    cmd.args(["--project", "test"]);
                    format!("{} --project test", args.join(" "))
                };
                let (dir, place) = match cwd {
                    Cwd::Source => (source.as_path(), "(in <source>) "),
                    _ => (outside.path(), ""),
                };
                (
                    format!("{place}$ rdm {shown}"),
                    cmd.current_dir(dir).output().expect("run rdm"),
                )
            };
            let status = out
                .status
                .code()
                .map_or_else(|| "signal".to_string(), |code| code.to_string());
            text.push_str(&format!(
                "{shown}\nstatus: {status}\n--- stdout\n{}--- stderr\n{}",
                String::from_utf8(out.stdout).expect("stdout is UTF-8"),
                String::from_utf8(out.stderr).expect("stderr is UTF-8"),
            ));
        }
        let text = normalize(
            &text,
            &Redact {
                root: root.path(),
                source: &source,
                fixture: &fixture,
                source_head: &source_head,
                snapshot: &snapshot,
                today: &today,
            },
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
            "rdm roadmap/phase output drifted from {}.\n--- captured ---\n{captured}\n--- committed ---\n{committed}\nIf the change is intentional, re-bless with:\n  {BLESS}\nand review `git diff tests/fixtures/roadmap-render/expected/`.",
            path.display()
        );
    }
}

/// Rewrites the goldens from the binary. Run deliberately (see [`BLESS`]),
/// then review the diff.
#[test]
#[ignore = "writes tests/fixtures/roadmap-render/expected/; run deliberately to re-bless"]
fn bless_roadmap_render_goldens() {
    let dir = expected_dir();
    if dir.is_dir() {
        fs::remove_dir_all(&dir).expect("clear expected dir");
    }
    fs::create_dir_all(&dir).expect("create expected dir");
    for (name, text) in capture() {
        fs::write(dir.join(name), text).expect("write golden");
    }
}
