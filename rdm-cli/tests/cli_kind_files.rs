//! What moving a kind out of `rdm-core` must not change: the bytes each kind
//! writes, how an existing file of each kind reads and updates, and the
//! refusal of a malformed file by `link check` and `tag list`.
//!
//! The file format is binding; command output is not, so these tests pin
//! files and exit status, and read only the JSON fields a file carries.

use std::fs;
use std::path::{Path, PathBuf};

use assert_cmd::Command;
use serde_json::Value;
use tempfile::TempDir;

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
        repo.ok(&["project", "create", "demo", "--title", "Demo"]);
        repo
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::cargo_bin("rdm").unwrap();
        command
            .env_remove("RDM_ROOT")
            .env_remove("RDM_PROJECT")
            .env_remove("CLAUDE_CODE_SESSION_ID")
            .env("RDM_SESSION", "cli-kind-files-test")
            .env("RDM_REVIEW_AUTHOR", "tester")
            .env("XDG_STATE_HOME", self.state.path())
            .env("XDG_CONFIG_HOME", "/dev/null/nonexistent")
            .arg("--root")
            .arg(self.dir.path())
            .args(args);
        command
    }

    fn rdm(&self, args: &[&str]) -> std::process::Output {
        self.command(args).output().unwrap()
    }

    /// Runs `args` with the local time zone set to `tz`.
    fn rdm_in_zone(&self, tz: &str, args: &[&str]) -> std::process::Output {
        self.command(args).env("TZ", tz).output().unwrap()
    }

    fn ok(&self, args: &[&str]) -> String {
        Self::stdout_of(args, self.rdm(args))
    }

    /// What a successful run of `args` printed.
    fn stdout_of(args: &[&str], out: std::process::Output) -> String {
        assert!(
            out.status.success(),
            "rdm {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    }

    /// Runs `args` in project `demo`, without an editor.
    fn demo(&self, args: &[&str]) -> String {
        self.ok(&[args, &["--no-edit", "--project", "demo"]].concat())
    }

    /// The JSON `show` prints for `args` in project `demo`.
    fn show(&self, args: &[&str]) -> Value {
        let out = self.ok(&[args, &["--project", "demo", "--format", "json"]].concat());
        serde_json::from_str(&out).unwrap()
    }

    fn file(&self, rel: &str) -> PathBuf {
        self.dir.path().join("projects/demo").join(rel)
    }

    fn read(&self, rel: &str) -> String {
        fs::read_to_string(self.file(rel)).unwrap()
    }

    fn write(&self, rel: &str, text: &str) {
        let path = self.file(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn edit(&self, rel: &str, from: &str, to: &str) {
        let text = self.read(rel);
        assert!(text.contains(from), "{rel} lacks {from:?}:\n{text}");
        self.write(rel, &text.replacen(from, to, 1));
    }

    fn root(&self) -> &Path {
        self.dir.path()
    }
}

/// Today's date as a document stamps it, both in the local and UTC
/// calendars, so a test run across midnight still normalises.
fn todays() -> [String; 2] {
    [
        jiff::ZonedDateTime::now().date().to_string(),
        jiff::Timestamp::now()
            .to_zoned_datetime(jiff::tz::TimeZone::UTC)
            .date()
            .to_string(),
    ]
}

/// `text` with today's date written `<today>`, `timestamp` written `<now>`
/// and `id` written `<id>`.
fn normalize(text: &str, id: &str, timestamp: &str) -> String {
    let mut text = text.replace(timestamp, "<now>").replace(id, "<id>");
    for today in todays() {
        text = text.replace(&today, "<today>");
    }
    text
}

/// A repo holding one item of each kind, created from the CLI.
fn created_repo() -> (Repo, String) {
    let repo = Repo::new();
    repo.demo(&["task", "create", "fix", "--title", "Fix", "--body", "Body."]);
    repo.demo(&[
        "roadmap", "create", "auth", "--title", "Auth", "--body", "Summary.", "--tags", "cli,api",
    ]);
    repo.demo(&[
        "phase",
        "create",
        "design",
        "--title",
        "Design",
        "--number",
        "1",
        "--body",
        "Details.",
        "--roadmap",
        "auth",
    ]);
    repo.demo(&[
        "plan",
        "create",
        "impl",
        "--title",
        "Impl",
        "--implements",
        "task/fix",
        "--body",
        "The approach.",
    ]);
    let review: Value = serde_json::from_str(&repo.ok(&[
        "review",
        "start",
        "--on",
        "task/fix",
        "--no-edit",
        "--project",
        "demo",
        "--format",
        "json",
    ]))
    .unwrap();
    let id = review["id"].as_str().unwrap().to_string();
    repo.demo(&["review", "comment", &id, "--body", "Whole."]);
    repo.demo(&[
        "review",
        "comment",
        &id,
        "--quote",
        "Body.",
        "--body",
        "Anchored.",
    ]);
    (repo, id)
}

const CREATED_TASK: &str = "---
project: demo
title: Fix
status: open
priority: medium
created: <today>
---

Body.
";

const CREATED_ROADMAP: &str = "---
project: demo
roadmap: auth
title: Auth
phases:
- rdm:phase/auth/design
tags:
- cli
- api
---

Summary.
";

const CREATED_PHASE: &str = "---
phase: 1
title: Design
status: not-started
---

Details.
";

const CREATED_PLAN: &str = "---
project: demo
plan: impl
title: Impl
implements: rdm:task/fix
status: draft
created: <today>
updated: <today>
---

The approach.
";

const CREATED_REVIEW: &str = "---
id: <id>
author: tester
target:
  kind: task
  slug: fix
state: draft
created: <now>
comments:
- id: 1
  status: open
  anchor_state: whole-document
  body: Whole.
- id: 2
  status: open
  anchor:
    anchor_type: text-quote
    quote: Body.
    prefix: \"\"
    suffix: |+

  body: Anchored.
---
";

#[test]
fn every_kind_writes_the_same_bytes() {
    let (repo, id) = created_repo();
    let review = repo.read(&format!("reviews/{id}.md"));
    let created = review
        .lines()
        .find_map(|line| line.strip_prefix("created: "))
        .unwrap()
        .to_string();
    let read = |rel: &str| normalize(&repo.read(rel), &id, &created);

    assert_eq!(read("tasks/fix.md"), CREATED_TASK);
    assert_eq!(read("roadmaps/auth/roadmap.md"), CREATED_ROADMAP);
    assert_eq!(read("roadmaps/auth/design.md"), CREATED_PHASE);
    assert_eq!(read("plans/impl.md"), CREATED_PLAN);
    assert_eq!(read(&format!("reviews/{id}.md")), CREATED_REVIEW);

    repo.demo(&["task", "update", "fix", "--title", "Fix 2"]);
    repo.demo(&[
        "phase",
        "update",
        "1",
        "--title",
        "Design 2",
        "--roadmap",
        "auth",
    ]);
    repo.demo(&["roadmap", "update", "auth", "--title", "Auth 2"]);

    assert_eq!(
        read("tasks/fix.md"),
        CREATED_TASK.replace("title: Fix\n", "title: Fix 2\n")
    );
    assert_eq!(
        read("roadmaps/auth/design.md"),
        CREATED_PHASE.replace("title: Design\n", "title: Design 2\n")
    );
    assert_eq!(
        read("roadmaps/auth/roadmap.md"),
        CREATED_ROADMAP.replace("title: Auth\n", "title: Auth 2\n")
    );
}

/// A task in the format rdm writes today, with a key rdm does not declare.
const TASK_FIXTURE: &str = "---
project: demo
title: Fix
status: in-progress
priority: high
created: 2026-01-02
tags:
- cli
other_tool: keep me
---

The body.
";

const ROADMAP_FIXTURE: &str = "---
project: demo
roadmap: auth
title: Auth
phases:
- rdm:phase/auth/phase-2-build
other_tool: keep me
---

Summary.
";

/// A phase under its legacy `phase-<n>-<slug>` stem.
const PHASE_FIXTURE: &str = "---
phase: 2
title: Build
status: needs-review
other_tool: keep me
---

Details.
";

const SUPERSEDED_PLAN_FIXTURE: &str = "---
project: demo
plan: impl
title: Impl
implements: rdm:task/fix
status: draft
created: 2026-01-03
updated: 2026-01-03
---

Old approach.
";

const PLAN_FIXTURE: &str = "---
project: demo
plan: impl-v2
title: Impl v2
implements: rdm:task/fix
supersedes: rdm:plan/impl
status: draft
created: 2026-01-03
updated: 2026-01-04
other_tool: keep me
---

The approach.
";

const REVIEW_ID: &str = "2026-01-05-1200-abcd";

/// A submitted review with an anchored comment addressed at a commit, and an
/// open whole-document comment.
const REVIEW_FIXTURE: &str = "---
id: 2026-01-05-1200-abcd
author: alice
target:
  kind: task
  slug: fix
state: submitted
verdict: request-changes
created: 2026-01-05T12:00:00Z
comments:
- id: 1
  status: addressed
  applied_commit: 0123456789abcdef0123456789abcdef01234567
  anchor:
    anchor_type: text-quote
    quote: The body.
    prefix: \"\"
    suffix: \"\"
  body: Reword this.
  reply: Reworded.
- id: 2
  status: open
  anchor_state: whole-document
  body: Also this.
other_tool: keep me
---
";

fn fixture_repo() -> Repo {
    let repo = Repo::new();
    repo.write("tasks/fix.md", TASK_FIXTURE);
    repo.write("roadmaps/auth/roadmap.md", ROADMAP_FIXTURE);
    repo.write("roadmaps/auth/phase-2-build.md", PHASE_FIXTURE);
    repo.write("plans/impl.md", SUPERSEDED_PLAN_FIXTURE);
    repo.write("plans/impl-v2.md", PLAN_FIXTURE);
    repo.write(&format!("reviews/{REVIEW_ID}.md"), REVIEW_FIXTURE);
    repo
}

/// Fourteen hours ahead of UTC and twelve behind it are always on different
/// days, whatever the time, so a build that took today from UTC would stamp
/// both tasks alike.
#[test]
fn a_document_is_stamped_with_today_in_the_local_time_zone() {
    let repo = Repo::new();
    let created_in = |slug: &str, tz: &str| {
        let args = [
            "task",
            "create",
            slug,
            "--title",
            "T",
            "--no-edit",
            "--project",
            "demo",
        ];
        Repo::stdout_of(&args, repo.rdm_in_zone(tz, &args));
        let text = repo.read(&format!("tasks/{slug}.md"));
        text.lines()
            .find_map(|line| line.strip_prefix("created: "))
            .unwrap_or_else(|| panic!("no created date:\n{text}"))
            .to_string()
    };

    let ahead = created_in("ahead", "Etc/GMT-14");
    let behind = created_in("behind", "Etc/GMT+12");
    // `YYYY-MM-DD` sorts as the dates do.
    assert!(ahead > behind, "ahead: {ahead}, behind: {behind}");
}

#[test]
fn existing_files_read_and_update_as_before() {
    let repo = fixture_repo();

    let task = repo.show(&["task", "show", "fix"]);
    assert_eq!(task["title"], "Fix");
    assert_eq!(task["status"], "in-progress");
    assert_eq!(task["priority"], "high");
    assert_eq!(task["created"], "2026-01-02");
    assert_eq!(task["tags"], serde_json::json!(["cli"]));

    let roadmap = repo.show(&["roadmap", "show", "auth"]);
    assert_eq!(roadmap["title"], "Auth");
    assert_eq!(roadmap["phases"][0]["stem"], "phase-2-build");
    assert_eq!(roadmap["phases"][0]["number"], 2);
    assert_eq!(roadmap["phases"][0]["status"], "needs-review");

    let phase = repo.show(&["phase", "show", "2", "--roadmap", "auth"]);
    assert_eq!(phase["stem"], "phase-2-build");
    assert_eq!(phase["phase"], 2);
    assert_eq!(phase["title"], "Build");
    assert_eq!(phase["status"], "needs-review");

    let plan = repo.show(&["plan", "show", "impl-v2"]);
    assert_eq!(plan["title"], "Impl v2");
    assert_eq!(plan["status"], "draft");
    assert_eq!(plan["implements"], "rdm:task/fix");
    assert_eq!(plan["supersedes"], "rdm:plan/impl");
    assert_eq!(plan["created"], "2026-01-03");
    assert_eq!(plan["updated"], "2026-01-04");

    let review = repo.show(&["review", "show", REVIEW_ID]);
    assert_eq!(review["author"], "alice");
    assert_eq!(review["state"], "submitted");
    assert_eq!(review["verdict"], "request-changes");
    assert_eq!(review["target"]["kind"], "task");
    assert_eq!(review["target"]["slug"], "fix");
    let first = &review["comments"][0];
    assert_eq!(first["status"], "addressed");
    assert_eq!(
        first["applied_commit"],
        "0123456789abcdef0123456789abcdef01234567"
    );
    assert_eq!(first["anchor"]["quote"], "The body.");
    assert_eq!(first["reply"], "Reworded.");
    assert_eq!(review["comments"][1]["status"], "open");
    assert_eq!(review["comments"][1]["anchor_state"], "whole-document");

    repo.demo(&["task", "update", "fix", "--title", "Fix 2"]);
    repo.demo(&["roadmap", "update", "auth", "--title", "Auth 2"]);
    repo.demo(&[
        "phase",
        "update",
        "2",
        "--title",
        "Build 2",
        "--roadmap",
        "auth",
    ]);
    repo.demo(&["plan", "update", "impl-v2", "--title", "Impl v3"]);
    repo.ok(&[
        "review",
        "update",
        REVIEW_ID,
        "--comment",
        "2",
        "--status",
        "wont-fix",
        "--reply",
        "Not needed.",
        "--project",
        "demo",
    ]);

    assert_eq!(
        repo.read("tasks/fix.md"),
        TASK_FIXTURE.replace("title: Fix\n", "title: Fix 2\n")
    );
    assert_eq!(
        repo.read("roadmaps/auth/roadmap.md"),
        ROADMAP_FIXTURE.replace("title: Auth\n", "title: Auth 2\n")
    );
    assert_eq!(
        repo.read("roadmaps/auth/phase-2-build.md"),
        PHASE_FIXTURE.replace("title: Build\n", "title: Build 2\n")
    );
    let mut plan = repo.read("plans/impl-v2.md");
    for today in todays() {
        plan = plan.replace(&format!("updated: {today}\n"), "updated: <today>\n");
    }
    assert_eq!(
        plan,
        PLAN_FIXTURE
            .replace("title: Impl v2\n", "title: Impl v3\n")
            .replace("updated: 2026-01-04\n", "updated: <today>\n")
    );
    assert_eq!(
        repo.read(&format!("reviews/{REVIEW_ID}.md")),
        REVIEW_FIXTURE.replace(
            "  status: open\n  anchor_state: whole-document\n  body: Also this.\n",
            "  status: wont-fix\n  anchor_state: whole-document\n  body: Also this.\n  \
             reply: Not needed.\n"
        )
    );
    assert_eq!(repo.read("plans/impl.md"), SUPERSEDED_PLAN_FIXTURE);
}

/// Asserts `args` fails and names the file at `rel` on stderr.
fn assert_refuses_naming(repo: &Repo, args: &[&str], rel: &str) {
    let out = repo.rdm(&[args, &["--project", "demo"]].concat());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "rdm {args:?} succeeded: {stderr}");
    let path = format!("projects/demo/{rel}");
    assert!(
        stderr.contains(&path),
        "stderr does not name {path}: {stderr}"
    );
    assert!(repo.root().join(&path).exists());
}

#[test]
fn link_check_refuses_a_malformed_task_file() {
    let (repo, _) = created_repo();
    repo.edit("tasks/fix.md", "status: open", "status: bogus");
    assert_refuses_naming(&repo, &["link", "check"], "tasks/fix.md");
}

#[test]
fn link_check_refuses_a_malformed_roadmap_file() {
    let (repo, _) = created_repo();
    repo.edit(
        "roadmaps/auth/roadmap.md",
        "phases:\n- rdm:phase/auth/design\n",
        "status: bogus\nphases: nope\n",
    );
    assert_refuses_naming(&repo, &["link", "check"], "roadmaps/auth/roadmap.md");
}

#[test]
fn link_check_refuses_a_malformed_phase_file() {
    let (repo, _) = created_repo();
    repo.edit(
        "roadmaps/auth/design.md",
        "status: not-started",
        "status: bogus",
    );
    assert_refuses_naming(&repo, &["link", "check"], "roadmaps/auth/design.md");
}

#[test]
fn tag_list_refuses_a_malformed_roadmap_file() {
    let (repo, _) = created_repo();
    repo.edit(
        "roadmaps/auth/roadmap.md",
        "phases:\n- rdm:phase/auth/design\n",
        "status: bogus\nphases: nope\n",
    );
    assert_refuses_naming(&repo, &["tag", "list"], "roadmaps/auth/roadmap.md");
}
