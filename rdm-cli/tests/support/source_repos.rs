//! A plan repo and the git source repo of its project, for the commands that
//! read committed source.
//!
//! Included with `#[path = "support/source_repos.rs"] mod source_repos;`
//! beside `common/sandbox.rs`.

#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

use crate::sandbox;
use crate::sandbox::git_test_support::git;

/// A plan repo with project `demo`, whose source is a git repo beside it on
/// branch `main`.
pub struct Repos {
    plan: TempDir,
    /// Holds the source repo one level down, so a worktree beside it stays
    /// inside this directory.
    pub sources: TempDir,
    pub source: PathBuf,
    pub config: TempDir,
    command: &'static str,
}

impl Repos {
    /// The repos, with `files` committed to the source, for a test of `rdm
    /// <command>`.
    pub fn new(command: &'static str, files: &[(&str, &str)]) -> Repos {
        let sources = TempDir::new().unwrap();
        let source = sources.path().join("repo");
        std::fs::create_dir_all(&source).unwrap();
        git(&source, &["init", "-b", "main"]);
        let repos = Repos {
            plan: TempDir::new().unwrap(),
            sources,
            source,
            config: TempDir::new().unwrap(),
            command,
        };
        repos.commit(files);
        repos.ok(&["init"]);
        repos.ok(&["project", "create", "demo"]);
        let source = repos.source.to_str().unwrap();
        repos.ok(&["project", "update", "demo", "--source-repo", source]);
        repos
    }

    /// Commits `files`, path then content, to the source repo's checked-out
    /// branch; returns the commit's SHA.
    pub fn commit(&self, files: &[(&str, &str)]) -> String {
        commit(&self.source, files)
    }

    /// `rdm <args>`, to be run in `cwd`.
    pub fn command_in(&self, cwd: &Path, args: &[&str]) -> Command {
        let mut command = sandbox::Sandbox::detached().rdm();
        command
            .env("RDM_SESSION", "cli-source-test")
            .env("XDG_CONFIG_HOME", self.config.path())
            .env("XDG_STATE_HOME", self.config.path())
            .current_dir(cwd)
            .arg("--root")
            .arg(self.plan.path())
            .args(args);
        command
    }

    /// `rdm <args>` run in `cwd`: its exit code, stdout and stderr.
    pub fn run_in(&self, cwd: &Path, args: &[&str]) -> (Option<i32>, String, String) {
        let out = self.command_in(cwd, args).output().unwrap();
        (
            out.status.code(),
            String::from_utf8(out.stdout).unwrap(),
            String::from_utf8(out.stderr).unwrap(),
        )
    }

    /// `rdm <args>`, run outside both repos, asserting success: its stdout.
    pub fn ok(&self, args: &[&str]) -> String {
        let (code, stdout, stderr) = self.run_in(self.config.path(), args);
        assert_eq!(code, Some(0), "rdm {args:?}: {stderr}");
        stdout
    }

    /// The arguments of `rdm <command> <args> --project demo --format
    /// <format>`.
    pub fn args<'a>(&self, args: &[&'a str], format: &'a str) -> Vec<&'a str> {
        let mut all = vec![self.command];
        all.extend(args);
        all.extend(["--project", "demo", "--format", format]);
        all
    }

    /// `rdm <command> <args>` as text.
    pub fn text(&self, args: &[&str]) -> String {
        self.ok(&self.args(args, "human"))
    }

    /// `rdm <command> <args> --format json`.
    pub fn json(&self, args: &[&str]) -> Value {
        json_of(&self.ok(&self.args(args, "json")))
    }

    /// `rdm <command> <args>`, asserting it exits 1 and prints nothing on
    /// stdout; its stderr.
    pub fn refused(&self, args: &[&str]) -> String {
        let args = self.args(args, "human");
        let (code, stdout, stderr) = self.run_in(self.config.path(), &args);
        assert_eq!(code, Some(1), "rdm {args:?}: {stdout}{stderr}");
        assert_eq!(stdout, "", "rdm {args:?}");
        stderr
    }
}

/// Commits `files` in the checkout at `dir`; returns the commit's SHA.
pub fn commit(dir: &Path, files: &[(&str, &str)]) -> String {
    write(dir, files);
    git(dir, &["add", "--all"]);
    git(dir, &["commit", "-m", "change"]);
    head(dir)
}

/// The SHA of the commit checked out at `dir`.
pub fn head(dir: &Path) -> String {
    let head = git(dir, &["rev-parse", "HEAD"]);
    String::from_utf8(head.stdout).unwrap().trim().to_string()
}

pub fn write(dir: &Path, files: &[(&str, &str)]) {
    for (path, content) in files {
        let path = dir.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content).unwrap();
    }
}

pub fn json_of(stdout: &str) -> Value {
    serde_json::from_str(stdout).unwrap_or_else(|e| panic!("{e}: {stdout}"))
}

/// The characters that change the direction of text.
pub const DIRECTIONS: [char; 12] = [
    '\u{061c}', '\u{200e}', '\u{200f}', '\u{202a}', '\u{202b}', '\u{202c}', '\u{202d}', '\u{202e}',
    '\u{2066}', '\u{2067}', '\u{2068}', '\u{2069}',
];

/// `x<c>y` for each of [`DIRECTIONS`].
pub fn directions() -> String {
    DIRECTIONS.map(|c| format!("x{c}y")).join(" ")
}

/// [`directions`], written out.
pub fn directions_shown() -> String {
    DIRECTIONS
        .map(|c| format!("x\\u{{{:x}}}y", u32::from(c)))
        .join(" ")
}
