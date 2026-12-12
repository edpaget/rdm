//! Executable extensions under the trust policy: an executable runs only
//! once the user's global config trusts it by path — never because it is on
//! `PATH` or a plan repo names it — replacing it at that path needs no
//! re-trust, and `rdm ext doctor` starts each trusted extension and reports
//! its manifest or why it failed. A plan repo requiring an extension this
//! machine does not provide refuses every command but `rdm ext`.
//!
//! Every test runs `rdm` with its own `HOME` and XDG config, cache and data
//! directories, and its own copies of the fixture executable, each with its
//! own scenario and start log, so no test touches the real user config or
//! cache, or shares a process with another.

#[path = "support/every_command.rs"]
mod every_command;

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use assert_cmd::Command;
use predicates::prelude::*;
use rdm_devtools::ext_fixture::Scenario;
use serde_json::{Value, json};
use tempfile::TempDir;

use every_command::{listed_subcommands, refusal_table, snapshot};

/// The fixture executable extension, which the workspace build puts next to
/// `rdm`.
fn fixture_exe() -> PathBuf {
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
struct Fixture {
    root: TempDir,
    base: TempDir,
}

impl Fixture {
    fn new() -> Fixture {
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

    fn dir(&self, name: &str) -> PathBuf {
        self.base.path().join(name)
    }

    /// `rdm --root <repo>`, isolated from the real user config and cache.
    fn rdm(&self) -> Command {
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
            .arg(self.root.path());
        cmd
    }

    /// [`rdm`](Fixture::rdm) with `bin/` first on `PATH`.
    fn rdm_with_bin_on_path(&self) -> Command {
        let mut cmd = self.rdm();
        let path = std::env::var_os("PATH").unwrap_or_default();
        let mut dirs = vec![self.dir("bin")];
        dirs.extend(std::env::split_paths(&path));
        cmd.env("PATH", std::env::join_paths(dirs).unwrap());
        cmd
    }

    /// Runs `args`, asserting success, and returns stdout.
    fn run_ok(&self, args: &[&str]) -> String {
        let out = self.rdm().args(args).output().unwrap();
        assert!(
            out.status.success(),
            "rdm {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    }

    /// Runs `args`, asserting success, and parses stdout as JSON.
    fn run_json(&self, args: &[&str]) -> Value {
        let stdout = self.run_ok(args);
        serde_json::from_str(&stdout).unwrap_or_else(|err| panic!("{args:?}: {err}: {stdout}"))
    }

    /// Copies the fixture into `bin/<file>` and writes `scenario` as its
    /// sidecar, with its start log at `bin/<file>.log`.
    fn install(&self, file: &str, scenario: Scenario) -> PathBuf {
        let exe = self.dir("bin").join(file);
        fs::copy(fixture_exe(), &exe).unwrap();
        write_scenario(&exe, scenario);
        exe
    }

    /// The global config file.
    fn global_config(&self) -> PathBuf {
        self.dir("config").join("rdm").join("config.toml")
    }

    /// Writes the global config file.
    fn write_global(&self, toml: &str) {
        fs::create_dir_all(self.global_config().parent().unwrap()).unwrap();
        fs::write(self.global_config(), toml).unwrap();
    }

    /// Replaces what an earlier call appended to the repo's `rdm.toml` with
    /// `toml`.
    fn set_rdm_toml_extra(&self, toml: &str) {
        const MARK: &str = "# --- test extra ---\n";
        let path = self.root.path().join("rdm.toml");
        let contents = fs::read_to_string(&path).unwrap();
        let kept = contents.split(MARK).next().unwrap();
        fs::write(path, format!("{kept}{MARK}{toml}")).unwrap();
    }

    /// The names of the operations `op list --format json` lists.
    fn operations(&self) -> Vec<(String, String)> {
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
fn write_scenario(exe: &Path, scenario: Scenario) {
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
fn log_of(exe: &Path) -> PathBuf {
    let mut path = exe.as_os_str().to_owned();
    path.push(".log");
    PathBuf::from(path)
}

/// How many times the fixture at `exe` started.
fn starts(exe: &Path) -> usize {
    fs::read_to_string(log_of(exe))
        .unwrap_or_default()
        .lines()
        .filter(|line| line.starts_with("start "))
        .count()
}

/// A scenario of extension `name` at `version`.
fn versioned(name: &str, version: &str) -> Scenario {
    Scenario {
        version: Some(version.to_string()),
        ..Scenario::new(name)
    }
}

fn path_str(path: &Path) -> &str {
    path.to_str().unwrap()
}

#[test]
fn an_executable_on_path_never_runs_untrusted() {
    let fx = Fixture::new();
    let exe = fx.install("rdm-ext-fx", Scenario::new("fx"));

    let out = fx
        .rdm_with_bin_on_path()
        .args(["op", "list", "--format", "json"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let list: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(
        list["operations"]
            .as_array()
            .unwrap()
            .iter()
            .all(|op| !op["name"].as_str().unwrap().starts_with("fx.")),
        "{list}"
    );
    assert_eq!(list["refused"], json!([]));

    fx.rdm_with_bin_on_path()
        .args(["op", "call", "fx.echo", "--input", r#"{"text":"hi"}"#])
        .assert()
        .failure()
        .stderr(predicate::str::contains("fx.echo"))
        .stderr(predicate::str::contains("rdm op list"));
    fx.rdm_with_bin_on_path()
        .args(["task", "list", "--project", "p"])
        .assert()
        .success();
    assert!(!log_of(&exe).exists(), "the untrusted executable ran");
}

#[test]
fn a_relative_trusted_path_is_never_looked_up_on_path() {
    let fx = Fixture::new();
    let exe = fx.install("rdm-ext-fx", Scenario::new("fx"));
    fx.write_global("[extensions.trusted.fx]\npath = \"rdm-ext-fx\"\n");

    let out = fx
        .rdm_with_bin_on_path()
        .args(["op", "list", "--format", "json"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert!(stderr.contains("warning"), "{stderr}");
    assert!(stderr.contains("extensions.trusted.fx.path"), "{stderr}");
    let list: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(
        list["operations"]
            .as_array()
            .unwrap()
            .iter()
            .all(|op| !op["name"].as_str().unwrap().starts_with("fx.")),
        "{list}"
    );
    assert!(!log_of(&exe).exists(), "a relative path was looked up");

    // `rdm ext trust` makes a relative path absolute against the working
    // directory, and refuses it when nothing is there.
    fs::remove_file(fx.global_config()).unwrap();
    let cwd = TempDir::new().unwrap();
    let checked = fs::canonicalize(cwd.path()).unwrap().join("rdm-ext-fx");
    fx.rdm_with_bin_on_path()
        .current_dir(cwd.path())
        .args(["ext", "trust", "fx", "--path", "rdm-ext-fx"])
        .assert()
        .failure()
        .stderr(predicate::str::contains(path_str(&checked)));
    assert!(!fx.global_config().exists());
    assert!(!log_of(&exe).exists());
}

#[test]
fn trusting_by_path_makes_it_run() {
    let fx = Fixture::new();
    let exe = fx.install("fx", Scenario::new("fx"));

    let out = fx.run_ok(&["ext", "trust", "fx", "--path", path_str(&exe)]);
    assert!(out.contains("Trusted fx"), "{out}");
    assert!(out.contains("your authority"), "{out}");
    let global: toml::Table = fs::read_to_string(fx.global_config())
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(
        global["extensions"]["trusted"]["fx"]["path"].as_str(),
        Some(path_str(&exe))
    );
    assert_eq!(starts(&exe), 0, "trusting started it");

    assert!(
        fx.operations()
            .contains(&("fx.echo".to_string(), "fx".to_string()))
    );
    let output = fx.run_json(&["op", "call", "fx.echo", "--input", r#"{"text":"hi"}"#]);
    assert_eq!(output["text"], "hi");
    let cached: Vec<_> = fs::read_dir(fx.dir("cache").join("rdm").join("extensions"))
        .unwrap()
        .collect();
    assert_eq!(cached.len(), 1, "one cache entry");
    let before = starts(&exe);
    fx.operations();
    assert_eq!(starts(&exe), before, "listing again read the cache");

    let out = fx.run_ok(&["ext", "untrust", "fx"]);
    assert!(out.contains("fx"), "{out}");
    let global: toml::Table = fs::read_to_string(fx.global_config())
        .unwrap()
        .parse()
        .unwrap();
    assert!(global.get("extensions").is_none(), "{global}");
    assert!(
        fx.operations()
            .iter()
            .all(|(name, _)| !name.starts_with("fx."))
    );
    fx.rdm()
        .args(["ext", "untrust", "fx"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("'fx' is not trusted"));
}

#[test]
fn a_hand_written_trust_entry_runs() {
    let fx = Fixture::new();
    let exe = fx.install("fx", Scenario::new("fx"));
    fx.write_global(&format!(
        "[extensions.trusted.fx]\npath = {:?}\n",
        path_str(&exe)
    ));
    let output = fx.run_json(&["op", "call", "fx.echo", "--input", r#"{"text":"hi"}"#]);
    assert_eq!(output["text"], "hi");
    assert!(starts(&exe) >= 1);
}

#[test]
fn trust_records_the_path_as_given() {
    let fx = Fixture::new();
    let target = fx.install("fx-1.0", Scenario::new("fx"));
    let link = fx.dir("bin").join("fx");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    // The fixture reads the scenario beside the path it was run as, which
    // is the link or its target depending on the platform.
    write_scenario(&link, Scenario::new("fx"));

    fx.run_ok(&["ext", "trust", "fx", "--path", path_str(&link)]);
    let list = fx.run_json(&["ext", "list", "--format", "json"]);
    assert_eq!(
        list,
        json!({ "extensions": [{ "name": "fx", "path": path_str(&link), "required": null }] })
    );
    let output = fx.run_json(&["op", "call", "fx.echo", "--input", r#"{"text":"hi"}"#]);
    assert_eq!(output["text"], "hi");
}

#[test]
fn replacing_a_trusted_executable_needs_no_retrust() {
    let fx = Fixture::new();
    let exe = fx.install("fx", versioned("fx", "1.0.0"));
    fx.run_ok(&["ext", "trust", "fx", "--path", path_str(&exe)]);
    let output = fx.run_json(&["op", "call", "fx.echo", "--input", r#"{"text":"one"}"#]);
    assert_eq!(output["text"], "one");
    let config = fs::read(fx.global_config()).unwrap();

    // A package manager's upgrade: a new file renamed over the old one,
    // with a later modification time.
    let staged = fx.dir("bin").join("fx.new");
    fs::copy(fixture_exe(), &staged).unwrap();
    let later = fs::metadata(&exe).unwrap().modified().unwrap() + Duration::from_secs(10);
    fs::File::options()
        .write(true)
        .open(&staged)
        .unwrap()
        .set_modified(later.max(SystemTime::now() + Duration::from_secs(10)))
        .unwrap();
    write_scenario(&exe, versioned("fx", "1.1.0"));
    fs::rename(&staged, &exe).unwrap();

    let report = fx.run_json(&["ext", "doctor", "--format", "json"]);
    let entry = &report["extensions"][0];
    assert_eq!(entry["name"], "fx", "{report}");
    assert_eq!(entry["ok"], true, "{report}");
    assert_eq!(entry["manifest"]["version"], "1.1.0", "{report}");
    let output = fx.run_json(&["op", "call", "fx.echo", "--input", r#"{"text":"two"}"#]);
    assert_eq!(output["text"], "two");
    assert_eq!(fs::read(fx.global_config()).unwrap(), config);
}

/// `rdm ext doctor --format json`'s entry for extension `name`.
fn doctor_entry<'a>(report: &'a Value, name: &str) -> &'a Value {
    report["extensions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["name"] == name)
        .unwrap_or_else(|| panic!("no {name} in {report}"))
}

#[test]
fn doctor_reports_each_manifest_or_failure() {
    let fx = Fixture::new();
    let good = fx.install("good", versioned("good", "1.0.0"));
    let broken = fx.install(
        "broken",
        Scenario {
            fail_start: true,
            ..Scenario::new("broken")
        },
    );
    let gone = fx.install("gone", Scenario::new("gone"));
    let mismatch = fx.install("mismatch", Scenario::new("other"));
    for (name, exe) in [
        ("good", &good),
        ("broken", &broken),
        ("gone", &gone),
        ("mismatch", &mismatch),
    ] {
        fx.run_ok(&["ext", "trust", name, "--path", path_str(exe)]);
    }
    fs::remove_file(&gone).unwrap();

    let out = fx
        .rdm()
        .args(["ext", "doctor", "--format", "json"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["extensions"].as_array().unwrap().len(), 4);

    let entry = doctor_entry(&report, "good");
    assert_eq!(entry["ok"], true, "{entry}");
    assert_eq!(entry["path"], path_str(&good));
    assert_eq!(entry["manifest"]["name"], "good");
    assert_eq!(entry["manifest"]["version"], "1.0.0");
    assert!(
        entry["manifest"]["operations"]
            .as_array()
            .unwrap()
            .iter()
            .any(|op| op["name"] == "good.echo"),
        "{entry}"
    );

    let entry = doctor_entry(&report, "broken");
    assert_eq!(entry["ok"], false, "{entry}");
    assert_eq!(entry["refusal"]["reason"], "manifest-failed", "{entry}");
    assert_eq!(
        entry["refusal"]["code"], "host.initialize-failed",
        "{entry}"
    );
    assert!(entry["message"].as_str().is_some(), "{entry}");

    let entry = doctor_entry(&report, "gone");
    assert_eq!(entry["ok"], false, "{entry}");
    assert_eq!(entry["refusal"]["reason"], "manifest-failed", "{entry}");
    assert_eq!(
        entry["refusal"]["code"], "host.executable-not-found",
        "{entry}"
    );

    let entry = doctor_entry(&report, "mismatch");
    assert_eq!(entry["ok"], false, "{entry}");
    assert_eq!(entry["refusal"]["reason"], "name-mismatch", "{entry}");
    assert_eq!(entry["refusal"]["found"], "other", "{entry}");

    let out = fx.rdm().args(["ext", "doctor"]).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    let human = String::from_utf8(out.stdout).unwrap();
    for line in [
        "good  ok  1.0.0",
        "broken  failed",
        "gone  failed",
        "was not found",
        "mismatch  failed",
        "names it `other`",
    ] {
        assert!(human.contains(line), "{line:?} not in\n{human}");
    }

    for name in ["broken", "gone", "mismatch"] {
        fx.run_ok(&["ext", "untrust", name]);
    }
    fx.run_ok(&["ext", "doctor"]);
}

#[test]
fn doctor_starts_an_extension_even_when_its_manifest_is_cached() {
    let fx = Fixture::new();
    let good = fx.install("good", Scenario::new("good"));
    fx.run_ok(&["ext", "trust", "good", "--path", path_str(&good)]);
    assert!(
        fx.operations()
            .contains(&("good.echo".to_string(), "good".to_string()))
    );
    // The executable is untouched, so its cache entry still matches; only
    // what it does when started changes.
    write_scenario(
        &good,
        Scenario {
            fail_start: true,
            ..Scenario::new("good")
        },
    );
    assert!(
        fx.operations()
            .contains(&("good.echo".to_string(), "good".to_string())),
        "listing serves the cached manifest"
    );
    let before = starts(&good);

    let out = fx
        .rdm()
        .args(["ext", "doctor", "--format", "json"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    let entry = doctor_entry(&report, "good");
    assert_eq!(entry["ok"], false, "{report}");
    assert_eq!(entry["refusal"]["code"], "host.initialize-failed");
    assert_eq!(starts(&good), before + 1, "doctor started it");
}

/// The refusal's heading, which `rdm ext` never prints.
const HEADING: &str = "requires extensions this machine does not provide";

/// Asserts `stderr` is the refusal for `fx` (untrusted), `gone` (trusted
/// at a deleted path) and `old` (trusted at 1.0.0), all `^1` but `old`'s
/// `^2`.
fn assert_refusal(stderr: &str, args: &[String]) {
    assert!(stderr.contains(HEADING), "{args:?}: {stderr}");
    for (name, range) in [("fx", "^1"), ("gone", "^1"), ("old", "^2")] {
        assert!(
            stderr.contains(&format!("{name} {range}: ")),
            "{args:?}: no {name} {range} in {stderr}"
        );
        assert!(
            stderr.contains(&format!("rdm ext trust {name} --path")),
            "{args:?}: no trust command for {name} in {stderr}"
        );
    }
    assert!(
        stderr.contains("fx ^1: not trusted on this machine"),
        "{args:?}: {stderr}"
    );
    assert!(stderr.contains("1.0.0"), "{args:?}: {stderr}");
    assert!(stderr.contains("not found"), "{args:?}: {stderr}");
}

#[test]
fn every_command_but_ext_refuses_unmet_requirements() {
    let fx = Fixture::new();
    let gone = fx.install("gone", Scenario::new("gone"));
    let old = fx.install("old", versioned("old", "1.0.0"));
    fx.run_ok(&["ext", "trust", "gone", "--path", path_str(&gone)]);
    fx.run_ok(&["ext", "trust", "old", "--path", path_str(&old)]);
    fs::remove_file(&gone).unwrap();
    fx.set_rdm_toml_extra("[extensions.required]\nfx = \"^1\"\ngone = \"^1\"\nold = \"^2\"\n");

    let other = TempDir::new().unwrap();
    let mut table = refusal_table(&other.path().join("clone"));
    let covered: BTreeSet<String> = table.iter().map(|(c, _)| c.to_string()).collect();
    let uncovered: BTreeSet<String> = listed_subcommands().difference(&covered).cloned().collect();
    assert_eq!(uncovered, BTreeSet::from(["ext".to_string()]));
    // `op` is hidden from `--help`, so the completeness check cannot see
    // it; it builds the extension host itself, so it is covered here.
    table.push(("op", vec!["op".into(), "list".into()]));
    table.push((
        "op",
        vec![
            "op".into(),
            "call".into(),
            "fx.echo".into(),
            "--input".into(),
            r#"{"text":"hi"}"#.into(),
        ],
    ));

    let before = snapshot(fx.root.path());
    for (_, args) in &table {
        let out = fx.rdm().args(args).output().unwrap();
        assert!(!out.status.success(), "{args:?} succeeded");
        assert_refusal(&String::from_utf8(out.stderr).unwrap(), args);
    }
    assert_eq!(snapshot(fx.root.path()), before, "a refused command wrote");
    assert!(!other.path().join("clone").exists(), "bootstrap cloned");

    // Commands that never open a plan repo, and `rdm ext`, are exempt.
    fx.rdm().arg("--version").assert().success();
    fx.rdm().arg("--help").assert().success();
    fx.rdm().args(["task", "--help"]).assert().success();
    fx.rdm()
        .args(["ext", "list"])
        .assert()
        .success()
        .stdout(predicate::str::contains("fx"))
        .stdout(predicate::str::contains("not trusted"));
    let out = fx.rdm().args(["ext", "doctor"]).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    let stdout = String::from_utf8(out.stdout).unwrap();
    let stderr = String::from_utf8(out.stderr).unwrap();
    for (name, range) in [("fx", "^1"), ("gone", "^1"), ("old", "^2")] {
        assert!(
            stdout.contains(&format!("required {name} {range}: ")),
            "{stdout}"
        );
        assert!(
            stdout.contains(&format!("rdm ext trust {name} --path")),
            "{stdout}"
        );
    }
    assert!(!stderr.contains(HEADING), "{stderr}");
    // `cost` with no session to report fails on its own terms, past the
    // check.
    fx.rdm()
        .env_remove("CLAUDE_CODE_SESSION_ID")
        .arg("cost")
        .assert()
        .failure()
        .stderr(predicate::str::contains("no session to report"))
        .stderr(predicate::str::contains(HEADING).not());
    assert_eq!(snapshot(fx.root.path()), before, "an exempt command wrote");
}

#[test]
fn a_repo_naming_an_extension_cannot_make_it_run() {
    let fx = Fixture::new();
    let on_path = fx.install("rdm-ext-fx", Scenario::new("fx"));
    let at_bin = fx.install("fx", Scenario::new("fx"));
    let ran = || log_of(&on_path).exists() || log_of(&at_bin).exists();

    fx.set_rdm_toml_extra("[extensions.required]\nfx = \"^1\"\n");
    fx.rdm_with_bin_on_path()
        .args(["task", "list", "--project", "p"])
        .assert()
        .failure()
        .stderr(predicate::str::contains(
            "fx ^1: not trusted on this machine",
        ))
        .stderr(predicate::str::contains("rdm ext trust fx --path"));
    assert!(!ran(), "a required extension ran untrusted");

    for (extra, error) in [
        (
            format!("[extensions.trusted.fx]\npath = {:?}\n", path_str(&at_bin)),
            "'extensions.trusted' is not allowed in rdm.toml",
        ),
        (
            format!(
                "[extensions.required]\nfx = {{ path = {:?} }}\n",
                path_str(&at_bin)
            ),
            "for 'extensions.required.fx'",
        ),
    ] {
        fx.set_rdm_toml_extra(&extra);
        for args in [&["task", "list", "--project", "p"][..], &["op", "list"][..]] {
            fx.rdm_with_bin_on_path()
                .args(args)
                .assert()
                .failure()
                .stderr(predicate::str::contains(error))
                .stderr(predicate::str::contains("rdm ext trust"));
        }
        fx.rdm_with_bin_on_path()
            .args(["ext", "list"])
            .assert()
            .success()
            .stderr(predicate::str::contains("warning"));
        assert!(!ran(), "a repo's path ran: {extra}");
    }
}

/// Runs a reading and a writing command, returning each one's success and
/// stdout.
fn read_and_write(fx: &Fixture) -> Vec<(bool, String)> {
    [
        &["task", "list", "--format", "json", "--project", "p"][..],
        &[
            "task",
            "create",
            "new",
            "--title",
            "N",
            "--body",
            "B",
            "--no-edit",
            "--format",
            "json",
            "--project",
            "p",
        ][..],
        &["task", "list", "--format", "json", "--project", "p"][..],
    ]
    .iter()
    .map(|args| {
        let out = fx.rdm().args(*args).output().unwrap();
        let stderr = String::from_utf8(out.stderr).unwrap();
        assert!(!stderr.contains(HEADING), "{args:?}: {stderr}");
        (out.status.success(), String::from_utf8(out.stdout).unwrap())
    })
    .collect()
}

#[test]
fn trusting_a_required_extension_lifts_the_refusal() {
    let plain = Fixture::new();
    let fx = Fixture::new();
    let exe = fx.install("fx", Scenario::new("fx"));
    fx.set_rdm_toml_extra("[extensions.required]\nfx = \"^1\"\n");
    fx.rdm()
        .args(["task", "list", "--project", "p"])
        .assert()
        .failure()
        .stderr(predicate::str::contains(HEADING));

    fx.run_ok(&["ext", "trust", "fx", "--path", path_str(&exe)]);
    let expected = read_and_write(&plain);
    assert!(expected.iter().all(|(ok, _)| *ok), "{expected:?}");
    assert_eq!(read_and_write(&fx), expected);
}

#[test]
fn a_malformed_requirement_refuses() {
    let fx = Fixture::new();
    fx.set_rdm_toml_extra("[extensions.required]\nfx = \"latest\"\n");
    let before = snapshot(fx.root.path());
    fx.rdm()
        .args(["roadmap", "list", "--project", "p"])
        .assert()
        .failure()
        .stderr(predicate::str::contains(
            "invalid value 'latest' for 'extensions.required.fx'",
        ));
    fx.rdm()
        .args(["ext", "list"])
        .assert()
        .success()
        .stderr(predicate::str::contains("extensions.required.fx"));
    assert_eq!(snapshot(fx.root.path()), before);
}

/// What `ext doctor --format json` reports for required extension `name`;
/// the doctor fails, since a requirement is unmet.
fn doctor_requirement(fx: &Fixture, name: &str) -> Value {
    let out = fx
        .rdm()
        .args(["ext", "doctor", "--format", "json"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    report["required"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["name"] == name)
        .unwrap_or_else(|| panic!("no requirement {name} in {report}"))
        .clone()
}

#[test]
fn a_builtin_out_of_range_is_named_as_the_cause() {
    let fx = Fixture::new();
    fx.set_rdm_toml_extra("[extensions.required]\ntasks = \"^99\"\n");
    let out = fx
        .rdm()
        .args(["roadmap", "list", "--project", "p"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert!(stderr.contains(HEADING), "{stderr}");
    assert!(
        stderr.contains("tasks ^99: the built-in is version "),
        "{stderr}"
    );
    assert!(stderr.contains("a built-in wins"), "{stderr}");
    assert!(!stderr.contains("rdm ext trust tasks"), "{stderr}");

    let entry = doctor_requirement(&fx, "tasks");
    assert_eq!(entry["ok"], false);
    assert!(
        entry["message"]
            .as_str()
            .unwrap()
            .contains("the built-in is version "),
        "{entry}"
    );
    assert_eq!(entry["trust"], Value::Null);
}

#[test]
fn a_builtin_shadowing_a_trusted_executable_is_named_as_the_cause() {
    let fx = Fixture::new();
    // The trusted executable would meet the requirement, were it started.
    let exe = fx.install("tasks", versioned("tasks", "99.0.0"));
    fx.rdm()
        .args(["ext", "trust", "tasks", "--path", path_str(&exe)])
        .assert()
        .success()
        .stderr(predicate::str::contains(
            "warning: `tasks` is a built-in extension of this rdm",
        ));
    let fx_exe = fx.install("fx", Scenario::new("fx"));
    fx.rdm()
        .args(["ext", "trust", "fx", "--path", path_str(&fx_exe)])
        .assert()
        .success()
        .stderr(predicate::str::contains("warning").not());
    fx.set_rdm_toml_extra("[extensions.required]\ntasks = \"^99\"\n");

    let out = fx
        .rdm()
        .args(["roadmap", "list", "--project", "p"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert!(
        stderr.contains("tasks ^99: the built-in is version "),
        "{stderr}"
    );
    assert!(!stderr.contains(path_str(&exe)), "{stderr}");
    assert!(!stderr.contains("trusted at"), "{stderr}");
    assert!(!stderr.contains("rdm ext trust tasks"), "{stderr}");

    let entry = doctor_requirement(&fx, "tasks");
    let message = entry["message"].as_str().unwrap();
    assert!(message.contains("the built-in is version "), "{entry}");
    assert!(!message.contains(path_str(&exe)), "{entry}");
    assert_eq!(entry["trust"], Value::Null);
    assert_eq!(starts(&exe), 0, "the shadowed executable was started");
}
