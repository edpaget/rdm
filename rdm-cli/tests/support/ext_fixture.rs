//! The harness for tests that run `rdm` with trusted executable extensions:
//! a seeded plan repo, an isolated `HOME` and XDG config, cache and data
//! directories, and copies of the `rdm-devtools-ext-fixture` executable,
//! each with its own scenario and start log.

#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use assert_cmd::Command;
use rdm_devtools::ext_fixture::Scenario;
use serde_json::Value;
use tempfile::TempDir;

/// The fixture executable extension, which the workspace build puts next to
/// `rdm`.
pub fn fixture_exe() -> PathBuf {
    let exe = Path::new(env!("CARGO_BIN_EXE_rdm")).with_file_name(format!(
        "rdm-devtools-ext-fixture{}",
        std::env::consts::EXE_SUFFIX
    ));
    assert!(
        exe.is_file(),
        "{} is missing — build it with `cargo build -p rdm-devtools --bin \
         rdm-devtools-ext-fixture` (the workspace `cargo nextest run` builds it)",
        exe.display()
    );
    exe
}

/// A plan repo with project `p`, a roadmap `r` with phase 1 and a task `t`,
/// all committed, and a directory holding an isolated `home/`, `config/`,
/// `cache/`, `data/` and `bin/`.
pub struct Fixture {
    pub root: TempDir,
    pub base: TempDir,
}

impl Fixture {
    pub fn new() -> Fixture {
        let fx = Fixture {
            root: TempDir::new().unwrap(),
            base: TempDir::new().unwrap(),
        };
        for dir in ["home", "config", "cache", "data", "bin"] {
            fs::create_dir_all(fx.dir(dir)).unwrap();
        }
        fx.run_ok(&["init"]);
        fx.run_ok(&["project", "create", "p"]);
        fx.run_ok(&[
            "roadmap",
            "create",
            "r",
            "--title",
            "R",
            "--body",
            "Road.",
            "--no-edit",
            "--project",
            "p",
        ]);
        fx.run_ok(&[
            "phase",
            "create",
            "one",
            "--title",
            "One",
            "--number",
            "1",
            "--body",
            "Phase.",
            "--no-edit",
            "--roadmap",
            "r",
            "--project",
            "p",
        ]);
        fx.run_ok(&[
            "task",
            "create",
            "t",
            "--title",
            "T",
            "--body",
            "Task.",
            "--no-edit",
            "--project",
            "p",
        ]);
        fx.run_ok(&["commit", "-m", "seed"]);
        fx
    }

    pub fn dir(&self, name: &str) -> PathBuf {
        self.base.path().join(name)
    }

    /// `rdm --root <repo>`, isolated from the real user config and cache.
    pub fn rdm(&self) -> Command {
        self.rdm_at(self.root.path())
    }

    /// `rdm --root <root>`, isolated as [`rdm`](Fixture::rdm) is.
    pub fn rdm_at(&self, root: &Path) -> Command {
        let mut cmd = Command::cargo_bin("rdm").unwrap();
        cmd.env_remove("RDM_ROOT")
            .env_remove("RDM_PROJECT")
            .env_remove("RDM_FORMAT")
            .env("HOME", self.dir("home"))
            .env("XDG_CONFIG_HOME", self.dir("config"))
            .env("XDG_CACHE_HOME", self.dir("cache"))
            .env("XDG_DATA_HOME", self.dir("data"))
            .env("GIT_AUTHOR_NAME", "test")
            .env("GIT_AUTHOR_EMAIL", "test@test.com")
            .env("GIT_COMMITTER_NAME", "test")
            .env("GIT_COMMITTER_EMAIL", "test@test.com")
            .timeout(Duration::from_secs(60))
            .arg("--root")
            .arg(root);
        cmd
    }

    /// [`rdm`](Fixture::rdm) with `bin/` first on `PATH`.
    pub fn rdm_with_bin_on_path(&self) -> Command {
        let mut cmd = self.rdm();
        let path = std::env::var_os("PATH").unwrap_or_default();
        let mut dirs = vec![self.dir("bin")];
        dirs.extend(std::env::split_paths(&path));
        cmd.env("PATH", std::env::join_paths(dirs).unwrap());
        cmd
    }

    /// Runs `args`, asserting success, and returns stdout.
    pub fn run_ok(&self, args: &[&str]) -> String {
        let out = self.rdm().args(args).output().unwrap();
        assert!(
            out.status.success(),
            "rdm {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    }

    /// Runs `args`, asserting success, and parses stdout as JSON.
    pub fn run_json(&self, args: &[&str]) -> Value {
        let stdout = self.run_ok(args);
        serde_json::from_str(&stdout).unwrap_or_else(|err| panic!("{args:?}: {err}: {stdout}"))
    }

    /// Copies the fixture into `bin/<file>` and writes `scenario` as its
    /// sidecar, with its start log at `bin/<file>.log`.
    pub fn install(&self, file: &str, scenario: Scenario) -> PathBuf {
        let exe = self.dir("bin").join(file);
        fs::copy(fixture_exe(), &exe).unwrap();
        write_scenario(&exe, scenario);
        exe
    }

    /// The global config file.
    pub fn global_config(&self) -> PathBuf {
        self.dir("config").join("rdm").join("config.toml")
    }

    /// Writes the global config file.
    pub fn write_global(&self, toml: &str) {
        fs::create_dir_all(self.global_config().parent().unwrap()).unwrap();
        fs::write(self.global_config(), toml).unwrap();
    }

    /// Replaces what an earlier call appended to the repo's `rdm.toml` with
    /// `toml`.
    pub fn set_rdm_toml_extra(&self, toml: &str) {
        const MARK: &str = "# --- test extra ---\n";
        let path = self.root.path().join("rdm.toml");
        let contents = fs::read_to_string(&path).unwrap();
        let kept = contents.split(MARK).next().unwrap();
        fs::write(path, format!("{kept}{MARK}{toml}")).unwrap();
    }

    /// The names of the operations `op list --format json` lists.
    pub fn operations(&self) -> Vec<(String, String)> {
        let list = self.run_json(&["op", "list", "--format", "json"]);
        list["operations"]
            .as_array()
            .unwrap()
            .iter()
            .map(|op| {
                (
                    op["name"].as_str().unwrap().to_string(),
                    op["extension"].as_str().unwrap().to_string(),
                )
            })
            .collect()
    }
}

/// Writes `scenario`, with its start log beside `exe`, as `exe`'s sidecar.
pub fn write_scenario(exe: &Path, scenario: Scenario) {
    let scenario = Scenario {
        start_log: Some(log_of(exe)),
        ..scenario
    };
    fs::write(
        Scenario::sidecar(exe),
        serde_json::to_string_pretty(&scenario).unwrap(),
    )
    .unwrap();
}

/// The start log of the fixture installed at `exe`.
pub fn log_of(exe: &Path) -> PathBuf {
    let mut path = exe.as_os_str().to_owned();
    path.push(".log");
    PathBuf::from(path)
}

/// How many times the fixture at `exe` started.
pub fn starts(exe: &Path) -> usize {
    fs::read_to_string(log_of(exe))
        .unwrap_or_default()
        .lines()
        .filter(|line| line.starts_with("start "))
        .count()
}

/// A scenario of extension `name` at `version`.
pub fn versioned(name: &str, version: &str) -> Scenario {
    Scenario {
        version: Some(version.to_string()),
        ..Scenario::new(name)
    }
}

pub fn path_str(path: &Path) -> &str {
    path.to_str().unwrap()
}
