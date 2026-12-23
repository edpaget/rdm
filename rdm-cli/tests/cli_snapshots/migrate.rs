//! `rdm migrate links`: its report, its exit status, and the bytes of every
//! file it rewrites.
//!
//! The plan repo holds hand-written documents with bare references: roadmap
//! `phases` and `dependencies` in an active and an archived roadmap, plan
//! `implements` and `supersedes`, and review `implements`, written in every
//! quoting style, with an entry already a link, one no link spells, an
//! anchored entry, an alias, a multi-line and a single-line block scalar and
//! a null field, beside an `rdm.toml` whose `min_rdm_version` is lower than
//! the links floor. A case may add one more roadmap: one that does not parse,
//! or one whose `roadmap:` field disagrees with its directory.

use crate::harness::{Case, Run, Suite, file, rdm, write};

const SUITE: Suite = Suite {
    name: "migrate",
    env: &[],
    template: |world, _| {
        world.rdm(&["init"]);
        world.write_plan("", &[("rdm.toml", CONFIG)]);
        world.write_plan("", FILES);
    },
    masks: |world| world.mask_paths(&[("{plan}", "<root>")]),
};

/// The plan root's `rdm.toml`, below the links floor.
const CONFIG: &str = "# kept\nmin_rdm_version = \"0.1.0\"\n";

/// The plan files, relative to the plan root.
const FILES: &[(&str, &str)] = &[
    (
        "projects/test/project.md",
        "---\nname: test\ntitle: Test\n---\n",
    ),
    (
        "projects/test/roadmaps/alpha/roadmap.md",
        "---
roadmap: alpha
# a comment
phases:
- phase-1-a
- 'phase-2-b'
- \"phase-3-c\"
- rdm:phase/alpha/phase-4-d
- a/b
- |-
  phase-5-e
- |
  phase-6-f
  more
- &anchored phase-7-g
owner_tool: 1.10
dependencies: [beta, 'gamma']
title: Alpha
project: test
---

Body mentions phase-1-a and beta.
",
    ),
    (
        "projects/test/roadmaps/beta/roadmap.md",
        "---
project: test
roadmap: beta
title: Beta
phases: &shared
- phase-1-x
dependencies: *shared
---
",
    ),
    (
        "projects/test/roadmaps/gamma/roadmap.md",
        "---
project: test
roadmap: gamma
title: Gamma
phases:
- rdm:phase/gamma/phase-1-done
dependencies:
---
",
    ),
    (
        "projects/test/archive/roadmaps/old/roadmap.md",
        "---
project: test
roadmap: old
title: Old
phases: [phase-1-old, \"phase-2-older\"]
dependencies:
- alpha
---
",
    ),
    (
        "projects/test/plans/plan-a.md",
        "---
project: test
plan: plan-a
title: Plan A
implements: phase/alpha/phase-1-a
supersedes: 'plan/plan-0'
status: draft
created: 2026-03-01
updated: 2026-03-01
---

Plan body naming phase/alpha/phase-1-a.
",
    ),
    (
        "projects/test/plans/plan-b.md",
        "---
project: test
plan: plan-b
title: Plan B
implements: rdm:task/t
supersedes: null
status: draft
created: 2026-03-02
updated: 2026-03-02
---
",
    ),
    (
        "projects/test/reviews/2026-03-03-1000-aaaa.md",
        "---
id: 2026-03-03-1000-aaaa
author: fixture
target:
  kind: change
  head: aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
state: submitted
verdict: comment
created: 2026-03-03T10:00:00Z
implements: \"plan/plan-a\"
comments:
- id: 1
  status: open
  document: phase/alpha/phase-1-a
  body: A comment.
---

Review summary.
",
    ),
    (
        "projects/other/project.md",
        "---\nname: other\ntitle: Other\n---\n",
    ),
    (
        "projects/other/roadmaps/solo/roadmap.md",
        "---
project: other
roadmap: solo
title: Solo
phases:
- phase-1-only
---
",
    ),
];

/// A roadmap whose frontmatter does not parse as a roadmap.
const MALFORMED: (&str, &str) = (
    "projects/test/roadmaps/broken/roadmap.md",
    "---\nproject: test\nroadmap: broken\ntitle: [unclosed\n---\n",
);

/// A roadmap whose `roadmap:` field names another roadmap than its
/// directory, with bare `phases` and `dependencies`.
const MISNAMED: (&str, &str) = (
    "projects/test/roadmaps/delta/roadmap.md",
    "---\nproject: test\nroadmap: epsilon\ntitle: Delta\nphases:\n- phase-1-d\ndependencies:\n- alpha\n---\n",
);

/// `case`, reading back every plan file, with `added`, and `rdm.toml`.
fn with_files(mut case: Case, added: Option<&str>) -> Case {
    let mut paths: Vec<&str> = FILES.iter().map(|(path, _)| *path).chain(added).collect();
    paths.push("rdm.toml");
    paths.sort_unstable();
    for path in paths {
        case = case.then(file(path, &format!("{{plan}}/{path}")));
    }
    case
}

/// Every case, reporting in `format`.
fn check(format: &str) {
    let migrate = |flags: &[&str]| -> Run {
        let mut args = vec!["migrate", "links"];
        args.extend_from_slice(flags);
        args.extend_from_slice(&["--format", format]);
        rdm("{plan}", &args)
    };
    let case = |stem: &str, run: Run| Case::new(&format!("{stem}.{format}"), vec![run.into()]);
    let add = |(path, text): (&str, &str)| write(&format!("{{plan}}/{path}"), text);
    SUITE.check(&[
        with_files(case("dry-run", migrate(&["--dry-run"])), None),
        with_files(case("run", migrate(&[])), None),
        case("second-run", migrate(&[])).after(migrate(&[]).unrecorded()),
        case("malformed", migrate(&[])).after(add(MALFORMED)),
        // A roadmap is reported and respelled by its directory, not its
        // `roadmap:` field.
        with_files(
            case("misnamed", migrate(&[])).after(add(MISNAMED)),
            Some(MISNAMED.0),
        ),
    ]);
}

#[test]
fn human() {
    check("human");
}

#[test]
fn json() {
    check("json");
}
