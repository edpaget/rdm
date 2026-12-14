//! `rdm phase history` and `rdm task history`, pinned byte for byte against
//! goldens under `tests/fixtures/history-render/expected/`.
//!
//! The plan repo's history is built with the `git` CLI under a fixed
//! identity and fixed dates, so its SHAs and dates are the same on every
//! machine. It holds:
//!
//! - task `widget` through `open` → `in-progress` → a revision whose status
//!   the model refuses → `done`, then a revision committed with an earlier
//!   date than the one before it, which a single-layout history keeps in
//!   commit order;
//! - task `gone`, created and later deleted;
//! - roadmap `moved`, archived by a commit and never brought back: its phase
//!   `phase-1-core` changes on both sides of the move, and its phase
//!   `phase-2-late` is created in the archive, so only the archive layout
//!   has its revisions, sorted by commit date;
//! - roadmap `returned`, archived and then unarchived, so its phase's
//!   archive history ends in a removal that stays in the merged history.
//!
//! Each golden records the command, the exit status, stdout and stderr. The
//! goldens are written only by the ignored [`bless_history_render_goldens`]
//! case, which runs the binary.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command as StdCommand;

use assert_cmd::Command;
use tempfile::TempDir;

const BLESS: &str = "cargo nextest run -p rdm-cli --test cli_history_render --run-ignored only -E 'test(=bless_history_render_goldens)'";

/// A task file of `status`, with `extra` frontmatter lines appended.
fn task(title: &str, status: &str, extra: &str) -> String {
    format!(
        "---\nproject: test\ntitle: {title}\nstatus: {status}\npriority: medium\ncreated: 2026-02-01\n{extra}---\n\nThe {title} task.\n"
    )
}

/// A phase file numbered `number` of `status`, with `extra` frontmatter
/// lines appended.
fn phase(number: u32, title: &str, status: &str, extra: &str) -> String {
    format!(
        "---\nphase: {number}\ntitle: {title}\nstatus: {status}\n{extra}---\n\nThe {title} phase.\n"
    )
}

/// A roadmap file whose phases are `phases`.
fn roadmap(slug: &str, phases: &[&str]) -> String {
    let mut text = format!("---\nproject: test\nroadmap: {slug}\ntitle: {slug}\nphases:\n");
    for stem in phases {
        text.push_str(&format!("- rdm:phase/{slug}/{stem}\n"));
    }
    text.push_str("---\n\nA roadmap.\n");
    text
}

/// One change to the plan repo's working tree.
enum Change {
    /// Write a file under `projects/test/`.
    Write(&'static str, String),
    /// Delete a file under `projects/test/`.
    Remove(&'static str),
    /// Move a directory under `projects/test/` with `git mv`.
    Move(&'static str, &'static str),
}

/// The commits building the plan repo's history: each commit's subject,
/// committer date and changes.
fn commits() -> Vec<(&'static str, &'static str, Vec<Change>)> {
    use Change::{Move, Remove, Write};
    vec![
        (
            "seed",
            "2026-02-01T10:00:00Z",
            vec![
                Write("tasks/widget.md", task("widget", "open", "")),
                Write(
                    "roadmaps/moved/roadmap.md",
                    roadmap("moved", &["phase-1-core"]),
                ),
                Write(
                    "roadmaps/moved/phase-1-core.md",
                    phase(1, "core", "not-started", ""),
                ),
                Write(
                    "roadmaps/returned/roadmap.md",
                    roadmap("returned", &["phase-1-back"]),
                ),
                Write(
                    "roadmaps/returned/phase-1-back.md",
                    phase(1, "back", "not-started", ""),
                ),
            ],
        ),
        (
            "start work",
            "2026-02-02T10:00:00Z",
            vec![
                Write("tasks/widget.md", task("widget", "in-progress", "")),
                Write(
                    "roadmaps/moved/phase-1-core.md",
                    phase(1, "core", "in-progress", "difficulty: moderate\n"),
                ),
            ],
        ),
        (
            "an old format",
            "2026-02-03T10:00:00Z",
            vec![
                Write("tasks/widget.md", task("widget", "sideways", "")),
                Write(
                    "roadmaps/returned/phase-1-back.md",
                    phase(1, "back", "in-progress", ""),
                ),
            ],
        ),
        (
            "archive both roadmaps",
            "2026-02-04T10:00:00Z",
            vec![
                Move("roadmaps/moved", "archive/roadmaps/moved"),
                Move("roadmaps/returned", "archive/roadmaps/returned"),
                Write("tasks/gone.md", task("gone", "open", "")),
            ],
        ),
        (
            "finish",
            "2026-02-05T10:00:00Z",
            vec![
                Write("tasks/widget.md", task("widget", "done", "")),
                Write(
                    "archive/roadmaps/moved/phase-1-core.md",
                    phase(1, "core", "done", "difficulty: hard\n"),
                ),
                Write(
                    "archive/roadmaps/moved/phase-2-late.md",
                    phase(2, "late", "not-started", ""),
                ),
                Write(
                    "archive/roadmaps/returned/phase-1-back.md",
                    phase(1, "back", "blocked", ""),
                ),
            ],
        ),
        (
            "backdated",
            "2026-01-15T10:00:00Z",
            vec![
                Write("tasks/widget.md", task("widget", "done", "tags:\n- late\n")),
                Write(
                    "archive/roadmaps/moved/phase-2-late.md",
                    phase(2, "late", "in-progress", ""),
                ),
            ],
        ),
        (
            "unarchive returned",
            "2026-02-07T10:00:00Z",
            vec![
                Move("archive/roadmaps/returned", "roadmaps/returned"),
                Remove("tasks/gone.md"),
            ],
        ),
        (
            "back at work",
            "2026-02-08T10:00:00Z",
            vec![Write(
                "roadmaps/returned/phase-1-back.md",
                phase(1, "back", "in-progress", "difficulty: easy\n"),
            )],
        ),
    ]
}

/// The command arguments pinned, by golden stem, each run in `human` and
/// `json`.
const CASES: &[(&str, &[&str])] = &[
    ("task-widget", &["task", "history", "widget"]),
    ("task-gone", &["task", "history", "gone"]),
    ("task-unknown", &["task", "history", "nope"]),
    // Slugs no task file can have: each is a task not found, like any
    // other unknown slug.
    ("task-slash-slug", &["task", "history", "a/b"]),
    ("task-empty-slug", &["task", "history", ""]),
    (
        "phase-archived-by-number",
        &["phase", "history", "1", "--roadmap", "moved"],
    ),
    (
        "phase-archive-only",
        &["phase", "history", "phase-2-late", "--roadmap", "moved"],
    ),
    (
        "phase-unarchived",
        &["phase", "history", "phase-1-back", "--roadmap", "returned"],
    ),
    (
        "phase-unknown",
        &["phase", "history", "9", "--roadmap", "moved"],
    ),
    // A stem no phase file can have: no revision touched it, so its
    // history is empty.
    (
        "phase-slash-stem",
        &["phase", "history", "x/y", "--roadmap", "moved"],
    ),
];

fn expected_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("rdm-cli has a parent directory")
        .join("tests/fixtures/history-render/expected")
}

/// `git` in `dir`, with a fixed identity, the given dates and no user or
/// system config.
fn git(dir: &Path, date: &str, args: &[&str]) {
    let out = StdCommand::new("git")
        .args(args)
        .current_dir(dir)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "Fixture")
        .env("GIT_AUTHOR_EMAIL", "fixture@example.com")
        .env("GIT_AUTHOR_DATE", date)
        .env("GIT_COMMITTER_NAME", "Fixture")
        .env("GIT_COMMITTER_EMAIL", "fixture@example.com")
        .env("GIT_COMMITTER_DATE", date)
        .output()
        .expect("run git");
    assert!(
        out.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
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
        .env("RDM_SESSION", "cli-history-render-test")
        .env("XDG_STATE_HOME", state)
        .env("XDG_CONFIG_HOME", config)
        .arg("--root")
        .arg(root);
    cmd
}

/// The plan repo: `projects/test` and `rdm.toml` written by hand, then
/// [`commits`] committed in order.
fn plan_repo(root: &Path) {
    let start = "2026-02-01T09:00:00Z";
    git(root, start, &["init", "-q", "-b", "main"]);
    fs::write(root.join("rdm.toml"), "").expect("write rdm.toml");
    let project = root.join("projects/test");
    fs::create_dir_all(&project).expect("create project dir");
    fs::write(
        project.join("project.md"),
        "---\nname: test\ntitle: Test\n---\n",
    )
    .expect("write project.md");
    for (subject, date, changes) in commits() {
        for change in changes {
            match change {
                Change::Write(path, text) => {
                    let path = project.join(path);
                    fs::create_dir_all(path.parent().expect("a file has a parent"))
                        .expect("create dir");
                    fs::write(path, text).expect("write plan file");
                }
                Change::Remove(path) => {
                    fs::remove_file(project.join(path)).expect("remove plan file");
                }
                Change::Move(from, to) => {
                    let to_path = project.join(to);
                    fs::create_dir_all(to_path.parent().expect("a dir has a parent"))
                        .expect("create dir");
                    git(
                        root,
                        date,
                        &[
                            "mv",
                            &format!("projects/test/{from}"),
                            &format!("projects/test/{to}"),
                        ],
                    );
                }
            }
        }
        git(root, date, &["add", "-A"]);
        git(root, date, &["commit", "-q", "-m", subject]);
    }
}

/// The goldens, captured from the binary over the committed plan repo.
fn capture() -> Vec<(String, String)> {
    let root = TempDir::new().expect("temp plan root");
    let config = TempDir::new().expect("temp config home");
    let state = TempDir::new().expect("temp state dir");
    plan_repo(root.path());

    let mut goldens = Vec::new();
    for (stem, args) in CASES {
        for format in ["human", "json"] {
            let mut full = args.to_vec();
            full.extend_from_slice(&["--project", "test", "--format", format]);
            let out = rdm(root.path(), config.path(), state.path())
                .args(&full)
                .current_dir(root.path())
                .output()
                .expect("run rdm");
            let status = out
                .status
                .code()
                .map_or_else(|| "signal".to_string(), |code| code.to_string());
            let text = format!(
                "$ rdm {}\nstatus: {status}\n--- stdout\n{}--- stderr\n{}",
                full.join(" "),
                String::from_utf8(out.stdout).expect("stdout is UTF-8"),
                String::from_utf8(out.stderr).expect("stderr is UTF-8"),
            );
            let text = text.replace(&root.path().display().to_string(), "<root>");
            goldens.push((format!("{stem}.{format}.txt"), text));
        }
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
            "rdm history output drifted from {}.\n--- captured ---\n{captured}\n--- committed ---\n{committed}\nIf the change is intentional, re-bless with:\n  {BLESS}\nand review `git diff tests/fixtures/history-render/expected/`.",
            path.display()
        );
    }
}

/// Rewrites the goldens from the binary. Run deliberately (see [`BLESS`]),
/// then review the diff.
#[test]
#[ignore = "writes tests/fixtures/history-render/expected/; run deliberately to re-bless"]
fn bless_history_render_goldens() {
    let dir = expected_dir();
    if dir.is_dir() {
        fs::remove_dir_all(&dir).expect("clear expected dir");
    }
    fs::create_dir_all(&dir).expect("create expected dir");
    for (name, text) in capture() {
        fs::write(dir.join(name), text).expect("write golden");
    }
}
