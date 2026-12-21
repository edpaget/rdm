use assert_cmd::Command;
use predicates::prelude::*;
use std::path::Path;
use tempfile::TempDir;

fn rdm() -> Command {
    let mut cmd = Command::cargo_bin("rdm").unwrap();
    // Isolate from host global config (e.g. default_format = "json").
    cmd.env("XDG_CONFIG_HOME", "/dev/null/nonexistent");
    // Isolate from any RDM_PROJECT set in the ambient environment.
    cmd.env_remove("RDM_PROJECT");
    cmd
}

fn init(dir: &TempDir) {
    rdm()
        .arg("--root")
        .arg(dir.path())
        .arg("init")
        .assert()
        .success();
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["project", "create", "fbm"])
        .assert()
        .success();
}

fn create_task(dir: &TempDir, slug: &str, tags: &str) {
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "task",
            "create",
            slug,
            "--title",
            slug,
            "--tags",
            tags,
            "--project",
            "fbm",
            "--no-edit",
        ])
        .assert()
        .success();
}

fn create_roadmap(dir: &TempDir, slug: &str, tags: &str) {
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args([
            "roadmap",
            "create",
            slug,
            "--title",
            slug,
            "--tags",
            tags,
            "--project",
            "fbm",
            "--no-edit",
        ])
        .assert()
        .success();
}

fn stdout_of(dir: &TempDir, args: &[&str]) -> Vec<u8> {
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(args)
        .assert()
        .success()
        .get_output()
        .stdout
        .clone()
}

#[test]
fn lists_tags_for_project() {
    let dir = TempDir::new().unwrap();
    init(&dir);
    create_task(&dir, "t1", "cli");
    create_task(&dir, "t2", "cli");
    create_task(&dir, "t3", "web-ui");

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["tag", "list", "--project", "fbm"])
        .assert()
        .success();
}

#[test]
fn human_output_shows_tag_with_count() {
    let dir = TempDir::new().unwrap();
    init(&dir);
    for slug in ["t1", "t2", "t3"] {
        create_task(&dir, slug, "cli");
    }
    for slug in ["w1", "w2", "w3", "w4"] {
        create_task(&dir, slug, "web-ui");
    }
    create_roadmap(&dir, "r1", "web-ui");

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["tag", "list", "--project", "fbm"])
        .assert()
        .success()
        .stdout(predicate::str::contains("cli     3      0         3"))
        .stdout(predicate::str::contains("web-ui  5      1         4"));
}

#[test]
fn empty_project_reports_no_tags() {
    let dir = TempDir::new().unwrap();
    init(&dir);

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["tag", "list", "--project", "fbm"])
        .assert()
        .success()
        .stdout(predicate::str::contains("No tags in use."));
}

#[test]
fn json_format_emits_array_of_tag_counts() {
    let dir = TempDir::new().unwrap();
    init(&dir);
    for slug in ["t1", "t2", "t3"] {
        create_task(&dir, slug, "cli");
    }
    create_task(&dir, "b1", "bug");

    let out = stdout_of(
        &dir,
        &["tag", "list", "--project", "fbm", "--format", "json"],
    );
    let value: serde_json::Value = serde_json::from_slice(&out).unwrap();
    let arr = value.as_array().expect("expected a JSON array");
    assert_eq!(arr.len(), 2, "got: {value}");
    assert_eq!(arr[0]["tag"], "cli");
    assert_eq!(arr[0]["count"], 3);
    assert_eq!(arr[0]["tasks"], 3);
    assert_eq!(arr[0]["roadmaps"], 0);
    assert_eq!(arr[1]["tag"], "bug");
    assert_eq!(arr[1]["count"], 1);
}

#[test]
fn json_format_empty_project_emits_empty_array() {
    let dir = TempDir::new().unwrap();
    init(&dir);

    let out = stdout_of(
        &dir,
        &["tag", "list", "--project", "fbm", "--format", "json"],
    );
    let value: serde_json::Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(value, serde_json::json!([]));
}

#[test]
fn tag_on_one_item_is_counted_once() {
    let dir = TempDir::new().unwrap();
    init(&dir);
    create_task(&dir, "t1", "cli,cli");

    let out = stdout_of(
        &dir,
        &["tag", "list", "--project", "fbm", "--format", "json"],
    );
    let value: serde_json::Value = serde_json::from_slice(&out).unwrap();
    let arr = value.as_array().unwrap();
    assert_eq!(arr.len(), 1, "got: {value}");
    assert_eq!(arr[0]["count"], 1);
}

#[test]
fn unknown_project_fails_with_actionable_error() {
    let dir = TempDir::new().unwrap();
    init(&dir);

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["tag", "list", "--project", "nope"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("nope"));
}

#[test]
fn resolves_default_project_without_flag() {
    let dir = TempDir::new().unwrap();
    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["init", "--default-project", "fbm"])
        .assert()
        .success();
    create_task(&dir, "t1", "cli");

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["tag", "list"])
        .assert()
        .success()
        .stdout(predicate::str::contains("cli  1"));
}

#[test]
fn table_format_draws_the_tag_table() {
    let dir = TempDir::new().unwrap();
    init(&dir);
    create_task(&dir, "t1", "cli");

    rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["tag", "list", "--project", "fbm", "--format", "table"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Roadmaps"))
        .stdout(predicate::str::contains("cli"));
}

// --- Pin: tag commands and tag filters before the kernel tag facility ---

/// `rdm --root <plan> <args> --project demo`.
fn rdm_demo(plan: &Path, args: &[&str]) -> Command {
    let mut cmd = rdm();
    cmd.arg("--root")
        .arg(plan)
        .args(args)
        .args(["--project", "demo"]);
    cmd
}

/// `rdm <args>`'s stdout against `plan`'s `demo` project, asserting
/// success.
fn demo_stdout(plan: &Path, args: &[&str]) -> String {
    let out = rdm_demo(plan, args)
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    String::from_utf8(out).unwrap()
}

/// `rdm <args> --format json`'s stdout against `plan`'s `demo` project,
/// parsed.
fn demo_json(plan: &Path, args: &[&str]) -> serde_json::Value {
    let mut args = args.to_vec();
    args.extend(["--format", "json"]);
    let out = demo_stdout(plan, &args);
    serde_json::from_str(&out).unwrap_or_else(|err| panic!("{err}\n{out}"))
}

/// Adds `tags: [cli, plan-only]` as the last frontmatter entry of the file
/// at `path`.
fn add_hand_written_tags(path: &Path) {
    let text = std::fs::read_to_string(path).unwrap();
    let close = text[3..].find("\n---\n").unwrap() + 3;
    let text = format!(
        "{}\ntags: [cli, plan-only]{}",
        &text[..close],
        &text[close..]
    );
    std::fs::write(path, text).unwrap();
}

/// `text` with every `YYYY-MM-DD` date written as `<date>`.
fn without_dates(text: &str) -> String {
    regex::Regex::new(r"\d{4}-\d{2}-\d{2}")
        .unwrap()
        .replace_all(text, "<date>")
        .into_owned()
}

/// A plan repo, project `demo`, holding:
///
/// - roadmap `alpha` tagged `cli, api`, with phases `a` (tagged
///   `cli, perf`) and `b` (untagged); roadmap `beta` tagged `cli`,
///   archived; roadmap `gamma`, untagged;
/// - tasks `t1` (`cli, bug`), `t2` (`CLI`), `t3` (`bug`, done) and `t4`
///   (untagged), every date in them rewritten to `2026-01-01`;
/// - a plan `q`, a draft review and an open run, each carrying a
///   hand-written `tags: [cli, plan-only]`.
///
/// Returns the repo, the review's id and the run's id.
fn tag_corpus_repo() -> (TempDir, String, String) {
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
    let p = dir.path();
    let ok = |args: &[&str]| {
        rdm_demo(p, args).assert().success();
    };
    for (slug, title, tags) in [
        ("alpha", "Alpha", "cli,api"),
        ("beta", "Beta", "cli"),
        ("gamma", "Gamma", ""),
    ] {
        ok(&[
            "roadmap",
            "create",
            slug,
            "--title",
            title,
            "--tags",
            tags,
            "--no-edit",
        ]);
    }
    for (number, slug, title, tags) in [("1", "a", "A", "cli,perf"), ("2", "b", "B", "")] {
        ok(&[
            "phase",
            "create",
            slug,
            "--title",
            title,
            "--number",
            number,
            "--tags",
            tags,
            "--no-edit",
            "--roadmap",
            "alpha",
        ]);
    }
    ok(&["roadmap", "archive", "beta"]);
    for (slug, tags) in [("t1", "cli,bug"), ("t2", "CLI"), ("t3", "bug"), ("t4", "")] {
        ok(&[
            "task",
            "create",
            slug,
            "--title",
            slug,
            "--tags",
            tags,
            "--no-edit",
        ]);
    }
    ok(&["task", "update", "t3", "--status", "done", "--no-edit"]);
    let tasks = p.join("projects/demo/tasks");
    let dated = regex::Regex::new(r"(?m)^(created|completed): \d{4}-\d{2}-\d{2}$").unwrap();
    for slug in ["t1", "t2", "t3", "t4"] {
        let path = tasks.join(format!("{slug}.md"));
        let text = std::fs::read_to_string(&path).unwrap();
        std::fs::write(&path, dated.replace_all(&text, "$1: 2026-01-01").as_ref()).unwrap();
    }
    ok(&[
        "plan",
        "create",
        "q",
        "--title",
        "Q",
        "--implements",
        "task/t1",
        "--body",
        "Steps.",
        "--no-edit",
    ]);
    let review = demo_json(
        p,
        &[
            "review",
            "start",
            "--on",
            "task/t1",
            "--author",
            "tester",
            "--body",
            "Summary.",
            "--no-edit",
        ],
    )["id"]
        .as_str()
        .unwrap()
        .to_string();
    let run = demo_stdout(
        p,
        &[
            "run",
            "record",
            "--driver",
            "autopilot",
            "--roadmap",
            "alpha",
            "--session-uuid",
            "s1",
        ],
    )
    .trim()
    .to_string();
    add_hand_written_tags(&p.join("projects/demo/plans/q.md"));
    add_hand_written_tags(&p.join(format!("projects/demo/reviews/{review}.md")));
    add_hand_written_tags(&p.join(format!("projects/demo/runs/{run}.md")));
    (dir, review, run)
}

#[test]
fn tag_list_output_is_as_before() {
    use serde_json::json;
    let (plan, _, _) = tag_corpus_repo();
    let p = plan.path();

    // `cli` counts roadmap `alpha` and task `t1` only: not archived `beta`,
    // not phase `a`, not the plan, review or run. `CLI` is its own
    // tag, done `t3` counts, and `plan-only` is not listed.
    assert_eq!(
        demo_json(p, &["tag", "list"]),
        json!([
            {"tag": "bug", "count": 2, "roadmaps": 0, "tasks": 2},
            {"tag": "cli", "count": 2, "roadmaps": 1, "tasks": 1},
            {"tag": "CLI", "count": 1, "roadmaps": 0, "tasks": 1},
            {"tag": "api", "count": 1, "roadmaps": 1, "tasks": 0},
        ])
    );
    assert_eq!(
        demo_stdout(p, &["tag", "list"]),
        "Tag  Count  Roadmaps  Tasks\nbug  2      0         2\ncli  2      1         1\n\
         CLI  1      0         1\napi  1      1         0\n"
    );
}

#[test]
fn tag_filtered_lists_are_as_before() {
    use serde_json::json;
    let (plan, _, _) = tag_corpus_repo();
    let p = plan.path();

    let task = |slug: &str, status: &str, tags: &[&str]| {
        json!({
            "slug": slug, "ref": format!("task/{slug}"), "review_ref": format!("task/{slug}"),
            "title": slug, "status": status, "priority": "medium", "created": "2026-01-01",
            "tags": tags,
        })
    };
    let t1 = task("t1", "open", &["cli", "bug"]);
    let t3 = task("t3", "done", &["bug"]);
    let t1_row = "Slug  Title  Status  Priority  Tags\nt1    t1     open    medium    cli, bug\n";
    for args in [
        &["task", "list", "--tag", "cli"][..],
        &["task", "list", "--tag", "cli", "--tag", "bug"],
    ] {
        assert_eq!(demo_json(p, args), json!([t1]), "{args:?}");
        assert_eq!(demo_stdout(p, args), t1_row, "{args:?}");
    }
    assert_eq!(demo_json(p, &["task", "list", "--tag", "Cli"]), json!([]));
    assert_eq!(
        demo_stdout(p, &["task", "list", "--tag", "Cli"]),
        "No tasks found.\n"
    );
    let all_bug = &["task", "list", "--status", "all", "--tag", "bug"];
    assert_eq!(demo_json(p, all_bug), json!([t1, t3]));
    assert_eq!(
        demo_stdout(p, all_bug),
        "Slug  Title  Status  Priority  Tags\nt1    t1     open    medium    cli, bug\nt3    t3     done    medium    bug\n"
    );

    let alpha = json!({
        "slug": "alpha", "ref": "alpha", "review_ref": "roadmap/alpha", "title": "Alpha",
        "total_phases": 2, "done_phases": 0, "progress": "0/2 done", "status": "not-started",
        "tags": ["cli", "api"],
    });
    let table = "Roadmap  Title  Progress  Tags\nalpha    Alpha  0/2 done  cli, api\n";
    let args = &["roadmap", "list", "--tag", "cli"];
    assert_eq!(demo_json(p, args), json!([alpha]), "{args:?}");
    assert_eq!(demo_stdout(p, args), table, "{args:?}");
    // `rdm list` names each roadmap's project.
    let mut listed = alpha.clone();
    listed["project"] = json!("demo");
    let args = &["list", "--tag", "cli"];
    assert_eq!(demo_json(p, args), json!([listed]), "{args:?}");
    assert_eq!(demo_stdout(p, args), table, "{args:?}");
    let archived = &["roadmap", "list", "--archived", "--tag", "cli"];
    assert_eq!(
        demo_json(p, archived),
        json!([{
            "slug": "beta", "ref": "beta", "review_ref": "roadmap/beta", "title": "Beta",
            "total_phases": 0, "done_phases": 0, "progress": "no phases", "status": "not-started",
            "tags": ["cli"],
        }])
    );
    assert_eq!(
        demo_stdout(p, archived),
        "Roadmap  Title  Progress   Tags\nbeta     Beta   no phases  cli\n"
    );

    let search = &["search", "", "--tag", "cli"];
    assert_eq!(
        demo_json(p, search),
        json!([
            {"kind": "roadmap", "identifier": "alpha", "project": "demo", "title": "Alpha",
             "snippet": "Alpha", "score": 0, "tags": ["cli", "api"], "roadmap": "alpha",
             "ref": "alpha", "review_ref": "roadmap/alpha"},
            {"kind": "phase", "identifier": "alpha/a", "project": "demo", "title": "A",
             "snippet": "A", "score": 0, "tags": ["cli", "perf"], "status": "not-started",
             "roadmap": "alpha", "stem": "a", "ref": "alpha/a",
             "review_ref": "phase/alpha/a"},
            {"kind": "task", "identifier": "t1", "project": "demo", "title": "t1",
             "snippet": "t1", "score": 0, "tags": ["cli", "bug"], "status": "open",
             "slug": "t1", "ref": "task/t1", "review_ref": "task/t1"},
        ])
    );
    assert_eq!(
        demo_stdout(p, search),
        "#  Type     Title  Identifier  Snippet\n1  roadmap  Alpha  alpha       Alpha\n\
         2  phase    A      alpha/a     A\n3  task     t1     t1          t1\n"
    );
    let reviews = &["search", "", "--tag", "cli", "--type", "review"];
    assert_eq!(demo_json(p, reviews), json!([]));
    assert_eq!(demo_stdout(p, reviews), "No results found.\n");

    // A task's age moves with the clock; everything else is pinned.
    let backlog = &["backlog", "report", "--tag", "cli"];
    let mut report = demo_json(p, backlog);
    let age = &mut report["stale_tasks"][0]["age_days"];
    assert!(age.is_u64(), "{report}");
    *age = json!(0);
    assert_eq!(
        report,
        json!({
            "stale_tasks": [{
                "slug": "t1", "title": "t1", "status": "open", "created": "2026-01-01",
                "age_days": 0, "tags": ["cli", "bug"],
            }],
            "duplicate_clusters": [],
            "tag_clusters": [],
            "archivable_roadmaps": [],
        })
    );
    let human = regex::Regex::new(r"\d+ days old")
        .unwrap()
        .replace_all(&demo_stdout(p, backlog), "N days old")
        .into_owned();
    assert_eq!(
        human,
        "## Stale tasks\n\nt1 — t1 (open, N days old, created 2026-01-01)\n\n## Duplicate clusters\n\nNo duplicate clusters.\n\n## Tag clusters\n\nNo tag clusters.\n\n## Archivable roadmaps\n\nNo archivable roadmaps.\n"
    );
}

#[test]
fn tag_writes_normalise_as_before() {
    use serde_json::json;
    let (plan, _, _) = tag_corpus_repo();
    let p = plan.path();
    let read = |rel: &str| without_dates(&std::fs::read_to_string(p.join(rel)).unwrap());

    assert_eq!(
        demo_stdout(
            p,
            &[
                "task",
                "create",
                "n",
                "--title",
                "N",
                "--tags",
                " a, ,b,a,B",
                "--no-edit"
            ]
        ),
        "Created task 'n' in project 'demo'.\n\nNext: rdm task show n --project demo\n"
    );
    assert_eq!(
        demo_json(p, &["task", "show", "n", "--no-body"])["tags"],
        json!(["a", "b", "B"])
    );
    assert_eq!(
        read("projects/demo/tasks/n.md"),
        "---\nproject: demo\ntitle: N\nstatus: open\npriority: medium\ncreated: <date>\ntags:\n- a\n- b\n- B\n---\n"
    );

    assert_eq!(
        demo_stdout(
            p,
            &[
                "task",
                "update",
                "n",
                "--add-tag",
                "c,a",
                "--remove-tag",
                "b",
                "--no-edit"
            ]
        ),
        "Updated task 'n' → status: open, priority: medium\n"
    );
    assert_eq!(
        read("projects/demo/tasks/n.md"),
        "---\nproject: demo\ntitle: N\nstatus: open\npriority: medium\ncreated: <date>\ntags:\n- a\n- B\n- c\n---\n"
    );

    assert_eq!(
        demo_stdout(
            p,
            &["roadmap", "update", "gamma", "--tags", " x ,x", "--no-edit"]
        ),
        "Updated roadmap 'gamma'.\n"
    );
    assert_eq!(
        read("projects/demo/roadmaps/gamma/roadmap.md"),
        "---\nproject: demo\nroadmap: gamma\ntitle: Gamma\nphases: []\ntags:\n- x\n---\n"
    );

    // A list that is only whitespace clears the tags.
    assert_eq!(
        demo_stdout(
            p,
            &[
                "phase",
                "update",
                "1",
                "--roadmap",
                "alpha",
                "--tags",
                " ",
                "--no-edit"
            ]
        ),
        "Updated 'a' → not-started\n"
    );
    assert_eq!(
        read("projects/demo/roadmaps/alpha/a.md"),
        "---\nphase: 1\ntitle: A\nstatus: not-started\n---\n"
    );

    assert_eq!(
        demo_stdout(p, &["task", "merge", "t4", "--from", "t1"]),
        "Merged 1 task(s) into 't4'.\n"
    );
    assert_eq!(
        read("projects/demo/tasks/t4.md"),
        "---\nproject: demo\ntitle: t4\nstatus: open\npriority: medium\ncreated: <date>\ntags:\n- cli\n- bug\n---\n\n\n\n## Merged from task `t1`\n"
    );
}

#[test]
fn undeclared_tags_survive_plan_review_and_run_writes() {
    let (plan, review, run) = tag_corpus_repo();
    let p = plan.path();

    rdm_demo(p, &["plan", "update", "q", "--title", "Q2", "--no-edit"])
        .assert()
        .success();
    rdm_demo(
        p,
        &["review", "comment", &review, "--body", "Note.", "--no-edit"],
    )
    .assert()
    .success();
    rdm_demo(p, &["run", "unit-start", &run, "--unit", "1"])
        .assert()
        .success();

    let plan_path = p.join("projects/demo/plans/q.md");
    let review_path = p.join(format!("projects/demo/reviews/{review}.md"));
    let run_path = p.join(format!("projects/demo/runs/{run}.md"));
    for (path, rewritten) in [
        (&plan_path, "title: Q2\n"),
        (&review_path, "  body: Note.\n"),
        (&run_path, "- unit: a\n"),
    ] {
        let text = std::fs::read_to_string(path).unwrap();
        let frontmatter = &text[..text[3..].find("\n---\n").unwrap() + 3];
        assert!(frontmatter.contains(rewritten), "{text}");
        assert!(
            frontmatter
                .lines()
                .any(|line| line == "tags: [cli, plan-only]"),
            "{text}"
        );
    }
}

#[test]
fn tag_list_names_a_malformed_task_as_before() {
    let (plan, _, _) = tag_corpus_repo();
    let p = plan.path();
    let path = p.join("projects/demo/tasks/t2.md");
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, text.replace("status: open", "status: bogus")).unwrap();

    let out = rdm_demo(p, &["tag", "list"])
        .assert()
        .code(1)
        .get_output()
        .clone();
    assert!(out.stdout.is_empty());
    assert_eq!(
        String::from_utf8(out.stderr).unwrap(),
        "error: failed to parse frontmatter in projects/demo/tasks/t2.md: \
         unknown variant `bogus`, expected one of open, in-progress, needs-review, reviewed, \
         done, blocked, wont-fix at line 4, column 9\n"
    );
}
