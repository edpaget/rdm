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

write_rows! {
    task_update_status(staged): [
        "task", "update", "plain-task", "--status", "in-progress", "--no-edit", "--project", "fbm"
    ] => "task.update" { "project": "fbm", "slug": "plain-task", "status": "in-progress" },
    task_update_fields(staged): [
        "task", "update", "plain-task", "--title", "Plain, renamed", "--priority", "critical",
        "--add-tag", "core", "--remove-tag", "ui", "--body", "New body.", "--no-edit",
        "--project", "fbm"
    ] => "task.update" {
        "project": "fbm", "slug": "plain-task", "title": "Plain, renamed",
        "priority": "critical", "add_tag": ["core"], "remove_tag": ["ui"], "body": "New body."
    },
    task_update_reason(staged): [
        "task", "update", "plain-task", "--status", "wont-fix", "--reason", "superseded",
        "--no-edit", "--project", "fbm"
    ] => "task.update" {
        "project": "fbm", "slug": "plain-task", "status": "wont-fix", "reason": "superseded"
    },
}

/// Clearing a close reason a task carries (set and committed first).
#[test]
fn task_update_clear_reason() {
    let opts = crate::harness::Opts::default();
    let set = crate::harness::args(&[
        "task",
        "update",
        "dropped-task",
        "--reason",
        "obsolete",
        "--no-edit",
        "--project",
        "fbm",
    ]);
    let (a, b) = (crate::harness::fresh(), crate::harness::fresh());
    let commit = crate::harness::args(&["commit", "-m", "seed: a close reason"]);
    for repo in [&a, &b] {
        repo.ok(&set, &opts);
        repo.ok(&commit, &opts);
    }
    crate::harness::write_parity_in(
        &a,
        &b,
        &[
            "task",
            "update",
            "dropped-task",
            "--clear-reason",
            "--no-edit",
            "--project",
            "fbm",
        ],
        "task.update",
        serde_json::json!({ "project": "fbm", "slug": "dropped-task", "clear_reason": true }),
        crate::harness::Compare::staged(),
        &opts,
    );
}

const TASK_WT: &str = "code__worktrees/task-review-task";

fn task_worktree_with_commit(repo: &crate::harness::Repo) {
    repo.commit_in(&repo.worktree("task-review-task"), "task.txt", "task\n");
}

fn task_args(extra: &[&str]) -> Vec<String> {
    let mut args = crate::harness::args(&["task", "update", "review-task"]);
    args.extend(crate::harness::args(extra));
    args.extend(crate::harness::args(&["--no-edit", "--project", "fbm"]));
    args
}

fn task_input(extra: serde_json::Value) -> serde_json::Value {
    let mut input = serde_json::json!({ "project": "fbm", "slug": "review-task" });
    for (k, v) in extra.as_object().unwrap() {
        input[k] = v.clone();
    }
    input
}

#[test]
fn task_update_needs_review_stamps() {
    crate::harness::status_row(
        task_worktree_with_commit,
        TASK_WT,
        &[],
        &[],
        |_| task_args(&["--status", "needs-review"]),
        "task.update",
        |_| task_input(serde_json::json!({ "status": "needs-review" })),
    );
}

#[test]
fn task_update_reviewed_gated() {
    crate::harness::status_refusal(
        task_worktree_with_commit,
        TASK_WT,
        &[("RDM_GATES_REVIEWED", "true")],
        |_| task_args(&["--status", "reviewed"]),
        "task.update",
        |_| task_input(serde_json::json!({ "status": "reviewed" })),
    );
}

#[test]
fn task_update_reviewed_override() {
    crate::harness::status_row(
        task_worktree_with_commit,
        TASK_WT,
        &[("RDM_GATES_REVIEWED", "true")],
        &[("gate.override", "reviewed by hand")],
        |_| {
            task_args(&[
                "--status",
                "reviewed",
                "--override-gate",
                "reviewed by hand",
            ])
        },
        "task.update",
        |_| task_input(serde_json::json!({ "status": "reviewed" })),
    );
}

#[test]
fn task_update_source_binding() {
    let wt = |repo: &crate::harness::Repo| repo.worktree("task-review-task").display().to_string();
    crate::harness::status_row(
        task_worktree_with_commit,
        TASK_WT,
        &[],
        &[],
        |a| {
            task_args(&[
                "--status",
                "needs-review",
                "--source",
                &wt(a),
                "--base",
                "main",
            ])
        },
        "task.update",
        |b| {
            task_input(serde_json::json!({
                "status": "needs-review", "source": wt(b), "base": "main"
            }))
        },
    );
}

#[test]
fn task_update_start_commit() {
    let main = |repo: &crate::harness::Repo| {
        repo.git(&repo.code(), &["rev-parse", "main"])
            .trim()
            .to_string()
    };
    crate::harness::status_row(
        |_| {},
        "code",
        &[],
        &[],
        |a| task_args(&["--status", "in-progress", "--start-commit", &main(a)]),
        "task.update",
        |b| task_input(serde_json::json!({ "status": "in-progress", "start_commit": main(b) })),
    );
}

refusal_rows! {
    task_update_tags_and_add_tag: [
        "task", "update", "plain-task", "--tags", "core", "--add-tag", "new", "--no-edit",
        "--project", "fbm"
    ] => "task.update" {
        "project": "fbm", "slug": "plain-task", "tags": ["core"], "add_tag": ["new"]
    },
    task_update_tags_and_remove_tag: [
        "task", "update", "plain-task", "--tags", "core", "--remove-tag", "ui", "--no-edit",
        "--project", "fbm"
    ] => "task.update" {
        "project": "fbm", "slug": "plain-task", "tags": ["core"], "remove_tag": ["ui"]
    },
    task_update_body_and_clear_body: [
        "task", "update", "plain-task", "--body", "New.", "--clear-body", "--no-edit",
        "--project", "fbm"
    ] => "task.update" {
        "project": "fbm", "slug": "plain-task", "body": "New.", "clear_body": true
    },
    task_update_reason_and_clear_reason: [
        "task", "update", "plain-task", "--reason", "why", "--clear-reason", "--no-edit",
        "--project", "fbm"
    ] => "task.update" {
        "project": "fbm", "slug": "plain-task", "reason": "why", "clear_reason": true
    },
    task_update_override_not_reviewed: [
        "task", "update", "plain-task", "--status", "done", "--override-gate", "by hand",
        "--no-edit", "--project", "fbm"
    ] => "task.update" {
        "project": "fbm", "slug": "plain-task", "status": "done"
    }; crate::harness::Opts::default().context("gate.override", "by hand"),
    task_list_active_and_status: [
        "task", "list", "--active", "--status", "open", "--project", "fbm"
    ] => "task.list" { "project": "fbm", "active": true, "status": "open" },
    promote_neither_target: ["promote", "plain-task", "--project", "fbm"]
        => "task.promote" { "project": "fbm", "task_slug": "plain-task" },
    promote_both_targets: [
        "promote", "plain-task", "--roadmap-slug", "plain-roadmap", "--into", "second-roadmap",
        "--project", "fbm"
    ] => "task.promote" {
        "project": "fbm", "task_slug": "plain-task", "roadmap_slug": "plain-roadmap",
        "into": "second-roadmap"
    },
    promote_new_roadmap_with_body: [
        "promote", "plain-task", "--roadmap-slug", "plain-roadmap", "--body", "Folded.",
        "--project", "fbm"
    ] => "task.promote" {
        "project": "fbm", "task_slug": "plain-task", "roadmap_slug": "plain-roadmap",
        "body": "Folded."
    },
}
