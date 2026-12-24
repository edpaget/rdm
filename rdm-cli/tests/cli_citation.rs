//! `rdm citation to`, `from` and `list` over a real plan repo and a real git
//! source repo: which revision each reads, what each prints, and what is
//! refused.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use tempfile::TempDir;

#[path = "common/sandbox.rs"]
mod sandbox;
use sandbox::git_test_support::git;

const LANDING: &str = "# Landing\n\n## Refuse a stale review\n\n## Notes\n";

const LAND: &str = "\
struct Landing;

impl Landing {
    // docs/landing.md#refuse-a-stale-review
    // Compares the reviewed head with the branch tip.
    fn refuse() {}
}
";

/// A plan repo with project `demo`, whose source is a git repo beside it on
/// branch `main` that holds [`LANDING`] and [`LAND`].
struct Repos {
    plan: TempDir,
    /// Holds the source repo one level down, so a worktree beside it stays
    /// inside this directory.
    sources: TempDir,
    source: PathBuf,
    config: TempDir,
}

impl Repos {
    fn new() -> Repos {
        let sources = TempDir::new().unwrap();
        let source = sources.path().join("repo");
        std::fs::create_dir_all(&source).unwrap();
        git(&source, &["init", "-b", "main"]);
        let repos = Repos {
            plan: TempDir::new().unwrap(),
            sources,
            source,
            config: TempDir::new().unwrap(),
        };
        repos.commit(&[("docs/landing.md", LANDING), ("src/land.rs", LAND)]);
        repos.ok(&["init"]);
        repos.ok(&["project", "create", "demo"]);
        let source = repos.source.to_str().unwrap();
        repos.ok(&["project", "update", "demo", "--source-repo", source]);
        repos
    }

    /// Commits `files`, path then content, to the source repo's checked-out
    /// branch; returns the commit's SHA.
    fn commit(&self, files: &[(&str, &str)]) -> String {
        commit(&self.source, files)
    }

    /// `rdm <args>` run in `cwd`: its exit code, stdout and stderr.
    fn run_in(&self, cwd: &Path, args: &[&str]) -> (Option<i32>, String, String) {
        let out = sandbox::rdm()
            .env("RDM_SESSION", "cli-citation-test")
            .env("XDG_CONFIG_HOME", self.config.path())
            .env("XDG_STATE_HOME", self.config.path())
            .current_dir(cwd)
            .arg("--root")
            .arg(self.plan.path())
            .args(args)
            .output()
            .unwrap();
        (
            out.status.code(),
            String::from_utf8(out.stdout).unwrap(),
            String::from_utf8(out.stderr).unwrap(),
        )
    }

    /// `rdm <args>`, run outside both repos, asserting success: its stdout.
    fn ok(&self, args: &[&str]) -> String {
        let (code, stdout, stderr) = self.run_in(self.config.path(), args);
        assert_eq!(code, Some(0), "rdm {args:?}: {stderr}");
        stdout
    }

    /// `rdm citation <args> --project demo` as text.
    fn text(&self, args: &[&str]) -> String {
        self.ok(&citation_args(args, "human"))
    }

    /// `rdm citation <args> --project demo --format json`.
    fn json(&self, args: &[&str]) -> Value {
        json_of(&self.ok(&citation_args(args, "json")))
    }

    /// `rdm citation <args> --project demo`, asserting it exits 1 and prints
    /// nothing on stdout; its stderr.
    fn refused(&self, args: &[&str]) -> String {
        let (code, stdout, stderr) = self.run_in(self.config.path(), &citation_args(args, "human"));
        assert_eq!(code, Some(1), "rdm citation {args:?}: {stdout}{stderr}");
        assert_eq!(stdout, "", "rdm citation {args:?}");
        stderr
    }
}

/// Commits `files` in the checkout at `dir`; returns the commit's SHA.
fn commit(dir: &Path, files: &[(&str, &str)]) -> String {
    write(dir, files);
    git(dir, &["add", "--all"]);
    git(dir, &["commit", "-m", "change"]);
    let head = git(dir, &["rev-parse", "HEAD"]);
    String::from_utf8(head.stdout).unwrap().trim().to_string()
}

fn write(dir: &Path, files: &[(&str, &str)]) {
    for (path, content) in files {
        let path = dir.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content).unwrap();
    }
}

fn citation_args<'a>(args: &[&'a str], format: &'a str) -> Vec<&'a str> {
    let mut all = vec!["citation"];
    all.extend(args);
    all.extend(["--project", "demo", "--format", format]);
    all
}

fn json_of(stdout: &str) -> Value {
    serde_json::from_str(stdout).unwrap_or_else(|e| panic!("{e}: {stdout}"))
}

/// Each citation of `output` as `<path>:<line> <document>#<heading>`.
fn cited(output: &Value) -> Vec<String> {
    output["citations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|citation| {
            format!(
                "{}:{} {}#{}",
                citation["path"].as_str().unwrap(),
                citation["line"],
                citation["document"].as_str().unwrap(),
                citation["heading"].as_str().unwrap()
            )
        })
        .collect()
}

const REFUSAL: &str = "src/land.rs:4 docs/landing.md#refuse-a-stale-review";

#[test]
fn a_section_lists_the_file_line_text_and_item_citing_it() {
    let repos = Repos::new();
    let query = ["to", "docs/landing.md#refuse-a-stale-review"];
    let text = repos.text(&query);
    let row = text
        .lines()
        .find(|line| line.contains("src/land.rs:4"))
        .unwrap_or_else(|| panic!("no row: {text}"));
    for cell in [
        "function Landing::refuse (4-6)",
        "Compares the reviewed head with the branch tip.",
    ] {
        assert!(row.contains(cell), "{cell}: {text}");
    }
    let output = repos.json(&query);
    assert_eq!(cited(&output), [REFUSAL]);
    assert_eq!(
        output["citations"][0]["covers"],
        json!({
            "kind": "function", "name": "Landing::refuse", "lines": { "start": 4, "end": 6 }
        })
    );
}

#[test]
fn a_source_file_lists_the_sections_it_cites() {
    let repos = Repos::new();
    let text = repos.text(&["from", "src/land.rs"]);
    assert!(
        text.contains("docs/landing.md#refuse-a-stale-review"),
        "{text}"
    );
    let output = repos.json(&["from", "src/land.rs"]);
    assert_eq!(cited(&output), [REFUSAL]);
    assert_eq!(output["citations"][0]["title"], "Refuse a stale review");
}

#[test]
fn a_broken_citation_is_listed_and_the_exit_is_zero() {
    let repos = Repos::new();
    repos.commit(&[
        (
            "src/other.rs",
            "// docs/landing.md#gone\nfn a() {}\n// docs/gone.md#x\nfn b() {}\n",
        ),
        ("tool.py", "# docs/landing.md#notes\n"),
    ]);
    let output = repos.json(&["list"]);
    let citations = output["citations"].as_array().unwrap();
    let broken: Vec<&Value> = citations
        .iter()
        .map(|citation| &citation["broken"])
        .collect();
    assert_eq!(
        broken,
        [
            &Value::Null,
            &json!("heading-missing"),
            &json!("document-missing")
        ]
    );
    let uncited: Vec<&str> = output["uncited"]
        .as_array()
        .unwrap()
        .iter()
        .map(|section| section["heading"].as_str().unwrap())
        .collect();
    assert_eq!(uncited, ["landing", "notes"]);
    assert_eq!(output["not_analysed"][0]["paths"], json!(["tool.py"]));

    let text = repos.text(&["list"]);
    for line in [
        "docs/landing.md#gone (no such heading)",
        "docs/gone.md#x (no such document)",
        "#notes — Notes",
        "1 `.py` file: no language definition",
    ] {
        assert!(text.contains(line), "{line}: {text}");
    }
}

#[test]
fn a_target_that_is_gone_is_answered_with_a_warning_on_stderr() {
    let repos = Repos::new();
    repos.commit(&[("src/other.rs", "// docs/landing.md#gone\nfn a() {}\n")]);
    let args = citation_args(&["to", "docs/landing.md#gone"], "json");
    let (code, stdout, stderr) = repos.run_in(repos.config.path(), &args);
    assert_eq!(code, Some(0), "{stderr}");
    assert_eq!(
        cited(&json_of(&stdout)),
        ["src/other.rs:1 docs/landing.md#gone"]
    );
    assert!(
        stderr.contains("warning") && stderr.contains("`gone`"),
        "{stderr}"
    );
}

#[test]
fn a_lookup_reads_the_commit_checked_out_or_the_one_named() {
    let repos = Repos::new();
    let git_out = git(&repos.source, &["rev-parse", "HEAD"]);
    let first = String::from_utf8(git_out.stdout).unwrap();
    let first = first.trim();
    let second = repos.commit(&[("src/more.rs", "// docs/landing.md#notes\nfn a() {}\n")]);
    let more = "src/more.rs:1 docs/landing.md#notes";
    // What is not committed is not read.
    write(
        &repos.source,
        &[("src/draft.rs", "// docs/landing.md#notes\nfn b() {}\n")],
    );

    let now = repos.json(&["list"]);
    assert_eq!(now["revision"], json!(second));
    assert_eq!(cited(&now), [REFUSAL, more]);
    let then = repos.json(&["list", "--at", &first[..12]]);
    assert_eq!(then["revision"], json!(first));
    assert_eq!(cited(&then), [REFUSAL]);
    let to = ["to", "docs/landing.md#notes"];
    assert_eq!(cited(&repos.json(&to)), [more]);
    assert_eq!(cited(&repos.json(&[to[0], to[1], "--at", first])), [""; 0]);
    let stderr = repos.refused(&["from", "src/more.rs", "--at", first]);
    assert!(stderr.contains("src/more.rs"), "{stderr}");
}

#[test]
fn in_a_linked_worktree_the_worktrees_commit_is_read() {
    let repos = Repos::new();
    let worktree = repos.sources.path().join("topic");
    let path = worktree.to_str().unwrap();
    git(&repos.source, &["worktree", "add", "-b", "topic", path]);
    let topic = commit(
        &worktree,
        &[("src/topic.rs", "// docs/landing.md#notes\nfn a() {}\n")],
    );
    let (code, stdout, stderr) = repos.run_in(&worktree, &citation_args(&["list"], "json"));
    assert_eq!(code, Some(0), "{stderr}");
    let there = json_of(&stdout);
    assert_eq!(there["revision"], json!(topic));
    assert_eq!(
        cited(&there),
        [REFUSAL, "src/topic.rs:1 docs/landing.md#notes"]
    );
    assert_eq!(cited(&repos.json(&["list"])), [REFUSAL]);
}

#[test]
fn one_project_can_keep_its_documents_elsewhere() {
    let repos = Repos::new();
    repos.commit(&[
        ("specs/a.md", "# A\n"),
        ("src/a.rs", "// specs/a.md#a\nfn a() {}\n"),
    ]);
    assert_eq!(cited(&repos.json(&["list"])), [REFUSAL]);
    repos.ok(&[
        "config",
        "set",
        "citations.documents",
        "specs/*.md",
        "--project",
        "demo",
    ]);
    let own = repos.json(&["list"]);
    assert_eq!(own["documents"], "specs/*.md");
    assert_eq!(cited(&own), ["src/a.rs:1 specs/a.md#a"]);
    let stderr = repos.refused(&["to", "docs/landing.md"]);
    assert!(stderr.contains("citations.documents"), "{stderr}");
}

#[test]
fn a_project_without_a_source_repository_is_refused() {
    let repos = Repos::new();
    repos.ok(&["project", "create", "bare"]);
    for args in [
        &["to", "docs/landing.md"][..],
        &["from", "src/land.rs"],
        &["list"],
    ] {
        let mut all = vec!["citation"];
        all.extend(args);
        all.extend(["--project", "bare"]);
        let (code, stdout, stderr) = repos.run_in(repos.config.path(), &all);
        assert_eq!(code, Some(1), "{args:?}: {stdout}{stderr}");
        assert!(stderr.contains("source repository"), "{args:?}: {stderr}");
    }
}
