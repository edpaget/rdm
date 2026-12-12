//! The tasks family (`rdm-ext-tasks`).

use crate::fixture::meta;

read_rows! {
    task_list_all: ["task", "list", "--status", "all", "--project", "fbm"]
        => "task.list" { "project": "fbm", "status": "all" },
    task_show_at: ["task", "show", "fixture-task-open", "--at", meta("seed"), "--project", "fbm"]
        => "task.show" { "project": "fbm", "slug": "fixture-task-open", "at": meta("seed") },
    task_history: ["task", "history", "fixture-task-open", "--project", "fbm"]
        => "task.history" { "project": "fbm", "slug": "fixture-task-open" },
}

write_rows! {
    task_create_full(output): [
        "task", "create", "new-task", "--title", "New Task", "--priority", "high",
        "--tags", "core,ui", "--body", "A new task linking [plain](rdm:task/plain-task).",
        "--no-edit", "--project", "fbm"
    ] => "task.create" {
        "project": "fbm", "slug": "new-task", "title": "New Task", "priority": "high",
        "tags": ["core", "ui"], "body": "A new task linking [plain](rdm:task/plain-task)."
    },
}

write_rows! {
    task_merge(staged): [
        "task", "merge", "fixture-task-open", "--from", "plain-task,dropped-task", "--no-edit",
        "--project", "fbm"
    ] => "task.merge" {
        "project": "fbm", "survivor": "fixture-task-open", "from": ["plain-task", "dropped-task"]
    },
    promote_new_roadmap(staged): [
        "promote", "plain-task", "--roadmap-slug", "plain-roadmap", "--project", "fbm"
    ] => "task.promote" {
        "project": "fbm", "task_slug": "plain-task", "roadmap_slug": "plain-roadmap"
    },
    promote_into_existing(staged): [
        "promote", "plain-task", "--into", "second-roadmap", "--body", "Folded in.", "--no-edit",
        "--project", "fbm"
    ] => "task.promote" {
        "project": "fbm", "task_slug": "plain-task", "into": "second-roadmap",
        "body": "Folded in."
    },
}

/// Merging tasks already folded into the survivor folds nothing more, on
/// either side.
#[test]
fn task_merge_idempotent() {
    let merge = [
        "task",
        "merge",
        "fixture-task-open",
        "--from",
        "plain-task",
        "--no-edit",
        "--project",
        "fbm",
    ]
    .map(String::from);
    let opts = crate::harness::Opts::default();
    let (a, b) = (crate::harness::fresh(), crate::harness::fresh());
    a.ok(&merge, &opts);
    b.ok(&merge, &opts);
    crate::harness::write_parity_in(
        &a,
        &b,
        &merge.iter().map(String::as_str).collect::<Vec<_>>(),
        "task.merge",
        serde_json::json!({
            "project": "fbm", "survivor": "fixture-task-open", "from": ["plain-task"]
        }),
        crate::harness::Compare::staged(),
        &opts,
    );
}
