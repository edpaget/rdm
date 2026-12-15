//! `rdm link check`, `rdm link list`, `rdm link resolve` and `rdm
//! backlinks`, pinned byte for byte against goldens under
//! `tests/fixtures/link-render/expected/`.
//!
//! The plan items are hand-written files with fixed dates and ids, and the
//! source repository is committed with a fixed identity and fixed dates, so
//! its SHAs, and so the output, depend on neither the clock nor the machine.
//! Each golden records the command, the exit status, stdout and stderr, with
//! the temporary paths replaced by `<root>` and `<source>`. Every case runs
//! from a directory outside any checkout unless it says otherwise. A case
//! may add one plan file for its own run (a document its kind's typed view
//! refuses, a phase in a roadmap directory with no `roadmap.md`, or a
//! roadmap whose `roadmap:` field disagrees with its directory), removed
//! again after it, with any directory written for it. The goldens are
//! written only by the ignored [`bless_link_render_goldens`] case, which
//! runs the binary.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command as StdCommand;

use assert_cmd::Command;
use tempfile::TempDir;

const BLESS: &str = "cargo nextest run -p rdm-cli --test cli_link_render --run-ignored only -E 'test(=bless_link_render_goldens)'";

/// The source repository's first commit: `src/lib.rs` and `gone.rs`.
const LIB_V1: &str =
    "fn one() {}\nfn two() {}\nfn three() {}\nfn four() {}\nfn five() {}\nfn six() {}\n";

/// The second commit's `src/lib.rs`; the second commit also deletes
/// `gone.rs`.
const LIB_V2: &str =
    "fn one() {}\nfn two() {}\nfn three() {}\nfn four_renamed() {}\nfn five() {}\nfn six() {}\n";

/// The plan files, relative to `projects/test/`. `{first}` and `{second}`
/// are the source repository's two commits, `{source}` its path.
const FILES: &[(&str, &str)] = &[
    (
        "project.md",
        "---
name: test
title: Test
source:
  repo: \"{source}\"
---
",
    ),
    (
        "roadmaps/alpha/roadmap.md",
        "---
project: test
roadmap: alpha
title: Alpha
phases:
- rdm:phase/alpha/phase-2-two
- rdm:phase/alpha/phase-10-ten
---

Needs [stamped](rdm:task/stamped) and [nothing](rdm:roadmap/nope).
",
    ),
    (
        "roadmaps/alpha/phase-2-two.md",
        "---
phase: 2
title: Two
status: done
---

Before [ten](rdm:phase/alpha/10), not [three](rdm:phase/alpha/3), for [stamped](rdm:task/stamped).
",
    ),
    (
        "roadmaps/alpha/phase-10-ten.md",
        "---
phase: 10
title: Ten
status: in-progress
commit: {first}
---

Code at [lib](rdm:src/src/lib.rs), after [gone](rdm:phase/alpha/phase-9-gone) and [two](rdm:phase/alpha/phase-2-two).
",
    ),
    (
        "roadmaps/beta/roadmap.md",
        "---
project: test
roadmap: beta
title: Beta
phases:
- rdm:phase/beta/phase-1-one
dependencies:
- rdm:roadmap/alpha
---

Follows [alpha](rdm:roadmap/alpha).
",
    ),
    (
        "roadmaps/beta/phase-1-one.md",
        "---
phase: 1
title: One
status: not-started
---

Wants [a plan](rdm:plan/nope).
",
    ),
    (
        "archive/roadmaps/old/roadmap.md",
        "---
project: test
roadmap: old
title: Old
phases:
- rdm:phase/old/phase-1-old
---

Once needed [stamped](rdm:task/stamped).
",
    ),
    (
        "archive/roadmaps/old/phase-1-old.md",
        "---
phase: 1
title: Old
status: done
---

Done for [two](rdm:phase/alpha/2).
",
    ),
    (
        "tasks/stamped.md",
        "---
project: test
title: Stamped
status: done
priority: medium
created: 2026-01-02
commit: {first}
---

Floating [lib](rdm:src/src/lib.rs) and [line](rdm:src/src/lib.rs#L2) and [gone](rdm:src/gone.rs).
",
    ),
    (
        "tasks/pinned.md",
        "---
project: test
title: Pinned
status: open
priority: low
created: 2026-01-03
---

Pinned [range](rdm:src/src/lib.rs@{first}#L3-L5), [commit](rdm:src@{second}), [gone](rdm:src/gone.rs@{second}), [nope](rdm:task/nope) and [stamped](rdm:task/stamped).
",
    ),
    (
        "tasks/broken.md",
        "---
project: test
title: Broken
status: open
priority: low
created: 2026-01-04
---

A [bad](rdm:foo/bar) link, a [review](rdm:review/2026-01-01-0000-zzzz) and [two](rdm:phase/alpha/phase-2-two).
",
    ),
    (
        "plans/plan-a.md",
        "---
project: test
plan: plan-a
title: Plan A
implements: rdm:task/stamped
status: approved
created: 2026-01-05
updated: 2026-01-05
---

Also touches [pinned](rdm:task/pinned) and [ghost](rdm:task/ghost).
",
    ),
    (
        "plans/plan-b.md",
        "---
project: test
plan: plan-b
title: Plan B
implements: rdm:plan/plan-a
status: draft
created: 2026-01-06
updated: 2026-01-06
---

Refines [plan a](rdm:plan/plan-a).
",
    ),
    (
        "reviews/2026-01-10-1000-aaaa.md",
        "---
id: 2026-01-10-1000-aaaa
author: tester
target:
  kind: change
  head: {second}
  base: {first}
state: submitted
verdict: comment
created: 2026-01-10T10:00:00Z
submitted: 2026-01-10T10:05:00Z
implements: rdm:plan/plan-a
change_branch: main
comments:
- id: 1
  status: addressed
  anchor_state: whole-document
  applied_commit: {second}
  applied_commit_repo: source
  body: See [line four](rdm:src/src/lib.rs#L4) and [stamped](rdm:task/stamped).
- id: 2
  status: open
  anchor:
    anchor_type: file-quote
    path: src/lib.rs
    quote: fn four_renamed() {}
    occurrence: 1
    start_line: 4
    end_line: 4
  body: Rename it back.
---

The change, linked to [two](rdm:phase/alpha/2).
",
    ),
    (
        "reviews/2026-01-11-1000-bbbb.md",
        "---
id: 2026-01-11-1000-bbbb
author: tester
target:
  kind: task
  slug: stamped
state: submitted
verdict: comment
created: 2026-01-11T10:00:00Z
submitted: 2026-01-11T10:05:00Z
comments:
- id: 1
  status: open
  anchor_state: whole-document
  body: Compare [pinned](rdm:task/pinned) and [two](rdm:phase/alpha/phase-2-two).
- id: 2
  status: open
  anchor_state: whole-document
  body: And [the plan](rdm:plan/plan-a).
---

Looks fine.
",
    ),
    (
        "runs/2026-01-12-0900-cccc.md",
        "---
id: 2026-01-12-0900-cccc
project: test
driver: dispatch-phase
task: stamped
status: closed
started: 2026-01-12T09:00:00Z
ended: 2026-01-12T09:30:00Z
stop_reason: done
---
",
    ),
];

/// A task whose frontmatter does not parse.
const MALFORMED_TASK: (&str, &str) = (
    "tasks/unparseable.md",
    "---\ntitle: [unclosed\n---\n\nUnparseable.\n",
);

/// A run record whose status the run model refuses; its body links a task.
const MALFORMED_RUN: (&str, &str) = (
    "runs/2026-01-13-0900-dddd.md",
    "---
id: 2026-01-13-0900-dddd
project: test
driver: dispatch-phase
task: stamped
status: sideways
started: 2026-01-13T09:00:00Z
---

For [stamped](rdm:task/stamped).
",
);

/// A phase whose roadmap directory holds no `roadmap.md`.
const ORPHAN_PHASE: (&str, &str) = (
    "roadmaps/orphan/phase-3-three.md",
    "---
phase: 3
title: Three
status: not-started
---
",
);

/// A roadmap whose `roadmap:` field names another roadmap than its
/// directory; its body links a missing task.
const MISNAMED_ROADMAP: (&str, &str) = (
    "roadmaps/delta/roadmap.md",
    "---
project: test
roadmap: epsilon
title: Delta
phases: []
---

Needs [nothing](rdm:task/nope).
",
);

/// A task linking a review, two of its comments (the review has comments 1
/// and 2), a fragment that names no comment, and a review that is not there.
const REVIEW_LINKS: (&str, &str) = (
    "tasks/review-links.md",
    "---
project: test
title: Review links
status: open
priority: low
created: 2026-01-13
---

The [review](rdm:review/2026-01-11-1000-bbbb), its [second comment](rdm:review/2026-01-11-1000-bbbb#c2), a [ninth](rdm:review/2026-01-11-1000-bbbb#c9), a [typo](rdm:review/2026-01-11-1000-bbbb#cX) and [no review](rdm:review/nope).
",
);

/// Where a case runs.
#[derive(Clone, Copy)]
enum Cwd {
    /// A directory outside any checkout.
    Outside,
    /// The source repository's checkout.
    Source,
}

/// One pinned run of the binary.
struct Case {
    /// The golden's file stem.
    name: String,
    /// The arguments after `rdm --root <root>`; `{first}` and `{second}`
    /// are the source repository's commits.
    args: Vec<String>,
    /// Where the case runs.
    cwd: Cwd,
    /// A plan file, relative to `projects/test/`, written for this case's
    /// run only, with any directory it needs.
    extra: Option<(&'static str, &'static str)>,
}

fn case(name: impl Into<String>, args: &[&str]) -> Case {
    Case {
        name: name.into(),
        args: args.iter().map(ToString::to_string).collect(),
        cwd: Cwd::Outside,
        extra: None,
    }
}

/// `case` in `human` and `json`.
fn both(name: &str, args: &[&str]) -> Vec<Case> {
    ["human", "json"]
        .into_iter()
        .map(|format| {
            let mut full = args.to_vec();
            full.extend_from_slice(&["--format", format]);
            case(format!("{name}.{format}"), &full)
        })
        .collect()
}

fn cases() -> Vec<Case> {
    let mut cases = Vec::new();
    // `link check`.
    cases.extend(both("check-project", &["link", "check"]));
    for mut c in both("check-project-in-source", &["link", "check"]) {
        c.cwd = Cwd::Source;
        cases.push(c);
    }
    cases.push(case(
        "check-project.markdown",
        &["link", "check", "--format", "markdown"],
    ));
    for (name, on) in [
        ("check-on-roadmap", "roadmap/alpha"),
        ("check-on-phase-number", "phase/alpha/10"),
        ("check-on-task", "task/pinned"),
        ("check-on-plan", "plan/plan-a"),
        ("check-on-change", "change/{second}"),
        ("check-on-bogus", "bogus"),
        ("check-on-missing-task", "task/missing"),
        ("check-on-missing-roadmap-phase", "phase/missing/3"),
    ] {
        cases.extend(both(name, &["link", "check", "--on", on]));
    }
    // A document its kind's typed view refuses fails the walk: a task, as
    // always, and a run record, now that runs are walked too.
    for (name, args, extra) in [
        (
            "check-project-malformed-task",
            &["link", "check"][..],
            MALFORMED_TASK,
        ),
        (
            "backlinks-malformed-task",
            &["backlinks", "task/stamped"][..],
            MALFORMED_TASK,
        ),
        (
            "check-project-malformed-run",
            &["link", "check"][..],
            MALFORMED_RUN,
        ),
        (
            "backlinks-malformed-run",
            &["backlinks", "task/stamped"][..],
            MALFORMED_RUN,
        ),
    ] {
        for mut c in both(name, args) {
            c.extra = Some(extra);
            cases.push(c);
        }
    }
    // `link list`.
    cases.extend(both("list-task", &["link", "list", "--on", "task/pinned"]));
    // `link resolve`.
    for (name, uri) in [
        ("resolve-existing", "rdm:task/stamped"),
        ("resolve-dangling", "rdm:task/nope"),
        ("resolve-phase-number", "rdm:phase/alpha/10"),
        ("resolve-code", "rdm:src/src/lib.rs#L2"),
        ("resolve-code-at-rev", "rdm:src/src/lib.rs@{first}#L3-L5"),
        ("resolve-commit", "rdm:src@{second}"),
        ("resolve-unknown-kind", "rdm:nope/x"),
    ] {
        cases.extend(both(name, &["link", "resolve", uri]));
    }
    // `backlinks`.
    for (name, reference) in [
        ("backlinks-task", "task/stamped"),
        ("backlinks-phase-number", "phase/alpha/2"),
        ("backlinks-phase-stem", "phase/alpha/phase-2-two"),
        ("backlinks-plan", "plan/plan-a"),
        ("backlinks-commit", "rdm:src@{second}"),
        ("backlinks-path", "rdm:src/src/lib.rs"),
        ("backlinks-path-line", "rdm:src/src/lib.rs#L4"),
        ("backlinks-change", "change/{second}"),
        ("backlinks-path-missing", "rdm:src/nope.rs"),
        ("backlinks-commit-unknown", "rdm:src@deadbeef0"),
    ] {
        cases.extend(both(name, &["backlinks", reference]));
    }
    // A roadmap is known by its directory: a numbered phase resolves with
    // no `roadmap.md` beside it, and a roadmap is checked and labelled by
    // its directory whatever its `roadmap:` field says.
    for (name, args, extra) in [
        (
            "resolve-phase-number-no-roadmap",
            &["link", "resolve", "rdm:phase/orphan/3"][..],
            ORPHAN_PHASE,
        ),
        (
            "check-project-misnamed-roadmap",
            &["link", "check"][..],
            MISNAMED_ROADMAP,
        ),
        (
            "check-on-misnamed-roadmap",
            &["link", "check", "--on", "roadmap/delta"][..],
            MISNAMED_ROADMAP,
        ),
    ] {
        for mut c in both(name, args) {
            c.extra = Some(extra);
            cases.push(c);
        }
    }
    // Links to a review and to its comments.
    for (name, args) in [
        (
            "check-on-review-links",
            &["link", "check", "--on", "task/review-links"][..],
        ),
        (
            "resolve-review",
            &["link", "resolve", "rdm:review/2026-01-11-1000-bbbb"][..],
        ),
        (
            "resolve-review-comment",
            &["link", "resolve", "rdm:review/2026-01-11-1000-bbbb#c2"][..],
        ),
        (
            "resolve-review-comment-missing",
            &["link", "resolve", "rdm:review/2026-01-11-1000-bbbb#c9"][..],
        ),
        (
            "backlinks-review",
            &["backlinks", "review/2026-01-11-1000-bbbb"][..],
        ),
    ] {
        for mut c in both(name, args) {
            c.extra = Some(REVIEW_LINKS);
            cases.push(c);
        }
    }
    cases
}

fn expected_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("rdm-cli has a parent directory")
        .join("tests/fixtures/link-render/expected")
}

/// `git` in `dir`, with a fixed identity and dates and no user or system
/// config, so a commit's SHA is the same on every machine.
fn git(dir: &Path, args: &[&str]) -> String {
    let out = StdCommand::new("git")
        .args(args)
        .current_dir(dir)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "Fixture")
        .env("GIT_AUTHOR_EMAIL", "fixture@example.com")
        .env("GIT_AUTHOR_DATE", "2026-01-01T00:00:00Z")
        .env("GIT_COMMITTER_NAME", "Fixture")
        .env("GIT_COMMITTER_EMAIL", "fixture@example.com")
        .env("GIT_COMMITTER_DATE", "2026-01-01T00:00:00Z")
        .output()
        .expect("run git");
    assert!(
        out.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).expect("git output is UTF-8")
}

/// The source repository: two commits on `main`. Returns its two SHAs.
fn source_repo(dir: &Path) -> (String, String) {
    git(dir, &["init", "-q", "-b", "main"]);
    fs::create_dir_all(dir.join("src")).expect("create src");
    fs::write(dir.join("src/lib.rs"), LIB_V1).expect("write lib.rs");
    fs::write(dir.join("gone.rs"), "fn gone() {}\n").expect("write gone.rs");
    git(dir, &["add", "."]);
    git(dir, &["commit", "-q", "-m", "first"]);
    let first = git(dir, &["rev-parse", "HEAD"]).trim().to_string();
    fs::write(dir.join("src/lib.rs"), LIB_V2).expect("write lib.rs");
    fs::remove_file(dir.join("gone.rs")).expect("remove gone.rs");
    git(dir, &["commit", "-q", "-am", "second"]);
    let second = git(dir, &["rev-parse", "HEAD"]).trim().to_string();
    (first, second)
}

/// `rdm` against `root`, with the host's plan-repo and session variables
/// cleared, and state and config in temp dirs.
fn rdm(root: &Path, config: &Path, state: &Path) -> Command {
    let mut cmd = Command::cargo_bin("rdm").expect("rdm binary");
    cmd.env_remove("RDM_ROOT")
        .env_remove("RDM_PROJECT")
        .env_remove("RDM_FORMAT")
        .env_remove("CLAUDE_CODE_SESSION_ID")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env("TZ", "UTC")
        .env("RDM_SESSION", "cli-link-render-test")
        .env("XDG_STATE_HOME", state)
        .env("XDG_CONFIG_HOME", config)
        .arg("--root")
        .arg(root);
    cmd
}

/// Replaces each temporary path in `text` with its placeholder, the
/// canonical form too, longest first.
fn normalize(text: &str, paths: &[(&Path, &str)]) -> String {
    let mut pairs: Vec<(String, &str)> = Vec::new();
    for (path, placeholder) in paths {
        pairs.push((path.display().to_string(), placeholder));
        if let Ok(canonical) = path.canonicalize() {
            pairs.push((canonical.display().to_string(), placeholder));
        }
    }
    pairs.sort_by_key(|(path, _)| std::cmp::Reverse(path.len()));
    let mut text = text.to_string();
    for (path, placeholder) in pairs {
        text = text.replace(&path, placeholder);
    }
    text
}

/// The goldens, captured from the binary over the hand-written plan repo.
fn capture() -> Vec<(String, String)> {
    let root = TempDir::new().expect("temp plan root");
    let config = TempDir::new().expect("temp config home");
    let state = TempDir::new().expect("temp state dir");
    let source = TempDir::new().expect("temp source repo");
    let outside = TempDir::new().expect("temp cwd");
    let (first, second) = source_repo(source.path());
    let source_text = source.path().display().to_string();

    let out = rdm(root.path(), config.path(), state.path())
        .arg("init")
        .current_dir(outside.path())
        .output()
        .expect("run rdm init");
    assert!(
        out.status.success(),
        "rdm init failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let project = root.path().join("projects/test");
    for (path, text) in FILES {
        let path = project.join(path);
        fs::create_dir_all(path.parent().expect("a file has a parent")).expect("create dir");
        let text = text
            .replace("{first}", &first)
            .replace("{second}", &second)
            .replace("{source}", &source_text);
        fs::write(path, text).expect("write plan file");
    }

    let mut goldens = Vec::new();
    for case in cases() {
        let args: Vec<String> = case
            .args
            .iter()
            .map(|arg| arg.replace("{first}", &first).replace("{second}", &second))
            .collect();
        let cwd = match case.cwd {
            Cwd::Outside => outside.path(),
            Cwd::Source => source.path(),
        };
        // The case's plan file, and the outermost directory written for it,
        // if any: removing that directory removes the file too.
        let extra = case.extra.map(|(path, text)| {
            let path = project.join(path);
            let created = path
                .ancestors()
                .skip(1)
                .take_while(|dir| !dir.exists())
                .last()
                .map(Path::to_path_buf);
            fs::create_dir_all(path.parent().expect("a file has a parent"))
                .expect("create the case's directory");
            fs::write(&path, text).expect("write the case's plan file");
            (path, created)
        });
        let out = rdm(root.path(), config.path(), state.path())
            .args(&args)
            .args(["--project", "test"])
            .current_dir(cwd)
            .output()
            .expect("run rdm");
        match extra {
            Some((_, Some(dir))) => fs::remove_dir_all(dir).expect("remove the case's directory"),
            Some((path, None)) => fs::remove_file(path).expect("remove the case's plan file"),
            None => {}
        }
        let status = out
            .status
            .code()
            .map_or_else(|| "signal".to_string(), |code| code.to_string());
        let text = format!(
            "$ rdm {} --project test\nstatus: {status}\n--- stdout\n{}--- stderr\n{}",
            args.join(" "),
            String::from_utf8(out.stdout).expect("stdout is UTF-8"),
            String::from_utf8(out.stderr).expect("stderr is UTF-8"),
        );
        let text = normalize(
            &text,
            &[(root.path(), "<root>"), (source.path(), "<source>")],
        );
        goldens.push((format!("{}.txt", case.name), text));
    }
    goldens
}

#[test]
fn output_matches_committed_goldens() {
    for (name, captured) in capture() {
        let path = expected_dir().join(&name);
        let committed = fs::read_to_string(&path).unwrap_or_default();
        assert!(
            captured == committed,
            "rdm link output drifted from {}.\n--- captured ---\n{captured}\n--- committed ---\n{committed}\nIf the change is intentional, re-bless with:\n  {BLESS}\nand review `git diff tests/fixtures/link-render/expected/`.",
            path.display()
        );
    }
}

/// Rewrites the goldens from the binary. Run deliberately (see [`BLESS`]),
/// then review the diff.
#[test]
#[ignore = "writes tests/fixtures/link-render/expected/; run deliberately to re-bless"]
fn bless_link_render_goldens() {
    let dir = expected_dir();
    if dir.is_dir() {
        fs::remove_dir_all(&dir).expect("clear expected dir");
    }
    fs::create_dir_all(&dir).expect("create expected dir");
    for (name, text) in capture() {
        fs::write(dir.join(name), text).expect("write golden");
    }
}
