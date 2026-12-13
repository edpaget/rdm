//! `rdm search` in its human, Markdown, table and JSON formats, pinned byte
//! for byte against goldens under `tests/fixtures/search-render/expected/`.
//!
//! The plan items are hand-written files with fixed dates and ids, so the
//! output depends on neither the clock nor a minted id. One query, `lantern`,
//! hits a roadmap, its phases, tasks and a review; it includes a score tie,
//! so tie ordering is pinned, a lower-scoring loose match listed first on
//! disk, so the sort is pinned, and a body-only match, so the truncated body
//! snippet is pinned. Stdout is a pipe, so the table renders at its fixed
//! fallback width. The goldens are written only by the ignored
//! [`bless_search_render_goldens`] case, which runs the binary.

use std::fs;
use std::path::{Path, PathBuf};

use assert_cmd::Command;
use tempfile::TempDir;

const BLESS: &str = "cargo nextest run -p rdm-cli --test cli_search_render --run-ignored only -E 'test(=bless_search_render_goldens)'";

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

/// The searches pinned, by golden stem.
const SEARCHES: &[(&str, &[&str])] = &[
    ("all", &["lantern", "--min-score-ratio", "0"]),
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
    ("none", &["zzqqxxjj"]),
];

fn expected_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("rdm-cli has a parent directory")
        .join("tests/fixtures/search-render/expected")
}

/// `rdm` against `root`, with the host's plan-repo and session variables
/// cleared.
fn rdm(root: &Path, state: &Path) -> Command {
    let mut cmd = Command::cargo_bin("rdm").expect("rdm binary");
    cmd.env_remove("RDM_ROOT")
        .env_remove("RDM_PROJECT")
        .env_remove("CLAUDE_CODE_SESSION_ID")
        .env("RDM_SESSION", "cli-search-render-test")
        .env("XDG_STATE_HOME", state)
        .env("XDG_CONFIG_HOME", "/dev/null/nonexistent")
        .arg("--root")
        .arg(root);
    cmd
}

fn stdout(root: &Path, state: &Path, args: &[&str]) -> String {
    let out = rdm(root, state).args(args).output().expect("run rdm");
    assert!(
        out.status.success(),
        "rdm {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).expect("stdout is UTF-8")
}

/// The goldens, captured from the binary over the hand-written plan repo.
fn capture() -> Vec<(String, String)> {
    let dir = TempDir::new().expect("temp plan repo");
    let state = TempDir::new().expect("temp state dir");
    let (root, state) = (dir.path(), state.path());
    stdout(root, state, &["init"]);
    stdout(
        root,
        state,
        &["project", "create", "test", "--title", "Test"],
    );
    let project = root.join("projects/test");
    for (path, text) in FILES {
        let path = project.join(path);
        fs::create_dir_all(path.parent().expect("a file has a parent")).expect("create dir");
        fs::write(path, text).expect("write plan file");
    }

    let mut out = Vec::new();
    for (stem, args) in SEARCHES {
        for format in ["human", "markdown", "table", "json"] {
            let mut full = vec!["search"];
            full.extend_from_slice(args);
            full.extend_from_slice(&["--format", format]);
            out.push((format!("{stem}.{format}.txt"), stdout(root, state, &full)));
        }
    }
    out
}

#[test]
fn output_matches_committed_goldens() {
    for (name, captured) in capture() {
        let path = expected_dir().join(&name);
        let committed = fs::read_to_string(&path).unwrap_or_default();
        assert!(
            captured == committed,
            "rdm search output drifted from {}.\n--- captured ---\n{captured}\n--- committed ---\n{committed}\nIf the change is intentional, re-bless with:\n  {BLESS}\nand review `git diff tests/fixtures/search-render/expected/`.",
            path.display()
        );
    }
}

/// Rewrites the goldens from the binary. Run deliberately (see [`BLESS`]),
/// then review the diff.
#[test]
#[ignore = "writes tests/fixtures/search-render/expected/; run deliberately to re-bless"]
fn bless_search_render_goldens() {
    fs::create_dir_all(expected_dir()).expect("create expected dir");
    for (name, text) in capture() {
        fs::write(expected_dir().join(name), text).expect("write golden");
    }
}
