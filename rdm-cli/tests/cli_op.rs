//! The hidden `rdm op` entry point: compiled-in extensions' operations are
//! listed and callable, input is validated, a failing call stages nothing,
//! and each task operation's output equals the matching `rdm task …
//! --format json` output.

use assert_cmd::Command;
use serde_json::{Value, json};
use std::path::Path;
use tempfile::TempDir;

fn rdm(dir: &Path) -> Command {
    let mut cmd = Command::cargo_bin("rdm").unwrap();
    // Isolate from host global config (e.g. default_format = "json").
    cmd.env("XDG_CONFIG_HOME", "/dev/null/nonexistent");
    cmd.env_remove("RDM_PROJECT");
    cmd.arg("--root").arg(dir);
    cmd
}

/// Runs `args` and returns its stdout, asserting success.
fn run(dir: &Path, args: &[&str]) -> String {
    let out = rdm(dir).args(args).output().unwrap();
    assert!(
        out.status.success(),
        "rdm {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

/// Runs `args` and parses its stdout as JSON.
fn run_json(dir: &Path, args: &[&str]) -> Value {
    let stdout = run(dir, args);
    serde_json::from_str(&stdout).unwrap_or_else(|err| panic!("{args:?}: {err}: {stdout}"))
}

/// `rdm op call <name> --input <input>`, parsed.
fn op(dir: &Path, name: &str, input: Value) -> Value {
    run_json(dir, &["op", "call", name, "--input", &input.to_string()])
}

/// A plan repo with project `fbm`, everything committed.
fn init(dir: &Path) {
    run(dir, &["init"]);
    run(dir, &["project", "create", "fbm"]);
    // Declare this rdm's own version up front, so no later write stages a
    // `min_rdm_version` raise of its own.
    run(
        dir,
        &[
            "config",
            "set",
            "min_rdm_version",
            env!("CARGO_PKG_VERSION"),
        ],
    );
    run(dir, &["commit", "-m", "seed: plan repo"]);
}

/// [`init`], then tasks of several statuses, priorities and tags, one with
/// a body, one done, and a plan implementing one; `alpha`'s body is then
/// edited in a second commit.
fn seeded() -> TempDir {
    let dir = TempDir::new().unwrap();
    let p = dir.path();
    init(p);
    for (slug, priority, tags) in [
        ("alpha", "high", "a,b"),
        ("beta", "medium", "a"),
        ("delta", "critical", "b"),
        ("gamma", "low", ""),
    ] {
        let mut args = vec![
            "task",
            "create",
            slug,
            "--project",
            "fbm",
            "--priority",
            priority,
            "--no-edit",
        ];
        if !tags.is_empty() {
            args.extend(["--tags", tags]);
        }
        if slug == "alpha" {
            args.extend(["--body", "Alpha body.\n"]);
        }
        run(p, &args);
    }
    run(
        p,
        &[
            "task",
            "update",
            "beta",
            "--status",
            "in-progress",
            "--project",
            "fbm",
            "--no-edit",
        ],
    );
    run(
        p,
        &[
            "task",
            "update",
            "gamma",
            "--status",
            "done",
            "--project",
            "fbm",
            "--no-edit",
        ],
    );
    run(
        p,
        &[
            "plan",
            "create",
            "alpha-plan",
            "--title",
            "Alpha plan",
            "--implements",
            "task/alpha",
            "--project",
            "fbm",
            "--body",
            "Do it.",
            "--no-edit",
        ],
    );
    run(p, &["commit", "-m", "seed: tasks and a plan"]);
    run(
        p,
        &[
            "task",
            "update",
            "alpha",
            "--body",
            "Alpha body, edited.\n",
            "--project",
            "fbm",
            "--no-edit",
        ],
    );
    run(p, &["commit", "-m", "edit alpha"]);
    dir
}

#[test]
fn op_list_includes_builtin_operations() {
    let dir = TempDir::new().unwrap();
    init(dir.path());
    let listed = run_json(dir.path(), &["op", "list", "--format", "json"]);
    let ops: Vec<(String, String, bool)> = listed["operations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|op| {
            (
                op["name"].as_str().unwrap().to_string(),
                op["extension"].as_str().unwrap().to_string(),
                op["mutates"].as_bool().unwrap(),
            )
        })
        .collect();
    for (name, extension, mutates) in [
        ("doc.list", "kernel", false),
        ("doc.get", "kernel", false),
        ("edge.list", "kernel", false),
        ("doc.tags", "kernel", false),
        ("task.list", "tasks", false),
        ("task.show", "tasks", false),
        ("task.get", "tasks", false),
        ("task.history", "tasks", false),
        ("task.create", "tasks", true),
        ("roadmap.get", "roadmaps", false),
        ("phase.get", "roadmaps", false),
    ] {
        assert!(
            ops.contains(&(name.to_string(), extension.to_string(), mutates)),
            "{name} missing from {ops:?}"
        );
    }
    assert_eq!(listed["refused"], json!([]));

    let text = run(dir.path(), &["op", "list"]);
    assert!(
        text.lines()
            .any(|line| line.starts_with("task.create") && line.contains("mutates")),
        "{text}"
    );
}

#[test]
fn op_list_registers_every_first_party_extension() {
    let dir = TempDir::new().unwrap();
    init(dir.path());
    let listed = run_json(dir.path(), &["op", "list", "--format", "json"]);
    let extensions: std::collections::BTreeSet<&str> = listed["operations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|op| op["extension"].as_str().unwrap())
        .collect();
    assert_eq!(
        extensions,
        [
            "agent-config",
            "gates",
            "guidance",
            "kernel",
            "links",
            "models",
            "plans",
            "projects",
            "repo",
            "reviews",
            "roadmaps",
            "runs",
            "search",
            "tasks",
            "web",
            "worktrees"
        ]
        .into_iter()
        .collect(),
        "{listed}"
    );
    assert_eq!(listed["refused"], json!([]));
}

#[test]
fn op_is_hidden_from_help() {
    let dir = TempDir::new().unwrap();
    let help = run(dir.path(), &["--help"]);
    assert!(
        !help
            .lines()
            .any(|line| line.trim_start().starts_with("op ")),
        "{help}"
    );
}

#[test]
fn op_call_runs_a_builtin_operation() {
    let dir = TempDir::new().unwrap();
    init(dir.path());
    let out = op(dir.path(), "task.list", json!({ "project": "fbm" }));
    assert_eq!(out, json!([]));
}

/// `rdm status` stdout, for comparing before and after.
fn status(dir: &Path) -> String {
    run(dir, &["status"])
}

#[test]
fn op_call_rejects_invalid_input() {
    let dir = seeded();
    let p = dir.path();
    let before = status(p);
    for (name, input, pointer) in [
        ("task.show", json!({ "project": "fbm", "slug": 3 }), "/slug"),
        (
            "task.create",
            json!({ "project": "fbm", "slug": "x", "colour": "red" }),
            "/colour",
        ),
        ("task.create", json!({ "slug": "x" }), "/project"),
    ] {
        let out = rdm(p)
            .args(["op", "call", name, "--input", &input.to_string()])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(1), "{name} {input}");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains(pointer), "{name} {input}: {stderr}");
        assert!(out.stdout.is_empty());
    }
    assert_eq!(status(p), before);
    assert!(!p.join("projects/fbm/tasks/x.md").exists());
}

#[test]
fn op_call_unknown_operation() {
    let dir = TempDir::new().unwrap();
    init(dir.path());
    let out = rdm(dir.path())
        .args(["op", "call", "nope.run"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("nope.run"));
}

#[test]
fn op_call_accepts_context_entries() {
    let dir = seeded();
    let p = dir.path();
    let input = json!({ "project": "fbm" }).to_string();
    let plain = run(p, &["op", "call", "task.list", "--input", &input]);
    let with_context = run(
        p,
        &[
            "op",
            "call",
            "task.list",
            "--input",
            &input,
            "--context",
            "test.flag=on",
            "--context",
            r#"test.count={"n":1}"#,
        ],
    );
    assert_eq!(with_context, plain);
}

#[test]
fn op_call_rejects_an_invalid_context_key() {
    let dir = TempDir::new().unwrap();
    init(dir.path());
    for entry in ["Bad=1", "noequals"] {
        let out = rdm(dir.path())
            .args(["op", "call", "task.list", "--input", r#"{"project":"fbm"}"#])
            .args(["--context", entry])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(1), "{entry}");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains(entry), "{entry}: {stderr}");
        assert!(out.stdout.is_empty(), "{entry}");
    }
}

#[test]
fn op_call_refuses_input_that_is_not_json() {
    let dir = TempDir::new().unwrap();
    init(dir.path());
    let out = rdm(dir.path())
        .args(["op", "call", "task.list", "--input", "{project: fbm"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("--input is not valid JSON"));
}

#[test]
fn failing_create_stages_nothing() {
    let dir = seeded();
    let p = dir.path();
    let before = status(p);
    let alpha = std::fs::read_to_string(p.join("projects/fbm/tasks/alpha.md")).unwrap();
    let out = rdm(p)
        .args([
            "op",
            "call",
            "task.create",
            "--input",
            &json!({ "project": "fbm", "slug": "alpha", "title": "Again" }).to_string(),
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("alpha"),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(status(p), before);
    assert_eq!(
        std::fs::read_to_string(p.join("projects/fbm/tasks/alpha.md")).unwrap(),
        alpha
    );
}

#[test]
fn task_list_operation_matches_task_list_json() {
    let dir = seeded();
    let p = dir.path();
    let cases: Vec<(Vec<&str>, Value)> = vec![
        (vec![], json!({})),
        (vec!["--status", "all"], json!({ "status": "all" })),
        (vec!["--status", "done"], json!({ "status": "done" })),
        (vec!["--active"], json!({ "active": true })),
        (vec!["--priority", "high"], json!({ "priority": "high" })),
        (
            vec!["--tag", "a", "--tag", "b"],
            json!({ "tags": ["a", "b"] }),
        ),
    ];
    for (flags, mut input) in cases {
        let mut args = vec!["task", "list", "--project", "fbm", "--format", "json"];
        args.extend(flags.iter().copied());
        let command = run_json(p, &args);
        input["project"] = json!("fbm");
        let operation = op(p, "task.list", input.clone());
        assert_eq!(operation, command, "task list {flags:?} vs {input}");
        assert!(
            !command.as_array().unwrap().is_empty() || flags == ["--active"],
            "case {flags:?} selects something"
        );
    }
}

#[test]
fn task_show_operation_matches_task_show_json() {
    let dir = seeded();
    let p = dir.path();
    let history = run_json(
        p,
        &[
            "task",
            "history",
            "alpha",
            "--project",
            "fbm",
            "--format",
            "json",
        ],
    );
    let first = history[0]["sha"].as_str().unwrap().to_string();

    let cases: Vec<(&str, Vec<&str>, Value)> = vec![
        ("beta", vec![], json!({})),
        ("alpha", vec![], json!({})),
        ("alpha", vec!["--no-body"], json!({ "no_body": true })),
        ("alpha", vec!["--at", &first], json!({ "at": first })),
    ];
    for (slug, flags, mut input) in cases {
        let mut args = vec!["task", "show", slug, "--project", "fbm", "--format", "json"];
        args.extend(flags.iter().copied());
        let command = run_json(p, &args);
        input["project"] = json!("fbm");
        input["slug"] = json!(slug);
        assert_eq!(
            op(p, "task.show", input.clone()),
            command,
            "task show {slug} {flags:?}"
        );
    }
    // The cases above really cover a task with an implementing plan and a
    // historical body.
    let with_plan = op(p, "task.show", json!({ "project": "fbm", "slug": "alpha" }));
    assert_eq!(with_plan["plans"][0]["slug"], "alpha-plan");
    let then = op(
        p,
        "task.show",
        json!({ "project": "fbm", "slug": "alpha", "at": first }),
    );
    assert_eq!(then["body"], "Alpha body.\n");
}

#[test]
fn task_history_operation_matches_task_history_json() {
    let dir = seeded();
    let p = dir.path();
    let command = run_json(
        p,
        &[
            "task",
            "history",
            "alpha",
            "--project",
            "fbm",
            "--format",
            "json",
        ],
    );
    assert_eq!(command.as_array().unwrap().len(), 2);
    assert_eq!(
        op(
            p,
            "task.history",
            json!({ "project": "fbm", "slug": "alpha" })
        ),
        command
    );
}

/// A slug no task file can have names no task: `task.history` reports it
/// not found, as for any other unknown slug.
#[test]
fn task_history_operation_of_a_slug_with_a_slash_is_task_not_found() {
    let dir = seeded();
    let out = rdm(dir.path())
        .args([
            "op",
            "call",
            "task.history",
            "--input",
            &json!({ "project": "fbm", "slug": "a/b" }).to_string(),
        ])
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{stderr}");
    assert_eq!(stderr, "error: task not found: a/b\n");
}

#[test]
fn task_create_operation_matches_task_create_json() {
    let by_command = TempDir::new().unwrap();
    let by_operation = TempDir::new().unwrap();
    init(by_command.path());
    init(by_operation.path());

    let command = run_json(
        by_command.path(),
        &[
            "task",
            "create",
            "new-one",
            "--title",
            "A new one",
            "--priority",
            "high",
            "--tags",
            "x,y",
            "--body",
            "Body text.\n",
            "--project",
            "fbm",
            "--no-edit",
            "--format",
            "json",
        ],
    );
    let operation = op(
        by_operation.path(),
        "task.create",
        json!({
            "project": "fbm",
            "slug": "new-one",
            "title": "A new one",
            "priority": "high",
            "tags": ["x", "y"],
            "body": "Body text.\n"
        }),
    );
    assert_eq!(operation, command);

    let file =
        |dir: &TempDir| std::fs::read(dir.path().join("projects/fbm/tasks/new-one.md")).unwrap();
    assert_eq!(file(&by_operation), file(&by_command));
    assert_eq!(
        status(by_operation.path()),
        status(by_command.path()),
        "both stage the same change"
    );
}

#[test]
fn task_create_operation_defaults_title_and_priority_like_the_command() {
    let by_command = TempDir::new().unwrap();
    let by_operation = TempDir::new().unwrap();
    init(by_command.path());
    init(by_operation.path());
    let command = run_json(
        by_command.path(),
        &[
            "task",
            "create",
            "bare",
            "--project",
            "fbm",
            "--body",
            "",
            "--no-edit",
            "--format",
            "json",
        ],
    );
    let operation = op(
        by_operation.path(),
        "task.create",
        json!({ "project": "fbm", "slug": "bare", "body": "" }),
    );
    assert_eq!(operation, command);
}

/// A plan repo whose `rdm.toml` carries a `[models]` table with the
/// unknown key `smal`.
fn with_an_unknown_models_key() -> TempDir {
    let dir = TempDir::new().unwrap();
    run(dir.path(), &["init"]);
    let config = dir.path().join("rdm.toml");
    let mut text = std::fs::read_to_string(&config).unwrap();
    text.push_str("\n[models]\nsmal = \"haiku\"\n");
    std::fs::write(&config, text).unwrap();
    dir
}

const UNKNOWN_KEY_WARNING: &str =
    "unknown key `models.smal` in rdm.toml is ignored — check its spelling";

#[test]
fn op_call_prints_an_operations_warning_on_stderr_and_exits_zero() {
    let dir = with_an_unknown_models_key();
    let out = rdm(dir.path())
        .args(["op", "call", "model.show", "--input", "{}"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert!(
        stderr
            .lines()
            .any(|line| line == format!("warning: {UNKNOWN_KEY_WARNING}")),
        "{stderr}"
    );
    let stdout: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(stdout["host"], "claude", "the bare model.show output");
    assert!(stdout.get("warnings").is_none(), "{stdout}");
}

#[test]
fn op_call_json_carries_warnings_in_a_warnings_array() {
    let dir = with_an_unknown_models_key();
    let out = rdm(dir.path())
        .args([
            "op",
            "call",
            "model.show",
            "--input",
            "{}",
            "--format",
            "json",
        ])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert!(!stderr.contains("warning:"), "{stderr}");
    let stdout: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(stdout["output"]["host"], "claude", "{stdout}");
    assert_eq!(
        stdout["warnings"],
        json!([{ "code": "models.unknown-key", "message": UNKNOWN_KEY_WARNING }])
    );
}
