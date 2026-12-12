//! `min_rdm_version` in a plan repo's `rdm.toml`: an rdm older than the
//! declared minimum refuses every command on the repo, a satisfied minimum
//! behaves exactly like no key, and a repo without the key is unchanged.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use assert_cmd::Command;
use predicates::prelude::*;
use tempfile::TempDir;

/// A seeded plan repo plus an isolated global config directory.
struct Fixture {
    root: TempDir,
    xdg: TempDir,
}

impl Fixture {
    fn rdm(&self) -> Command {
        let mut cmd = Command::cargo_bin("rdm").unwrap();
        cmd.env_remove("RDM_ROOT")
            .env_remove("RDM_PROJECT")
            .env_remove("RDM_FORMAT")
            .env("XDG_CONFIG_HOME", self.xdg.path())
            .env("XDG_DATA_HOME", self.xdg.path())
            .arg("--root")
            .arg(self.root.path());
        cmd
    }

    fn run_ok(&self, args: &[&str]) {
        self.rdm().args(args).assert().success();
    }

    fn rdm_toml(&self) -> std::path::PathBuf {
        self.root.path().join("rdm.toml")
    }

    /// Sets `rdm.toml`'s `min_rdm_version` to a raw TOML value, replacing
    /// the line rdm stamped when it wrote the seeded roadmap.
    fn set_min(&self, raw_value: &str) {
        let mut contents: String = std::fs::read_to_string(self.rdm_toml())
            .unwrap_or_default()
            .lines()
            .filter(|line| !line.starts_with("min_rdm_version"))
            .map(|line| format!("{line}\n"))
            .collect();
        contents.push_str(&format!("\nmin_rdm_version = {raw_value}\n"));
        std::fs::write(self.rdm_toml(), contents).unwrap();
    }
}

/// Initializes a plan repo with a project, a roadmap with a phase and a task,
/// all committed.
fn seeded() -> Fixture {
    let fx = Fixture {
        root: TempDir::new().unwrap(),
        xdg: TempDir::new().unwrap(),
    };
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

/// Every file under `dir` (excluding `.git`) with its contents.
fn tree(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut out = BTreeMap::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for entry in std::fs::read_dir(&d).unwrap() {
            let path = entry.unwrap().path();
            if path.file_name().is_some_and(|n| n == ".git") {
                continue;
            }
            if path.is_dir() {
                stack.push(path);
            } else {
                let rel = path.strip_prefix(dir).unwrap().display().to_string();
                out.insert(rel, std::fs::read(&path).unwrap());
            }
        }
    }
    out
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env_remove("GIT_DIR")
        .env_remove("GIT_INDEX_FILE")
        .env_remove("GIT_WORK_TREE")
        .output()
        .unwrap();
    String::from_utf8(out.stdout).unwrap()
}

type Snapshot = (BTreeMap<String, Vec<u8>>, String, String);

fn snapshot(dir: &Path) -> Snapshot {
    (
        tree(dir),
        git(dir, &["status", "--porcelain"]),
        git(dir, &["rev-parse", "HEAD"]),
    )
}

/// One minimal invocation per top-level subcommand that opens a plan repo.
/// Keyed by subcommand so the table can be checked for completeness against
/// the binary's own `--help` listing.
fn refusal_table(other_dir: &Path) -> Vec<(&'static str, Vec<String>)> {
    let p = |args: &[&str]| -> Vec<String> { args.iter().map(|s| s.to_string()).collect() };
    let other = other_dir.display().to_string();
    vec![
        ("init", p(&["init"])),
        (
            "bootstrap",
            vec![
                "bootstrap".into(),
                "--plan-repo".into(),
                "https://example.invalid/plan.git".into(),
                "--path".into(),
                other,
            ],
        ),
        ("config", p(&["config", "get", "default_format"])),
        ("config", p(&["config", "set", "default_format", "json"])),
        ("project", p(&["project", "list"])),
        ("roadmap", p(&["roadmap", "list", "--project", "p"])),
        ("roadmap", p(&["roadmap", "show", "r", "--project", "p"])),
        (
            "phase",
            p(&["phase", "list", "--roadmap", "r", "--project", "p"]),
        ),
        (
            "phase",
            p(&[
                "phase",
                "update",
                "1",
                "--status",
                "done",
                "--no-edit",
                "--roadmap",
                "r",
                "--project",
                "p",
            ]),
        ),
        ("task", p(&["task", "list", "--project", "p"])),
        (
            "task",
            p(&[
                "task",
                "create",
                "new",
                "--title",
                "N",
                "--body",
                "B",
                "--no-edit",
                "--project",
                "p",
            ]),
        ),
        (
            "task",
            p(&[
                "task",
                "update",
                "t",
                "--status",
                "done",
                "--no-edit",
                "--project",
                "p",
            ]),
        ),
        ("plan", p(&["plan", "list", "--project", "p"])),
        ("run", p(&["run", "list", "--project", "p"])),
        (
            "promote",
            p(&["promote", "t", "--roadmap-slug", "rt", "--project", "p"]),
        ),
        ("agent-config", p(&["agent-config", "claude"])),
        ("describe", p(&["describe"])),
        ("tree", p(&["tree", "--project", "p"])),
        ("search", p(&["search", "x", "--project", "p"])),
        ("status", p(&["status"])),
        ("commit", p(&["commit", "-m", "x"])),
        ("discard", p(&["discard", "--force"])),
        ("conflicts", p(&["conflicts"])),
        ("resolve", p(&["resolve", "rdm.toml"])),
        ("remote", p(&["remote", "list"])),
        ("hook", p(&["hook", "uninstall"])),
        ("worktree", p(&["worktree", "list"])),
        ("verify", p(&["verify", "resolve", "--project", "p"])),
        ("session", p(&["session", "id"])),
        ("review", p(&["review", "list", "--project", "p"])),
        ("serve", p(&["serve"])),
        ("list", p(&["list", "--project", "p"])),
        ("next", p(&["next", "--roadmap", "r", "--project", "p"])),
        ("info", p(&["info"])),
        ("model", p(&["model", "resolve", "plan"])),
        ("backlog", p(&["backlog", "report", "--project", "p"])),
        ("tag", p(&["tag", "list", "--project", "p"])),
        ("migrate", p(&["migrate", "links"])),
        ("link", p(&["link", "check", "--project", "p"])),
        ("backlinks", p(&["backlinks", "task/t", "--project", "p"])),
        (
            "cost",
            p(&["cost", "report", "--roadmap", "r", "--project", "p"]),
        ),
        ("ext", p(&["ext", "list"])),
    ]
}

/// The top-level subcommands the running binary lists in `--help`.
fn listed_subcommands() -> BTreeSet<String> {
    let out = Command::cargo_bin("rdm")
        .unwrap()
        .arg("--help")
        .output()
        .unwrap();
    let help = String::from_utf8(out.stdout).unwrap();
    help.lines()
        .skip_while(|l| !l.starts_with("Commands:"))
        .skip(1)
        .take_while(|l| !l.trim().is_empty())
        .filter_map(|l| l.split_whitespace().next().map(str::to_string))
        .filter(|c| c != "help")
        .collect()
}

#[test]
fn every_command_refuses_a_repo_requiring_newer_rdm() {
    let fx = seeded();
    fx.set_min("\"999.0.0\"");
    let other = TempDir::new().unwrap();
    let table = refusal_table(&other.path().join("clone"));

    let covered: BTreeSet<String> = table.iter().map(|(c, _)| c.to_string()).collect();
    let missing: Vec<_> = listed_subcommands().difference(&covered).cloned().collect();
    assert!(missing.is_empty(), "subcommands with no row: {missing:?}");

    let before = snapshot(fx.root.path());
    for (_, args) in &table {
        fx.rdm()
            .args(args)
            .timeout(std::time::Duration::from_secs(30))
            .assert()
            .failure()
            .stderr(predicate::str::contains("999.0.0"));
    }
    assert_eq!(snapshot(fx.root.path()), before, "a refused command wrote");
    assert!(!other.path().join("clone").exists(), "bootstrap cloned");

    // Commands that never open a plan repo are exempt.
    fx.rdm().arg("--version").assert().success();
    // `cost` with no session to report fails on its own terms, past the guard.
    fx.rdm()
        .env_remove("CLAUDE_CODE_SESSION_ID")
        .arg("cost")
        .assert()
        .failure()
        .stderr(predicate::str::contains("no session to report"))
        .stderr(predicate::str::contains("999.0.0").not());
}

#[test]
fn malformed_min_rdm_version_refuses_commands() {
    let fx = seeded();
    fx.set_min("\"latest\"");
    let before = snapshot(fx.root.path());
    for args in [
        &["roadmap", "list", "--project", "p"][..],
        &[
            "task",
            "create",
            "new",
            "--title",
            "N",
            "--body",
            "B",
            "--no-edit",
            "--project",
            "p",
        ][..],
    ] {
        fx.rdm()
            .args(args)
            .assert()
            .failure()
            .stderr(predicate::str::contains(
                "invalid value 'latest' for 'min_rdm_version'",
            ));
    }
    assert_eq!(snapshot(fx.root.path()), before);
}

/// Runs the same mutating-and-reading sequence and returns each step's
/// `(success, stdout, stderr)`.
fn run_sequence(fx: &Fixture) -> Vec<(bool, String, String)> {
    let steps: [&[&str]; 6] = [
        &[
            "roadmap",
            "create",
            "r2",
            "--title",
            "R2",
            "--body",
            "B",
            "--no-edit",
            "--project",
            "p",
        ],
        &[
            "task",
            "create",
            "t2",
            "--title",
            "T2",
            "--body",
            "B",
            "--no-edit",
            "--project",
            "p",
        ],
        &[
            "task",
            "update",
            "t2",
            "--status",
            "done",
            "--no-edit",
            "--project",
            "p",
        ],
        &["roadmap", "list", "--format", "json", "--project", "p"],
        &[
            "task",
            "list",
            "--status",
            "all",
            "--format",
            "json",
            "--project",
            "p",
        ],
        &["task", "show", "t2", "--format", "json", "--project", "p"],
    ];
    steps
        .iter()
        .map(|args| {
            let out = fx.rdm().args(*args).output().unwrap();
            (
                out.status.success(),
                String::from_utf8(out.stdout).unwrap(),
                String::from_utf8(out.stderr).unwrap(),
            )
        })
        .collect()
}

#[test]
fn satisfied_minimum_behaves_as_without_key() {
    let baseline = seeded();
    let equal = seeded();
    equal.set_min(&format!("\"{}\"", env!("CARGO_PKG_VERSION")));
    let lower = seeded();
    lower.set_min("\"0.0.1\"");

    let expected = run_sequence(&baseline);
    assert!(expected.iter().all(|(ok, _, _)| *ok), "{expected:?}");
    for fx in [&equal, &lower] {
        let got = run_sequence(fx);
        for (g, e) in got.iter().zip(&expected) {
            assert_eq!((g.0, &g.1), (e.0, &e.1));
            assert!(!g.2.contains("warning"), "{}", g.2);
        }
    }
}

#[test]
fn config_set_preserves_min_rdm_version() {
    let fx = seeded();
    fx.set_min("\"0.0.1\"");
    fx.run_ok(&["config", "set", "default_format", "json"]);
    let contents = std::fs::read_to_string(fx.rdm_toml()).unwrap();
    assert!(
        contents.contains("min_rdm_version = \"0.0.1\""),
        "{contents}"
    );
    fx.rdm()
        .args(["config", "get", "min_rdm_version"])
        .assert()
        .success()
        .stdout(predicate::str::contains("0.0.1  (source: repo config)"));
    fx.run_ok(&["config", "set", "min_rdm_version", "0.0.2"]);
    let contents = std::fs::read_to_string(fx.rdm_toml()).unwrap();
    assert!(
        contents.contains("min_rdm_version = \"0.0.2\""),
        "{contents}"
    );
    fx.rdm()
        .args(["config", "get", "min_rdm_version"])
        .assert()
        .success()
        .stdout(predicate::str::contains("0.0.2  (source: repo config)"));
    let before = std::fs::read(fx.rdm_toml()).unwrap();
    fx.rdm()
        .args(["config", "set", "min_rdm_version", "latest"])
        .assert()
        .failure()
        .stderr(predicate::str::contains(
            "invalid value 'latest' for 'min_rdm_version'",
        ));
    assert_eq!(std::fs::read(fx.rdm_toml()).unwrap(), before);
}

#[test]
fn config_set_min_rdm_version_newer_than_running_is_refused() {
    let fx = seeded();
    fx.set_min("\"0.0.1\"");
    let before = std::fs::read(fx.rdm_toml()).unwrap();
    fx.rdm()
        .args(["config", "set", "min_rdm_version", "999.0.0"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("999.0.0"))
        .stderr(predicate::str::contains("newer than this rdm"));
    assert_eq!(std::fs::read(fx.rdm_toml()).unwrap(), before);
    fx.run_ok(&["config", "get", "min_rdm_version"]);
    fx.run_ok(&["config", "set", "default_format", "json"]);
}
