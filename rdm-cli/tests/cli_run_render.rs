//! `rdm run show` and `rdm run list` in their human, Markdown and table
//! formats, pinned byte for byte against goldens under
//! `tests/fixtures/run-render/expected/`.
//!
//! The runs are hand-written files with fixed ids and timestamps, so the
//! output does not depend on the clock. Stdout is a pipe, so the table
//! renders at its fixed fallback width. The goldens are written only by the
//! ignored [`bless_run_render_goldens`] case, which runs the binary.

use std::fs;
use std::path::{Path, PathBuf};

use assert_cmd::Command;
use tempfile::TempDir;

const BLESS: &str = "cargo nextest run -p rdm-cli --test cli_run_render --run-ignored only -E 'test(=bless_run_render_goldens)'";

/// A closed run with arguments, a provider-tagged round and two attempts of
/// one unit.
const CLOSED_ID: &str = "2026-09-24-1530-a1b2";
const CLOSED: &str = "---
id: 2026-09-24-1530-a1b2
project: test
driver: autopilot
roadmap: alpha
session_uuid: 0f3c9a1e-1111-4222-8333-444455556666
args: --from 1
status: closed
started: 2026-09-24T15:30:12.345Z
ended: 2026-09-24T16:40:00.001Z
stop_reason: all phases reviewed
units:
- unit: phase-1-one
  attempt: 1
  started: 2026-09-24T15:31:00Z
  ended: 2026-09-24T15:58:10Z
  outcome: rework
  rounds:
  - step: implement
    model: opus
    effort: medium
    round: 0
  - step: review
    model: sonnet
    effort: high
    round: 1
    provider: codex
- unit: phase-1-one
  attempt: 2
  started: 2026-09-24T15:59:02Z
  ended: 2026-09-24T16:20:44Z
  outcome: reviewed
---
";

/// A never-closed run with no session uuid and an open unit.
const OPEN_ID: &str = "2026-09-25-0900-c3d4";
const OPEN: &str = "---
id: 2026-09-25-0900-c3d4
project: test
driver: dispatch-phase
task: fix-bug
status: open
started: 2026-09-25T09:00:00Z
units:
- unit: fix-bug
  attempt: 1
  started: 2026-09-25T09:01:30.5Z
---
";

/// A closed run with no units, abandoned by its driver.
const EMPTY_ID: &str = "2026-09-26-1200-e5f6";
const EMPTY: &str = "---
id: 2026-09-26-1200-e5f6
project: test
driver: autopilot
roadmap: beta
session_uuid: 9a8b7c6d-1111-4222-8333-444455556666
status: abandoned
started: 2026-09-26T12:00:00Z
ended: 2026-09-26T12:05:00Z
stop_reason: interrupted
---
";

fn expected_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("rdm-cli has a parent directory")
        .join("tests/fixtures/run-render/expected")
}

/// `rdm` against `root`, with the host's plan-repo and session variables
/// cleared.
fn rdm(root: &Path, state: &Path) -> Command {
    let mut cmd = Command::cargo_bin("rdm").expect("rdm binary");
    cmd.env_remove("RDM_ROOT")
        .env_remove("RDM_PROJECT")
        .env_remove("CLAUDE_CODE_SESSION_ID")
        .env("RDM_SESSION", "cli-run-render-test")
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

/// The goldens, captured from the binary over a seeded plan repo.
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
    let runs = root.join("projects/test/runs");
    fs::create_dir_all(&runs).expect("create runs dir");
    for (id, body) in [(CLOSED_ID, CLOSED), (OPEN_ID, OPEN), (EMPTY_ID, EMPTY)] {
        fs::write(runs.join(format!("{id}.md")), body).expect("write run");
    }

    let mut out = Vec::new();
    for format in ["human", "markdown", "table"] {
        let list = stdout(
            root,
            state,
            &["run", "list", "--project", "test", "--format", format],
        );
        out.push((format!("list.{format}.txt"), list));
    }
    for format in ["human", "markdown"] {
        for (stem, id) in [
            ("closed", CLOSED_ID),
            ("open", OPEN_ID),
            ("empty", EMPTY_ID),
        ] {
            let show = stdout(
                root,
                state,
                &["run", "show", id, "--project", "test", "--format", format],
            );
            out.push((format!("show-{stem}.{format}.txt"), show));
        }
    }
    let empty = TempDir::new().expect("temp plan repo");
    stdout(empty.path(), state, &["init"]);
    stdout(
        empty.path(),
        state,
        &["project", "create", "test", "--title", "Test"],
    );
    for format in ["human", "markdown", "table"] {
        let list = stdout(
            empty.path(),
            state,
            &["run", "list", "--project", "test", "--format", format],
        );
        out.push((format!("list-none.{format}.txt"), list));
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
            "rdm run output drifted from {}.\n--- captured ---\n{captured}\n--- committed ---\n{committed}\nIf the change is intentional, re-bless with:\n  {BLESS}\nand review `git diff tests/fixtures/run-render/expected/`.",
            path.display()
        );
    }
}

/// Rewrites the goldens from the binary. Run deliberately (see [`BLESS`]),
/// then review the diff.
#[test]
#[ignore = "writes tests/fixtures/run-render/expected/; run deliberately to re-bless"]
fn bless_run_render_goldens() {
    fs::create_dir_all(expected_dir()).expect("create expected dir");
    for (name, text) in capture() {
        fs::write(expected_dir().join(name), text).expect("write golden");
    }
}
