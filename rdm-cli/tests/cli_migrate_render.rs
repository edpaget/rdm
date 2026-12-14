//! `rdm migrate links`, pinned byte for byte against goldens under
//! `tests/fixtures/migrate-render/expected/`: its report, its exit status,
//! and the bytes of every file it rewrites.
//!
//! Each case runs in a fresh plan repo holding hand-written documents with
//! bare references: roadmap `phases` and `dependencies` in an active and an
//! archived roadmap, plan `implements` and `supersedes`, and review
//! `implements`, written in every quoting style, with an entry already a
//! link, one no link spells, an anchored entry, an alias, a multi-line and a
//! single-line block scalar and a null field, beside an `rdm.toml` whose
//! `min_rdm_version` is lower than the links floor. A case may add one more
//! roadmap: one that does not parse, or one whose `roadmap:` field
//! disagrees with its directory. The goldens are written only by the
//! ignored [`bless_migrate_render_goldens`] case, which runs the binary.

use std::fs;
use std::path::{Path, PathBuf};

use assert_cmd::Command;
use tempfile::TempDir;

const BLESS: &str = "cargo nextest run -p rdm-cli --test cli_migrate_render --run-ignored only -E 'test(=bless_migrate_render_goldens)'";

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

/// One pinned case.
struct Case {
    /// The golden's file stem.
    name: &'static str,
    /// Each run of the binary in order, the last one pinned: the arguments
    /// after `rdm --root <root>`.
    runs: Vec<Vec<&'static str>>,
    /// A plan file written beside [`FILES`] for this case.
    extra: Option<(&'static str, &'static str)>,
    /// Whether every plan file and `rdm.toml` is read back after the runs.
    dump: bool,
}

fn cases() -> Vec<Case> {
    let mut cases = Vec::new();
    for format in ["human", "json"] {
        let run = |dry: bool| {
            let mut args = vec!["migrate", "links"];
            if dry {
                args.push("--dry-run");
            }
            args.extend_from_slice(&["--format", format]);
            args
        };
        let name =
            |stem: &str| -> &'static str { Box::leak(format!("{stem}.{format}").into_boxed_str()) };
        cases.push(Case {
            name: name("dry-run"),
            runs: vec![run(true)],
            extra: None,
            dump: true,
        });
        cases.push(Case {
            name: name("run"),
            runs: vec![run(false)],
            extra: None,
            dump: true,
        });
        cases.push(Case {
            name: name("second-run"),
            runs: vec![run(false), run(false)],
            extra: None,
            dump: false,
        });
        cases.push(Case {
            name: name("malformed"),
            runs: vec![run(false)],
            extra: Some(MALFORMED),
            dump: false,
        });
        // A roadmap is reported and respelled by its directory, not its
        // `roadmap:` field.
        cases.push(Case {
            name: name("misnamed"),
            runs: vec![run(false)],
            extra: Some(MISNAMED),
            dump: true,
        });
    }
    cases
}

fn expected_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("rdm-cli has a parent directory")
        .join("tests/fixtures/migrate-render/expected")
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
        .env("TZ", "UTC")
        .env("RDM_SESSION", "cli-migrate-render-test")
        .env("XDG_STATE_HOME", state)
        .env("XDG_CONFIG_HOME", config)
        .arg("--root")
        .arg(root);
    cmd
}

/// Runs `case` in a fresh plan repo and renders its golden.
fn run(case: &Case) -> String {
    let root = TempDir::new().expect("temp plan root");
    let config = TempDir::new().expect("temp config home");
    let state = TempDir::new().expect("temp state dir");
    let out = rdm(root.path(), config.path(), state.path())
        .arg("init")
        .current_dir(root.path())
        .output()
        .expect("run rdm init");
    assert!(
        out.status.success(),
        "rdm init failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    fs::write(root.path().join("rdm.toml"), CONFIG).expect("write rdm.toml");
    let mut files: Vec<(&str, &str)> = FILES.to_vec();
    files.extend(case.extra);
    for (path, text) in &files {
        let path = root.path().join(path);
        fs::create_dir_all(path.parent().expect("a file has a parent")).expect("create dir");
        fs::write(path, text).expect("write plan file");
    }

    let mut text = String::new();
    for args in &case.runs {
        let out = rdm(root.path(), config.path(), state.path())
            .args(args)
            .current_dir(root.path())
            .output()
            .expect("run rdm");
        let status = out
            .status
            .code()
            .map_or_else(|| "signal".to_string(), |code| code.to_string());
        text = format!(
            "$ rdm {}\nstatus: {status}\n--- stdout\n{}--- stderr\n{}",
            args.join(" "),
            String::from_utf8(out.stdout).expect("stdout is UTF-8"),
            String::from_utf8(out.stderr).expect("stderr is UTF-8"),
        );
    }
    if case.dump {
        let mut paths: Vec<&str> = files.iter().map(|(path, _)| *path).collect();
        paths.push("rdm.toml");
        paths.sort_unstable();
        for path in paths {
            let contents = fs::read_to_string(root.path().join(path)).expect("read back");
            text.push_str(&format!("--- file {path}\n{contents}"));
        }
    }
    text.replace(&root.path().display().to_string(), "<root>")
}

#[test]
fn output_matches_committed_goldens() {
    for case in cases() {
        let captured = run(&case);
        let path = expected_dir().join(format!("{}.txt", case.name));
        let committed = fs::read_to_string(&path).unwrap_or_default();
        assert!(
            captured == committed,
            "rdm migrate links output drifted from {}.\n--- captured ---\n{captured}\n--- committed ---\n{committed}\nIf the change is intentional, re-bless with:\n  {BLESS}\nand review `git diff tests/fixtures/migrate-render/expected/`.",
            path.display()
        );
    }
}

/// Rewrites the goldens from the binary. Run deliberately (see [`BLESS`]),
/// then review the diff.
#[test]
#[ignore = "writes tests/fixtures/migrate-render/expected/; run deliberately to re-bless"]
fn bless_migrate_render_goldens() {
    let dir = expected_dir();
    if dir.is_dir() {
        fs::remove_dir_all(&dir).expect("clear expected dir");
    }
    fs::create_dir_all(&dir).expect("create expected dir");
    for case in cases() {
        fs::write(dir.join(format!("{}.txt", case.name)), run(&case)).expect("write golden");
    }
}
