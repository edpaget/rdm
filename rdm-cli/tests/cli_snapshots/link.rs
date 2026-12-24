//! `rdm link check`, `rdm link list`, `rdm link resolve` and `rdm
//! backlinks`.
//!
//! The plan items are hand-written files with fixed dates and ids, and the
//! source repository is committed with a fixed identity and fixed dates, so
//! its SHAs, and so the output, depend on neither the clock nor the machine.
//! Every case runs from a directory outside any checkout unless it says
//! otherwise. A case may add one plan file: a document its kind's typed view
//! refuses, a phase in a roadmap directory with no `roadmap.md`, or a roadmap
//! whose `roadmap:` field disagrees with its directory.

use std::fs;

use crate::harness::{Case, Files, Suite, World, formats_of, git, in_project, write};

const SUITE: Suite = Suite {
    name: "link",
    env: &[],
    template,
    masks: |world| world.mask_paths(&[("{plan}", "<root>"), ("{repo}", "<source>")]),
};

/// The plan repo, uncommitted, and the source repo's two commits, `{first}`
/// and `{second}`.
fn template(world: &mut World, _: Files<'_>) {
    let date = "2026-01-01T00:00:00Z";
    world.git("{repo}", date, &["init", "-q", "-b", "main"]);
    world.write_repo(&[("src/lib.rs", LIB_V1), ("gone.rs", "fn gone() {}\n")]);
    world.commit("{repo}", date, "first");
    world.set("first", world.head("{repo}"));
    world.write_repo(&[("src/lib.rs", LIB_V2)]);
    fs::remove_file(world.path("{repo}/gone.rs")).expect("remove gone.rs");
    world.commit("{repo}", date, "second");
    world.set("second", world.head("{repo}"));
    world.rdm(&["init"]);
    world.write_plan("projects/test", FILES);
}

/// The source repository's first commit: `src/lib.rs` and `gone.rs`.
const LIB_V1: &str =
    "fn one() {}\nfn two() {}\nfn three() {}\nfn four() {}\nfn five() {}\nfn six() {}\n";

/// The second commit's `src/lib.rs`; the second commit also deletes
/// `gone.rs`.
const LIB_V2: &str =
    "fn one() {}\nfn two() {}\nfn three() {}\nfn four_renamed() {}\nfn five() {}\nfn six() {}\n";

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
- rdm:phase/alpha/phase-2-two
- rdm:phase/alpha/phase-10-ten
---

Needs [stamped](rdm:task/stamped) and [nothing](rdm:roadmap/nope).
",
    ),
    (
        "roadmaps/alpha/phase-2-two.md",
        "---
phase: 2
title: Two
status: done
---

Before [ten](rdm:phase/alpha/10), not [three](rdm:phase/alpha/3), for [stamped](rdm:task/stamped).
",
    ),
    (
        "roadmaps/alpha/phase-10-ten.md",
        "---
phase: 10
title: Ten
status: in-progress
commit: {first}
---

Code at [lib](rdm:src/src/lib.rs), after [gone](rdm:phase/alpha/phase-9-gone) and [two](rdm:phase/alpha/phase-2-two).
",
    ),
    (
        "roadmaps/beta/roadmap.md",
        "---
project: test
roadmap: beta
title: Beta
phases:
- rdm:phase/beta/phase-1-one
dependencies:
- rdm:roadmap/alpha
---

Follows [alpha](rdm:roadmap/alpha).
",
    ),
    (
        "roadmaps/beta/phase-1-one.md",
        "---
phase: 1
title: One
status: not-started
---

Wants [a plan](rdm:plan/nope).
",
    ),
    (
        "archive/roadmaps/old/roadmap.md",
        "---
project: test
roadmap: old
title: Old
phases:
- rdm:phase/old/phase-1-old
---

Once needed [stamped](rdm:task/stamped).
",
    ),
    (
        "archive/roadmaps/old/phase-1-old.md",
        "---
phase: 1
title: Old
status: done
---

Done for [two](rdm:phase/alpha/2).
",
    ),
    (
        "tasks/stamped.md",
        "---
project: test
title: Stamped
status: done
priority: medium
created: 2026-01-02
commit: {first}
---

Floating [lib](rdm:src/src/lib.rs) and [line](rdm:src/src/lib.rs#L2) and [gone](rdm:src/gone.rs).
",
    ),
    (
        "tasks/pinned.md",
        "---
project: test
title: Pinned
status: open
priority: low
created: 2026-01-03
---

Pinned [range](rdm:src/src/lib.rs@{first}#L3-L5), [commit](rdm:src@{second}), [gone](rdm:src/gone.rs@{second}), [nope](rdm:task/nope) and [stamped](rdm:task/stamped).
",
    ),
    (
        "tasks/broken.md",
        "---
project: test
title: Broken
status: open
priority: low
created: 2026-01-04
---

A [bad](rdm:foo/bar) link, a [review](rdm:review/2026-01-01-0000-zzzz) and [two](rdm:phase/alpha/phase-2-two).
",
    ),
    (
        "plans/plan-a.md",
        "---
project: test
plan: plan-a
title: Plan A
implements: rdm:task/stamped
status: approved
created: 2026-01-05
updated: 2026-01-05
---

Also touches [pinned](rdm:task/pinned) and [ghost](rdm:task/ghost).
",
    ),
    (
        "plans/plan-b.md",
        "---
project: test
plan: plan-b
title: Plan B
implements: rdm:plan/plan-a
status: draft
created: 2026-01-06
updated: 2026-01-06
---

Refines [plan a](rdm:plan/plan-a).
",
    ),
    (
        "reviews/2026-01-10-1000-aaaa.md",
        "---
id: 2026-01-10-1000-aaaa
author: tester
target:
  kind: change
  head: {second}
  base: {first}
state: submitted
verdict: comment
created: 2026-01-10T10:00:00Z
submitted: 2026-01-10T10:05:00Z
implements: rdm:plan/plan-a
change_branch: main
comments:
- id: 1
  status: addressed
  anchor_state: whole-document
  applied_commit: {second}
  applied_commit_repo: source
  body: See [line four](rdm:src/src/lib.rs#L4) and [stamped](rdm:task/stamped).
- id: 2
  status: open
  anchor:
    anchor_type: file-quote
    path: src/lib.rs
    quote: fn four_renamed() {}
    occurrence: 1
    start_line: 4
    end_line: 4
  body: Rename it back.
---

The change, linked to [two](rdm:phase/alpha/2).
",
    ),
    (
        "reviews/2026-01-11-1000-bbbb.md",
        "---
id: 2026-01-11-1000-bbbb
author: tester
target:
  kind: task
  slug: stamped
state: submitted
verdict: comment
created: 2026-01-11T10:00:00Z
submitted: 2026-01-11T10:05:00Z
comments:
- id: 1
  status: open
  anchor_state: whole-document
  body: Compare [pinned](rdm:task/pinned) and [two](rdm:phase/alpha/phase-2-two).
- id: 2
  status: open
  anchor_state: whole-document
  body: And [the plan](rdm:plan/plan-a).
---

Looks fine.
",
    ),
    (
        "runs/2026-01-12-0900-cccc.md",
        "---
id: 2026-01-12-0900-cccc
project: test
driver: dispatch-phase
task: stamped
status: closed
started: 2026-01-12T09:00:00Z
ended: 2026-01-12T09:30:00Z
stop_reason: done
---
",
    ),
];

/// A task whose frontmatter does not parse.
const MALFORMED_TASK: (&str, &str) = (
    "tasks/unparseable.md",
    "---\ntitle: [unclosed\n---\n\nUnparseable.\n",
);

/// A run record whose status the run model refuses; its body links a task.
const MALFORMED_RUN: (&str, &str) = (
    "runs/2026-01-13-0900-dddd.md",
    "---
id: 2026-01-13-0900-dddd
project: test
driver: dispatch-phase
task: stamped
status: sideways
started: 2026-01-13T09:00:00Z
---

For [stamped](rdm:task/stamped).
",
);

/// A phase whose roadmap directory holds no `roadmap.md`.
const ORPHAN_PHASE: (&str, &str) = (
    "roadmaps/orphan/phase-3-three.md",
    "---
phase: 3
title: Three
status: not-started
---
",
);

/// A roadmap whose `roadmap:` field names another roadmap than its
/// directory; its body links a missing task.
const MISNAMED_ROADMAP: (&str, &str) = (
    "roadmaps/delta/roadmap.md",
    "---
project: test
roadmap: epsilon
title: Delta
phases: []
---

Needs [nothing](rdm:task/nope).
",
);

/// A task linking a review, two of its comments (the review has comments 1
/// and 2), a fragment that names no comment, and a review that is not there.
const REVIEW_LINKS: (&str, &str) = (
    "tasks/review-links.md",
    "---
project: test
title: Review links
status: open
priority: low
created: 2026-01-13
---

The [review](rdm:review/2026-01-11-1000-bbbb), its [second comment](rdm:review/2026-01-11-1000-bbbb#c2), a [ninth](rdm:review/2026-01-11-1000-bbbb#c9), a [typo](rdm:review/2026-01-11-1000-bbbb#cX) and [no review](rdm:review/nope).
",
);

/// One run of the binary in the directory `cwd`.
fn case_in(cwd: &str, name: &str, args: &[&str]) -> Case {
    Case::new(name, vec![in_project(cwd, args).into()])
        .after(write("{plan}/projects/test/project.md", PROJECT))
}

fn case(name: &str, args: &[&str]) -> Case {
    case_in("{outside}", name, args)
}

/// `case` in `human` and `json`.
fn both(name: &str, args: &[&str]) -> Vec<Case> {
    formats_of(case, name, args, &["human", "json"])
}

/// `both`, over a plan repo that also holds the file `extra`, its path
/// relative to `projects/test/`.
fn both_with(extra: (&str, &str), name: &str, args: &[&str]) -> Vec<Case> {
    let (path, text) = extra;
    both(name, args)
        .into_iter()
        .map(|case| case.after(write(&format!("{{plan}}/projects/test/{path}"), text)))
        .collect()
}

#[test]
fn check_project() {
    let mut cases = both("check-project", &["link", "check"]);
    for format in ["human", "json"] {
        cases.push(case_in(
            "{repo}",
            &format!("check-project-in-source.{format}"),
            &["link", "check", "--format", format],
        ));
    }
    cases.push(case(
        "check-project.markdown",
        &["link", "check", "--format", "markdown"],
    ));
    cases.extend(both("list-task", &["link", "list", "--on", "task/pinned"]));
    SUITE.check(&cases);
}

/// `link check` of each reference, by snapshot stem.
fn check_on(references: &[(&str, &str)]) -> Vec<Case> {
    let mut cases = Vec::new();
    for (name, on) in references {
        cases.extend(both(name, &["link", "check", "--on", on]));
    }
    cases
}

#[test]
fn check_on_document() {
    SUITE.check(&check_on(&[
        ("check-on-roadmap", "roadmap/alpha"),
        ("check-on-phase-number", "phase/alpha/10"),
        ("check-on-task", "task/pinned"),
        ("check-on-plan", "plan/plan-a"),
        ("check-on-change", "change/{second}"),
    ]));
}

#[test]
fn check_on_missing() {
    SUITE.check(&check_on(&[
        ("check-on-bogus", "bogus"),
        ("check-on-missing-task", "task/missing"),
        ("check-on-missing-roadmap-phase", "phase/missing/3"),
    ]));
}

/// A document its kind's typed view refuses fails the walk: a task, as
/// always, and a run record, now that runs are walked too.
#[test]
fn malformed_document() {
    let mut cases = Vec::new();
    for (stem, extra) in [("task", MALFORMED_TASK), ("run", MALFORMED_RUN)] {
        cases.extend(both_with(
            extra,
            &format!("check-project-malformed-{stem}"),
            &["link", "check"],
        ));
        cases.extend(both_with(
            extra,
            &format!("backlinks-malformed-{stem}"),
            &["backlinks", "task/stamped"],
        ));
    }
    SUITE.check(&cases);
}

/// `link resolve` of each URI, by snapshot stem.
fn resolve(uris: &[(&str, &str)]) -> Vec<Case> {
    let mut cases = Vec::new();
    for (name, uri) in uris {
        cases.extend(both(name, &["link", "resolve", uri]));
    }
    cases
}

#[test]
fn resolve_item() {
    SUITE.check(&resolve(&[
        ("resolve-existing", "rdm:task/stamped"),
        ("resolve-dangling", "rdm:task/nope"),
        ("resolve-phase-number", "rdm:phase/alpha/10"),
        ("resolve-unknown-kind", "rdm:nope/x"),
    ]));
}

#[test]
fn resolve_source() {
    SUITE.check(&resolve(&[
        ("resolve-code", "rdm:src/src/lib.rs#L2"),
        ("resolve-code-at-rev", "rdm:src/src/lib.rs@{first}#L3-L5"),
        ("resolve-commit", "rdm:src@{second}"),
    ]));
}

/// `backlinks` of each reference, by snapshot stem.
fn backlinks(references: &[(&str, &str)]) -> Vec<Case> {
    let mut cases = Vec::new();
    for (name, reference) in references {
        cases.extend(both(name, &["backlinks", reference]));
    }
    cases
}

#[test]
fn backlinks_to_item() {
    SUITE.check(&backlinks(&[
        ("backlinks-task", "task/stamped"),
        ("backlinks-phase-number", "phase/alpha/2"),
        ("backlinks-phase-stem", "phase/alpha/phase-2-two"),
        ("backlinks-plan", "plan/plan-a"),
        ("backlinks-change", "change/{second}"),
    ]));
}

#[test]
fn backlinks_to_source() {
    let mut cases = backlinks(&[
        ("backlinks-commit", "rdm:src@{second}"),
        ("backlinks-path", "rdm:src/src/lib.rs"),
        ("backlinks-path-line", "rdm:src/src/lib.rs#L4"),
    ]);
    cases.extend(backlinks(&[
        ("backlinks-path-missing", "rdm:src/nope.rs"),
        ("backlinks-commit-unknown", "rdm:src@deadbeef0"),
    ]));
    SUITE.check(&cases);
}

/// A task linking a heading of `docs/guide.md` and one the file lacks.
const HEADING_LINKS: (&str, &str) = (
    "tasks/heading-links.md",
    "---
project: test
title: Heading links
status: open
priority: low
created: 2026-01-14
---

From [setup](rdm:src/docs/guide.md#set-up) to [teardown](rdm:src/docs/guide.md#tear-down).
",
);

/// Links to a heading of a markdown file, which the last two cases commit to
/// the source repository.
#[test]
fn heading_links() {
    let mut cases = resolve(&[("resolve-heading", "rdm:src/docs/guide.md@{first}#set-up")]);
    let committed = |cwd: &'static str, name: &str, args: &[&str]| -> Vec<Case> {
        let (path, text) = HEADING_LINKS;
        ["human", "json"]
            .iter()
            .map(|format| {
                let mut full = args.to_vec();
                full.extend_from_slice(&["--format", format]);
                case_in(cwd, &format!("{name}.{format}"), &full)
                    .after(write(&format!("{{plan}}/projects/test/{path}"), text))
                    .after(write("{repo}/docs/guide.md", "# Guide\n\n## Set Up\n"))
                    .after(git("{repo}", &["add", "docs/guide.md"]).unrecorded())
                    .after(git("{repo}", &["commit", "-q", "-m", "guide"]).unrecorded())
            })
            .collect()
    };
    cases.extend(committed(
        "{repo}",
        "check-heading-missing",
        &["link", "check", "--on", "task/heading-links"],
    ));
    cases.extend(committed(
        "{outside}",
        "backlinks-heading",
        &["backlinks", "rdm:src/docs/guide.md#set-up"],
    ));
    SUITE.check(&cases);
}

/// A roadmap is known by its directory: a numbered phase resolves with no
/// `roadmap.md` beside it, and a roadmap is checked and labelled by its
/// directory whatever its `roadmap:` field says.
#[test]
fn roadmap_known_by_its_directory() {
    let mut cases = both_with(
        ORPHAN_PHASE,
        "resolve-phase-number-no-roadmap",
        &["link", "resolve", "rdm:phase/orphan/3"],
    );
    cases.extend(both_with(
        MISNAMED_ROADMAP,
        "check-project-misnamed-roadmap",
        &["link", "check"],
    ));
    cases.extend(both_with(
        MISNAMED_ROADMAP,
        "check-on-misnamed-roadmap",
        &["link", "check", "--on", "roadmap/delta"],
    ));
    SUITE.check(&cases);
}

/// Links to a review and to its comments.
#[test]
fn review_and_comment_links() {
    let mut cases = Vec::new();
    for (name, args) in [
        (
            "check-on-review-links",
            &["link", "check", "--on", "task/review-links"][..],
        ),
        (
            "resolve-review",
            &["link", "resolve", "rdm:review/2026-01-11-1000-bbbb"][..],
        ),
        (
            "resolve-review-comment",
            &["link", "resolve", "rdm:review/2026-01-11-1000-bbbb#c2"][..],
        ),
        (
            "resolve-review-comment-missing",
            &["link", "resolve", "rdm:review/2026-01-11-1000-bbbb#c9"][..],
        ),
        (
            "backlinks-review",
            &["backlinks", "review/2026-01-11-1000-bbbb"][..],
        ),
    ] {
        cases.extend(both_with(REVIEW_LINKS, name, args));
    }
    SUITE.check(&cases);
}
