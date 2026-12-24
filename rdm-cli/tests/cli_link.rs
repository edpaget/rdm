//! Integration tests for `rdm link check`/`list`/`resolve` and `rdm
//! backlinks` against a temp plan repo (and, for path-verification cases, a
//! separate temp source-repo checkout) — following `cli_review.rs`'s
//! `init_plan_repo`/`rdm`/`git` fixture pattern.

use assert_cmd::Command;
use predicates::prelude::*;
use serde_json::Value;
use std::path::Path;
use tempfile::TempDir;

#[path = "common/sandbox.rs"]
mod sandbox;
use sandbox::git_test_support::git;
use sandbox::rdm;

/// A plan repo with a `demo` project and no items yet.
fn init_plan_repo() -> TempDir {
    let dir = TempDir::new().unwrap();
    rdm()
        .arg("--root")
        .arg(dir.path())
        .arg("init")
        .assert()
        .success();
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["project", "create", "demo"])
        .assert()
        .success();
    dir
}

fn create_task(plan: &Path, slug: &str, title: &str, body: &str) {
    rdm()
        .arg("--root")
        .arg(plan)
        .args([
            "task",
            "create",
            slug,
            "--title",
            title,
            "--body",
            body,
            "--no-edit",
            "--project",
            "demo",
        ])
        .assert()
        .success();
}

/// Hand-edits `projects/<project>/project.md`'s frontmatter to add a
/// `source: { repo: <repo> }` block — there is no CLI command to set a
/// project's `source` yet, so path-verification fixtures write the file
/// directly, the same way other fixtures in this crate reach past the CLI
/// for setup the product surface doesn't yet expose.
fn set_project_source(plan: &Path, project: &str, repo: &str) {
    let path = plan.join("projects").join(project).join("project.md");
    let content = std::fs::read_to_string(&path).unwrap();
    let rest = content.strip_prefix("---\n").expect("frontmatter open");
    let end = rest.find("\n---").expect("frontmatter close");
    let (frontmatter, tail) = rest.split_at(end);
    let new_content = format!("---\n{frontmatter}\nsource:\n  repo: \"{repo}\"{tail}");
    std::fs::write(&path, new_content).unwrap();
}

fn json_stdout(cmd: &mut Command) -> Value {
    let output = cmd.assert().get_output().stdout.clone();
    serde_json::from_slice(&output).unwrap_or_else(|e| {
        panic!(
            "failed to parse JSON stdout: {e}\nstdout: {}",
            String::from_utf8_lossy(&output)
        )
    })
}

// --- AC1: `link check` names the source document, link text, and missing target ---

#[test]
fn check_reports_dangling_link_with_source_document_link_text_and_target() {
    let plan = init_plan_repo();
    create_task(
        plan.path(),
        "referrer",
        "Referrer",
        "See [ghost](rdm:task/does-not-exist) for background.",
    );

    rdm()
        .arg("--root")
        .arg(plan.path())
        .args(["link", "check", "--project", "demo"])
        .assert()
        .failure()
        .code(1)
        .stdout(predicate::str::contains("task/referrer"))
        .stdout(predicate::str::contains("rdm:task/does-not-exist"))
        .stdout(predicate::str::contains("task/does-not-exist"));
}

// --- `link check` reports malformed `rdm:` destinations as diagnostics,
// distinct from dangling item links and missing-at-rev findings, and the
// diagnostic alone drives a nonzero exit in both text and JSON output ---

#[test]
fn check_reports_parse_diagnostic_distinct_from_dangling_and_missing_at_rev() {
    let plan = init_plan_repo();
    create_task(
        plan.path(),
        "malformed",
        "Malformed",
        "See [bad](rdm:foo/bar) for background.",
    );

    // Run outside any git checkout so path verification is skipped and the
    // exit code depends purely on the parse diagnostic.
    let nongit = TempDir::new().unwrap();

    rdm()
        .arg("--root")
        .arg(plan.path())
        .current_dir(nongit.path())
        .args(["link", "check", "--project", "demo"])
        .assert()
        .failure()
        .code(1)
        .stdout(predicate::str::contains("task/malformed"))
        .stdout(predicate::str::contains("rdm:foo/bar"))
        .stdout(predicate::str::contains("Parse errors"));

    let json = json_stdout(
        rdm()
            .arg("--root")
            .arg(plan.path())
            .current_dir(nongit.path())
            .args(["link", "check", "--project", "demo", "--format", "json"]),
    );
    let diagnostics = json["diagnostics"].as_array().unwrap();
    assert_eq!(diagnostics.len(), 1, "expected one diagnostic: {json}");
    assert_eq!(diagnostics[0]["uri"], "rdm:foo/bar");
    assert!(
        diagnostics[0]["error"]
            .as_str()
            .is_some_and(|s| !s.is_empty()),
        "expected a non-empty parse error message: {json}"
    );
    // No dangling item link and nothing missing at rev — the diagnostic is
    // the sole broken finding.
    assert_eq!(json["dangling"], serde_json::json!([]));
    assert_eq!(json["missing_at_rev"], serde_json::json!([]));
}

// --- AC2: `--on` scopes to one document; clean documents exit 0 ---

#[test]
fn check_on_scopes_to_one_document_and_clean_document_exits_zero() {
    let plan = init_plan_repo();
    create_task(plan.path(), "clean", "Clean", "No links here.");
    create_task(
        plan.path(),
        "dirty",
        "Dirty",
        "See [ghost](rdm:task/does-not-exist).",
    );

    // Scoped to the clean document: exits 0 with a summary line, even
    // though the project has an unrelated dangling link elsewhere.
    rdm()
        .arg("--root")
        .arg(plan.path())
        .args(["link", "check", "--on", "task/clean", "--project", "demo"])
        .assert()
        .success()
        .stdout(predicate::str::contains("task/clean"))
        .stdout(predicate::str::contains("resolve cleanly"));

    // JSON mode: dangling/diagnostics empty for the scoped document.
    let json = json_stdout(rdm().arg("--root").arg(plan.path()).args([
        "link",
        "check",
        "--on",
        "task/clean",
        "--project",
        "demo",
        "--format",
        "json",
    ]));
    assert_eq!(json["on"], "task/clean");
    assert_eq!(json["dangling"], serde_json::json!([]));
    assert_eq!(json["diagnostics"], serde_json::json!([]));

    // Scoped to the dirty document: exits nonzero.
    rdm()
        .arg("--root")
        .arg(plan.path())
        .args(["link", "check", "--on", "task/dirty", "--project", "demo"])
        .assert()
        .failure()
        .code(1);

    // Unscoped, with nothing broken: exits 0 project-wide too.
    let plan2 = init_plan_repo();
    create_task(plan2.path(), "clean-a", "Clean A", "No links.");
    create_task(plan2.path(), "clean-b", "Clean B", "Also no links.");
    rdm()
        .arg("--root")
        .arg(plan2.path())
        .args(["link", "check", "--project", "demo"])
        .assert()
        .success();
}

// --- AC3: `link list` lists outgoing links resolved; empty case ---

#[test]
fn list_resolves_outgoing_links_and_handles_empty_document() {
    let plan = init_plan_repo();
    create_task(plan.path(), "fix-login", "Fix login", "The fix.");
    create_task(
        plan.path(),
        "referrer",
        "Referrer",
        "See [fix](rdm:task/fix-login) and [ghost](rdm:task/also-missing).",
    );
    create_task(plan.path(), "no-links", "No links", "Nothing here.");

    let json = json_stdout(rdm().arg("--root").arg(plan.path()).args([
        "link",
        "list",
        "--on",
        "task/referrer",
        "--project",
        "demo",
        "--format",
        "json",
    ]));
    let arr = json.as_array().expect("array");
    assert_eq!(arr.len(), 2);
    assert!(
        arr.iter()
            .any(|e| e["uri"] == "rdm:task/fix-login" && e["exists"] == true)
    );
    assert!(
        arr.iter()
            .any(|e| e["uri"] == "rdm:task/also-missing" && e["exists"] == false)
    );

    // Same populated document, default (text) format: one row per link,
    // showing the resolved path and whether it exists — not just the
    // empty-list branch.
    rdm()
        .arg("--root")
        .arg(plan.path())
        .args(["link", "list", "--on", "task/referrer", "--project", "demo"])
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "rdm:task/fix-login     item  yes     projects/demo/tasks/fix-login.md",
        ))
        .stdout(predicate::str::contains(
            "rdm:task/also-missing  item  no      projects/demo/tasks/also-missing.md",
        ));

    // Empty document: JSON `[]`, text summary line, both exit 0.
    let empty_json = json_stdout(rdm().arg("--root").arg(plan.path()).args([
        "link",
        "list",
        "--on",
        "task/no-links",
        "--project",
        "demo",
        "--format",
        "json",
    ]));
    assert_eq!(empty_json, serde_json::json!([]));

    rdm()
        .arg("--root")
        .arg(plan.path())
        .args(["link", "list", "--on", "task/no-links", "--project", "demo"])
        .assert()
        .success()
        .stdout(predicate::str::contains("No outgoing links"));
}

// --- AC4: `link resolve` emits the documented JSON shape; item exists flag ---

#[test]
fn resolve_emits_documented_json_shape() {
    let plan = init_plan_repo();

    let json = json_stdout(rdm().arg("--root").arg(plan.path()).args([
        "link",
        "resolve",
        "rdm:src/a/b.rs@abc#L18",
        "--project",
        "demo",
        "--format",
        "json",
    ]));
    assert_eq!(
        json,
        serde_json::json!({
            "kind": "code",
            "path": "a/b.rs",
            "rev": "abc",
            "line": 18
        })
    );
}

// --- `resolve`'s JSON also populates `end_line`/`web_url` for a line-range
// code link when the project has a `source` configured ---

#[test]
fn resolve_reports_end_line_and_web_url_for_a_line_range_when_source_configured() {
    let plan = init_plan_repo();
    set_project_source(plan.path(), "demo", "https://github.com/acme/widgets");

    let json = json_stdout(rdm().arg("--root").arg(plan.path()).args([
        "link",
        "resolve",
        "rdm:src/a/b.rs@abc#L5-L12",
        "--project",
        "demo",
        "--format",
        "json",
    ]));
    assert_eq!(
        json,
        serde_json::json!({
            "kind": "code",
            "path": "a/b.rs",
            "rev": "abc",
            "line": 5,
            "end_line": 12,
            "web_url": "https://github.com/acme/widgets/blob/abc/a/b.rs#L5-L12"
        })
    );
}

// --- `resolve`'s default (text) format renders both an item and a code
// link — not just their JSON shapes ---

#[test]
fn resolve_default_format_renders_item_and_code_links_as_text() {
    let plan = init_plan_repo();
    create_task(plan.path(), "present", "Present", "Body.");
    set_project_source(plan.path(), "demo", "https://github.com/acme/widgets");

    rdm()
        .arg("--root")
        .arg(plan.path())
        .args(["link", "resolve", "rdm:task/present", "--project", "demo"])
        .assert()
        .success()
        .stdout(predicate::eq(
            "Kind: item\nPath: projects/demo/tasks/present.md\nExists: yes\n",
        ));

    rdm()
        .arg("--root")
        .arg(plan.path())
        .args([
            "link",
            "resolve",
            "rdm:src/a/b.rs@abc#L5-L12",
            "--project",
            "demo",
        ])
        .assert()
        .success()
        .stdout(predicate::eq(
            "Kind: code\nPath: a/b.rs\nRev: abc\nLines: L5-L12\n\
             Web URL: https://github.com/acme/widgets/blob/abc/a/b.rs#L5-L12\n",
        ));
}

#[test]
fn resolve_item_uris_report_exists_flag_and_never_error_on_dangling() {
    let plan = init_plan_repo();
    create_task(plan.path(), "present", "Present", "Body.");

    let existing = json_stdout(rdm().arg("--root").arg(plan.path()).args([
        "link",
        "resolve",
        "rdm:task/present",
        "--project",
        "demo",
        "--format",
        "json",
    ]));
    assert_eq!(existing["kind"], "item");
    assert_eq!(existing["exists"], true);
    assert_eq!(existing["path"], "projects/demo/tasks/present.md");

    // A dangling item resolves successfully with exists: false, never an
    // error — asserted via a successful (exit 0) process.
    let missing = json_stdout(rdm().arg("--root").arg(plan.path()).args([
        "link",
        "resolve",
        "rdm:task/missing",
        "--project",
        "demo",
        "--format",
        "json",
    ]));
    assert_eq!(missing["kind"], "item");
    assert_eq!(missing["exists"], false);
}

// --- AC5: `rdm backlinks` lists referencing documents in text and json ---

#[test]
fn backlinks_lists_referencing_documents_and_handles_empty_result() {
    let plan = init_plan_repo();
    create_task(plan.path(), "target", "Target", "Body.");
    create_task(
        plan.path(),
        "referrer",
        "Referrer",
        "See [target](rdm:task/target).",
    );
    create_task(plan.path(), "unrelated", "Unrelated", "No links.");

    rdm()
        .arg("--root")
        .arg(plan.path())
        .args(["backlinks", "task/target", "--project", "demo"])
        .assert()
        .success()
        .stdout(predicate::str::contains("task/referrer"));

    let json = json_stdout(rdm().arg("--root").arg(plan.path()).args([
        "backlinks",
        "task/target",
        "--project",
        "demo",
        "--format",
        "json",
    ]));
    let arr = json.as_array().expect("array");
    assert_eq!(arr.len(), 1);
    assert_eq!(arr[0]["kind"], "task");
    assert_eq!(arr[0]["slug"], "referrer");

    // No referencing documents: exit 0, empty/summary output either format.
    rdm()
        .arg("--root")
        .arg(plan.path())
        .args(["backlinks", "task/unrelated", "--project", "demo"])
        .assert()
        .success()
        .stdout(predicate::str::contains("No backlinks found"));

    let empty_json = json_stdout(rdm().arg("--root").arg(plan.path()).args([
        "backlinks",
        "task/unrelated",
        "--project",
        "demo",
        "--format",
        "json",
    ]));
    assert_eq!(empty_json, serde_json::json!([]));
}

// --- Path verification: distinct from dangling item links, checkout-gated ---

#[test]
fn check_inside_checkout_reports_missing_at_rev_distinct_from_dangling() {
    let plan = init_plan_repo();

    // A real source-repo checkout with one commit, so `main` resolves but
    // the referenced path does not exist at it.
    let src = TempDir::new().unwrap();
    git(src.path(), &["init", "-b", "main"]);
    std::fs::write(src.path().join("README.md"), "# project").unwrap();
    git(src.path(), &["add", "."]);
    git(src.path(), &["commit", "-m", "initial"]);
    // The project must be configured with this checkout as its source, or
    // path verification correctly refuses to trust an unrelated checkout —
    // see `check_inside_a_non_matching_checkout_skips_verification`.
    set_project_source(plan.path(), "demo", &src.path().to_string_lossy());

    create_task(
        plan.path(),
        "mixed",
        "Mixed",
        "Dangling: [ghost](rdm:task/does-not-exist). Code: [src](rdm:src/does-not-exist.rs).",
    );

    let json = json_stdout(
        rdm()
            .arg("--root")
            .arg(plan.path())
            .current_dir(src.path())
            .args([
                "link",
                "check",
                "--on",
                "task/mixed",
                "--project",
                "demo",
                "--format",
                "json",
            ]),
    );

    let dangling = json["dangling"].as_array().unwrap();
    let missing_at_rev = json["missing_at_rev"].as_array().unwrap();
    assert_eq!(dangling.len(), 1, "expected one dangling item link: {json}");
    assert_eq!(
        missing_at_rev.len(),
        1,
        "expected one missing-at-rev code link: {json}"
    );
    assert_eq!(dangling[0]["target"], "task/does-not-exist");
    assert_eq!(missing_at_rev[0]["path"], "does-not-exist.rs");
    // Path verification actually ran — no skip note.
    assert!(json.get("path_verification_skipped").is_none());

    // Both findings count toward the nonzero exit.
    rdm()
        .arg("--root")
        .arg(plan.path())
        .current_dir(src.path())
        .args(["link", "check", "--on", "task/mixed", "--project", "demo"])
        .assert()
        .failure()
        .code(1);
}

#[test]
fn check_inside_a_non_matching_checkout_skips_verification() {
    let plan = init_plan_repo();

    // The project's *actual* configured source, elsewhere on disk.
    let configured_src = TempDir::new().unwrap();
    git(configured_src.path(), &["init", "-b", "main"]);
    std::fs::write(configured_src.path().join("README.md"), "# project").unwrap();
    git(configured_src.path(), &["add", "."]);
    git(configured_src.path(), &["commit", "-m", "initial"]);
    set_project_source(
        plan.path(),
        "demo",
        &configured_src.path().to_string_lossy(),
    );

    // An unrelated git checkout that happens to contain `cwd` — e.g. the
    // plan repo itself is git-managed, or any other repo on the machine.
    let unrelated = TempDir::new().unwrap();
    git(unrelated.path(), &["init", "-b", "main"]);
    std::fs::write(unrelated.path().join("README.md"), "# unrelated").unwrap();
    git(unrelated.path(), &["add", "."]);
    git(unrelated.path(), &["commit", "-m", "initial"]);

    create_task(
        plan.path(),
        "code-link",
        "Code link",
        "Code: [src](rdm:src/does-not-exist.rs).",
    );

    let json = json_stdout(
        rdm()
            .arg("--root")
            .arg(plan.path())
            .current_dir(unrelated.path())
            .args([
                "link",
                "check",
                "--on",
                "task/code-link",
                "--project",
                "demo",
                "--format",
                "json",
            ]),
    );

    // Never verified against the unrelated repo — no false "missing at
    // rev" from a coincidentally-present-or-absent path in the wrong repo.
    assert_eq!(json["missing_at_rev"], serde_json::json!([]));
    assert!(
        json["path_verification_skipped"]
            .as_str()
            .is_some_and(|s| s.contains("not the project's configured source")),
        "expected a mismatch skip note: {json}"
    );

    // No dangling item link, no diagnostics, and the one code link's real
    // status was never verified — exit 0.
    rdm()
        .arg("--root")
        .arg(plan.path())
        .current_dir(unrelated.path())
        .args([
            "link",
            "check",
            "--on",
            "task/code-link",
            "--project",
            "demo",
        ])
        .assert()
        .success();
}

#[test]
fn check_outside_checkout_skips_path_verification_and_exit_depends_on_dangling_only() {
    let plan = init_plan_repo();
    create_task(
        plan.path(),
        "code-only",
        "Code only",
        "Just a code link: [src](rdm:src/does-not-exist.rs).",
    );

    // A plain non-git directory: no checkout to verify paths against.
    let nongit = TempDir::new().unwrap();

    let json = json_stdout(
        rdm()
            .arg("--root")
            .arg(plan.path())
            .current_dir(nongit.path())
            .args([
                "link",
                "check",
                "--on",
                "task/code-only",
                "--project",
                "demo",
                "--format",
                "json",
            ]),
    );
    assert_eq!(json["missing_at_rev"], serde_json::json!([]));
    assert!(
        json["path_verification_skipped"]
            .as_str()
            .is_some_and(|s| s.contains("checkout")),
        "expected a skip note: {json}"
    );

    // No dangling item link and no parse diagnostics in this document, and
    // path verification didn't run — exit 0 (the code link's real
    // missing-at-rev status is simply unverified, not reported broken).
    rdm()
        .arg("--root")
        .arg(plan.path())
        .current_dir(nongit.path())
        .args([
            "link",
            "check",
            "--on",
            "task/code-only",
            "--project",
            "demo",
        ])
        .assert()
        .success();
}

// --- URL-form `source.repo`: `repo_matches_source` compares the checkout's
// `origin` remote, normalized, rather than a canonicalized filesystem path
// (see `check_inside_checkout_reports_missing_at_rev_distinct_from_dangling`
// for the filesystem-path branch) ---

#[test]
fn check_inside_checkout_matches_url_source_via_origin_remote() {
    let plan = init_plan_repo();

    let src = TempDir::new().unwrap();
    git(src.path(), &["init", "-b", "main"]);
    std::fs::write(src.path().join("README.md"), "# project").unwrap();
    git(src.path(), &["add", "."]);
    git(src.path(), &["commit", "-m", "initial"]);
    // Trailing `/` and `.git` on the remote, vs. the configured source
    // carrying neither — `repo_matches_source` must normalize both sides
    // before comparing rather than requiring a byte-for-byte match.
    git(
        src.path(),
        &[
            "remote",
            "add",
            "origin",
            "https://example.com/org/repo.git/",
        ],
    );
    set_project_source(plan.path(), "demo", "https://example.com/org/repo");

    create_task(
        plan.path(),
        "url-source",
        "URL source",
        "Code: [src](rdm:src/does-not-exist.rs).",
    );

    let json = json_stdout(
        rdm()
            .arg("--root")
            .arg(plan.path())
            .current_dir(src.path())
            .args([
                "link",
                "check",
                "--on",
                "task/url-source",
                "--project",
                "demo",
                "--format",
                "json",
            ]),
    );

    // Path verification actually ran against this checkout — no skip note,
    // and the missing path was found.
    assert!(json.get("path_verification_skipped").is_none(), "{json}");
    let missing_at_rev = json["missing_at_rev"].as_array().unwrap();
    assert_eq!(missing_at_rev.len(), 1, "expected one finding: {json}");
    assert_eq!(missing_at_rev[0]["path"], "does-not-exist.rs");
}

#[test]
fn check_inside_checkout_mismatched_origin_remote_skips_verification() {
    let plan = init_plan_repo();

    let src = TempDir::new().unwrap();
    git(src.path(), &["init", "-b", "main"]);
    std::fs::write(src.path().join("README.md"), "# project").unwrap();
    git(src.path(), &["add", "."]);
    git(src.path(), &["commit", "-m", "initial"]);
    git(
        src.path(),
        &[
            "remote",
            "add",
            "origin",
            "https://example.com/org/other-repo.git",
        ],
    );
    set_project_source(plan.path(), "demo", "https://example.com/org/repo");

    create_task(
        plan.path(),
        "url-mismatch",
        "URL mismatch",
        "Code: [src](rdm:src/does-not-exist.rs).",
    );

    let json = json_stdout(
        rdm()
            .arg("--root")
            .arg(plan.path())
            .current_dir(src.path())
            .args([
                "link",
                "check",
                "--on",
                "task/url-mismatch",
                "--project",
                "demo",
                "--format",
                "json",
            ]),
    );

    // Never verified against this checkout — its origin doesn't match the
    // configured URL source, so no false "missing at rev".
    assert_eq!(json["missing_at_rev"], serde_json::json!([]));
    assert!(
        json["path_verification_skipped"]
            .as_str()
            .is_some_and(|s| s.contains("not the project's configured source")),
        "expected a mismatch skip note: {json}"
    );
}

// --- AC3: link check reads through the cwd, not the checkout's identity
// root. For a linked worktree those differ (`discover_project_repo`
// answers with the repository's MAIN working tree), so this pins that the
// switch changed nothing observable: every revision link check resolves is
// a shared ref or SHA, never a per-worktree HEAD. ---

#[test]
fn check_from_a_linked_worktree_of_the_configured_source_still_verifies() {
    let plan = init_plan_repo();

    let src = TempDir::new().unwrap();
    git(src.path(), &["init", "-b", "main"]);
    std::fs::write(src.path().join("README.md"), "# project").unwrap();
    git(src.path(), &["add", "."]);
    git(src.path(), &["commit", "-m", "initial"]);
    // The project's configured source is the MAIN repo path, not the
    // worktree — identity must still match from inside the worktree.
    set_project_source(plan.path(), "demo", &src.path().to_string_lossy());

    // The worktree lives inside the test's own TempDir, never the system
    // temp dir, where nothing would remove it.
    let workspace = TempDir::new().unwrap();
    let linked = workspace.path().join("linked");
    git(
        src.path(),
        &[
            "worktree",
            "add",
            "-b",
            "feature/y",
            &linked.to_string_lossy(),
            "main",
        ],
    );
    std::fs::write(linked.join("only-on-branch.rs"), "fn branch_only() {}\n").unwrap();
    git(&linked, &["add", "."]);
    git(&linked, &["commit", "-m", "branch-only file"]);
    let branch_sha = String::from_utf8_lossy(&git(&linked, &["rev-parse", "HEAD"]).stdout)
        .trim()
        .to_string();

    create_task(
        plan.path(),
        "worktree-links",
        "Worktree links",
        &format!(
            "On main: [a](rdm:src/README.md).\n\
             Unpinned, branch-only: [b](rdm:src/only-on-branch.rs).\n\
             Pinned at the worktree's commit: [c](rdm:src/only-on-branch.rs@{branch_sha}).\n"
        ),
    );

    let json = json_stdout(
        rdm()
            .arg("--root")
            .arg(plan.path())
            .current_dir(&linked)
            .args([
                "link",
                "check",
                "--on",
                "task/worktree-links",
                "--project",
                "demo",
                "--format",
                "json",
            ]),
    );

    // Verification actually ran from inside the linked worktree.
    assert!(
        json.get("path_verification_skipped").is_none()
            || json["path_verification_skipped"].is_null(),
        "a linked worktree of the configured source must still verify: {json}"
    );
    // Exactly one finding: the unpinned link, resolved against the shared
    // `main` ref, where the branch-only file does not exist. The pinned
    // link resolves because refs and SHAs are shared across worktrees.
    let missing_at_rev = json["missing_at_rev"].as_array().unwrap();
    assert_eq!(missing_at_rev.len(), 1, "expected one finding: {json}");
    assert_eq!(missing_at_rev[0]["path"], "only-on-branch.rs");
    assert_eq!(missing_at_rev[0]["rev"], "main");

    git(
        src.path(),
        &["worktree", "remove", "--force", &linked.to_string_lossy()],
    );
}

// --- commit links: `rdm:src@<sha>` ---

#[test]
fn check_inside_checkout_verifies_commit_links_and_reports_dangling_without_failing() {
    let plan = init_plan_repo();

    let src = TempDir::new().unwrap();
    git(src.path(), &["init", "-b", "main"]);
    std::fs::write(src.path().join("README.md"), "# project").unwrap();
    git(src.path(), &["add", "."]);
    git(src.path(), &["commit", "-m", "initial"]);
    set_project_source(plan.path(), "demo", &src.path().to_string_lossy());
    let head = String::from_utf8(git(src.path(), &["rev-parse", "HEAD"]).stdout)
        .unwrap()
        .trim()
        .to_string();
    let gone = "0123456789abcdef0123456789abcdef01234567";
    assert_ne!(head, gone);

    create_task(
        plan.path(),
        "landed",
        "Landed",
        &format!("Shipped in [landed](rdm:src@{head}); see also [gone](rdm:src@{gone})."),
    );

    let mut json_cmd = rdm();
    json_cmd
        .arg("--root")
        .arg(plan.path())
        .current_dir(src.path())
        .args([
            "link",
            "check",
            "--on",
            "task/landed",
            "--project",
            "demo",
            "--format",
            "json",
        ]);
    let json = json_stdout(&mut json_cmd);
    json_cmd.assert().success();

    let unresolved = json["unresolved_commits"].as_array().unwrap();
    assert_eq!(
        unresolved.len(),
        1,
        "expected one unresolved commit: {json}"
    );
    assert_eq!(unresolved[0]["uri"], format!("rdm:src@{gone}"));
    assert_eq!(unresolved[0]["rev"], gone);
    assert_eq!(unresolved[0]["kind"], "task");
    assert_eq!(unresolved[0]["slug"], "landed");
    assert!(
        !json["unresolved_commits"].to_string().contains(&head),
        "the real commit must verify: {json}"
    );
    assert_eq!(json["dangling"], serde_json::json!([]));
    assert_eq!(json["diagnostics"], serde_json::json!([]));
    assert_eq!(json["missing_at_rev"], serde_json::json!([]));
    assert_eq!(json["commit_links_checked"], 2);
    assert!(json.get("path_verification_skipped").is_none());

    rdm()
        .arg("--root")
        .arg(plan.path())
        .current_dir(src.path())
        .args(["link", "check", "--on", "task/landed", "--project", "demo"])
        .assert()
        .success()
        .stdout(predicate::str::contains(format!("rdm:src@{gone}")))
        .stdout(predicate::str::contains("task/landed"));
}

#[test]
fn check_with_a_dangling_link_fails_but_never_counts_an_unresolved_commit_as_a_problem() {
    let plan = init_plan_repo();

    let src = TempDir::new().unwrap();
    git(src.path(), &["init", "-b", "main"]);
    std::fs::write(src.path().join("README.md"), "# project").unwrap();
    git(src.path(), &["add", "."]);
    git(src.path(), &["commit", "-m", "initial"]);
    set_project_source(plan.path(), "demo", &src.path().to_string_lossy());
    let gone = "0123456789abcdef0123456789abcdef01234567";

    create_task(
        plan.path(),
        "broken",
        "Broken",
        "See [ghost](rdm:task/does-not-exist).",
    );
    create_task(
        plan.path(),
        "landed",
        "Landed",
        &format!("Shipped in [gone](rdm:src@{gone})."),
    );

    let mut json_cmd = rdm();
    json_cmd
        .arg("--root")
        .arg(plan.path())
        .current_dir(src.path())
        .args(["link", "check", "--project", "demo", "--format", "json"]);
    let json = json_stdout(&mut json_cmd);
    json_cmd.assert().failure().code(1);

    let dangling = json["dangling"].as_array().unwrap();
    assert_eq!(dangling.len(), 1, "expected one dangling item link: {json}");
    assert_eq!(dangling[0]["target"], "task/does-not-exist");
    assert_eq!(dangling[0]["slug"], "broken");

    let unresolved = json["unresolved_commits"].as_array().unwrap();
    assert_eq!(
        unresolved.len(),
        1,
        "the unresolved commit is still reported alongside the problem: {json}"
    );
    assert_eq!(unresolved[0]["uri"], format!("rdm:src@{gone}"));
    assert_eq!(unresolved[0]["slug"], "landed");
    assert_eq!(json["diagnostics"], serde_json::json!([]));
    assert_eq!(json["missing_at_rev"], serde_json::json!([]));
    assert!(json.get("path_verification_skipped").is_none());

    // Text mode: the commit is listed, but only the dangling link counts.
    rdm()
        .arg("--root")
        .arg(plan.path())
        .current_dir(src.path())
        .args(["link", "check", "--project", "demo"])
        .assert()
        .failure()
        .code(1)
        .stdout(predicate::str::contains(format!("rdm:src@{gone}")))
        .stdout(predicate::str::contains("1 problem(s) found"));
}

#[test]
fn check_malformed_commit_link_still_fails() {
    let plan = init_plan_repo();
    create_task(
        plan.path(),
        "ranged",
        "Ranged",
        "See [x](rdm:src@a1b2c3d#L5).",
    );
    let nongit = TempDir::new().unwrap();

    let mut cmd = rdm();
    cmd.arg("--root")
        .arg(plan.path())
        .current_dir(nongit.path())
        .args(["link", "check", "--project", "demo", "--format", "json"]);
    let json = json_stdout(&mut cmd);
    cmd.assert().failure().code(1);

    let diagnostics = json["diagnostics"].as_array().unwrap();
    assert_eq!(diagnostics.len(), 1, "expected one diagnostic: {json}");
    assert_eq!(diagnostics[0]["uri"], "rdm:src@a1b2c3d#L5");
    let error = diagnostics[0]["error"].as_str().unwrap();
    assert!(
        error.contains("line range") && error.contains("commit link"),
        "expected the line-range-on-commit error: {error}"
    );
}

#[test]
fn resolve_commit_link_emits_commit_kind_and_web_url() {
    let plan = init_plan_repo();
    set_project_source(plan.path(), "demo", "https://github.com/org/repo");
    let sha = "a1b2c3d4e5f60718293a4b5c6d7e8f9012345678";

    let json = json_stdout(rdm().arg("--root").arg(plan.path()).args([
        "link",
        "resolve",
        &format!("rdm:src@{sha}"),
        "--project",
        "demo",
        "--format",
        "json",
    ]));
    assert_eq!(json["kind"], "commit");
    assert_eq!(json["rev"], sha);
    assert_eq!(
        json["web_url"],
        format!("https://github.com/org/repo/commit/{sha}")
    );
}

// --- Pins for generic links: every link form resolves, refuses, checks and
// backlinks exactly as it did before links were parsed over the kind
// registry ---

/// A 40-hex commit SHA no repository needs to hold.
const CHANGE_SHA: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

/// Runs `rdm <args> --project demo` against `plan`.
fn rdm_in(plan: &Path, args: &[&str]) -> Command {
    let mut cmd = rdm();
    cmd.arg("--root")
        .arg(plan)
        .args(args)
        .args(["--project", "demo"]);
    cmd
}

/// A plan repo holding roadmap `auth` (phases `design` and `build`,
/// numbered 1 and 2), an archived roadmap `old`, task `t`, and plan `p`
/// implementing `phase/auth/1`.
fn link_corpus_repo() -> TempDir {
    let plan = init_plan_repo();
    let p = plan.path();
    rdm_in(
        p,
        &[
            "roadmap",
            "create",
            "auth",
            "--title",
            "Auth",
            "--body",
            "Auth.",
            "--no-edit",
        ],
    )
    .assert()
    .success();
    for (number, slug) in [("1", "design"), ("2", "build")] {
        rdm_in(
            p,
            &[
                "phase",
                "create",
                slug,
                "--title",
                slug,
                "--number",
                number,
                "--body",
                "Body.",
                "--no-edit",
                "--roadmap",
                "auth",
            ],
        )
        .assert()
        .success();
    }
    rdm_in(
        p,
        &[
            "roadmap",
            "create",
            "old",
            "--title",
            "Old",
            "--body",
            "Old.",
            "--no-edit",
        ],
    )
    .assert()
    .success();
    rdm_in(p, &["roadmap", "archive", "old"]).assert().success();
    create_task(p, "t", "T", "Body.");
    rdm_in(
        p,
        &[
            "plan",
            "create",
            "p",
            "--title",
            "P",
            "--implements",
            "phase/auth/1",
            "--body",
            "Plan.",
            "--no-edit",
        ],
    )
    .assert()
    .success();
    plan
}

/// The link forms that resolve, each with its `link resolve --format json`
/// value when the project configures no source.
fn resolving_corpus() -> Vec<(&'static str, Value)> {
    use serde_json::json;
    let item = |path: &str, exists: bool| json!({"kind": "item", "path": path, "exists": exists});
    vec![
        (
            "rdm:roadmap/auth",
            item("projects/demo/roadmaps/auth/roadmap.md", true),
        ),
        (
            "rdm:roadmap/nope",
            item("projects/demo/roadmaps/nope/roadmap.md", false),
        ),
        (
            "rdm:roadmap/old",
            item("projects/demo/roadmaps/old/roadmap.md", false),
        ),
        (
            "rdm:phase/auth/phase-2-build",
            item("projects/demo/roadmaps/auth/build.md", true),
        ),
        (
            "rdm:phase/auth/2",
            item("projects/demo/roadmaps/auth/build.md", true),
        ),
        (
            "rdm:phase/auth/9",
            item("projects/demo/roadmaps/auth/9.md", false),
        ),
        (
            "rdm:phase/nope/1",
            item("projects/demo/roadmaps/nope/1.md", false),
        ),
        ("rdm:task/t", item("projects/demo/tasks/t.md", true)),
        ("rdm:task/nope", item("projects/demo/tasks/nope.md", false)),
        ("rdm:plan/p", item("projects/demo/plans/p.md", true)),
        ("rdm:src/a/b.rs", json!({"kind": "code", "path": "a/b.rs"})),
        (
            "rdm:src/a/b.rs@abc1234#L3-L9",
            json!({"kind": "code", "path": "a/b.rs", "rev": "abc1234", "line": 3, "end_line": 9}),
        ),
        (
            "rdm:src/a/b.rs#L4",
            json!({"kind": "code", "path": "a/b.rs", "line": 4}),
        ),
        (
            "rdm:src/docs/guide.md#some-heading",
            json!({"kind": "code", "path": "docs/guide.md", "heading": "some-heading"}),
        ),
        (
            "rdm:src@abc1234",
            json!({"kind": "commit", "rev": "abc1234"}),
        ),
    ]
}

/// The `web_url` each resolving corpus link gains when the project's source
/// is `https://example.com/org/repo`.
fn web_url_for(uri: &str) -> Option<&'static str> {
    Some(match uri {
        "rdm:src/a/b.rs" => "https://example.com/org/repo/blob/main/a/b.rs",
        "rdm:src/a/b.rs@abc1234#L3-L9" => "https://example.com/org/repo/blob/abc1234/a/b.rs#L3-L9",
        "rdm:src/a/b.rs#L4" => "https://example.com/org/repo/blob/main/a/b.rs#L4",
        "rdm:src/docs/guide.md#some-heading" => {
            "https://example.com/org/repo/blob/main/docs/guide.md#some-heading"
        }
        "rdm:src@abc1234" => "https://example.com/org/repo/commit/abc1234",
        _ => return None,
    })
}

/// The link forms that fail to parse, each with its message.
fn refused_corpus() -> Vec<(String, String)> {
    let change = format!("rdm:change/{CHANGE_SHA}");
    vec![
        ("rdm:src".to_string(), "'rdm:src' has an empty src path".to_string()),
        ("rdm:src/".to_string(), "'rdm:src/' has an empty src path".to_string()),
        (
            "rdm:src@main".to_string(),
            "'rdm:src@main' is not a commit link — rdm:src@<rev> takes a 7–64 character hex commit SHA, got 'main' (git rev-parse <rev>); to link a branch or tag tip, link a file with rdm:src/<path>@<rev>".to_string(),
        ),
        (
            "rdm:src@abc1234#L1".to_string(),
            "'rdm:src@abc1234#L1' puts '#L1' on a commit link — a line range or a heading needs a file: rdm:src/<path>@<rev>#L<n>[-L<n>] or rdm:src/<path>.md@<rev>#<heading>".to_string(),
        ),
        (
            "rdm:src/a#Lx".to_string(),
            "invalid line range 'Lx' in 'rdm:src/a#Lx' — expected L<n> or L<n>-L<n>; a heading can be named only in a .md or .markdown file".to_string(),
        ),
        (
            "rdm:src/a#L5-L2".to_string(),
            "line range 5-2 in 'rdm:src/a#L5-L2' is inverted — end must be >= start".to_string(),
        ),
        (
            change.clone(),
            format!("'{change}' names a change/<sha> review target, not a linkable document — link the commit with rdm:src@<sha>, or code at it with rdm:src/<path>@<sha>"),
        ),
        (
            "rdm:src/docs/guide.md#Some-Heading".to_string(),
            "invalid fragment '#Some-Heading' in 'rdm:src/docs/guide.md#Some-Heading' — expected #L<n>, #L<n>-L<n>, or a heading as its slug (lowercase, spaces as '-', punctuation dropped), such as #some-heading".to_string(),
        ),
        (
            "rdm:src/a/b.rs#some-heading".to_string(),
            "invalid line range 'some-heading' in 'rdm:src/a/b.rs#some-heading' — expected L<n> or L<n>-L<n>; a heading can be named only in a .md or .markdown file".to_string(),
        ),
        (
            "rdm:src/docs/guide.md#".to_string(),
            "invalid fragment '#' in 'rdm:src/docs/guide.md#' — expected #L<n>, #L<n>-L<n>, or a heading as its slug (lowercase, spaces as '-', punctuation dropped)".to_string(),
        ),
        (
            "rdm:src@abc1234#some-heading".to_string(),
            "'rdm:src@abc1234#some-heading' puts '#some-heading' on a commit link — a line range or a heading needs a file: rdm:src/<path>@<rev>#L<n>[-L<n>] or rdm:src/<path>.md@<rev>#<heading>".to_string(),
        ),
    ]
}

/// Malformed link forms that are still refused, but whose message names the
/// registered kinds or the kind's ID shape.
const REFUSED_WITH_NEW_MESSAGE: [&str; 4] = [
    "rdm:roadmap/",
    "rdm:phase/auth",
    "rdm:task/a/b",
    "rdm:widget/x",
];

#[test]
fn resolve_reports_the_same_result_for_every_link_form() {
    let plan = link_corpus_repo();
    for with_source in [false, true] {
        if with_source {
            set_project_source(plan.path(), "demo", "https://example.com/org/repo");
        }
        for (uri, mut expected) in resolving_corpus() {
            if let (true, Some(url)) = (with_source, web_url_for(uri)) {
                expected["web_url"] = Value::from(url);
            }
            let json = json_stdout(&mut rdm_in(
                plan.path(),
                &["link", "resolve", uri, "--format", "json"],
            ));
            assert_eq!(json, expected, "{uri} (source configured: {with_source})");
        }
        let text = |uri: &str| {
            let out = rdm_in(plan.path(), &["link", "resolve", uri])
                .assert()
                .success()
                .get_output()
                .stdout
                .clone();
            String::from_utf8(out).unwrap()
        };
        assert_eq!(
            text("rdm:phase/auth/2"),
            "Kind: item\nPath: projects/demo/roadmaps/auth/build.md\nExists: yes\n"
        );
        let (code, commit) = if with_source {
            (
                "Kind: code\nPath: a/b.rs\nRev: abc1234\nLines: L3\n\
                 Web URL: https://example.com/org/repo/blob/abc1234/a/b.rs#L3\n",
                "Kind: commit\nRev: abc1234\nWeb URL: https://example.com/org/repo/commit/abc1234\n",
            )
        } else {
            (
                "Kind: code\nPath: a/b.rs\nRev: abc1234\nLines: L3\n",
                "Kind: commit\nRev: abc1234\n",
            )
        };
        assert_eq!(text("rdm:src/a/b.rs@abc1234#L3"), code);
        let mut heading = "Kind: code\nPath: docs/guide.md\nHeading: some-heading\n".to_string();
        if with_source {
            heading.push_str(
                "Web URL: https://example.com/org/repo/blob/main/docs/guide.md#some-heading\n",
            );
        }
        assert_eq!(text("rdm:src/docs/guide.md#some-heading"), heading);
        assert_eq!(text("rdm:src@abc1234"), commit);
    }
}

#[test]
fn resolve_refuses_the_same_uris_with_the_same_messages() {
    let plan = link_corpus_repo();
    let mut refused = refused_corpus();
    refused.push((
        "task/t".to_string(),
        "'task/t' is not an rdm: link — missing the rdm: scheme".to_string(),
    ));
    for (uri, message) in refused {
        let out = rdm_in(plan.path(), &["link", "resolve", &uri])
            .assert()
            .failure()
            .code(1)
            .get_output()
            .stderr
            .clone();
        assert_eq!(
            String::from_utf8(out).unwrap(),
            format!("error: '{uri}' is not a valid rdm: link: {message}\n"),
            "{uri}"
        );
    }
    for uri in REFUSED_WITH_NEW_MESSAGE {
        rdm_in(plan.path(), &["link", "resolve", uri])
            .assert()
            .failure()
            .code(1);
    }
}

#[test]
fn check_reports_the_same_findings_for_every_link_form() {
    use serde_json::json;
    let plan = link_corpus_repo();
    let mut body = String::from("Links:\n");
    for (uri, _) in resolving_corpus() {
        body.push_str(&format!("- [x]({uri})\n"));
    }
    for (uri, _) in refused_corpus() {
        body.push_str(&format!("- [x]({uri})\n"));
    }
    for uri in REFUSED_WITH_NEW_MESSAGE {
        body.push_str(&format!("- [x]({uri})\n"));
    }
    create_task(plan.path(), "linker", "Linker", &body);
    let nongit = TempDir::new().unwrap();

    let dangling = |start: usize, end: usize, uri: &str| {
        json!({"document": "task/linker", "kind": "task", "slug": "linker",
               "range_start": start, "range_end": end,
               "uri": uri, "target": uri.strip_prefix("rdm:").unwrap()})
    };
    let diagnostic = |start: usize, end: usize, uri: &str, error: Option<&str>| {
        let mut value = json!({"document": "task/linker", "kind": "task", "slug": "linker",
                               "range_start": start, "range_end": end, "uri": uri});
        if let Some(error) = error {
            value["error"] = Value::from(error);
        }
        value
    };
    let messages: std::collections::HashMap<String, String> =
        refused_corpus().into_iter().collect();
    let message = |uri: &str| Some(messages[uri].clone());
    let change = format!("rdm:change/{CHANGE_SHA}");
    let refused =
        |start: usize, end: usize, uri: &str| diagnostic(start, end, uri, message(uri).as_deref());
    let expected_diagnostics = vec![
        refused(393, 405, "rdm:src"),
        refused(408, 421, "rdm:src/"),
        refused(424, 441, "rdm:src@main"),
        refused(444, 467, "rdm:src@abc1234#L1"),
        refused(470, 487, "rdm:src/a#Lx"),
        refused(490, 510, "rdm:src/a#L5-L2"),
        refused(513, 569, &change),
        refused(572, 611, "rdm:src/docs/guide.md#Some-Heading"),
        refused(614, 646, "rdm:src/a/b.rs#some-heading"),
        refused(649, 676, "rdm:src/docs/guide.md#"),
        refused(679, 712, "rdm:src@abc1234#some-heading"),
        diagnostic(715, 732, "rdm:roadmap/", None),
        diagnostic(735, 754, "rdm:phase/auth", None),
        diagnostic(757, 774, "rdm:task/a/b", None),
        diagnostic(777, 794, "rdm:widget/x", None),
    ];
    let expected = json!({
        "links_checked": 15,
        "code_links_checked": 4,
        "commit_links_checked": 1,
        "dangling": [
            dangling(33, 54, "rdm:roadmap/nope"),
            dangling(57, 77, "rdm:roadmap/old"),
            dangling(140, 161, "rdm:phase/auth/9"),
            dangling(164, 185, "rdm:phase/nope/1"),
            dangling(206, 224, "rdm:task/nope"),
        ],
        "diagnostics": expected_diagnostics,
        "missing_at_rev": [],
        "missing_headings": [],
        "unresolved_commits": [],
        "path_verification_skipped": "not inside a source-repo checkout",
        "broken": true
    });

    for scope in [None, Some("task/linker")] {
        let mut args = vec!["link", "check", "--format", "json"];
        if let Some(on) = scope {
            args.extend(["--on", on]);
        }
        let mut cmd = rdm_in(plan.path(), &args);
        cmd.current_dir(nongit.path());
        let mut json = json_stdout(&mut cmd);
        cmd.assert().failure().code(1);
        for diagnostic in json["diagnostics"].as_array_mut().unwrap() {
            let uri = diagnostic["uri"].as_str().unwrap().to_string();
            if REFUSED_WITH_NEW_MESSAGE.contains(&uri.as_str()) {
                let error = diagnostic.as_object_mut().unwrap().remove("error");
                assert!(
                    error
                        .as_ref()
                        .and_then(Value::as_str)
                        .is_some_and(|e| !e.is_empty()),
                    "{uri}: {error:?}"
                );
            }
        }
        let mut wanted = expected.clone();
        if let Some(on) = scope {
            wanted["on"] = Value::from(on);
        }
        assert_eq!(json, wanted, "scope {scope:?}");
    }

    let change_ref = format!("change/{CHANGE_SHA}");
    let no_document = format!(
        "'{change_ref}' names commits in the source repository, not a document in the plan repo — its comment anchors resolve through `rdm review show`, and its code is linked with rdm:src/<path>@<sha>"
    );
    for args in [
        vec!["link", "check", "--on", change_ref.as_str()],
        vec!["link", "list", "--on", change_ref.as_str()],
    ] {
        let out = rdm_in(plan.path(), &args)
            .assert()
            .failure()
            .code(1)
            .get_output()
            .stderr
            .clone();
        assert_eq!(
            String::from_utf8(out).unwrap(),
            format!("error: {no_document}\n"),
            "{args:?}"
        );
    }
}

/// A source repository whose `topic` branch is one commit ahead of `main`.
fn source_repo_with_topic() -> TempDir {
    let dir = TempDir::new().unwrap();
    let p = dir.path();
    git(p, &["init", "-b", "main"]);
    std::fs::write(p.join("f"), "a\n").unwrap();
    git(p, &["add", "."]);
    git(p, &["commit", "-m", "base"]);
    git(p, &["checkout", "-b", "topic"]);
    std::fs::write(p.join("f"), "b\n").unwrap();
    git(p, &["commit", "-am", "topic"]);
    dir
}

#[test]
fn backlinks_find_every_reference_form_as_before() {
    use serde_json::json;
    let plan = link_corpus_repo();
    let source = source_repo_with_topic();
    set_project_source(plan.path(), "demo", &source.path().to_string_lossy());
    for (phase, body) in [
        ("1", "See [one](rdm:phase/auth/1)."),
        ("2", "See [design](rdm:phase/auth/phase-1-design)."),
    ] {
        rdm_in(
            plan.path(),
            &[
                "phase",
                "update",
                phase,
                "--body",
                body,
                "--no-edit",
                "--roadmap",
                "auth",
            ],
        )
        .assert()
        .success();
    }
    let started = rdm_in(
        plan.path(),
        &[
            "review",
            "start",
            "--on",
            "change/HEAD",
            "--implements",
            "plan/p",
            "--no-edit",
        ],
    )
    .current_dir(source.path())
    .env("RDM_REVIEW_AUTHOR", "tester")
    .assert()
    .success()
    .get_output()
    .stdout
    .clone();
    let started = String::from_utf8(started).unwrap();
    let review = started.split('\'').nth(1).unwrap().to_string();

    let expected = json!([
        {"document": "phase/auth/build", "kind": "phase", "roadmap": "auth", "stem": "build",
         "range_start": 4, "range_end": 43},
        {"document": "phase/auth/design", "kind": "phase", "roadmap": "auth", "stem": "design",
         "range_start": 4, "range_end": 27},
        {"document": "plan/p", "kind": "plan", "slug": "p", "field": "implements"},
        {"document": format!("review/{review}"), "kind": "review", "id": review,
         "comment": null, "field": "implements", "via": "rdm:plan/p"},
    ]);
    for target in ["phase/auth/1", "phase/auth/phase-1-design"] {
        let json = json_stdout(&mut rdm_in(
            plan.path(),
            &["backlinks", target, "--format", "json"],
        ));
        assert_eq!(json, expected, "{target}");
    }

    let change_ref = format!("change/{CHANGE_SHA}");
    let out = rdm_in(plan.path(), &["backlinks", &change_ref])
        .assert()
        .failure()
        .code(1)
        .get_output()
        .clone();
    assert!(out.stdout.is_empty(), "{out:?}");
    assert_eq!(
        String::from_utf8(out.stderr).unwrap(),
        format!(
            "error: '{change_ref}' names commits in the source repository, not a document in the plan repo — its comment anchors resolve through `rdm review show`, and its code is linked with rdm:src/<path>@<sha>\n"
        )
    );
}

#[test]
fn review_and_run_links_resolve_and_check_as_documents() {
    use serde_json::json;
    let plan = link_corpus_repo();
    let p = plan.path();
    let review = rdm_in(
        p,
        &[
            "review",
            "start",
            "--on",
            "task/t",
            "--author",
            "tester",
            "--no-edit",
            "--format",
            "json",
        ],
    )
    .assert()
    .success()
    .get_output()
    .stdout
    .clone();
    let review: Value = serde_json::from_slice(&review).unwrap();
    let review_id = review["id"].as_str().unwrap().to_string();
    let run_id = "2026-01-01-0000-abcd";
    let runs = p.join("projects/demo/runs");
    std::fs::create_dir_all(&runs).unwrap();
    std::fs::write(
        runs.join(format!("{run_id}.md")),
        "---\nid: 2026-01-01-0000-abcd\n---\n",
    )
    .unwrap();

    let item = |path: String, exists: bool| json!({"kind": "item", "path": path, "exists": exists});
    for (uri, expected) in [
        (
            format!("rdm:review/{review_id}"),
            json!({
                "kind": "item",
                "path": format!("projects/demo/reviews/{review_id}.md"),
                "exists": true,
                "reviewed": "task/t",
            }),
        ),
        (
            "rdm:review/nope".to_string(),
            item("projects/demo/reviews/nope.md".to_string(), false),
        ),
        (
            format!("rdm:run/{run_id}"),
            item(format!("projects/demo/runs/{run_id}.md"), true),
        ),
        (
            "rdm:run/nope".to_string(),
            item("projects/demo/runs/nope.md".to_string(), false),
        ),
    ] {
        let json = json_stdout(&mut rdm_in(
            p,
            &["link", "resolve", &uri, "--format", "json"],
        ));
        assert_eq!(json, expected, "{uri}");
    }

    let body = format!(
        "Links:\n- [r](rdm:review/{review_id})\n- [x](rdm:review/nope)\n- [u](rdm:run/{run_id})\n- [y](rdm:run/nope)\n"
    );
    create_task(p, "linker", "Linker", &body);
    let nongit = TempDir::new().unwrap();
    let mut cmd = rdm_in(
        p,
        &["link", "check", "--on", "task/linker", "--format", "json"],
    );
    cmd.current_dir(nongit.path());
    let json = json_stdout(&mut cmd);
    cmd.assert().failure().code(1);
    assert_eq!(json["links_checked"], 4);
    assert_eq!(json["diagnostics"], json!([]));
    let dangling: Vec<&str> = json["dangling"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["target"].as_str().unwrap())
        .collect();
    assert_eq!(dangling, vec!["review/nope", "run/nope"]);
}

/// Starts a review on `task/t` in `plan` and returns its id.
fn start_review_on_t(plan: &Path) -> String {
    let review = json_stdout(&mut rdm_in(
        plan,
        &[
            "review",
            "start",
            "--on",
            "task/t",
            "--author",
            "tester",
            "--no-edit",
            "--format",
            "json",
        ],
    ));
    review["id"].as_str().unwrap().to_string()
}

#[test]
fn resolve_reports_where_an_anchored_review_comment_is() {
    let plan = init_plan_repo();
    let p = plan.path();
    create_task(p, "t", "T", "Fix the login page soon.");
    let review = start_review_on_t(p);
    rdm_in(
        p,
        &[
            "review",
            "comment",
            &review,
            "--quote",
            "the login page",
            "--body",
            "Which one?",
            "--no-edit",
        ],
    )
    .assert()
    .success();

    let show = json_stdout(&mut rdm_in(
        p,
        &["review", "show", &review, "--format", "json"],
    ));
    let uri = format!("rdm:review/{review}#c1");
    let link = json_stdout(&mut rdm_in(
        p,
        &["link", "resolve", &uri, "--format", "json"],
    ));
    assert_eq!(link["exists"], true);
    assert_eq!(link["reviewed"], "task/t");
    let comment = &link["comment"];
    assert_eq!(comment["id"], 1);
    assert_eq!(comment["resolution"], show["comments"][0]["resolution"]);
    assert_eq!(comment["resolution"]["state"], "resolved");
    let start = comment["resolution"]["range_start"].as_u64().unwrap();
    let end = comment["resolution"]["range_end"].as_u64().unwrap();
    assert_eq!(end - start, "the login page".len() as u64);

    assert_eq!(
        stdout_of(p, &["link", "resolve", &uri]),
        format!(
            "Kind: item\nPath: projects/demo/reviews/{review}.md\nExists: yes\nReviews: task/t\n\
             Comment: 1: resolved {start}..{end}\n"
        )
    );
}

#[test]
fn backlinks_take_a_document_of_any_registered_kind() {
    use serde_json::json;
    let plan = init_plan_repo();
    let p = plan.path();
    let run_id = "2026-01-01-0000-abcd";
    let runs = p.join("projects/demo/runs");
    std::fs::create_dir_all(&runs).unwrap();
    std::fs::write(
        runs.join(format!("{run_id}.md")),
        "---\nid: 2026-01-01-0000-abcd\nproject: demo\ndriver: dispatch-phase\ntask: citing\nstatus: closed\nstarted: 2026-01-01T00:00:00Z\nended: 2026-01-01T00:30:00Z\nstop_reason: done\n---\n",
    )
    .unwrap();
    let link = format!("[run](rdm:run/{run_id})");
    create_task(p, "citing", "Citing", &link);
    let entries = json_stdout(&mut rdm_in(
        p,
        &["backlinks", &format!("run/{run_id}"), "--format", "json"],
    ));
    assert_eq!(
        entries,
        json!([{
            "document": "task/citing", "kind": "task", "slug": "citing",
            "range_start": 0, "range_end": link.len(),
        }])
    );

    // A document that is not there has none, whatever its kind.
    for missing in ["review/nope", "run/nope", "task/nope"] {
        assert_eq!(
            stdout_of(p, &["backlinks", missing]),
            stdout_of(p, &["backlinks", "task/nope"]).replace("task/nope", missing)
        );
    }

    let output = rdm_in(p, &["backlinks", "review/r1#c1"])
        .assert()
        .failure()
        .get_output()
        .stderr
        .clone();
    let stderr = String::from_utf8(output).unwrap();
    assert!(stderr.contains("use review/r1,"), "{stderr}");
}

// --- Pin: backlink and link-listing output before the edge table ---

/// The run record [`edge_corpus_repo`] writes by hand.
const EDGE_RUN_ID: &str = "2026-01-01-0000-abcd";

/// A plan repo holding every reference source the edge table reads, and
/// two it must not turn into backlinks (`infra`'s `dependencies` and `p`'s
/// `supersedes`):
///
/// - roadmap `auth` (body links `rdm:task/t`) with phases `design`, number 1
///   (links `rdm:task/t` twice and `rdm:phase/auth/2`) and `build`, number 2
///   (links `rdm:phase/auth/1`);
/// - roadmap `infra`, whose `dependencies` names `auth`;
/// - task `t` (links `rdm:phase/auth/phase-1-design` and the malformed
///   `rdm:phase/auth`), and task `u`, carrying an undeclared top-level
///   `see_also: rdm:phase/auth/1` and a nested `extra: {refs: [rdm:task/t]}`,
///   each a backlink under its top-level key;
/// - plan `q` (implements `task/t`) and plan `p` (implements `phase/auth/1`,
///   supersedes `q`, body links `rdm:task/t`);
/// - a review on `task/t` whose summary links `rdm:phase/auth/1`, comment 1
///   links `rdm:phase/auth/phase-1-design` and comment 2 links `rdm:task/t`;
/// - a run record whose body links `rdm:task/t`: a run is a registered kind
///   like the others, so it is a backlink.
///
/// Returns the repo and the review's id.
fn edge_corpus_repo() -> (TempDir, String) {
    let plan = init_plan_repo();
    let p = plan.path();
    let ok = |args: &[&str]| {
        rdm_in(p, args).assert().success();
    };
    ok(&[
        "roadmap",
        "create",
        "auth",
        "--title",
        "Auth",
        "--body",
        "Needs [t](rdm:task/t).",
        "--no-edit",
    ]);
    for (number, slug, body) in [
        (
            "1",
            "design",
            "Do [t](rdm:task/t), then [t again](rdm:task/t), before [build](rdm:phase/auth/2).",
        ),
        ("2", "build", "After [design](rdm:phase/auth/1)."),
    ] {
        ok(&[
            "phase",
            "create",
            slug,
            "--title",
            slug,
            "--number",
            number,
            "--body",
            body,
            "--no-edit",
            "--roadmap",
            "auth",
        ]);
    }
    ok(&[
        "roadmap",
        "create",
        "infra",
        "--title",
        "Infra",
        "--body",
        "Infra.",
        "--no-edit",
    ]);
    ok(&["roadmap", "depend", "infra", "--on", "auth"]);
    create_task(
        p,
        "t",
        "T",
        "See [design](rdm:phase/auth/phase-1-design) and [bad](rdm:phase/auth).",
    );
    create_task(p, "u", "U", "No links.");
    let task_u = p.join("projects/demo/tasks/u.md");
    let text = std::fs::read_to_string(&task_u).unwrap();
    let text = text.replacen(
        "\n---\n",
        "\nsee_also: rdm:phase/auth/1\nextra:\n  refs:\n  - rdm:task/t\n---\n",
        1,
    );
    std::fs::write(&task_u, text).unwrap();
    ok(&[
        "plan",
        "create",
        "q",
        "--title",
        "Q",
        "--implements",
        "task/t",
        "--body",
        "Older.",
        "--no-edit",
    ]);
    ok(&[
        "plan",
        "create",
        "p",
        "--title",
        "P",
        "--implements",
        "phase/auth/1",
        "--supersedes",
        "plan/q",
        "--body",
        "Covers [t](rdm:task/t).",
        "--no-edit",
    ]);
    let started = rdm_in(
        p,
        &[
            "review",
            "start",
            "--on",
            "task/t",
            "--author",
            "tester",
            "--body",
            "Summary: [design](rdm:phase/auth/1).",
            "--no-edit",
            "--format",
            "json",
        ],
    )
    .assert()
    .success()
    .get_output()
    .stdout
    .clone();
    let started: Value = serde_json::from_slice(&started).unwrap();
    let review = started["id"].as_str().unwrap().to_string();
    for body in [
        "First: [design](rdm:phase/auth/phase-1-design).",
        "Second: [t](rdm:task/t).",
    ] {
        ok(&["review", "comment", &review, "--body", body, "--no-edit"]);
    }
    let runs = p.join("projects/demo/runs");
    std::fs::create_dir_all(&runs).unwrap();
    std::fs::write(
        runs.join(format!("{EDGE_RUN_ID}.md")),
        format!(
            "---\nid: {EDGE_RUN_ID}\nproject: demo\ndriver: dispatch-phase\ntask: t\nstatus: closed\nstarted: 2026-01-01T00:00:00Z\n---\nFor [t](rdm:task/t).\n"
        ),
    )
    .unwrap();
    (plan, review)
}

/// `rdm <args>`'s stdout against `plan`, asserting success.
fn stdout_of(plan: &Path, args: &[&str]) -> String {
    let out = rdm_in(plan, args)
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    String::from_utf8(out).unwrap()
}

/// The rows of a table `rdm` printed as text, under its header, each with
/// its cells' padding collapsed to one space — or, for an empty table, its
/// one line.
fn table_rows(text: &str) -> Vec<String> {
    let lines: Vec<&str> = text.lines().collect();
    let rows = if lines.len() == 1 {
        &lines[..]
    } else {
        &lines[1..]
    };
    rows.iter()
        .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect()
}

#[test]
fn backlinks_list_every_referring_document_as_before() {
    use serde_json::json;
    let (plan, review) = edge_corpus_repo();
    let p = plan.path();

    let design = json!([
        {"document": "phase/auth/build", "kind": "phase", "roadmap": "auth", "stem": "build",
         "range_start": 6, "range_end": 32},
        {"document": "task/t", "kind": "task", "slug": "t", "range_start": 4, "range_end": 43},
        {"document": "task/u", "kind": "task", "slug": "u", "field": "see_also"},
        {"document": "plan/p", "kind": "plan", "slug": "p", "field": "implements"},
        {"document": format!("review/{review}"), "kind": "review", "id": review,
         "comment": null, "range_start": 9, "range_end": 35},
        {"document": format!("review/{review}#comment-1"), "kind": "review", "id": review,
         "comment": 1, "range_start": 7, "range_end": 46},
    ]);
    let design_text = vec![
        "phase phase/auth/build body".to_string(),
        "task task/t body".to_string(),
        "task task/u see_also".to_string(),
        "plan plan/p implements".to_string(),
        format!("review review/{review} body"),
        format!("review review/{review}#comment-1 body"),
    ];
    let none = || vec!["No backlinks found.".to_string()];
    let cases = [
        ("phase/auth/1", design.clone(), design_text.clone()),
        ("phase/auth/phase-1-design", design, design_text),
        (
            "phase/auth/2",
            json!([
                {"document": "phase/auth/design", "kind": "phase", "roadmap": "auth",
                 "stem": "design", "range_start": 55, "range_end": 80},
            ]),
            vec!["phase phase/auth/design body".to_string()],
        ),
        (
            "task/t",
            json!([
                {"document": "roadmap/auth", "kind": "roadmap", "roadmap": "auth",
                 "range_start": 6, "range_end": 21},
                {"document": "phase/auth/design", "kind": "phase", "roadmap": "auth",
                 "stem": "design", "range_start": 3, "range_end": 18},
                {"document": "phase/auth/design", "kind": "phase", "roadmap": "auth",
                 "stem": "design", "range_start": 25, "range_end": 46},
                {"document": "task/u", "kind": "task", "slug": "u", "field": "extra"},
                {"document": "plan/p", "kind": "plan", "slug": "p",
                 "range_start": 7, "range_end": 22},
                {"document": "plan/q", "kind": "plan", "slug": "q", "field": "implements"},
                {"document": format!("review/{review}#comment-2"), "kind": "review",
                 "id": review, "comment": 2, "range_start": 8, "range_end": 23},
                {"document": format!("run/{EDGE_RUN_ID}"), "kind": "run", "run": EDGE_RUN_ID,
                 "range_start": 4, "range_end": 19},
            ]),
            vec![
                "roadmap roadmap/auth body".to_string(),
                "phase phase/auth/design body".to_string(),
                "phase phase/auth/design body".to_string(),
                "task task/u extra".to_string(),
                "plan plan/p body".to_string(),
                "plan plan/q implements".to_string(),
                format!("review review/{review}#comment-2 body"),
                format!("run run/{EDGE_RUN_ID} body"),
            ],
        ),
        ("plan/q", json!([]), none()),
        ("roadmap/auth", json!([]), none()),
    ];
    for (target, json, text) in cases {
        assert_eq!(
            json_stdout(&mut rdm_in(p, &["backlinks", target, "--format", "json"])),
            json,
            "{target}"
        );
        assert_eq!(
            table_rows(&stdout_of(p, &["backlinks", target])),
            text,
            "{target}"
        );
    }
}

#[test]
fn list_reports_each_documents_outgoing_links_as_before() {
    use serde_json::json;
    let (plan, _review) = edge_corpus_repo();
    let p = plan.path();
    let item =
        |uri: &str, path: &str| json!({"uri": uri, "kind": "item", "path": path, "exists": true});
    let to_t = || item("rdm:task/t", "projects/demo/tasks/t.md");
    let t_row = || "rdm:task/t item yes projects/demo/tasks/t.md".to_string();
    let cases = [
        ("roadmap/auth", json!([to_t()]), vec![t_row()]),
        (
            "phase/auth/1",
            json!([
                to_t(),
                to_t(),
                item("rdm:phase/auth/2", "projects/demo/roadmaps/auth/build.md"),
            ]),
            vec![
                t_row(),
                t_row(),
                "rdm:phase/auth/2 item yes projects/demo/roadmaps/auth/build.md".to_string(),
            ],
        ),
        (
            "task/t",
            json!([item(
                "rdm:phase/auth/phase-1-design",
                "projects/demo/roadmaps/auth/design.md"
            )]),
            vec![
                "rdm:phase/auth/phase-1-design item yes projects/demo/roadmaps/auth/design.md"
                    .to_string(),
            ],
        ),
        ("task/u", json!([]), vec!["No outgoing links.".to_string()]),
        ("plan/p", json!([to_t()]), vec![t_row()]),
    ];
    for (target, json, text) in cases {
        assert_eq!(
            json_stdout(&mut rdm_in(
                p,
                &["link", "list", "--on", target, "--format", "json"]
            )),
            json,
            "{target}"
        );
        assert_eq!(
            table_rows(&stdout_of(p, &["link", "list", "--on", target])),
            text,
            "{target}"
        );
    }
}

// --- source port pins (document-kernel phase 6): `link check`'s path and
// commit verification answers, by entry kind, recorded before the
// verification moves onto the read-only source port ---

/// A source repository holding one of every entry kind `link check` and
/// change-review anchoring tell apart, with `main` checked out.
///
/// `main`'s commit holds `src/lib.rs`, `src/dir/a.rs`, a non-UTF-8 `bin.dat`,
/// a file literally named `src/a*.rs`, `gone.rs`, a file `turned`, and a
/// gitlink `vendor/lib` (whose commit is never in this repository). `topic`
/// is one commit off `main` that edits `src/lib.rs`, deletes `gone.rs`, and
/// turns `turned` into a directory.
fn entry_kinds_source() -> TempDir {
    let dir = TempDir::new().unwrap();
    let p = dir.path();
    git(p, &["init", "-b", "main"]);
    std::fs::create_dir_all(p.join("src/dir")).unwrap();
    std::fs::write(
        p.join("src/lib.rs"),
        "fn one() {}\nfn two() {}\nfn three() {}\n",
    )
    .unwrap();
    std::fs::write(p.join("src/dir/a.rs"), "fn a() {}\n").unwrap();
    std::fs::write(p.join("bin.dat"), [0x00_u8, 0xff]).unwrap();
    std::fs::write(p.join("src/a*.rs"), "glob\n").unwrap();
    std::fs::write(p.join("gone.rs"), "gone\n").unwrap();
    std::fs::write(p.join("turned"), "turned\n").unwrap();
    git(p, &["add", "-A"]);
    git(
        p,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("160000,{},vendor/lib", "a".repeat(40)),
        ],
    );
    git(p, &["commit", "-m", "base"]);
    git(p, &["checkout", "-b", "topic"]);
    std::fs::write(
        p.join("src/lib.rs"),
        "fn one() {}\nfn two_renamed() {}\nfn three() {}\n",
    )
    .unwrap();
    git(p, &["rm", "-q", "gone.rs", "turned"]);
    std::fs::create_dir_all(p.join("turned")).unwrap();
    std::fs::write(p.join("turned/inner"), "inner\n").unwrap();
    git(p, &["add", "src/lib.rs", "turned/inner"]);
    git(p, &["commit", "-m", "topic"]);
    git(p, &["checkout", "main"]);
    dir
}

/// Creates task `slug` whose body is a Markdown list — passed as `--body=…`,
/// since a body starting with `- ` would otherwise parse as a flag.
fn create_list_task(plan: &Path, slug: &str, body: &str) {
    rdm_in(
        plan,
        &[
            "task",
            "create",
            slug,
            "--title",
            slug,
            &format!("--body={body}"),
            "--no-edit",
        ],
    )
    .assert()
    .success();
}

/// Runs `rdm link check` from `cwd` in `--format json` and the default
/// format, returning `(exit code, json, text)`.
fn link_check_both(plan: &Path, cwd: &Path, on: Option<&str>) -> (i32, Value, String) {
    let mut args = vec!["link", "check"];
    if let Some(on) = on {
        args.extend(["--on", on]);
    }
    let mut json_args = args.clone();
    json_args.extend(["--format", "json"]);
    let json_out = rdm_in(plan, &json_args).current_dir(cwd).output().unwrap();
    let text_out = rdm_in(plan, &args).current_dir(cwd).output().unwrap();
    assert_eq!(json_out.status.code(), text_out.status.code());
    let json: Value = serde_json::from_slice(&json_out.stdout)
        .unwrap_or_else(|e| panic!("{e}: {}", String::from_utf8_lossy(&json_out.stdout)));
    (
        json_out.status.code().unwrap(),
        json,
        String::from_utf8(text_out.stdout).unwrap(),
    )
}

fn missing_finding(slug: &str, start: usize, end: usize, path: &str, rev: &str) -> Value {
    serde_json::json!({"document": format!("task/{slug}"), "kind": "task", "slug": slug,
                       "range_start": start, "range_end": end, "path": path, "rev": rev})
}

/// `expected`, a `link check` report, with no missing heading unless it
/// names some, and with `broken` as the findings say.
fn with_broken(mut expected: Value) -> Value {
    if expected.get("missing_headings").is_none() {
        expected["missing_headings"] = serde_json::json!([]);
    }
    let broken = [
        "dangling",
        "diagnostics",
        "missing_at_rev",
        "missing_headings",
    ]
    .iter()
    .any(|key| !expected[key].as_array().unwrap().is_empty());
    expected["broken"] = Value::Bool(broken);
    expected
}

#[test]
fn check_verifies_code_and_commit_links_by_entry_kind_as_before() {
    use serde_json::json;
    let src = entry_kinds_source();
    let plan = init_plan_repo();
    set_project_source(plan.path(), "demo", &src.path().to_string_lossy());
    let full = String::from_utf8(git(src.path(), &["rev-parse", "main"]).stdout)
        .unwrap()
        .trim()
        .to_string();
    let zeros = "0".repeat(40);
    let body = format!(
        "- [a](rdm:src/src/lib.rs)\n\
         - [b](rdm:src/src/lib.rs@HEAD)\n\
         - [c](rdm:src/src/dir@HEAD)\n\
         - [d](rdm:src/src/dir/@HEAD)\n\
         - [e](rdm:src/vendor/lib@HEAD)\n\
         - [f](rdm:src/bin.dat@HEAD)\n\
         - [g](rdm:src/src/a*.rs@HEAD)\n\
         - [h](rdm:src/never.rs@HEAD)\n\
         - [i](rdm:src/gone.rs@topic)\n\
         - [j](rdm:src/src/lib.rs@{zeros})\n\
         - [k](rdm:src@{full})\n\
         - [l](rdm:src@{short})\n\
         - [m](rdm:src@deadbeefdeadbeefdeadbeef)",
        short = &full[..7]
    );
    create_list_task(plan.path(), "kinds", &body);

    let expected = with_broken(json!({
        "links_checked": 13,
        "code_links_checked": 10,
        "commit_links_checked": 3,
        "dangling": [],
        "diagnostics": [],
        "missing_at_rev": [
            missing_finding("kinds", 116, 144, "vendor/lib", "HEAD"),
            missing_finding("kinds", 205, 231, "never.rs", "HEAD"),
            missing_finding("kinds", 234, 260, "gone.rs", "topic"),
        ],
        "unresolved_commits": [
            {"document": "task/kinds", "kind": "task", "slug": "kinds",
             "range_start": 409, "range_end": 446,
             "uri": "rdm:src@deadbeefdeadbeefdeadbeef", "rev": "deadbeefdeadbeefdeadbeef"}
        ]
    }));
    let expected_text = "project: 13 link(s) checked (10 code link(s), 3 commit link(s)).\n\n\
## Missing at revision\n\n\
Document    Path        Rev\n\
task/kinds  vendor/lib  HEAD\n\
task/kinds  never.rs    HEAD\n\
task/kinds  gone.rs     topic\n\n\
## Unresolved commits (reported, not failing)\n\n\
Document    Link                              Rev\n\
task/kinds  rdm:src@deadbeefdeadbeefdeadbeef  deadbeefdeadbeefdeadbeef\n\n\
3 problem(s) found.\n";
    for cwd in [src.path().to_path_buf(), src.path().join("src")] {
        let (code, json, text) = link_check_both(plan.path(), &cwd, None);
        assert_eq!(code, 1, "{}", cwd.display());
        assert_eq!(json, expected, "{}", cwd.display());
        assert_eq!(text, expected_text, "{}", cwd.display());
    }
}

/// Writes `source: { repo, default_branch }` into `project.md`, replacing any
/// `source:` block [`set_project_source`] wrote.
fn set_project_source_with_default_branch(plan: &Path, repo: &str, branch: &str) {
    let path = plan.join("projects").join("demo").join("project.md");
    let content = std::fs::read_to_string(&path).unwrap();
    let kept: Vec<&str> = content
        .lines()
        .filter(|l| !l.starts_with("source:") && !l.starts_with("  repo:"))
        .collect();
    std::fs::write(&path, format!("{}\n", kept.join("\n"))).unwrap();
    let content = std::fs::read_to_string(&path).unwrap();
    let rest = content.strip_prefix("---\n").expect("frontmatter open");
    let end = rest.find("\n---").expect("frontmatter close");
    let (frontmatter, tail) = rest.split_at(end);
    std::fs::write(
        &path,
        format!(
            "---\n{frontmatter}\nsource:\n  repo: \"{repo}\"\n  default_branch: \"{branch}\"{tail}"
        ),
    )
    .unwrap();
}

#[test]
fn check_with_a_project_default_branch_verifies_unpinned_links_there_as_before() {
    use serde_json::json;
    let src = entry_kinds_source();
    let plan = init_plan_repo();
    let repo = src.path().to_string_lossy().to_string();
    set_project_source(plan.path(), "demo", &repo);
    create_list_task(plan.path(), "unpinned", "- [g](rdm:src/gone.rs)");

    let (code, json, text) = link_check_both(plan.path(), src.path(), None);
    assert_eq!(code, 0);
    assert_eq!(
        json,
        with_broken(json!({
            "links_checked": 1,
            "code_links_checked": 1,
            "commit_links_checked": 0,
            "dangling": [],
            "diagnostics": [],
            "missing_at_rev": [],
            "unresolved_commits": []
        }))
    );
    assert_eq!(
        text,
        "project: 1 link(s) checked (1 code link(s), 0 commit link(s)).\n\n\
         All links resolve cleanly.\n"
    );

    set_project_source_with_default_branch(plan.path(), &repo, "topic");
    let (code, json, text) = link_check_both(plan.path(), src.path(), None);
    assert_eq!(code, 1);
    assert_eq!(
        json,
        with_broken(json!({
            "links_checked": 1,
            "code_links_checked": 1,
            "commit_links_checked": 0,
            "dangling": [],
            "diagnostics": [],
            "missing_at_rev": [missing_finding("unpinned", 2, 22, "gone.rs", "topic")],
            "unresolved_commits": []
        }))
    );
    assert_eq!(
        text,
        "project: 1 link(s) checked (1 code link(s), 0 commit link(s)).\n\n\
         ## Missing at revision\n\n\
         Document       Path     Rev\n\
         task/unpinned  gone.rs  topic\n\n\
         1 problem(s) found.\n"
    );
}

/// A source repository whose `docs/guide.md` gains the heading `Later` in
/// its second commit, and the SHA of its first.
fn guide_source() -> (TempDir, String) {
    let dir = TempDir::new().unwrap();
    let p = dir.path();
    git(p, &["init", "-b", "main"]);
    std::fs::create_dir_all(p.join("docs")).unwrap();
    std::fs::write(
        p.join("docs/guide.md"),
        "# Guide\n\n## Some Heading\n\ntext\n",
    )
    .unwrap();
    git(p, &["add", "."]);
    git(p, &["commit", "-m", "base"]);
    let first = String::from_utf8(git(p, &["rev-parse", "HEAD"]).stdout).unwrap();
    std::fs::write(
        p.join("docs/guide.md"),
        "# Guide\n\n## Some Heading\n\ntext\n\n## Later\n",
    )
    .unwrap();
    git(p, &["commit", "-am", "later"]);
    (dir, first.trim().to_string())
}

#[test]
fn check_looks_for_a_linked_heading_in_the_file_at_the_links_revision() {
    let (src, first) = guide_source();
    let plan = init_plan_repo();
    set_project_source(plan.path(), "demo", &src.path().to_string_lossy());
    for (slug, uri) in [
        ("present", "rdm:src/docs/guide.md#some-heading".to_string()),
        ("absent", "rdm:src/docs/guide.md#no-such".to_string()),
        ("later", "rdm:src/docs/guide.md#later".to_string()),
        ("early", format!("rdm:src/docs/guide.md@{first}#later")),
    ] {
        create_task(plan.path(), slug, slug, &format!("See [it]({uri})."));
    }

    for slug in ["present", "later"] {
        let on = format!("task/{slug}");
        let (code, json, text) = link_check_both(plan.path(), src.path(), Some(&on));
        assert_eq!(code, 0, "{slug}: {text}");
        assert_eq!(json["missing_headings"], serde_json::json!([]), "{slug}");
        assert!(json.get("path_verification_skipped").is_none(), "{json}");
    }

    let (code, json, text) = link_check_both(plan.path(), src.path(), Some("task/absent"));
    assert_eq!(code, 1);
    let missing = json["missing_headings"].as_array().unwrap();
    assert_eq!(missing.len(), 1, "{json}");
    assert_eq!(missing[0]["document"], "task/absent");
    assert_eq!(missing[0]["path"], "docs/guide.md");
    assert_eq!(missing[0]["heading"], "no-such");
    assert_eq!(json["missing_at_rev"], serde_json::json!([]));
    assert_eq!(json["broken"], true);
    assert!(
        text.lines()
            .any(|line| line.contains("docs/guide.md") && line.contains("no-such")),
        "{text}"
    );

    let (code, json, _) = link_check_both(plan.path(), src.path(), Some("task/early"));
    assert_eq!(code, 1);
    assert_eq!(json["missing_headings"][0]["heading"], "later");
    assert_eq!(json["missing_headings"][0]["rev"], first);

    // Outside the checkout nothing is read, and the report says so.
    let outside = TempDir::new().unwrap();
    let (code, json, _) = link_check_both(plan.path(), outside.path(), Some("task/absent"));
    assert_eq!(code, 0);
    assert_eq!(json["missing_headings"], serde_json::json!([]));
    assert_eq!(
        json["path_verification_skipped"],
        "not inside a source-repo checkout"
    );
}

#[test]
fn backlinks_of_a_heading_list_the_links_to_it_and_not_to_another() {
    let (src, _) = guide_source();
    let plan = init_plan_repo();
    set_project_source(plan.path(), "demo", &src.path().to_string_lossy());
    for (slug, heading) in [("first", "some-heading"), ("second", "later")] {
        let body = format!("See [it](rdm:src/docs/guide.md#{heading}).");
        create_task(plan.path(), slug, slug, &body);
    }
    let backlinks = |heading: &str| {
        let target = format!("src/docs/guide.md#{heading}");
        rdm_in(
            plan.path(),
            &["backlinks", target.as_str(), "--format", "json"],
        )
    };

    let json = json_stdout(&mut backlinks("some-heading"));
    let entries = json.as_array().unwrap();
    assert_eq!(entries.len(), 1, "{json}");
    assert_eq!(entries[0]["document"], "task/first");
    assert_eq!(entries[0]["heading"], "some-heading");
    assert_eq!(entries[0]["level"], "heading");

    backlinks("no-such")
        .assert()
        .failure()
        .stderr(predicate::str::contains("'docs/guide.md'"))
        .stderr(predicate::str::contains("'#no-such'"));
}

#[test]
fn check_reads_non_canonical_link_paths_as_before() {
    use serde_json::json;
    let src = entry_kinds_source();
    let plan = init_plan_repo();
    set_project_source(plan.path(), "demo", &src.path().to_string_lossy());
    create_list_task(
        plan.path(),
        "noncanon",
        "- [a](rdm:src/src//lib.rs@HEAD)\n\
         - [b](rdm:src/src/./lib.rs@HEAD)\n\
         - [c](rdm:src/src//a*.rs@HEAD)\n\
         - [d](rdm:src/./src/lib.rs@HEAD)\n\
         - [e](rdm:src/./dir/a.rs@HEAD)\n\
         - [f](rdm:src/../src/lib.rs@HEAD)\n\
         - [g](rdm:src/src//dir@HEAD)\n\
         - [h](rdm:src/src/./dir@HEAD)",
    );
    let common = [
        missing_finding("noncanon", 2, 31, "src//lib.rs", "HEAD"),
        missing_finding("noncanon", 34, 64, "src/./lib.rs", "HEAD"),
        missing_finding("noncanon", 67, 95, "src//a*.rs", "HEAD"),
    ];
    let mut from_root = common.to_vec();
    from_root.push(missing_finding("noncanon", 131, 159, "./dir/a.rs", "HEAD"));
    from_root.push(missing_finding(
        "noncanon",
        162,
        193,
        "../src/lib.rs",
        "HEAD",
    ));
    let mut from_src = common.to_vec();
    from_src.push(missing_finding("noncanon", 98, 128, "./src/lib.rs", "HEAD"));
    // A directory is held to the same spelling a file is.
    for missing in [&mut from_root, &mut from_src] {
        missing.push(missing_finding("noncanon", 196, 222, "src//dir", "HEAD"));
        missing.push(missing_finding("noncanon", 225, 252, "src/./dir", "HEAD"));
    }
    for (cwd, missing) in [
        (src.path().to_path_buf(), from_root),
        (src.path().join("src"), from_src),
    ] {
        let (code, json, _) = link_check_both(plan.path(), &cwd, Some("task/noncanon"));
        assert_eq!(code, 1, "{}", cwd.display());
        assert_eq!(
            json,
            with_broken(json!({
                "on": "task/noncanon",
                "links_checked": 8,
                "code_links_checked": 8,
                "commit_links_checked": 0,
                "dangling": [],
                "diagnostics": [],
                "missing_at_rev": missing,
                "unresolved_commits": []
            })),
            "{}",
            cwd.display()
        );
    }
}

/// A trailing-slash directory link is present whatever the directory holds
/// first, a submodule included.
#[test]
fn check_finds_a_directory_link_whose_first_entry_is_a_submodule() {
    use serde_json::json;
    let src = entry_kinds_source();
    let plan = init_plan_repo();
    set_project_source(plan.path(), "demo", &src.path().to_string_lossy());
    create_list_task(plan.path(), "vendored", "- [v](rdm:src/vendor/@HEAD)");
    for cwd in [src.path().to_path_buf(), src.path().join("src")] {
        let (code, json, _) = link_check_both(plan.path(), &cwd, Some("task/vendored"));
        assert_eq!(code, 0, "{}: {json}", cwd.display());
        assert_eq!(json["code_links_checked"], 1, "{}: {json}", cwd.display());
        assert_eq!(json["missing_at_rev"], json!([]), "{}", cwd.display());
    }
}

/// Paths are verified in a SHA-256 source repository too. Skipped where the
/// installed `git` has no SHA-256 support.
#[test]
fn check_reports_a_missing_path_in_a_sha256_source() {
    use serde_json::json;
    let src = TempDir::new().unwrap();
    let init = sandbox::git_test_support::git_command()
        .args(["init", "-b", "main", "--object-format=sha256"])
        .current_dir(src.path())
        .output()
        .unwrap();
    if !init.status.success() {
        return;
    }
    std::fs::create_dir(src.path().join("src")).unwrap();
    std::fs::write(src.path().join("src/lib.rs"), "fn lib() {}\n").unwrap();
    git(src.path(), &["add", "-A"]);
    git(src.path(), &["commit", "-m", "base"]);
    let plan = init_plan_repo();
    set_project_source(plan.path(), "demo", &src.path().to_string_lossy());
    create_list_task(
        plan.path(),
        "sha256",
        "- [a](rdm:src/src/lib.rs@HEAD)\n- [b](rdm:src/nope.txt@HEAD)",
    );
    let (code, json, text) = link_check_both(plan.path(), src.path(), None);
    assert_eq!(code, 1, "{text}");
    assert_eq!(
        json["missing_at_rev"],
        json!([missing_finding("sha256", 33, 59, "nope.txt", "HEAD")])
    );
}
