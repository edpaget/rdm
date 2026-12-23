//! How every `rdm-cli` test starts `rdm` or `git`: with the variables the
//! caller's shell, hook or harness exports removed, and the user's config,
//! data, state and cache directories replaced.
//!
//! - [`rdm`] runs the binary with nothing to read outside what the test names.
//! - [`Sandbox`] gives a test real user directories of its own.
//! - [`git_test_support`] runs `git`.
//!
//! A test about one of these variables sets it on top of the command it gets.
//!
//! Included with `#[path = "common/sandbox.rs"] mod sandbox;` from the root of
//! each test binary, so `common/` and `support/` files name it as
//! `crate::sandbox`.

#![allow(dead_code)]

use std::ffi::{OsStr, OsString};
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

#[path = "../../../rdm-git/src/git_test_support.rs"]
pub mod git_test_support;

/// The fixed git identity sandboxed processes commit as.
pub const SANDBOX_GIT_NAME: &str = "fixture-bot";
/// The fixed git email sandboxed processes commit as.
pub const SANDBOX_GIT_EMAIL: &str = "fixture@example.invalid";

/// The binary under test.
pub fn rdm_bin() -> &'static str {
    env!("CARGO_BIN_EXE_rdm")
}

/// The binary under test in a [`Sandbox::detached`] environment.
pub fn rdm() -> assert_cmd::Command {
    assert_cmd::Command::from_std(Sandbox::detached().rdm())
}

/// [`rdm`], reading the machine's global and system git config.
///
/// For the gate, verify, worktree and change review tests: whoever runs them
/// under an unusual git config finds out if rdm's own git calls trust it.
pub fn rdm_with_host_git_config() -> assert_cmd::Command {
    let mut cmd = rdm();
    let global = std::env::var_os("GIT_CONFIG_GLOBAL").or_else(|| {
        std::env::var_os("HOME").map(|home| Path::new(&home).join(".gitconfig").into_os_string())
    });
    if let Some(path) = global {
        cmd.env("GIT_CONFIG_GLOBAL", path);
    }
    match std::env::var_os("GIT_CONFIG_SYSTEM") {
        Some(path) => cmd.env("GIT_CONFIG_SYSTEM", path),
        None => cmd.env_remove("GIT_CONFIG_SYSTEM"),
    };
    cmd
}

/// An isolated user context for a process a test spawns: its own `HOME` and
/// `XDG_{CONFIG,DATA,STATE,CACHE}_HOME`, no inherited `RDM_*`, `CODEX_HOME`,
/// `CLAUDE_CONFIG_DIR`, or harness session variable (`CLAUDE_CODE_SESSION_ID`,
/// `CLAUDE_SESSION_ID` — either would silently move a bare `rdm` from rung 2
/// to rung 3), no repo-redirecting git variable, global/system git config
/// pointed at `/dev/null`, and a fixed git identity. Everything goes on the
/// child [`Command`]; the test process's own environment is never touched.
#[derive(Clone, Debug)]
pub struct Sandbox {
    /// `HOME`.
    pub home: PathBuf,
    /// `XDG_CONFIG_HOME`.
    pub xdg_config: PathBuf,
    /// `XDG_DATA_HOME`.
    pub xdg_data: PathBuf,
    /// `XDG_STATE_HOME`.
    pub xdg_state: PathBuf,
    /// `XDG_CACHE_HOME`.
    pub xdg_cache: PathBuf,
}

impl Sandbox {
    /// Creates `home`, `xdg-config`, `xdg-data`, `xdg-state` and `xdg-cache`
    /// under `parent` (a directory the test owns).
    pub fn new(parent: &Path) -> io::Result<Self> {
        let sandbox = Self::under(parent);
        for dir in [
            &sandbox.home,
            &sandbox.xdg_config,
            &sandbox.xdg_data,
            &sandbox.xdg_state,
            &sandbox.xdg_cache,
        ] {
            std::fs::create_dir_all(dir)?;
        }
        Ok(sandbox)
    }

    /// A sandbox whose directories cannot exist, for a test with no directory
    /// to offer: nothing can be read from or written to them.
    pub fn detached() -> Self {
        Self::under(Path::new("/dev/null/nonexistent"))
    }

    fn under(parent: &Path) -> Self {
        Self {
            home: parent.join("home"),
            xdg_config: parent.join("xdg-config"),
            xdg_data: parent.join("xdg-data"),
            xdg_state: parent.join("xdg-state"),
            xdg_cache: parent.join("xdg-cache"),
        }
    }

    /// The variables [`Sandbox::apply`] removes.
    pub fn removals() -> Vec<OsString> {
        let mut keys: Vec<OsString> = std::env::vars_os()
            .map(|(k, _)| k)
            .filter(|k| k.to_string_lossy().starts_with("RDM_"))
            .collect();
        keys.extend(git_test_support::repo_redirect_removals());
        keys.extend(
            [
                "CODEX_HOME",
                "CLAUDE_CONFIG_DIR",
                "CLAUDE_CODE_SESSION_ID",
                "CLAUDE_SESSION_ID",
            ]
            .map(OsString::from),
        );
        keys
    }

    /// The variables [`Sandbox::apply`] sets.
    pub fn vars(&self) -> Vec<(&'static str, OsString)> {
        vec![
            ("HOME", self.home.clone().into()),
            ("XDG_CONFIG_HOME", self.xdg_config.clone().into()),
            ("XDG_DATA_HOME", self.xdg_data.clone().into()),
            ("XDG_STATE_HOME", self.xdg_state.clone().into()),
            ("XDG_CACHE_HOME", self.xdg_cache.clone().into()),
            ("GIT_CONFIG_GLOBAL", "/dev/null".into()),
            ("GIT_CONFIG_SYSTEM", "/dev/null".into()),
            ("GIT_AUTHOR_NAME", SANDBOX_GIT_NAME.into()),
            ("GIT_AUTHOR_EMAIL", SANDBOX_GIT_EMAIL.into()),
            ("GIT_COMMITTER_NAME", SANDBOX_GIT_NAME.into()),
            ("GIT_COMMITTER_EMAIL", SANDBOX_GIT_EMAIL.into()),
        ]
    }

    /// Applies the sandbox to `cmd`.
    pub fn apply<'c>(&self, cmd: &'c mut Command) -> &'c mut Command {
        for key in Self::removals() {
            cmd.env_remove(key);
        }
        cmd.envs(self.vars())
    }

    /// `program` under the sandbox.
    pub fn command(&self, program: impl AsRef<OsStr>) -> Command {
        let mut cmd = Command::new(program);
        self.apply(&mut cmd);
        cmd
    }

    /// `program` with only `PATH` and [`Sandbox::vars`] in its environment.
    pub fn cleared_command(&self, program: impl AsRef<OsStr>) -> Command {
        let mut cmd = Command::new(program);
        cmd.env_clear();
        if let Some(path) = std::env::var_os("PATH") {
            cmd.env("PATH", path);
        }
        cmd.envs(self.vars());
        cmd
    }

    /// The binary under test under the sandbox.
    pub fn rdm(&self) -> Command {
        self.command(rdm_bin())
    }

    /// `git` under the sandbox in `dir`, requiring success; returns stdout.
    pub fn git(&self, dir: &Path, args: &[&str]) -> io::Result<String> {
        let out = self.command("git").args(args).current_dir(dir).output()?;
        if !out.status.success() {
            return Err(io::Error::other(format!(
                "git {args:?} in {} failed: {}",
                dir.display(),
                String::from_utf8_lossy(&out.stderr)
            )));
        }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }
}
