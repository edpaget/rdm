//! Builds the fixture and runs the 38-command `--format json`
//! inventory against it.
//!
//! The fixture is [`SeededPlan`] plus a code repo, then, in this order: one
//! submitted `request-changes` review on `task/fixture-task-open` (author
//! `fixture-bot`, one whole-document comment and one comment quoting "open
//! task" — so the review snapshots record both a null and a non-null
//! `current` placement), one worktree on the same task
//! (added from the code repo), and the implementation plan `fixture-plan`
//! implementing it, whose `plan create --format json` stdout is itself the
//! `plan-create` snapshot. `worktree list`/`current` run from inside the
//! worktree (from the bare code-repo root `current` prints `null`), then
//! `worktree remove` removes it from the code repo.
//!
//! The three `create` snapshots come after every read, so no other sees
//! what they create. The `guidance list`, `guidance show` and three `citation`
//! snapshots follow, over a code repo that gains two guidance documents, then a
//! document and the source files citing it, and becomes the project's source
//! only then. The `tour` snapshot is of one more commit to it, and the
//! `guidance units` one is taken after yet another.
//! `status`, `commit` and `discard` come last of all: an
//! uncaptured `rdm commit` first lands everything seeded so far (including the
//! review, whose file path is volatile), and each captured command then acts
//! on one deterministic mutation, so its output names only stable paths.
//!
//! One command accepts `--format json` but prints plain text regardless and
//! is not captured: `model resolve` (see `README.md`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::seeded_plan::{PROJECT, SeededPlan};
use crate::workflow_support::{Failure, infra};

/// One capture: the fixture it ran against (kept alive so its temp paths
/// can be redacted) and each command's raw stdout by name.
pub struct Capture {
    /// The fixture.
    pub fixture: SeededPlan,
    /// Raw stdout by snapshot name.
    pub raw: BTreeMap<String, String>,
}

/// Commits two guidance documents to `code` — one naming every key, one only
/// the required ones — and makes it the project's source.
fn seed_guidance(fixture: &SeededPlan, code: &Path) -> Result<(), Failure> {
    let dir = code.join("docs/guidance");
    std::fs::create_dir_all(&dir).map_err(infra)?;
    for (name, text) in [
        (
            "layout.md",
            "---\ntitle: Layout\nkind: premise\nstages: [plan, review]\n---\n\n\
             ### LAYOUT-1 — One crate per feature\n\nEach feature is its own crate.\n",
        ),
        (
            "testing.md",
            "---\ntitle: Testing\nkind: practice\nstages: [implement, review]\n\
             scope: [\"src/**\", tests/]\nreviewers: [tests]\n---\n\n\
             ### TDD-1 — Write the failing test first\n\nThen make it pass.\n\n\
             ### TDD-2 — Test behaviour\n\nNot the implementation.\n",
        ),
    ] {
        std::fs::write(dir.join(name), text).map_err(infra)?;
    }
    fixture.sandbox.git(code, &["add", "docs"])?;
    fixture
        .sandbox
        .git(code, &["commit", "--quiet", "-m", "docs: guidance"])?;
    let source = code.to_string_lossy().into_owned();
    fixture.ok(&["project", "update", PROJECT, "--source-repo", &source])?;
    Ok(())
}

/// Commits to `code` a document, a source file citing it — once where a
/// section is, once where none is — one no language definition reads and one
/// that does not parse.
fn seed_citations(fixture: &SeededPlan, code: &Path) -> Result<(), Failure> {
    std::fs::create_dir_all(code.join("src")).map_err(infra)?;
    for (path, text) in [
        (
            "docs/landing.md",
            "# Landing\n\n## Refuse a stale review\n\nNothing lands unreviewed.\n",
        ),
        (
            "src/land.rs",
            "impl Landing {\n    // docs/landing.md#refuse-a-stale-review\n    \
             // Compares the reviewed head with the branch tip.\n    \
             fn refuse() {}\n}\n\n// docs/landing.md#undo\nfn undo() {}\n",
        ),
        ("src/land.py", "# docs/landing.md#landing\n"),
        (
            "src/part.rs",
            "// docs/landing.md#undo\nfn a() {\n    let = ;\n}\n",
        ),
    ] {
        std::fs::write(code.join(path), text).map_err(infra)?;
    }
    fixture.sandbox.git(code, &["add", "docs", "src"])?;
    fixture
        .sandbox
        .git(code, &["commit", "--quiet", "-m", "feat: landing"])?;
    Ok(())
}

/// Commits to `code`, after [`seed_citations`], a change of a cited function,
/// of one whose citation is broken, of a section no code cites, and of a file
/// no language definition reads.
fn seed_change(fixture: &SeededPlan, code: &Path) -> Result<(), Failure> {
    for (path, text) in [
        (
            "docs/landing.md",
            "# Landing\n\nHow work lands.\n\n## Refuse a stale review\n\n\
             Nothing lands unreviewed.\n",
        ),
        (
            "src/land.rs",
            "impl Landing {\n    // docs/landing.md#refuse-a-stale-review\n    \
             // Compares the reviewed head with the branch tip.\n    \
             fn refuse() {\n        compare();\n    }\n}\n\n\
             // docs/landing.md#undo\nfn undo() {\n    revert();\n}\n",
        ),
        ("src/land.py", "# docs/landing.md#landing\nland()\n"),
    ] {
        std::fs::write(code.join(path), text).map_err(infra)?;
    }
    fixture.sandbox.git(code, &["add", "docs", "src"])?;
    fixture
        .sandbox
        .git(code, &["commit", "--quiet", "-m", "feat: compare"])?;
    Ok(())
}

/// Commits to `code`, after [`seed_change`], a file in the second directory
/// the guidance covers and one more change to the first.
fn seed_second_module(fixture: &SeededPlan, code: &Path) -> Result<(), Failure> {
    std::fs::create_dir_all(code.join("tests")).map_err(infra)?;
    for (path, text) in [
        ("tests/land.rs", "#[test]\nfn it_lands() {}\n"),
        (
            "src/land.py",
            "# docs/landing.md#landing\nland(once=True)\n",
        ),
    ] {
        std::fs::write(code.join(path), text).map_err(infra)?;
    }
    fixture.sandbox.git(code, &["add", "src", "tests"])?;
    fixture
        .sandbox
        .git(code, &["commit", "--quiet", "-m", "test: landing"])?;
    Ok(())
}

/// Builds a fresh fixture and captures what every command prints, raw.
pub fn capture() -> Result<Capture, Failure> {
    let fixture = SeededPlan::new(PROJECT)?.with_code_repo()?;
    let p = PROJECT;
    let mut raw = BTreeMap::new();

    let started: Value = fixture.json(&[
        "review",
        "start",
        "--on",
        "task/fixture-task-open",
        "--author",
        "fixture-bot",
        "--no-edit",
        "--project",
        p,
        "--format",
        "json",
    ])?;
    let review = started["id"]
        .as_str()
        .ok_or_else(|| Failure::Infra(format!("`rdm review start` printed no id: {started}")))?
        .to_owned();
    fixture.ok(&[
        "review",
        "comment",
        &review,
        "--body",
        "General feedback.",
        "--no-edit",
        "--project",
        p,
    ])?;
    fixture.ok(&[
        "review",
        "comment",
        &review,
        "--quote",
        "open task",
        "--body",
        "Name the task more precisely.",
        "--no-edit",
        "--project",
        p,
    ])?;
    fixture.ok(&[
        "review",
        "submit",
        &review,
        "--verdict",
        "request-changes",
        "--no-edit",
        "--project",
        p,
    ])?;

    let code = fixture.code()?.to_owned();
    let added = fixture.ok_in(
        &code,
        &[
            "worktree",
            "add",
            "task/fixture-task-open",
            "--project",
            p,
            "--format",
            "json",
        ],
    )?;
    let added: Value = serde_json::from_str(&added)
        .map_err(|e| Failure::Infra(format!("`rdm worktree add` json: {e}: {added}")))?;
    let worktree =
        PathBuf::from(added["path"].as_str().ok_or_else(|| {
            Failure::Infra(format!("`rdm worktree add` printed no path: {added}"))
        })?);
    if !worktree.is_dir() {
        return Err(Failure::Infra(format!(
            "`rdm worktree add` path {} is not a directory",
            worktree.display()
        )));
    }

    raw.insert(
        "plan-create".to_owned(),
        fixture.ok(&[
            "plan",
            "create",
            "fixture-plan",
            "--implements",
            "task/fixture-task-open",
            "--title",
            "Fixture Plan",
            "--body",
            "## Approach\n\nSeeded plan body.",
            "--no-edit",
            "--project",
            p,
            "--format",
            "json",
        ])?,
    );

    let commands: [(&str, Vec<&str>); 21] = [
        ("info", vec!["info", "--format", "json", "--project", p]),
        (
            "roadmap-list",
            vec!["roadmap", "list", "--format", "json", "--project", p],
        ),
        (
            "roadmap-show",
            vec![
                "roadmap",
                "show",
                "sample-roadmap",
                "--format",
                "json",
                "--project",
                p,
            ],
        ),
        (
            "phase-list",
            vec![
                "phase",
                "list",
                "--roadmap",
                "sample-roadmap",
                "--format",
                "json",
                "--project",
                p,
            ],
        ),
        (
            "phase-show",
            vec![
                "phase",
                "show",
                "1",
                "--roadmap",
                "sample-roadmap",
                "--format",
                "json",
                "--project",
                p,
            ],
        ),
        (
            "task-list",
            vec!["task", "list", "--format", "json", "--project", p],
        ),
        (
            "task-show",
            vec![
                "task",
                "show",
                "fixture-task-open",
                "--format",
                "json",
                "--project",
                p,
            ],
        ),
        ("list", vec!["list", "--format", "json", "--project", p]),
        (
            "search",
            vec!["search", "seed", "--format", "json", "--project", p],
        ),
        (
            "next",
            vec![
                "next",
                "--roadmap",
                "sample-roadmap",
                "--format",
                "json",
                "--project",
                p,
            ],
        ),
        ("tree", vec!["tree", "--format", "json", "--project", p]),
        ("describe", vec!["describe", "--format", "json"]),
        (
            "tag-list",
            vec!["tag", "list", "--format", "json", "--project", p],
        ),
        (
            "backlog-report",
            vec!["backlog", "report", "--format", "json", "--project", p],
        ),
        ("model-show", vec!["model", "show", "--format", "json"]),
        (
            "review-list",
            vec!["review", "list", "--format", "json", "--project", p],
        ),
        (
            "review-show",
            vec![
                "review",
                "show",
                &review,
                "--format",
                "json",
                "--project",
                p,
            ],
        ),
        (
            "review-requests",
            vec!["review", "requests", "--format", "json", "--project", p],
        ),
        (
            "plan-show",
            vec![
                "plan",
                "show",
                "fixture-plan",
                "--format",
                "json",
                "--project",
                p,
            ],
        ),
        (
            "plan-list",
            vec!["plan", "list", "--format", "json", "--project", p],
        ),
        (
            "verify-resolve",
            vec!["verify", "resolve", "--format", "json", "--project", p],
        ),
    ];
    for (name, args) in &commands {
        raw.insert((*name).to_owned(), fixture.ok(args)?);
    }
    raw.insert(
        "worktree-list".to_owned(),
        fixture.ok_in(&worktree, &["worktree", "list", "--format", "json"])?,
    );
    raw.insert(
        "worktree-current".to_owned(),
        fixture.ok_in(
            &worktree,
            &["worktree", "current", "--format", "json", "--project", p],
        )?,
    );
    raw.insert(
        "worktree-remove".to_owned(),
        fixture.ok_in(
            &code,
            &[
                "worktree",
                "remove",
                "task/fixture-task-open",
                "--format",
                "json",
                "--project",
                p,
            ],
        )?,
    );
    let creates: [(&str, Vec<&str>); 3] = [
        (
            "roadmap-create",
            vec![
                "roadmap",
                "create",
                "fixture-created-roadmap",
                "--title",
                "Fixture Created Roadmap",
                "--body",
                "Created by the golden capture.",
                "--no-edit",
                "--project",
                p,
                "--format",
                "json",
            ],
        ),
        (
            "phase-create",
            vec![
                "phase",
                "create",
                "created-phase",
                "--number",
                "1",
                "--roadmap",
                "fixture-created-roadmap",
                "--title",
                "Created Phase",
                "--body",
                "Created by the golden capture.",
                "--no-edit",
                "--project",
                p,
                "--format",
                "json",
            ],
        ),
        (
            "task-create",
            vec![
                "task",
                "create",
                "fixture-created-task",
                "--title",
                "Fixture Created Task",
                "--body",
                "Created by the golden capture.",
                "--no-edit",
                "--project",
                p,
                "--format",
                "json",
            ],
        ),
    ];
    for (name, args) in &creates {
        raw.insert((*name).to_owned(), fixture.ok(args)?);
    }

    seed_guidance(&fixture, &code)?;
    seed_citations(&fixture, &code)?;
    for verb in ["list", "show"] {
        raw.insert(
            format!("guidance-{verb}"),
            fixture.ok(&["guidance", verb, "--format", "json", "--project", p])?,
        );
    }
    for query in [
        &["to", "docs/landing.md#refuse-a-stale-review"][..],
        &["from", "src/land.rs"],
        &["list"],
    ] {
        let mut args = vec!["citation"];
        args.extend(query);
        args.extend(["--format", "json", "--project", p]);
        raw.insert(format!("citation-{}", query[0]), fixture.ok(&args)?);
    }
    seed_change(&fixture, &code)?;
    raw.insert(
        "tour".to_owned(),
        fixture.ok(&[
            "tour",
            "--base",
            "HEAD~1",
            "--format",
            "json",
            "--project",
            p,
        ])?,
    );
    seed_second_module(&fixture, &code)?;
    let mut units = vec!["guidance", "units", "--top", "2"];
    units.extend(["--format", "json", "--project", p]);
    raw.insert("guidance-units".to_owned(), fixture.ok(&units)?);

    // Land everything seeded so far, uncaptured, so the working-tree snapshots
    // below see only the one deterministic mutation each makes.
    fixture.ok(&["commit", "-m", "golden: land the seeded fixture"])?;
    let update = |slug: &'static str, status: &'static str| {
        fixture.ok(&[
            "task",
            "update",
            slug,
            "--status",
            status,
            "--no-edit",
            "--project",
            p,
        ])
    };
    update("fixture-task-open", "in-progress")?;
    raw.insert(
        "status".to_owned(),
        fixture.ok(&["status", "--format", "json"])?,
    );
    raw.insert(
        "commit".to_owned(),
        fixture.ok(&["commit", "-m", "golden: capture commit", "--format", "json"])?,
    );
    update("fixture-task-active", "done")?;
    raw.insert(
        "discard".to_owned(),
        fixture.ok(&["discard", "--force", "--format", "json"])?,
    );
    Ok(Capture { fixture, raw })
}
