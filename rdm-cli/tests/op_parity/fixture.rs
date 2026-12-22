//! The template plan repo every parity row copies.
//!
//! It is built once, through the CLI, on [`SeededPlan`]'s sandbox (a fixed
//! `RDM_SESSION` and git identity), and committed in two commits — the
//! seed, then a body edit — so `--at` and `history` have something to show.
//! nextest runs every test in its own process, so the built template is
//! cached under `$TMPDIR/rdm-op-parity/<key>`, keyed by this test
//! binary and the `rdm` binary, and guarded by a file lock: the first
//! process to need it builds it and every other one reuses it. The code
//! repo inside it is shared read-only by every copy.
//!
//! What it holds, in project [`PROJECT`]:
//!
//! - the configured local source: [`code`], a git repo on `main`, with one
//!   guidance document;
//! - `sample-roadmap` (phases done, in-progress, not-started) and
//!   `second-roadmap` (phases of the remaining statuses, with difficulty,
//!   model tier, tags and bodies), which depends on `sample-roadmap`, and
//!   the archived `old-roadmap`, and `done-roadmap`, every phase done;
//! - tasks of every status, priority and several tags, with bodies that
//!   link items (markdown `[text](rdm:…)` links), one dangling, and a
//!   task (`code-task`) with code and commit links into [`code`];
//! - a draft plan implementing a task;
//! - `dispatch.verify` set for [`PROJECT`] only (`[projects.fbm]`);
//! - `min_rdm_version` set to this rdm's version.
//!
//! A second project, `other`, has no documents and no configuration of its
//! own.
//!
//! [`meta`] names the values a row needs that the template minted: the
//! `seed` commit (before the body edit) and `head`.

#![allow(dead_code)]

use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use serde_json::{Value, json};

use crate::seeded_plan::SeededPlan;
use crate::workflow_support::{Failure, infra};

/// The project every row uses.
pub const PROJECT: &str = "fbm";

/// A built template.
pub struct Template {
    /// The fixture root: `plan`, `code` and the sandbox directories.
    pub root: PathBuf,
    /// `<root>/plan`.
    pub plan: PathBuf,
    /// `<root>/code`, project [`PROJECT`]'s configured source.
    pub code: PathBuf,
    meta: BTreeMap<String, String>,
}

static TEMPLATE: OnceLock<Template> = OnceLock::new();

/// The template, built on first use (by this process or another).
pub fn template() -> &'static Template {
    TEMPLATE.get_or_init(|| load_or_build().unwrap_or_else(|f| panic!("op_parity fixture: {f}")))
}

/// The code repo every copy shares.
pub fn code() -> PathBuf {
    template().code.clone()
}

/// A value the template minted, by name.
pub fn meta(key: &str) -> String {
    template()
        .meta
        .get(key)
        .unwrap_or_else(|| panic!("the op_parity fixture records no `{key}`"))
        .clone()
}

/// Where built templates are cached: the system temp directory, never
/// under the checkout (`$CARGO_TARGET_TMPDIR` is inside it), because the
/// template is built by commands that read the git checkout they run in.
fn cache_dir() -> PathBuf {
    std::env::temp_dir().join("rdm-op-parity")
}

/// A key naming this test binary and the `rdm` binary, so a rebuild of
/// either rebuilds the template.
fn key() -> Result<String, Failure> {
    let mut hasher = DefaultHasher::new();
    for path in [
        std::env::current_exe().map_err(infra)?,
        PathBuf::from(crate::plan_fixture::rdm_bin()),
    ] {
        let meta = std::fs::metadata(&path).map_err(infra)?;
        path.hash(&mut hasher);
        meta.len().hash(&mut hasher);
        meta.modified().map_err(infra)?.hash(&mut hasher);
    }
    Ok(format!("{:016x}", hasher.finish()))
}

fn lock(path: &Path) -> Result<File, Failure> {
    OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)
        .map_err(infra)
}

fn load_or_build() -> Result<Template, Failure> {
    let cache = cache_dir();
    std::fs::create_dir_all(&cache).map_err(infra)?;
    let key = key()?;
    let dir = cache.join(&key);
    let guard = lock(&cache.join(format!("{key}.lock")))?;
    guard.lock().map_err(infra)?;
    let manifest = dir.join("template.json");
    if let Ok(text) = std::fs::read_to_string(&manifest) {
        return parse(&text);
    }
    prune(&cache, &key);
    if dir.exists() {
        std::fs::remove_dir_all(&dir).map_err(infra)?;
    }
    std::fs::create_dir_all(&dir).map_err(infra)?;
    let template = build(&dir)?;
    let text = json!({
        "root": template.root,
        "meta": template.meta,
    })
    .to_string();
    std::fs::write(&manifest, text).map_err(infra)?;
    Ok(template)
}

/// Removes the templates of other builds no process is using.
fn prune(cache: &Path, key: &str) {
    let Ok(entries) = std::fs::read_dir(cache) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(other) = name.strip_suffix(".lock") else {
            continue;
        };
        if other == key {
            continue;
        }
        if let Ok(file) = lock(&entry.path())
            && file.try_lock().is_ok()
        {
            let _ = std::fs::remove_dir_all(cache.join(other));
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

fn parse(text: &str) -> Result<Template, Failure> {
    let value: Value = serde_json::from_str(text).map_err(infra)?;
    let root = PathBuf::from(
        value["root"]
            .as_str()
            .ok_or_else(|| infra("template.json has no root"))?,
    );
    let meta = serde_json::from_value(value["meta"].clone()).map_err(infra)?;
    Ok(Template {
        plan: root.join("plan"),
        code: root.join("code"),
        root,
        meta,
    })
}

/// Runs each command, requiring success.
fn steps(fixture: &SeededPlan, commands: &[&[&str]]) -> Result<(), Failure> {
    for args in commands {
        fixture.ok(args)?;
    }
    Ok(())
}

fn head(fixture: &SeededPlan) -> Result<String, Failure> {
    Ok(fixture
        .sandbox
        .git(&fixture.plan, &["rev-parse", "HEAD"])?
        .trim()
        .to_string())
}

fn build(parent: &Path) -> Result<Template, Failure> {
    let fixture = SeededPlan::new_in(parent, PROJECT)?.with_code_repo()?;
    let code = fixture.code()?.to_path_buf();
    let code_arg = code.to_string_lossy().into_owned();
    cost_project(&fixture)?;
    let code_sha = code_commit(&fixture, &code)?;
    let p = PROJECT;
    steps(
        &fixture,
        &[
            &[
                "config",
                "set",
                "min_rdm_version",
                env!("CARGO_PKG_VERSION"),
            ],
            &["project", "update", p, "--source-repo", &code_arg],
            &["project", "create", "other", "--title", "Other Project"],
            &[
                "config",
                "set",
                "dispatch.verify",
                "bash scripts/ci.sh",
                "--project",
                p,
            ],
            &[
                "roadmap",
                "create",
                "second-roadmap",
                "--title",
                "Second Roadmap",
                "--priority",
                "high",
                "--tags",
                "core,ui",
                "--body",
                "Builds on [sample](rdm:roadmap/sample-roadmap).",
                "--no-edit",
                "--project",
                p,
            ],
            &[
                "roadmap",
                "depend",
                "second-roadmap",
                "--on",
                "sample-roadmap",
                "--project",
                p,
            ],
        ],
    )?;
    for (n, slug, difficulty, model, tags, status) in [
        ("1", "alpha", "easy", "small", "core", "done"),
        ("2", "beta", "moderate", "medium", "ui", "needs-review"),
        ("3", "gamma", "hard", "large", "core,ui", "reviewed"),
        ("4", "delta", "trivial", "small", "", "blocked"),
        ("5", "epsilon", "hard", "frontier", "core", "wont-fix"),
        ("6", "zeta", "moderate", "medium", "", "not-started"),
    ] {
        let title = format!("Phase {slug}");
        let body = format!("Phase {slug} body. See [open](rdm:task/fixture-task-open).");
        let mut create = vec![
            "phase",
            "create",
            slug,
            "--title",
            &title,
            "--number",
            n,
            "--difficulty",
            difficulty,
            "--model",
            model,
            "--body",
            &body,
            "--no-edit",
            "--roadmap",
            "second-roadmap",
            "--project",
            p,
        ];
        if !tags.is_empty() {
            create.extend(["--tags", tags]);
        }
        fixture.ok(&create)?;
        let mut update = vec![
            "phase",
            "update",
            n,
            "--status",
            status,
            "--no-edit",
            "--roadmap",
            "second-roadmap",
            "--project",
            p,
        ];
        if status == "blocked" {
            update.extend(["--reason", "waiting on upstream"]);
        }
        if status != "not-started" {
            fixture.ok(&update)?;
        }
    }
    steps(
        &fixture,
        &[
            &[
                "roadmap",
                "create",
                "old-roadmap",
                "--title",
                "Old Roadmap",
                "--body",
                "Finished long ago.",
                "--no-edit",
                "--project",
                p,
            ],
            &[
                "phase",
                "create",
                "only",
                "--title",
                "Only Phase",
                "--number",
                "1",
                "--body",
                "The only phase.",
                "--no-edit",
                "--roadmap",
                "old-roadmap",
                "--project",
                p,
            ],
            &[
                "phase",
                "update",
                "1",
                "--status",
                "done",
                "--no-edit",
                "--roadmap",
                "old-roadmap",
                "--project",
                p,
            ],
            &["roadmap", "archive", "old-roadmap", "--project", p],
        ],
    )?;
    for (slug, priority, tags, status, body) in [
        (
            "review-task",
            "high",
            "core,bug",
            "needs-review",
            "Awaiting review. Relates to [second](rdm:roadmap/second-roadmap).",
        ),
        (
            "reviewed-task",
            "critical",
            "core",
            "reviewed",
            "Reviewed. Dangling: [ghost](rdm:task/no-such-task).",
        ),
        ("dropped-task", "low", "", "wont-fix", "Dropped."),
        ("plain-task", "medium", "ui", "open", "Plain."),
    ] {
        let mut create = vec![
            "task",
            "create",
            slug,
            "--title",
            slug,
            "--priority",
            priority,
            "--body",
            body,
            "--no-edit",
            "--project",
            p,
        ];
        if !tags.is_empty() {
            create.extend(["--tags", tags]);
        }
        fixture.ok(&create)?;
        if status != "open" {
            fixture.ok(&[
                "task",
                "update",
                slug,
                "--status",
                status,
                "--no-edit",
                "--project",
                p,
            ])?;
        }
    }
    steps(
        &fixture,
        &[&[
            "plan",
            "create",
            "plain-task-plan",
            "--title",
            "Plain task plan",
            "--implements",
            "task/plain-task",
            "--body",
            "Do the plain thing.",
            "--no-edit",
            "--project",
            p,
        ]],
    )?;
    let mut meta = BTreeMap::new();
    let code_body = format!(
        "Touches [lib](rdm:src/src/lib.rs) and [gone](rdm:src/src/gone.rs), landed in \
         [the commit](rdm:src@{code_sha}). See [open](rdm:task/fixture-task-open)."
    );
    fixture.ok(&[
        "task",
        "create",
        "code-task",
        "--title",
        "Code task",
        "--body",
        &code_body,
        "--no-edit",
        "--project",
        p,
    ])?;
    meta.insert("code_sha".to_string(), code_sha);
    done_roadmap(&fixture)?;
    plans(&fixture, &mut meta)?;
    runs(&fixture, &mut meta)?;
    fixture.ok(&[
        "task",
        "create",
        "review-me",
        "--title",
        "Review me",
        "--body",
        "First line mentions alpha.\nSecond line mentions alpha.\nThird line is plain.\n",
        "--no-edit",
        "--project",
        p,
    ])?;
    let feature_sha = feature_commit(&fixture, &code)?;
    fixture.ok(&["commit", "-m", "seed: op_parity template"])?;
    let seed = head(&fixture)?;
    reviews(&fixture, &mut meta, &feature_sha)?;
    meta.insert("feature_sha".to_string(), feature_sha);
    steps(
        &fixture,
        &[
            &[
                "task",
                "update",
                "fixture-task-open",
                "--body",
                "An open task tagged bug, edited.",
                "--no-edit",
                "--project",
                p,
            ],
            &[
                "phase",
                "update",
                "2",
                "--body",
                "Phase beta body, edited.",
                "--no-edit",
                "--roadmap",
                "second-roadmap",
                "--project",
                p,
            ],
            &[
                "roadmap",
                "update",
                "second-roadmap",
                "--body",
                "Builds on [sample](rdm:roadmap/sample-roadmap). Edited.",
                "--no-edit",
                "--project",
                p,
            ],
            &[
                "plan",
                "update",
                "plain-task-plan",
                "--body",
                "Do the plain thing, edited.",
                "--no-edit",
                "--project",
                p,
            ],
        ],
    )?;
    fixture.ok(&["commit", "-m", "seed: op_parity body edits"])?;
    bare_reference(&fixture)?;
    let head = head(&fixture)?;
    let root = fixture.dir.keep();
    Ok(Template {
        plan: root.join("plan"),
        code,
        root,
        meta: {
            meta.insert("seed".to_string(), seed);
            meta.insert("head".to_string(), head);
            meta
        },
    })
}

/// An approved plan (`beta-plan`, approved by review `meta("plan_review")`)
/// and a superseded one (`plain-task-plan`, replaced by
/// `plain-task-plan-v2`).
fn plans(fixture: &SeededPlan, meta: &mut BTreeMap<String, String>) -> Result<(), Failure> {
    let p = PROJECT;
    fixture.ok(&[
        "plan",
        "create",
        "beta-plan",
        "--title",
        "Beta plan",
        "--implements",
        "phase/second-roadmap/2",
        "--body",
        "Plan the beta phase.",
        "--no-edit",
        "--project",
        p,
    ])?;
    let review = fixture.json(&[
        "--format",
        "json",
        "review",
        "start",
        "--on",
        "plan/beta-plan",
        "--no-edit",
        "--project",
        p,
    ])?;
    let id = review["id"]
        .as_str()
        .ok_or_else(|| infra(format!("review start printed no id: {review}")))?
        .to_string();
    fixture.ok(&[
        "review",
        "submit",
        &id,
        "--verdict",
        "approve",
        "--body",
        "Approved.",
        "--no-edit",
        "--project",
        p,
    ])?;
    meta.insert("plan_review".to_string(), id);
    fixture.ok(&[
        "plan",
        "create",
        "plain-task-plan-v2",
        "--title",
        "Plain task plan, take two",
        "--implements",
        "task/plain-task",
        "--supersedes",
        "plan/plain-task-plan",
        "--body",
        "Do the plain thing better.",
        "--no-edit",
        "--project",
        p,
    ])?;
    Ok(())
}

/// The checked-in fixtures under `tests/fixtures/`.
pub fn fixtures_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("rdm-cli has a parent directory")
        .join("tests/fixtures")
}

/// The Claude Code data directory of the checked-in transcript fixture,
/// read-only: what `CLAUDE_CONFIG_DIR` names for the cost rows.
pub fn claude_config_dir() -> PathBuf {
    fixtures_dir().join("cost-session/home/.claude")
}

/// Project `fixture`: the checked-in `cost-report` fixture's run records
/// for roadmap `demo`, whose sessions are in [`claude_config_dir`]. Copied
/// in and committed with git directly, before any staged change exists.
fn cost_project(fixture: &SeededPlan) -> Result<(), Failure> {
    let from = fixtures_dir().join("cost-report/plan/projects/fixture");
    copy(&from, &fixture.plan.join("projects/fixture"))?;
    fixture
        .sandbox
        .git(&fixture.plan, &["add", "projects/fixture"])?;
    fixture.sandbox.git(
        &fixture.plan,
        &[
            "commit",
            "--quiet",
            "-m",
            "seed: cost-report fixture project",
        ],
    )?;
    Ok(())
}

fn copy(from: &Path, to: &Path) -> Result<(), Failure> {
    std::fs::create_dir_all(to).map_err(infra)?;
    for entry in std::fs::read_dir(from).map_err(infra)? {
        let entry = entry.map_err(infra)?;
        let target = to.join(entry.file_name());
        if entry.file_type().map_err(infra)?.is_dir() {
            copy(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), &target).map_err(infra)?;
        }
    }
    Ok(())
}

fn run_id(value: &Value) -> Result<String, Failure> {
    value["id"]
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| infra(format!("no run id in {value}")))
}

/// Three runs on project [`PROJECT`]: `run_closed` (a closed run with a
/// unit and a round), `run_open` (open on `second-roadmap`, its one
/// unit ended) and `run_active` (open on task `review-task`, with an open
/// unit).
fn runs(fixture: &SeededPlan, meta: &mut BTreeMap<String, String>) -> Result<(), Failure> {
    let p = PROJECT;
    let record = |target: &[&str], session: &str| -> Result<String, Failure> {
        let mut args = vec![
            "--format",
            "json",
            "run",
            "record",
            "--driver",
            "autopilot",
            "--session-uuid",
            session,
            "--project",
            p,
        ];
        args.extend(target);
        run_id(&fixture.json(&args)?)
    };
    let closed = record(
        &["--roadmap", "second-roadmap"],
        "11111111-2222-4333-8444-555555555555",
    )?;
    steps(
        fixture,
        &[
            &[
                "run",
                "unit-start",
                &closed,
                "--unit",
                "phase-1-alpha",
                "--project",
                p,
            ],
            &[
                "run",
                "round",
                &closed,
                "--step",
                "implement",
                "--model",
                "opus",
                "--effort",
                "high",
                "--round",
                "1",
                "--project",
                p,
            ],
            &[
                "run",
                "unit-end",
                &closed,
                "--outcome",
                "reviewed",
                "--project",
                p,
            ],
            &[
                "run",
                "close",
                &closed,
                "--stop-reason",
                "all phases reviewed",
                "--project",
                p,
            ],
        ],
    )?;
    let open = record(
        &["--roadmap", "second-roadmap"],
        "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee",
    )?;
    steps(
        fixture,
        &[
            &[
                "run",
                "unit-start",
                &open,
                "--unit",
                "phase-2-beta",
                "--project",
                p,
            ],
            &[
                "run",
                "unit-end",
                &open,
                "--outcome",
                "rework",
                "--project",
                p,
            ],
        ],
    )?;
    let active = record(
        &["--task", "review-task"],
        "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee",
    )?;
    fixture.ok(&[
        "run",
        "unit-start",
        &active,
        "--unit",
        "review-task",
        "--project",
        p,
    ])?;
    meta.insert("run_closed".to_string(), closed);
    meta.insert("run_open".to_string(), open);
    meta.insert("run_active".to_string(), active);
    Ok(())
}

/// Commits `src/lib.rs` to the code repo; returns the commit's SHA.
fn code_commit(fixture: &SeededPlan, code: &Path) -> Result<String, Failure> {
    std::fs::create_dir_all(code.join("src")).map_err(infra)?;
    std::fs::write(
        code.join("src/lib.rs"),
        "pub fn answer() -> u32 {\n    42\n}\n",
    )
    .map_err(infra)?;
    std::fs::create_dir_all(code.join("docs/guidance")).map_err(infra)?;
    std::fs::write(
        code.join("docs/guidance/testing.md"),
        "---\ntitle: Testing\nkind: practice\nstages: [review]\nscope: [src/]\n\
         reviewers: [tests]\n---\n\n### TDD-1 — Test first\n\nWrite the test first.\n",
    )
    .map_err(infra)?;
    fixture.sandbox.git(code, &["add", "src/lib.rs", "docs"])?;
    fixture
        .sandbox
        .git(code, &["commit", "--quiet", "-m", "feat: the answer"])?;
    Ok(fixture
        .sandbox
        .git(code, &["rev-parse", "HEAD"])?
        .trim()
        .to_string())
}

/// Respells `plain-task-plan-v2`'s references bare, as an old rdm wrote
/// them, and commits that with git, so `migrate links` has work to do.
fn bare_reference(fixture: &SeededPlan) -> Result<(), Failure> {
    let rel = "projects/fbm/plans/plain-task-plan-v2.md";
    let path = fixture.plan.join(rel);
    let text = std::fs::read_to_string(&path).map_err(infra)?;
    let bare = text
        .replace(
            "implements: rdm:task/plain-task",
            "implements: task/plain-task",
        )
        .replace(
            "supersedes: rdm:plan/plain-task-plan",
            "supersedes: plan/plain-task-plan",
        );
    if bare == text {
        return Err(infra(format!("{rel} holds no rdm: reference to respell")));
    }
    std::fs::write(&path, bare).map_err(infra)?;
    fixture.sandbox.git(&fixture.plan, &["add", rel])?;
    fixture.sandbox.git(
        &fixture.plan,
        &["commit", "--quiet", "-m", "seed: a bare reference"],
    )?;
    Ok(())
}

/// `done-roadmap`: every phase done, so it can be archived without force.
fn done_roadmap(fixture: &SeededPlan) -> Result<(), Failure> {
    let p = PROJECT;
    steps(
        fixture,
        &[
            &[
                "roadmap",
                "create",
                "done-roadmap",
                "--title",
                "Done Roadmap",
                "--no-edit",
                "--project",
                p,
            ],
            &[
                "phase",
                "create",
                "finished",
                "--title",
                "Finished",
                "--number",
                "1",
                "--no-edit",
                "--roadmap",
                "done-roadmap",
                "--project",
                p,
            ],
            &[
                "phase",
                "update",
                "1",
                "--status",
                "done",
                "--no-edit",
                "--roadmap",
                "done-roadmap",
                "--project",
                p,
            ],
        ],
    )
}

/// A `feature` branch in the code repo, one commit past `main`, revising
/// `src/lib.rs`; returns that commit's SHA. The code repo is left on
/// `main`.
fn feature_commit(fixture: &SeededPlan, code: &Path) -> Result<String, Failure> {
    let git = |args: &[&str]| fixture.sandbox.git(code, args);
    git(&["checkout", "--quiet", "-b", "feature"])?;
    std::fs::write(
        code.join("src/lib.rs"),
        "pub fn answer() -> u32 {\n    // the answer, revised\n    43\n}\n",
    )
    .map_err(infra)?;
    git(&["commit", "--quiet", "-am", "feat: revise the answer"])?;
    let sha = git(&["rev-parse", "HEAD"])?.trim().to_string();
    git(&["checkout", "--quiet", "main"])?;
    Ok(sha)
}

/// The id of the review `args` (a `review start`) started.
fn start_review(fixture: &SeededPlan, args: &[&str]) -> Result<String, Failure> {
    let mut all = vec!["--format", "json", "review", "start"];
    all.extend(args);
    all.extend(["--no-edit", "--project", PROJECT]);
    let review = fixture.json(&all)?;
    review["id"]
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| infra(format!("review start printed no id: {review}")))
}

/// Reviews, started on the first template commit (their `created_commit`):
///
/// - `review_draft`: a draft on `task/review-me`, whose body repeats a
///   quote;
/// - `review_rc`: submitted `request-changes` on `task/review-task`, with a
///   quote, a line and a whole-document comment;
/// - `review_addressed`: on `roadmap/second-roadmap`, its comment resolved
///   and the review addressed;
/// - `review_roadmap_draft`: a draft on `roadmap/second-roadmap`, by
///   `fixture-author` (every other review's author is the sandbox's);
/// - `review_change`: a submitted `change/` review of `feature_sha`, with a
///   comment anchored in `src/lib.rs`, resolved `wont-fix`; and a draft
///   review of the same change with a whole-document comment, a commit-level
///   annotation of `feature_sha`.
fn reviews(
    fixture: &SeededPlan,
    meta: &mut BTreeMap<String, String>,
    feature_sha: &str,
) -> Result<(), Failure> {
    let p = PROJECT;
    let draft = start_review(fixture, &["--on", "task/review-me"])?;
    let rc = start_review(fixture, &["--on", "task/review-task"])?;
    steps(
        fixture,
        &[
            &[
                "review",
                "comment",
                &rc,
                "--quote",
                "Awaiting review",
                "--body",
                "Say what is awaited.",
                "--no-edit",
                "--project",
                p,
            ],
            &[
                "review",
                "comment",
                &rc,
                "--line",
                "1",
                "--body",
                "Line one is thin.",
                "--no-edit",
                "--project",
                p,
            ],
            &[
                "review",
                "comment",
                &rc,
                "--body",
                "Whole document.",
                "--no-edit",
                "--project",
                p,
            ],
            &[
                "review",
                "submit",
                &rc,
                "--verdict",
                "request-changes",
                "--no-edit",
                "--project",
                p,
            ],
        ],
    )?;
    let addressed = start_review(fixture, &["--on", "roadmap/second-roadmap"])?;
    steps(
        fixture,
        &[
            &[
                "review",
                "comment",
                &addressed,
                "--body",
                "Tighten the plan.",
                "--no-edit",
                "--project",
                p,
            ],
            &[
                "review",
                "submit",
                &addressed,
                "--verdict",
                "request-changes",
                "--no-edit",
                "--project",
                p,
            ],
            &[
                "review",
                "update",
                &addressed,
                "--comment",
                "1",
                "--status",
                "addressed",
                "--reply",
                "Tightened.",
                "--project",
                p,
            ],
            &[
                "review",
                "update",
                &addressed,
                "--state",
                "addressed",
                "--project",
                p,
            ],
        ],
    )?;
    let roadmap_draft = start_review(
        fixture,
        &[
            "--on",
            "roadmap/second-roadmap",
            "--author",
            "fixture-author",
        ],
    )?;
    let change_ref = format!("change/{feature_sha}");
    let change = start_review(
        fixture,
        &["--on", &change_ref, "--implements", "rdm:plan/beta-plan"],
    )?;
    steps(
        fixture,
        &[
            &[
                "review",
                "comment",
                &change,
                "--quote",
                "the answer, revised",
                "--path",
                "src/lib.rs",
                "--body",
                "Why revise it?",
                "--no-edit",
                "--project",
                p,
            ],
            &[
                "review",
                "submit",
                &change,
                "--verdict",
                "comment",
                "--no-edit",
                "--project",
                p,
            ],
            &[
                "review",
                "update",
                &change,
                "--comment",
                "1",
                "--status",
                "wont-fix",
                "--reply",
                "It is the right answer.",
                "--project",
                p,
            ],
        ],
    )?;
    // A draft review of the same change whose one comment is about the
    // change as a whole: a commit-level annotation of `feature_sha`.
    let change_draft = start_review(
        fixture,
        &["--on", &change_ref, "--implements", "rdm:plan/beta-plan"],
    )?;
    steps(
        fixture,
        &[&[
            "review",
            "comment",
            &change_draft,
            "--body",
            "The change as a whole.",
            "--no-edit",
            "--project",
            p,
        ]],
    )?;
    meta.insert("review_draft".to_string(), draft);
    meta.insert("review_rc".to_string(), rc);
    meta.insert("review_addressed".to_string(), addressed);
    meta.insert("review_roadmap_draft".to_string(), roadmap_draft);
    meta.insert("review_change".to_string(), change);
    Ok(())
}
