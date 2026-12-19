//! What the generated `rdm link`, `rdm backlinks` and `rdm migrate links`
//! commands keep of their interface that clap introspection cannot show:
//! where the project comes from, that `link check` exits 1 on a broken link
//! (and only then) whatever the format, that every command takes all four
//! `--format` values, and that `migrate links --dry-run` stages nothing.

use std::fs;
use std::path::Path;

use assert_cmd::Command;
use serde_json::Value;
use tempfile::TempDir;

const FORMATS: [&str; 4] = ["human", "json", "markdown", "table"];

/// A plan repo, and the state directory its sessions' changesets live in.
struct Repo {
    dir: TempDir,
    state: TempDir,
}

impl Repo {
    /// A committed plan repo with projects `fbm` and `other`: in `fbm`, task
    /// `t` links task `here`, which exists; in `other`, task `t` links task
    /// `there`, which does not.
    fn new() -> Repo {
        let repo = Repo {
            dir: TempDir::new().unwrap(),
            state: TempDir::new().unwrap(),
        };
        repo.ok(&["init"]);
        for (project, target) in [("fbm", "here"), ("other", "there")] {
            repo.ok(&["project", "create", project]);
            let body = format!("See [it](rdm:task/{target}).");
            repo.ok(&[
                "task",
                "create",
                "t",
                "--body",
                &body,
                "--no-edit",
                "--project",
                project,
            ]);
        }
        repo.ok(&["task", "create", "here", "--no-edit", "--project", "fbm"]);
        repo.ok(&["commit", "-m", "seed"]);
        repo
    }

    fn cmd(&self) -> Command {
        let mut cmd = Command::cargo_bin("rdm").unwrap();
        cmd.env_remove("RDM_ROOT")
            .env_remove("RDM_PROJECT")
            .env_remove("RDM_FORMAT")
            .env_remove("CLAUDE_CODE_SESSION_ID")
            .env("RDM_SESSION", "cli-link-interface-test")
            .env("XDG_STATE_HOME", self.state.path())
            .env("XDG_CONFIG_HOME", "/dev/null/nonexistent")
            .arg("--root")
            .arg(self.dir.path());
        cmd
    }

    /// `rdm <args>`: its exit status and stdout.
    fn run(&self, args: &[&str]) -> (i32, String) {
        let out = self.cmd().args(args).output().unwrap();
        (
            out.status.code().unwrap(),
            String::from_utf8(out.stdout).unwrap(),
        )
    }

    /// `rdm <args>`, asserting success: its stdout.
    fn ok(&self, args: &[&str]) -> String {
        let out = self.cmd().args(args).output().unwrap();
        assert!(
            out.status.success(),
            "rdm {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    }

    fn json(&self, args: &[&str]) -> Value {
        let mut args = args.to_vec();
        args.extend(["--format", "json"]);
        serde_json::from_str(&self.ok(&args)).unwrap()
    }

    /// The paths in this session's uncommitted changeset.
    fn staged(&self) -> Vec<Value> {
        self.json(&["status"])["changes"]["user"]
            .as_array()
            .unwrap()
            .clone()
    }
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .env_remove("GIT_DIR")
        .env_remove("GIT_INDEX_FILE")
        .env_remove("GIT_WORK_TREE")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn the_project_comes_from_the_flag_rdm_project_or_default_project() {
    let repo = Repo::new();
    let target = |out: Value| out[0]["uri"].as_str().unwrap().to_string();
    let list = ["link", "list", "--on", "task/t", "--format", "json"];

    let (code, _) = repo.run(&list);
    assert_ne!(code, 0, "no project anywhere is refused");

    let flag = repo.ok(&[&list[..], &["--project", "other"]].concat());
    assert_eq!(
        target(serde_json::from_str(&flag).unwrap()),
        "rdm:task/there"
    );
    let env = repo
        .cmd()
        .env("RDM_PROJECT", "other")
        .args(list)
        .output()
        .unwrap();
    assert!(env.status.success());
    assert_eq!(
        target(serde_json::from_slice(&env.stdout).unwrap()),
        "rdm:task/there"
    );
    fs::write(
        repo.dir.path().join("rdm.toml"),
        "default_project = \"fbm\"\n",
    )
    .unwrap();
    assert_eq!(
        target(serde_json::from_str(&repo.ok(&list)).unwrap()),
        "rdm:task/here"
    );
    // RDM_PROJECT wins over default_project, and the flag over both.
    let env = repo
        .cmd()
        .env("RDM_PROJECT", "other")
        .args(list)
        .output()
        .unwrap();
    assert_eq!(
        target(serde_json::from_slice(&env.stdout).unwrap()),
        "rdm:task/there"
    );
    let flag = repo
        .cmd()
        .env("RDM_PROJECT", "other")
        .args(list)
        .args(["--project", "fbm"])
        .output()
        .unwrap();
    assert_eq!(
        target(serde_json::from_slice(&flag.stdout).unwrap()),
        "rdm:task/here"
    );
}

#[test]
fn link_check_exits_1_on_a_broken_link_in_every_format_and_prints_its_report() {
    let repo = Repo::new();
    for format in FORMATS {
        let (code, out) = repo.run(&["link", "check", "--project", "other", "--format", format]);
        assert_eq!(code, 1, "--format {format}: {out}");
        // `--format table` prints the report's generic table, its cells cut
        // to the terminal's width.
        let report_shown = if format == "table" {
            out.contains("broken") && out.contains("true")
        } else {
            out.contains("task/there")
        };
        assert!(report_shown, "--format {format}: {out}");
        if format == "json" {
            let report: Value = serde_json::from_str(&out).unwrap();
            assert_eq!(report["broken"], true, "{report}");
            assert_eq!(report["dangling"][0]["target"], "task/there", "{report}");
        }
        let (code, out) = repo.run(&["link", "check", "--project", "fbm", "--format", format]);
        assert_eq!(code, 0, "--format {format}: {out}");
        if format == "json" {
            assert_eq!(
                serde_json::from_str::<Value>(&out).unwrap()["broken"],
                false
            );
        }
    }
    // Scoped to the one document that links nothing broken, it passes.
    let (code, _) = repo.run(&["link", "check", "--on", "task/here", "--project", "other"]);
    assert_ne!(code, 0, "task/here is not in project other");
    let (code, _) = repo.run(&["link", "check", "--on", "task/t", "--project", "fbm"]);
    assert_eq!(code, 0);
}

#[test]
fn link_check_passes_when_only_a_commit_link_does_not_resolve() {
    let repo = Repo::new();
    let source = TempDir::new().unwrap();
    git(source.path(), &["init", "-q", "-b", "main"]);
    fs::write(source.path().join("README.md"), "# source\n").unwrap();
    git(source.path(), &["add", "."]);
    git(source.path(), &["commit", "-q", "-m", "initial"]);
    let project = repo.dir.path().join("projects/fbm/project.md");
    let text = fs::read_to_string(&project).unwrap();
    let rest = text.strip_prefix("---\n").unwrap();
    let end = rest.find("\n---").unwrap();
    let (frontmatter, tail) = rest.split_at(end);
    fs::write(
        &project,
        format!(
            "---\n{frontmatter}\nsource:\n  repo: \"{}\"{tail}",
            source.path().display()
        ),
    )
    .unwrap();
    let gone = "0123456789abcdef0123456789abcdef01234567";
    let body = format!("Shipped in [gone](rdm:src@{gone}).");
    repo.ok(&[
        "task",
        "create",
        "landed",
        "--body",
        &body,
        "--no-edit",
        "--project",
        "fbm",
    ]);
    for format in FORMATS {
        let out = repo
            .cmd()
            .current_dir(source.path())
            .args(["link", "check", "--project", "fbm", "--format", format])
            .output()
            .unwrap();
        let stdout = String::from_utf8(out.stdout).unwrap();
        assert_eq!(out.status.code(), Some(0), "--format {format}: {stdout}");
        if format != "table" {
            assert!(stdout.contains(gone), "--format {format}: {stdout}");
        }
        if format == "json" {
            let report: Value = serde_json::from_str(&stdout).unwrap();
            assert_eq!(report["broken"], false, "{report}");
            assert_eq!(report["unresolved_commits"][0]["rev"], gone, "{report}");
        }
    }
}

#[test]
fn every_link_command_takes_all_four_formats() {
    let repo = Repo::new();
    let commands: [&[&str]; 5] = [
        &["link", "check", "--project", "fbm"],
        &["link", "list", "--on", "task/t", "--project", "fbm"],
        &["link", "resolve", "rdm:task/here", "--project", "fbm"],
        &["backlinks", "task/here", "--project", "fbm"],
        &["migrate", "links", "--dry-run"],
    ];
    for command in commands {
        for format in FORMATS {
            let out = repo.ok(&[command, &["--format", format]].concat());
            assert!(!out.is_empty(), "rdm {command:?} --format {format}");
            if format == "json" {
                serde_json::from_str::<Value>(&out)
                    .unwrap_or_else(|err| panic!("rdm {command:?}: {err}: {out}"));
            }
        }
    }
}

#[test]
fn migrate_links_dry_run_stages_nothing() {
    let repo = Repo::new();
    repo.ok(&[
        "roadmap",
        "create",
        "alpha",
        "--body",
        "Road.",
        "--no-edit",
        "--project",
        "fbm",
    ]);
    repo.ok(&[
        "phase",
        "create",
        "first",
        "--number",
        "1",
        "--body",
        "Phase.",
        "--no-edit",
        "--roadmap",
        "alpha",
        "--project",
        "fbm",
    ]);
    repo.ok(&["commit", "-m", "roadmap"]);
    let roadmap = repo
        .dir
        .path()
        .join("projects/fbm/roadmaps/alpha/roadmap.md");
    let bare = fs::read_to_string(&roadmap)
        .unwrap()
        .replace("rdm:phase/alpha/", "");
    fs::write(&roadmap, &bare).unwrap();
    git(repo.dir.path(), &["add", "-A"]);
    git(repo.dir.path(), &["commit", "-q", "-m", "bare"]);

    for format in FORMATS {
        let out = repo.ok(&["migrate", "links", "--dry-run", "--format", format]);
        assert!(out.contains("roadmap.md"), "--format {format}: {out}");
        assert_eq!(fs::read_to_string(&roadmap).unwrap(), bare);
        assert!(repo.staged().is_empty(), "--format {format}");
        assert_eq!(git(repo.dir.path(), &["status", "--porcelain"]), "");
    }
    let report = repo.json(&["migrate", "links", "--dry-run"]);
    assert_eq!(report["dry_run"], true);
    assert_eq!(report["documents"].as_array().unwrap().len(), 1, "{report}");

    // Without it, the respelling is staged.
    repo.ok(&["migrate", "links"]);
    assert_ne!(fs::read_to_string(&roadmap).unwrap(), bare);
    assert!(!repo.staged().is_empty());
}
