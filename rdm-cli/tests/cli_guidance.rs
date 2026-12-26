//! `rdm guidance list`, `rdm guidance show` and `rdm guidance units` over a
//! real plan repo and a real git source repo: which documents each filter
//! selects, which revision they are read at, the fallback, which rules and
//! modules are paired, and what is refused.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use tempfile::TempDir;

#[path = "common/sandbox.rs"]
mod sandbox;
use sandbox::git_test_support::{git, git_command};

/// A plan repo with project `demo`, whose source is a git repo beside it on
/// branch `main`.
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
        repos.commit(&[("README.md", "# project\n")]);
        repos.ok(&["init"]);
        repos.ok(&["project", "create", "demo"]);
        repos.ok(&[
            "project",
            "update",
            "demo",
            "--source-repo",
            repos.source.to_str().unwrap(),
        ]);
        repos
    }

    /// Commits `files`, path then content, to the source repo's checked-out
    /// branch; returns the commit's SHA.
    fn commit(&self, files: &[(&str, &str)]) -> String {
        self.write(files);
        self.commit_all()
    }

    /// As [`Self::commit`], with noon UTC of the day `date` as the committer
    /// date.
    fn commit_on(&self, date: &str, files: &[(&str, &str)]) {
        self.write(files);
        git(&self.source, &["add", "--all"]);
        let committed = git_command()
            .env("GIT_COMMITTER_DATE", format!("{date}T12:00:00+0000"))
            .args(["commit", "-q", "-m", "change"])
            .current_dir(&self.source)
            .status()
            .unwrap();
        assert!(committed.success());
    }

    /// Writes `files` to the source repo's checkout.
    fn write(&self, files: &[(&str, &str)]) {
        for (path, content) in files {
            let path = self.source.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, content).unwrap();
        }
    }

    /// Commits whatever the source repo's checkout holds.
    fn commit_all(&self) -> String {
        git(&self.source, &["add", "--all"]);
        git(&self.source, &["commit", "-m", "change"]);
        self.head()
    }

    fn head(&self) -> String {
        let out = git(&self.source, &["rev-parse", "HEAD"]);
        String::from_utf8(out.stdout).unwrap().trim().to_string()
    }

    /// `rdm <args>` run in `cwd`: its exit code, stdout and stderr.
    fn run_in(&self, cwd: &Path, args: &[&str]) -> (Option<i32>, String, String) {
        self.run_with(cwd, &[], args)
    }

    /// `rdm <args>` run in `cwd` with `env` set: its exit code, stdout and
    /// stderr.
    fn run_with(
        &self,
        cwd: &Path,
        env: &[(&str, &str)],
        args: &[&str],
    ) -> (Option<i32>, String, String) {
        let mut cmd = sandbox::rdm();
        let out = cmd
            .env("RDM_SESSION", "cli-guidance-test")
            .env("XDG_CONFIG_HOME", self.config.path())
            .env("XDG_STATE_HOME", self.config.path())
            .envs(env.iter().copied())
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

    /// `rdm <args>`, run outside both repos.
    fn run(&self, args: &[&str]) -> (Option<i32>, String, String) {
        self.run_in(self.config.path(), args)
    }

    /// `rdm <args>`, asserting success: its stdout.
    fn ok(&self, args: &[&str]) -> String {
        let (code, stdout, stderr) = self.run(args);
        assert_eq!(code, Some(0), "rdm {args:?}: {stderr}");
        stdout
    }

    /// `rdm guidance <args> --project demo --format json`.
    fn guidance(&self, args: &[&str]) -> Value {
        json_of(&self.ok(&guidance_args(args, "json")))
    }

    /// `rdm guidance <args> --project demo`, asserting it exits 1; its
    /// stderr.
    fn refused(&self, args: &[&str]) -> String {
        let (code, stdout, stderr) = self.run(&guidance_args(args, "human"));
        assert_eq!(code, Some(1), "rdm guidance {args:?}: {stdout}{stderr}");
        stderr
    }

    /// Starts a review of the change `base..head`, or of `head` as a
    /// follow-up of review `follows`, that implements plan `rules`; its id.
    fn change_review(&self, head: &str, extra: &[&str]) -> String {
        let on = format!("change/{head}");
        let mut args = vec!["review", "start", "--on", &on, "--no-edit"];
        args.extend(extra);
        args.extend(["--project", "demo", "--format", "json"]);
        let (code, stdout, stderr) = self.run_in(&self.source, &args);
        assert_eq!(code, Some(0), "rdm {args:?}: {stderr}");
        json_of(&stdout)["id"].as_str().unwrap().to_string()
    }

    /// Asserts `list` and `show` both exit 1 and name each of `needles` on
    /// stderr.
    fn both_refuse(&self, needles: &[&str]) {
        for verb in ["list", "show"] {
            let stderr = self.refused(&[verb]);
            for needle in needles {
                assert!(stderr.contains(needle), "{verb}: {needle}: {stderr}");
            }
        }
    }
}

fn guidance_args<'a>(args: &[&'a str], format: &'a str) -> Vec<&'a str> {
    let mut all = vec!["guidance"];
    all.extend(args);
    all.extend(["--project", "demo", "--format", format]);
    all
}

fn json_of(stdout: &str) -> Value {
    serde_json::from_str(stdout).unwrap_or_else(|e| panic!("{e}: {stdout}"))
}

/// The paths of a selection's documents.
fn paths(selection: &Value) -> Vec<&str> {
    selection["documents"]
        .as_array()
        .unwrap()
        .iter()
        .map(|document| document["path"].as_str().unwrap())
        .collect()
}

/// A practice document of `extra` frontmatter lines, with `body`.
fn doc(extra: &str, body: &str) -> String {
    format!("---\ntitle: Rules\nkind: practice\n{extra}---\n\n{body}")
}

/// A practice document for every stage that applies to `scope`.
fn scoped(scope: &str) -> String {
    doc(
        &format!("stages: [plan, implement, review]\nscope: ['{scope}']\n"),
        "Rules.\n",
    )
}

/// A practice document for every stage that applies everywhere.
fn unscoped() -> String {
    doc("stages: [plan, implement, review]\n", "Rules.\n")
}

#[test]
fn list_prints_exactly_the_documents_matching_stage_reviewer_and_path() {
    let repos = Repos::new();
    let of = |stage: &str, reviewer: &str, scope: &str| {
        doc(
            &format!("stages: [{stage}]\nreviewers: [{reviewer}]\nscope: ['{scope}']\n"),
            "",
        )
    };
    repos.commit(&[
        ("docs/guidance/match.md", &of("review", "tests", "src/**")),
        ("docs/guidance/stage.md", &of("plan", "tests", "src/**")),
        (
            "docs/guidance/reviewer.md",
            &of("review", "security", "src/**"),
        ),
        ("docs/guidance/scope.md", &of("review", "tests", "docs/**")),
    ]);
    let query = [
        "list",
        "--stage",
        "review",
        "--reviewer",
        "tests",
        "--path",
        "src/lib.rs",
    ];
    assert_eq!(paths(&repos.guidance(&query)), ["docs/guidance/match.md"]);
    let text = repos.ok(&guidance_args(&query, "human"));
    assert!(text.contains("docs/guidance/match.md"), "{text}");
    for other in ["stage.md", "reviewer.md", "scope.md"] {
        assert!(!text.contains(other), "{text}");
    }
    assert_eq!(
        repos.guidance(&["list"])["documents"]
            .as_array()
            .unwrap()
            .len(),
        4
    );
}

#[test]
fn show_selects_by_the_paths_a_range_changes() {
    let repos = Repos::new();
    let base = repos.commit(&[
        ("docs/guidance/api.md", &scoped("api/**")),
        ("docs/guidance/ui.md", &scoped("ui/**")),
    ]);
    let head = repos.commit(&[("ui/page.ts", "page\n")]);
    let shown = repos.guidance(&["show", "--base", &base, "--head", &head]);
    assert_eq!(paths(&shown), ["docs/guidance/ui.md"]);
}

#[test]
fn show_prints_a_document_as_of_the_range_base() {
    let repos = Repos::new();
    let stages = "stages: [review]\n";
    let base = repos.commit(&[("docs/guidance/a.md", &doc(stages, "The old sentence.\n"))]);
    let head = repos.commit(&[("docs/guidance/a.md", &doc(stages, "The new sentence.\n"))]);
    let range = ["show", "--base", &base[..12], "--head", &head[..12]];
    let shown = repos.guidance(&range);
    assert_eq!(shown["revision"], json!(base));
    let body = shown["documents"][0]["body"].as_str().unwrap();
    assert!(body.contains("The old sentence."), "{body}");
    let text = repos.ok(&guidance_args(&range, "human"));
    assert!(text.contains("The old sentence."), "{text}");
    assert!(!text.contains("The new sentence."), "{text}");
}

#[test]
fn at_overrides_the_base_of_a_range() {
    let repos = Repos::new();
    let stages = "stages: [review]\n";
    let recorded = repos.commit(&[
        ("docs/guidance/a.md", &doc(stages, "First.\n")),
        ("docs/guidance/ui.md", &scoped("ui/**")),
        ("docs/guidance/api.md", &scoped("api/**")),
    ]);
    let base = repos.commit(&[
        ("docs/guidance/a.md", &doc(stages, "Second.\n")),
        ("api/a.rs", "a\n"),
    ]);
    let head = repos.commit(&[("ui/page.ts", "page\n")]);
    let shown = repos.guidance(&["show", "--base", &base, "--head", &head, "--at", &recorded]);
    assert_eq!(shown["revision"], json!(recorded));
    // The text is the recorded revision's; the paths are the range's.
    assert_eq!(paths(&shown), ["docs/guidance/a.md", "docs/guidance/ui.md"]);
    let body = shown["documents"][0]["body"].as_str().unwrap();
    assert!(body.contains("First."), "{body}");
}

#[test]
fn a_renamed_file_selects_documents_scoped_to_its_old_path() {
    let repos = Repos::new();
    git(&repos.source, &["config", "diff.renames", "true"]);
    let base = repos.commit(&[
        ("docs/guidance/old.md", &scoped("old/")),
        ("docs/guidance/other.md", &scoped("other/")),
        ("old/lib.rs", "one\ntwo\nthree\n"),
    ]);
    std::fs::create_dir(repos.source.join("new")).unwrap();
    git(&repos.source, &["mv", "old/lib.rs", "new/lib.rs"]);
    let head = repos.commit_all();
    let listed = repos.guidance(&["list", "--base", &base, "--head", &head]);
    assert_eq!(paths(&listed), ["docs/guidance/old.md"]);
}

#[test]
fn on_selects_by_rdm_src_links() {
    let repos = Repos::new();
    repos.commit(&[
        ("docs/guidance/api.md", &scoped("api/**")),
        ("docs/guidance/ui.md", &scoped("ui/**")),
    ]);
    // The linked file is one the task will create.
    repos.ok(&[
        "task",
        "create",
        "page",
        "--title",
        "Page",
        "--body",
        "Add [the page](rdm:src/ui/page.ts).",
        "--no-edit",
        "--project",
        "demo",
    ]);
    let listed = repos.guidance(&["list", "--on", "task/page"]);
    assert_eq!(paths(&listed), ["docs/guidance/ui.md"]);
}

#[test]
fn on_selects_by_inline_code_naming_an_existing_path() {
    let repos = Repos::new();
    repos.commit(&[
        ("docs/guidance/api.md", &scoped("api/**")),
        ("docs/guidance/ui.md", &scoped("ui/**")),
        ("ui/page.ts", "page\n"),
    ]);
    repos.ok(&[
        "roadmap",
        "create",
        "web",
        "--title",
        "Web",
        "--no-edit",
        "--project",
        "demo",
    ]);
    repos.ok(&[
        "phase",
        "create",
        "page",
        "--title",
        "Page",
        "--number",
        "1",
        "--body",
        "Change `ui/page.ts:3`, and leave `api/nothing.rs` to a later phase.",
        "--no-edit",
        "--roadmap",
        "web",
        "--project",
        "demo",
    ]);
    let listed = repos.guidance(&["list", "--on", "phase/web/1"]);
    assert_eq!(paths(&listed), ["docs/guidance/ui.md"]);
}

#[test]
fn on_returns_only_unscoped_documents_when_nothing_is_cited() {
    let repos = Repos::new();
    repos.commit(&[
        ("docs/guidance/all.md", &unscoped()),
        ("docs/guidance/ui.md", &scoped("ui/**")),
    ]);
    repos.ok(&[
        "task",
        "create",
        "page",
        "--title",
        "Page",
        "--body",
        "Edit [it](rdm:src/ui/page.ts).",
        "--no-edit",
        "--project",
        "demo",
    ]);
    // The plan cites nothing itself; what the task it implements cites does
    // not count.
    repos.ok(&[
        "plan",
        "create",
        "page-plan",
        "--implements",
        "task/page",
        "--title",
        "Page plan",
        "--body",
        "Do what the task says.",
        "--no-edit",
        "--project",
        "demo",
    ]);
    let listed = repos.guidance(&["list", "--on", "plan/page-plan"]);
    assert_eq!(paths(&listed), ["docs/guidance/all.md"]);
}

#[test]
fn paths_a_range_and_an_item_select_together() {
    let repos = Repos::new();
    let base = repos.commit(&[
        ("docs/guidance/changed.md", &scoped("changed/**")),
        ("docs/guidance/cited.md", &scoped("cited/**")),
        ("docs/guidance/first.md", &scoped("first/**")),
        ("docs/guidance/second.md", &scoped("second/**")),
        ("docs/guidance/unmatched.md", &scoped("unmatched/**")),
    ]);
    let head = repos.commit(&[("changed/lib.rs", "one\n")]);
    repos.ok(&[
        "task",
        "create",
        "cites",
        "--title",
        "Cites",
        "--body",
        "Add [it](rdm:src/cited/lib.rs).",
        "--no-edit",
        "--project",
        "demo",
    ]);
    let listed = repos.guidance(&[
        "list",
        "--path",
        "first/lib.rs",
        "--path",
        "second/lib.rs",
        "--base",
        &base,
        "--head",
        &head,
        "--on",
        "task/cites",
    ]);
    assert_eq!(
        paths(&listed),
        [
            "docs/guidance/changed.md",
            "docs/guidance/cited.md",
            "docs/guidance/first.md",
            "docs/guidance/second.md",
        ]
    );
}

const STAGES: [&str; 3] = ["plan", "implement", "review"];

const REVIEWERS: [&str; 14] = [
    "ac",
    "correctness",
    "tests",
    "architecture",
    "api-docs",
    "changelog",
    "security",
    "scope",
    "specification",
    "acceptance-criteria",
    "intent-alignment",
    "code-change",
    "confirmation",
    "architectural-fit",
];

#[test]
fn without_guidance_principles_md_is_one_document_for_every_stage_and_reviewer() {
    let repos = Repos::new();
    repos.commit(&[
        ("docs/principles.md", "# Principles\n"),
        ("CLAUDE.md", "# Instructions\n"),
    ]);
    let listed = repos.guidance(&["list"]);
    assert_eq!(listed["fallback"], json!(true));
    assert_eq!(
        listed["documents"],
        json!([{
            "path": "docs/principles.md",
            "title": "docs/principles.md",
            "kind": "practice",
            "trust_model": false,
            "stages": STAGES,
            "scope": null,
            "reviewers": REVIEWERS,
            "anchors": [],
        }])
    );
    for stage in STAGES {
        for reviewer in REVIEWERS {
            let args = ["list", "--stage", stage, "--reviewer", reviewer];
            assert_eq!(repos.guidance(&args), listed, "{stage} {reviewer}");
        }
    }
    let shown = repos.guidance(&["show", "--path", "src/lib.rs"]);
    assert_eq!(shown["documents"][0]["body"], json!("# Principles\n"));
}

#[test]
fn the_fallback_tries_claude_md_then_agents_md() {
    let repos = Repos::new();
    let none = repos.guidance(&["list"]);
    assert_eq!(none["documents"], json!([]));
    assert_eq!(none["fallback"], json!(true));
    let text = repos.ok(&guidance_args(&["list"], "human"));
    assert!(text.contains("No guidance applies."), "{text}");

    repos.commit(&[("AGENTS.md", "Agents.\n")]);
    assert_eq!(paths(&repos.guidance(&["list"])), ["AGENTS.md"]);

    // A link to AGENTS.md is read as the file it names.
    std::os::unix::fs::symlink("AGENTS.md", repos.source.join("CLAUDE.md")).unwrap();
    repos.commit_all();
    let shown = repos.guidance(&["show"]);
    assert_eq!(paths(&shown), ["CLAUDE.md"]);
    assert_eq!(shown["documents"][0]["body"], json!("Agents.\n"));
}

#[test]
fn an_empty_selection_is_not_the_fallback() {
    let repos = Repos::new();
    repos.commit(&[
        ("docs/guidance/ui.md", &scoped("ui/**")),
        ("CLAUDE.md", "# Instructions\n"),
    ]);
    let listed = repos.guidance(&["list", "--path", "api/a.rs"]);
    assert_eq!(listed["documents"], json!([]));
    assert_eq!(listed["fallback"], json!(false));
}

/// A document valid but for `extra` frontmatter lines.
fn refused_document(repos: &Repos, kind: &str, extra: &str) {
    let text = format!("---\ntitle: Bad\nkind: {kind}\n{extra}---\n");
    repos.commit(&[
        ("docs/guidance/bad.md", &text),
        ("docs/guidance/good.md", &unscoped()),
    ]);
}

#[test]
fn an_unknown_kind_is_refused() {
    let repos = Repos::new();
    refused_document(&repos, "advice", "stages: [plan]\n");
    repos.both_refuse(&["docs/guidance/bad.md", "advice"]);
}

#[test]
fn an_unknown_stage_is_refused() {
    let repos = Repos::new();
    refused_document(&repos, "practice", "stages: [plan, deploy]\n");
    repos.both_refuse(&["docs/guidance/bad.md", "deploy"]);
    // Even when the filters would not have selected the document.
    let stderr = repos.refused(&["list", "--stage", "review"]);
    assert!(stderr.contains("docs/guidance/bad.md"), "{stderr}");
}

#[test]
fn an_unknown_reviewer_is_refused() {
    let repos = Repos::new();
    refused_document(
        &repos,
        "practice",
        "stages: [plan]\nreviewers: [nitpicks]\n",
    );
    repos.both_refuse(&["docs/guidance/bad.md", "nitpicks"]);
}

#[test]
fn a_duplicated_anchor_is_refused() {
    let repos = Repos::new();
    let stages = "stages: [plan]\n";
    let once = doc(stages, "### TDD-1 — One\n");
    repos.commit(&[(
        "docs/guidance/a.md",
        &doc(stages, "### TDD-1 — One\n\n### TDD-1 — Two\n"),
    )]);
    repos.both_refuse(&["docs/guidance/a.md", "TDD-1"]);

    repos.commit(&[("docs/guidance/a.md", &once), ("docs/guidance/b.md", &once)]);
    repos.both_refuse(&["docs/guidance/a.md", "docs/guidance/b.md", "TDD-1"]);
}

#[test]
fn a_malformed_anchor_warns_on_stderr_and_leaves_json_bare() {
    let repos = Repos::new();
    repos.commit(&[(
        "docs/guidance/a.md",
        &doc("stages: [plan]\n", "### TDD-1: One\n"),
    )]);
    let (code, stdout, stderr) = repos.run(&guidance_args(&["list"], "json"));
    assert_eq!(code, Some(0), "{stderr}");
    let listed = json_of(&stdout);
    assert_eq!(paths(&listed), ["docs/guidance/a.md"]);
    assert_eq!(listed["documents"][0]["anchors"], json!([]));
    assert!(listed.get("warnings").is_none(), "{listed}");
    assert!(
        stderr.contains("warning: docs/guidance/a.md") && stderr.contains("TDD-1: One"),
        "{stderr}"
    );
}

#[test]
fn a_guidance_symlink_is_read_through_and_a_dangling_one_refused() {
    let repos = Repos::new();
    repos.commit(&[("rules/shared.md", &unscoped())]);
    let guidance = repos.source.join("docs/guidance");
    std::fs::create_dir_all(&guidance).unwrap();
    std::os::unix::fs::symlink("../../rules/shared.md", guidance.join("a.md")).unwrap();
    repos.commit_all();
    assert_eq!(paths(&repos.guidance(&["list"])), ["docs/guidance/a.md"]);

    std::os::unix::fs::symlink("nowhere.md", guidance.join("b.md")).unwrap();
    repos.commit_all();
    repos.both_refuse(&["docs/guidance/b.md", "symlink"]);
}

#[test]
fn the_default_revision_is_the_default_branch_head() {
    let repos = Repos::new();
    let stages = "stages: [plan]\n";
    let main = repos.commit(&[("docs/guidance/a.md", &doc(stages, "On main.\n"))]);
    let worktree = repos.sources.path().join("topic");
    git(
        &repos.source,
        &["worktree", "add", "-b", "topic", worktree.to_str().unwrap()],
    );
    std::fs::write(
        worktree.join("docs/guidance/a.md"),
        doc(stages, "On topic.\n"),
    )
    .unwrap();
    git(&worktree, &["commit", "-a", "-m", "topic"]);
    // Nor is what the checkout holds uncommitted read.
    std::fs::write(repos.source.join("docs/guidance/b.md"), "uncommitted\n").unwrap();

    let (code, stdout, stderr) = repos.run_in(&worktree, &guidance_args(&["show"], "json"));
    assert_eq!(code, Some(0), "{stderr}");
    let shown = json_of(&stdout);
    assert_eq!(shown["revision"], json!(main));
    assert_eq!(paths(&shown), ["docs/guidance/a.md"]);
    let body = shown["documents"][0]["body"].as_str().unwrap();
    assert!(body.contains("On main."), "{body}");

    // The project's own source branch is the default when it names one.
    repos.ok(&["project", "update", "demo", "--source-branch", "topic"]);
    let shown = repos.guidance(&["show"]);
    let body = shown["documents"][0]["body"].as_str().unwrap();
    assert!(body.contains("On topic."), "{body}");
}

#[test]
fn several_reviewers_select_the_documents_of_any_of_them() {
    let repos = Repos::new();
    let of = |reviewers: &str| doc(&format!("stages: [review]\nreviewers: [{reviewers}]\n"), "");
    repos.commit(&[
        ("docs/guidance/both.md", &of("security, tests")),
        ("docs/guidance/scope.md", &of("scope")),
        ("docs/guidance/security.md", &of("security")),
        ("docs/guidance/tests.md", &of("tests")),
    ]);
    let listed = repos.guidance(&["list", "--reviewer", "tests", "--reviewer", "security"]);
    assert_eq!(
        paths(&listed),
        [
            "docs/guidance/both.md",
            "docs/guidance/security.md",
            "docs/guidance/tests.md",
        ]
    );
}

/// A source repo whose one guidance document differs at each of three
/// commits, and plan `rules` for a change review to implement; the commits.
fn guidance_edited_twice(repos: &Repos) -> [String; 3] {
    let at = |text: &str| {
        repos.commit(&[(
            "docs/guidance/a.md",
            &doc("stages: [review]\n", &format!("{text}\n")),
        )])
    };
    let commits = [at("First text."), at("Second text."), at("Third text.")];
    repos.ok(&[
        "task",
        "create",
        "rules",
        "--title",
        "Rules",
        "--body",
        "Edit the rules.",
        "--no-edit",
        "--project",
        "demo",
    ]);
    repos.ok(&[
        "plan",
        "create",
        "rules",
        "--implements",
        "task/rules",
        "--title",
        "Rules",
        "--body",
        "Edit them.",
        "--no-edit",
        "--project",
        "demo",
    ]);
    commits
}

#[test]
fn at_review_reads_the_revision_the_review_recorded() {
    let repos = Repos::new();
    repos.commit(&[(
        "docs/guidance/web.md",
        &doc("stages: [review]\nscope: ['web/**']\n", "Web text.\n"),
    )]);
    let [first, second, third] = guidance_edited_twice(&repos);
    // Recorded at a revision that is neither the base nor the head.
    let recorded = repos.ok(&guidance_args(&["list", "--at", &first], "json"));
    let review = repos.change_review(
        &third,
        &[
            "--base",
            &second,
            "--implements",
            "plan/rules",
            "--guidance",
            &recorded,
        ],
    );
    let shown = repos.guidance(&["show", "--at-review", &review]);
    assert_eq!(shown["revision"], json!(first));
    assert_eq!(
        paths(&shown),
        ["docs/guidance/a.md", "docs/guidance/web.md"]
    );
    // It wins over a range's base, and the range still selects the paths.
    let shown = repos.guidance(&[
        "show",
        "--at-review",
        &review,
        "--base",
        &second,
        "--head",
        &third,
    ]);
    assert_eq!(shown["revision"], json!(first));
    assert_eq!(paths(&shown), ["docs/guidance/a.md"]);
    let body = shown["documents"][0]["body"].as_str().unwrap();
    assert!(body.contains("First text."), "{body}");
}

#[test]
fn at_review_without_a_record_reads_the_first_reviews_base() {
    let repos = Repos::new();
    let [first, second, third] = guidance_edited_twice(&repos);
    let review = repos.change_review(&second, &["--base", &first, "--implements", "plan/rules"]);
    let follow_up = repos.change_review(&third, &["--follows", &review]);
    // The follow-up's own base is `second`, the head of the review it
    // follows.
    let shown = repos.guidance(&["show", "--at-review", &follow_up]);
    assert_eq!(shown["revision"], json!(first));

    // A follow-up that recorded none asks the review it follows.
    let recorded = repos.ok(&guidance_args(&["list", "--at", &third], "json"));
    let review = repos.change_review(
        &second,
        &[
            "--base",
            &first,
            "--implements",
            "plan/rules",
            "--guidance",
            &recorded,
        ],
    );
    let follow_up = repos.change_review(&third, &["--follows", &review]);
    let shown = repos.guidance(&["show", "--at-review", &follow_up]);
    assert_eq!(shown["revision"], json!(third));
}

#[test]
fn at_review_of_a_document_review_without_a_record_changes_nothing() {
    let repos = Repos::new();
    let [first, second, third] = guidance_edited_twice(&repos);
    let started = repos.ok(&[
        "review",
        "start",
        "--on",
        "plan/rules",
        "--no-edit",
        "--project",
        "demo",
        "--format",
        "json",
    ]);
    let started = json_of(&started);
    let review = started["id"].as_str().unwrap();
    let shown = repos.guidance(&["show", "--at-review", review]);
    assert_eq!(shown["revision"], json!(third));
    let shown = repos.guidance(&[
        "show",
        "--at-review",
        review,
        "--base",
        &first,
        "--head",
        &second,
    ]);
    assert_eq!(shown["revision"], json!(first));
}

#[test]
fn at_review_is_refused_when_it_names_no_review_or_with_at() {
    let repos = Repos::new();
    repos.commit(&[("docs/guidance/a.md", &unscoped())]);
    let stderr = repos.refused(&["list", "--at-review", "2020-01-01-0000-0000"]);
    assert!(stderr.contains("2020-01-01-0000-0000"), "{stderr}");
    let args = [
        "list",
        "--at",
        "main",
        "--at-review",
        "2020-01-01-0000-0000",
    ];
    let (code, _, stderr) = repos.run(&guidance_args(&args, "human"));
    assert_eq!(code, Some(2), "{stderr}");
}

#[test]
fn a_missing_revision_is_refused_by_name() {
    let repos = Repos::new();
    let head = repos.head();
    for (args, input) in [
        (vec!["list", "--at", "nope"], "`at`"),
        (vec!["list", "--base", "nope", "--head", &head], "`base`"),
        (vec!["list", "--base", &head, "--head", "nope"], "`head`"),
    ] {
        let stderr = repos.refused(&args);
        assert!(
            stderr.contains(input) && stderr.contains("nope"),
            "{args:?}: {stderr}"
        );
    }
    repos.ok(&["project", "update", "demo", "--source-branch", "trunk"]);
    let stderr = repos.refused(&["list"]);
    assert!(
        stderr.contains("default branch") && stderr.contains("trunk"),
        "{stderr}"
    );
}

/// A rebase leaves the commits an earlier review was judged at on no branch;
/// only `rdm serve` refuses to read them.
#[test]
fn a_commit_no_branch_leads_to_is_read_at_the_command_line() {
    let repos = Repos::new();
    let path = "docs/guidance/a.md";
    let on_main = repos.commit(&[(path, &unscoped())]);
    git(&repos.source, &["checkout", "-b", "gone"]);
    let gone = repos.commit(&[
        (path, &doc("stages: [review]\n", "Rebased text.\n")),
        ("src/lib.rs", "fn a() {}\n"),
    ]);
    git(&repos.source, &["checkout", "main"]);
    git(&repos.source, &["branch", "--delete", "--force", "gone"]);

    // Only a server limits what an expression may be.
    let message = git(&repos.source, &["log", "-1", "--format=%s", &gone]).stdout;
    let message = String::from_utf8(message).unwrap();
    let searched = format!("{gone}^{{/{}}}", message.trim());
    for args in [
        vec!["show", "--at", &gone],
        vec!["show", "--at", &searched],
        vec!["show", "--base", &gone, "--head", &on_main],
    ] {
        let shown = repos.guidance(&args);
        assert_eq!(shown["revision"], json!(gone), "{args:?}");
        let body = shown["documents"][0]["body"].as_str().unwrap();
        assert!(body.contains("Rebased text."), "{args:?}: {body}");
    }
    let shown = repos.guidance(&["show", "--base", &on_main, "--head", &gone]);
    assert_eq!(shown["revision"], json!(on_main));
    assert_eq!(paths(&shown), [path]);
}

#[test]
fn the_location_key_is_read_per_project() {
    let repos = Repos::new();
    repos.commit(&[
        ("docs/guidance/a.md", &unscoped()),
        ("rules/deep/b.md", &unscoped()),
    ]);
    repos.ok(&["project", "create", "other"]);
    repos.ok(&[
        "project",
        "update",
        "other",
        "--source-repo",
        repos.source.to_str().unwrap(),
    ]);
    repos.ok(&[
        "config",
        "set",
        "guidance.documents",
        "rules/**/*.md",
        "--project",
        "demo",
    ]);
    let demo = repos.guidance(&["list"]);
    assert_eq!(paths(&demo), ["rules/deep/b.md"]);
    assert_eq!(demo["location"], json!("rules/**/*.md"));
    let other = json_of(&repos.ok(&["guidance", "list", "--project", "other", "--format", "json"]));
    assert_eq!(paths(&other), ["docs/guidance/a.md"]);

    // A location that is no glob is refused when it is used.
    repos.ok(&[
        "config",
        "set",
        "guidance.documents",
        "rules/[",
        "--project",
        "demo",
    ]);
    let stderr = repos.refused(&["list"]);
    assert!(
        stderr.contains("guidance.documents") && stderr.contains("rules/["),
        "{stderr}"
    );
}

#[test]
fn a_path_or_item_that_can_select_nothing_is_refused() {
    let repos = Repos::new();
    for path in ["/src/lib.rs", "../src", "src/../lib.rs", ""] {
        repos.refused(&["list", "--path", path]);
    }
    let stderr = repos.refused(&["list", "--on", "change/abc1234"]);
    assert!(stderr.contains("`base`"), "{stderr}");
    let stderr = repos.refused(&["list", "--on", "task/nope"]);
    assert!(stderr.contains("nope"), "{stderr}");
    let stderr = repos.refused(&["list", "--on", "plan/nope"]);
    assert!(stderr.contains("nope"), "{stderr}");
}

#[test]
fn an_unknown_project_is_refused_even_inside_a_source_checkout() {
    let repos = Repos::new();
    repos.commit(&[("CLAUDE.md", "Another project's rules.\n")]);
    for cwd in [repos.source.as_path(), repos.config.path()] {
        for verb in ["list", "show"] {
            let (code, stdout, stderr) =
                repos.run_in(cwd, &["guidance", verb, "--project", "nope"]);
            assert_eq!(code, Some(1), "{verb}: {stdout}{stderr}");
            assert_eq!(stdout, "", "{verb}");
            assert!(
                stderr.contains("project not found: nope"),
                "{verb}: {stderr}"
            );
        }
    }
}

#[test]
fn a_project_without_a_source_repository_is_refused() {
    let repos = Repos::new();
    repos.ok(&["project", "create", "bare"]);
    let (code, _, stderr) = repos.run(&["guidance", "list", "--project", "bare"]);
    assert_eq!(code, Some(1), "{stderr}");
    assert!(stderr.contains("source repository"), "{stderr}");
}

#[test]
fn base_without_head_is_a_usage_error() {
    let repos = Repos::new();
    for args in [
        ["--base", "main"],
        ["--head", "main"],
        ["--stage", "deploy"],
    ] {
        for verb in ["list", "show"] {
            let (code, _, stderr) = repos.run(&guidance_args(&[verb, args[0], args[1]], "human"));
            assert_eq!(code, Some(2), "{verb} {args:?}: {stderr}");
        }
    }
}

/// Every file under `dir`, by its path relative to `dir`, sorted.
fn files_under(dir: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(at) = pending.pop() {
        for entry in std::fs::read_dir(&at).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else {
                let rel = path.strip_prefix(dir).unwrap();
                found.push(rel.to_str().unwrap().to_string());
            }
        }
    }
    found.sort();
    found
}

#[test]
fn starter_documents_are_guidance_the_project_lists() {
    let repos = Repos::new();
    repos.ok(&[
        "agent-config",
        "--guidance",
        "--project",
        "demo",
        "--out",
        repos.source.to_str().unwrap(),
    ]);
    repos.commit_all();

    let (code, stdout, stderr) = repos.run(&guidance_args(&["list", "--at", "HEAD"], "json"));
    assert_eq!(code, Some(0), "{stderr}");
    assert!(!stderr.contains("warning"), "{stderr}");
    let listed = json_of(&stdout);
    assert_eq!(listed["fallback"], json!(false));
    let documents: Vec<Value> = listed["documents"]
        .as_array()
        .unwrap()
        .iter()
        .map(|document| {
            let anchors: Vec<&str> = document["anchors"]
                .as_array()
                .unwrap()
                .iter()
                .map(|anchor| anchor["id"].as_str().unwrap())
                .collect();
            json!([
                document["path"],
                document["kind"],
                document["trust_model"],
                anchors
            ])
        })
        .collect();
    assert_eq!(
        documents,
        [
            json!([
                "docs/guidance/practices.md",
                "practice",
                false,
                ["PRACTICE-1", "PRACTICE-2"]
            ]),
            json!([
                "docs/guidance/threat-model.md",
                "premise",
                true,
                ["TRUST-1", "TRUST-2"]
            ]),
        ]
    );
}

#[test]
fn a_marked_premise_is_shown_as_the_trust_model() {
    let repos = Repos::new();
    let premise =
        |extra: &str| format!("---\ntitle: T\nkind: premise\nstages: [plan, review]\n{extra}---\n");
    repos.commit(&[
        ("docs/guidance/grading.md", &premise("")),
        ("docs/guidance/trust.md", &premise("trust_model: true\n")),
    ]);
    for command in ["list", "show"] {
        let listed = repos.guidance(&[command]);
        let marks: Vec<&Value> = listed["documents"]
            .as_array()
            .unwrap()
            .iter()
            .map(|document| &document["trust_model"])
            .collect();
        assert_eq!(marks, [&json!(false), &json!(true)], "{command}");
        let text = repos.ok(&guidance_args(&[command], "human"));
        assert_eq!(text.matches("premise (trust model)").count(), 1, "{text}");
        assert_eq!(text.matches("premise").count(), 2, "{text}");
    }
}

#[test]
fn starter_documents_go_where_the_project_keeps_guidance() {
    let repos = Repos::new();
    repos.ok(&["project", "create", "other"]);
    repos.ok(&[
        "config",
        "set",
        "guidance.documents",
        "rules/**/*.md",
        "--project",
        "demo",
    ]);
    let in_rules = ["rules/practices.md", "rules/threat-model.md"];
    let in_default = [
        "docs/guidance/practices.md",
        "docs/guidance/threat-model.md",
    ];
    // What `agent-config --guidance <args>` writes into an empty directory.
    let starters = |env: &[(&str, &str)], args: &[&str]| {
        let out = TempDir::new().unwrap();
        let mut all = vec!["agent-config", "--guidance", "--out"];
        all.push(out.path().to_str().unwrap());
        all.extend(args);
        let (code, _, stderr) = repos.run_with(repos.config.path(), env, &all);
        assert_eq!(code, Some(0), "{env:?} {args:?}: {stderr}");
        files_under(out.path())
    };
    let demo: &[(&str, &str)] = &[("RDM_PROJECT", "demo")];
    // Where `rdm guidance list` looks when it too is given no project.
    let location = || {
        let args = ["guidance", "list", "--format", "json"];
        json_of(&repos.ok(&args))["location"].clone()
    };

    assert_eq!(starters(&[], &[]), in_default);
    assert_eq!(starters(&[], &["--project", "demo"]), in_rules);
    assert_eq!(starters(demo, &[]), in_rules);
    assert_eq!(starters(demo, &["--project", "other"]), in_default);

    // The user's own default project counts, as it does for `rdm guidance`,
    // and the plan repo's wins over it.
    repos.ok(&["config", "set", "default_project", "demo", "--global"]);
    assert_eq!(location(), json!("rules/**/*.md"));
    assert_eq!(starters(&[], &[]), in_rules);
    repos.ok(&["config", "set", "default_project", "other"]);
    assert_eq!(starters(&[], &[]), in_default);
    assert_eq!(starters(demo, &[]), in_rules);
    repos.ok(&["config", "set", "default_project", "demo"]);
    assert_eq!(starters(&[], &[]), in_rules);

    repos.ok(&[
        "agent-config",
        "--guidance",
        "--out",
        repos.source.to_str().unwrap(),
    ]);
    repos.commit_all();
    assert_eq!(paths(&repos.guidance(&["list"])), in_rules);
}

#[test]
fn starter_documents_need_a_directory_rdm_can_name() {
    let repos = Repos::new();
    repos.ok(&[
        "config",
        "set",
        "guidance.documents",
        "docs/*/rules.md",
        "--project",
        "demo",
    ]);
    let out = TempDir::new().unwrap();
    let (code, stdout, stderr) = repos.run(&[
        "agent-config",
        "--guidance",
        "--project",
        "demo",
        "--out",
        out.path().to_str().unwrap(),
    ]);
    assert_eq!(code, Some(1), "{stdout}{stderr}");
    assert!(stderr.contains("docs/*/rules.md"), "{stderr}");
    assert!(files_under(out.path()).is_empty());
}

/// A practice document for reviews that applies to `scope`, with the rule
/// `id`.
fn swept(scope: &str, id: &str) -> String {
    doc(
        &format!("stages: [review]\nscope: {scope}\n"),
        &format!("### {id} — A rule\n\nDo it.\n"),
    )
}

/// The rule and the module of each unit of `sweep`, in order.
fn pairs(sweep: &Value) -> Vec<(&str, &str)> {
    sweep["units"]
        .as_array()
        .unwrap()
        .iter()
        .map(pair)
        .collect()
}

/// The rule and the module of `unit`.
fn pair(unit: &Value) -> (&str, &str) {
    let rule = unit["rule"]["id"].as_str().unwrap();
    (rule, unit["module"].as_str().unwrap())
}

#[test]
fn units_pair_each_scoped_rule_with_the_modules_it_reaches() {
    let repos = Repos::new();
    let head = repos.commit(&[
        ("docs/guidance/wide.md", &swept("[a/, b/, c/]", "WIDE-1")),
        ("docs/guidance/narrow.md", &swept("[b/, c/]", "NARROW-1")),
        ("a/one.rs", "1\n"),
        ("b/one.rs", "1\n"),
        ("b/deep/two.rs", "1\n2\n"),
        ("c/one.rs", "1\n2\n"),
    ]);
    let sweep = repos.guidance(&["units"]);
    assert_eq!(
        pairs(&sweep),
        [
            ("NARROW-1", "b"),
            ("WIDE-1", "b"),
            ("NARROW-1", "c"),
            ("WIDE-1", "c"),
            ("WIDE-1", "a"),
        ]
    );
    assert_eq!(sweep["revision"], json!(head));
    assert_eq!(
        sweep["units"][0]["files"],
        json!(["b/deep/two.rs", "b/one.rs"])
    );
    let text = repos.ok(&guidance_args(&["units"], "human"));
    assert!(text.contains(&head) && text.contains("180 days"), "{text}");
    assert_eq!(text.matches("NARROW-1").count(), 2, "{text}");
}

#[test]
fn a_rule_without_a_scope_is_left_out_until_it_is_named() {
    let repos = Repos::new();
    let everywhere = doc("stages: [review]\n", "### ALL-1 — A rule\n\nDo it.\n");
    repos.commit(&[
        ("docs/guidance/all.md", &everywhere),
        ("docs/guidance/one.md", &swept("[src/]", "ONE-1")),
        ("src/lib.rs", "1\n"),
    ]);
    let sweep = repos.guidance(&["units"]);
    assert_eq!(pairs(&sweep), [("ONE-1", "src")]);
    let left_out = sweep["left_out"].as_array().unwrap();
    assert_eq!(left_out.len(), 1, "{sweep}");
    assert_eq!(left_out[0]["rule"]["id"], json!("ALL-1"));
    assert_eq!(left_out[0]["reason"], json!("no-scope"));
    let text = repos.ok(&guidance_args(&["units"], "human"));
    assert!(text.contains("ALL-1 (docs/guidance/all.md)"), "{text}");
    let named = repos.guidance(&["units", "--rule", "ALL-1"]);
    let mut modules = pairs(&named);
    modules.sort_unstable();
    assert_eq!(
        modules,
        [("ALL-1", "."), ("ALL-1", "docs"), ("ALL-1", "src")]
    );
    assert_eq!(named["left_out"], json!([]));
}

#[test]
fn a_file_at_the_root_is_in_a_unit_at_any_depth() {
    let repos = Repos::new();
    repos.commit(&[
        ("docs/guidance/rules.md", &swept("['**/*.rs']", "R-1")),
        ("build.rs", "1\n"),
        ("src/lib.rs", "1\n"),
        ("src/net/http.rs", "1\n"),
        ("src/net/tls/cert.rs", "1\n"),
    ]);
    let files = |depth: &str| {
        let sweep = repos.guidance(&["units", "--depth", depth]);
        assert_eq!(sweep["depth"].to_string(), depth);
        let units = sweep["units"].as_array().unwrap().iter();
        units
            .map(|unit| (unit["module"].clone(), unit["files"].clone()))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        files("1"),
        [
            (
                json!("src"),
                json!(["src/lib.rs", "src/net/http.rs", "src/net/tls/cert.rs"])
            ),
            (json!("."), json!(["build.rs"])),
        ]
    );
    assert_eq!(
        files("2"),
        [
            (
                json!("src/net"),
                json!(["src/net/http.rs", "src/net/tls/cert.rs"])
            ),
            (json!("."), json!(["build.rs"])),
            (json!("src"), json!(["src/lib.rs"])),
        ]
    );
}

#[test]
fn units_of_an_older_commit_stay_as_they_were() {
    let repos = Repos::new();
    let old = repos.commit(&[
        ("docs/guidance/rules.md", &swept("[a/, b/]", "R-1")),
        ("a/one.rs", "1\n2\n"),
        ("b/one.rs", "1\n"),
    ]);
    let before = repos.guidance(&["units"]);
    repos.commit(&[("b/one.rs", "2\n"), ("c/one.rs", "1\n")]);
    repos.commit(&[("b/one.rs", "3\n")]);
    let now = repos.guidance(&["units"]);
    assert_eq!(pairs(&now), [("R-1", "b"), ("R-1", "a")]);
    let again = repos.guidance(&["units", "--at", &old[..12]]);
    assert_eq!(again, before);
    assert_eq!(pairs(&again), [("R-1", "a"), ("R-1", "b")]);
    let top = repos.guidance(&["units", "--top", "1"]);
    assert_eq!(
        (pairs(&top), &top["total"]),
        (vec![("R-1", "b")], &json!(2))
    );
}

#[test]
fn units_are_cut_into_parts_and_spread_over_modules_and_rules() {
    let repos = Repos::new();
    let rules = doc(
        "stages: [review]\nscope: [a/, b/]\n",
        "### R-1 — A rule\n\nDo it.\n\n### R-2 — Another\n\nDo it.\n",
    );
    repos.commit(&[
        ("docs/guidance/rules.md", &rules),
        ("a/one.rs", "1\n"),
        ("a/two.rs", "1\n2\n3\n"),
        ("a/three.rs", "1\n2\n3\n4\n5\n"),
        ("b/one.rs", "1\n2\n"),
    ]);
    let whole = repos.guidance(&["units"]);
    assert_eq!(
        (&whole["max_lines"], &whole["spread"], &whole["total"]),
        (&Value::Null, &json!(false), &json!(4))
    );
    assert_eq!(whole["units"][0]["parts"], json!(1));

    let cut = repos.guidance(&["units", "--max-lines", "4"]);
    let parts: Vec<_> = cut["units"].as_array().unwrap()[..5]
        .iter()
        .map(|unit| (pair(unit), unit["part"].clone(), unit["files"].clone()))
        .collect();
    let part = |rule, module, part: u64, files| ((rule, module), json!(part), files);
    assert_eq!(
        parts,
        [
            part("R-1", "a", 1, json!(["a/three.rs"])),
            part("R-2", "a", 1, json!(["a/three.rs"])),
            part("R-1", "a", 2, json!(["a/two.rs", "a/one.rs"])),
            part("R-2", "a", 2, json!(["a/two.rs", "a/one.rs"])),
            part("R-1", "b", 1, json!(["b/one.rs"])),
        ]
    );
    assert_eq!((&cut["max_lines"], &cut["total"]), (&json!(4), &json!(6)));

    let few = ["units", "--max-lines", "4", "--spread", "--top", "2"];
    let spread = repos.guidance(&few);
    assert_eq!(pairs(&spread), [("R-1", "a"), ("R-2", "b")]);
    assert_eq!(spread["units"][1]["rank"], json!(6));
    assert_eq!(
        (&spread["spread"], &spread["total"]),
        (&json!(true), &json!(6))
    );
    let text = repos.ok(&guidance_args(&few, "human"));
    let row = text.lines().find(|line| line.contains("R-1")).unwrap();
    assert_eq!(row.split_whitespace().nth(4), Some("1/2"), "{text}");
}

#[test]
fn units_refuse_what_would_give_a_list_of_nothing() {
    let repos = Repos::new();
    repos.commit(&[
        ("docs/guidance/rules.md", &swept("[src/]", "R-1")),
        (
            "docs/guidance/plan.md",
            &doc("stages: [plan]\n", "### PLAN-1 — A rule\n\nDo it.\n"),
        ),
        ("src/lib.rs", "1\n"),
    ]);
    for flag in ["--top", "--days", "--depth", "--max-lines"] {
        let stderr = repos.refused(&["units", flag, "0"]);
        assert!(stderr.contains(flag.trim_start_matches('-')), "{stderr}");
    }
    for (rule, needles) in [
        ("R-9", ["`R-9`", "rdm guidance list"]),
        ("PLAN-1", ["docs/guidance/plan.md", "`review`"]),
    ] {
        let stderr = repos.refused(&["units", "--rule", "R-1", "--rule", rule]);
        for needle in needles {
            assert!(stderr.contains(needle), "{needle}: {stderr}");
        }
    }
    let project = repos.run(&["guidance", "units", "--project", "nowhere"]);
    assert_eq!(project.0, Some(1), "{project:?}");
}

#[test]
fn units_count_the_commits_of_the_days_asked_for() {
    let repos = Repos::new();
    repos.commit_on(
        "2019-12-01",
        &[
            ("docs/guidance/rules.md", &swept("[src/]", "R-1")),
            ("src/lib.rs", "1\n"),
        ],
    );
    repos.commit_on("2020-06-01", &[("src/lib.rs", "2\n")]);
    repos.commit_on("2020-06-21", &[("src/lib.rs", "3\n")]);
    for (days, commits) in [("19", 1), ("20", 2), ("203", 3)] {
        let sweep = repos.guidance(&["units", "--days", days]);
        assert_eq!(sweep["units"][0]["commits"], json!(commits), "{days}");
        assert_eq!(sweep["days"].to_string(), days);
        let text = repos.ok(&guidance_args(&["units", "--days", days], "human"));
        assert!(text.contains(&format!("{days} days")), "{text}");
    }
}

#[test]
fn units_say_that_a_file_stands_in_for_the_guidance() {
    let repos = Repos::new();
    repos.commit(&[
        ("CLAUDE.md", "### R-1 — A rule\n\nDo it.\n"),
        ("src/lib.rs", "1\n"),
    ]);
    let sweep = repos.guidance(&["units"]);
    assert_eq!(sweep["fallback"], json!(true));
    assert_eq!(sweep["units"], json!([]));
    let text = repos.ok(&guidance_args(&["units"], "human"));
    assert!(
        text.contains("the file that stands in for them names no rules"),
        "{text}"
    );
}

#[test]
fn units_need_the_history_they_are_ranked_by() {
    let repos = Repos::new();
    repos.commit_on(
        "2020-06-01",
        &[
            ("docs/guidance/rules.md", &swept("[src/]", "R-1")),
            ("src/lib.rs", "1\n"),
        ],
    );
    repos.commit_on("2020-06-11", &[("src/lib.rs", "2\n")]);
    repos.commit_on("2020-06-21", &[("src/lib.rs", "3\n")]);
    let clone = repos.sources.path().join("clone");
    let url = format!("file://{}", repos.source.display());
    git(
        repos.sources.path(),
        &["clone", "--depth", "1", &url, clone.to_str().unwrap()],
    );
    let source = clone.to_str().unwrap();
    repos.ok(&["project", "update", "demo", "--source-repo", source]);
    // The commit that is read is the one the clone is cut at, so no number of
    // days does without the rest.
    for days in ["180", "1"] {
        let stderr = repos.refused(&["units", "--days", days]);
        for needle in ["git fetch --unshallow", "smaller `days`", "more than a day"] {
            assert!(stderr.contains(needle), "{needle}: {stderr}");
        }
    }
    // Here the cut is ten days before it.
    git(&clone, &["fetch", "--depth", "2"]);
    repos.refused(&["units", "--days", "10"]);
    let commits =
        |days: &str| repos.guidance(&["units", "--days", days])["units"][0]["commits"].clone();
    assert_eq!(commits("9"), json!(1));
    git(&clone, &["fetch", "--unshallow"]);
    assert_eq!(commits("180"), json!(3));
}
