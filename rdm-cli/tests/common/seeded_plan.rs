//! A deterministic, seeded plan repo for the CLI-contract tests: the Rust
//! port of a retired shell fixture builder, used by the
//! `cli_snapshots` and `cli_loops` binaries.
//!
//! [`SeededPlan::new`] builds `<TempDir>/plan` through `CARGO_BIN_EXE_rdm
//! --root <plan>` with one seed commit: roadmap `sample-roadmap` with three
//! phases (done, in-progress, not-started) and the tasks
//! `fixture-task-{open,active,done}` (tagged `bug`/`ui`/`bug`, statuses
//! open/in-progress/done). [`SeededPlan::with_code_repo`] adds a git repo at
//! `<TempDir>/code` on `main` with one empty commit, so `rdm worktree` has a
//! base; its `code__worktrees/` sibling stays inside the same `TempDir`.
//! [`SeededPlan::unseeded`] stops before `rdm init`, for a test that seeds its
//! own plan.
//!
//! Every process runs under a [`Sandbox`] rooted in the same `TempDir`,
//! with an explicit `--root` and a fixed `RDM_SESSION`. A seed step that fails
//! returns a [`Failure`] naming the command.
//!
//! Two fixtures built on the same calendar day produce the same
//! `--format json` output once the volatile fields the `cli_snapshots`
//! redactor names are redacted; `cli_snapshots` is where that is asserted.
//!
//! Included with `#[path = "../common/seeded_plan.rs"] mod seeded_plan;`
//! next to `common/sandbox.rs` and `common/workflow_support.rs`.

#![allow(dead_code)]

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use serde_json::Value;
use tempfile::TempDir;

use crate::sandbox::Sandbox;
use crate::workflow_support::{Failure, infra};

/// The project every seeded plan uses unless a test names another.
pub const PROJECT: &str = "fixture-proj";

/// The `RDM_SESSION` every fixture process runs in.
pub const SESSION: &str = "fixture-seed";

/// A seeded plan repo and its sandboxed user context.
pub struct SeededPlan {
    /// The owning temp directory (the fixture root).
    pub dir: TempDir,
    /// `<dir>/plan`, the plan repo root.
    pub plan: PathBuf,
    /// The seeded project.
    pub project: String,
    /// The user context every process runs under.
    pub sandbox: Sandbox,
    /// `<dir>/code`, once [`SeededPlan::with_code_repo`] has run.
    pub code: Option<PathBuf>,
}

impl SeededPlan {
    /// Initializes `<TempDir>/plan` with `project` as its default project,
    /// seeds it and commits the seed.
    pub fn new(project: &str) -> Result<Self, Failure> {
        Self::seeded(TempDir::new().map_err(infra)?, project)
    }

    /// [`SeededPlan::new`], with the fixture root a fresh directory inside
    /// `parent` rather than the system temp directory.
    pub fn new_in(parent: &Path, project: &str) -> Result<Self, Failure> {
        Self::seeded(TempDir::new_in(parent).map_err(infra)?, project)
    }

    /// The fixture root and its sandbox around an empty `plan/`; the caller
    /// runs `init`, with or without `project` as the default.
    pub fn unseeded(project: &str) -> Result<Self, Failure> {
        Self::empty(TempDir::new().map_err(infra)?, project)
    }

    fn empty(dir: TempDir, project: &str) -> Result<Self, Failure> {
        let plan = dir.path().join("plan");
        std::fs::create_dir_all(&plan)?;
        let sandbox = Sandbox::new(dir.path())?;
        Ok(Self {
            dir,
            plan,
            project: project.to_owned(),
            sandbox,
            code: None,
        })
    }

    fn seeded(dir: TempDir, project: &str) -> Result<Self, Failure> {
        let fixture = Self::empty(dir, project)?;
        fixture.step(&["init", "--default-project", project])?;
        fixture.seed()?;
        fixture.step(&["commit", "-m", "seed: fixture data"])?;
        Ok(fixture)
    }

    fn seed(&self) -> Result<(), Failure> {
        let p = self.project.as_str();
        self.step(&[
            "roadmap",
            "create",
            "sample-roadmap",
            "--title",
            "Sample Roadmap",
            "--body",
            "A sample roadmap for exercising list/show/search/next/tree.",
            "--no-edit",
            "--project",
            p,
        ])?;
        for (slug, title, n, body) in [
            ("seed-one", "Seed One", "1", "First phase: already done."),
            ("seed-two", "Seed Two", "2", "Second phase: in progress."),
            ("seed-three", "Seed Three", "3", "Third phase: not started."),
        ] {
            self.step(&[
                "phase",
                "create",
                slug,
                "--title",
                title,
                "--number",
                n,
                "--body",
                body,
                "--no-edit",
                "--roadmap",
                "sample-roadmap",
                "--project",
                p,
            ])?;
        }
        for (n, status) in [("1", "done"), ("2", "in-progress")] {
            self.step(&[
                "phase",
                "update",
                n,
                "--status",
                status,
                "--no-edit",
                "--roadmap",
                "sample-roadmap",
                "--project",
                p,
            ])?;
        }
        for (slug, title, tag, body) in [
            (
                "fixture-task-open",
                "Fixture Task Open",
                "bug",
                "An open task tagged bug.",
            ),
            (
                "fixture-task-active",
                "Fixture Task Active",
                "ui",
                "An in-progress task tagged ui.",
            ),
            (
                "fixture-task-done",
                "Fixture Task Done",
                "bug",
                "A done task tagged bug.",
            ),
        ] {
            self.step(&[
                "task",
                "create",
                slug,
                "--title",
                title,
                "--tags",
                tag,
                "--body",
                body,
                "--no-edit",
                "--project",
                p,
            ])?;
        }
        for (slug, status) in [
            ("fixture-task-active", "in-progress"),
            ("fixture-task-done", "done"),
        ] {
            self.step(&[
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
        Ok(())
    }

    /// Adds `<dir>/code`: a git repo on `main` with one empty commit.
    pub fn with_code_repo(mut self) -> Result<Self, Failure> {
        let code = self.dir.path().join("code");
        std::fs::create_dir_all(&code).map_err(infra)?;
        self.sandbox
            .git(&code, &["init", "--quiet", "-b", "main"])?;
        self.disable_maintenance(&code)?;
        self.sandbox.git(
            &code,
            &["commit", "--quiet", "--allow-empty", "-m", "chore: initial"],
        )?;
        self.code = Some(code);
        Ok(self)
    }

    /// Turns off git's automatic maintenance in `repo`: `git commit` starts it
    /// in the background, where it can delete loose objects after the commit
    /// has returned.
    pub fn disable_maintenance(&self, repo: &Path) -> Result<(), Failure> {
        self.sandbox
            .git(repo, &["config", "maintenance.auto", "false"])?;
        Ok(())
    }

    /// The code repo; a [`Failure`] if [`SeededPlan::with_code_repo`] was
    /// not called.
    pub fn code(&self) -> Result<&Path, Failure> {
        self.code
            .as_deref()
            .ok_or_else(|| Failure::Infra("the fixture has no code repo".to_owned()))
    }

    /// `rdm --root <plan> <args>` under the sandbox, run from `cwd`.
    pub fn command_in(&self, cwd: &Path, args: &[&str]) -> Command {
        let mut cmd = self.sandbox.rdm();
        cmd.arg("--root")
            .arg(&self.plan)
            .args(args)
            .env("RDM_SESSION", SESSION)
            .current_dir(cwd);
        cmd
    }

    /// Runs `rdm <args>` from `cwd`, returning its output whatever the
    /// status.
    pub fn run_in(&self, cwd: &Path, args: &[&str]) -> Result<Output, Failure> {
        self.command_in(cwd, args)
            .output()
            .map_err(|e| Failure::Infra(format!("running rdm {args:?}: {e}")))
    }

    /// Runs `rdm <args>` from the fixture root.
    pub fn run(&self, args: &[&str]) -> Result<Output, Failure> {
        self.run_in(self.dir.path(), args)
    }

    /// Runs `rdm <args>` from `cwd`, requiring success; returns stdout. The
    /// failure names the command.
    pub fn ok_in(&self, cwd: &Path, args: &[&str]) -> Result<String, Failure> {
        stdout(args, &self.run_in(cwd, args)?)
    }

    /// Runs `rdm <args>` from the fixture root, requiring success.
    pub fn ok(&self, args: &[&str]) -> Result<String, Failure> {
        self.ok_in(self.dir.path(), args)
    }

    fn step(&self, args: &[&str]) -> Result<(), Failure> {
        self.ok(args)
            .map(drop)
            .map_err(|f| Failure::Infra(format!("seed step failed: {f}")))
    }

    /// Runs `rdm <args>` from the fixture root with `body` on stdin, requiring
    /// success.
    pub fn ok_stdin(&self, args: &[&str], body: &str) -> Result<String, Failure> {
        let mut child = self
            .command_in(self.dir.path(), args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let mut stdin = child.stdin.take().ok_or_else(|| infra("no stdin pipe"))?;
        stdin.write_all(body.as_bytes())?;
        drop(stdin);
        stdout(args, &child.wait_with_output()?)
    }

    /// Runs `rdm <args>` (which must include `--format json`) from the fixture
    /// root and parses stdout.
    pub fn json(&self, args: &[&str]) -> Result<Value, Failure> {
        self.json_in(self.dir.path(), args)
    }

    /// Like [`SeededPlan::json`], from `cwd`.
    pub fn json_in(&self, cwd: &Path, args: &[&str]) -> Result<Value, Failure> {
        let text = self.ok_in(cwd, args)?;
        serde_json::from_str(&text)
            .map_err(|e| Failure::Infra(format!("`rdm {}` json: {e}: {text}", args.join(" "))))
    }

    /// `git <args>` in `dir` under the sandbox; returns trimmed stdout.
    pub fn git(&self, dir: &Path, args: &[&str]) -> Result<String, Failure> {
        Ok(self.sandbox.git(dir, args)?.trim().to_owned())
    }

    /// The plan repo's HEAD.
    pub fn head(&self) -> Result<String, Failure> {
        self.git(&self.plan, &["rev-parse", "HEAD"])
    }
}

/// The stdout of `rdm <args>`; the failure names the command.
fn stdout(args: &[&str], out: &Output) -> Result<String, Failure> {
    if !out.status.success() {
        return Err(Failure::Infra(format!(
            "`rdm {}` failed ({:?}): {}",
            args.join(" "),
            out.status.code(),
            String::from_utf8_lossy(&out.stderr)
        )));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}
