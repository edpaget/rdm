//! Fixtures for tests that run rdm's JavaScript under Node and let it start
//! processes.
//!
//! - [`Root`]: a canonical per-test temp root with its own [`Sandbox`] (every
//!   `git`/`rdm` child a test spawns goes through it) and a `tmp/` that the
//!   Node host uses as `TMPDIR`, so the runtime's own temp dirs stay inside the
//!   test root.
//! - [`host`]: a [`Host`] whose Node child runs under the sandbox: the
//!   sandbox's removals (every inherited `RDM_*`, `REPO_REDIRECT_VARS`,
//!   `CODEX_HOME`, harness session variables) and variables (`HOME`, XDG,
//!   `/dev/null` git config, a fixed git identity), then the test's extras.
//!   Only the child's environment is ever set; the test's never is.
//! - [`Reaper`]: on drop, kills every process recorded under a fixture's
//!   `calls/<pid>/`, its group (the code under test starts each one
//!   `detached`, so pid = pgid) and the descendants it recorded, on every path
//!   including a failed assertion.
//!
//! A test binary includes `sandbox.rs` beside this file, as the module
//! `sandbox` of its crate.

#![allow(dead_code)]

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use rdm_devtools::workflow::{Host, HostConfig, JsError, WorkflowError};
use serde_json::Value;
use tempfile::TempDir;

use crate::sandbox::Sandbox;

/// The deadline [`host_config`] sets.
pub const HOST_TIMEOUT: Duration = Duration::from_secs(30);

/// A canonical per-test temp root.
pub struct Root {
    /// The canonical root path (symlinks resolved, so it compares equal to
    /// what the runtime's `realpath` checks produce).
    pub path: PathBuf,
    /// The isolated user context for every child.
    pub sandbox: Sandbox,
    dir: TempDir,
}

impl Root {
    /// A fresh root with `sandbox/` and `tmp/` under it.
    pub fn new() -> Self {
        let dir = TempDir::new().expect("temp root");
        let path = dir.path().canonicalize().expect("canonical temp root");
        let sandbox = Sandbox::new(&path.join("sandbox")).expect("sandbox");
        fs::create_dir_all(path.join("tmp")).expect("tmp dir");
        Self { path, sandbox, dir }
    }

    /// A path under the root.
    pub fn join(&self, rel: &str) -> PathBuf {
        self.path.join(rel)
    }

    /// Creates and returns a directory under the root.
    pub fn mkdir(&self, rel: &str) -> PathBuf {
        let p = self.join(rel);
        fs::create_dir_all(&p).expect("create fixture dir");
        p
    }

    /// `git` under the sandbox in `dir`, requiring success; trimmed stdout.
    pub fn git(&self, dir: &Path, args: &[&str]) -> String {
        self.sandbox
            .git(dir, args)
            .unwrap_or_else(|f| panic!("{f}"))
            .trim()
            .to_owned()
    }

    /// A git repo at `rel` on branch `main` with one commit of `seed`.
    pub fn seeded_repo(&self, rel: &str) -> PathBuf {
        let dir = self.mkdir(rel);
        self.git(&dir, &["init", "-q", "-b", "main"]);
        fs::write(dir.join("seed"), "seed").expect("seed file");
        self.git(&dir, &["add", "seed"]);
        self.git(&dir, &["commit", "-qm", "seed"]);
        dir
    }
}

/// A [`HostConfig`] for `root`: the sandbox, `TMPDIR` inside the root, the
/// binary's deadline, then `extra` (applied last, so it may re-set a key the
/// sandbox removes).
pub fn host_config(root: &Root, extra: &[(&str, OsString)]) -> HostConfig {
    let mut config = HostConfig::new().timeout(HOST_TIMEOUT);
    for key in Sandbox::removals() {
        config = config.env_remove(key);
    }
    for (key, value) in root.sandbox.vars() {
        config = config.env(key, value);
    }
    config = config.env("TMPDIR", root.join("tmp"));
    for (key, value) in extra {
        config = config.env(*key, value.clone());
    }
    config
}

/// Starts a [`Host`] for `root` (see [`host_config`]).
pub fn host(root: &Root, extra: &[(&str, OsString)]) -> Host {
    Host::start(&host_config(root, extra)).unwrap_or_else(|e| panic!("start the Node host: {e}"))
}

/// The JavaScript error in `r`, panicking on a value or an infrastructure
/// failure.
pub fn js_err(r: Result<Value, WorkflowError>, what: &str) -> JsError {
    match r {
        Ok(v) => panic!("{what}: expected a JavaScript rejection, got {v}"),
        Err(WorkflowError::Js(e)) => e,
        Err(e) => panic!("{what}: infrastructure failure: {e}"),
    }
}

/// The value in `r`, panicking with the JavaScript error or failure.
pub fn js_ok(r: Result<Value, WorkflowError>, what: &str) -> Value {
    r.unwrap_or_else(|e| panic!("{what}: {e}"))
}

/// Whether `pid` still exists (`kill -0`).
pub fn alive(pid: u32) -> bool {
    exists(&pid.to_string())
}

/// Whether a process is still in the process group `pgid`.
pub fn group_alive(pgid: u32) -> bool {
    exists(&format!("-{pgid}"))
}

fn exists(target: &str) -> bool {
    Command::new("kill")
        .args(["-0", "--", target])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// Sends `sig` (a `kill` signal name) to `target` (a pid, or `-pgid`).
pub fn signal(target: &str, sig: &str) {
    let _ = Command::new("kill")
        .args([&format!("-{sig}"), "--", target])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

/// Polls `cond` every 10 ms until it holds or `within` passes; returns
/// whether it held.
pub fn until(within: Duration, mut cond: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + within;
    loop {
        if cond() {
            return true;
        }
        if Instant::now() >= end {
            return false;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Polls until `pid` is gone, for at most `within`.
pub fn gone_within(pid: u32, within: Duration) -> bool {
    until(within, || !alive(pid))
}

/// Reads a pid file.
pub fn read_pid(path: &Path) -> Option<u32> {
    fs::read_to_string(path).ok()?.trim().parse().ok()
}

/// Kills every recorded fake group and descendant on drop.
pub struct Reaper {
    fixtures: Vec<PathBuf>,
    pid_files: Vec<PathBuf>,
}

impl Reaper {
    /// Guards the calls recorded under each of `fixtures`.
    pub fn new(fixtures: &[&Path]) -> Self {
        Self {
            fixtures: fixtures.iter().map(|p| p.to_path_buf()).collect(),
            pid_files: Vec::new(),
        }
    }

    /// Also kills the process named by `path` (and its group) on drop.
    pub fn pid_file(mut self, path: PathBuf) -> Self {
        self.pid_files.push(path);
        self
    }
}

impl Drop for Reaper {
    fn drop(&mut self) {
        let mut targets = Vec::new();
        for fixture in &self.fixtures {
            let Ok(entries) = fs::read_dir(fixture.join("calls")) else {
                continue;
            };
            for dir in entries.filter_map(Result::ok).map(|e| e.path()) {
                if let Some(pid) = dir
                    .file_name()
                    .and_then(|n| n.to_str())
                    .and_then(|n| n.parse::<u32>().ok())
                {
                    targets.push(pid);
                }
                for name in ["pid", "descendant", "child"] {
                    targets.extend(read_pid(&dir.join(name)));
                }
            }
        }
        targets.extend(self.pid_files.iter().filter_map(|p| read_pid(p)));
        for pid in targets {
            signal(&format!("-{pid}"), "KILL");
            signal(&pid.to_string(), "KILL");
        }
    }
}
