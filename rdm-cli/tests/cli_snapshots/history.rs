//! `rdm phase history` and `rdm task history`.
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
//!   has its revisions, in commit order though the last has an earlier date;
//! - roadmap `returned`, archived and then unarchived, so its phase's
//!   archive history ends in a removal that stays in the merged history.

use std::fs;

use crate::harness::{Case, Files, Suite, World, rdm};

const SUITE: Suite = Suite {
    name: "history",
    env: &[],
    template,
    masks: |world| world.mask_paths(&[("{plan}", "<root>")]),
};

/// The plan repo, written by hand and committed in the order of [`commits`].
fn template(world: &mut World, _: Files<'_>) {
    let git = |date: &str, args: &[&str]| {
        world.git("{plan}", date, args);
    };
    git("2026-02-01T09:00:00Z", &["init", "-q", "-b", "main"]);
    world.write_plan(
        "",
        &[
            ("rdm.toml", ""),
            (
                "projects/test/project.md",
                "---\nname: test\ntitle: Test\n---\n",
            ),
        ],
    );
    for (subject, date, changes) in commits() {
        for change in changes {
            let at = |path: &str| world.path("{plan}/projects/test").join(path);
            match change {
                Change::Write(path, text) => world.write_plan("projects/test", &[(path, &text)]),
                Change::Remove(path) => fs::remove_file(at(path)).expect("remove a plan file"),
                Change::Move(from, to) => {
                    let (from, to) = (at(from), at(to));
                    fs::create_dir_all(to.parent().expect("a directory has a parent"))
                        .expect("create the directory to move into");
                    let [from, to] = [from, to].map(|path| path.display().to_string());
                    git(date, &["mv", &from, &to]);
                }
            }
        }
        world.commit("{plan}", date, subject);
    }
}

/// A task file of `status`, with `extra` frontmatter lines appended.
fn task_file(title: &str, status: &str, extra: &str) -> String {
    format!(
        "---\nproject: test\ntitle: {title}\nstatus: {status}\npriority: medium\ncreated: 2026-02-01\n{extra}---\n\nThe {title} task.\n"
    )
}

/// A phase file numbered `number` of `status`, with `extra` frontmatter
/// lines appended.
fn phase_file(number: u32, title: &str, status: &str, extra: &str) -> String {
    format!(
        "---\nphase: {number}\ntitle: {title}\nstatus: {status}\n{extra}---\n\nThe {title} phase.\n"
    )
}

/// A roadmap file whose phases are `phases`.
fn roadmap_file(slug: &str, phases: &[&str]) -> String {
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
                Write("tasks/widget.md", task_file("widget", "open", "")),
                Write(
                    "roadmaps/moved/roadmap.md",
                    roadmap_file("moved", &["phase-1-core"]),
                ),
                Write(
                    "roadmaps/moved/phase-1-core.md",
                    phase_file(1, "core", "not-started", ""),
                ),
                Write(
                    "roadmaps/returned/roadmap.md",
                    roadmap_file("returned", &["phase-1-back"]),
                ),
                Write(
                    "roadmaps/returned/phase-1-back.md",
                    phase_file(1, "back", "not-started", ""),
                ),
            ],
        ),
        (
            "start work",
            "2026-02-02T10:00:00Z",
            vec![
                Write("tasks/widget.md", task_file("widget", "in-progress", "")),
                Write(
                    "roadmaps/moved/phase-1-core.md",
                    phase_file(1, "core", "in-progress", "difficulty: moderate\n"),
                ),
            ],
        ),
        (
            "an old format",
            "2026-02-03T10:00:00Z",
            vec![
                Write("tasks/widget.md", task_file("widget", "sideways", "")),
                Write(
                    "roadmaps/returned/phase-1-back.md",
                    phase_file(1, "back", "in-progress", ""),
                ),
            ],
        ),
        (
            "archive both roadmaps",
            "2026-02-04T10:00:00Z",
            vec![
                Move("roadmaps/moved", "archive/roadmaps/moved"),
                Move("roadmaps/returned", "archive/roadmaps/returned"),
                Write("tasks/gone.md", task_file("gone", "open", "")),
            ],
        ),
        (
            "finish",
            "2026-02-05T10:00:00Z",
            vec![
                Write("tasks/widget.md", task_file("widget", "done", "")),
                Write(
                    "archive/roadmaps/moved/phase-1-core.md",
                    phase_file(1, "core", "done", "difficulty: hard\n"),
                ),
                Write(
                    "archive/roadmaps/moved/phase-2-late.md",
                    phase_file(2, "late", "not-started", ""),
                ),
                Write(
                    "archive/roadmaps/returned/phase-1-back.md",
                    phase_file(1, "back", "blocked", ""),
                ),
            ],
        ),
        (
            "backdated",
            "2026-01-15T10:00:00Z",
            vec![
                Write(
                    "tasks/widget.md",
                    task_file("widget", "done", "tags:\n- late\n"),
                ),
                Write(
                    "archive/roadmaps/moved/phase-2-late.md",
                    phase_file(2, "late", "in-progress", ""),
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
                phase_file(1, "back", "in-progress", "difficulty: easy\n"),
            )],
        ),
    ]
}

/// Compares each command, by snapshot stem, in `human` and `json`.
fn check(commands: &[(&str, &[&str])]) {
    let mut cases = Vec::new();
    for (stem, args) in commands {
        for format in ["human", "json"] {
            let mut full = args.to_vec();
            full.extend_from_slice(&["--project", "test", "--format", format]);
            cases.push(Case::new(
                &format!("{stem}.{format}"),
                vec![rdm("{plan}", &full).into()],
            ));
        }
    }
    SUITE.check(&cases);
}

#[test]
fn task() {
    check(&[
        ("task-widget", &["task", "history", "widget"]),
        ("task-gone", &["task", "history", "gone"]),
        ("task-unknown", &["task", "history", "nope"]),
        // Slugs no task file can have: each is a task not found, like any
        // other unknown slug.
        ("task-slash-slug", &["task", "history", "a/b"]),
        ("task-empty-slug", &["task", "history", ""]),
    ]);
}

#[test]
fn phase() {
    check(&[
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
    ]);
}
