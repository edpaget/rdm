//! Every `rdm roadmap` and `rdm phase` command, `rdm project list`, `show`
//! and `create`, `rdm next`, `rdm list`, `rdm backlog report` and the roadmap
//! side of `rdm tree`.
//!
//! The plan items are hand-written files with fixed dates, committed to the
//! plan repo with a fixed identity and fixed dates, so `--at` has a revision
//! to read. A case may add files of its own before that commit. A step may
//! run inside a source checkout, a git repository on a `feature` branch cut
//! from `main` with no commit of its own, for the needs-review warning and
//! `--start-commit`, and a step may run `git` in the plan repo.

use crate::harness::{
    ALL_FORMATS, Case, Files, Masks, Step, Suite, World, case, formats, formats_of, git,
    in_project, rdm, steps,
};

const SUITE: Suite = Suite {
    name: "roadmap",
    env: &[("RDM_REVIEW_AUTHOR", "tester")],
    template,
    masks,
};

/// The committed plan repo, holding [`FILES`] and the case's own, and the
/// source checkout. `{snapshot}` is phase 2 of `alpha`'s estimate snapshot.
fn template(world: &mut World, files: Files<'_>) {
    world.rdm(&["init"]);
    world.write_plan("projects", FILES);
    world.write_plan("projects", files);
    world.commit_plan();
    world.source_checkout();
    let shown = world.rdm(&[
        "phase",
        "show",
        "2",
        "--roadmap",
        "alpha",
        "--format",
        "json",
        "--project",
        "test",
    ]);
    let shown: serde_json::Value =
        serde_json::from_slice(&shown.stdout).expect("phase show prints JSON");
    let snapshot = shown["estimate_snapshot"].as_str();
    let snapshot = snapshot.expect("phase show prints an estimate snapshot");
    world.set("snapshot", snapshot.to_string());
}

fn masks(world: &World) -> Masks {
    world
        .mask_paths(&[("{plan}", "<root>"), ("{repo}", "<source>")])
        .dates(&world.today)
        .text(world.value("snapshot"), "<snapshot>")
        // A write's estimate snapshot digests a date it stamps.
        .pattern(r"\b[0-9a-f]{64}\b", "<digest>")
        .pattern(r"(?m)^  commit: [0-9a-f]+$", "  commit: <commit>")
        .commit(world.value("fixture"), "<fixture>")
        .commit(world.value("source-head"), "<source-head>")
}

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

/// One phase in each status, under `every`; only the cases that count or
/// filter by status write it, relative to `projects/`.
const EVERY_STATUS: &[(&str, &str)] = &[
    (
        "test/roadmaps/every/roadmap.md",
        "---
project: test
roadmap: every
title: Every status
phases:
- rdm:phase/every/a-not-started
- rdm:phase/every/b-in-progress
- rdm:phase/every/c-needs-review
- rdm:phase/every/d-reviewed
- rdm:phase/every/e-done
- rdm:phase/every/f-blocked
- rdm:phase/every/g-wont-fix
---

One phase in each status.
",
    ),
    (
        "test/roadmaps/every/a-not-started.md",
        "---\nphase: 1\ntitle: A\nstatus: not-started\n---\n",
    ),
    (
        "test/roadmaps/every/b-in-progress.md",
        "---\nphase: 2\ntitle: B\nstatus: in-progress\n---\n",
    ),
    (
        "test/roadmaps/every/c-needs-review.md",
        "---\nphase: 3\ntitle: C\nstatus: needs-review\n---\n",
    ),
    (
        "test/roadmaps/every/d-reviewed.md",
        "---\nphase: 4\ntitle: D\nstatus: reviewed\n---\n",
    ),
    (
        "test/roadmaps/every/e-done.md",
        "---\nphase: 5\ntitle: E\nstatus: done\ncompleted: 2026-01-04\n---\n",
    ),
    (
        "test/roadmaps/every/f-blocked.md",
        "---\nphase: 6\ntitle: F\nstatus: blocked\n---\n",
    ),
    (
        "test/roadmaps/every/g-wont-fix.md",
        "---\nphase: 7\ntitle: G\nstatus: wont-fix\n---\n",
    ),
];

/// The roadmap `delta`, whose first phase is parked.
const PARKED: &[(&str, &str)] = &[
    (
        "test/roadmaps/delta/roadmap.md",
        "---
project: test
roadmap: delta
title: Delta
phases:
- rdm:phase/delta/one
- rdm:phase/delta/two
---
",
    ),
    (
        "test/roadmaps/delta/one.md",
        "---
phase: 1
title: One
status: blocked
blocked_reason: '[code] two tests fail'
---
",
    ),
    (
        "test/roadmaps/delta/two.md",
        "---
phase: 2
title: Two
status: not-started
---
",
    ),
];

/// A critical roadmap last by slug, with tags `core` and `cleanup`, and an
/// archived one tagged `core`, relative to `projects/`; only the cases that
/// sort or filter by them write them.
const TAGGED: &[(&str, &str)] = &[
    (
        "test/roadmaps/zeta/roadmap.md",
        "---
project: test
roadmap: zeta
title: Zeta
phases: []
priority: critical
tags:
- core
- cleanup
---

The zeta roadmap.
",
    ),
    (
        "test/archive/roadmaps/older/roadmap.md",
        "---
project: test
roadmap: older
title: Older
phases: []
tags:
- core
---

An archived, tagged roadmap.
",
    ),
];

/// A roadmap with neither body nor phases, holding nothing but its title,
/// and one holding a phase with no body, relative to `projects/`.
const BARE: &[(&str, &str)] = &[
    (
        "test/roadmaps/bare/roadmap.md",
        "---\nproject: test\nroadmap: bare\ntitle: Bare\nphases: []\n---\n",
    ),
    (
        "test/roadmaps/hollow/roadmap.md",
        "---\nproject: test\nroadmap: hollow\ntitle: Hollow\nphases:\n- rdm:phase/hollow/core\n---\n",
    ),
    (
        "test/roadmaps/hollow/core.md",
        "---\nphase: 1\ntitle: Core\nstatus: not-started\n---\n",
    ),
];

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

/// `git show` of the plan repo's last commit: its subject and changed paths.
fn show_commit() -> Step {
    git("{plan}", &["show", "--name-status", "--format=%s", "HEAD"]).into()
}

#[test]
fn roadmap_create() {
    let mut cases = Vec::new();
    for format in ["human", "json"] {
        cases.push(steps(
            &format!("roadmap-create.{format}"),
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
    cases.extend([
        case(
            "refuse-roadmap-create-reserved",
            &["roadmap", "create", "task", "--title", "Task", "--no-edit"],
        ),
        case(
            "refuse-roadmap-create-duplicate",
            &[
                "roadmap",
                "create",
                "alpha",
                "--title",
                "Again",
                "--no-edit",
            ],
        ),
        case(
            "refuse-roadmap-create-unknown-project",
            &[
                "roadmap",
                "create",
                "delta",
                "--no-edit",
                "--project",
                "nope",
            ],
        ),
        steps(
            "refuse-roadmap-create-plan-and-src",
            &[
                &["roadmap", "create", "plan", "--no-edit"],
                &["roadmap", "create", "src", "--no-edit"],
            ],
        ),
    ]);
    SUITE.check(&cases);
}

#[test]
fn roadmap_show() {
    let mut cases = Vec::new();
    for slug in ["alpha", "beta", "gamma"] {
        cases.extend(formats(
            &format!("roadmap-show-{slug}"),
            &["roadmap", "show", slug],
            &["human", "json", "markdown"],
        ));
    }
    SUITE.check(&cases);
}

#[test]
fn roadmap_show_options() {
    let mut cases = formats(
        "roadmap-show-no-body",
        &["roadmap", "show", "alpha", "--no-body"],
        &["human", "json", "markdown"],
    );
    cases.extend([
        case(
            "roadmap-show-numbered",
            &["roadmap", "show", "alpha", "--numbered"],
        ),
        case(
            "refuse-roadmap-show-table",
            &["roadmap", "show", "alpha", "--format", "table"],
        ),
        case("refuse-roadmap-show-missing", &["roadmap", "show", "nope"]),
    ]);
    SUITE.check(&cases);
}

/// `show`, a `roadmap show` or `phase show`, with `--numbered`: before and
/// after the body `update` writes, and with what it refuses.
fn check_numbered(kind: &str, show: &[&str], update: &[&str]) {
    let numbered = |extra: &[&str]| outside(&[show, &["--numbered"], extra].concat());
    SUITE.check(&[
        Case::new(
            &format!("{kind}-show-numbered-at"),
            vec![
                outside(update),
                numbered(&[]),
                numbered(&["--at", "{fixture}"]),
            ],
        ),
        Case::new(
            &format!("refuse-{kind}-show-numbered"),
            vec![
                numbered(&["--format", "json"]),
                numbered(&["--format", "table"]),
                numbered(&["--no-body"]),
            ],
        ),
    ]);
}

#[test]
fn roadmap_show_numbered() {
    check_numbered(
        "roadmap",
        &["roadmap", "show", "alpha"],
        &[
            "roadmap",
            "update",
            "alpha",
            "--body",
            "A rewritten roadmap.",
            "--no-edit",
        ],
    );
}

#[test]
fn roadmap_show_at() {
    let mut cases = Vec::new();
    for format in ["human", "json", "markdown"] {
        cases.push(steps(
            &format!("roadmap-show-at.{format}"),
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
    SUITE.check(&cases);
}

#[test]
fn roadmap_update_fields() {
    let mut cases = Vec::new();
    for format in ["human", "json"] {
        cases.push(steps(
            &format!("roadmap-update-title-priority.{format}"),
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
    cases.extend([
        steps(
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
        ),
        steps(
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
        ),
        steps(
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
        ),
    ]);
    SUITE.check(&cases);
}

#[test]
fn roadmap_update_body_and_refusals() {
    SUITE.check(&[
        case(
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
        ),
        case(
            "refuse-roadmap-update-clobber",
            &["roadmap", "update", "alpha", "--body", "", "--no-edit"],
        ),
        steps(
            "roadmap-update-clear-body",
            &[
                &["roadmap", "update", "alpha", "--clear-body", "--no-edit"],
                &["roadmap", "show", "alpha", "--format", "json"],
            ],
        ),
        case(
            "refuse-roadmap-update-empty-title",
            &["roadmap", "update", "alpha", "--title", " ", "--no-edit"],
        ),
        case(
            "refuse-roadmap-update-missing",
            &["roadmap", "update", "nope", "--title", "Nope", "--no-edit"],
        ),
        case(
            "refuse-roadmap-update-clear-body-conflict",
            &[
                "roadmap",
                "update",
                "alpha",
                "--body",
                "x",
                "--clear-body",
                "--no-edit",
            ],
        ),
        case(
            "roadmap-update-empty-body-when-empty",
            &["roadmap", "update", "bare", "--body", "", "--no-edit"],
        )
        .files(BARE),
    ]);
}

#[test]
fn roadmap_list() {
    let mut cases = formats("roadmap-list", &["roadmap", "list"], ALL_FORMATS);
    cases.extend(formats(
        "roadmap-list-sort-priority",
        &["roadmap", "list", "--sort", "priority"],
        ALL_FORMATS,
    ));
    cases.push(
        case(
            "roadmap-list-sort-priority-order",
            &["roadmap", "list", "--sort", "priority"],
        )
        .files(TAGGED),
    );
    SUITE.check(&cases);
}

#[test]
fn roadmap_list_filters() {
    let mut cases = formats(
        "roadmap-list-priority",
        &["roadmap", "list", "--priority", "high"],
        ALL_FORMATS,
    );
    cases.extend(formats(
        "roadmap-list-tag",
        &["roadmap", "list", "--tag", "core"],
        ALL_FORMATS,
    ));
    cases.extend([
        case(
            "roadmap-list-two-tags",
            &["roadmap", "list", "--tag", "core", "--tag", "cleanup"],
        )
        .files(TAGGED),
        case(
            "roadmap-list-tag-none",
            &["roadmap", "list", "--tag", "nope"],
        ),
    ]);
    SUITE.check(&cases);
}

#[test]
fn roadmap_list_archived_and_empty() {
    let mut cases = formats(
        "roadmap-list-archived",
        &["roadmap", "list", "--archived"],
        ALL_FORMATS,
    );
    cases.push(case(
        "refuse-roadmap-list-archived-sort",
        &["roadmap", "list", "--archived", "--sort", "priority"],
    ));
    cases.extend(formats(
        "roadmap-list-empty",
        &["roadmap", "list", "--project", "empty"],
        ALL_FORMATS,
    ));
    cases.push(
        case(
            "roadmap-list-archived-tag",
            &["roadmap", "list", "--archived", "--tag", "core"],
        )
        .files(TAGGED),
    );
    SUITE.check(&cases);
}

#[test]
fn roadmap_depend() {
    let mut cases = Vec::new();
    for format in ["human", "json"] {
        cases.push(steps(
            &format!("roadmap-depend.{format}"),
            &[
                &[
                    "roadmap", "depend", "gamma", "--on", "alpha", "--format", format,
                ],
                &["roadmap", "deps"],
            ],
        ));
        cases.push(steps(
            &format!("roadmap-undepend.{format}"),
            &[
                &[
                    "roadmap", "undepend", "beta", "--on", "alpha", "--format", format,
                ],
                &["roadmap", "deps"],
            ],
        ));
    }
    SUITE.check(&cases);
}

#[test]
fn roadmap_deps() {
    SUITE.check(&[
        case(
            "refuse-roadmap-depend-cycle",
            &["roadmap", "depend", "alpha", "--on", "beta"],
        ),
        case(
            "refuse-roadmap-depend-missing",
            &["roadmap", "depend", "alpha", "--on", "nope"],
        ),
        case("roadmap-deps", &["roadmap", "deps"]),
        case(
            "refuse-roadmap-deps-json",
            &["roadmap", "deps", "--format", "json"],
        ),
        case(
            "roadmap-deps-empty",
            &["roadmap", "deps", "--project", "empty"],
        ),
    ]);
}

#[test]
fn roadmap_delete() {
    let mut cases = vec![case(
        "refuse-roadmap-delete-unforced",
        &["roadmap", "delete", "gamma"],
    )];
    for format in ["human", "json"] {
        cases.push(steps(
            &format!("roadmap-delete.{format}"),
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
    SUITE.check(&cases);
}

#[test]
fn roadmap_split() {
    let mut cases = Vec::new();
    for format in ["human", "json"] {
        cases.push(steps(
            &format!("roadmap-split-numbers.{format}"),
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
    SUITE.check(&cases);
}

#[test]
fn roadmap_split_by_stem() {
    SUITE.check(&[
        steps(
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
        ),
        case(
            "refuse-roadmap-split-all",
            &[
                "roadmap", "split", "alpha", "--phases", "1", "2", "3", "4", "--into", "delta",
                "--title", "Delta",
            ],
        ),
        case(
            "refuse-roadmap-split-duplicate",
            &[
                "roadmap", "split", "alpha", "--phases", "3", "--into", "beta", "--title", "Beta",
            ],
        ),
    ]);
}

/// References to a phase that stays behind survive a split; one to an
/// extracted phase is not rewritten.
#[test]
fn roadmap_split_keeps_references() {
    SUITE.check(&[steps(
        "roadmap-split-keeps-references",
        &[
            &[
                "roadmap", "split", "alpha", "--phases", "2", "--into", "delta", "--title", "Delta",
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
    .files(REFERENCES)]);
}

#[test]
fn roadmap_archive_incomplete() {
    let mut cases = vec![case(
        "refuse-roadmap-archive-incomplete",
        &["roadmap", "archive", "alpha"],
    )];
    for format in ["human", "json"] {
        cases.push(Case::new(
            &format!("roadmap-archive-force.{format}"),
            vec![
                outside(&["roadmap", "archive", "alpha", "--force", "--format", format]),
                outside(&["status"]),
                outside(&["roadmap", "list", "--archived"]),
                outside(&["commit", "-m", "archive alpha"]),
                show_commit(),
            ],
        ));
    }
    SUITE.check(&cases);
}

#[test]
fn roadmap_archive_done() {
    SUITE.check(&[
        Case::new(
            "roadmap-archive-done",
            vec![
                outside(&["roadmap", "archive", "gamma"]),
                outside(&["status"]),
                outside(&["commit", "-m", "archive gamma"]),
                show_commit(),
                outside(&["roadmap", "show", "gamma"]),
            ],
        ),
        case(
            "refuse-roadmap-archive-missing",
            &["roadmap", "archive", "nope"],
        ),
    ]);
}

#[test]
fn roadmap_unarchive() {
    let mut cases = Vec::new();
    for format in ["human", "json"] {
        cases.push(steps(
            &format!("roadmap-unarchive.{format}"),
            &[
                &["roadmap", "unarchive", "old", "--format", format],
                &["status"],
                &["roadmap", "list"],
                &["phase", "list", "--roadmap", "old"],
            ],
        ));
    }
    SUITE.check(&cases);
}

#[test]
fn refuse_roadmap_unarchive() {
    SUITE.check(&[
        steps(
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
        ),
        case(
            "refuse-roadmap-unarchive-missing",
            &["roadmap", "unarchive", "nope"],
        ),
    ]);
}

#[test]
fn phase_create() {
    let mut cases = Vec::new();
    for format in ["human", "json"] {
        cases.push(steps(
            &format!("phase-create.{format}"),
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
    cases.extend([
        steps(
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
        ),
        case(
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
        ),
    ]);
    SUITE.check(&cases);
}

/// A new phase's file is its bare slug.
#[test]
fn phase_create_slug() {
    let mut cases = vec![steps(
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
    )];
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
    cases.extend([
        steps(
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
        ),
        case(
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
        ),
    ]);
    SUITE.check(&cases);
}

#[test]
fn phase_list() {
    let mut cases = formats(
        "phase-list",
        &["phase", "list", "--roadmap", "alpha"],
        ALL_FORMATS,
    );
    cases.extend(formats(
        "phase-list-active",
        &["phase", "list", "--roadmap", "alpha", "--active"],
        ALL_FORMATS,
    ));
    cases.push(case(
        "refuse-phase-list-missing",
        &["phase", "list", "--roadmap", "nope"],
    ));
    cases.push(case("phase-list-empty", &["phase", "list", "--roadmap", "bare"]).files(BARE));
    SUITE.check(&cases);
}

/// `phase show` of phases of `alpha` in every format, by snapshot stem.
fn show_each(phases: &[(&str, &str)]) -> Vec<Case> {
    let mut cases = Vec::new();
    for (name, id) in phases {
        cases.extend(formats(
            name,
            &["phase", "show", id, "--roadmap", "alpha"],
            &["human", "json", "markdown"],
        ));
    }
    cases
}

#[test]
fn phase_show() {
    SUITE.check(&show_each(&[
        ("phase-show-stem", "phase-2-two"),
        ("phase-show-number", "2"),
    ]));
}

#[test]
fn phase_show_done_estimated_and_blocked() {
    SUITE.check(&show_each(&[
        ("phase-show-done", "1"),
        ("phase-show-estimated", "3"),
        ("phase-show-blocked", "4"),
    ]));
}

#[test]
fn phase_show_options() {
    let mut cases = formats(
        "phase-show-no-body",
        &["phase", "show", "2", "--roadmap", "alpha", "--no-body"],
        &["human", "json", "markdown"],
    );
    cases.extend([
        case(
            "phase-show-numbered",
            &["phase", "show", "2", "--roadmap", "alpha", "--numbered"],
        ),
        case(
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
        ),
        case(
            "refuse-phase-show-missing-number",
            &["phase", "show", "9", "--roadmap", "alpha"],
        ),
        case(
            "refuse-phase-show-missing-stem",
            &["phase", "show", "phase-9-nine", "--roadmap", "alpha"],
        ),
        case(
            "refuse-phase-show-missing-roadmap",
            &["phase", "show", "1", "--roadmap", "nope"],
        ),
        steps(
            "refuse-phase-show-reserved",
            &[
                &["phase", "show", "roadmap", "--roadmap", "alpha"],
                &["phase", "show", "phase-1-roadmap", "--roadmap", "alpha"],
            ],
        ),
    ]);
    SUITE.check(&cases);
}

#[test]
fn phase_show_numbered() {
    check_numbered(
        "phase",
        &["phase", "show", "2", "--roadmap", "alpha"],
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
    );
}

#[test]
fn phase_show_at() {
    let mut cases = Vec::new();
    for format in ["human", "json", "markdown"] {
        cases.push(steps(
            &format!("phase-show-at.{format}"),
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
    SUITE.check(&cases);
}

/// A legacy identifier names a bare file, silently; never the reverse.
#[test]
fn phase_show_legacy_identifier() {
    let show = |id| ["phase", "show", id, "--roadmap", "mixed", "--no-body"];
    SUITE.check(&[
        steps(
            "phase-show-legacy-alias",
            &[
                &show("bare"),
                &show("phase-1-bare"),
                &show("phase-9-bare"),
                &show("3"),
            ],
        )
        .files(MIXED),
        steps(
            "phase-show-legacy-stem",
            &[&show("phase-1-legacy"), &show("1")],
        )
        .files(MIXED),
        case("refuse-phase-show-bare-of-legacy", &show("legacy")).files(MIXED),
    ]);
}

#[test]
fn phase_history() {
    let mut cases = Vec::new();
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
    SUITE.check(&cases);
}

#[test]
fn phase_history_archived_and_corrupt() {
    let mut cases = vec![
        case(
            "refuse-phase-history-archived-unknown-number",
            &["phase", "history", "9", "--roadmap", "old"],
        ),
        steps(
            "phase-history-archived-legacy-alias",
            &[
                &["phase", "history", "phase-5-b", "--roadmap", "oldmix"],
                &["phase", "history", "2", "--roadmap", "oldmix"],
            ],
        )
        .files(OLDMIX),
    ];
    for (name, id) in [
        ("phase-history-corrupt-number", "1"),
        ("phase-history-corrupt-stem", "phase-1-ok"),
    ] {
        cases.push(case(name, &["phase", "history", id, "--roadmap", "corrupt"]).files(CORRUPT));
    }
    cases.push(case(
        "refuse-phase-history-missing-roadmap",
        &["phase", "history", "1", "--roadmap", "nope"],
    ));
    SUITE.check(&cases);
}

#[test]
fn phase_update_in_progress_and_done() {
    let mut cases = Vec::new();
    for format in ["human", "json"] {
        cases.push(steps(
            &format!("phase-update-in-progress.{format}"),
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
    cases.extend([
        steps(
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
        ),
        steps(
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
        ),
    ]);
    SUITE.check(&cases);
}

#[test]
fn phase_update_not_started_and_blocked() {
    SUITE.check(&[
        steps(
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
        ),
        case(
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
        ),
        steps(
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
        ),
    ]);
}

#[test]
fn phase_update_estimate() {
    SUITE.check(&[
        steps(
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
        ),
        steps(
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
        ),
        case(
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
        ),
        case(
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
        ),
    ]);
}

#[test]
fn phase_update_title_and_tags() {
    SUITE.check(&[
        steps(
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
        ),
        steps(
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
        ),
        case(
            "phase-update-nothing",
            &["phase", "update", "2", "--roadmap", "alpha", "--no-edit"],
        ),
        case(
            "refuse-phase-update-difficulty-conflict",
            &[
                "phase",
                "update",
                "2",
                "--roadmap",
                "alpha",
                "--difficulty",
                "hard",
                "--clear-difficulty",
                "--no-edit",
            ],
        ),
        case(
            "refuse-phase-update-model-conflict",
            &[
                "phase",
                "update",
                "2",
                "--roadmap",
                "alpha",
                "--model",
                "large",
                "--clear-model",
                "--no-edit",
            ],
        ),
        case(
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
        ),
    ]);
}

#[test]
fn phase_update_body_and_refusals() {
    SUITE.check(&[
        case(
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
        ),
        steps(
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
        ),
        case(
            "refuse-phase-update-clear-body-conflict",
            &[
                "phase",
                "update",
                "2",
                "--roadmap",
                "alpha",
                "--body",
                "x",
                "--clear-body",
                "--no-edit",
            ],
        ),
        case(
            "phase-update-empty-body-when-empty",
            &[
                "phase",
                "update",
                "1",
                "--roadmap",
                "hollow",
                "--body",
                "",
                "--no-edit",
            ],
        )
        .files(BARE),
        case(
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
        ),
        case(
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
        ),
        case(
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
        ),
        case(
            "refuse-phase-update-source-without-status",
            &[
                "phase",
                "update",
                "2",
                "--roadmap",
                "alpha",
                "--source",
                "/nowhere",
            ],
        ),
    ]);
}

#[test]
fn phase_update_start_commit() {
    SUITE.check(&[Case::new(
        "refuse-phase-update-second-start-commit",
        vec![
            in_source(&["worktree", "add", "alpha"]),
            in_source(&[
                "phase",
                "update",
                "2",
                "--roadmap",
                "alpha",
                "--start-commit",
                "{source-head}",
                "--no-edit",
            ]),
            outside(&[
                "phase",
                "show",
                "2",
                "--roadmap",
                "alpha",
                "--format",
                "json",
            ]),
            in_source(&[
                "phase",
                "update",
                "2",
                "--roadmap",
                "alpha",
                "--start-commit",
                "{source-head}",
                "--no-edit",
            ]),
        ],
    )]);
}

/// The warning a move to `needs-review` prints.
#[test]
fn phase_update_needs_review() {
    SUITE.check(&[
        Case::new(
            "phase-update-needs-review-sibling",
            vec![
                outside(&[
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
                ]),
                in_source(&[
                    "phase",
                    "update",
                    "2",
                    "--roadmap",
                    "alpha",
                    "--status",
                    "needs-review",
                    "--no-edit",
                ]),
                outside(&[
                    "phase",
                    "show",
                    "2",
                    "--roadmap",
                    "alpha",
                    "--format",
                    "json",
                ]),
            ],
        ),
        Case::new(
            "phase-update-needs-review-default-branch",
            vec![
                in_source(&[
                    "phase",
                    "update",
                    "1",
                    "--roadmap",
                    "beta",
                    "--status",
                    "needs-review",
                    "--no-edit",
                ]),
                outside(&[
                    "phase",
                    "show",
                    "1",
                    "--roadmap",
                    "beta",
                    "--format",
                    "json",
                ]),
            ],
        ),
        Case::new(
            "phase-update-needs-review-unknown-sibling",
            vec![
                in_source(&[
                    "phase",
                    "update",
                    "2",
                    "--roadmap",
                    "alpha",
                    "--status",
                    "needs-review",
                    "--no-edit",
                ]),
                outside(&[
                    "phase",
                    "show",
                    "2",
                    "--roadmap",
                    "alpha",
                    "--format",
                    "json",
                ]),
            ],
        ),
        steps(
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
        ),
    ]);
}

#[test]
fn phase_remove() {
    let mut cases = Vec::new();
    for format in ["human", "json"] {
        cases.push(steps(
            &format!("phase-remove.{format}"),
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
    cases.push(case(
        "refuse-phase-remove-missing-stem",
        &["phase", "remove", "nope", "--roadmap", "alpha"],
    ));
    SUITE.check(&cases);
}

/// A reorganizing command, then the roadmap's phases, `status`, a commit and
/// the commit's changed paths.
fn reorganized(name: &str, run: &[&str], roadmap: &str) -> Case {
    Case::new(
        name,
        vec![
            outside(run),
            outside(&["phase", "list", "--roadmap", roadmap]),
            outside(&["status"]),
            outside(&["commit", "-m", "reorganize"]),
            show_commit(),
        ],
    )
}

/// Only `phase:` fields and the `phases` list change.
#[test]
fn phase_renumber_later() {
    let mut cases = Vec::new();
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
    SUITE.check(&cases);
}

#[test]
fn phase_renumber_earlier_and_order() {
    SUITE.check(&[
        reorganized(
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
        ),
        reorganized(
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
        ),
    ]);
}

#[test]
fn refuse_phase_renumber() {
    let mut cases = Vec::new();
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
    SUITE.check(&cases);
}

/// `link resolve` of every stem-spelled link [`REORG_REFERENCES`]'s task
/// holds.
fn resolve_reorg_links() -> Vec<Step> {
    [
        "rdm:phase/alpha/phase-2-two",
        "rdm:phase/alpha/phase-3-three",
        "rdm:phase/mixed/phase-1-legacy",
        "rdm:phase/mixed/bare",
        "rdm:phase/mixed/phase-5-bare",
    ]
    .iter()
    .map(|link| outside(&["link", "resolve", link]))
    .collect()
}

/// `around` a reorganizing command, over a plan repo that also holds
/// [`MIXED`] and [`REORG_REFERENCES`].
fn keeps_references(name: &str, steps: Vec<Step>) -> Case {
    Case::new(name, steps).files(&[MIXED, REORG_REFERENCES].concat())
}

/// Every stem-spelled link and review target names the same phase before and
/// after.
#[test]
fn phase_renumber_keeps_references() {
    let mut steps = resolve_reorg_links();
    steps.extend([
        outside(&["phase", "renumber", "1", "--to", "4", "--roadmap", "alpha"]),
        outside(&[
            "phase",
            "renumber",
            "bare",
            "--to",
            "1",
            "--roadmap",
            "mixed",
        ]),
    ]);
    steps.extend(resolve_reorg_links());
    steps.extend([
        outside(&["link", "check"]),
        outside(&["review", "list", "--on", "phase/alpha/phase-3-three"]),
        outside(&["phase", "list", "--roadmap", "alpha"]),
        outside(&["phase", "list", "--roadmap", "mixed"]),
        outside(&["status"]),
    ]);
    SUITE.check(&[keeps_references("phase-renumber-keeps-references", steps)]);
}

/// `phase create --number` on an occupied number inserts there.
#[test]
fn phase_create_inserts() {
    let mut steps = resolve_reorg_links();
    steps.extend([
        outside(&[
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
        ]),
        outside(&["phase", "list", "--roadmap", "alpha"]),
        outside(&["roadmap", "show", "alpha", "--format", "json", "--no-body"]),
    ]);
    steps.extend(resolve_reorg_links());
    steps.extend([
        outside(&["link", "check"]),
        outside(&["review", "list", "--on", "phase/alpha/phase-2-two"]),
        outside(&["status"]),
    ]);
    SUITE.check(&[keeps_references("phase-create-inserts", steps)]);
}

/// `phase split` of phase 2 of five: reviews and links of the source stay on
/// it, and the new phase has none.
fn check_phase_split(format: &str) {
    let mut steps = vec![
        outside(&[
            "phase",
            "create",
            "five",
            "--title",
            "Five",
            "--roadmap",
            "alpha",
            "--no-edit",
        ]),
        outside(&["commit", "-m", "five"]),
    ];
    steps.extend(resolve_reorg_links());
    steps.extend([
        outside(&[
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
        ]),
        outside(&["phase", "list", "--roadmap", "alpha"]),
        outside(&["phase", "show", "two-b", "--roadmap", "alpha"]),
    ]);
    steps.extend(resolve_reorg_links());
    steps.extend([
        outside(&["review", "list", "--on", "phase/alpha/phase-2-two"]),
        outside(&["review", "list", "--on", "phase/alpha/two-b"]),
        outside(&["link", "check"]),
        outside(&["status"]),
        outside(&["commit", "-m", "split"]),
        show_commit(),
    ]);
    SUITE.check(&[keeps_references(&format!("phase-split.{format}"), steps)]);
}

#[test]
fn phase_split_human() {
    check_phase_split("human");
}

#[test]
fn phase_split_json() {
    check_phase_split("json");
}

#[test]
fn phase_split_before() {
    SUITE.check(&[steps(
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
    )]);
}

#[test]
fn refuse_phase_split() {
    let mut cases = Vec::new();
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
    SUITE.check(&cases);
}

#[test]
fn next() {
    let mut cases = Vec::new();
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
    SUITE.check(&cases);
}

#[test]
fn next_parked() {
    let cases = formats(
        "next-parked",
        &["next", "--roadmap", "delta"],
        &["human", "json", "markdown"],
    );
    let cases: Vec<Case> = cases.into_iter().map(|case| case.files(PARKED)).collect();
    SUITE.check(&cases);
}

#[test]
fn refuse_next() {
    SUITE.check(&[
        case(
            "refuse-next-table",
            &["next", "--roadmap", "alpha", "--format", "table"],
        ),
        case("refuse-next-missing", &["next", "--roadmap", "nope"]),
    ]);
}

#[test]
fn list() {
    let mut cases = formats("list", &["list"], ALL_FORMATS);
    cases.extend(formats("list-all", &["list", "--all"], ALL_FORMATS));
    SUITE.check(&cases);
}

#[test]
fn list_by_tag() {
    let mut cases = formats("list-tag", &["list", "--tag", "core"], ALL_FORMATS);
    cases.push(case(
        "refuse-format-unknown",
        &["--format", "xml", "roadmap", "list"],
    ));
    SUITE.check(&cases);
}

/// `rdm project list` and `rdm project show` in every format, and
/// `rdm project create` in JSON.
#[test]
fn project() {
    let bare = |name: &str, args: &[&str]| Case::new(name, vec![rdm("{outside}", args).into()]);
    let mut cases = formats_of(bare, "project-list", &["project", "list"], ALL_FORMATS);
    cases.extend(formats_of(
        bare,
        "project-show",
        &["project", "show", "test"],
        ALL_FORMATS,
    ));
    cases.push(bare(
        "project-create.json",
        &["project", "create", "web", "--format", "json"],
    ));
    SUITE.check(&cases);
}

/// `rdm backlog report`: in every format, with the default age and none, and
/// with no project named.
#[test]
fn backlog_report() {
    let mut cases = formats("backlog-report", &["backlog", "report"], ALL_FORMATS);
    cases.extend([
        steps(
            "backlog-report-older-than",
            &[
                &["task", "create", "fresh", "--no-edit"],
                &["backlog", "report"],
                &["backlog", "report", "--older-than", "0"],
            ],
        ),
        Case::new(
            "refuse-backlog-report-no-project",
            vec![rdm("{outside}", &["backlog", "report"]).into()],
        ),
    ]);
    SUITE.check(&cases);
}

/// Which statuses count as done, and which as active.
#[test]
fn every_status() {
    SUITE.check(&[
        case(
            "roadmap-show-every-status",
            &["roadmap", "show", "every", "--format", "json"],
        )
        .files(EVERY_STATUS),
        steps(
            "phase-list-every-status",
            &[
                &["phase", "list", "--roadmap", "every"],
                &["phase", "list", "--roadmap", "every", "--active"],
            ],
        )
        .files(EVERY_STATUS),
    ]);
}

#[test]
fn refuse_show_at() {
    SUITE.check(&[
        case(
            "refuse-roadmap-show-at-unknown-revision",
            &["roadmap", "show", "alpha", "--at", UNKNOWN_REVISION],
        ),
        steps(
            "refuse-roadmap-show-at-before-created",
            &[
                &["roadmap", "create", "later", "--no-edit"],
                &["roadmap", "show", "later", "--at", "{fixture}"],
            ],
        ),
        case(
            "refuse-phase-show-at-unknown-revision",
            &[
                "phase",
                "show",
                "2",
                "--roadmap",
                "alpha",
                "--at",
                UNKNOWN_REVISION,
            ],
        ),
        steps(
            "refuse-phase-show-at-before-created",
            &[
                &[
                    "phase",
                    "create",
                    "later",
                    "--roadmap",
                    "alpha",
                    "--no-edit",
                ],
                &[
                    "phase",
                    "show",
                    "later",
                    "--roadmap",
                    "alpha",
                    "--at",
                    "{fixture}",
                ],
            ],
        ),
    ]);
}

/// The roadmap commands no other case runs with `--format table` or
/// `markdown`.
fn check_roadmap_commands(format: &str) {
    let commands: [&[&str]; 9] = [
        &["roadmap", "create", "delta", "--no-edit"],
        &[
            "roadmap",
            "update",
            "delta",
            "--priority",
            "high",
            "--no-edit",
        ],
        &["roadmap", "depend", "delta", "--on", "alpha"],
        &["roadmap", "deps"],
        &["roadmap", "undepend", "delta", "--on", "alpha"],
        &[
            "roadmap", "split", "alpha", "--phases", "3", "--into", "polish", "--title", "Polish",
        ],
        &["roadmap", "archive", "polish", "--force"],
        &["roadmap", "unarchive", "polish"],
        &["roadmap", "delete", "polish", "--force"],
    ];
    let name = format!("every-roadmap-command.{format}");
    SUITE.check(&[in_format(&name, &commands, format)]);
}

/// The runs `commands` in order, each with `--format <format>`.
fn in_format(name: &str, commands: &[&[&str]], format: &str) -> Case {
    let run = |args: &&[&str]| outside(&[*args, &["--format", format]].concat());
    Case::new(name, commands.iter().map(run).collect())
}

#[test]
fn roadmap_commands_in_table() {
    check_roadmap_commands("table");
}

#[test]
fn roadmap_commands_in_markdown() {
    check_roadmap_commands("markdown");
}

/// The phase commands no other case runs with `--format table` or `markdown`.
fn check_phase_commands(format: &str) {
    let commands: [&[&str]; 6] = [
        &["phase", "create", "extra", "--roadmap", "beta", "--no-edit"],
        &["phase", "history", "1", "--roadmap", "beta"],
        &[
            "phase",
            "update",
            "extra",
            "--roadmap",
            "beta",
            "--status",
            "in-progress",
            "--no-edit",
        ],
        &[
            "phase",
            "renumber",
            "extra",
            "--to",
            "1",
            "--roadmap",
            "beta",
        ],
        &[
            "phase",
            "split",
            "extra",
            "--slug",
            "cut",
            "--title",
            "Cut",
            "--roadmap",
            "beta",
            "--no-edit",
        ],
        &["phase", "remove", "cut", "--roadmap", "beta"],
    ];
    let name = format!("every-phase-command.{format}");
    SUITE.check(&[in_format(&name, &commands, format)]);
}

#[test]
fn phase_commands_in_table() {
    check_phase_commands("table");
}

#[test]
fn phase_commands_in_markdown() {
    check_phase_commands("markdown");
}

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
