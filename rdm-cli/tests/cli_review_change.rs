//! Integration tests for `change/<sha>` reviews — the cross-repo review
//! target whose comment anchors live in the project's *source* repository
//! rather than in the plan repo.
//!
//! Every test drives the real `rdm` binary against a temp plan repo plus a
//! separate temp git source checkout, following `cli_link.rs`'s fixture
//! pattern.

use serde_json::Value;
use std::path::Path;
use tempfile::TempDir;

#[path = "common/sandbox.rs"]
mod sandbox;
use sandbox::git_test_support::{self, git};
use sandbox::rdm_with_host_git_config as rdm;

fn git_out(dir: &Path, args: &[&str]) -> String {
    String::from_utf8_lossy(&git(dir, args).stdout)
        .trim()
        .to_string()
}

/// A plan repo with a `demo` project, a roadmap `auth` with one phase, and
/// the source checkout configured as the project's `source.repo`.
fn init_plan_repo(source: &Path) -> TempDir {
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
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "create",
            "auth",
            "--title",
            "Auth",
            "--no-edit",
            "--project",
            "demo",
        ])
        .assert()
        .success();
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "phase",
            "create",
            "design",
            "--title",
            "Design",
            "--number",
            "1",
            "--no-edit",
            "--roadmap",
            "auth",
            "--project",
            "demo",
        ])
        .assert()
        .success();
    set_project_source(dir.path(), "demo", &source.to_string_lossy());
    dir
}

/// Hand-edits `project.md`'s frontmatter to add `source: { repo: … }` —
/// there is no CLI command to set it, so fixtures write the file directly,
/// exactly as `cli_link.rs` does.
///
/// Clears any existing block first, so calling this twice *replaces* the
/// configured source instead of writing a duplicate YAML key (which parses
/// as an error and would silently read back as "no source configured").
fn set_project_source(plan: &Path, project: &str, repo: &str) {
    clear_project_source(plan, project);
    let path = plan.join("projects").join(project).join("project.md");
    let content = std::fs::read_to_string(&path).unwrap();
    let rest = content.strip_prefix("---\n").expect("frontmatter open");
    let end = rest.find("\n---").expect("frontmatter close");
    let (frontmatter, tail) = rest.split_at(end);
    std::fs::write(
        &path,
        format!("---\n{frontmatter}\nsource:\n  repo: \"{repo}\"{tail}"),
    )
    .unwrap();
}

/// Removes the `source:` block [`set_project_source`] wrote, leaving the
/// project configuring no source repo at all.
fn clear_project_source(plan: &Path, project: &str) {
    let path = plan.join("projects").join(project).join("project.md");
    let content = std::fs::read_to_string(&path).unwrap();
    let kept: Vec<&str> = content
        .lines()
        .filter(|l| !l.starts_with("source:") && !l.starts_with("  repo:"))
        .collect();
    std::fs::write(&path, format!("{}\n", kept.join("\n"))).unwrap();
}

/// A git repository that is emphatically *not* the project's source: its own
/// `main`, its own single commit, and no `origin` remote.
fn init_unrelated_repo() -> TempDir {
    let dir = TempDir::new().unwrap();
    let p = dir.path();
    git(p, &["init", "-b", "main"]);
    std::fs::write(p.join("README.md"), "not the source repo\n").unwrap();
    git(p, &["add", "."]);
    git(p, &["commit", "-m", "unrelated"]);
    dir
}

const BASE_FILE: &str = "fn one() {}\nfn two() {}\nfn three() {}\n";
const HEAD_FILE: &str = "fn one() {}\nfn two_renamed() {}\nfn three() {}\n";

/// A source repo on `main` with one commit, then a `topic` branch whose tip
/// edits line 2 of `src/lib.rs`.
fn init_source_repo() -> TempDir {
    let dir = TempDir::new().unwrap();
    let p = dir.path();
    git(p, &["init", "-b", "main"]);
    std::fs::create_dir_all(p.join("src")).unwrap();
    std::fs::write(p.join("src/lib.rs"), BASE_FILE).unwrap();
    git(p, &["add", "."]);
    git(p, &["commit", "-m", "base"]);
    git(p, &["checkout", "-b", "topic"]);
    std::fs::write(p.join("src/lib.rs"), HEAD_FILE).unwrap();
    git(p, &["add", "."]);
    git(p, &["commit", "-m", "rename two"]);
    dir
}

fn start_change_review(plan: &Path, source: &Path, on: &str, extra: &[&str]) -> String {
    let mut cmd = rdm();
    cmd.arg("--root")
        .arg(plan)
        .args([
            "review",
            "start",
            "--on",
            on,
            "--no-edit",
            "--project",
            "demo",
        ])
        .args(extra)
        .current_dir(source);
    let out = cmd.assert().success().get_output().stdout.clone();
    let text = String::from_utf8_lossy(&out).to_string();
    text.split('\'')
        .nth(1)
        .unwrap_or_else(|| panic!("could not read a review id out of: {text}"))
        .to_string()
}

fn review_json(plan: &Path, source: &Path, id: &str) -> Value {
    let out = rdm()
        .arg("--root")
        .arg(plan)
        .args([
            "review",
            "show",
            id,
            "--format",
            "json",
            "--project",
            "demo",
        ])
        .current_dir(source)
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    serde_json::from_slice(&out).unwrap()
}

/// Creates a plan implementing `phase/auth/phase-1-design`, optionally
/// driving it to `approved` via an approving review.
fn create_plan(plan: &Path, slug: &str, approve: bool) {
    rdm()
        .arg("--root")
        .arg(plan)
        .args([
            "plan",
            "create",
            slug,
            "--title",
            "A plan",
            "--implements",
            "phase/auth/phase-1-design",
            "--body",
            "Plan body.\n",
            "--no-edit",
            "--project",
            "demo",
        ])
        .assert()
        .success();
    if approve {
        let out = rdm()
            .arg("--root")
            .arg(plan)
            .args([
                "review",
                "start",
                "--on",
                &format!("plan/{slug}"),
                "--no-edit",
                "--project",
                "demo",
            ])
            .assert()
            .success()
            .get_output()
            .stdout
            .clone();
        let text = String::from_utf8_lossy(&out).to_string();
        let id = text.split('\'').nth(1).unwrap().to_string();
        rdm()
            .arg("--root")
            .arg(plan)
            .args([
                "review",
                "submit",
                &id,
                "--verdict",
                "approve",
                "--body",
                "Looks good.",
                "--no-edit",
                "--project",
                "demo",
            ])
            .assert()
            .success();
    }
}

// --- AC1: start records head and base; change/HEAD pins the tip ---

#[test]
fn change_review_start_records_head_and_base() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    create_plan(plan.path(), "design-plan", true);
    let head = git_out(src.path(), &["rev-parse", "HEAD"]);
    let merge_base = git_out(src.path(), &["merge-base", "main", "topic"]);

    let id = start_change_review(
        plan.path(),
        src.path(),
        &format!("change/{}", &head[..8]),
        &["--implements", "rdm:plan/design-plan"],
    );
    let j = review_json(plan.path(), src.path(), &id);
    assert_eq!(j["target"]["kind"], "change");
    assert_eq!(j["target"]["head"], head);
    assert_eq!(j["target"]["head"].as_str().unwrap().len(), 40);
    assert_eq!(j["target"]["base"], merge_base);
    // `ref` is the full, head-only `--on` form, even from an abbreviated rev.
    assert_eq!(j["target"]["ref"], format!("change/{head}"));
    assert_eq!(j["change_branch"], "topic");

    // `change/HEAD` from inside the checkout pins the same tip.
    let id2 = start_change_review(
        plan.path(),
        src.path(),
        "change/HEAD",
        &["--implements", "rdm:plan/design-plan"],
    );
    let j2 = review_json(plan.path(), src.path(), &id2);
    assert_eq!(j2["target"]["head"], head);
}

#[test]
fn a_review_records_and_reports_the_guidance_it_was_judged_by() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    create_plan(plan.path(), "design-plan", true);
    let base = git_out(src.path(), &["rev-parse", "main"]);
    // What `rdm guidance list --format json` prints, whole: the keys a
    // review does not record are ignored.
    let selection = |paths: &[&str]| {
        serde_json::json!({
            "revision": base,
            "location": "docs/guidance/*.md",
            "fallback": false,
            "documents": paths
                .iter()
                .map(|path| serde_json::json!({ "path": path, "title": "T", "anchors": [] }))
                .collect::<Vec<_>>(),
        })
        .to_string()
    };
    let two = ["docs/guidance/api.md", "docs/guidance/testing.md"];
    for (on, extra, paths, text) in [
        (
            "change/HEAD",
            &["--implements", "rdm:plan/design-plan"][..],
            &two[..],
            format!("{base}: docs/guidance/api.md, docs/guidance/testing.md"),
        ),
        (
            "phase/auth/phase-1-design",
            &[],
            &[],
            format!("{base}: no documents"),
        ),
    ] {
        let guidance = selection(paths);
        let mut args = extra.to_vec();
        args.extend(["--guidance", &guidance]);
        let id = start_change_review(plan.path(), src.path(), on, &args);
        let shown = review_json(plan.path(), src.path(), &id);
        assert_eq!(
            shown["guidance"],
            serde_json::json!({ "revision": base, "documents": paths }),
            "{on}"
        );
        let (ok, stdout, stderr) = run_rdm(plan.path(), src.path(), &["review", "show", &id]);
        assert!(ok, "{stderr}");
        assert!(stdout.contains(&text), "{on}: {stdout}");
    }
    let id = start_change_review(plan.path(), src.path(), "phase/auth/phase-1-design", &[]);
    let shown = review_json(plan.path(), src.path(), &id);
    assert!(shown.get("guidance").is_none(), "{shown}");
}

#[test]
fn review_start_refuses_guidance_that_is_not_a_selection_and_starts_nothing() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    let sha = git_out(src.path(), &["rev-parse", "main"]);
    let short = &sha[..12];
    for (value, needle) in [
        ("not json".to_string(), "rdm guidance list"),
        (r#"{"documents": []}"#.to_string(), "revision"),
        (
            format!(r#"{{"revision": "{short}", "documents": []}}"#),
            "full 40-character",
        ),
        (
            format!(r#"{{"revision": "{sha}", "documents": [{{"title": "T"}}]}}"#),
            "path",
        ),
    ] {
        let (ok, _, stderr) = run_rdm(
            plan.path(),
            src.path(),
            &[
                "review",
                "start",
                "--on",
                "phase/auth/phase-1-design",
                "--no-edit",
                "--guidance",
                &value,
            ],
        );
        assert!(!ok, "{value}");
        assert!(stderr.contains(needle), "{value}: {stderr}");
    }
    let listed = rdm_json(plan.path(), src.path(), &["review", "list"]);
    assert_eq!(
        listed,
        serde_json::json!([]),
        "a refused start wrote a review"
    );
}

/// A submitted review of `target` (a frontmatter mapping, indented by two)
/// created at `created`, recording `implements`, whose comments are
/// `(status, body, reply)`.
fn raw_review(
    plan: &Path,
    id: &str,
    created: &str,
    target: &str,
    implements: Option<&str>,
    comments: &[(&str, &str, &str)],
) {
    let implements = implements.map_or(String::new(), |slug| {
        format!("implements: rdm:plan/{slug}\n")
    });
    let comments: String = comments
        .iter()
        .enumerate()
        .map(|(i, (status, body, reply))| {
            format!(
                "- id: {}\n  status: {status}\n  body: {body}\n  reply: {reply}\n",
                i + 1
            )
        })
        .collect();
    write_raw_review(
        plan,
        id,
        &format!(
            "---\nid: {id}\nauthor: ed\ntarget:\n{target}state: submitted\n\
             verdict: request-changes\ncreated: {created}\nsubmitted: {created}\n{implements}\
             comments:\n{comments}---\nSummary.\n"
        ),
    );
}

/// The settled findings of an item: every `wont-fix` comment of the change
/// reviews of any of its plans that a reply explains, oldest review first, and
/// nothing else.
#[test]
fn review_settled_lists_an_items_wont_fix_comments_oldest_first() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    let demo = |args: &[&str]| {
        let (ok, stdout, stderr) = run_rdm(plan.path(), src.path(), args);
        assert!(ok, "rdm {args:?}: {stderr}");
        stdout
    };
    create_plan(plan.path(), "design-plan", true);
    for (slug, item, extra) in [
        (
            "design-plan-2",
            "phase/auth/1",
            &["--supersedes", "plan/design-plan"][..],
        ),
        ("other-plan", "task/other", &[]),
    ] {
        if item == "task/other" {
            demo(&["task", "create", "other", "--title", "Other", "--no-edit"]);
        }
        let mut args = vec!["plan", "create", slug, "--title", "P", "--implements", item];
        args.extend(["--body", "Body.", "--no-edit"]);
        args.extend(extra);
        demo(&args);
    }
    let old_head = git_out(src.path(), &["rev-parse", "main"]);
    let new_head = git_out(src.path(), &["rev-parse", "topic"]);
    let change = |head: &str| format!("  kind: change\n  head: {head}\n");
    // Two reviews of one minute: the later one's id sorts first.
    let (first, second) = ("2026-07-01-1430-bbbb", "2026-07-01-1430-aaaa");
    raw_review(
        plan.path(),
        second,
        "2026-07-01T14:30:40Z",
        &change(&new_head),
        Some("design-plan-2"),
        &[("wont-fix", "Later finding.", "Settled later.")],
    );
    raw_review(
        plan.path(),
        first,
        "2026-07-01T14:30:10Z",
        &change(&old_head),
        Some("design-plan"),
        &[
            ("wont-fix", "First finding.", "Settled first."),
            ("addressed", "Fixed finding.", "Fixed."),
            ("open", "Open finding.", "Not yet."),
            ("wont-fix", "Second finding.", "Settled second."),
            // Closed with no reason: nothing says it was decided.
            ("wont-fix", "Unexplained finding.", ""),
            ("wont-fix", "Blankly explained finding.", "'  '"),
        ],
    );
    // Not of this item: another item's change, a change recording no plan, and
    // a review of the plan document itself.
    raw_review(
        plan.path(),
        "2026-07-01-1431-cccc",
        "2026-07-01T14:31:00Z",
        &change(&new_head),
        Some("other-plan"),
        &[("wont-fix", "Elsewhere.", "Settled elsewhere.")],
    );
    raw_review(
        plan.path(),
        "2026-07-01-1432-dddd",
        "2026-07-01T14:32:00Z",
        &change(&new_head),
        None,
        &[("wont-fix", "Planless.", "Settled planless.")],
    );
    raw_review(
        plan.path(),
        "2026-07-01-1433-eeee",
        "2026-07-01T14:33:00Z",
        "  kind: plan\n  slug: design-plan\n",
        None,
        &[("wont-fix", "About the plan.", "Settled on the plan.")],
    );

    let entry = |review: &str, comment: u32, head: &str, body: &str, reply: &str| {
        serde_json::json!({
            "comment": format!("rdm:review/{review}#c{comment}"),
            "change": format!("change/{head}"),
            "body": body,
            "reply": reply,
        })
    };
    let expected = serde_json::json!([
        entry(first, 1, &old_head, "First finding.", "Settled first."),
        entry(first, 4, &old_head, "Second finding.", "Settled second."),
        entry(second, 1, &new_head, "Later finding.", "Settled later."),
    ]);
    // The phase by stem, by its file's name and by number.
    for item in [
        "phase/auth/design",
        "phase/auth/phase-1-design",
        "phase/auth/1",
    ] {
        assert_eq!(
            rdm_json(
                plan.path(),
                src.path(),
                &["review", "settled", "--on", item]
            ),
            expected,
            "{item}"
        );
    }
    let item = "phase/auth/phase-1-design";
    let bare = rdm_json(
        plan.path(),
        src.path(),
        &["review", "settled", "--on", item, "--no-body"],
    );
    assert_eq!(
        bare,
        serde_json::json!([
            { "comment": format!("rdm:review/{first}#c1"), "change": format!("change/{old_head}") },
            { "comment": format!("rdm:review/{first}#c4"), "change": format!("change/{old_head}") },
            { "comment": format!("rdm:review/{second}#c1"), "change": format!("change/{new_head}") },
        ])
    );

    // As text each comment is headed by its link alone.
    let text = demo(&["review", "settled", "--on", item]);
    let at = |needle: &str| {
        text.find(needle)
            .unwrap_or_else(|| panic!("no {needle:?} in {text}"))
    };
    let order = [
        format!("rdm:review/{first}#c1\n"),
        "First finding.".to_string(),
        "Settled first.".to_string(),
        format!("rdm:review/{first}#c4\n"),
        format!("rdm:review/{second}#c1\n"),
        format!("change/{new_head}"),
        "Later finding.".to_string(),
        "Settled later.".to_string(),
    ];
    let places: Vec<usize> = order.iter().map(|needle| at(needle)).collect();
    assert!(places.is_sorted(), "{places:?}: {text}");
    let text = demo(&["review", "settled", "--on", item, "--no-body"]);
    assert!(text.contains(&format!("rdm:review/{first}#c4")), "{text}");
    assert!(!text.contains("finding."), "{text}");
    assert!(!text.contains("Settled"), "{text}");
}

/// Nothing settled prints an empty list, for an item without plans and for
/// one that does not exist, however it is named; what is no phase or task is
/// refused.
#[test]
fn review_settled_reports_nothing_settled_and_refuses_what_is_no_item() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    for item in [
        "phase/auth/1",
        "phase/auth/99",
        "phase/auth/phase-9-ghost",
        "phase/ghost/1",
        "task/ghost",
    ] {
        let args = ["review", "settled", "--on", item];
        assert_eq!(
            rdm_json(plan.path(), src.path(), &args),
            serde_json::json!([]),
            "{item}"
        );
        let (ok, stdout, stderr) = run_rdm(plan.path(), src.path(), &args);
        assert!(ok, "{item}: {stderr}");
        assert_eq!(stdout.trim(), "No settled findings.", "{item}");
    }
    for on in [
        "plan/design-plan",
        "roadmap/auth",
        "change/abc123",
        "phase/auth",
        "nonsense",
    ] {
        let (ok, stdout, stderr) =
            run_rdm(plan.path(), src.path(), &["review", "settled", "--on", on]);
        assert!(!ok, "{on}: {stdout}");
        assert!(stderr.contains(on), "{on}: {stderr}");
        assert!(stderr.contains("task/<slug>"), "{on}: {stderr}");
    }
}

/// `review gating` lists what `review comment --gating` marked, whatever became
/// of it, under a superseded plan too; `review start --rechecked` takes its
/// links.
#[test]
fn review_gating_lists_the_comments_that_held_an_item_back() {
    let (src, plan, full, old_head) = fixture_with_a_full_review();
    let run = |args: &[&str]| {
        let (ok, stdout, stderr) = run_rdm(plan.path(), src.path(), args);
        assert!(ok, "rdm {args:?}: {stderr}");
        stdout
    };
    let comment = |id: &str, body: &str, extra: &[&str]| {
        let mut args = vec!["review", "comment", id, "--body", body, "--no-edit"];
        args.extend(extra);
        run(&args);
    };
    comment(&full, "It fails.", &["--gating"]);
    comment(&full, "A remark.", &[]);
    comment(&full, "It leaks.", &["--gating"]);
    run(&[
        "review",
        "submit",
        &full,
        "--verdict",
        "request-changes",
        "--no-edit",
    ]);
    run(&[
        "review",
        "update",
        &full,
        "--comment",
        "3",
        "--status",
        "wont-fix",
        "--reply",
        "Outside the plan.",
    ]);
    run(&[
        "plan",
        "create",
        "design-plan-2",
        "--title",
        "P",
        "--implements",
        "phase/auth/1",
        "--supersedes",
        "plan/design-plan",
        "--body",
        "Body.",
        "--no-edit",
    ]);
    let (first, third) = (
        format!("rdm:review/{full}#c1"),
        format!("rdm:review/{full}#c3"),
    );
    let change = format!("change/{old_head}");
    let on = ["review", "gating", "--on", "phase/auth/1"];
    assert_eq!(
        rdm_json(plan.path(), src.path(), &on),
        serde_json::json!([
            { "comment": first, "change": change, "status": "open", "body": "It fails." },
            {
                "comment": third, "change": change, "status": "wont-fix",
                "body": "It leaks.", "reply": "Outside the plan."
            },
        ])
    );
    assert_eq!(
        rdm_json(
            plan.path(),
            src.path(),
            &[&on[..], &["--no-body"][..]].concat()
        ),
        serde_json::json!([
            { "comment": first, "change": change, "status": "open" },
            { "comment": third, "change": change, "status": "wont-fix" },
        ])
    );
    let text = run(&on);
    for part in [first.as_str(), "It fails.", "wont-fix", "Outside the plan."] {
        assert!(text.contains(part), "no {part:?} in {text}");
    }
    assert!(!text.contains("A remark."), "{text}");

    commit_follow_up_change(src.path());
    let links = format!("{first},{third}");
    let follow_up = start_change_review(
        plan.path(),
        src.path(),
        "change/HEAD",
        &["--follows", &full, "--rechecked", &links],
    );
    let shown = review_json(plan.path(), src.path(), &follow_up);
    assert_eq!(shown["rechecked"], serde_json::json!([first, third]));
    let shown = review_json(plan.path(), src.path(), &full);
    assert!(shown.get("rechecked").is_none(), "{shown}");
    assert_eq!(shown["comments"][0]["gating"], true);
    assert!(shown["comments"][1].get("gating").is_none(), "{shown}");

    let empty = rdm_json(
        plan.path(),
        src.path(),
        &["review", "gating", "--on", "task/ghost"],
    );
    assert_eq!(empty, serde_json::json!([]));
}

#[test]
fn review_gating_leaves_out_the_comments_of_a_draft() {
    let (src, plan, saved, _) = fixture_with_a_full_review();
    let run = |args: &[&str]| {
        let (ok, _, stderr) = run_rdm(plan.path(), src.path(), args);
        assert!(ok, "rdm {args:?}: {stderr}");
    };
    // The same finding, saved twice. The second save was cut off before it
    // submitted its review.
    let draft = start_change_review(
        plan.path(),
        src.path(),
        "change/HEAD",
        &["--implements", "plan/design-plan"],
    );
    for id in [&saved, &draft] {
        run(&[
            "review",
            "comment",
            id,
            "--gating",
            "--body",
            "It fails.",
            "--no-edit",
        ]);
    }
    run(&[
        "review",
        "submit",
        &saved,
        "--verdict",
        "request-changes",
        "--no-edit",
    ]);

    let on = ["review", "gating", "--on", "phase/auth/1", "--no-body"];
    let listed = rdm_json(plan.path(), src.path(), &on);
    let links: Vec<&Value> = listed
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| &entry["comment"])
        .collect();
    assert_eq!(links, [&format!("rdm:review/{saved}#c1")]);
}

#[test]
fn change_review_start_rejects_an_unknown_rev() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    create_plan(plan.path(), "design-plan", true);
    let out = rdm()
        .arg("--root")
        .arg(plan.path())
        .args([
            "review",
            "start",
            "--on",
            "change/deadbeefdeadbeef",
            "--implements",
            "rdm:plan/design-plan",
            "--no-edit",
            "--project",
            "demo",
        ])
        .current_dir(src.path())
        .assert()
        .failure()
        .get_output()
        .stderr
        .clone();
    let text = String::from_utf8_lossy(&out);
    assert!(
        text.contains("does not name a commit"),
        "expected an actionable unknown-rev message: {text}"
    );
}

#[test]
fn change_review_start_names_base_when_there_is_no_merge_base() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    create_plan(plan.path(), "design-plan", true);
    // An orphan branch shares no history with `main`. TWO commits, so the
    // `--base <root>` escape hatch below names a genuine ancestor rather than
    // HEAD itself — this test is about the missing merge base, not about the
    // separate empty-reviewed-range rule.
    git(src.path(), &["checkout", "--orphan", "island"]);
    std::fs::write(src.path().join("other.txt"), "hello\n").unwrap();
    git(src.path(), &["add", "other.txt"]);
    git(src.path(), &["commit", "-m", "orphan root"]);
    std::fs::write(src.path().join("other.txt"), "hello again\n").unwrap();
    git(src.path(), &["add", "other.txt"]);
    git(src.path(), &["commit", "-m", "orphan tip"]);

    let out = rdm()
        .arg("--root")
        .arg(plan.path())
        .args([
            "review",
            "start",
            "--on",
            "change/HEAD",
            "--implements",
            "rdm:plan/design-plan",
            "--no-edit",
            "--project",
            "demo",
        ])
        .current_dir(src.path())
        .assert()
        .failure()
        .get_output()
        .stderr
        .clone();
    let text = String::from_utf8_lossy(&out);
    assert!(
        text.contains("no merge base") && text.contains("`base`"),
        "a missing merge base must name `base`: {text}"
    );

    // …and `--base` really is the escape hatch.
    let root = git_out(src.path(), &["rev-list", "--max-parents=0", "HEAD"]);
    rdm()
        .arg("--root")
        .arg(plan.path())
        .args([
            "review",
            "start",
            "--on",
            "change/HEAD",
            "--base",
            &root,
            "--implements",
            "rdm:plan/design-plan",
            "--no-edit",
            "--project",
            "demo",
        ])
        .current_dir(src.path())
        .assert()
        .success();
}

// --- AC2: in-hunk anchor, out-of-hunk error, drift, unresolved ---

/// Every other test here runs with the cwd at the checkout's top level. That
/// hides an asymmetry between the two git reads a `--path` comment makes:
/// `git show <rev>:<path>` resolves from the repository root, but a bare
/// `git diff -- <path>` pathspec resolves from the CURRENT DIRECTORY. Since
/// `discover_source_repo` roots the source repo at the invoking cwd, running
/// this from a subdirectory used to read the file fine, compute an EMPTY hunk
/// set, and refuse a genuinely-modified file as untouched.
#[test]
fn change_comment_anchors_from_a_subdirectory_of_the_checkout() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    create_plan(plan.path(), "design-plan", true);

    // A sibling directory to invoke from. `init_source_repo` leaves HEAD on
    // `topic`, so this commit lands only there — it just needs to exist in
    // the working tree to `cd` into.
    let sub = src.path().join("other");
    std::fs::create_dir_all(&sub).unwrap();
    std::fs::write(sub.join("keep.txt"), "x\n").unwrap();
    git(src.path(), &["add", "."]);
    git(src.path(), &["commit", "-m", "sibling"]);

    // Start the review from the subdirectory too — `change/HEAD` must still
    // pin this checkout's tip.
    let id = start_change_review(
        plan.path(),
        &sub,
        "change/HEAD",
        &["--implements", "rdm:plan/design-plan"],
    );

    // The repo-relative path is the documented contract, from anywhere.
    rdm()
        .arg("--root")
        .arg(plan.path())
        .args([
            "review",
            "comment",
            &id,
            "--path",
            "src/lib.rs",
            "--quote",
            "fn two_renamed() {}",
            "--body",
            "Anchored from a subdirectory.",
            "--no-edit",
            "--project",
            "demo",
        ])
        .current_dir(&sub)
        .assert()
        .success();

    let j = review_json(plan.path(), &sub, &id);
    assert_eq!(j["comments"][0]["resolution"]["state"], "resolved");
    // A change review indexes source-repo content, not a document body:
    // there is no current-body placement.
    assert!(j["comments"][0]["resolution"]["current"].is_null(), "{j}");
    assert_eq!(j["comments"][0]["anchor"]["anchor_type"], "file-quote");
    assert_eq!(j["comments"][0]["anchor"]["start_line"], 2);

    // The out-of-hunk refusal must still be reachable from here — the fix
    // must not turn every quote into a match.
    let out = rdm()
        .arg("--root")
        .arg(plan.path())
        .args([
            "review",
            "comment",
            &id,
            "--path",
            "src/lib.rs",
            "--quote",
            "fn three() {}",
            "--body",
            "Untouched.",
            "--no-edit",
            "--project",
            "demo",
        ])
        .current_dir(&sub)
        .assert()
        .failure()
        .get_output()
        .stderr
        .clone();
    let text = String::from_utf8_lossy(&out);
    assert!(
        text.contains("nearest: lines 2-2"),
        "an out-of-hunk quote must still be refused from a subdirectory: {text}"
    );
}

/// `diff.relative = true` in a real `~/.gitconfig` is the exact hostile
/// setting `2c55784` fixed (`--no-relative` in `unified_diff_argv`) — but
/// that bug only reproduces when the repo is rooted at a SUBdirectory of the
/// checkout (see `unified_diff_argv`'s own doc comment). This test combines
/// both conditions at once, matching the unit-test upgrade in
/// `rdm-git/src/source.rs`
/// (`unified_diff_finds_hunks_from_a_subdirectory_of_the_checkout`): the
/// `rdm` command runs from a sibling subdirectory of the checkout AND the
/// hostile setting reaches its git subprocess through the GLOBAL config
/// layer. The scratch config lives entirely inside this test's own
/// `TempDir` (`write_global_config`) and is wired in via `GIT_CONFIG_GLOBAL`
/// on the `rdm` command itself — never a real global config.
#[test]
fn change_comment_anchors_under_a_hostile_ambient_git_config() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    create_plan(plan.path(), "design-plan", true);

    // A sibling directory to invoke from, exactly as
    // `change_comment_anchors_from_a_subdirectory_of_the_checkout` does.
    // `init_source_repo` leaves HEAD on `topic`, so this commit lands only
    // there — it just needs to exist in the working tree to `cd` into.
    let sub = src.path().join("other");
    std::fs::create_dir_all(&sub).unwrap();
    std::fs::write(sub.join("keep.txt"), "x\n").unwrap();
    git(src.path(), &["add", "."]);
    git(src.path(), &["commit", "-m", "sibling"]);

    let global_dir = TempDir::new().unwrap();
    let hostile =
        git_test_support::write_global_config(global_dir.path(), "[diff]\n\trelative = true\n");

    // Start the review from the subdirectory too — `change/HEAD` must still
    // pin this checkout's tip.
    let id = start_change_review(
        plan.path(),
        &sub,
        "change/HEAD",
        &["--implements", "rdm:plan/design-plan"],
    );

    rdm()
        .arg("--root")
        .arg(plan.path())
        .args([
            "review",
            "comment",
            &id,
            "--path",
            "src/lib.rs",
            "--quote",
            "fn two_renamed() {}",
            "--body",
            "Anchored under a hostile global git config.",
            "--no-edit",
            "--project",
            "demo",
        ])
        .env("GIT_CONFIG_GLOBAL", hostile.to_str().unwrap())
        .current_dir(&sub)
        .assert()
        .success();

    let j = review_json(plan.path(), &sub, &id);
    assert_eq!(j["comments"][0]["resolution"]["state"], "resolved");
    assert_eq!(j["comments"][0]["anchor"]["anchor_type"], "file-quote");
    assert_eq!(j["comments"][0]["anchor"]["start_line"], 2);
}

#[test]
fn change_comment_anchor_lifecycle() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    create_plan(plan.path(), "design-plan", true);
    let id = start_change_review(
        plan.path(),
        src.path(),
        "change/HEAD",
        &["--implements", "rdm:plan/design-plan"],
    );

    // (a) a quote inside the touched hunk anchors and resolves.
    rdm()
        .arg("--root")
        .arg(plan.path())
        .args([
            "review",
            "comment",
            &id,
            "--path",
            "src/lib.rs",
            "--quote",
            "fn two_renamed() {}",
            "--body",
            "Name is unclear.",
            "--no-edit",
            "--project",
            "demo",
        ])
        .current_dir(src.path())
        .assert()
        .success();
    let j = review_json(plan.path(), src.path(), &id);
    assert_eq!(j["comments"][0]["resolution"]["state"], "resolved");
    assert_eq!(j["comments"][0]["anchor"]["anchor_type"], "file-quote");
    assert_eq!(j["comments"][0]["anchor"]["start_line"], 2);

    // (b) a quote outside every touched hunk is refused, naming the nearest.
    let out = rdm()
        .arg("--root")
        .arg(plan.path())
        .args([
            "review",
            "comment",
            &id,
            "--path",
            "src/lib.rs",
            "--quote",
            "fn three() {}",
            "--body",
            "Untouched.",
            "--no-edit",
            "--project",
            "demo",
        ])
        .current_dir(src.path())
        .assert()
        .failure()
        .get_output()
        .stderr
        .clone();
    let text = String::from_utf8_lossy(&out);
    assert!(
        text.contains("nearest: lines 2-2"),
        "an out-of-hunk quote must name the nearest touched hunk: {text}"
    );

    // (c) a later commit editing the anchored lines reports `drifted`.
    std::fs::write(
        src.path().join("src/lib.rs"),
        "fn one() {}\nfn two_renamed_again() {}\nfn three() {}\n",
    )
    .unwrap();
    git(src.path(), &["add", "."]);
    git(src.path(), &["commit", "-m", "rename again"]);
    let j = review_json(plan.path(), src.path(), &id);
    assert_eq!(j["comments"][0]["resolution"]["state"], "drifted");
    assert!(j["comments"][0]["resolution"]["current"].is_null(), "{j}");

    // (d) deleting the file reports `unresolved`.
    git(src.path(), &["rm", "src/lib.rs"]);
    git(src.path(), &["commit", "-m", "drop lib"]);
    let j = review_json(plan.path(), src.path(), &id);
    assert_eq!(j["comments"][0]["resolution"]["state"], "unresolved");
}

/// Runs `review comment` on a change review anchoring `quote` in `path`
/// with `extra` flags, returning the finished assertion.
fn change_comment(
    plan: &Path,
    source: &Path,
    id: &str,
    path: &str,
    quote: &str,
    extra: &[&str],
) -> assert_cmd::assert::Assert {
    rdm()
        .arg("--root")
        .arg(plan)
        .args([
            "review",
            "comment",
            id,
            "--path",
            path,
            "--quote",
            quote,
            "--body",
            "dup",
            "--no-edit",
            "--project",
            "demo",
        ])
        .args(extra)
        .current_dir(source)
        .assert()
}

#[test]
fn change_comment_near_line_anchors_the_nearest_occurrence() {
    let src = init_source_repo();
    // A new file is one whole hunk, with the same line at lines 2 and 7.
    std::fs::write(
        src.path().join("src/dup.rs"),
        "fn a() {}\nlet dup = 1;\nb\nc\nd\ne\nlet dup = 1;\n",
    )
    .unwrap();
    git(src.path(), &["add", "."]);
    git(src.path(), &["commit", "-m", "add dup"]);
    let plan = init_plan_repo(src.path());
    create_plan(plan.path(), "design-plan", true);
    let id = start_change_review(
        plan.path(),
        src.path(),
        "change/HEAD",
        &["--implements", "rdm:plan/design-plan"],
    );
    let (p, s) = (plan.path(), src.path());

    change_comment(
        p,
        s,
        &id,
        "src/dup.rs",
        "let dup = 1;",
        &["--near-line", "6"],
    )
    .success();
    change_comment(
        p,
        s,
        &id,
        "src/dup.rs",
        "let dup = 1;",
        &["--near-line", "1"],
    )
    .success();
    let j = review_json(p, s, &id);
    for (i, (occurrence, line)) in [(2, 7), (1, 2)].into_iter().enumerate() {
        let anchor = &j["comments"][i]["anchor"];
        assert_eq!(anchor["anchor_type"], "file-quote", "{j}");
        assert_eq!(anchor["occurrence"], occurrence, "{j}");
        assert_eq!(anchor["start_line"], line, "{j}");
    }

    // Without a selector the repeated quote is ambiguous, and the remedy
    // names the new flag.
    change_comment(p, s, &id, "src/dup.rs", "let dup = 1;", &[])
        .failure()
        .stderr(predicates::str::contains("`near_line`"));
}

#[test]
fn change_comment_requires_path_and_rejects_a_missing_file() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    create_plan(plan.path(), "design-plan", true);
    let id = start_change_review(
        plan.path(),
        src.path(),
        "change/HEAD",
        &["--implements", "rdm:plan/design-plan"],
    );

    // `--quote` with no `--path` names `--path`.
    let out = rdm()
        .arg("--root")
        .arg(plan.path())
        .args([
            "review",
            "comment",
            &id,
            "--quote",
            "fn two_renamed() {}",
            "--body",
            "x",
            "--no-edit",
            "--project",
            "demo",
        ])
        .current_dir(src.path())
        .assert()
        .failure()
        .get_output()
        .stderr
        .clone();
    assert!(String::from_utf8_lossy(&out).contains("`path`"));

    // A path absent at head is refused at comment time, not silently anchored.
    let out = rdm()
        .arg("--root")
        .arg(plan.path())
        .args([
            "review",
            "comment",
            &id,
            "--path",
            "src/gone.rs",
            "--quote",
            "anything",
            "--body",
            "x",
            "--no-edit",
            "--project",
            "demo",
        ])
        .current_dir(src.path())
        .assert()
        .failure()
        .get_output()
        .stderr
        .clone();
    assert!(String::from_utf8_lossy(&out).contains("does not exist at"));

    // A whole-change comment (no --path/--quote) still works.
    rdm()
        .arg("--root")
        .arg(plan.path())
        .args([
            "review",
            "comment",
            &id,
            "--body",
            "Overall: fine.",
            "--no-edit",
            "--project",
            "demo",
        ])
        .current_dir(src.path())
        .assert()
        .success();
    let j = review_json(plan.path(), src.path(), &id);
    assert_eq!(j["comments"][0]["resolution"]["state"], "unresolved");
    assert!(j["comments"][0]["anchor"].is_null());
}

/// AC1 end-to-end: a `--path` carrying one of the `rdm:src/` permalink
/// grammar's own delimiters is refused at the binary boundary, naming the
/// character, and writes no comment — so no anchor can be stored whose
/// permalink parses back to a different file.
#[test]
fn change_comment_rejects_a_path_carrying_a_permalink_delimiter() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    create_plan(plan.path(), "design-plan", true);
    let id = start_change_review(
        plan.path(),
        src.path(),
        "change/HEAD",
        &["--implements", "rdm:plan/design-plan"],
    );

    for (path, delimiter) in [("src/a@b.rs", "@"), ("src/a#L3.rs", "#")] {
        let out = rdm()
            .arg("--root")
            .arg(plan.path())
            .args([
                "review",
                "comment",
                &id,
                "--path",
                path,
                "--quote",
                "fn two_renamed() {}",
                "--body",
                "x",
                "--no-edit",
                "--project",
                "demo",
            ])
            .current_dir(src.path())
            .assert()
            .failure()
            .get_output()
            .stderr
            .clone();
        let err = String::from_utf8_lossy(&out).to_string();
        assert!(
            err.contains(delimiter),
            "the refusal must name the offending character: {err}"
        );
        assert!(
            err.contains("rdm:src/<path>@<rev>#L<n>"),
            "the refusal must name the grammar that reserves it: {err}"
        );
        assert!(
            !err.contains("does not exist at"),
            "the refusal must not assert the false cause: {err}"
        );
    }

    // Nothing was written.
    let j = review_json(plan.path(), src.path(), &id);
    assert_eq!(
        j["comments"].as_array().map_or(0, Vec::len),
        0,
        "a refused --path must leave the review untouched"
    );
}

// --- directory/submodule anchors are rejected, never silently anchored ---

/// A source repo with `sub/{a,b,c,d,e}.txt`, whose `topic` branch edits line
/// 3 of `sub/e.txt` — the exact repro shape from the
/// `change-review-path-accepts-a-directory` task.
fn init_source_repo_with_subdir() -> TempDir {
    let dir = TempDir::new().unwrap();
    let p = dir.path();
    git(p, &["init", "-b", "main"]);
    std::fs::create_dir_all(p.join("sub")).unwrap();
    for name in ["a", "b", "c", "d", "e"] {
        std::fs::write(
            p.join("sub").join(format!("{name}.txt")),
            "one\ntwo\nthree\nfour\n",
        )
        .unwrap();
    }
    git(p, &["add", "."]);
    git(p, &["commit", "-m", "base"]);
    git(p, &["checkout", "-b", "topic"]);
    std::fs::write(p.join("sub/e.txt"), "one\ntwo\nTHREE\nfour\n").unwrap();
    git(p, &["add", "."]);
    git(p, &["commit", "-m", "edit sub/e.txt"]);
    dir
}

#[test]
fn change_comment_rejects_a_directory_path() {
    let src = init_source_repo_with_subdir();
    let plan = init_plan_repo(src.path());
    create_plan(plan.path(), "design-plan", true);
    let id = start_change_review(
        plan.path(),
        src.path(),
        "change/HEAD",
        &["--implements", "rdm:plan/design-plan"],
    );

    let out = rdm()
        .arg("--root")
        .arg(plan.path())
        .args([
            "review",
            "comment",
            &id,
            "--path",
            "sub",
            "--quote",
            "a.txt",
            "--body",
            "x",
            "--no-edit",
            "--project",
            "demo",
        ])
        .current_dir(src.path())
        .assert()
        .failure()
        .get_output()
        .stderr
        .clone();
    let text = String::from_utf8_lossy(&out);
    assert!(text.contains("sub"), "must name the offending path: {text}");
    assert!(
        text.contains("directory"),
        "must say it is a directory: {text}"
    );

    // No comment, and therefore no anchor, was written.
    let j = review_json(plan.path(), src.path(), &id);
    assert!(
        j["comments"].as_array().unwrap().is_empty(),
        "a rejected directory anchor must persist nothing: {j}"
    );
}

/// Simulates a `--path`/`--quote` anchor stored before this check existed (or
/// a hand-edited review file): `sub` is a real directory in the source repo,
/// so `review show` must report the comment unresolved with an explanation
/// and emit no `source_link`, in every output format.
#[test]
fn change_review_reports_a_stored_tree_anchor_as_unresolved_with_no_permalink() {
    let src = init_source_repo_with_subdir();
    let plan = init_plan_repo(src.path());
    create_plan(plan.path(), "design-plan", true);
    let id = start_change_review(
        plan.path(),
        src.path(),
        "change/HEAD",
        &["--implements", "rdm:plan/design-plan"],
    );

    edit_review_frontmatter(plan.path(), &id, |v| {
        v.comments.push(rdm_ext_reviews::model::ReviewComment {
            anchor_state: None,
            intended_path: None,
            document: None,
            gating: false,
            id: 1,
            doc: None,
            status: rdm_ext_reviews::model::ReviewCommentStatus::Open,
            applied_commit: None,
            applied_commit_repo: None,
            anchor: Some(rdm_ext_reviews::model::Anchor::FileQuote {
                path: "sub".to_string(),
                quote: "a.txt".to_string(),
                occurrence: 1,
                start_line: 1,
                end_line: 1,
            }),
            body: "This looks wrong.".to_string(),
            reply: None,
        });
    });

    let j = review_json(plan.path(), src.path(), &id);
    assert_eq!(j["comments"][0]["resolution"]["state"], "unresolved");
    let reason = j["comments"][0]["unresolved_reason"]
        .as_str()
        .unwrap_or_else(|| panic!("expected an unresolved_reason: {j}"));
    assert!(reason.contains("directory"), "{reason}");
    assert!(j["comments"][0]["source_link"].is_null(), "{j}");

    for extra_format in ["human", "markdown"] {
        let out = rdm()
            .arg("--root")
            .arg(plan.path())
            .args([
                "review",
                "show",
                &id,
                "--format",
                extra_format,
                "--project",
                "demo",
            ])
            .current_dir(src.path())
            .assert()
            .success()
            .get_output()
            .stdout
            .clone();
        let text = String::from_utf8_lossy(&out);
        assert!(
            text.contains("directory"),
            "{extra_format} output must show the reason: {text}"
        );
        assert!(
            !text.contains("Source:"),
            "{extra_format} output must not emit a permalink: {text}"
        );
    }
}

// --- AC3: pinned rdm:src permalink accepted by `rdm link resolve` ---

#[test]
fn change_comment_emits_resolvable_permalink() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    create_plan(plan.path(), "design-plan", true);
    let head = git_out(src.path(), &["rev-parse", "HEAD"]);
    let id = start_change_review(
        plan.path(),
        src.path(),
        "change/HEAD",
        &["--implements", "rdm:plan/design-plan"],
    );
    rdm()
        .arg("--root")
        .arg(plan.path())
        .args([
            "review",
            "comment",
            &id,
            "--path",
            "src/lib.rs",
            "--quote",
            "fn two_renamed() {}",
            "--body",
            "Name is unclear.",
            "--no-edit",
            "--project",
            "demo",
        ])
        .current_dir(src.path())
        .assert()
        .success();

    let j = review_json(plan.path(), src.path(), &id);
    let link = j["comments"][0]["source_link"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(link, format!("rdm:src/src/lib.rs@{head}#L2"));

    // The emitted string is exactly what `rdm link resolve` accepts.
    let out = rdm()
        .arg("--root")
        .arg(plan.path())
        .args([
            "link",
            "resolve",
            &link,
            "--format",
            "json",
            "--project",
            "demo",
        ])
        .current_dir(src.path())
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let r: Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(r["kind"], "code");
    assert_eq!(r["path"], "src/lib.rs");
    assert_eq!(r["rev"], head);
    assert_eq!(r["line"], 2);
}

// --- AC4: --implements recorded / inferred / errored, plan show, backlinks ---

#[test]
fn implements_is_recorded_and_surfaced_on_the_plan() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    create_plan(plan.path(), "design-plan", true);
    let head = git_out(src.path(), &["rev-parse", "HEAD"]);
    let id = start_change_review(
        plan.path(),
        src.path(),
        "change/HEAD",
        &["--implements", "rdm:plan/design-plan"],
    );
    let j = review_json(plan.path(), src.path(), &id);
    assert_eq!(j["implements"], "rdm:plan/design-plan");

    // `plan show` lists it under `change_reviews`, separate from `reviews`.
    let out = rdm()
        .arg("--root")
        .arg(plan.path())
        .args([
            "plan",
            "show",
            "design-plan",
            "--format",
            "json",
            "--project",
            "demo",
        ])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let p: Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(p["change_reviews"][0]["id"], id.as_str());
    assert_eq!(p["change_reviews"][0]["head"], head);
    // The approving review ON the plan is still in the other list.
    assert_eq!(p["reviews"].as_array().unwrap().len(), 1);
    assert_ne!(p["reviews"][0]["id"], id.as_str());
}

#[test]
fn implements_rejects_a_non_plan_reference_and_a_missing_plan() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    create_plan(plan.path(), "design-plan", true);

    for (arg, needle) in [
        ("rdm:task/nope", "is not an implementation plan"),
        ("rdm:plan/absent", "plan 'absent' not found"),
        ("roadmap/absent", "roadmap 'absent' not found"),
    ] {
        let out = rdm()
            .arg("--root")
            .arg(plan.path())
            .args([
                "review",
                "start",
                "--on",
                "change/HEAD",
                "--implements",
                arg,
                "--no-edit",
                "--project",
                "demo",
            ])
            .current_dir(src.path())
            .assert()
            .failure()
            .get_output()
            .stderr
            .clone();
        let text = String::from_utf8_lossy(&out);
        assert!(text.contains(needle), "for {arg}, got: {text}");
    }
}

/// The one review of the commits a rebase changed names the roadmap. It is
/// found through the roadmap, a follow-up of it inherits the roadmap, and
/// `--implements` is not inferred in the roadmap's worktree.
#[test]
fn implements_can_name_a_roadmap_which_a_follow_up_inherits() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    let id = start_change_review(
        plan.path(),
        src.path(),
        "change/HEAD",
        &["--implements", "roadmap/auth"],
    );
    let review = review_json(plan.path(), src.path(), &id);
    assert_eq!(review["implements"], "rdm:roadmap/auth");
    let backlinks = rdm()
        .arg("--root")
        .arg(plan.path())
        .args(["backlinks", "roadmap/auth", "--project", "demo"])
        .current_dir(src.path())
        .assert()
        .success();
    let backlinks = String::from_utf8_lossy(&backlinks.get_output().stdout).into_owned();
    assert!(backlinks.contains(&format!("review/{id}")), "{backlinks}");

    git_out(
        src.path(),
        &[
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "Correct the resolution",
        ],
    );
    let next = start_change_review(plan.path(), src.path(), "change/HEAD", &["--follows", &id]);
    let next = review_json(plan.path(), src.path(), &next);
    assert_eq!(next["implements"], "rdm:roadmap/auth");
    assert_eq!(next["target"]["base"], review["target"]["head"]);

    git_out(src.path(), &["checkout", "-q", "-b", "roadmap/auth"]);
    let refused = rdm()
        .arg("--root")
        .arg(plan.path())
        .args(["review", "start", "--on", "change/HEAD", "--no-edit"])
        .args(["--project", "demo"])
        .current_dir(src.path())
        .assert()
        .code(1);
    let refused = String::from_utf8_lossy(&refused.get_output().stderr).into_owned();
    assert!(
        refused.contains("rdm:plan/<slug>") && refused.contains("rdm:roadmap/auth"),
        "{refused}"
    );
}

#[test]
fn implements_is_inferred_from_a_worktrees_single_approved_plan() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    create_plan(plan.path(), "design-plan", true);
    // Put the checkout on the branch-name convention rdm's worktree
    // detection inverts: `phase/<roadmap>/<stem>`.
    git(src.path(), &["checkout", "-b", "phase/auth/phase-1-design"]);

    let id = start_change_review(plan.path(), src.path(), "change/HEAD", &[]);
    let j = review_json(plan.path(), src.path(), &id);
    assert_eq!(j["implements"], "rdm:plan/design-plan");
}

#[test]
fn implements_inference_errors_on_zero_and_on_many_approved_plans() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    git(src.path(), &["checkout", "-b", "phase/auth/phase-1-design"]);

    // Zero approved plans (a draft plan does not count).
    create_plan(plan.path(), "draft-plan", false);
    let out = rdm()
        .arg("--root")
        .arg(plan.path())
        .args([
            "review",
            "start",
            "--on",
            "change/HEAD",
            "--no-edit",
            "--project",
            "demo",
        ])
        .current_dir(src.path())
        .assert()
        .failure()
        .get_output()
        .stderr
        .clone();
    let text = String::from_utf8_lossy(&out);
    assert!(
        text.contains("no approved plan") && text.contains("`implements`"),
        "zero approved plans must name `implements`: {text}"
    );

    // Two approved plans: the error lists both candidates.
    create_plan(plan.path(), "plan-a", true);
    create_plan(plan.path(), "plan-b", true);
    let out = rdm()
        .arg("--root")
        .arg(plan.path())
        .args([
            "review",
            "start",
            "--on",
            "change/HEAD",
            "--no-edit",
            "--project",
            "demo",
        ])
        .current_dir(src.path())
        .assert()
        .failure()
        .get_output()
        .stderr
        .clone();
    let text = String::from_utf8_lossy(&out);
    assert!(
        text.contains("rdm:plan/plan-a") && text.contains("rdm:plan/plan-b"),
        "an ambiguous inference must list every candidate: {text}"
    );
}

#[test]
fn backlinks_reach_change_reviews_through_the_plan() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    create_plan(plan.path(), "design-plan", true);
    let id = start_change_review(
        plan.path(),
        src.path(),
        "change/HEAD",
        &["--implements", "rdm:plan/design-plan"],
    );

    let out = rdm()
        .arg("--root")
        .arg(plan.path())
        .args([
            "backlinks",
            "phase/auth/phase-1-design",
            "--format",
            "json",
            "--project",
            "demo",
        ])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let entries: Vec<Value> = serde_json::from_slice(&out).unwrap();

    let plan_entry = entries
        .iter()
        .find(|e| e["kind"] == "plan")
        .unwrap_or_else(|| panic!("no plan backlink in {entries:?}"));
    assert_eq!(plan_entry["slug"], "design-plan");
    assert_eq!(plan_entry["field"], "implements");
    assert!(plan_entry["via"].is_null());

    let review_entry = entries
        .iter()
        .find(|e| e["kind"] == "review" && e["id"] == id.as_str())
        .unwrap_or_else(|| panic!("no change-review backlink in {entries:?}"));
    assert_eq!(review_entry["field"], "implements");
    assert_eq!(review_entry["via"], "rdm:plan/design-plan");
}

// --- list / requests / search treat the kind like any other ---

#[test]
fn list_and_requests_and_search_handle_a_change_target() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    create_plan(plan.path(), "design-plan", true);
    let head = git_out(src.path(), &["rev-parse", "HEAD"]);
    let id = start_change_review(
        plan.path(),
        src.path(),
        "change/HEAD",
        &["--implements", "rdm:plan/design-plan"],
    );
    rdm()
        .arg("--root")
        .arg(plan.path())
        .args([
            "review",
            "comment",
            &id,
            "--body",
            "Distinctive comment prose.",
            "--no-edit",
            "--project",
            "demo",
        ])
        .current_dir(src.path())
        .assert()
        .success();
    rdm()
        .arg("--root")
        .arg(plan.path())
        .args([
            "review",
            "submit",
            &id,
            "--verdict",
            "request-changes",
            "--body",
            "Needs work.",
            "--no-edit",
            "--project",
            "demo",
        ])
        .current_dir(src.path())
        .assert()
        .success();

    // `list --on change/<sha>` must match even though the stored target
    // also carries a `base` the typed reference does not.
    let out = rdm()
        .arg("--root")
        .arg(plan.path())
        .args([
            "review",
            "list",
            "--on",
            &format!("change/{head}"),
            "--format",
            "json",
            "--project",
            "demo",
        ])
        .current_dir(src.path())
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let arr: Vec<Value> = serde_json::from_slice(&out).unwrap();
    assert_eq!(arr.len(), 1);
    assert_eq!(arr[0]["id"], id.as_str());

    // It is in the change-request queue like any other submitted review.
    let out = rdm()
        .arg("--root")
        .arg(plan.path())
        .args([
            "review",
            "requests",
            "--format",
            "json",
            "--project",
            "demo",
        ])
        .current_dir(src.path())
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let arr: Vec<Value> = serde_json::from_slice(&out).unwrap();
    assert!(arr.iter().any(|r| r["id"] == id.as_str()));

    // Its comment bodies are searchable.
    let out = rdm()
        .arg("--root")
        .arg(plan.path())
        .args([
            "search",
            "Distinctive",
            "--type",
            "review",
            "--format",
            "json",
            "--project",
            "demo",
        ])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let text = String::from_utf8_lossy(&out);
    assert!(
        text.contains(&id),
        "change review must be searchable: {text}"
    );
}

#[test]
fn review_pending_is_unaffected_by_the_new_target_kind() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    create_plan(plan.path(), "design-plan", true);
    start_change_review(
        plan.path(),
        src.path(),
        "change/HEAD",
        &["--implements", "rdm:plan/design-plan"],
    );
    // `review pending` is the needs-review ITEM queue, not the document-review
    // list: a change review must not appear in it.
    let out = rdm()
        .arg("--root")
        .arg(plan.path())
        .args(["review", "pending", "--format", "json", "--project", "demo"])
        .current_dir(src.path())
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let arr: Vec<Value> = serde_json::from_slice(&out).unwrap();
    assert!(
        arr.is_empty(),
        "expected an empty pending queue, got {arr:?}"
    );
}

// --- AC6: nothing beyond the quote is persisted; the source is never written ---

#[test]
fn review_file_holds_only_the_quote_and_never_writes_the_source_repo() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    create_plan(plan.path(), "design-plan", true);

    let head_before = git_out(src.path(), &["rev-parse", "HEAD"]);
    let status_before = git_out(src.path(), &["status", "--porcelain"]);
    let tree_before = git_out(src.path(), &["rev-parse", "HEAD^{tree}"]);

    let id = start_change_review(
        plan.path(),
        src.path(),
        "change/HEAD",
        &["--implements", "rdm:plan/design-plan"],
    );
    rdm()
        .arg("--root")
        .arg(plan.path())
        .args([
            "review",
            "comment",
            &id,
            "--path",
            "src/lib.rs",
            "--quote",
            "fn two_renamed() {}",
            "--body",
            "Name is unclear.",
            "--no-edit",
            "--project",
            "demo",
        ])
        .current_dir(src.path())
        .assert()
        .success();
    let _ = review_json(plan.path(), src.path(), &id);

    // The raw review file carries the quote and nothing else from the file.
    let raw = std::fs::read_to_string(
        plan.path()
            .join("projects/demo/reviews")
            .join(format!("{id}.md")),
    )
    .unwrap();
    assert!(raw.contains("anchor_type: file-quote"));
    assert!(raw.contains("fn two_renamed() {}"));
    for neighbour in ["fn one() {}", "fn three() {}"] {
        assert!(
            !raw.contains(neighbour),
            "review file must not embed the unquoted neighbouring line {neighbour:?}:\n{raw}"
        );
    }
    assert!(
        !raw.contains("prefix:") && !raw.contains("suffix:"),
        "a file-quote anchor must store no surrounding context:\n{raw}"
    );

    // The source repository is byte-identical before and after.
    assert_eq!(git_out(src.path(), &["rev-parse", "HEAD"]), head_before);
    assert_eq!(
        git_out(src.path(), &["status", "--porcelain"]),
        status_before
    );
    assert_eq!(
        git_out(src.path(), &["rev-parse", "HEAD^{tree}"]),
        tree_before
    );
}

// --- the read path degrades, the write path does not ---

#[test]
fn review_show_degrades_with_a_note_when_no_source_repo_is_reachable() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    create_plan(plan.path(), "design-plan", true);
    let id = start_change_review(
        plan.path(),
        src.path(),
        "change/HEAD",
        &["--implements", "rdm:plan/design-plan"],
    );
    rdm()
        .arg("--root")
        .arg(plan.path())
        .args([
            "review",
            "comment",
            &id,
            "--path",
            "src/lib.rs",
            "--quote",
            "fn two_renamed() {}",
            "--body",
            "Name is unclear.",
            "--no-edit",
            "--project",
            "demo",
        ])
        .current_dir(src.path())
        .assert()
        .success();

    // Point the project at a source repo that no longer exists, and run from
    // a non-git directory: `review show` must still print the review.
    let nowhere = TempDir::new().unwrap();
    set_project_source(plan.path(), "demo", "/nonexistent/source/repo");
    let out = rdm()
        .arg("--root")
        .arg(plan.path())
        .args([
            "review",
            "show",
            &id,
            "--format",
            "json",
            "--project",
            "demo",
        ])
        .current_dir(nowhere.path())
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let j: Value = serde_json::from_slice(&out).unwrap();
    assert!(
        j["source_verification_skipped"].is_string(),
        "a degraded read must say why: {j}"
    );
    assert_eq!(j["comments"][0]["resolution"]["state"], "unresolved");
    // …but the permalink still renders, because it needs no checkout.
    assert!(j["comments"][0]["source_link"].is_string());

    // The write path fails loudly instead of degrading.
    rdm()
        .arg("--root")
        .arg(plan.path())
        .args([
            "review",
            "comment",
            &id,
            "--path",
            "src/lib.rs",
            "--quote",
            "fn one() {}",
            "--body",
            "x",
            "--no-edit",
            "--project",
            "demo",
        ])
        .current_dir(nowhere.path())
        .assert()
        .failure();
}

// --- the `change` link-grammar divergence ---

#[test]
fn change_is_a_review_target_but_never_a_link() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    let out = rdm()
        .arg("--root")
        .arg(plan.path())
        .args([
            "link",
            "resolve",
            "rdm:change/deadbeef",
            "--format",
            "json",
            "--project",
            "demo",
        ])
        .assert()
        .failure()
        .get_output()
        .stderr
        .clone();
    let text = String::from_utf8_lossy(&out);
    assert!(
        text.contains("rdm:src/<path>@<sha>"),
        "rejecting an rdm:change link must point at the code-link form: {text}"
    );
    assert!(
        text.contains("rdm:src@<sha>"),
        "rejecting an rdm:change link must also name the commit-link form: {text}"
    );
    let _ = src;
}

// --- the guards that keep --base/--implements change-only ---

/// `--base` and `--implements` describe a *change* review. Passing either on
/// any other target kind must be refused, by a message naming the flag and how
/// to use it, rather than silently ignored — otherwise a caller that mistyped
/// `--on` would get a review that quietly dropped what it asked for.
#[test]
fn base_and_implements_are_refused_on_every_non_change_target() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    create_plan(plan.path(), "design-plan", true);
    let head = git_out(src.path(), &["rev-parse", "HEAD"]);
    rdm()
        .arg("--root")
        .arg(plan.path())
        .args([
            "task",
            "create",
            "fix-login",
            "--title",
            "Fix login",
            "--no-edit",
            "--project",
            "demo",
        ])
        .assert()
        .success();

    for on in [
        "task/fix-login",
        "phase/auth/phase-1-design",
        "roadmap/auth",
        "plan/design-plan",
    ] {
        for (flag, value, needle) in [
            (
                "--base",
                head.as_str(),
                "`base` only applies to a change review",
            ),
            (
                "--implements",
                "rdm:plan/design-plan",
                "`implements` records which plan a reviewed *change* implements",
            ),
        ] {
            let out = rdm()
                .arg("--root")
                .arg(plan.path())
                .args([
                    "review",
                    "start",
                    "--on",
                    on,
                    flag,
                    value,
                    "--no-edit",
                    "--project",
                    "demo",
                ])
                .current_dir(src.path())
                .assert()
                .failure()
                .get_output()
                .stderr
                .clone();
            let text = String::from_utf8_lossy(&out);
            assert!(
                text.contains(needle),
                "`review start --on {on} {flag}` must be refused by a message naming the flag, got: {text}"
            );
            assert!(
                text.contains("change/<sha>"),
                "`review start --on {on} {flag}` must say how to use the flag, got: {text}"
            );
        }
    }
}

// --- source-repo discovery: which checkout a change review reads from ---
//
// `discover_source_repo`'s whole reason to exist is refusing to answer
// "which repository is this?" with "whichever one the cwd happens to be
// in". Every other test in this file runs from a checkout that *is* the
// project's configured `source.repo`, so these four cover the branches
// where the cwd and the configuration disagree — or where one of them is
// absent entirely.

/// cwd is a git checkout, but a different one from the project's source,
/// and `source.repo` names a local directory: the configured source wins,
/// so the pinned head is the *source* repo's tip and never the cwd's.
#[test]
fn change_review_prefers_the_configured_source_over_an_unrelated_checkout() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    create_plan(plan.path(), "design-plan", true);
    let other = init_unrelated_repo();

    let source_head = git_out(src.path(), &["rev-parse", "HEAD"]);
    let other_head = git_out(other.path(), &["rev-parse", "HEAD"]);
    assert_ne!(source_head, other_head, "the fixture repos must differ");

    let id = start_change_review(
        plan.path(),
        other.path(),
        "change/HEAD",
        &["--implements", "rdm:plan/design-plan"],
    );
    let j = review_json(plan.path(), src.path(), &id);
    assert_eq!(
        j["target"]["head"], source_head,
        "change/HEAD must pin the configured source repo's tip, not the cwd's"
    );
    assert_eq!(j["change_branch"], "topic");
}

/// Same disagreement, but `source.repo` is a URL rather than a local path,
/// so there is nothing to fall back to: refuse, and say which repository
/// was expected.
#[test]
fn change_review_refuses_an_unrelated_checkout_when_the_source_is_not_local() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    create_plan(plan.path(), "design-plan", true);
    set_project_source(plan.path(), "demo", "https://example.com/org/repo");
    let other = init_unrelated_repo();

    let out = rdm()
        .arg("--root")
        .arg(plan.path())
        .args([
            "review",
            "start",
            "--on",
            "change/HEAD",
            "--implements",
            "rdm:plan/design-plan",
            "--no-edit",
            "--project",
            "demo",
        ])
        .current_dir(other.path())
        .assert()
        .failure()
        .get_output()
        .stderr
        .clone();
    let text = String::from_utf8_lossy(&out);
    assert!(
        text.contains("inside a git checkout, but not project 'demo''s configured source repo"),
        "expected the repo-confusion refusal: {text}"
    );
    assert!(
        text.contains("https://example.com/org/repo"),
        "the refusal must name the configured repo: {text}"
    );
}

/// No `source.repo` at all, and the cwd checkout is not the plan repo (E6a):
/// there is nothing to contradict the cwd, so the checkout the operator is
/// standing in is the one that gets read.
#[test]
fn change_review_uses_the_cwd_checkout_when_the_project_configures_no_source() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    create_plan(plan.path(), "design-plan", true);
    clear_project_source(plan.path(), "demo");
    let other = init_unrelated_repo();
    // A topic branch off `main`, so the DERIVED merge base is a real ancestor
    // rather than HEAD itself. Standing on the default branch would make the
    // reviewed range empty, which `resolve_change_target` now refuses — a
    // different rule from the one under test here.
    git(other.path(), &["checkout", "-b", "work"]);
    std::fs::write(other.path().join("README.md"), "still not the source\n").unwrap();
    git(other.path(), &["add", "."]);
    git(other.path(), &["commit", "-m", "work"]);
    let other_head = git_out(other.path(), &["rev-parse", "HEAD"]);

    let id = start_change_review(
        plan.path(),
        other.path(),
        "change/HEAD",
        &["--implements", "rdm:plan/design-plan"],
    );
    let j = review_json(plan.path(), other.path(), &id);
    assert_eq!(j["target"]["head"], other_head);
    assert_eq!(j["change_branch"], "work");
}

/// Outside any checkout: the two no-cwd-repo branches each name what to do,
/// and they say different things depending on whether a source is
/// configured at all.
#[test]
fn change_review_start_names_what_to_do_when_no_checkout_is_reachable() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    create_plan(plan.path(), "design-plan", true);
    let nowhere = TempDir::new().unwrap();

    let start_from_nowhere = |plan: &Path| -> String {
        let out = rdm()
            .arg("--root")
            .arg(plan)
            .args([
                "review",
                "start",
                "--on",
                "change/HEAD",
                "--implements",
                "rdm:plan/design-plan",
                "--no-edit",
                "--project",
                "demo",
            ])
            .current_dir(nowhere.path())
            .assert()
            .failure()
            .get_output()
            .stderr
            .clone();
        String::from_utf8_lossy(&out).to_string()
    };

    // A configured-but-unreachable source names that source.
    set_project_source(plan.path(), "demo", "https://example.com/org/repo");
    let text = start_from_nowhere(plan.path());
    assert!(
        text.contains("not inside a git checkout, and project 'demo''s configured source repo"),
        "expected the unreachable-source message: {text}"
    );
    assert!(text.contains("https://example.com/org/repo"), "{text}");

    // No configured source at all points at `source.repo` in project.md.
    clear_project_source(plan.path(), "demo");
    let text = start_from_nowhere(plan.path());
    assert!(
        text.contains("configures no source repo"),
        "expected the no-source message: {text}"
    );
    assert!(
        text.contains("source.repo"),
        "the no-source message must name what to set: {text}"
    );
}

// Malicious values are confined to three retained, independent fixtures.
fn edit_review_frontmatter(
    plan: &Path,
    id: &str,
    edit: impl FnOnce(&mut rdm_ext_reviews::model::Review),
) {
    let path = plan.join("projects/demo/reviews").join(format!("{id}.md"));
    let content = std::fs::read_to_string(&path).unwrap();
    let mut doc =
        rdm_core::document::Document::<rdm_ext_reviews::model::Review>::parse(&content).unwrap();
    edit(&mut doc.frontmatter);
    std::fs::write(path, doc.render().unwrap()).unwrap();
}

#[test]
fn malformed_stored_change_revisions_cannot_create_or_overwrite_external_files() {
    for field in ["head", "base"] {
        for preexisting in [false, true] {
            let src = init_source_repo();
            std::fs::write(src.path().join("a.txt"), "quoted attack fixture\n").unwrap();
            git(src.path(), &["add", "."]);
            git(src.path(), &["commit", "-m", "root attack fixture"]);
            let plan = init_plan_repo(src.path());
            let outside = TempDir::new().unwrap();
            create_plan(plan.path(), "attack-plan", true);
            let id = start_change_review(
                plan.path(),
                src.path(),
                "change/HEAD",
                &["--implements", "rdm:plan/attack-plan"],
            );
            rdm()
                .arg("--root")
                .arg(plan.path())
                .args([
                    "review",
                    "comment",
                    &id,
                    "--path",
                    "a.txt",
                    "--quote",
                    "quoted attack fixture",
                    "--body",
                    "check",
                    "--no-edit",
                    "--project",
                    "demo",
                ])
                .current_dir(src.path())
                .assert()
                .success();
            let output = outside.path().join("sentinel");
            let actual = outside.path().join("sentinel:a.txt");
            if preexisting {
                std::fs::write(&actual, b"unique protected bytes").unwrap();
            }
            edit_review_frontmatter(plan.path(), &id, |v| {
                let rdm_core::model::ReviewTarget::Change { head, base } = &mut v.target else {
                    panic!()
                };
                let payload = format!("--output={}", output.display());
                if field == "head" {
                    *head = payload;
                } else {
                    *base = Some(payload);
                }
            });
            let result = rdm()
                .arg("--root")
                .arg(plan.path())
                .args(["review", "show", &id, "--project", "demo"])
                .current_dir(src.path())
                .output()
                .unwrap();
            // Inspect bytes even if the vulnerable command reports success.
            if preexisting {
                assert_eq!(std::fs::read(&actual).unwrap(), b"unique protected bytes");
            } else {
                assert!(!actual.exists(), "show created an external output file");
            }
            assert!(
                !result.status.success(),
                "{field} must fail before resolution"
            );
            rdm()
                .arg("--root")
                .arg(plan.path())
                .args(["review", "list", "--project", "demo"])
                .current_dir(src.path())
                .assert()
                .failure();
        }
    }
}

#[test]
fn malformed_identities_without_comments_are_rejected_offline() {
    for field in ["head", "base"] {
        let src = init_source_repo();
        let plan = init_plan_repo(src.path());
        let outside = TempDir::new().unwrap();
        create_plan(plan.path(), "attack-plan", true);
        let id = start_change_review(
            plan.path(),
            src.path(),
            "change/HEAD",
            &["--implements", "rdm:plan/attack-plan"],
        );
        edit_review_frontmatter(plan.path(), &id, |v| {
            let rdm_core::model::ReviewTarget::Change { head, base } = &mut v.target else {
                panic!()
            };
            if field == "head" {
                *head = "HEAD".into();
            } else {
                *base = Some("HEAD".into());
            }
        });
        set_project_source(plan.path(), "demo", "/nonexistent/source/repo");
        rdm()
            .arg("--root")
            .arg(plan.path())
            .args(["review", "show", &id, "--project", "demo"])
            .current_dir(outside.path())
            .assert()
            .failure();
        rdm()
            .arg("--root")
            .arg(plan.path())
            .args(["review", "list", "--project", "demo"])
            .current_dir(outside.path())
            .assert()
            .failure();
    }
}

/// An option-shaped stored `change_branch` is refused by the adapter's
/// pre-spawn guard ([`rdm_core::error::Error::InvalidChangeRevisionInput`]),
/// and under `rdm_ext_reviews::change::resolve_drift_tip` that refusal is
/// **propagated, not swallowed**: `rdm review show` degrades to
/// all-unresolved with a note naming the refusal, rather than silently
/// measuring drift against a *different* revision (HEAD).
///
/// This is the one intentional behavior change of the drift-tip move. The
/// security invariant is unchanged and still asserted below: no subprocess
/// is spawned, nothing is written, and a pre-existing file at the
/// option's target is untouched.
#[test]
fn option_shaped_drift_branch_is_refused_rather_than_repointed_at_head() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    let outside = TempDir::new().unwrap();
    create_plan(plan.path(), "branch-plan", true);
    let id = start_change_review(
        plan.path(),
        src.path(),
        "change/HEAD",
        &["--implements", "rdm:plan/branch-plan"],
    );
    rdm()
        .arg("--root")
        .arg(plan.path())
        .args([
            "review",
            "comment",
            &id,
            "--path",
            "src/lib.rs",
            "--quote",
            "fn two_renamed() {}",
            "--body",
            "check",
            "--no-edit",
            "--project",
            "demo",
        ])
        .current_dir(src.path())
        .assert()
        .success();
    std::fs::write(src.path().join("src/lib.rs"), "fn changed_again() {}\n").unwrap();
    git(src.path(), &["add", "."]);
    git(src.path(), &["commit", "-m", "branch drift"]);
    let control = review_json(plan.path(), src.path(), &id);
    assert_eq!(control["comments"][0]["resolution"]["state"], "drifted");
    let sentinel = outside.path().join("branch-output");
    for preexisting in [false, true] {
        if preexisting {
            std::fs::write(&sentinel, b"branch protected bytes").unwrap();
        }
        edit_review_frontmatter(plan.path(), &id, |v| {
            v.change_branch = Some(format!("--output={}", sentinel.display()))
        });
        let actual = review_json(plan.path(), src.path(), &id);
        assert_eq!(
            actual["comments"][0]["resolution"]["state"], "unresolved",
            "a refused drift-tip lookup must not silently re-point drift at HEAD"
        );
        assert_ne!(
            actual["comments"][0]["resolution"], control["comments"][0]["resolution"],
            "the control run resolved against the real branch; this one must not"
        );
        let note = actual["source_verification_skipped"]
            .as_str()
            .expect("the refusal is explained, not silent");
        assert!(
            note.contains("anchor resolution skipped"),
            "unexpected note: {note}"
        );
        if preexisting {
            assert_eq!(std::fs::read(&sentinel).unwrap(), b"branch protected bytes");
        } else {
            assert!(!sentinel.exists());
        }
    }
}

#[test]
fn option_shaped_configured_default_branch_is_refused() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    let outside = TempDir::new().unwrap();
    create_plan(plan.path(), "branch-plan", true);
    let project_path = plan.path().join("projects/demo/project.md");
    let mut project = rdm_core::document::Document::<rdm_core::model::Project>::parse(
        &std::fs::read_to_string(&project_path).unwrap(),
    )
    .unwrap();
    let sentinel = outside.path().join("default-output");
    project.frontmatter.source.as_mut().unwrap().default_branch =
        Some(format!("--output={}", sentinel.display()));
    std::fs::write(project_path, project.render().unwrap()).unwrap();
    let output = rdm()
        .arg("--root")
        .arg(plan.path())
        .args([
            "review",
            "start",
            "--on",
            "change/HEAD",
            "--implements",
            "rdm:plan/branch-plan",
            "--no-edit",
            "--project",
            "demo",
        ])
        .current_dir(src.path())
        .output()
        .unwrap();
    assert!(!sentinel.exists());
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("must not start"));
}

// --- AC3: identity root vs. read root ---
//
// `rdm_git::worktree::discover_project_repo` deliberately answers with the
// repository's MAIN working tree, which is the right answer for *identity*
// ("is this checkout the project's source?") and the wrong one to *read*
// through: reading it would make `change/HEAD` pin main's HEAD and stamp
// `main` as the change branch. These two tests pin that split, and the
// three-cell disagreement with `rdm link check` that survives it.

/// A linked worktree is still the configured source *repository*, so
/// identity matches — but the revision pinned and the branch stamped must
/// be the linked worktree's own, never the main working tree's.
#[test]
fn change_review_in_a_linked_worktree_pins_that_worktrees_head_not_main() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    create_plan(plan.path(), "design-plan", true);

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
            "feature/x",
            &linked.to_string_lossy(),
            "HEAD",
        ],
    );
    std::fs::write(linked.join("src/lib.rs"), "fn only_on_feature_x() {}\n").unwrap();
    git(&linked, &["add", "."]);
    git(&linked, &["commit", "-m", "worktree-only commit"]);

    let main_head = git_out(src.path(), &["rev-parse", "HEAD"]);
    let linked_head = git_out(&linked, &["rev-parse", "HEAD"]);
    assert_ne!(
        main_head, linked_head,
        "the fixture must put the two working trees on different commits"
    );

    let id = start_change_review(
        plan.path(),
        &linked,
        "change/HEAD",
        &["--implements", "rdm:plan/design-plan"],
    );
    let j = review_json(plan.path(), &linked, &id);
    assert_eq!(
        j["target"]["head"], linked_head,
        "change/HEAD must pin the linked worktree's own tip"
    );
    assert_ne!(
        j["target"]["head"], main_head,
        "reading through the identity root would pin the MAIN working tree's HEAD"
    );
    assert_eq!(
        j["change_branch"], "feature/x",
        "the stamped branch must be the worktree's, not 'main'"
    );

    git(
        src.path(),
        &["worktree", "remove", "--force", &linked.to_string_lossy()],
    );
}

/// Environment E2 of the shared decision table — cwd inside an unrelated
/// checkout with a configured LOCAL source — is one of the three cells the
/// two consumers deliberately answer differently: change review leaves the
/// cwd for the configured directory, while `rdm link check` refuses to
/// verify against either repository and says so.
#[test]
fn change_review_falls_back_to_the_configured_local_source_while_link_check_skips() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    create_plan(plan.path(), "design-plan", true);
    let other = init_unrelated_repo();

    let source_head = git_out(src.path(), &["rev-parse", "HEAD"]);
    rdm()
        .arg("--root")
        .arg(plan.path())
        .args([
            "task",
            "create",
            "code-link",
            "--title",
            "Code link",
            "--body",
            "Code: [src](rdm:src/does-not-exist.rs).",
            "--no-edit",
            "--project",
            "demo",
        ])
        .assert()
        .success();

    // Change review (`ConfiguredLocal`): reads the configured directory.
    let id = start_change_review(
        plan.path(),
        other.path(),
        "change/HEAD",
        &["--implements", "rdm:plan/design-plan"],
    );
    let j = review_json(plan.path(), src.path(), &id);
    assert_eq!(j["target"]["head"], source_head);

    // Link check (`CwdOnly`), same cwd: skips entirely, and never verifies
    // against the unrelated checkout it is standing in.
    let out = rdm()
        .arg("--root")
        .arg(plan.path())
        .current_dir(other.path())
        .args([
            "link",
            "check",
            "--on",
            "task/code-link",
            "--project",
            "demo",
            "--format",
            "json",
        ])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let report: Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(report["missing_at_rev"], serde_json::json!([]));
    assert!(
        report["path_verification_skipped"]
            .as_str()
            .is_some_and(|s| s.contains("not the project's configured source")),
        "link check must skip, not follow change review into the configured dir: {report}"
    );
}

// --- Phase 20: source-read and persist defects ---

/// Defect 1 (AC1). With an external diff driver and a `.gitattributes`
/// `textconv` filter both configured in the source repo, `rdm review comment
/// --path --quote` must anchor correctly and NEITHER script may run.
///
/// Without `--no-ext-diff`/`--no-textconv`, git executes the configured program
/// and its output replaces the unified diff, so `derive_change_anchor` computes
/// an empty hunk set and refuses a genuinely-modified file as untouched — while
/// having run an operator-supplied script during a read rdm documents as
/// read-only.
#[test]
fn change_comment_anchors_with_a_hostile_external_diff_driver_and_textconv_filter() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    create_plan(plan.path(), "design-plan", true);

    // Markers live outside the source repo so writing them cannot itself dirty
    // the checkout under review.
    let scratch = TempDir::new().unwrap();
    let ext_marker = scratch.path().join("external-diff-ran");
    let textconv_marker = scratch.path().join("textconv-ran");
    let ext_script = scratch.path().join("ext-diff.sh");
    let textconv_script = scratch.path().join("textconv.sh");
    write_marker_script(&ext_script, &ext_marker, false);
    write_marker_script(&textconv_script, &textconv_marker, true);

    git(
        src.path(),
        &["config", "diff.external", ext_script.to_str().unwrap()],
    );
    git(
        src.path(),
        &[
            "config",
            "diff.hostile.textconv",
            textconv_script.to_str().unwrap(),
        ],
    );
    std::fs::write(
        src.path().join(".gitattributes"),
        "src/lib.rs diff=hostile\n",
    )
    .unwrap();
    git(src.path(), &["add", ".gitattributes"]);
    git(src.path(), &["commit", "-m", "hostile diff attributes"]);

    let id = start_change_review(
        plan.path(),
        src.path(),
        "change/HEAD",
        &["--implements", "rdm:plan/design-plan"],
    );
    rdm()
        .arg("--root")
        .arg(plan.path())
        .args([
            "review",
            "comment",
            &id,
            "--path",
            "src/lib.rs",
            "--quote",
            "fn two_renamed() {}",
            "--body",
            "Anchored despite a hostile diff driver.",
            "--no-edit",
            "--project",
            "demo",
        ])
        .current_dir(src.path())
        .assert()
        .success();

    let j = review_json(plan.path(), src.path(), &id);
    assert_eq!(j["comments"][0]["resolution"]["state"], "resolved");
    assert_eq!(
        j["comments"][0]["anchor"]["start_line"], 2,
        "the recorded line range must come from the real hunk"
    );
    assert!(
        !ext_marker.exists(),
        "the configured external diff driver EXECUTED during an rdm read"
    );
    assert!(
        !textconv_marker.exists(),
        "the configured textconv filter EXECUTED during an rdm read"
    );
}

/// Writes an executable shell script that touches `marker`. `passthrough` makes
/// it `cat` its first argument too, which is what a `textconv` filter has to do
/// to look like a real one.
fn write_marker_script(path: &Path, marker: &Path, passthrough: bool) {
    let body = if passthrough {
        format!("#!/bin/sh\n: > '{}'\ncat \"$1\"\n", marker.display())
    } else {
        format!("#!/bin/sh\n: > '{}'\nexit 0\n", marker.display())
    };
    std::fs::write(path, body).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
}

/// Defect 3 (AC2). A filename holding a glob metacharacter must not anchor into
/// a DIFFERENT file's hunks. `:(top)a?b.txt` matched the modified sibling
/// `axb.txt` and returned its hunks, so this command used to SUCCEED, storing an
/// anchor whose `start_line`/`end_line` and `rdm:src/` permalink described a
/// file the reviewed range never touched.
#[test]
fn change_comment_refuses_a_glob_path_that_the_change_never_touched() {
    let src = init_source_repo();
    let p = src.path();
    // `a?b.txt` exists at both ends of the range and is never modified;
    // `axb.txt` is what the change actually edits.
    std::fs::write(p.join("a?b.txt"), "fn glob_named() {}\n").unwrap();
    assert!(
        p.join("a?b.txt").exists(),
        "this filesystem rejected '?' in a filename — the glob fixture cannot be built"
    );
    std::fs::write(p.join("axb.txt"), "fn sibling() {}\n").unwrap();
    git(p, &["add", "-A"]);
    git(p, &["commit", "-m", "add both names"]);
    // Rebase the review range so the base already holds both files: only
    // `axb.txt` changes between base and head.
    let base = git_out(p, &["rev-parse", "HEAD"]);
    std::fs::write(p.join("axb.txt"), "fn sibling_renamed() {}\n").unwrap();
    git(p, &["add", "-A"]);
    git(p, &["commit", "-m", "edit axb only"]);

    let plan = init_plan_repo(p);
    create_plan(plan.path(), "design-plan", true);
    let id = start_change_review(
        plan.path(),
        p,
        "change/HEAD",
        &["--base", &base, "--implements", "rdm:plan/design-plan"],
    );

    let out = rdm()
        .arg("--root")
        .arg(plan.path())
        .args([
            "review",
            "comment",
            &id,
            "--path",
            "a?b.txt",
            "--quote",
            "fn glob_named() {}",
            "--body",
            "Should never anchor.",
            "--no-edit",
            "--project",
            "demo",
        ])
        .current_dir(p)
        .assert()
        .failure()
        .get_output()
        .stderr
        .clone();
    let text = String::from_utf8_lossy(&out);
    assert!(
        text.contains("is not touched by"),
        "the untouched-path refusal must name the real problem: {text}"
    );
    assert!(
        !text.contains("axb.txt"),
        "the message must not be derived from the sibling file at all: {text}"
    );
    // The control: the file that really changed still anchors, so the literal
    // pathspec did not simply break anchoring.
    rdm()
        .arg("--root")
        .arg(plan.path())
        .args([
            "review",
            "comment",
            &id,
            "--path",
            "axb.txt",
            "--quote",
            "fn sibling_renamed() {}",
            "--body",
            "The file that really changed.",
            "--no-edit",
            "--project",
            "demo",
        ])
        .current_dir(p)
        .assert()
        .success();
    let j = review_json(plan.path(), p, &id);
    assert_eq!(
        j["comments"].as_array().map(Vec::len),
        Some(1),
        "the refused comment must not have been recorded"
    );
    assert_eq!(j["comments"][0]["anchor"]["path"], "axb.txt");
}

/// Defect 4, first half (AC4). Standing INSIDE the plan repo with the project
/// configuring no `source.repo`, `change/HEAD` used to pin the plan repo's own
/// HEAD and silently mint a review of the plan data. The refusal must name both
/// ways out.
#[test]
fn change_review_start_refuses_the_plan_repo_as_a_source() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    create_plan(plan.path(), "design-plan", true);
    clear_project_source(plan.path(), "demo");
    // Make the plan repo a real checkout with a commit, so the cwd genuinely
    // resolves to a repository (the E6 arm) rather than to no checkout at all.
    git(plan.path(), &["init", "-b", "main"]);
    git(plan.path(), &["add", "-A"]);
    git(plan.path(), &["commit", "-m", "plan repo"]);

    let out = rdm()
        .arg("--root")
        .arg(plan.path())
        .args([
            "review",
            "start",
            "--on",
            "change/HEAD",
            "--implements",
            "rdm:plan/design-plan",
            "--no-edit",
            "--project",
            "demo",
        ])
        .current_dir(plan.path())
        .assert()
        .failure()
        .get_output()
        .stderr
        .clone();
    let text = String::from_utf8_lossy(&out);
    assert!(
        text.contains("the plan repo"),
        "the refusal must say what the current directory is: {text}"
    );
    assert!(
        text.contains("source.repo"),
        "the refusal must name the remedy: {text}"
    );

    // And nothing was recorded.
    let listed = rdm()
        .arg("--root")
        .arg(plan.path())
        .args(["review", "list", "--format", "json", "--project", "demo"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let reviews: Value = serde_json::from_slice(&listed).unwrap();
    assert!(
        reviews
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["target"]["kind"] != "change"),
        "no change review may have been minted: {reviews}"
    );
}

/// Defect 4, second half (AC4). A DERIVED reviewed range with no commits in it
/// is refused; the same command with an explicit `--base` naming a real
/// ancestor still works, which is what proves the guard is scoped to a derived
/// base rather than to `base == head`.
#[test]
fn change_review_start_refuses_a_derived_empty_reviewed_range() {
    let src = init_source_repo();
    let p = src.path();
    // Stand ON the default branch, where merge_base(HEAD, main) == HEAD.
    git(p, &["checkout", "main"]);
    let plan = init_plan_repo(p);
    create_plan(plan.path(), "design-plan", true);

    let out = rdm()
        .arg("--root")
        .arg(plan.path())
        .args([
            "review",
            "start",
            "--on",
            "change/HEAD",
            "--implements",
            "rdm:plan/design-plan",
            "--no-edit",
            "--project",
            "demo",
        ])
        .current_dir(p)
        .assert()
        .failure()
        .get_output()
        .stderr
        .clone();
    let text = String::from_utf8_lossy(&out);
    assert!(
        text.contains("empty reviewed range"),
        "a derived empty range must be refused as such: {text}"
    );
    assert!(
        text.contains("`base`"),
        "the refusal must name the escape hatch: {text}"
    );

    // An explicit `--base` naming a real ancestor is unaffected.
    let root = git_out(p, &["rev-list", "--max-parents=0", "HEAD"]);
    git(p, &["checkout", "topic"]);
    start_change_review(
        plan.path(),
        p,
        "change/HEAD",
        &["--base", &root, "--implements", "rdm:plan/design-plan"],
    );
}

/// A second source repository with its OWN independent history: its own `git
/// init`, its own single commit, no objects in common with the real source. A
/// checkout like this is what an operator has when they forgot to fetch, or
/// pointed `source.repo` at the wrong clone.
fn init_independent_repo() -> TempDir {
    let dir = TempDir::new().unwrap();
    let p = dir.path();
    git(p, &["init", "-b", "main"]);
    std::fs::create_dir_all(p.join("src")).unwrap();
    // The SAME path exists here, so a false "path no longer exists" cannot be
    // excused by the path genuinely being absent.
    std::fs::write(p.join("src/lib.rs"), "fn unrelated() {}\n").unwrap();
    git(p, &["add", "."]);
    git(p, &["commit", "-m", "independent history"]);
    dir
}

/// Defect 5, read path (AC5). Against a checkout that does not contain the
/// reviewed commit, every comment is `unresolved` with the skip stated ONCE in
/// `source_verification_skipped` and NO per-comment `unresolved_reason` — an
/// environmental miss is never dressed up as a verdict about the reviewer's
/// quote.
#[test]
fn change_review_show_reports_a_missing_reviewed_commit_as_a_skip() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    create_plan(plan.path(), "design-plan", true);
    let head = git_out(src.path(), &["rev-parse", "HEAD"]);
    let id = start_change_review(
        plan.path(),
        src.path(),
        "change/HEAD",
        &["--implements", "rdm:plan/design-plan"],
    );
    rdm()
        .arg("--root")
        .arg(plan.path())
        .args([
            "review",
            "comment",
            &id,
            "--path",
            "src/lib.rs",
            "--quote",
            "fn two_renamed() {}",
            "--body",
            "Anchored against the real source.",
            "--no-edit",
            "--project",
            "demo",
        ])
        .current_dir(src.path())
        .assert()
        .success();

    // Repoint the project at a checkout with independent history.
    let other = init_independent_repo();
    set_project_source(plan.path(), "demo", &other.path().to_string_lossy());

    let j = review_json(plan.path(), other.path(), &id);
    let note = j["source_verification_skipped"]
        .as_str()
        .unwrap_or_else(|| panic!("the skip must be reported: {j}"));
    assert!(
        note.contains(&head),
        "the note must name the reviewed commit: {note}"
    );
    assert!(
        note.contains("source.repo") || note.contains("fetch"),
        "the note must name a remedy: {note}"
    );
    for comment in j["comments"].as_array().unwrap() {
        assert_eq!(comment["resolution"]["state"], "unresolved", "{comment}");
        assert!(
            comment["unresolved_reason"].is_null(),
            "an environmental skip must set no per-comment reason: {comment}"
        );
    }
}

/// Defect 5, write path (AC5). `review comment --path` against a checkout
/// lacking the reviewed head reports the missing COMMIT, not a missing path.
#[test]
fn change_comment_reports_a_missing_head_not_a_missing_path() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    create_plan(plan.path(), "design-plan", true);
    let head = git_out(src.path(), &["rev-parse", "HEAD"]);
    let id = start_change_review(
        plan.path(),
        src.path(),
        "change/HEAD",
        &["--implements", "rdm:plan/design-plan"],
    );

    let other = init_independent_repo();
    set_project_source(plan.path(), "demo", &other.path().to_string_lossy());

    let out = rdm()
        .arg("--root")
        .arg(plan.path())
        .args([
            "review",
            "comment",
            &id,
            "--path",
            "src/lib.rs",
            "--quote",
            "fn two_renamed() {}",
            "--body",
            "Should report the commit, not the path.",
            "--no-edit",
            "--project",
            "demo",
        ])
        .current_dir(other.path())
        .assert()
        .failure()
        .get_output()
        .stderr
        .clone();
    let text = String::from_utf8_lossy(&out);
    assert!(
        text.contains("does not contain the reviewed commit") && text.contains(&head),
        "the missing head must be reported as a missing commit: {text}"
    );
    assert!(
        !text.contains("does not exist at"),
        "the path must not be blamed for a missing commit: {text}"
    );
}

// --- AC5/AC7: `--applied-commit` on a change/<sha> review resolves against
// the project's configured source repo, not the plan repo, and stores the
// resolved full SHA rather than the operator's abbreviated input ---

#[test]
fn change_review_applied_commit_resolves_short_sha_against_source_repo() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    create_plan(plan.path(), "design-plan", true);
    let head = git_out(src.path(), &["rev-parse", "HEAD"]);
    let id = start_change_review(
        plan.path(),
        src.path(),
        "change/HEAD",
        &["--implements", "rdm:plan/design-plan"],
    );
    rdm()
        .arg("--root")
        .arg(plan.path())
        .args([
            "review",
            "comment",
            &id,
            "--path",
            "src/lib.rs",
            "--quote",
            "fn two_renamed() {}",
            "--body",
            "Needs a follow-up.",
            "--no-edit",
            "--project",
            "demo",
        ])
        .current_dir(src.path())
        .assert()
        .success();
    rdm()
        .arg("--root")
        .arg(plan.path())
        .args([
            "review",
            "submit",
            &id,
            "--verdict",
            "request-changes",
            "--body",
            "Needs work.",
            "--no-edit",
            "--project",
            "demo",
        ])
        .current_dir(src.path())
        .assert()
        .success();

    // A short prefix of the SOURCE repo's real HEAD resolves.
    rdm()
        .arg("--root")
        .arg(plan.path())
        .args([
            "review",
            "update",
            &id,
            "--comment",
            "1",
            "--status",
            "addressed",
            "--applied-commit",
            &head[..8],
            "--project",
            "demo",
        ])
        .current_dir(src.path())
        .assert()
        .success();

    let j = review_json(plan.path(), src.path(), &id);
    assert_eq!(j["comments"][0]["applied_commit"], head.as_str());
    assert_eq!(j["comments"][0]["applied_commit_repo"], "source");
    assert_eq!(
        j["comments"][0]["applied_commit_link"],
        format!("rdm:src@{head}")
    );
}

#[test]
fn change_review_applied_commit_head_resolves_to_full_source_repo_sha() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    create_plan(plan.path(), "design-plan", true);
    let id = start_change_review(
        plan.path(),
        src.path(),
        "change/HEAD",
        &["--implements", "rdm:plan/design-plan"],
    );
    rdm()
        .arg("--root")
        .arg(plan.path())
        .args([
            "review",
            "comment",
            &id,
            "--path",
            "src/lib.rs",
            "--quote",
            "fn two_renamed() {}",
            "--body",
            "Needs a follow-up.",
            "--no-edit",
            "--project",
            "demo",
        ])
        .current_dir(src.path())
        .assert()
        .success();
    rdm()
        .arg("--root")
        .arg(plan.path())
        .args([
            "review",
            "submit",
            &id,
            "--verdict",
            "request-changes",
            "--body",
            "Needs work.",
            "--no-edit",
            "--project",
            "demo",
        ])
        .current_dir(src.path())
        .assert()
        .success();

    // Give the plan repo a HEAD of its own, distinct from the source repo's,
    // so resolving `HEAD` in the wrong repository would be caught.
    git(
        plan.path(),
        &["commit", "--allow-empty", "--no-verify", "-m", "seed plan"],
    );
    let src_head = git_out(src.path(), &["rev-parse", "HEAD"]);
    let plan_head = git_out(plan.path(), &["rev-parse", "HEAD"]);
    assert_eq!(src_head.len(), 40);
    assert_ne!(
        src_head, plan_head,
        "fixture must give the two repos different HEADs"
    );

    // The literal `HEAD` expands in the SOURCE repo for a change review.
    rdm()
        .arg("--root")
        .arg(plan.path())
        .args([
            "review",
            "update",
            &id,
            "--comment",
            "1",
            "--status",
            "addressed",
            "--applied-commit",
            "HEAD",
            "--project",
            "demo",
        ])
        .current_dir(src.path())
        .assert()
        .success();

    let j = review_json(plan.path(), src.path(), &id);
    assert_eq!(j["comments"][0]["applied_commit"], src_head.as_str());
    assert_ne!(j["comments"][0]["applied_commit"], plan_head.as_str());
}

#[test]
fn change_review_applied_commit_refuses_a_sha_only_in_an_unrelated_repo() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    create_plan(plan.path(), "design-plan", true);
    let id = start_change_review(
        plan.path(),
        src.path(),
        "change/HEAD",
        &["--implements", "rdm:plan/design-plan"],
    );
    rdm()
        .arg("--root")
        .arg(plan.path())
        .args([
            "review",
            "comment",
            &id,
            "--path",
            "src/lib.rs",
            "--quote",
            "fn two_renamed() {}",
            "--body",
            "Needs a follow-up.",
            "--no-edit",
            "--project",
            "demo",
        ])
        .current_dir(src.path())
        .assert()
        .success();
    rdm()
        .arg("--root")
        .arg(plan.path())
        .args([
            "review",
            "submit",
            &id,
            "--verdict",
            "request-changes",
            "--body",
            "Needs work.",
            "--no-edit",
            "--project",
            "demo",
        ])
        .current_dir(src.path())
        .assert()
        .success();

    // This SHA is a real commit, but only in a repo unrelated to both the
    // project's configured source and the plan repo — so it resolves in
    // neither place looked.
    let unrelated = init_unrelated_repo();
    let unrelated_head = git_out(unrelated.path(), &["rev-parse", "HEAD"]);

    let out = rdm()
        .arg("--root")
        .arg(plan.path())
        .args([
            "review",
            "update",
            &id,
            "--comment",
            "1",
            "--applied-commit",
            &unrelated_head,
            "--project",
            "demo",
        ])
        .current_dir(src.path())
        .assert()
        .failure()
        .get_output()
        .stderr
        .clone();
    let text = String::from_utf8_lossy(&out);
    assert!(
        text.contains("does not resolve to a commit"),
        "must refuse the unresolvable sha: {text}"
    );
    assert!(
        names_path(&text, src.path()),
        "must name the source repo checked: {text}"
    );
    assert!(
        names_path(&text, plan.path()),
        "must name the plan repo checked too: {text}"
    );

    let j = review_json(plan.path(), src.path(), &id);
    assert!(j["comments"][0]["applied_commit"].is_null());
}

/// Rework round 1, item 2 (code review 2026-09-23-1828-5aca, finding
/// `unreachable-repo-reported-as-missing-commit`). When the checked path
/// exists but is not a git checkout at all, `--applied-commit` must say so —
/// not report the SHA as "does not resolve", which would send the operator
/// off to recheck a SHA that was never the problem.
#[test]
fn change_review_applied_commit_refuses_when_source_is_not_a_git_checkout() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    create_plan(plan.path(), "design-plan", true);
    let id = start_change_review(
        plan.path(),
        src.path(),
        "change/HEAD",
        &["--implements", "rdm:plan/design-plan"],
    );
    rdm()
        .arg("--root")
        .arg(plan.path())
        .args([
            "review",
            "comment",
            &id,
            "--path",
            "src/lib.rs",
            "--quote",
            "fn two_renamed() {}",
            "--body",
            "Needs a follow-up.",
            "--no-edit",
            "--project",
            "demo",
        ])
        .current_dir(src.path())
        .assert()
        .success();
    rdm()
        .arg("--root")
        .arg(plan.path())
        .args([
            "review",
            "submit",
            &id,
            "--verdict",
            "request-changes",
            "--body",
            "Needs work.",
            "--no-edit",
            "--project",
            "demo",
        ])
        .current_dir(src.path())
        .assert()
        .success();

    // Reconfigure the project's source to a plain directory: it exists, but
    // it is not a git repository at all.
    let not_a_repo = TempDir::new().unwrap();
    std::fs::write(not_a_repo.path().join("README.md"), "plain dir\n").unwrap();
    set_project_source(plan.path(), "demo", &not_a_repo.path().to_string_lossy());

    let out = rdm()
        .arg("--root")
        .arg(plan.path())
        .args([
            "review",
            "update",
            &id,
            "--comment",
            "1",
            "--applied-commit",
            "0123456",
            "--project",
            "demo",
        ])
        .current_dir(not_a_repo.path())
        .assert()
        .failure()
        .get_output()
        .stderr
        .clone();
    let text = String::from_utf8_lossy(&out);
    assert!(
        text.contains("not a git checkout"),
        "must name the real cause at the source repo: {text}"
    );
    assert!(
        names_path(&text, not_a_repo.path()),
        "must name the path that is not a git checkout: {text}"
    );
    // The SHA is commit-shaped, so the plan repo was looked in as well.
    assert!(
        names_path(&text, plan.path()),
        "must name the plan repo checked too: {text}"
    );
}

/// Rework round 1, item 2. A well-formed but unknown abbreviated SHA still
/// gets the "does not resolve" refusal (the checkout IS a real git repo, so
/// this is genuinely a missing-commit case) — but now with a hint that an
/// abbreviated SHA may be ambiguous, since the operator cannot tell "no such
/// commit" apart from "this prefix matches more than one" from the same
/// underlying `Ok(None)`.
#[test]
fn change_review_applied_commit_unknown_short_sha_hints_at_ambiguity() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    create_plan(plan.path(), "design-plan", true);
    let id = start_change_review(
        plan.path(),
        src.path(),
        "change/HEAD",
        &["--implements", "rdm:plan/design-plan"],
    );
    rdm()
        .arg("--root")
        .arg(plan.path())
        .args([
            "review",
            "comment",
            &id,
            "--path",
            "src/lib.rs",
            "--quote",
            "fn two_renamed() {}",
            "--body",
            "Needs a follow-up.",
            "--no-edit",
            "--project",
            "demo",
        ])
        .current_dir(src.path())
        .assert()
        .success();
    rdm()
        .arg("--root")
        .arg(plan.path())
        .args([
            "review",
            "submit",
            &id,
            "--verdict",
            "request-changes",
            "--body",
            "Needs work.",
            "--no-edit",
            "--project",
            "demo",
        ])
        .current_dir(src.path())
        .assert()
        .success();

    let out = rdm()
        .arg("--root")
        .arg(plan.path())
        .args([
            "review",
            "update",
            &id,
            "--comment",
            "1",
            "--applied-commit",
            "0123456",
            "--project",
            "demo",
        ])
        .current_dir(src.path())
        .assert()
        .failure()
        .get_output()
        .stderr
        .clone();
    let text = String::from_utf8_lossy(&out);
    assert!(
        text.contains("does not resolve to a commit"),
        "a real git repo with no matching commit is genuinely unresolvable: {text}"
    );
    assert!(
        text.contains(
            "if this is an abbreviated SHA, it may be ambiguous; try a longer prefix or the full SHA"
        ),
        "must hint that an abbreviated SHA may be ambiguous: {text}"
    );
}

// --- per-project default_branch feeds the change/ merge-base ---

/// A source repo whose `develop` and `main` diverge: `develop` carries one
/// commit beyond the shared root, `topic` branches from `develop`, and `main`
/// then gains its own commit. The merge-bases of `topic` with `main` and with
/// `develop` therefore differ.
fn init_diverged_source_repo() -> TempDir {
    let dir = TempDir::new().unwrap();
    let p = dir.path();
    git(p, &["init", "-b", "main"]);
    std::fs::create_dir_all(p.join("src")).unwrap();
    std::fs::write(p.join("src/lib.rs"), BASE_FILE).unwrap();
    git(p, &["add", "."]);
    git(p, &["commit", "-m", "base"]);
    git(p, &["checkout", "-b", "develop"]);
    std::fs::write(p.join("develop.txt"), "develop\n").unwrap();
    git(p, &["add", "."]);
    git(p, &["commit", "-m", "develop work"]);
    git(p, &["checkout", "-b", "topic"]);
    std::fs::write(p.join("src/lib.rs"), HEAD_FILE).unwrap();
    git(p, &["add", "."]);
    git(p, &["commit", "-m", "rename two"]);
    git(p, &["checkout", "main"]);
    std::fs::write(p.join("main.txt"), "main\n").unwrap();
    git(p, &["add", "."]);
    git(p, &["commit", "-m", "main work"]);
    git(p, &["checkout", "topic"]);
    dir
}

fn set_project_default_branch(plan: &Path, project: &str, branch: &str) {
    let path = plan.join("rdm.toml");
    let existing = std::fs::read_to_string(&path).unwrap_or_default();
    std::fs::write(
        &path,
        format!("{existing}\n[projects.{project}]\ndefault_branch = \"{branch}\"\n"),
    )
    .unwrap();
}

#[test]
fn change_review_base_follows_the_projects_default_branch() {
    let src = init_diverged_source_repo();
    let plan = init_plan_repo(src.path());
    set_project_default_branch(plan.path(), "demo", "develop");
    create_plan(plan.path(), "design-plan", true);
    let develop_base = git_out(src.path(), &["merge-base", "develop", "topic"]);
    let main_base = git_out(src.path(), &["merge-base", "main", "topic"]);
    assert_ne!(develop_base, main_base, "the fixture branches must diverge");

    let id = start_change_review(
        plan.path(),
        src.path(),
        "change/HEAD",
        &["--implements", "rdm:plan/design-plan"],
    );
    let j = review_json(plan.path(), src.path(), &id);
    assert_eq!(j["target"]["base"], develop_base);
}

#[test]
fn change_review_frontmatter_default_branch_wins_over_the_projects_config() {
    let src = init_diverged_source_repo();
    let plan = init_plan_repo(src.path());
    set_project_default_branch(plan.path(), "demo", "develop");
    create_plan(plan.path(), "design-plan", true);
    let project_path = plan.path().join("projects/demo/project.md");
    let mut project = rdm_core::document::Document::<rdm_core::model::Project>::parse(
        &std::fs::read_to_string(&project_path).unwrap(),
    )
    .unwrap();
    project.frontmatter.source.as_mut().unwrap().default_branch = Some("main".to_string());
    std::fs::write(project_path, project.render().unwrap()).unwrap();
    let main_base = git_out(src.path(), &["merge-base", "main", "topic"]);

    let id = start_change_review(
        plan.path(),
        src.path(),
        "change/HEAD",
        &["--implements", "rdm:plan/design-plan"],
    );
    let j = review_json(plan.path(), src.path(), &id);
    assert_eq!(j["target"]["base"], main_base);
}

// --- A review's commit references become real links (derive on read) ---

/// Runs `rdm <args> --project demo` against `plan` from `cwd`, returning
/// the exit success flag, stdout, and stderr.
fn run_rdm(plan: &Path, cwd: &Path, args: &[&str]) -> (bool, String, String) {
    let out = rdm()
        .arg("--root")
        .arg(plan)
        .args(args)
        .args(["--project", "demo"])
        .current_dir(cwd)
        .output()
        .unwrap();
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).to_string(),
        String::from_utf8_lossy(&out.stderr).to_string(),
    )
}

/// Like [`run_rdm`] with `--format json`, asserting success and parsing
/// stdout.
fn rdm_json(plan: &Path, cwd: &Path, args: &[&str]) -> Value {
    let mut full: Vec<&str> = args.to_vec();
    full.extend(["--format", "json"]);
    let (ok, stdout, stderr) = run_rdm(plan, cwd, &full);
    assert!(ok, "rdm {args:?} failed: {stderr}");
    serde_json::from_str(&stdout).unwrap_or_else(|e| panic!("{e}: {stdout}"))
}

/// Writes a review file byte-for-byte into the temp plan repo, in the on-disk
/// format `docs/specs/plan-data/review-comments.md#fields` documents — for
/// stored values the CLI would refuse to write (a SHA absent from the source
/// repo, a legacy unvalidated `applied_commit`).
fn write_raw_review(plan: &Path, id: &str, yaml: &str) {
    let dir = plan.join("projects/demo/reviews");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(format!("{id}.md")), yaml).unwrap();
}

/// A change review started from `topic` (head = topic tip, base = `main`)
/// with one comment, submitted, and that comment addressed with
/// `--applied-commit <main sha>`. Returns the review id.
fn seed_addressed_change_review(plan: &Path, src: &Path, main_sha: &str) -> String {
    create_plan(plan, "design-plan", true);
    let id = start_change_review(
        plan,
        src,
        "change/HEAD",
        &["--implements", "rdm:plan/design-plan"],
    );
    for args in [
        vec![
            "review",
            "comment",
            &id,
            "--path",
            "src/lib.rs",
            "--quote",
            "fn two_renamed() {}",
            "--body",
            "Rename back.",
            "--no-edit",
        ],
        vec![
            "review",
            "submit",
            &id,
            "--verdict",
            "request-changes",
            "--body",
            "Needs work.",
            "--no-edit",
        ],
        vec![
            "review",
            "update",
            &id,
            "--comment",
            "1",
            "--status",
            "addressed",
            "--applied-commit",
            main_sha,
        ],
    ] {
        let (ok, _, stderr) = run_rdm(plan, src, &args);
        assert!(ok, "rdm {args:?} failed: {stderr}");
    }
    id
}

#[test]
fn change_review_commit_refs_are_emitted_as_resolvable_commit_links() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    let topic = git_out(src.path(), &["rev-parse", "topic"]);
    let main = git_out(src.path(), &["rev-parse", "main"]);
    let merge_base = git_out(src.path(), &["merge-base", "main", "topic"]);
    let id = seed_addressed_change_review(plan.path(), src.path(), &main);

    let j = review_json(plan.path(), src.path(), &id);
    assert_eq!(j["head_link"], format!("rdm:src@{topic}"));
    assert_eq!(j["base_link"], format!("rdm:src@{merge_base}"));
    assert_eq!(
        j["comments"][0]["applied_commit_link"],
        format!("rdm:src@{main}")
    );

    for (link, rev) in [
        (j["head_link"].as_str().unwrap(), &topic),
        (j["base_link"].as_str().unwrap(), &merge_base),
        (
            j["comments"][0]["applied_commit_link"].as_str().unwrap(),
            &main,
        ),
    ] {
        let resolved = rdm_json(plan.path(), src.path(), &["link", "resolve", link]);
        assert_eq!(resolved["kind"], "commit", "{resolved}");
        assert_eq!(resolved["rev"], rev.as_str(), "{resolved}");
    }

    // Verified against the seeded source checkout: every one resolves.
    let (ok, stdout, stderr) = run_rdm(
        plan.path(),
        src.path(),
        &["link", "check", "--format", "json"],
    );
    assert!(ok, "link check failed: {stdout}{stderr}");
    let report: Value = serde_json::from_str(&stdout).unwrap();
    assert!(report["path_verification_skipped"].is_null(), "{report}");
    assert_eq!(report["unresolved_commits"], serde_json::json!([]));
    assert!(
        report["commit_links_checked"].as_u64().unwrap() >= 3,
        "{report}"
    );
}

#[test]
fn link_check_reports_a_dangling_review_commit_ref_by_review_and_field_without_failing() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    let head = git_out(src.path(), &["rev-parse", "topic"]);
    let missing_base = "0123456789abcdef0123456789abcdef01234567";
    let missing_fix = "fedcba9876543210fedcba9876543210fedcba98";
    let id = "2026-07-01-1430-dead";
    write_raw_review(
        plan.path(),
        id,
        &format!(
            "---
id: {id}
author: ed
target:
  kind: change
  head: {head}
  base: {missing_base}
state: submitted
verdict: request-changes
created: 2026-07-01T14:30:00Z
comments:
  - id: 1
    status: open
    body: Still open.
  - id: 2
    status: addressed
    applied_commit: {missing_fix}
    body: Fixed elsewhere.
---
Summary.
"
        ),
    );

    let (ok, stdout, stderr) = run_rdm(
        plan.path(),
        src.path(),
        &["link", "check", "--format", "json"],
    );
    assert!(
        ok,
        "an unresolved commit must not fail link check: {stderr}"
    );
    let report: Value = serde_json::from_str(&stdout).unwrap();
    let unresolved = report["unresolved_commits"].as_array().unwrap();
    assert_eq!(
        unresolved,
        &vec![
            serde_json::json!({
                "document": format!("review/{id}"),
                "kind": "review",
                "id": id,
                "comment": null,
                "field": "base",
                "uri": format!("rdm:src@{missing_base}"),
                "rev": missing_base,
            }),
            serde_json::json!({
                "document": format!("review/{id}#comment-2"),
                "kind": "review",
                "id": id,
                "comment": 2,
                "field": "applied_commit",
                "uri": format!("rdm:src@{missing_fix}"),
                "rev": missing_fix,
            }),
        ],
        "{report}"
    );
    assert!(unresolved.iter().all(|u| u["rev"] != head.as_str()));

    let (ok, stdout, stderr) = run_rdm(plan.path(), src.path(), &["link", "check"]);
    assert!(ok, "human link check must also pass: {stderr}");
    assert!(stdout.contains(&format!("review/{id} [base]")), "{stdout}");
    assert!(
        stdout.contains(&format!("review/{id}#comment-2 [applied_commit]")),
        "{stdout}"
    );
}

#[test]
fn backlinks_to_a_commit_find_the_reviews_recorded_against_it() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    let topic = git_out(src.path(), &["rev-parse", "topic"]);
    let main = git_out(src.path(), &["rev-parse", "main"]);
    let id = seed_addressed_change_review(plan.path(), src.path(), &main);
    let abbrev = &main[..7];
    let task_body = format!("Landed in [base](rdm:src@{abbrev}).");
    let (ok, _, stderr) = run_rdm(
        plan.path(),
        src.path(),
        &[
            "task",
            "create",
            "landed",
            "--title",
            "Landed",
            "--body",
            &task_body,
            "--no-edit",
        ],
    );
    assert!(ok, "{stderr}");

    let head_ref = format!("rdm:src@{topic}");
    let entries = rdm_json(plan.path(), src.path(), &["backlinks", &head_ref]);
    assert_eq!(
        entries,
        serde_json::json!([{
            "document": format!("review/{id}"),
            "kind": "review",
            "id": id,
            "comment": null,
            "found_in": "field",
            "field": "head",
            "link": head_ref,
            "rev": topic,
            "level": "commit",
            "unverified": false,
        }])
    );

    let main_ref = format!("src@{abbrev}");
    let entries = rdm_json(plan.path(), src.path(), &["backlinks", &main_ref]);
    let entries = entries.as_array().unwrap();
    assert!(
        entries
            .iter()
            .any(|e| e["kind"] == "task" && e["slug"] == "landed" && e["range_start"].is_u64()),
        "{entries:?}"
    );
    assert!(
        entries.iter().any(|e| e["kind"] == "review"
            && e["id"] == id.as_str()
            && e["comment"].is_null()
            && e["field"] == "base"),
        "{entries:?}"
    );
    assert!(
        entries.iter().any(|e| e["kind"] == "review"
            && e["id"] == id.as_str()
            && e["comment"] == 1
            && e["field"] == "applied_commit"),
        "{entries:?}"
    );
    assert_eq!(entries.len(), 3, "{entries:?}");

    let (ok, stdout, stderr) = run_rdm(plan.path(), src.path(), &["backlinks", &head_ref]);
    assert!(ok, "{stderr}");
    let row = format!("review/{id} head {head_ref} commit");
    assert!(
        stdout
            .lines()
            .any(|line| line.split_whitespace().collect::<Vec<_>>().join(" ") == row),
        "{stdout}"
    );

    // A file is a backlinks target too: the seeded range comment is on it.
    let entries = rdm_json(
        plan.path(),
        src.path(),
        &["backlinks", "rdm:src/src/lib.rs"],
    );
    assert!(
        entries
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["id"] == id.as_str()
                && e["comment"] == 1
                && e["found_in"] == "anchor"
                && e["level"] == "range"),
        "{entries}"
    );
}

#[test]
fn plan_document_review_applied_commit_is_never_a_source_commit_link() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    let (ok, _, stderr) = run_rdm(
        plan.path(),
        plan.path(),
        &[
            "task",
            "create",
            "fix-login",
            "--title",
            "Fix login",
            "--body",
            "Fix the login flow.",
            "--no-edit",
        ],
    );
    assert!(ok, "{stderr}");
    let (ok, stdout, stderr) = run_rdm(
        plan.path(),
        plan.path(),
        &["review", "start", "--on", "task/fix-login", "--no-edit"],
    );
    assert!(ok, "{stderr}");
    let id = stdout.split('\'').nth(1).unwrap().to_string();
    for args in [
        vec![
            "review",
            "comment",
            &id,
            "--body",
            "Tighten this.",
            "--no-edit",
        ],
        vec![
            "review",
            "submit",
            &id,
            "--verdict",
            "request-changes",
            "--no-edit",
        ],
    ] {
        let (ok, _, stderr) = run_rdm(plan.path(), plan.path(), &args);
        assert!(ok, "rdm {args:?} failed: {stderr}");
    }
    // `--applied-commit HEAD` resolves in the *plan* repo, which needs a
    // commit — a SHA the source repo never has.
    git(plan.path(), &["add", "-A"]);
    git(plan.path(), &["commit", "-m", "seed plan repo"]);
    let (ok, _, stderr) = run_rdm(
        plan.path(),
        plan.path(),
        &[
            "review",
            "update",
            &id,
            "--comment",
            "1",
            "--status",
            "addressed",
            "--applied-commit",
            "HEAD",
        ],
    );
    assert!(ok, "review update failed: {stderr}");

    let j = rdm_json(plan.path(), src.path(), &["review", "show", &id]);
    let sha = j["comments"][0]["applied_commit"]
        .as_str()
        .unwrap_or_else(|| panic!("no applied_commit in {j}"))
        .to_string();
    assert!(j.get("head_link").is_none(), "{j}");
    assert!(j.get("base_link").is_none(), "{j}");
    assert!(j["comments"][0].get("applied_commit_link").is_none(), "{j}");

    let (ok, stdout, stderr) = run_rdm(
        plan.path(),
        src.path(),
        &["link", "check", "--format", "json"],
    );
    assert!(ok, "{stdout}{stderr}");
    let report: Value = serde_json::from_str(&stdout).unwrap();
    assert!(
        report["unresolved_commits"]
            .as_array()
            .unwrap()
            .iter()
            .all(|u| u["rev"] != sha.as_str()),
        "{report}"
    );

    // A commit query resolves its SHA in the source checkout first, and a
    // plan-repo SHA is not a commit there: the query is refused rather than
    // matched against the plan-document review.
    let commit_ref = format!("rdm:src@{sha}");
    let (ok, stdout, stderr) = run_rdm(plan.path(), src.path(), &["backlinks", &commit_ref]);
    assert!(
        !ok,
        "a plan-repo SHA must not answer as a source commit: {stdout}"
    );
    assert!(stderr.contains("does not name a commit"), "{stderr}");
    assert!(!stdout.contains(id.as_str()), "{stdout}");
}

#[test]
fn a_review_written_before_this_phase_still_loads_and_checks() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    let head = git_out(src.path(), &["rev-parse", "topic"]);
    let main = git_out(src.path(), &["rev-parse", "main"]);
    let abbrev = &main[..12];
    let id = "2026-07-01-1430-0ld1";
    // The pre-change format, verbatim: no `base` key, an abbreviated
    // `applied_commit`, and a legacy unvalidated one.
    write_raw_review(
        plan.path(),
        id,
        &format!(
            "---
id: {id}
author: ed
target:
  kind: change
  head: {head}
state: submitted
verdict: request-changes
created: 2026-07-01T14:30:00Z
comments:
  - id: 1
    status: addressed
    applied_commit: {abbrev}
    body: Fixed.
  - id: 2
    status: addressed
    applied_commit: HEAD
    body: Fixed too.
---
Summary.
"
        ),
    );

    let j = review_json(plan.path(), src.path(), id);
    assert_eq!(j["head_link"], format!("rdm:src@{head}"));
    assert!(j.get("base_link").is_none(), "{j}");
    assert_eq!(
        j["comments"][0]["applied_commit_link"],
        format!("rdm:src@{abbrev}")
    );
    assert_eq!(j["comments"][0]["applied_commit_repo"], "source");
    assert_eq!(j["comments"][1]["applied_commit"], "HEAD");
    assert!(j["comments"][1].get("applied_commit_link").is_none(), "{j}");

    let (ok, stdout, stderr) = run_rdm(
        plan.path(),
        src.path(),
        &["link", "check", "--format", "json"],
    );
    assert!(ok, "{stdout}{stderr}");
    let report: Value = serde_json::from_str(&stdout).unwrap();
    assert!(report["path_verification_skipped"].is_null(), "{report}");
    assert_eq!(report["unresolved_commits"], serde_json::json!([]));
}

// --- anchor state and intended path (code-as-linkable-target phase 3) ---

/// Runs `rdm review comment <id> <args…> --no-edit --project demo` from the
/// source checkout and returns the raw output, success or not.
fn review_comment(plan: &Path, source: &Path, id: &str, args: &[&str]) -> std::process::Output {
    rdm()
        .arg("--root")
        .arg(plan)
        .args(["review", "comment", id])
        .args(args)
        .args(["--no-edit", "--project", "demo"])
        .current_dir(source)
        .output()
        .unwrap()
}

/// A change review started on the fixture's `topic` tip.
fn fixture_change_review(src: &Path, plan: &Path) -> String {
    create_plan(plan, "design-plan", true);
    start_change_review(
        plan,
        src,
        "change/HEAD",
        &["--implements", "rdm:plan/design-plan"],
    )
}

/// AC1: a comment written with a degradation reason and an intended path
/// round-trips both unchanged through `review show --format json`.
#[test]
fn anchor_state_and_intended_path_round_trip_through_review_show() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    let id = fixture_change_review(src.path(), plan.path());
    let out = review_comment(
        plan.path(),
        src.path(),
        &id,
        &[
            "--anchor-state",
            "path-missing",
            "--intended-path",
            "src/x.rs",
            "--body",
            "The finding named a file this change does not have.",
        ],
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let j = review_json(plan.path(), src.path(), &id);
    let c = &j["comments"][0];
    assert_eq!(c["anchor_state"], "path-missing");
    assert_eq!(c["intended_path"], "src/x.rs");
    assert!(c["anchor"].is_null());
}

/// A review file in the format every review had before `anchor_state`
/// existed: one anchorless comment, and neither new key anywhere.
const LEGACY_CHANGE_REVIEW: &str = "---
id: 2026-01-01-0000-lgcy
author: legacy
target:
  kind: change
  head: aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
  base: bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb
state: submitted
verdict: comment
created: 2026-01-01T00:00:00Z
submitted: 2026-01-01T00:05:00Z
comments:
- id: 1
  status: open
  body: A comment written before anchor_state existed.
---
Legacy review.
";

/// Writes [`LEGACY_CHANGE_REVIEW`] into the plan repo and returns its id.
fn write_legacy_review(plan: &Path) -> String {
    let dir = plan.join("projects/demo/reviews");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("2026-01-01-0000-lgcy.md"), LEGACY_CHANGE_REVIEW).unwrap();
    "2026-01-01-0000-lgcy".to_string()
}

/// AC3: a pre-change review still loads, and its anchorless comment reports
/// `not-recorded` — never `whole-document`.
#[test]
fn a_pre_anchor_state_review_loads_and_reports_not_recorded() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    let id = write_legacy_review(plan.path());
    let j = review_json(plan.path(), src.path(), &id);
    let c = &j["comments"][0];
    assert_eq!(c["anchor_state"], "not-recorded");
    assert!(c.get("intended_path").is_none(), "{c}");
    // Reading never rewrites the file.
    let on_disk = std::fs::read_to_string(
        plan.path()
            .join("projects/demo/reviews")
            .join(format!("{id}.md")),
    )
    .unwrap();
    assert_eq!(on_disk, LEGACY_CHANGE_REVIEW);
}

/// AC2: all four categories side by side — deliberately whole-document, a
/// persist-time reason, a run-time refusal recorded by the fall-back mode
/// (with its intended path), and not recorded (the legacy fixture).
#[test]
fn every_anchor_state_category_is_distinguishable() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    let id = fixture_change_review(src.path(), plan.path());

    // 1. Body only: whole-document on purpose.
    let out = review_comment(plan.path(), src.path(), &id, &["--body", "Overall: fine."]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );

    // 2. A persist-time reason, recorded by the writer.
    let out = review_comment(
        plan.path(),
        src.path(),
        &id,
        &[
            "--anchor-state",
            "outside-hunk",
            "--intended-path",
            "src/lib.rs",
            "--body",
            "Dropped before asking.",
        ],
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );

    // 3. A run-time refusal recorded by the fall-back mode.
    let out = review_comment(
        plan.path(),
        src.path(),
        &id,
        &[
            "--path",
            "src/lib.rs",
            "--quote",
            "absent text",
            "--on-anchor-failure",
            "whole-document",
            "--body",
            "Refused at run time.",
            "--format",
            "json",
        ],
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    // The stored comment, with the refusal as a warning beside it.
    let printed: Value = serde_json::from_slice(&out.stdout).unwrap();
    let line = &printed["output"];
    assert_eq!(line["review_id"], id.as_str());
    assert_eq!(line["comment_id"], 3);
    assert_eq!(line["anchored"], false);
    assert_eq!(line["anchor_state"], "quote-not-found");
    assert_eq!(line["intended_path"], "src/lib.rs");
    let warning = printed["warnings"][0]["message"].as_str().unwrap();
    assert!(
        warning.starts_with("anchor refused (") && warning.ends_with("stored whole-document"),
        "the refusal is reported as a warning: {printed}"
    );

    let j = review_json(plan.path(), src.path(), &id);
    let states: Vec<&Value> = j["comments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| &c["anchor_state"])
        .collect();
    assert_eq!(
        states,
        ["whole-document", "outside-hunk", "quote-not-found"]
    );
    assert!(j["comments"][0].get("intended_path").is_none());
    assert_eq!(j["comments"][1]["intended_path"], "src/lib.rs");
    assert_eq!(j["comments"][2]["intended_path"], "src/lib.rs");

    // 4. Not recorded — a review in the pre-change format.
    let legacy = write_legacy_review(plan.path());
    let j = review_json(plan.path(), src.path(), &legacy);
    assert_eq!(j["comments"][0]["anchor_state"], "not-recorded");
}

/// The fall-back mode anchors normally when core accepts the anchor, and
/// its JSON line says so.
#[test]
fn fall_back_mode_reports_an_anchored_comment() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    let id = fixture_change_review(src.path(), plan.path());
    let out = review_comment(
        plan.path(),
        src.path(),
        &id,
        &[
            "--path",
            "src/lib.rs",
            "--quote",
            "fn two_renamed() {}",
            "--on-anchor-failure",
            "whole-document",
            "--body",
            "Anchors fine.",
            "--format",
            "json",
        ],
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let line: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(
        line,
        serde_json::json!({ "review_id": id, "comment_id": 1, "anchored": true })
    );
    let j = review_json(plan.path(), src.path(), &id);
    assert_eq!(j["comments"][0]["anchor"]["anchor_type"], "file-quote");
    assert!(j["comments"][0].get("anchor_state").is_none());
}

/// An unknown `--anchor-state` is rejected, naming every accepted value.
#[test]
fn an_unknown_anchor_state_is_rejected_listing_every_accepted_value() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    let id = fixture_change_review(src.path(), plan.path());
    let out = review_comment(
        plan.path(),
        src.path(),
        &id,
        &["--anchor-state", "bogus", "--body", "x"],
    );
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    for state in rdm_core::model::AnchorState::KNOWN {
        assert!(
            stderr.contains(state.as_str()),
            "stderr omits {}: {stderr}",
            state.as_str()
        );
    }
    let j = review_json(plan.path(), src.path(), &id);
    assert!(j["comments"].as_array().unwrap().is_empty());
}

// --- reverse lookup from a code location (code-as-linkable-target phase 4) ---

/// Task A's body: a floating one-line link to `src/lib.rs`.
const TASK_A_BODY: &str = "Line one: [l1](rdm:src/src/lib.rs#L1).";

/// Creates task `slug` with `body` from the source checkout.
fn create_task_with_body(plan: &Path, src: &Path, slug: &str, body: &str) {
    let (ok, _, stderr) = run_rdm(
        plan,
        src,
        &[
            "task",
            "create",
            slug,
            "--title",
            slug,
            "--body",
            body,
            "--no-edit",
        ],
    );
    assert!(ok, "task create {slug} failed: {stderr}");
}

/// A change review on `topic` with four comments — (1) a range on line 2,
/// (2) a real `outside-hunk` refusal on `src/lib.rs` (the file exists at
/// head), (3) a whole-document comment, (4) an intended path that does not
/// exist — plus task `a-floating` linking `rdm:src/src/lib.rs#L1` and task
/// `b-elsewhere` linking another path. Returns the review id.
fn seed_reverse_lookup(plan: &Path, src: &Path) -> String {
    let id = fixture_change_review(src, plan);
    let comments: [&[&str]; 4] = [
        &[
            "--path",
            "src/lib.rs",
            "--quote",
            "fn two_renamed() {}",
            "--body",
            "Range.",
        ],
        &[
            "--path",
            "src/lib.rs",
            "--quote",
            "fn one() {}",
            "--on-anchor-failure",
            "whole-document",
            "--body",
            "Outside the hunk.",
        ],
        &["--body", "Overall."],
        &[
            "--anchor-state",
            "path-missing",
            "--intended-path",
            "src/gone.rs",
            "--body",
            "Gone.",
        ],
    ];
    for args in comments {
        let out = review_comment(plan, src, &id, args);
        assert!(
            out.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    create_task_with_body(plan, src, "a-floating", TASK_A_BODY);
    create_task_with_body(
        plan,
        src,
        "b-elsewhere",
        "Other: [x](rdm:src/src/other.rs#L1).",
    );
    id
}

/// Each entry's identity: a task's slug, or `comment-<n>` for a review
/// comment.
fn entry_keys(entries: &Value) -> Vec<String> {
    entries
        .as_array()
        .unwrap()
        .iter()
        .map(|e| match e["kind"].as_str().unwrap() {
            "task" => e["slug"].as_str().unwrap().to_string(),
            _ => format!("comment-{}", e["comment"]),
        })
        .collect()
}

/// AC1 + AC2: a path query returns every comment and document anchored to
/// the file — including the failed-anchor comment as a file-level match —
/// each with a resolvable link; the commit-level comments answer only the
/// commit query, although the change's diff touches the file.
#[test]
fn backlinks_on_a_source_path_returns_its_comments_and_documents() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    let topic = git_out(src.path(), &["rev-parse", "topic"]);
    let id = seed_reverse_lookup(plan.path(), src.path());

    let entries = rdm_json(
        plan.path(),
        src.path(),
        &["backlinks", "rdm:src/src/lib.rs"],
    );
    let link_start = TASK_A_BODY.find('[').unwrap();
    let link_end = TASK_A_BODY.rfind(')').unwrap() + 1;
    assert_eq!(
        entries,
        serde_json::json!([
            {
                "document": "task/a-floating",
                "kind": "task",
                "slug": "a-floating",
                "found_in": "body",
                "range_start": link_start,
                "range_end": link_end,
                "link": "rdm:src/src/lib.rs#L1",
                "path": "src/lib.rs",
                "lines": { "start": 1, "end": 1 },
                "level": "range",
                "unverified": false,
            },
            {
                "document": format!("review/{id}#comment-1"),
                "kind": "review",
                "id": id,
                "comment": 1,
                "found_in": "anchor",
                "link": format!("rdm:src/src/lib.rs@{topic}#L2"),
                "path": "src/lib.rs",
                "rev": topic,
                "lines": { "start": 2, "end": 2 },
                "level": "range",
                "unverified": false,
            },
            {
                "document": format!("review/{id}#comment-2"),
                "kind": "review",
                "id": id,
                "comment": 2,
                "found_in": "anchor",
                "link": format!("rdm:src/src/lib.rs@{topic}"),
                "path": "src/lib.rs",
                "rev": topic,
                "level": "file",
                "reason": "outside-hunk",
                "unverified": false,
            },
        ])
    );
    for entry in entries.as_array().unwrap() {
        let link = entry["link"].as_str().unwrap();
        let (ok, _, stderr) = run_rdm(
            plan.path(),
            src.path(),
            &["link", "resolve", link, "--format", "json"],
        );
        assert!(ok, "link resolve {link} failed: {stderr}");
    }

    let head_ref = format!("src@{topic}");
    let at_commit = rdm_json(plan.path(), src.path(), &["backlinks", &head_ref]);
    assert_eq!(
        at_commit,
        serde_json::json!([
            {
                "document": format!("review/{id}"),
                "kind": "review",
                "id": id,
                "comment": null,
                "found_in": "field",
                "field": "head",
                "link": format!("rdm:src@{topic}"),
                "rev": topic,
                "level": "commit",
                "unverified": false,
            },
            {
                "document": format!("review/{id}#comment-3"),
                "kind": "review",
                "id": id,
                "comment": 3,
                "found_in": "anchor",
                "link": format!("rdm:src@{topic}"),
                "rev": topic,
                "level": "commit",
                "reason": "whole-document",
                "unverified": false,
            },
            {
                "document": format!("review/{id}#comment-4"),
                "kind": "review",
                "id": id,
                "comment": 4,
                "found_in": "anchor",
                "link": format!("rdm:src@{topic}"),
                "rev": topic,
                "level": "commit",
                "reason": "path-missing",
                "unverified": false,
            },
        ])
    );

    let (ok, stdout, stderr) = run_rdm(
        plan.path(),
        src.path(),
        &["backlinks", "rdm:src/src/lib.rs"],
    );
    assert!(ok, "{stderr}");
    let rows: Vec<String> = stdout
        .lines()
        .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect();
    for row in [
        format!("review/{id}#comment-2 anchor rdm:src/src/lib.rs@{topic} file: outside-hunk"),
        "task/a-floating body rdm:src/src/lib.rs#L1 range".to_string(),
    ] {
        assert!(rows.contains(&row), "{row:?} not in\n{stdout}");
    }
}

/// AC3: narrowing by revision and by line range changes the result set as
/// documented.
#[test]
fn backlinks_narrow_by_revision_and_line_range() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    let topic = git_out(src.path(), &["rev-parse", "topic"]);
    seed_reverse_lookup(plan.path(), src.path());
    create_task_with_body(
        plan.path(),
        src.path(),
        "c-main",
        "At main: [l3](rdm:src/src/lib.rs@main#L3).",
    );

    let keys = |reference: &str| {
        entry_keys(&rdm_json(
            plan.path(),
            src.path(),
            &["backlinks", reference],
        ))
    };
    let all = ["a-floating", "c-main", "comment-1", "comment-2"];
    assert_eq!(keys("rdm:src/src/lib.rs"), all);
    assert_eq!(
        keys(&format!("rdm:src/src/lib.rs@{topic}")),
        ["comment-1", "comment-2"]
    );
    // A branch name is resolved in the source checkout.
    assert_eq!(keys("rdm:src/src/lib.rs@main"), ["c-main"]);
    assert_eq!(keys("rdm:src/src/lib.rs#L2"), ["comment-1", "comment-2"]);
    assert_eq!(keys("rdm:src/src/lib.rs#L1"), ["a-floating", "comment-2"]);
    assert_eq!(keys("rdm:src/src/lib.rs#L1-L3"), all);
}

/// AC5: a file with no annotations is an empty answer and exit 0, distinct
/// from a path that does not exist, a directory, and an unknown revision.
#[test]
fn backlinks_on_a_path_distinguishes_empty_from_missing() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());

    let entries = rdm_json(
        plan.path(),
        src.path(),
        &["backlinks", "rdm:src/src/lib.rs"],
    );
    assert_eq!(entries, serde_json::json!([]));
    let (ok, stdout, stderr) = run_rdm(
        plan.path(),
        src.path(),
        &["backlinks", "rdm:src/src/lib.rs"],
    );
    assert!(ok, "{stderr}");
    assert!(stdout.contains("No backlinks found"), "{stdout}");

    for (reference, expected) in [
        ("rdm:src/src/nope.rs", "does not exist"),
        ("rdm:src/src", "is a directory"),
        (
            "rdm:src/src/lib.rs@0123456789abcdef0123456789abcdef01234567",
            "does not name a commit",
        ),
    ] {
        let (ok, _, stderr) = run_rdm(plan.path(), src.path(), &["backlinks", reference]);
        assert!(!ok, "{reference} must fail");
        assert!(stderr.contains(expected), "{reference}: {stderr}");
    }
}

// --- every comment carries a link (code-as-linkable-target phase 6) ---

/// Adds a comment through [`review_comment`], asserting it succeeded.
fn add_comment_ok(plan: &Path, source: &Path, id: &str, args: &[&str]) {
    let out = review_comment(plan, source, id, args);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// The three anchorless comments the fail-open tests share: whole-document,
/// `path-missing` with no intended path, and `outside-hunk` about
/// `src/lib.rs` (a file that exists at the head).
fn add_degraded_comments(plan: &Path, source: &Path, id: &str) {
    add_comment_ok(plan, source, id, &["--body", "Overall: fine."]);
    add_comment_ok(
        plan,
        source,
        id,
        &[
            "--anchor-state",
            "path-missing",
            "--body",
            "Named a file the change does not have.",
        ],
    );
    add_comment_ok(
        plan,
        source,
        id,
        &[
            "--anchor-state",
            "outside-hunk",
            "--intended-path",
            "src/lib.rs",
            "--body",
            "Outside the diff.",
        ],
    );
}

/// The fail-open targets [`add_degraded_comments`]' comments carry when the
/// source cannot answer.
fn assert_degraded_targets_fail_open(j: &Value, head: &str) {
    assert!(
        j["source_verification_skipped"].is_string(),
        "the skip must be reported: {j}"
    );
    let c = j["comments"].as_array().unwrap();
    let whole = &c[0]["target"];
    assert_eq!(whole["level"], "commit", "{whole}");
    assert_eq!(whole["reason"], "whole-document", "{whole}");
    let missing = &c[1]["target"];
    assert_eq!(missing["level"], "commit", "{missing}");
    assert_eq!(missing["link"], format!("rdm:src@{head}"));
    let file = &c[2]["target"];
    assert_eq!(file["level"], "file", "{file}");
    assert_eq!(file["unverified"], true, "{file}");
    assert_eq!(file["link"], format!("rdm:src/src/lib.rs@{head}"));
}

/// AC1, AC2, AC4. Every comment of a change review carries a `target` whose
/// link `rdm link resolve` accepts — the anchored one, the whole-document one,
/// and each degraded one — and a whole-document comment differs from a lost
/// anchor by `target.reason`. `source_link` keeps its range-only meaning.
#[test]
fn every_comment_carries_a_target_link() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    let id = fixture_change_review(src.path(), plan.path());
    let head = git_out(src.path(), &["rev-parse", "HEAD"]);
    let head_link = format!("rdm:src@{head}");

    add_comment_ok(
        plan.path(),
        src.path(),
        &id,
        &[
            "--path",
            "src/lib.rs",
            "--quote",
            "fn two_renamed() {}",
            "--body",
            "Anchored.",
        ],
    );
    add_comment_ok(plan.path(), src.path(), &id, &["--body", "Overall: fine."]);
    add_comment_ok(
        plan.path(),
        src.path(),
        &id,
        &[
            "--anchor-state",
            "path-missing",
            "--body",
            "Named a file the change does not have.",
        ],
    );
    add_comment_ok(
        plan.path(),
        src.path(),
        &id,
        &[
            "--anchor-state",
            "outside-hunk",
            "--intended-path",
            "src/lib.rs",
            "--body",
            "Outside the diff.",
        ],
    );
    add_comment_ok(
        plan.path(),
        src.path(),
        &id,
        &[
            "--anchor-state",
            "outside-hunk",
            "--intended-path",
            "src/gone.rs",
            "--body",
            "About a file the head does not have.",
        ],
    );

    let j = review_json(plan.path(), src.path(), &id);
    let c = j["comments"].as_array().unwrap();
    assert_eq!(c.len(), 5, "{j}");

    let range = &c[0]["target"];
    assert_eq!(range["level"], "range", "{range}");
    assert_eq!(range["link"], c[0]["source_link"]);
    assert!(range.get("reason").is_none(), "{range}");

    let whole = &c[1]["target"];
    assert_eq!(whole["level"], "commit", "{whole}");
    assert_eq!(whole["link"], head_link);
    assert_eq!(whole["reason"], "whole-document");

    let missing = &c[2]["target"];
    assert_eq!(missing["level"], "commit", "{missing}");
    assert_eq!(missing["link"], head_link);
    assert_eq!(missing["reason"], "path-missing");
    // AC2: an explicit field, not a null, tells them apart.
    assert_ne!(whole["reason"], missing["reason"]);

    let file = &c[3]["target"];
    assert_eq!(file["level"], "file", "{file}");
    assert_eq!(file["link"], format!("rdm:src/src/lib.rs@{head}"));
    assert_eq!(file["unverified"], false, "{file}");
    assert_eq!(file["reason"], "outside-hunk");

    assert_eq!(c[4]["target"]["level"], "commit", "{}", c[4]);

    for comment in c {
        let link = comment["target"]["link"]
            .as_str()
            .unwrap_or_else(|| panic!("every comment carries a link: {comment}"));
        let (ok, _, stderr) = run_rdm(
            plan.path(),
            src.path(),
            &["link", "resolve", link, "--format", "json"],
        );
        assert!(ok, "rdm link resolve {link} failed: {stderr}");
    }
    let with_source_link: Vec<bool> = c.iter().map(|x| x.get("source_link").is_some()).collect();
    assert_eq!(with_source_link, [true, false, false, false, false]);

    // AC4, legacy: an anchorless comment from before anchor_state existed.
    let legacy = write_legacy_review(plan.path());
    let j = review_json(plan.path(), src.path(), &legacy);
    let t = &j["comments"][0]["target"];
    assert_eq!(t["level"], "commit", "{t}");
    assert_eq!(t["link"], format!("rdm:src@{}", "a".repeat(40)));
    assert_eq!(t["reason"], "not-recorded");
}

/// AC3, no source. With the project's `source.repo` pointing nowhere and no
/// checkout to fall back on, a failed-anchor comment with an intended path
/// still links to that file, marked unverified; the others link to the commit.
#[test]
fn comment_targets_fail_open_without_a_source_repo() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    let id = fixture_change_review(src.path(), plan.path());
    let head = git_out(src.path(), &["rev-parse", "HEAD"]);
    add_degraded_comments(plan.path(), src.path(), &id);

    set_project_source(plan.path(), "demo", "/nonexistent/source/repo");
    let elsewhere = TempDir::new().unwrap();
    let j = review_json(plan.path(), elsewhere.path(), &id);
    assert_degraded_targets_fail_open(&j, &head);
}

/// AC3, head missing. The configured source opens but has independent
/// history, so the reviewed head does not resolve: the same fail-open targets,
/// and the note names the head.
#[test]
fn comment_targets_fail_open_when_the_head_does_not_resolve() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    let id = fixture_change_review(src.path(), plan.path());
    let head = git_out(src.path(), &["rev-parse", "HEAD"]);
    add_degraded_comments(plan.path(), src.path(), &id);

    let other = init_independent_repo();
    set_project_source(plan.path(), "demo", &other.path().to_string_lossy());
    let j = review_json(plan.path(), other.path(), &id);
    assert_degraded_targets_fail_open(&j, &head);
    let note = j["source_verification_skipped"].as_str().unwrap();
    assert!(note.contains(&head), "the note must name the head: {note}");
}

/// A quote that occurs exactly once in a file the change never touched is
/// refused as `outside-hunk` — the benign cause — not `quote-not-found`, and
/// the fall-back comment keeps the file as its intended path and file-level
/// target. A quote absent from that file stays `quote-not-found`.
#[test]
fn a_unique_quote_in_a_file_the_change_never_touched_is_outside_hunk() {
    let src = init_source_repo();
    let p = src.path();
    std::fs::write(p.join("src/untouched.rs"), "fn only_here() {}\n").unwrap();
    git(p, &["add", "-A"]);
    git(p, &["commit", "-m", "add untouched"]);
    // The base already holds `src/untouched.rs`; only `src/lib.rs` changes.
    let base = git_out(p, &["rev-parse", "HEAD"]);
    std::fs::write(
        p.join("src/lib.rs"),
        "fn one() {}\nfn two_renamed_again() {}\nfn three() {}\n",
    )
    .unwrap();
    git(p, &["add", "-A"]);
    git(p, &["commit", "-m", "edit lib only"]);
    let head = git_out(p, &["rev-parse", "HEAD"]);

    let plan = init_plan_repo(p);
    create_plan(plan.path(), "design-plan", true);
    let id = start_change_review(
        plan.path(),
        p,
        "change/HEAD",
        &["--base", &base, "--implements", "rdm:plan/design-plan"],
    );

    let fall_back = |quote: &str| -> Value {
        let out = review_comment(
            plan.path(),
            p,
            &id,
            &[
                "--path",
                "src/untouched.rs",
                "--quote",
                quote,
                "--on-anchor-failure",
                "whole-document",
                "--body",
                "You missed this file.",
                "--format",
                "json",
            ],
        );
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        // A refused anchor's comment is printed beside its warning.
        let printed: Value = serde_json::from_slice(&out.stdout).unwrap();
        printed.get("output").cloned().unwrap_or(printed)
    };

    let line = fall_back("fn only_here() {}");
    assert_eq!(line["anchored"], false, "{line}");
    assert_eq!(line["anchor_state"], "outside-hunk", "{line}");
    assert_eq!(line["intended_path"], "src/untouched.rs", "{line}");

    let line = fall_back("fn not_here() {}");
    assert_eq!(line["anchored"], false, "{line}");
    assert_eq!(line["anchor_state"], "quote-not-found", "{line}");

    let j = review_json(plan.path(), p, &id);
    let target = &j["comments"][0]["target"];
    assert_eq!(target["level"], "file", "{target}");
    assert_eq!(target["link"], format!("rdm:src/src/untouched.rs@{head}"));
}

/// `--line` anchors to plan-repo document lines, so a change review refuses
/// it in both anchor-failure modes — it is a usage error, never stored
/// whole-document — and writes no comment.
#[test]
fn change_comment_refuses_a_line_anchor_in_both_modes() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    create_plan(plan.path(), "design-plan", true);
    let id = start_change_review(
        plan.path(),
        src.path(),
        "change/HEAD",
        &["--implements", "rdm:plan/design-plan"],
    );
    for extra in [&[][..], &["--on-anchor-failure", "whole-document"][..]] {
        let out = rdm()
            .arg("--root")
            .arg(plan.path())
            .args([
                "review",
                "comment",
                &id,
                "--line",
                "2",
                "--body",
                "x",
                "--no-edit",
                "--project",
                "demo",
            ])
            .args(extra)
            .current_dir(src.path())
            .assert()
            .failure()
            .get_output()
            .stderr
            .clone();
        let stderr = String::from_utf8_lossy(&out);
        assert!(
            stderr.contains("`line` only applies to a review of a plan-repo document"),
            "{extra:?}: {stderr}"
        );
    }
    let j = review_json(plan.path(), src.path(), &id);
    assert!(j["comments"].as_array().unwrap().is_empty(), "{j}");
}

// --- An applied commit resolves in either repository, and records which ---

/// A change review started from `topic` with one comment, submitted and
/// still open. Returns the review id.
fn seed_submitted_change_review(plan: &Path, src: &Path) -> String {
    create_plan(plan, "design-plan", true);
    let id = start_change_review(
        plan,
        src,
        "change/HEAD",
        &["--implements", "rdm:plan/design-plan"],
    );
    for args in [
        vec![
            "review",
            "comment",
            &id,
            "--path",
            "src/lib.rs",
            "--quote",
            "fn two_renamed() {}",
            "--body",
            "Rename back.",
            "--no-edit",
        ],
        vec![
            "review",
            "submit",
            &id,
            "--verdict",
            "request-changes",
            "--body",
            "Needs work.",
            "--no-edit",
        ],
    ] {
        let (ok, _, stderr) = run_rdm(plan, src, &args);
        assert!(ok, "rdm {args:?} failed: {stderr}");
    }
    id
}

/// A review of the plan document `on` with one whole-document comment,
/// submitted and still open. Returns the review id.
fn seed_submitted_document_review(plan: &Path, on: &str) -> String {
    let (ok, stdout, stderr) = run_rdm(plan, plan, &["review", "start", "--on", on, "--no-edit"]);
    assert!(ok, "{stderr}");
    let id = stdout.split('\'').nth(1).unwrap().to_string();
    for args in [
        vec![
            "review",
            "comment",
            &id,
            "--body",
            "Tighten this.",
            "--no-edit",
        ],
        vec![
            "review",
            "submit",
            &id,
            "--verdict",
            "request-changes",
            "--no-edit",
        ],
    ] {
        let (ok, _, stderr) = run_rdm(plan, plan, &args);
        assert!(ok, "rdm {args:?} failed: {stderr}");
    }
    id
}

/// Creates the task `fix-login` in the plan repo.
fn create_fix_login_task(plan: &Path) {
    let (ok, _, stderr) = run_rdm(
        plan,
        plan,
        &[
            "task",
            "create",
            "fix-login",
            "--title",
            "Fix login",
            "--body",
            "Fix the login flow.",
            "--no-edit",
        ],
    );
    assert!(ok, "{stderr}");
}

/// Commits everything in the plan repo with plain git and returns the new
/// `HEAD` — a commit the source repo never has.
fn commit_plan_repo(plan: &Path) -> String {
    git(plan, &["add", "-A"]);
    git(plan, &["commit", "--no-verify", "-m", "seed plan repo"]);
    git_out(plan, &["rev-parse", "HEAD"])
}

/// Whether `text` names `path`, as given or canonicalized (a temp dir is
/// reached through a symlink on macOS).
fn names_path(text: &str, path: &Path) -> bool {
    text.contains(&path.to_string_lossy().to_string())
        || text.contains(&path.canonicalize().unwrap().to_string_lossy().to_string())
}

#[test]
fn change_review_applied_commit_accepts_a_plan_repo_sha_and_records_the_plan_repo() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    let id = seed_submitted_change_review(plan.path(), src.path());
    let plan_sha = commit_plan_repo(plan.path());

    let (ok, _, stderr) = run_rdm(
        plan.path(),
        src.path(),
        &[
            "review",
            "update",
            &id,
            "--comment",
            "1",
            "--status",
            "addressed",
            "--applied-commit",
            &plan_sha[..10],
        ],
    );
    assert!(ok, "a plan-repo commit must be accepted: {stderr}");

    let j = review_json(plan.path(), src.path(), &id);
    let c = &j["comments"][0];
    assert_eq!(c["applied_commit"], plan_sha.as_str());
    assert_eq!(c["applied_commit_repo"], "plan");
    assert!(c.get("applied_commit_link").is_none(), "{c}");
}

/// The refusal used to cascade: the comment stayed open, so the
/// `--state addressed` in the same command failed too.
#[test]
fn change_review_closes_in_the_same_command_as_a_plan_repo_applied_commit() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    let id = seed_submitted_change_review(plan.path(), src.path());
    let plan_sha = commit_plan_repo(plan.path());

    let (ok, _, stderr) = run_rdm(
        plan.path(),
        src.path(),
        &[
            "review",
            "update",
            &id,
            "--comment",
            "1",
            "--status",
            "addressed",
            "--applied-commit",
            &plan_sha,
            "--state",
            "addressed",
        ],
    );
    assert!(ok, "{stderr}");
    let j = review_json(plan.path(), src.path(), &id);
    assert_eq!(j["state"], "addressed");
    assert_eq!(j["comments"][0]["applied_commit_repo"], "plan");
}

#[test]
fn document_review_applied_commit_accepts_a_source_sha_and_links_it() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    create_fix_login_task(plan.path());
    create_plan(plan.path(), "design-plan", false);
    let source_sha = git_out(src.path(), &["rev-parse", "main"]);
    commit_plan_repo(plan.path());

    for on in ["task/fix-login", "plan/design-plan"] {
        let id = seed_submitted_document_review(plan.path(), on);
        // An abbreviated source SHA, with the source repo discoverable.
        let (ok, _, stderr) = run_rdm(
            plan.path(),
            src.path(),
            &[
                "review",
                "update",
                &id,
                "--comment",
                "1",
                "--status",
                "addressed",
                "--applied-commit",
                &source_sha[..10],
            ],
        );
        assert!(ok, "a source commit must be accepted on {on}: {stderr}");

        let j = review_json(plan.path(), src.path(), &id);
        let c = &j["comments"][0];
        assert_eq!(c["applied_commit"], source_sha.as_str(), "{on}");
        assert_eq!(c["applied_commit_repo"], "source", "{on}");
        assert_eq!(
            c["applied_commit_link"],
            format!("rdm:src@{source_sha}"),
            "{on}"
        );

        // The link is a real one: it checks clean, and the commit lists the
        // review comment recorded against it.
        let (ok, stdout, stderr) = run_rdm(
            plan.path(),
            src.path(),
            &["link", "check", "--format", "json"],
        );
        assert!(ok, "link check failed: {stdout}{stderr}");
        let report: Value = serde_json::from_str(&stdout).unwrap();
        assert_eq!(report["unresolved_commits"], serde_json::json!([]), "{on}");

        let commit_ref = format!("rdm:src@{source_sha}");
        let entries = rdm_json(plan.path(), src.path(), &["backlinks", &commit_ref]);
        assert!(
            entries
                .as_array()
                .unwrap()
                .iter()
                .any(|e| e["kind"] == "review"
                    && e["id"] == id.as_str()
                    && e["comment"] == 1
                    && e["field"] == "applied_commit"),
            "{on}: {entries}"
        );
    }
}

#[test]
fn document_review_applied_commit_refuses_a_sha_in_neither_repo_naming_both() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    create_fix_login_task(plan.path());
    commit_plan_repo(plan.path());
    let id = seed_submitted_document_review(plan.path(), "task/fix-login");
    let unrelated = init_unrelated_repo();
    let unrelated_head = git_out(unrelated.path(), &["rev-parse", "HEAD"]);

    let (ok, _, stderr) = run_rdm(
        plan.path(),
        src.path(),
        &[
            "review",
            "update",
            &id,
            "--comment",
            "1",
            "--applied-commit",
            &unrelated_head,
        ],
    );
    assert!(!ok, "a SHA in neither repository must be refused");
    assert!(stderr.contains("does not resolve to a commit"), "{stderr}");
    assert!(names_path(&stderr, plan.path()), "{stderr}");
    assert!(names_path(&stderr, src.path()), "{stderr}");

    let j = review_json(plan.path(), src.path(), &id);
    assert!(j["comments"][0]["applied_commit"].is_null());
    assert!(j["comments"][0].get("applied_commit_repo").is_none());
}

/// `HEAD` names a different commit in each repository. With the change
/// review's source repo not a git checkout, `--applied-commit HEAD` must be
/// refused: resolving it in the plan repo instead would record an unrelated
/// plan commit as the fix.
#[test]
fn change_review_applied_commit_head_is_refused_when_source_is_not_a_git_checkout() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    let id = seed_submitted_change_review(plan.path(), src.path());
    // The plan repo has a `HEAD` of its own that the fallback could find.
    let plan_sha = commit_plan_repo(plan.path());

    let not_a_repo = TempDir::new().unwrap();
    std::fs::write(not_a_repo.path().join("README.md"), "plain dir\n").unwrap();
    set_project_source(plan.path(), "demo", &not_a_repo.path().to_string_lossy());

    let (ok, _, stderr) = run_rdm(
        plan.path(),
        not_a_repo.path(),
        &[
            "review",
            "update",
            &id,
            "--comment",
            "1",
            "--status",
            "addressed",
            "--applied-commit",
            "HEAD",
        ],
    );
    assert!(!ok, "HEAD must not fall through to the plan repo");
    assert!(stderr.contains("not a git checkout"), "{stderr}");
    assert!(names_path(&stderr, not_a_repo.path()), "{stderr}");
    assert!(
        stderr.contains(
            "a name such as HEAD or a branch is resolved only in the repository the review \
             targets; pass the commit's SHA to have the other repository checked too"
        ),
        "{stderr}"
    );
    assert!(
        !names_path(&stderr, plan.path()),
        "the plan repo must not have been looked in: {stderr}"
    );

    let j = review_json(plan.path(), not_a_repo.path(), &id);
    assert_eq!(j["comments"][0]["status"], "open");
    assert!(j["comments"][0]["applied_commit"].is_null());

    // The plan commit's own SHA is not a name: it is still accepted.
    let (ok, _, stderr) = run_rdm(
        plan.path(),
        not_a_repo.path(),
        &[
            "review",
            "update",
            &id,
            "--comment",
            "1",
            "--status",
            "addressed",
            "--applied-commit",
            &plan_sha,
        ],
    );
    assert!(ok, "{stderr}");
    let j = review_json(plan.path(), not_a_repo.path(), &id);
    assert_eq!(j["comments"][0]["applied_commit"], plan_sha.as_str());
    assert_eq!(j["comments"][0]["applied_commit_repo"], "plan");
}

/// A record written before the repository was stored reads as the
/// repository its review's target kind implies, with the same link presence
/// it always had.
#[test]
fn a_legacy_applied_commit_reports_its_target_kinds_repository() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    create_fix_login_task(plan.path());
    let head = git_out(src.path(), &["rev-parse", "topic"]);
    let main = git_out(src.path(), &["rev-parse", "main"]);

    let change_id = "2026-07-01-1430-0ld2";
    write_raw_review(
        plan.path(),
        change_id,
        &format!(
            "---
id: {change_id}
author: ed
target:
  kind: change
  head: {head}
state: submitted
verdict: request-changes
created: 2026-07-01T14:30:00Z
comments:
  - id: 1
    status: addressed
    applied_commit: {main}
    body: Fixed.
---
Summary.
"
        ),
    );
    let task_id = "2026-07-01-1431-0ld3";
    write_raw_review(
        plan.path(),
        task_id,
        &format!(
            "---
id: {task_id}
author: ed
target:
  kind: task
  slug: fix-login
state: submitted
verdict: request-changes
created: 2026-07-01T14:31:00Z
comments:
  - id: 1
    status: addressed
    applied_commit: {main}
    body: Fixed.
---
Summary.
"
        ),
    );

    let c = &review_json(plan.path(), src.path(), change_id)["comments"][0];
    assert_eq!(c["applied_commit_repo"], "source");
    assert_eq!(c["applied_commit_link"], format!("rdm:src@{main}"));

    let c = &review_json(plan.path(), src.path(), task_id)["comments"][0];
    assert_eq!(c["applied_commit_repo"], "plan");
    assert!(c.get("applied_commit_link").is_none(), "{c}");
}

// --- the plan-repo document a change-review comment is about ---

/// A comment about the reviewed phase, named by number, stores the phase's
/// stem and targets that document at the `plan-item` level.
#[test]
fn document_comment_stores_the_plan_document_and_targets_it() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    let id = fixture_change_review(src.path(), plan.path());
    add_comment_ok(
        plan.path(),
        src.path(),
        &id,
        &[
            "--document",
            "phase/auth/1",
            "--body",
            "The second criterion contradicts the first.",
        ],
    );
    add_comment_ok(
        plan.path(),
        src.path(),
        &id,
        &[
            "--document",
            "plan/design-plan",
            "--body",
            "The plan names a file that does not exist.",
        ],
    );

    let j = review_json(plan.path(), src.path(), &id);
    let phase = &j["comments"][0];
    assert_eq!(phase["document"], "rdm:phase/auth/design");
    assert_eq!(phase["target"]["level"], "plan-item");
    assert_eq!(phase["target"]["link"], "rdm:phase/auth/design");
    assert_eq!(phase["anchor_state"], "whole-document");
    assert!(phase.get("intended_path").is_none(), "{phase}");
    assert!(phase["anchor"].is_null(), "{phase}");

    let plan_comment = &j["comments"][1];
    assert_eq!(plan_comment["document"], "rdm:plan/design-plan");
    assert_eq!(plan_comment["target"]["level"], "plan-item");
    assert_eq!(plan_comment["target"]["link"], "rdm:plan/design-plan");
    assert_eq!(plan_comment["anchor_state"], "whole-document");
    assert!(
        plan_comment.get("intended_path").is_none(),
        "{plan_comment}"
    );

    // Neither is a lost anchor.
    assert_eq!(j["anchors_degraded"], 0);

    let (ok, stdout, stderr) = run_rdm(plan.path(), src.path(), &["review", "show", &id]);
    assert!(ok, "{stderr}");
    assert!(stdout.contains("[document: phase/auth/design]"), "{stdout}");
    assert!(stdout.contains("[document: plan/design-plan]"), "{stdout}");
    assert!(!stdout.contains("Anchors degraded"), "{stdout}");
}

#[test]
fn document_comment_is_refused_with_a_quote() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    let id = fixture_change_review(src.path(), plan.path());
    let out = review_comment(
        plan.path(),
        src.path(),
        &id,
        &[
            "--document",
            "phase/auth/1",
            "--path",
            "src/lib.rs",
            "--quote",
            "fn two_renamed() {}",
            "--body",
            "Both at once.",
        ],
    );
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("--document"), "{stderr}");
    assert!(stderr.contains("--quote"), "{stderr}");
    let j = review_json(plan.path(), src.path(), &id);
    assert_eq!(j["comments"].as_array().unwrap().len(), 0);
}

#[test]
fn document_comment_is_refused_on_a_task_review() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    create_fix_login_task(plan.path());
    let (ok, stdout, stderr) = run_rdm(
        plan.path(),
        plan.path(),
        &["review", "start", "--on", "task/fix-login", "--no-edit"],
    );
    assert!(ok, "{stderr}");
    let id = stdout.split('\'').nth(1).unwrap().to_string();
    let out = review_comment(
        plan.path(),
        src.path(),
        &id,
        &["--document", "phase/auth/1", "--body", "About the phase."],
    );
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("`document` only applies to a change review"),
        "{stderr}"
    );
    assert!(stderr.contains("task/fix-login"), "{stderr}");
}

#[test]
fn document_comment_is_refused_for_a_missing_item_and_for_a_change_ref() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    let id = fixture_change_review(src.path(), plan.path());
    let head = git_out(src.path(), &["rev-parse", "HEAD"]);

    let out = review_comment(
        plan.path(),
        src.path(),
        &id,
        &[
            "--document",
            "task/no-such-task",
            "--body",
            "About nothing.",
        ],
    );
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("no-such-task"), "{stderr}");

    let out = review_comment(
        plan.path(),
        src.path(),
        &id,
        &[
            "--document",
            &format!("change/{head}"),
            "--body",
            "About the change.",
        ],
    );
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("names a change, not a plan-repo document"),
        "{stderr}"
    );

    let j = review_json(plan.path(), src.path(), &id);
    assert_eq!(j["comments"].as_array().unwrap().len(), 0);
}

// --- the review-level degraded-anchor count ---

/// One comment whose anchor core refused (stored whole-document with the
/// refusal's reason) beside one that anchored: the review reports one
/// degraded anchor, in JSON and in the human view.
#[test]
fn review_show_reports_the_degraded_anchor_count() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    let id = fixture_change_review(src.path(), plan.path());
    add_comment_ok(
        plan.path(),
        src.path(),
        &id,
        &[
            "--path",
            "src/lib.rs",
            "--quote",
            "fn nowhere() {}",
            "--on-anchor-failure",
            "whole-document",
            "--body",
            "Quoted text the file does not have.",
        ],
    );
    add_comment_ok(
        plan.path(),
        src.path(),
        &id,
        &[
            "--path",
            "src/lib.rs",
            "--quote",
            "fn two_renamed() {}",
            "--body",
            "Rename back.",
        ],
    );

    let j = review_json(plan.path(), src.path(), &id);
    assert_eq!(j["comments"][0]["anchor_state"], "quote-not-found");
    assert!(j["comments"][1]["anchor"].is_object(), "{j}");
    assert_eq!(j["anchors_degraded"], 1);

    let (ok, stdout, stderr) = run_rdm(plan.path(), src.path(), &["review", "show", &id]);
    assert!(ok, "{stderr}");
    assert!(stdout.contains("Anchors degraded: 1"), "{stdout}");
    let (ok, stdout, stderr) = run_rdm(
        plan.path(),
        src.path(),
        &["review", "show", &id, "--format", "markdown"],
    );
    assert!(ok, "{stderr}");
    assert!(stdout.contains("**Anchors degraded:** 1"), "{stdout}");
}

/// A review persisted before the count existed: one degraded comment plus
/// the `persist-note` comment the ladder used to write. It loads unchanged,
/// the note is an ordinary comment (not counted, and still to be resolved),
/// and the review closes once both are terminal.
#[test]
fn a_legacy_persist_note_comment_is_an_ordinary_comment() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    let head = git_out(src.path(), &["rev-parse", "topic"]);
    let id = "2026-07-01-1430-n0te";
    write_raw_review(
        plan.path(),
        id,
        &format!(
            "---
id: {id}
author: rdm-review
target:
  kind: change
  head: {head}
state: submitted
verdict: request-changes
created: 2026-07-01T14:30:00Z
submitted: 2026-07-01T14:31:00Z
comments:
  - id: 1
    status: open
    anchor_state: path-missing
    body: A finding whose path the change does not have.
  - id: 2
    status: open
    anchor_state: whole-document
    body: 'persist-note: anchors-degraded 1 of 1 requested anchors'
---
Summary.
"
        ),
    );

    let j = review_json(plan.path(), src.path(), id);
    assert_eq!(j["anchors_degraded"], 1);
    assert_eq!(j["comments"].as_array().unwrap().len(), 2);

    let resolve = |comment: &str| {
        run_rdm(
            plan.path(),
            src.path(),
            &[
                "review",
                "update",
                id,
                "--comment",
                comment,
                "--status",
                "wont-fix",
                "--reply",
                "Recorded.",
            ],
        )
    };
    let close = || {
        run_rdm(
            plan.path(),
            src.path(),
            &["review", "update", id, "--state", "addressed"],
        )
    };

    let (ok, _, stderr) = resolve("1");
    assert!(ok, "{stderr}");
    let (ok, _, stderr) = close();
    assert!(!ok, "the open note comment must still block the close");
    assert!(stderr.contains('2'), "{stderr}");

    let (ok, _, stderr) = resolve("2");
    assert!(ok, "{stderr}");
    let (ok, _, stderr) = close();
    assert!(ok, "{stderr}");
    let j = review_json(plan.path(), src.path(), id);
    assert_eq!(j["state"], "addressed");
    // Resolving a comment does not restore its anchor.
    assert_eq!(j["anchors_degraded"], 1);
}

// --- Follow-up reviews: `review start --on change/<head> --follows <id>` ---

/// Commits one more change on the source checkout's current branch and
/// returns the new HEAD.
fn commit_follow_up_change(source: &Path) -> String {
    std::fs::write(
        source.join("src/lib.rs"),
        "fn one() {}\nfn two_renamed() {}\nfn three() {}\nfn four() {}\n",
    )
    .unwrap();
    git(source, &["add", "."]);
    git(source, &["commit", "-m", "address the review"]);
    git_out(source, &["rev-parse", "HEAD"])
}

/// A source checkout and plan repo with an approved `design-plan` and a full
/// change review of the `topic` tip implementing it. Returns
/// `(source, plan, full review id, the head it was recorded at)`.
fn fixture_with_a_full_review() -> (TempDir, TempDir, String, String) {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    create_plan(plan.path(), "design-plan", true);
    let reviewed_head = git_out(src.path(), &["rev-parse", "HEAD"]);
    let full = start_change_review(
        plan.path(),
        src.path(),
        "change/HEAD",
        &["--implements", "plan/design-plan"],
    );
    (src, plan, full, reviewed_head)
}

/// The ids of every review in the plan repo.
fn review_ids(plan: &Path, cwd: &Path) -> Vec<String> {
    rdm_json(plan, cwd, &["review", "list"])
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["id"].as_str().unwrap().to_string())
        .collect()
}

/// AC1. A follow-up records the review it follows and takes that review's
/// head as its base, and `review show --format json` reports both.
#[test]
fn a_follow_up_review_records_the_followed_review_and_its_head_as_the_base() {
    let (src, plan, full, reviewed_head) = fixture_with_a_full_review();
    let new_head = commit_follow_up_change(src.path());

    // No `--implements`, and the cwd is not a registered worktree: without
    // `--follows` this would be refused for want of a plan to infer.
    let follow_up = start_change_review(
        plan.path(),
        src.path(),
        "change/HEAD",
        &["--follows", &full],
    );
    let j = review_json(plan.path(), src.path(), &follow_up);
    assert_eq!(j["follows"], full.as_str());
    assert_eq!(j["target"]["head"], new_head.as_str());
    assert_eq!(j["target"]["base"], reviewed_head.as_str());
    assert_eq!(
        j["base_link"],
        format!("rdm:src@{reviewed_head}"),
        "the base is reported as the ordinary base link too"
    );
    assert_eq!(
        j["implements"], "rdm:plan/design-plan",
        "a follow-up inherits the followed review's plan"
    );
    assert_eq!(j["state"], "draft");
    assert_eq!(j["change_branch"], "topic");

    // The followed review is untouched and reports no `follows`.
    let followed = review_json(plan.path(), src.path(), &full);
    assert!(followed.get("follows").is_none(), "{followed}");
    assert_eq!(followed["target"]["head"], reviewed_head.as_str());

    // Text output names the followed review right after the base.
    let (ok, stdout, stderr) = run_rdm(plan.path(), src.path(), &["review", "show", &follow_up]);
    assert!(ok, "{stderr}");
    assert!(
        stdout.contains(&format!("Base: {reviewed_head}\nFollows: {full}\n")),
        "{stdout}"
    );
}

/// `review start --format json` reports `follows` through the shared
/// serializer, and an explicit `--implements` naming the followed review's
/// plan is accepted.
#[test]
fn a_follow_up_start_reports_follows_in_its_json_output() {
    let (src, plan, full, reviewed_head) = fixture_with_a_full_review();
    commit_follow_up_change(src.path());
    let j = rdm_json(
        plan.path(),
        src.path(),
        &[
            "review",
            "start",
            "--on",
            "change/HEAD",
            "--follows",
            &full,
            "--implements",
            "rdm:plan/design-plan",
            "--no-edit",
        ],
    );
    assert_eq!(j["follows"], full.as_str());
    assert_eq!(j["target"]["base"], reviewed_head.as_str());
    assert_eq!(j["implements"], "rdm:plan/design-plan");
}

/// AC2. When the followed review's head is not an ancestor of the new head
/// (here: the reviewed commit was amended away), the follow-up is refused,
/// naming both heads, and no review is created.
#[test]
fn a_follow_up_is_refused_naming_both_heads_when_the_followed_head_is_not_an_ancestor() {
    let (src, plan, full, reviewed_head) = fixture_with_a_full_review();
    git(
        src.path(),
        &["commit", "--amend", "-m", "rename two, reworded"],
    );
    let amended_head = git_out(src.path(), &["rev-parse", "HEAD"]);
    assert_ne!(amended_head, reviewed_head);
    let before = review_ids(plan.path(), src.path());

    let (ok, _, stderr) = run_rdm(
        plan.path(),
        src.path(),
        &[
            "review",
            "start",
            "--on",
            "change/HEAD",
            "--follows",
            &full,
            "--no-edit",
        ],
    );
    assert!(!ok, "a non-ancestor follow-up must be refused");
    assert!(
        stderr.contains(&reviewed_head[..12]),
        "the followed review's head must be named: {stderr}"
    );
    assert!(
        stderr.contains(&amended_head[..12]),
        "the new head must be named: {stderr}"
    );
    assert!(
        stderr.contains(&full),
        "the followed review must be named: {stderr}"
    );
    assert!(
        stderr.contains("without `follows`"),
        "the remedy is a full review: {stderr}"
    );
    assert_eq!(
        review_ids(plan.path(), src.path()),
        before,
        "a refused follow-up must not create a review"
    );
}

/// A follow-up whose head is the followed review's head covers no commits.
#[test]
fn a_follow_up_at_the_followed_reviews_own_head_is_refused_as_an_empty_range() {
    let (src, plan, full, reviewed_head) = fixture_with_a_full_review();
    let before = review_ids(plan.path(), src.path());
    let (ok, _, stderr) = run_rdm(
        plan.path(),
        src.path(),
        &[
            "review",
            "start",
            "--on",
            "change/HEAD",
            "--follows",
            &full,
            "--no-edit",
        ],
    );
    assert!(!ok, "an empty follow-up range must be refused");
    assert!(stderr.contains("would cover no commits"), "{stderr}");
    assert!(
        stderr.contains(&full) && stderr.contains(&reviewed_head[..12]),
        "{stderr}"
    );
    assert_eq!(review_ids(plan.path(), src.path()), before);
}

/// The base of a follow-up is derived, so `--base` cannot accompany it.
#[test]
fn follows_cannot_be_combined_with_base() {
    let (src, plan, full, reviewed_head) = fixture_with_a_full_review();
    commit_follow_up_change(src.path());
    let (ok, _, stderr) = run_rdm(
        plan.path(),
        src.path(),
        &[
            "review",
            "start",
            "--on",
            "change/HEAD",
            "--follows",
            &full,
            "--base",
            &reviewed_head,
            "--no-edit",
        ],
    );
    assert!(!ok);
    assert!(
        stderr.contains("--follows") && stderr.contains("--base"),
        "the usage error must name both flags: {stderr}"
    );
    assert!(stderr.contains("cannot be used with"), "{stderr}");
}

#[test]
fn follows_is_refused_on_every_non_change_target() {
    let (src, plan, full, _) = fixture_with_a_full_review();
    // A legacy phase identifier is named by the phase's stored target.
    for (on, named) in [
        ("phase/auth/phase-1-design", "phase/auth/design"),
        ("roadmap/auth", "roadmap/auth"),
        ("plan/design-plan", "plan/design-plan"),
    ] {
        let (ok, _, stderr) = run_rdm(
            plan.path(),
            src.path(),
            &[
                "review",
                "start",
                "--on",
                on,
                "--follows",
                &full,
                "--no-edit",
            ],
        );
        assert!(!ok, "`--on {on} --follows` must be refused");
        assert!(
            stderr.contains("`follows` records which earlier *change* review"),
            "for {on}: {stderr}"
        );
        assert!(stderr.contains(named), "the target must be named: {stderr}");
        assert!(stderr.contains("change/<sha>"), "for {on}: {stderr}");
    }
}

#[test]
fn following_an_unknown_review_is_refused_naming_it() {
    let (src, plan, _, _) = fixture_with_a_full_review();
    commit_follow_up_change(src.path());
    let before = review_ids(plan.path(), src.path());
    for unknown in ["2026-01-01-0000-nope", "../escape"] {
        let (ok, _, stderr) = run_rdm(
            plan.path(),
            src.path(),
            &[
                "review",
                "start",
                "--on",
                "change/HEAD",
                "--follows",
                unknown,
                "--no-edit",
            ],
        );
        assert!(!ok, "following {unknown} must be refused");
        assert!(
            stderr.contains(&format!("review not found: {unknown}")),
            "{stderr}"
        );
    }
    assert_eq!(review_ids(plan.path(), src.path()), before);
}

#[test]
fn following_a_review_that_is_not_a_change_review_is_refused() {
    let (src, plan, _, _) = fixture_with_a_full_review();
    commit_follow_up_change(src.path());
    let (ok, stdout, stderr) = run_rdm(
        plan.path(),
        src.path(),
        &[
            "review",
            "start",
            "--on",
            "phase/auth/phase-1-design",
            "--no-edit",
        ],
    );
    assert!(ok, "{stderr}");
    let document_review = stdout.split('\'').nth(1).unwrap().to_string();
    let (ok, _, stderr) = run_rdm(
        plan.path(),
        src.path(),
        &[
            "review",
            "start",
            "--on",
            "change/HEAD",
            "--follows",
            &document_review,
            "--no-edit",
        ],
    );
    assert!(!ok);
    assert!(
        stderr.contains(&document_review) && stderr.contains("phase/auth/design"),
        "{stderr}"
    );
    assert!(stderr.contains("not a change"), "{stderr}");
}

/// A follow-up inherits the followed review's plan; naming a different one
/// is refused, naming both.
#[test]
fn a_follow_up_naming_a_different_plan_is_refused() {
    let (src, plan, full, _) = fixture_with_a_full_review();
    create_plan(plan.path(), "other-plan", true);
    commit_follow_up_change(src.path());
    let before = review_ids(plan.path(), src.path());
    let (ok, _, stderr) = run_rdm(
        plan.path(),
        src.path(),
        &[
            "review",
            "start",
            "--on",
            "change/HEAD",
            "--follows",
            &full,
            "--implements",
            "plan/other-plan",
            "--no-edit",
        ],
    );
    assert!(!ok);
    assert!(
        stderr.contains("plan/other-plan") && stderr.contains("plan/design-plan"),
        "both plans must be named: {stderr}"
    );
    assert!(stderr.contains(&full), "{stderr}");
    assert_eq!(review_ids(plan.path(), src.path()), before);
}

/// An approving plan review closes as `addressed` once every comment is
/// terminal — one of them addressed with a source-repo commit — and closing
/// it leaves the plan `approved`.
#[test]
fn an_approving_plan_review_closes_once_its_comments_are_terminal() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    create_plan(plan.path(), "design-plan", false);
    let source_sha = git_out(src.path(), &["rev-parse", "main"]);
    commit_plan_repo(plan.path());

    let (ok, stdout, stderr) = run_rdm(
        plan.path(),
        plan.path(),
        &["review", "start", "--on", "plan/design-plan", "--no-edit"],
    );
    assert!(ok, "{stderr}");
    let id = stdout.split('\'').nth(1).unwrap().to_string();
    let open_ids = |plan: &Path, src: &Path| -> Vec<String> {
        rdm_json(
            plan,
            src,
            &[
                "review",
                "list",
                "--on",
                "plan/design-plan",
                "--open-comments",
            ],
        )
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["id"].as_str().unwrap().to_string())
        .collect()
    };
    for args in [
        vec![
            "review",
            "comment",
            &id,
            "--body",
            "Consider the edge case.",
            "--no-edit",
        ],
        vec![
            "review",
            "comment",
            &id,
            "--body",
            "Maybe rename this.",
            "--no-edit",
        ],
        vec!["review", "submit", &id, "--verdict", "approve", "--no-edit"],
    ] {
        let (ok, _, stderr) = run_rdm(plan.path(), plan.path(), &args);
        assert!(ok, "rdm {args:?} failed: {stderr}");
    }
    assert_eq!(open_ids(plan.path(), src.path()), vec![id.clone()]);

    // With a comment still open the close is refused.
    let (ok, _, _) = run_rdm(
        plan.path(),
        src.path(),
        &["review", "update", &id, "--state", "addressed"],
    );
    assert!(!ok, "an open comment must block the close");

    for args in [
        vec![
            "review",
            "update",
            &id,
            "--comment",
            "1",
            "--status",
            "addressed",
            "--applied-commit",
            &source_sha,
            "--reply",
            "Handled in the implementation.",
        ],
        vec![
            "review",
            "update",
            &id,
            "--comment",
            "2",
            "--status",
            "wont-fix",
            "--reply",
            "The name is used elsewhere.",
        ],
    ] {
        let (ok, _, stderr) = run_rdm(plan.path(), src.path(), &args);
        assert!(ok, "rdm {args:?} failed: {stderr}");
    }

    let (ok, _, stderr) = run_rdm(
        plan.path(),
        src.path(),
        &["review", "update", &id, "--state", "addressed"],
    );
    assert!(ok, "closing the approving plan review failed: {stderr}");

    let j = review_json(plan.path(), src.path(), &id);
    assert_eq!(j["state"], "addressed");
    assert_eq!(j["verdict"], "approve");
    assert_eq!(j["comments"][0]["status"], "addressed");
    assert_eq!(j["comments"][0]["applied_commit"], source_sha.as_str());
    assert_eq!(j["comments"][0]["applied_commit_repo"], "source");
    assert_eq!(j["comments"][1]["status"], "wont-fix");

    let shown = rdm_json(plan.path(), src.path(), &["plan", "show", "design-plan"]);
    assert_eq!(shown["status"], "approved");
    assert!(open_ids(plan.path(), src.path()).is_empty());
}

// --- Pin: a change target is stored and matched exactly as it was before
// review targets got their own type ---

#[test]
fn a_change_target_is_stored_and_matched_as_before() {
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    create_plan(plan.path(), "p", true);
    let head = git_out(src.path(), &["rev-parse", "HEAD"]);
    let base = git_out(src.path(), &["merge-base", "main", "topic"]);

    let id = start_change_review(
        plan.path(),
        src.path(),
        "change/HEAD",
        &["--implements", "plan/p"],
    );
    let text = std::fs::read_to_string(
        plan.path()
            .join("projects/demo/reviews")
            .join(format!("{id}.md")),
    )
    .unwrap();
    assert!(
        text.contains(&format!(
            "\ntarget:\n  kind: change\n  head: {head}\n  base: {base}\nstate: draft\n"
        )),
        "{text}"
    );
    assert!(text.contains("\nimplements: rdm:plan/p\n"), "{text}");

    let listed = rdm()
        .arg("--root")
        .arg(plan.path())
        .args([
            "review",
            "list",
            "--on",
            &format!("change/{head}"),
            "--format",
            "json",
            "--project",
            "demo",
        ])
        .current_dir(src.path())
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let listed: Value = serde_json::from_slice(&listed).unwrap();
    let ids: Vec<&str> = listed
        .as_array()
        .unwrap()
        .iter()
        .map(|review| review["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, [id.as_str()]);

    assert_eq!(
        review_json(plan.path(), src.path(), &id)["target"],
        serde_json::json!({
            "kind": "change",
            "head": head,
            "base": base,
            "ref": format!("change/{head}"),
        })
    );
}

// --- Pin: backlinks through plans and to code, before the edge table ---

/// Item backlinks through a plan, and commit and path backlinks over body
/// links, review-comment links and change-review fields — while an
/// undeclared frontmatter `rdm:src@…` or `rdm:src/…` value is never one.
#[test]
fn backlinks_through_plans_and_to_code_are_reported_as_before() {
    use serde_json::json;
    let src = init_source_repo();
    let plan = init_plan_repo(src.path());
    let (p, s) = (plan.path(), src.path());
    let topic = git_out(s, &["rev-parse", "topic"]);
    let main = git_out(s, &["rev-parse", "main"]);
    let id = fixture_change_review(s, p);
    let out = review_comment(
        p,
        s,
        &id,
        &["--body", &format!("Head: [h](rdm:src@{topic}).")],
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let (ok, _, stderr) = run_rdm(
        p,
        s,
        &[
            "phase",
            "update",
            "1",
            "--status",
            "done",
            "--commit",
            &topic,
            "--body",
            "Code: [lib](rdm:src/src/lib.rs).",
            "--no-edit",
            "--roadmap",
            "auth",
        ],
    );
    assert!(ok, "{stderr}");
    create_task_with_body(
        p,
        s,
        "pinned",
        &format!("Range: [r](rdm:src/src/lib.rs@{main}#L2-L4), commit: [c](rdm:src@{topic})."),
    );
    create_task_with_body(p, s, "undeclared", "No links.");
    let path = p.join("projects/demo/tasks/undeclared.md");
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(
        &path,
        text.replacen(
            "\n---\n",
            &format!("\nsee_also: rdm:src@{topic}\ncode: rdm:src/src/lib.rs\n---\n"),
            1,
        ),
    )
    .unwrap();

    assert_eq!(
        rdm_json(p, s, &["backlinks", "phase/auth/phase-1-design"]),
        json!([
            {"document": "plan/design-plan", "kind": "plan", "slug": "design-plan",
             "field": "implements"},
            {"document": format!("review/{id}"), "kind": "review", "id": id, "comment": null,
             "field": "implements", "via": "rdm:plan/design-plan"},
        ])
    );
    assert_eq!(
        rdm_json(p, s, &["backlinks", "plan/design-plan"]),
        json!([
            {"document": format!("review/{id}"), "kind": "review", "id": id, "comment": null,
             "field": "implements"},
        ])
    );
    let at_topic = format!("rdm:src@{topic}");
    assert_eq!(
        rdm_json(p, s, &["backlinks", &format!("src@{topic}")]),
        json!([
            {"document": "task/pinned", "kind": "task", "slug": "pinned", "found_in": "body",
             "range_start": 87, "range_end": 140, "link": at_topic, "rev": topic,
             "level": "commit", "unverified": false},
            {"document": format!("review/{id}"), "kind": "review", "id": id, "comment": null,
             "found_in": "field", "field": "head", "link": at_topic, "rev": topic,
             "level": "commit", "unverified": false},
            {"document": format!("review/{id}#comment-1"), "kind": "review", "id": id,
             "comment": 1, "found_in": "body",
             "range_start": 6, "range_end": 59, "link": at_topic, "rev": topic,
             "level": "commit", "unverified": false},
            {"document": format!("review/{id}#comment-1"), "kind": "review", "id": id,
             "comment": 1, "found_in": "anchor",
             "link": at_topic, "rev": topic, "level": "commit",
             "reason": "whole-document", "unverified": false},
        ])
    );
    let on_path = json!([
        {"document": "phase/auth/design", "kind": "phase", "roadmap": "auth", "stem": "design",
         "found_in": "body", "range_start": 6, "range_end": 31,
         "link": format!("rdm:src/src/lib.rs@{topic}"), "path": "src/lib.rs",
         "rev": topic, "level": "file", "unverified": false},
        {"document": "task/pinned", "kind": "task", "slug": "pinned", "found_in": "body",
         "range_start": 7, "range_end": 77,
         "link": format!("rdm:src/src/lib.rs@{main}#L2-L4"), "path": "src/lib.rs",
         "rev": main, "lines": {"start": 2, "end": 4}, "level": "range",
         "unverified": false},
    ]);
    for target in ["src/src/lib.rs", "src/src/lib.rs#L3"] {
        assert_eq!(rdm_json(p, s, &["backlinks", target]), on_path, "{target}");
    }
}

// --- source port pins (document-kernel phase 6): anchoring, drift
// resolution and path classification, recorded by entry kind before change
// reviews read the source only through the narrowed port ---

/// A source repository holding one of every entry kind anchoring and path
/// classification tell apart, with `main` checked out.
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
    std::fs::write(p.join("src/lib.rs"), BASE_FILE).unwrap();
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
    std::fs::write(p.join("src/lib.rs"), HEAD_FILE).unwrap();
    git(p, &["rm", "-q", "gone.rs", "turned"]);
    std::fs::create_dir_all(p.join("turned")).unwrap();
    std::fs::write(p.join("turned/inner"), "inner\n").unwrap();
    git(p, &["add", "src/lib.rs", "turned/inner"]);
    git(p, &["commit", "-m", "topic"]);
    git(p, &["checkout", "main"]);
    dir
}

/// The entry-kinds source, its plan repo, and a change review on `topic`
/// (started with `main` checked out). Returns `(src, plan, id, topic sha)`.
fn entry_kinds_review() -> (TempDir, TempDir, String, String) {
    let src = entry_kinds_source();
    let plan = init_plan_repo(src.path());
    create_plan(plan.path(), "design-plan", true);
    let id = start_change_review(
        plan.path(),
        src.path(),
        "change/topic",
        &["--implements", "rdm:plan/design-plan"],
    );
    let topic = git_out(src.path(), &["rev-parse", "topic"]);
    (src, plan, id, topic)
}

#[test]
fn change_comment_refuses_a_binary_file_as_before() {
    let (src, plan, id, topic) = entry_kinds_review();
    let out = review_comment(
        plan.path(),
        src.path(),
        &id,
        &["--path", "bin.dat", "--quote", "x", "--body", "b"],
    );
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(
        String::from_utf8(out.stderr).unwrap(),
        format!(
            "error: git error: {topic}:bin.dat is not valid UTF-8 — a change review can only anchor comments in text files\n"
        )
    );
    assert!(
        review_json(plan.path(), src.path(), &id)["comments"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn change_comment_refuses_a_submodule_path_as_before() {
    let (src, plan, id, topic) = entry_kinds_review();
    let out = review_comment(
        plan.path(),
        src.path(),
        &id,
        &["--path", "vendor/lib", "--quote", "x", "--body", "b"],
    );
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(
        String::from_utf8(out.stderr).unwrap(),
        format!(
            "error: 'vendor/lib' is a submodule at {topic} — anchor a comment to a file, or omit `path`/`quote` for a whole-change comment\n"
        )
    );
}

#[test]
fn change_review_show_reports_every_anchor_state_as_before() {
    use serde_json::json;
    let src = entry_kinds_source();
    let p = src.path();
    let plan = init_plan_repo(p);
    create_plan(plan.path(), "design-plan", true);

    git(p, &["checkout", "-b", "feature", "main"]);
    std::fs::write(
        p.join("src/lib.rs"),
        "fn one_feature() {}\nfn two() {}\nfn three_feature() {}\n",
    )
    .unwrap();
    std::fs::write(p.join("gone.rs"), "gone\nmore gone\n").unwrap();
    std::fs::write(p.join("turned"), "turned\nmore turned\n").unwrap();
    git(p, &["commit", "-qam", "feature one"]);
    let head = git_out(p, &["rev-parse", "HEAD"]);
    let base = git_out(p, &["rev-parse", "main"]);

    let id = start_change_review(
        plan.path(),
        p,
        "change/feature",
        &[
            "--implements",
            "rdm:plan/design-plan",
            "--author",
            "reviewer",
        ],
    );
    let comments: [&[&str]; 5] = [
        &[
            "--path",
            "src/lib.rs",
            "--quote",
            "fn one_feature() {}",
            "--body",
            "One.",
        ],
        &[
            "--path",
            "src/lib.rs",
            "--quote",
            "fn three_feature() {}",
            "--body",
            "Three.",
        ],
        &[
            "--path",
            "gone.rs",
            "--quote",
            "more gone",
            "--body",
            "Gone.",
        ],
        &[
            "--path",
            "turned",
            "--quote",
            "more turned",
            "--body",
            "Turned.",
        ],
        &["--body", "Whole."],
    ];
    for args in comments {
        add_comment_ok(plan.path(), p, &id, args);
    }

    std::fs::write(
        p.join("src/lib.rs"),
        "fn one_feature() {}\nfn two() {}\nfn three_changed() {}\n",
    )
    .unwrap();
    git(p, &["rm", "-q", "gone.rs", "turned"]);
    std::fs::create_dir_all(p.join("turned")).unwrap();
    std::fs::write(p.join("turned/inner"), "inner\n").unwrap();
    git(p, &["add", "src/lib.rs", "turned/inner"]);
    git(p, &["commit", "-m", "feature two"]);

    let mut j = review_json(plan.path(), p, &id);
    assert!(j["created"].is_string(), "{j}");
    j["created"] = json!("<created>");
    let file_comment =
        |n: u32, path: &str, quote: &str, line: u32, body: &str, resolution: Value| {
            let link = format!("rdm:src/{path}@{head}#L{line}");
            json!({
                "id": n, "status": "open", "closed": false,
                "anchor": {"anchor_type": "file-quote", "path": path, "quote": quote,
                           "occurrence": 1, "start_line": line, "end_line": line},
                "body": body,
                "resolution": resolution,
                "source_link": link,
                "target": {"link": link, "level": "range", "unverified": false}
            })
        };
    let unresolved = json!({"state": "unresolved", "current": null});
    assert_eq!(
        j,
        json!({
            "id": id,
            "author": "reviewer",
            "target": {"kind": "change", "head": head, "base": base,
                       "ref": format!("change/{head}")},
            "head_link": format!("rdm:src@{head}"),
            "base_link": format!("rdm:src@{base}"),
            "state": "draft",
            "created": "<created>",
            "implements": "rdm:plan/design-plan",
            "change_branch": "feature",
            "anchors_degraded": 0,
            "body": "",
            "comments": [
                file_comment(1, "src/lib.rs", "fn one_feature() {}", 1, "One.",
                    json!({"state": "resolved", "quote": "fn one_feature() {}",
                           "range_start": 0, "range_end": 19, "body": "original",
                           "current": null})),
                file_comment(2, "src/lib.rs", "fn three_feature() {}", 3, "Three.",
                    json!({"state": "drifted", "quote": "fn three_feature() {}",
                           "range_start": 32, "range_end": 53, "body": "original",
                           "current": null})),
                file_comment(3, "gone.rs", "more gone", 2, "Gone.", unresolved.clone()),
                file_comment(4, "turned", "more turned", 2, "Turned.", unresolved.clone()),
                {
                    "id": 5, "status": "open", "closed": false,
                    "anchor_state": "whole-document",
                    "body": "Whole.",
                    "resolution": unresolved,
                    "target": {"link": format!("rdm:src@{head}"), "level": "commit",
                               "reason": "whole-document", "unverified": false}
                }
            ]
        })
    );

    let (ok, stdout, stderr) = run_rdm(plan.path(), p, &["review", "show", &id]);
    assert!(ok, "{stderr}");
    let stdout: String = stdout
        .lines()
        .map(|l| {
            if l.starts_with("Created: ") {
                "Created: <created>"
            } else {
                l
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    assert_eq!(
        stdout,
        format!(
            "# Review {id}

Target: change/{head}
State: draft
Author: reviewer
Created: <created>
Base: {base}
Branch: feature
Implements: rdm:plan/design-plan

## Comments

### Comment 1 — open (resolved)

  > fn one_feature() {{}}

One.

Source: rdm:src/src/lib.rs@{head}#L1

### Comment 2 — open (drifted)

  > fn three_feature() {{}}

Three.

Source: rdm:src/src/lib.rs@{head}#L3

### Comment 3 — open (unresolved)

Gone.

Source: rdm:src/gone.rs@{head}#L2

### Comment 4 — open (unresolved)

Turned.

Source: rdm:src/turned@{head}#L2

### Comment 5 — open (unresolved)

Whole."
        )
    );
}

#[test]
fn backlinks_on_binary_directory_and_submodule_paths_as_before() {
    let src = entry_kinds_source();
    let plan = init_plan_repo(src.path());
    let head = git_out(src.path(), &["rev-parse", "HEAD"]);
    let topic = git_out(src.path(), &["rev-parse", "topic"]);
    let location = src.path().canonicalize().unwrap().display().to_string();
    let zeros = "0".repeat(40);

    let (ok, stdout, stderr) = run_rdm(plan.path(), src.path(), &["backlinks", "src/bin.dat"]);
    assert!(ok, "{stderr}");
    assert_eq!(stdout, "No backlinks found.\n");
    assert_eq!(
        rdm_json(plan.path(), src.path(), &["backlinks", "src/bin.dat"]),
        serde_json::json!([])
    );

    for (reference, message) in [
        (
            "src/src/dir".to_string(),
            format!("'src/dir' is a directory at {head} — name a file"),
        ),
        (
            "src/vendor/lib".to_string(),
            format!("'vendor/lib' is a submodule at {head} — name a file"),
        ),
        (
            "src/gone.rs@topic".to_string(),
            format!(
                "'gone.rs' does not exist at {topic} in the source repository — check the path (it is relative to the source repository root)"
            ),
        ),
        (
            format!("src/src/lib.rs@{zeros}"),
            format!(
                "'{zeros}' does not name a commit in the source repository (read from {location}) — fetch it, or name another"
            ),
        ),
    ] {
        for format in [None, Some("json")] {
            let mut args = vec!["backlinks", reference.as_str()];
            if let Some(format) = format {
                args.extend(["--format", format]);
            }
            let out = rdm()
                .arg("--root")
                .arg(plan.path())
                .args(&args)
                .args(["--project", "demo"])
                .current_dir(src.path())
                .output()
                .unwrap();
            assert_eq!(out.status.code(), Some(1), "{reference} {format:?}");
            assert_eq!(String::from_utf8(out.stdout).unwrap(), "", "{reference}");
            assert_eq!(
                String::from_utf8(out.stderr).unwrap(),
                format!("error: {message}\n"),
                "{reference} {format:?}"
            );
        }
    }
}

/// Deviation 2 of the source-port phase: a path spelled with an empty or `.`
/// segment cannot be read at that spelling, so a query nothing annotates now
/// reports it not found — where `ls-tree` normalised it into a file.
#[test]
fn backlinks_on_an_empty_or_dot_segment_path_reports_it_not_found() {
    let src = entry_kinds_source();
    let plan = init_plan_repo(src.path());
    let head = git_out(src.path(), &["rev-parse", "HEAD"]);
    for (reference, path) in [
        ("src/src//lib.rs", "src//lib.rs"),
        ("src/src/./lib.rs", "src/./lib.rs"),
    ] {
        for format in [None, Some("json")] {
            let mut args = vec!["backlinks", reference];
            if let Some(format) = format {
                args.extend(["--format", format]);
            }
            let out = rdm()
                .arg("--root")
                .arg(plan.path())
                .args(&args)
                .args(["--project", "demo"])
                .current_dir(src.path())
                .output()
                .unwrap();
            assert_eq!(out.status.code(), Some(1), "{reference} {format:?}");
            assert_eq!(String::from_utf8(out.stdout).unwrap(), "", "{reference}");
            assert_eq!(
                String::from_utf8(out.stderr).unwrap(),
                format!(
                    "error: '{path}' does not exist at {head} in the source repository — check the path (it is relative to the source repository root)\n"
                ),
                "{reference} {format:?}"
            );
        }
    }
}

/// Deviation 2 of the source-port phase: a missing path containing a glob
/// character is refused as a missing path, like any other — where `git show`
/// read the spelling as a pathspec and the quote was reported not found.
#[test]
fn change_comment_on_a_missing_glob_path_reports_the_path() {
    let (src, plan, id, topic) = entry_kinds_review();
    let out = review_comment(
        plan.path(),
        src.path(),
        &id,
        &["--path", "nope*.rs", "--quote", "x", "--body", "b"],
    );
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(
        String::from_utf8(out.stderr).unwrap(),
        format!(
            "error: 'nope*.rs' does not exist at {topic} — check the path (it is relative to the source repository root), or omit `path` and `quote` for a whole-change comment\n"
        )
    );
}

/// A source repo, on `topic`, whose reviewed change adds three files of six
/// lines, and a plan repo holding a task with six lines: a change review of
/// it and a review of the task, each with `comments` anchored comments and
/// submitted requesting changes.
fn fixture_with_anchored_comments(comments: usize) -> (TempDir, TempDir) {
    let src = init_source_repo();
    let lines = |name: &str| -> String { (1..=6).map(|n| format!("{name} {n}\n")).collect() };
    for name in ["a", "b", "c"] {
        std::fs::write(src.path().join(format!("src/{name}.txt")), lines(name)).unwrap();
    }
    git(src.path(), &["add", "."]);
    git(src.path(), &["commit", "-m", "add files"]);

    let plan = init_plan_repo(src.path());
    create_plan(plan.path(), "design-plan", false);
    create_task_with_body(plan.path(), src.path(), "listed", &lines("item"));
    commit_plan_repo(plan.path());
    let change = start_change_review(
        plan.path(),
        src.path(),
        "change/HEAD",
        &["--implements", "rdm:plan/design-plan"],
    );
    let document = start_change_review(plan.path(), src.path(), "task/listed", &[]);
    for n in 1..=comments {
        let name = ["a", "b", "c"][n % 3];
        let (path, quote) = (format!("src/{name}.txt"), format!("{name} {n}"));
        add_comment_ok(
            plan.path(),
            src.path(),
            &change,
            &["--path", &path, "--quote", &quote, "--body", "Why?"],
        );
        add_comment_ok(
            plan.path(),
            src.path(),
            &document,
            &["--quote", &format!("item {n}"), "--body", "Why?"],
        );
    }
    for id in [&change, &document] {
        let (ok, _, stderr) = run_rdm(
            plan.path(),
            src.path(),
            &[
                "review",
                "submit",
                id,
                "--verdict",
                "request-changes",
                "--no-edit",
            ],
        );
        assert!(ok, "{stderr}");
    }
    (src, plan)
}

/// `args`' stdout, and how many `git` processes the command started.
#[cfg(unix)]
fn count_git_starts(plan: &Path, cwd: &Path, args: &[&str]) -> (String, usize) {
    use std::os::unix::fs::PermissionsExt;
    let path = std::env::var_os("PATH").unwrap();
    let real = std::env::split_paths(&path)
        .map(|dir| dir.join("git"))
        .find(|git| git.is_file())
        .expect("git on PATH");
    let bin = TempDir::new().unwrap();
    let log = bin.path().join("starts.log");
    let wrapper = bin.path().join("git");
    std::fs::write(
        &wrapper,
        format!(
            "#!/bin/sh\necho \"$*\" >> '{}'\nexec '{}' \"$@\"\n",
            log.display(),
            real.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();
    let dirs = std::iter::once(bin.path().to_path_buf()).chain(std::env::split_paths(&path));
    let out = rdm()
        .env("PATH", std::env::join_paths(dirs).unwrap())
        .arg("--root")
        .arg(plan)
        .args(args)
        .args(["--project", "demo"])
        .current_dir(cwd)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "rdm {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let starts = std::fs::read_to_string(&log).unwrap_or_default();
    (
        String::from_utf8(out.stdout).unwrap(),
        starts.lines().count(),
    )
}

#[cfg(unix)]
#[test]
fn listing_reviews_starts_no_git_per_comment() {
    let one = fixture_with_anchored_comments(1);
    let six = fixture_with_anchored_comments(6);
    for list in ["requests", "list"] {
        for format in ["json", "human"] {
            let starts = |(src, plan): &(TempDir, TempDir), comments: usize| {
                let (stdout, starts) = count_git_starts(
                    plan.path(),
                    src.path(),
                    &["review", list, "--format", format],
                );
                if format == "json" {
                    let reviews: Value = serde_json::from_str(&stdout).unwrap();
                    let reviews = reviews.as_array().unwrap();
                    assert_eq!(reviews.len(), 2, "{list}: {stdout}");
                    for review in reviews {
                        let listed = review["comments"].as_array().unwrap();
                        assert_eq!(listed.len(), comments, "{list}: {review}");
                        for comment in listed {
                            assert_eq!(
                                comment["resolution"]["state"], "resolved",
                                "{list}: {comment}"
                            );
                        }
                    }
                }
                starts
            };
            let of_one = starts(&one, 1);
            assert!(of_one > 0, "the wrapper must see the command's git starts");
            assert_eq!(starts(&six, 6), of_one, "review {list} --format {format}");
        }
    }
}

/// The commits of a change that was rebased are on no branch, and a review of
/// them still has to be started, commented and resolved; only `rdm serve`
/// refuses them.
#[test]
fn a_change_rebased_away_is_still_reviewed_at_the_command_line() {
    let src = init_source_repo();
    let source = src.path();
    let plan = init_plan_repo(source);
    create_plan(plan.path(), "design-plan", true);
    let gone = git_out(source, &["rev-parse", "topic"]);
    git(source, &["checkout", "main"]);
    git(source, &["branch", "--delete", "--force", "topic"]);
    let run = |args: &[&str]| {
        let mut cmd = rdm();
        cmd.arg("--root").arg(plan.path()).args(args);
        cmd.args(["--project", "demo"]).current_dir(source);
        let out = cmd.assert().success().get_output().stdout.clone();
        String::from_utf8(out).unwrap()
    };

    let on = format!("change/{gone}");
    let implements = ["--implements", "rdm:plan/design-plan"];
    let id = start_change_review(plan.path(), source, &on, &implements);
    let quote = "fn two_renamed() {}";
    change_comment(plan.path(), source, &id, "src/lib.rs", quote, &[]).success();
    let verdict = ["--verdict", "request-changes", "--body", "Needs work."];
    run(&[&["review", "submit", &id, "--no-edit"], &verdict[..]].concat());
    run(&[
        "review",
        "update",
        &id,
        "--comment",
        "1",
        "--applied-commit",
        &gone,
    ]);

    let shown = review_json(plan.path(), source, &id);
    let comment = &shown["comments"][0];
    assert_eq!(comment["anchor"]["quote"], quote, "{comment}");
    assert_eq!(comment["resolution"]["quote"], quote, "{comment}");
    assert_eq!(comment["applied_commit"], gone.as_str());

    for target in [
        format!("rdm:src@{gone}"),
        format!("rdm:src/src/lib.rs@{gone}"),
    ] {
        let found = run(&["backlinks", &target, "--format", "json"]);
        let found: Value = serde_json::from_str(&found).unwrap();
        assert!(!found.as_array().unwrap().is_empty(), "{target}: {found}");
    }
}
