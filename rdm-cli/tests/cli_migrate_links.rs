//! `rdm migrate links` respells every bare reference in a plan repo as an
//! `rdm:` link, in one changeset, changing nothing else; a second run stages
//! nothing, and `--dry-run` reports without staging.

use std::fs;
use std::path::{Path, PathBuf};

use assert_cmd::Command;
use serde_json::{Value, json};
use tempfile::TempDir;

struct Repo {
    dir: TempDir,
    state: TempDir,
}

impl Repo {
    /// An initialized plan repo with projects `test` and `other`, committed.
    fn new() -> Self {
        let repo = Repo {
            dir: TempDir::new().unwrap(),
            state: TempDir::new().unwrap(),
        };
        repo.ok(&["init"]);
        repo.ok(&["project", "create", "test", "--title", "Test"]);
        repo.ok(&["project", "create", "other", "--title", "Other"]);
        repo.ok(&["commit", "-m", "init"]);
        repo
    }

    /// [`Repo::new`] plus roadmap `alpha` (two phases, depending on `beta`)
    /// and roadmap `beta` in project `test`, written by rdm and committed,
    /// so every reference is already a link.
    fn linked() -> Self {
        let repo = Repo::new();
        for slug in ["alpha", "beta"] {
            repo.ok(&[
                "roadmap",
                "create",
                slug,
                "--title",
                slug,
                "--body",
                "Road.",
                "--no-edit",
                "--project",
                "test",
            ]);
        }
        for (number, slug) in [("1", "first"), ("2", "second")] {
            repo.ok(&[
                "phase",
                "create",
                slug,
                "--title",
                slug,
                "--number",
                number,
                "--body",
                "Phase.",
                "--no-edit",
                "--roadmap",
                "alpha",
                "--project",
                "test",
            ]);
        }
        repo.ok(&[
            "roadmap",
            "depend",
            "alpha",
            "--on",
            "beta",
            "--project",
            "test",
        ]);
        repo.ok(&["commit", "-m", "seed"]);
        repo
    }

    /// [`Repo::linked`] with alpha respelled bare, plus a bare archived
    /// roadmap, a bare roadmap in project `other`, a bare plan and a bare
    /// review, and `rdm.toml` declaring no floor — all committed outside
    /// rdm.
    fn bare() -> Self {
        let repo = Repo::linked();
        let alpha = repo
            .read(ALPHA)
            .replace("rdm:phase/alpha/", "")
            .replace("rdm:roadmap/", "");
        repo.write(ALPHA, &alpha);
        repo.write(ARCHIVED, ARCHIVED_ROADMAP);
        repo.write(GAMMA, GAMMA_ROADMAP);
        repo.write(PLAN, BARE_PLAN);
        repo.write(REVIEW, BARE_REVIEW);
        repo.write("rdm.toml", "");
        repo.git_commit_all("bare references");
        repo
    }

    fn cmd(&self) -> Command {
        let mut cmd = Command::cargo_bin("rdm").unwrap();
        cmd.env_remove("RDM_ROOT")
            .env_remove("RDM_PROJECT")
            .env_remove("RDM_FORMAT")
            .env_remove("CLAUDE_CODE_SESSION_ID")
            .env("RDM_SESSION", "cli-migrate-links-test")
            .env("XDG_STATE_HOME", self.state.path())
            .env("XDG_CONFIG_HOME", "/dev/null/nonexistent")
            .arg("--root")
            .arg(self.dir.path());
        cmd
    }

    fn ok(&self, args: &[&str]) -> String {
        let out = self.cmd().args(args).output().unwrap();
        assert!(
            out.status.success(),
            "rdm {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.dir.path().join(rel)
    }

    fn read(&self, rel: &str) -> String {
        fs::read_to_string(self.path(rel)).unwrap()
    }

    fn write(&self, rel: &str, content: &str) {
        let path = self.path(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    /// Commits whatever the test edited by hand, outside rdm.
    fn git_commit_all(&self, message: &str) {
        git(self.dir.path(), &["add", "-A"]);
        git(self.dir.path(), &["commit", "-q", "-m", message]);
    }

    /// The paths in this session's uncommitted changeset, sorted.
    fn staged(&self) -> Vec<String> {
        let status: Value =
            serde_json::from_str(&self.ok(&["status", "--format", "json"])).unwrap();
        let mut paths: Vec<String> = status["changes"]["user"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["path"].as_str().unwrap().to_string())
            .collect();
        paths.sort();
        paths
    }

    /// Every file of the plan repo outside `.git`, with its bytes.
    fn snapshot(&self) -> Vec<(String, Vec<u8>)> {
        let mut files = Vec::new();
        let mut dirs = vec![self.dir.path().to_path_buf()];
        while let Some(dir) = dirs.pop() {
            for entry in fs::read_dir(&dir).unwrap() {
                let path = entry.unwrap().path();
                if path.file_name().is_some_and(|name| name == ".git") {
                    continue;
                }
                if path.is_dir() {
                    dirs.push(path);
                } else {
                    let rel = path.strip_prefix(self.dir.path()).unwrap();
                    files.push((rel.display().to_string(), fs::read(&path).unwrap()));
                }
            }
        }
        files.sort();
        files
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

const ALPHA: &str = "projects/test/roadmaps/alpha/roadmap.md";
const ARCHIVED: &str = "projects/test/archive/roadmaps/old/roadmap.md";
const GAMMA: &str = "projects/other/roadmaps/gamma/roadmap.md";
const PLAN: &str = "projects/other/plans/p1.md";
const REVIEW: &str = "projects/test/reviews/2026-07-01-1200-ffff.md";

const ARCHIVED_ROADMAP: &str = "---
project: test
roadmap: old
title: Old
phases:
- phase-1-done
dependencies:
- beta
---

Archived.
";

const GAMMA_ROADMAP: &str = "---
project: other
roadmap: gamma
title: Gamma
phases:
- phase-1-g
---

Gamma.
";

const BARE_PLAN: &str = "---
project: other
plan: p1
title: Plan one
implements: phase/gamma/phase-1-g
status: draft
created: 2026-07-01
updated: 2026-07-01
---

Plan body.
";

/// A review with a bare `implements` and a bare nested
/// `comments[].document`, which is not a top-level reference field.
const BARE_REVIEW: &str = "---
id: 2026-07-01-1200-ffff
author: fixture
target:
  kind: change
  head: aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
state: submitted
verdict: comment
created: 2026-07-01T12:00:00Z
implements: plan/p1
comments:
- id: 1
  status: open
  document: phase/alpha/phase-1-first
  body: A comment.
---

Review summary.
";

/// The entries of the top-level list `field` of the frontmatter of
/// `content`, block style.
fn frontmatter_list(content: &str, field: &str) -> Vec<String> {
    let header = format!("{field}:");
    content
        .lines()
        .skip_while(|line| *line != header)
        .skip(1)
        .take_while(|line| line.starts_with("- "))
        .map(|line| line["- ".len()..].to_string())
        .collect()
}

/// The value of the top-level scalar `field` of `content`.
fn frontmatter_scalar(content: &str, field: &str) -> String {
    let prefix = format!("{field}: ");
    content
        .lines()
        .find_map(|line| line.strip_prefix(&prefix))
        .unwrap()
        .to_string()
}

fn links_floor() -> String {
    // The floor is the running rdm's own version or lower; reading it back
    // from what a roadmap write stamps keeps the test off the constant.
    let repo = Repo::linked();
    let config: toml::Table = repo.read("rdm.toml").parse().unwrap();
    config["min_rdm_version"].as_str().unwrap().to_string()
}

#[test]
fn migrate_links_respells_every_bare_reference_in_one_changeset() {
    let repo = Repo::bare();
    let show_before = repo.ok(&["roadmap", "show", "alpha", "--project", "test"]);
    let deps_before = repo.ok(&["roadmap", "deps", "--project", "test"]);
    assert!(
        frontmatter_list(&repo.read(ALPHA), "phases")
            .iter()
            .all(|entry| !entry.starts_with("rdm:"))
    );

    repo.ok(&["migrate", "links"]);

    for (path, fields) in [
        (ALPHA, &["phases", "dependencies"][..]),
        (ARCHIVED, &["phases", "dependencies"][..]),
        (GAMMA, &["phases"][..]),
    ] {
        let content = repo.read(path);
        for field in fields {
            let entries = frontmatter_list(&content, field);
            assert!(!entries.is_empty(), "{field} of {path}:\n{content}");
            for entry in entries {
                assert!(entry.starts_with("rdm:"), "{entry} in {path}:\n{content}");
            }
        }
    }
    assert_eq!(
        frontmatter_scalar(&repo.read(PLAN), "implements"),
        "rdm:phase/gamma/phase-1-g"
    );
    let review = repo.read(REVIEW);
    assert_eq!(frontmatter_scalar(&review, "implements"), "rdm:plan/p1");
    assert_eq!(
        review,
        BARE_REVIEW.replace("implements: plan/p1", "implements: rdm:plan/p1"),
        "only the top-level implements changes"
    );

    let mut expected = vec![ALPHA, ARCHIVED, GAMMA, PLAN, REVIEW, "rdm.toml"];
    expected.sort();
    assert_eq!(repo.staged(), expected);
    let config: toml::Table = repo.read("rdm.toml").parse().unwrap();
    assert_eq!(
        config["min_rdm_version"].as_str().unwrap(),
        links_floor().as_str()
    );

    assert_eq!(
        repo.ok(&["roadmap", "show", "alpha", "--project", "test"]),
        show_before
    );
    assert_eq!(
        repo.ok(&["roadmap", "deps", "--project", "test"]),
        deps_before
    );

    repo.ok(&["commit", "-m", "migrate"]);
    let committed = git(
        repo.dir.path(),
        &["show", "--name-only", "--format=", "HEAD"],
    );
    let mut committed: Vec<&str> = committed.lines().filter(|l| !l.is_empty()).collect();
    committed.sort();
    assert_eq!(committed, expected);
}

/// A hand-written roadmap: keys out of struct order, a comment, every
/// quoting style, a flow list, unknown keys between declared ones, an entry
/// already a link and one no link can spell.
const HAND_WRITTEN_ROADMAP: &str = "---
roadmap: alpha
# hand-written comment
phases:
- phase-1-first
- 'phase-2-second'
- \"phase-3-third\"
- rdm:phase/alpha/phase-4-fourth
- a/b
owner_tool: 1.10
dependencies: [beta, 'gamma']
code: 0123456
notes: |
  keep me
extra: [x, y]
tags: [x]
title: Alpha
project: test
---

Body mentions phase-1-first and beta.
";

/// [`HAND_WRITTEN_ROADMAP`] with only its reference entries respelled.
const HAND_WRITTEN_ROADMAP_MIGRATED: &str = "---
roadmap: alpha
# hand-written comment
phases:
- rdm:phase/alpha/phase-1-first
- 'rdm:phase/alpha/phase-2-second'
- \"rdm:phase/alpha/phase-3-third\"
- rdm:phase/alpha/phase-4-fourth
- a/b
owner_tool: 1.10
dependencies: [rdm:roadmap/beta, 'rdm:roadmap/gamma']
code: 0123456
notes: |
  keep me
extra: [x, y]
tags: [x]
title: Alpha
project: test
---

Body mentions phase-1-first and beta.
";

#[test]
fn migrate_links_changes_nothing_but_reference_spellings() {
    let repo = Repo::new();
    repo.write(ALPHA, HAND_WRITTEN_ROADMAP);
    repo.write(REVIEW, BARE_REVIEW);
    repo.git_commit_all("hand-written");

    repo.ok(&["migrate", "links"]);

    assert_eq!(repo.read(ALPHA), HAND_WRITTEN_ROADMAP_MIGRATED);
    assert_eq!(
        repo.read(REVIEW),
        BARE_REVIEW.replace("implements: plan/p1", "implements: rdm:plan/p1")
    );
}

#[test]
fn migrate_links_twice_stages_nothing_the_second_time() {
    let repo = Repo::bare();
    // One entry of each kind the migration leaves alone.
    let alpha = repo.read(ALPHA).replace(
        "- phase-2-second\n",
        "- phase-2-second\n- a/b\n- rdm:phase/other/x\n- &anchored phase-9-z\n",
    );
    repo.write(ALPHA, &alpha);
    repo.git_commit_all("odd entries");

    repo.ok(&["migrate", "links"]);
    repo.ok(&["commit", "-m", "migrate"]);
    let config = repo.read("rdm.toml");
    let before = repo.snapshot();

    // The anchored entry is still there, and still said so.
    assert_eq!(
        repo.ok(&["migrate", "links"]),
        format!(
            "No bare references to migrate; 1 left as written:\n  \
             {ALPHA} phases: \"phase-9-z\" (anchored — edit by hand)\n"
        )
    );
    assert_eq!(repo.staged(), Vec::<String>::new());
    assert_eq!(repo.read("rdm.toml"), config);
    assert_eq!(repo.snapshot(), before);

    // A repo rdm wrote, all links already, has nothing to migrate the
    // first time.
    let fresh = Repo::linked();
    let before = fresh.snapshot();
    assert_eq!(
        fresh.ok(&["migrate", "links"]),
        "No bare references to migrate.\n"
    );
    assert_eq!(fresh.staged(), Vec::<String>::new());
    assert_eq!(fresh.snapshot(), before);
}

#[test]
fn migrate_links_dry_run_reports_and_stages_nothing() {
    let repo = Repo::bare();
    let before = repo.snapshot();
    let floor = links_floor();

    let human = repo.ok(&["migrate", "links", "--dry-run"]);
    assert_eq!(
        human,
        format!(
            "Would rewrite 5 document(s):\n  \
             {GAMMA} (phases)\n  \
             {PLAN} (implements)\n  \
             {ALPHA} (phases, dependencies)\n  \
             {ARCHIVED} (phases, dependencies)\n  \
             {REVIEW} (implements)\n\
             Would raise min_rdm_version in rdm.toml to {floor}\n"
        )
    );

    let report: Value =
        serde_json::from_str(&repo.ok(&["migrate", "links", "--dry-run", "--format", "json"]))
            .unwrap();
    assert_eq!(
        report,
        json!({
            "dry_run": true,
            "documents": [
                {"path": GAMMA, "project": "other", "kind": "roadmap", "id": "gamma", "fields": ["phases"]},
                {"path": PLAN, "project": "other", "kind": "plan", "id": "p1", "fields": ["implements"]},
                {"path": ALPHA, "project": "test", "kind": "roadmap", "id": "alpha", "fields": ["phases", "dependencies"]},
                {"path": ARCHIVED, "project": "test", "kind": "roadmap", "id": "old", "fields": ["phases", "dependencies"]},
                {"path": REVIEW, "project": "test", "kind": "review", "id": "2026-07-01-1200-ffff", "fields": ["implements"]},
            ],
            "min_rdm_version": floor,
            "skipped": [],
        })
    );

    assert_eq!(repo.snapshot(), before);
    assert_eq!(repo.staged(), Vec::<String>::new());
}

#[test]
fn migrate_links_reports_the_references_it_leaves_as_written() {
    let repo = Repo::bare();
    // Respelling gamma's anchored `phases` would change `x_mirror` and
    // `dependencies` through the aliases, so both are left, in every run,
    // and reported; so is old's entry written as a multi-line block scalar.
    let gamma = GAMMA_ROADMAP.replace(
        "phases:\n- phase-1-g\n",
        "phases: &ps\n- phase-1-g\nx_mirror: *ps\ndependencies: *ps\n",
    );
    repo.write(GAMMA, &gamma);
    let multi_line = "- |\n  phase-2-two\n  lines\n";
    let archived =
        ARCHIVED_ROADMAP.replace("- phase-1-done\n", &format!("- phase-1-done\n{multi_line}"));
    repo.write(ARCHIVED, &archived);
    repo.git_commit_all("anchored gamma, multi-line old");
    let floor = links_floor();
    let left = |verb: &str| {
        format!(
            "{verb} 3 bare reference(s) as written:\n  \
             {GAMMA} phases: \"phase-1-g\" (anchored — edit by hand)\n  \
             {GAMMA} dependencies: \"phase-1-g\" (aliased — edit by hand)\n  \
             {ARCHIVED} phases: \"phase-2-two\\nlines\\n\" (multi-line block scalar — edit by hand)\n"
        )
    };
    let rewritten = format!(
        "  {PLAN} (implements)\n  \
         {ALPHA} (phases, dependencies)\n  \
         {ARCHIVED} (phases, dependencies)\n  \
         {REVIEW} (implements)\n"
    );

    assert_eq!(
        repo.ok(&["migrate", "links", "--dry-run"]),
        format!(
            "Would rewrite 4 document(s):\n{rewritten}\
             Would raise min_rdm_version in rdm.toml to {floor}\n{}",
            left("Would leave")
        )
    );
    let report: Value =
        serde_json::from_str(&repo.ok(&["migrate", "links", "--dry-run", "--format", "json"]))
            .unwrap();
    assert_eq!(
        report["skipped"],
        json!([
            {
                "path": GAMMA,
                "project": "other",
                "kind": "roadmap",
                "id": "gamma",
                "field": "phases",
                "value": "phase-1-g",
                "reason": "anchored",
            },
            {
                "path": GAMMA,
                "project": "other",
                "kind": "roadmap",
                "id": "gamma",
                "field": "dependencies",
                "value": "phase-1-g",
                "reason": "alias",
            },
            {
                "path": ARCHIVED,
                "project": "test",
                "kind": "roadmap",
                "id": "old",
                "field": "phases",
                "value": "phase-2-two\nlines\n",
                "reason": "multi-line-block",
            },
        ])
    );

    assert_eq!(
        repo.ok(&["migrate", "links"]),
        format!(
            "Rewrote 4 document(s):\n{rewritten}\
             Raised min_rdm_version in rdm.toml to {floor}\n{}",
            left("Left")
        )
    );
    assert_eq!(repo.read(GAMMA), gamma);
    assert!(
        repo.read(ARCHIVED).contains(multi_line),
        "{}",
        repo.read(ARCHIVED)
    );
    repo.ok(&["commit", "-m", "migrate"]);

    let report: Value =
        serde_json::from_str(&repo.ok(&["migrate", "links", "--format", "json"])).unwrap();
    assert_eq!(report["documents"], json!([]));
    assert_eq!(report["skipped"][0]["value"], "phase-1-g");
    assert_eq!(repo.staged(), Vec::<String>::new());
}

#[test]
fn migrate_links_leaves_null_reference_fields_as_written() {
    let repo = Repo::new();
    let nulls = [("n1", "null"), ("n2", "~"), ("n3", "Null"), ("n4", "")];
    for (slug, null) in nulls {
        let dependencies = if null.is_empty() {
            "dependencies:\n".to_string()
        } else {
            format!("dependencies: {null}\n")
        };
        repo.write(
            &format!("projects/test/roadmaps/{slug}/roadmap.md"),
            &format!(
                "---\nproject: test\nroadmap: {slug}\ntitle: {slug}\nphases: []\n{dependencies}---\n\nNull.\n"
            ),
        );
    }
    repo.write(
        PLAN,
        &BARE_PLAN.replace(
            "implements: phase/gamma/phase-1-g\n",
            "implements: rdm:phase/gamma/phase-1-g\nsupersedes: ~\n",
        ),
    );
    repo.write(
        REVIEW,
        &BARE_REVIEW.replace("implements: plan/p1\n", "implements:\n"),
    );
    repo.git_commit_all("null references");
    let before = repo.snapshot();

    for args in [
        &["migrate", "links", "--dry-run"][..],
        &["migrate", "links"][..],
    ] {
        assert_eq!(repo.ok(args), "No bare references to migrate.\n");
    }
    let report: Value =
        serde_json::from_str(&repo.ok(&["migrate", "links", "--format", "json"])).unwrap();
    assert_eq!(report["documents"], json!([]));
    assert_eq!(report["skipped"], json!([]));

    assert_eq!(repo.snapshot(), before);
    assert_eq!(repo.staged(), Vec::<String>::new());
    for (slug, _) in nulls {
        repo.ok(&["roadmap", "show", slug, "--project", "test"]);
    }
}

#[test]
fn migrate_links_refuses_with_unparseable_rdm_toml_and_writes_nothing() {
    let repo = Repo::bare();
    repo.write("rdm.toml", "invalid = [\n");
    repo.git_commit_all("break rdm.toml");
    let before = repo.snapshot();

    for args in [
        &["migrate", "links"][..],
        &["migrate", "links", "--dry-run"][..],
    ] {
        let out = repo.cmd().args(args).output().unwrap();
        assert!(!out.status.success(), "rdm {args:?} succeeded");
        let stderr = String::from_utf8_lossy(&out.stderr);
        for needle in ["rdm.toml", "fix the TOML syntax in rdm.toml"] {
            assert!(stderr.contains(needle), "{needle} missing from: {stderr}");
        }
    }

    assert_eq!(repo.snapshot(), before);
    assert_eq!(repo.staged(), Vec::<String>::new());
}
