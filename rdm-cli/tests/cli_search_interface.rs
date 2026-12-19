//! What the generated `rdm search`, `rdm tag list` and `rdm backlog report`
//! commands keep of their interface that clap introspection cannot show:
//! an empty query searches everything, `--type` splits at commas and
//! `--tag` does not, `rdm search --project` is a filter no default fills in,
//! and every command takes all four `--format` values (`tag list` and
//! `backlog report` now `--format table` too).

use std::collections::BTreeSet;
use std::fs;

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
    /// A committed plan repo with projects `fbm` and `other`. `fbm` holds
    /// roadmap `widgets` with phase `build`, task `both` tagged `a, b` and
    /// task `only-a` tagged `a`; `other` holds task `elsewhere`.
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
        repo.ok(&[&["task", "create", "both", "--tags", "a,b"][..], &fbm].concat());
        repo.ok(&[&["task", "create", "only-a", "--tags", "a"][..], &fbm].concat());
        repo.ok(&[
            "task",
            "create",
            "elsewhere",
            "--no-edit",
            "--project",
            "other",
        ]);
        repo.ok(&["commit", "-m", "seed"]);
        repo
    }

    fn cmd(&self) -> Command {
        let mut cmd = Command::cargo_bin("rdm").unwrap();
        cmd.env_remove("RDM_ROOT")
            .env_remove("RDM_PROJECT")
            .env_remove("RDM_FORMAT")
            .env_remove("CLAUDE_CODE_SESSION_ID")
            .env("RDM_SESSION", "cli-search-interface-test")
            .env("XDG_STATE_HOME", self.state.path())
            .env("XDG_CONFIG_HOME", "/dev/null/nonexistent")
            .arg("--root")
            .arg(self.dir.path());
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

    fn json(&self, args: &[&str]) -> Value {
        let mut args = args.to_vec();
        args.extend(["--format", "json"]);
        serde_json::from_str(&self.ok(&args)).unwrap()
    }
}

/// The `(kind, identifier)` of every hit of a `search.query` output.
fn hits(output: &Value) -> BTreeSet<(String, String)> {
    output
        .as_array()
        .unwrap()
        .iter()
        .map(|hit| {
            (
                hit["kind"].as_str().unwrap().to_string(),
                hit["identifier"].as_str().unwrap().to_string(),
            )
        })
        .collect()
}

fn hit(kind: &str, identifier: &str) -> (String, String) {
    (kind.to_string(), identifier.to_string())
}

#[test]
fn an_empty_query_searches_every_item_of_every_project() {
    let repo = Repo::new();
    let all = hits(&repo.json(&["search", ""]));
    for expected in [
        hit("roadmap", "widgets"),
        hit("phase", "widgets/build"),
        hit("task", "both"),
        hit("task", "only-a"),
        hit("task", "elsewhere"),
    ] {
        assert!(all.contains(&expected), "{expected:?} not in {all:?}");
    }
}

#[test]
fn type_splits_at_commas_or_repeats() {
    let repo = Repo::new();
    let expected = BTreeSet::from([
        hit("roadmap", "widgets"),
        hit("task", "both"),
        hit("task", "only-a"),
        hit("task", "elsewhere"),
    ]);
    assert_eq!(
        hits(&repo.json(&["search", "", "--type", "roadmap,task"])),
        expected
    );
    assert_eq!(
        hits(&repo.json(&["search", "", "--type", "roadmap", "--type", "task"])),
        expected
    );
    let out = repo
        .cmd()
        .args(["search", "", "--type", "bogus"])
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(2),
        "an unknown type is a usage error"
    );
}

#[test]
fn tag_keeps_its_commas_and_repeats_as_and() {
    let repo = Repo::new();
    assert_eq!(
        hits(&repo.json(&["search", "", "--tag", "a,b"])),
        BTreeSet::new()
    );
    assert_eq!(
        hits(&repo.json(&["search", "", "--tag", "a", "--tag", "b"])),
        BTreeSet::from([hit("task", "both")])
    );
    assert_eq!(
        hits(&repo.json(&["search", "", "--tag", "a"])),
        BTreeSet::from([hit("task", "both"), hit("task", "only-a")])
    );
}

#[test]
fn search_project_is_a_filter_no_default_fills_in() {
    let repo = Repo::new();
    fs::write(
        repo.dir.path().join("rdm.toml"),
        "default_project = \"fbm\"\n",
    )
    .unwrap();
    let elsewhere = hit("task", "elsewhere");
    assert!(hits(&repo.json(&["search", ""])).contains(&elsewhere));
    let env = repo
        .cmd()
        .env("RDM_PROJECT", "fbm")
        .args(["search", "", "--format", "json"])
        .output()
        .unwrap();
    assert!(env.status.success());
    assert!(hits(&serde_json::from_slice(&env.stdout).unwrap()).contains(&elsewhere));
    assert_eq!(
        hits(&repo.json(&["search", "", "--project", "other"])),
        BTreeSet::from([elsewhere])
    );
}

#[test]
fn tag_list_and_backlog_report_take_the_project_and_draw_a_table() {
    let repo = Repo::new();
    let tags = repo.json(&["tag", "list", "--project", "fbm"]);
    assert_eq!(tags[0]["tag"], "a", "{tags}");
    assert_eq!(tags[0]["count"], 2, "{tags}");
    let table = repo.ok(&["tag", "list", "--project", "fbm", "--format", "table"]);
    assert!(table.contains("Roadmaps"), "{table}");
    let report = repo.ok(&["backlog", "report", "--project", "fbm", "--format", "table"]);
    assert!(report.contains("stale_tasks"), "{report}");
    // Each resolves its project from `default_project` too.
    fs::write(
        repo.dir.path().join("rdm.toml"),
        "default_project = \"other\"\n",
    )
    .unwrap();
    assert_eq!(repo.json(&["tag", "list"]), serde_json::json!([]));
    repo.json(&["backlog", "report"]);
}

#[test]
fn every_search_command_takes_all_four_formats() {
    let repo = Repo::new();
    let commands: [&[&str]; 4] = [
        &["search", "widget"],
        &["search", "nothing-matches-this-query"],
        &["tag", "list", "--project", "fbm"],
        &["backlog", "report", "--project", "fbm"],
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
