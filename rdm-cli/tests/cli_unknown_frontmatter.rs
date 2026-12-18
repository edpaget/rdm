//! A frontmatter key rdm does not declare — another tool's annotation, a
//! field a later rdm adds — survives every rdm command that rewrites the
//! document carrying it, written back exactly as it was.

use std::fs;
use std::path::PathBuf;

use assert_cmd::Command;
use rdm_core::paths;
use rdm_core::store::RelPath;
use serde_json::Value;
use tempfile::TempDir;

/// Top-level keys no rdm type declares, spelled the ways a YAML writer could
/// retype: numbers with a significant zero or exponent, a YAML 1.1 boolean, a
/// date, quoting, a flow list and a block mapping that ends the frontmatter
/// with a block scalar.
const BLOCK: &str = "ver: 1.10\nsci: 1e3\nsha_like: 0123456\nflag: yes\nwhen: 2026-03-14\n\
                     dq: \"quoted: string\"\nsq: 'it''s quoted'\npair: [x, y]\n\
                     meta:\n  owner: other-tool\n  ids: [1.10, 0123]\n  note: |\n    two\n    lines\n";

struct Repo {
    dir: TempDir,
    state: TempDir,
}

impl Repo {
    fn new() -> Self {
        let repo = Repo {
            dir: TempDir::new().unwrap(),
            state: TempDir::new().unwrap(),
        };
        repo.ok(&["init"]);
        repo.ok(&["project", "create", "test", "--title", "Test"]);
        repo
    }

    fn ok(&self, args: &[&str]) -> String {
        let out = Command::cargo_bin("rdm")
            .unwrap()
            .env_remove("RDM_ROOT")
            .env_remove("RDM_PROJECT")
            .env_remove("CLAUDE_CODE_SESSION_ID")
            .env("RDM_SESSION", "cli-unknown-frontmatter-test")
            .env("XDG_STATE_HOME", self.state.path())
            .env("XDG_CONFIG_HOME", "/dev/null/nonexistent")
            .arg("--root")
            .arg(self.dir.path())
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "rdm {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    }

    fn file(&self, path: &RelPath) -> PathBuf {
        self.dir.path().join(path.as_str())
    }

    /// Adds [`BLOCK`] at the end of the frontmatter of the file at `path`.
    fn add_unknown_keys(&self, path: &RelPath) {
        let content = fs::read_to_string(self.file(path)).unwrap();
        let end = frontmatter_end(&content);
        let content = format!("{}{BLOCK}{}", &content[..end], &content[end..]);
        fs::write(self.file(path), content).unwrap();
    }

    /// The frontmatter of the file at `path`, without its delimiters.
    fn frontmatter(&self, path: &RelPath) -> String {
        let content = fs::read_to_string(self.file(path)).unwrap();
        content[4..frontmatter_end(&content)].to_string()
    }
}

/// Where the frontmatter of `content` ends: the start of the line of its
/// closing `---`.
fn frontmatter_end(content: &str) -> usize {
    content[3..].find("\n---\n").unwrap() + 4
}

#[test]
fn a_rewriting_command_keeps_unknown_frontmatter_for_every_kind() {
    let repo = Repo::new();
    let project = ["--no-edit", "--project", "test"];
    let with_project = |args: &[&'static str]| [args, &project[..]].concat();

    repo.ok(&with_project(&[
        "roadmap", "create", "auth", "--title", "Auth",
    ]));
    repo.ok(&with_project(&[
        "phase",
        "create",
        "design",
        "--title",
        "Design",
        "--number",
        "1",
        "--roadmap",
        "auth",
    ]));
    repo.ok(&with_project(&["task", "create", "fix", "--title", "Fix"]));
    repo.ok(&with_project(&[
        "plan",
        "create",
        "impl",
        "--title",
        "Impl",
        "--implements",
        "task/fix",
        "--body",
        "The approach.\n",
    ]));
    let review: Value = serde_json::from_str(&repo.ok(&[
        "review",
        "start",
        "--on",
        "plan/impl",
        "--author",
        "tester",
        "--no-edit",
        "--project",
        "test",
        "--format",
        "json",
    ]))
    .unwrap();
    let review_id = review["id"].as_str().unwrap().to_string();
    let run_id = repo
        .ok(&[
            "run",
            "record",
            "--driver",
            "autopilot",
            "--roadmap",
            "auth",
            "--project",
            "test",
        ])
        .trim()
        .to_string();
    repo.ok(&["commit", "-m", "seed"]);

    let roadmap = rdm_ext_roadmaps::kind::roadmap_path("test", "auth");
    let phase = rdm_ext_roadmaps::kind::phase_path("test", "auth", "design");
    let task = rdm_ext_tasks::kind::task_path("test", "fix");
    let plan = rdm_ext_plans::kind::plan_path("test", "impl");
    let review = paths::review_path("test", &review_id);
    let run = rdm_ext_runs::ops::run_path("test", &run_id);
    for path in [&roadmap, &phase, &task, &plan, &review, &run] {
        repo.add_unknown_keys(path);
    }

    repo.ok(&with_project(&[
        "roadmap",
        "update",
        "auth",
        "--priority",
        "high",
    ]));
    repo.ok(&with_project(&[
        "phase",
        "update",
        "1",
        "--status",
        "in-progress",
        "--roadmap",
        "auth",
    ]));
    repo.ok(&with_project(&[
        "task",
        "update",
        "fix",
        "--status",
        "in-progress",
    ]));
    repo.ok(&[
        "review",
        "comment",
        &review_id,
        "--body",
        "Looks fine.",
        "--no-edit",
        "--project",
        "test",
    ]);
    // Approving a review of a plan rewrites the plan's status.
    repo.ok(&[
        "review",
        "submit",
        &review_id,
        "--verdict",
        "approve",
        "--no-edit",
        "--project",
        "test",
    ]);
    repo.ok(&[
        "run",
        "close",
        &run_id,
        "--stop-reason",
        "done",
        "--project",
        "test",
    ]);

    let rewritten = [
        (&roadmap, "priority: high\n"),
        (&phase, "status: in-progress\n"),
        (&task, "status: in-progress\n"),
        (&plan, "status: approved\n"),
        (&review, "body: Looks fine.\n"),
        (&review, "verdict: approve\n"),
        (&run, "status: closed\n"),
        (&run, "stop_reason: done\n"),
    ];
    for (path, change) in rewritten {
        let frontmatter = repo.frontmatter(path);
        assert!(
            frontmatter.contains(change),
            "{}: {change:?} missing\n{frontmatter}",
            path.as_str()
        );
        assert!(
            frontmatter.ends_with(BLOCK),
            "{}: unknown keys not kept\n{frontmatter}",
            path.as_str()
        );
    }
}
