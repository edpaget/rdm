//! Every top-level `rdm` command that opens a plan repo, one minimal
//! invocation each, for tests asserting that a repo-wide refusal covers
//! them all; the subcommands `rdm --help` lists, to check such a table for
//! completeness; and a snapshot of a plan repo, to show a refused command
//! wrote nothing.
//!
//! The table's invocations assume a seeded repo: project `p`, a roadmap `r`
//! with phase 1, and a task `t`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use assert_cmd::Command;

/// Every file under `dir` (excluding `.git`) with its contents.
pub fn tree(dir: &Path) -> BTreeMap<String, Vec<u8>> {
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

pub fn git(dir: &Path, args: &[&str]) -> String {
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

pub type Snapshot = (BTreeMap<String, Vec<u8>>, String, String);

/// The plan repo at `dir`: its files, `git status` and `HEAD`.
pub fn snapshot(dir: &Path) -> Snapshot {
    (
        tree(dir),
        git(dir, &["status", "--porcelain"]),
        git(dir, &["rev-parse", "HEAD"]),
    )
}

/// One minimal invocation per top-level subcommand that opens a plan repo.
/// Keyed by subcommand so the table can be checked for completeness against
/// the binary's own `--help` listing.
pub fn refusal_table(other_dir: &Path) -> Vec<(&'static str, Vec<String>)> {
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
        ("guidance", p(&["guidance", "list", "--project", "p"])),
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
    ]
}

/// The top-level subcommands the running binary lists in `--help`: the
/// derived commands, run with an empty `HOME` and XDG config, cache and
/// data directories and no `RDM_*` variables, so no extension the developer
/// trusts adds its generated commands.
pub fn listed_subcommands() -> BTreeSet<String> {
    let home = tempfile::TempDir::new().unwrap();
    let out = Command::cargo_bin("rdm")
        .unwrap()
        .env_remove("RDM_ROOT")
        .env_remove("RDM_PROJECT")
        .env_remove("RDM_FORMAT")
        .env("HOME", home.path())
        .env("XDG_CONFIG_HOME", home.path())
        .env("XDG_CACHE_HOME", home.path())
        .env("XDG_DATA_HOME", home.path())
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
