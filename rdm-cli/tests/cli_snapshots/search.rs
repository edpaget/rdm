//! `rdm search` in all four formats.
//!
//! The plan items are hand-written files with fixed dates and ids, so the
//! output depends on neither the clock nor a minted id. One query, `lantern`,
//! hits a roadmap, its phases, tasks and a review; it includes a score tie,
//! a lower-scoring loose match listed first on disk, so the sort shows, and a
//! body-only match, so the truncated body snippet does. Stdout is a pipe, so
//! the table renders at its fixed fallback width.

use crate::harness::{Case, Masks, Suite, rdm};

const SUITE: Suite = Suite {
    name: "search",
    env: &[],
    template: |world, _| {
        world.rdm(&["init"]);
        world.rdm(&["project", "create", "test", "--title", "Test"]);
        world.write_plan("projects/test", FILES);
    },
    masks: |_| Masks::default(),
};

/// The plan files, relative to `projects/test/`.
const FILES: &[(&str, &str)] = &[
    (
        "roadmaps/lantern/roadmap.md",
        "---
project: test
roadmap: lantern
title: Lantern Repairs
phases:
- rdm:phase/lantern/phase-1-wick
- rdm:phase/lantern/phase-2-glass
tags:
- light
---

Bring the old lantern back into service.
",
    ),
    (
        "roadmaps/lantern/phase-1-wick.md",
        "---
phase: 1
title: Trim the lantern wick
status: done
tags:
- light
---

Cut the wick square so it burns evenly.
",
    ),
    (
        "roadmaps/lantern/phase-2-glass.md",
        "---
phase: 2
title: Polish the lantern glass
status: in-progress
---

Remove the soot from the chimney.
",
    ),
    (
        "tasks/a-loose-match.md",
        "---
project: test
title: Plan the entire run
status: open
priority: low
created: 2026-01-04
---

Scattered letters only.
",
    ),
    (
        "tasks/buy-oil.md",
        "---
project: test
title: Buy lantern oil
status: open
priority: medium
created: 2026-01-05
tags:
- light
- shop
---

Paraffin, not kerosene.
",
    ),
    (
        "tasks/lantern-hook.md",
        "---
project: test
title: Lantern hook
status: done
priority: low
created: 2026-01-06
---

Screw a hook into the porch beam.
",
    ),
    (
        "tasks/lantern-hood.md",
        "---
project: test
title: Lantern hood
status: open
priority: low
created: 2026-01-07
tags:
- light
---

A tin hood to keep the rain off.
",
    ),
    (
        "tasks/clean-shed.md",
        "---
project: test
title: Clean the shed
status: done
priority: high
created: 2026-01-08
---

Sweep the floor, sort the shelves, oil the hinges, throw out the broken chairs, and find where the spare lantern went.
",
    ),
    (
        "reviews/2026-01-09-1000-abcd.md",
        "---
id: 2026-01-09-1000-abcd
author: ed
target:
  kind: task
  slug: buy-oil
state: submitted
verdict: comment
created: 2026-01-09T10:00:00Z
submitted: 2026-01-09T10:05:00Z
comments:
- id: 1
  status: open
  anchor_state: whole-document
  body: The lantern takes a smaller can.
---

Looks fine.
",
    ),
];

/// Compares each search, by snapshot stem, in every format.
fn check(searches: &[(&str, &[&str])]) {
    let mut cases = Vec::new();
    for (stem, args) in searches {
        for format in ["human", "markdown", "table", "json"] {
            let mut full = vec!["search"];
            full.extend_from_slice(args);
            full.extend_from_slice(&["--format", format]);
            cases.push(Case::new(
                &format!("{stem}.{format}"),
                vec![rdm("{outside}", &full).into()],
            ));
        }
    }
    SUITE.check(&cases);
}

#[test]
fn query() {
    check(&[
        ("all", &["lantern", "--min-score-ratio", "0"]),
        ("none", &["zzqqxxjj"]),
    ]);
}

#[test]
fn filters() {
    check(&[
        (
            "done",
            &[
                "lantern",
                "--type",
                "task,phase",
                "--status",
                "done",
                "--min-score-ratio",
                "0",
            ],
        ),
        (
            "tag",
            &[
                "lantern",
                "--tag",
                "light",
                "--project",
                "test",
                "--min-score-ratio",
                "0",
            ],
        ),
    ]);
}
