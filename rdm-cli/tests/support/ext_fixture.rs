//! The harness for tests that run `rdm` with trusted executable extensions:
//! a seeded plan repo, a [`Sandbox`], and copies of the
//! `rdm-devtools-ext-fixture` executable, each with its own scenario and start
//! log.

#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use assert_cmd::Command;
use rdm_devtools::ext_fixture::Scenario;
use rdm_host::{FieldReference, FieldSpec};
use serde_json::{Value, json};
use tempfile::TempDir;

use crate::sandbox::Sandbox;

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
/// all committed, and a directory holding the sandbox's `home/`, `config/`,
/// `data/`, `state/` and `cache/`, and a `bin/`.
pub struct Fixture {
    pub root: TempDir,
    pub base: TempDir,
    pub sandbox: Sandbox,
}

impl Fixture {
    pub fn new() -> Fixture {
        let base = TempDir::new().unwrap();
        let sandbox = Sandbox {
            home: base.path().join("home"),
            xdg_config: base.path().join("config"),
            xdg_data: base.path().join("data"),
            xdg_state: base.path().join("state"),
            xdg_cache: base.path().join("cache"),
        };
        let fx = Fixture {
            root: TempDir::new().unwrap(),
            base,
            sandbox,
        };
        for dir in ["home", "config", "data", "state", "cache", "bin"] {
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

    /// `rdm --root <repo>` in the sandbox.
    pub fn rdm(&self) -> Command {
        self.rdm_at(self.root.path())
    }

    /// `rdm --root <root>` in the sandbox.
    pub fn rdm_at(&self, root: &Path) -> Command {
        let mut cmd = Command::from_std(self.sandbox.rdm());
        cmd.timeout(Duration::from_secs(60)).arg("--root").arg(root);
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

    /// What git says of the plan repo's working tree and its last commit.
    pub fn committed_and_not(&self) -> (String, String) {
        let said = |args: &[&str]| self.sandbox.git(self.root.path(), args).unwrap();
        (
            said(&["status", "--porcelain", "--untracked-files=all"]),
            said(&["log", "-1", "--format=%H %s"]),
        )
    }

    /// Runs `rdm serve` with `args` and `env`, which must not start, and
    /// returns what it says.
    pub fn refuses_to_serve(&self, args: &[&str], env: &[(&str, &str)]) -> String {
        let out = self
            .rdm()
            .envs(env.iter().copied())
            .args(["serve", "--port", "0"])
            .args(args)
            .output()
            .unwrap();
        let said = String::from_utf8(out.stderr).unwrap();
        assert_eq!(out.status.code(), Some(1), "{args:?} {env:?}: {said}");
        assert!(!said.contains("listening"), "{said}");
        said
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

/// Installs the executable fixture `fx`, with its routes, and trusts it.
pub fn trusted_routes(fx: &Fixture) {
    let scenario = Scenario {
        routes: true,
        sneaks: true,
        ..Scenario::new("fx")
    };
    let exe = fx.install("rdm-ext-fx", scenario);
    fx.write_global(&format!(
        "[extensions.trusted.fx]\npath = {:?}\n",
        path_str(&exe)
    ));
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

/// The scenario of extension `acme-dag`. It contributes `acme_blocks` (links, their edges under relation
/// `blocks`) to tasks, and `acme_weight` (an integer) to tasks, phases,
/// roadmaps, plans, reviews and runs.
pub fn acme() -> Scenario {
    let field = |kind: &str, field: &str, schema: Value, rel: Option<&str>| FieldSpec {
        kind: kind.to_string(),
        field: field.to_string(),
        schema,
        reference: rel.map(|rel| FieldReference {
            rel: rel.to_string(),
        }),
    };
    let links = json!({ "type": "array", "items": { "type": "string" } });
    let mut fields = vec![field("task", "acme_blocks", links, Some("blocks"))];
    for kind in ["task", "phase", "roadmap", "plan", "review", "run"] {
        let integer = json!({ "type": "integer" });
        fields.push(field(kind, "acme_weight", integer, None));
    }
    Scenario {
        fields,
        ..Scenario::new("acme-dag")
    }
}

/// Installs the fixture as extension `acme-dag` ([`acme`]) and trusts it in
/// the global config.
pub fn trusted_acme(fx: &Fixture) -> PathBuf {
    trust_acme(fx, acme())
}

/// [`trusted_acme`] with `scenario` in place of [`acme`]'s.
pub fn trust_acme(fx: &Fixture, scenario: Scenario) -> PathBuf {
    let exe = fx.install("acme-dag", scenario);
    fx.write_global(&format!(
        "[extensions.trusted.acme-dag]\npath = {:?}\n",
        path_str(&exe)
    ));
    exe
}
