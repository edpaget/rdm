//! What the generated `rdm tree`, `rdm next`, `rdm list`, `rdm promote` and
//! `rdm describe` keep of their interface that clap introspection cannot
//! show: `rdm describe` needs no plan repo, `rdm list --all` needs no
//! project, `rdm promote` reads a body (piped stdin, else the editor) only
//! with `--into`, and every command takes all four `--format` values
//! (`tree` and `next` now `--format table` too).

use std::path::Path;

use assert_cmd::Command;
use serde_json::Value;
use tempfile::TempDir;

const FORMATS: [&str; 4] = ["human", "json", "markdown", "table"];

/// `rdm`, isolated from the environment: no root, project or format from
/// it, no global config, and an editor that fails if it is ever opened.
fn rdm(state: &Path) -> Command {
    let mut cmd = Command::cargo_bin("rdm").unwrap();
    cmd.env_remove("RDM_ROOT")
        .env_remove("RDM_PROJECT")
        .env_remove("RDM_FORMAT")
        .env_remove("CLAUDE_CODE_SESSION_ID")
        .env("RDM_SESSION", "cli-listing-interface-test")
        .env("XDG_STATE_HOME", state)
        .env("XDG_CONFIG_HOME", "/dev/null/nonexistent")
        .env("EDITOR", "false")
        .env("VISUAL", "false");
    cmd
}

/// A plan repo, and the state directory its sessions' changesets live in.
struct Repo {
    dir: TempDir,
    state: TempDir,
}

impl Repo {
    /// A committed plan repo with no default project and projects `fbm`
    /// and `other`. `fbm` holds roadmap `widgets` with phase `build` and
    /// tasks `lift`, `fold-a` and `fold-b`, each with a body; `other`
    /// holds roadmap `gadgets`.
    fn new() -> Repo {
        let repo = Repo {
            dir: TempDir::new().unwrap(),
            state: TempDir::new().unwrap(),
        };
        repo.ok(&["init"]);
        for project in ["fbm", "other"] {
            repo.ok(&["project", "create", project]);
        }
        let fbm = ["--no-edit", "--project", "fbm"];
        repo.ok(&[
            &["roadmap", "create", "widgets", "--title", "Widgets"][..],
            &fbm,
        ]
        .concat());
        repo.ok(&[
            &[
                "phase",
                "create",
                "build",
                "--number",
                "1",
                "--roadmap",
                "widgets",
            ][..],
            &fbm,
        ]
        .concat());
        for task in ["lift", "fold-a", "fold-b"] {
            repo.ok(&[&["task", "create", task, "--body", "Task body."][..], &fbm].concat());
        }
        repo.ok(&[
            "roadmap",
            "create",
            "gadgets",
            "--title",
            "Gadgets",
            "--no-edit",
            "--project",
            "other",
        ]);
        repo.ok(&["commit", "-m", "seed"]);
        repo
    }

    fn cmd(&self) -> Command {
        let mut cmd = rdm(self.state.path());
        cmd.arg("--root").arg(self.dir.path());
        cmd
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

    /// `rdm <args>` with `stdin` piped, asserting success.
    fn piped(&self, args: &[&str], stdin: &str) {
        let out = self.cmd().args(args).write_stdin(stdin).output().unwrap();
        assert!(
            out.status.success(),
            "rdm {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr)
        );
    }

    fn json(&self, args: &[&str]) -> Value {
        let mut args = args.to_vec();
        args.extend(["--format", "json"]);
        serde_json::from_str(&self.ok(&args)).unwrap()
    }

    /// The body of phase `stem` of roadmap `roadmap` in `fbm`.
    fn phase_body(&self, roadmap: &str, stem: &str) -> String {
        self.json(&[
            "phase",
            "show",
            stem,
            "--roadmap",
            roadmap,
            "--project",
            "fbm",
        ])["body"]
            .as_str()
            .unwrap()
            .to_string()
    }
}

#[test]
fn describe_needs_no_plan_repo_in_any_format() {
    let (nowhere, state) = (TempDir::new().unwrap(), TempDir::new().unwrap());
    for args in [&["describe"][..], &["describe", "task"]] {
        for format in FORMATS {
            let out = rdm(state.path())
                .current_dir(nowhere.path())
                .args(args)
                .args(["--format", format])
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{args:?} {format}: {}",
                String::from_utf8_lossy(&out.stderr)
            );
            let stdout = String::from_utf8(out.stdout).unwrap();
            assert!(stdout.contains("task"), "{args:?} {format}: {stdout}");
            if format == "json" {
                serde_json::from_str::<Value>(&stdout).unwrap();
            }
        }
    }
}

#[test]
fn list_all_needs_no_project_and_names_each_ones() {
    let repo = Repo::new();
    let listed: Vec<(String, String)> = repo
        .json(&["list", "--all"])
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| {
            (
                entry["project"].as_str().unwrap().to_string(),
                entry["slug"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    assert_eq!(
        listed,
        [
            ("fbm".to_string(), "widgets".to_string()),
            ("other".to_string(), "gadgets".to_string())
        ]
    );
    // Without `--all`, a project is needed.
    let out = repo.cmd().args(["list"]).output().unwrap();
    assert_eq!(out.status.code(), Some(1), "{out:?}");
}

#[test]
fn promote_to_a_new_roadmap_neither_reads_stdin_nor_opens_the_editor() {
    let repo = Repo::new();
    repo.piped(
        &[
            "promote",
            "lift",
            "--roadmap-slug",
            "lifted",
            "--project",
            "fbm",
        ],
        "piped body\n",
    );
    let body = repo.phase_body("lifted", "lift");
    assert!(body.contains("Task body."), "{body}");
    assert!(!body.contains("piped body"), "{body}");
}

#[test]
fn promote_into_reads_a_piped_body_and_the_body_flag_wins() {
    let repo = Repo::new();
    repo.piped(
        &["promote", "fold-a", "--into", "widgets", "--project", "fbm"],
        "piped body\n",
    );
    let body = repo.phase_body("widgets", "fold-a");
    assert!(body.contains("piped body"), "{body}");
    repo.piped(
        &[
            "promote",
            "fold-b",
            "--into",
            "widgets",
            "--body",
            "given body",
            "--project",
            "fbm",
        ],
        "piped body\n",
    );
    let body = repo.phase_body("widgets", "fold-b");
    assert!(body.contains("given body"), "{body}");
    assert!(!body.contains("piped body"), "{body}");
}

#[test]
fn every_listing_command_takes_all_four_formats() {
    let repo = Repo::new();
    for args in [
        &["tree", "--project", "fbm"][..],
        &["tree", "--active", "--project", "fbm"],
        &["next", "--roadmap", "widgets", "--project", "fbm"],
        &["list", "--project", "fbm"],
        &["list", "--all"],
        &["describe"],
        &["describe", "phase"],
    ] {
        for format in FORMATS {
            let mut argv = args.to_vec();
            argv.extend(["--format", format]);
            let stdout = repo.ok(&argv);
            if format == "json" {
                serde_json::from_str::<Value>(&stdout).unwrap();
            }
        }
    }
    // A promotion in each format, each of its own task.
    for (format, task) in FORMATS.iter().zip(["t-human", "t-json", "t-md", "t-table"]) {
        repo.ok(&["task", "create", task, "--no-edit", "--project", "fbm"]);
        let stdout = repo.ok(&[
            "promote",
            task,
            "--into",
            "widgets",
            "--no-edit",
            "--project",
            "fbm",
            "--format",
            format,
        ]);
        if *format == "json" {
            let out: Value = serde_json::from_str(&stdout).unwrap();
            assert_eq!(out["task"]["status"], "done", "{out}");
        }
    }
}
