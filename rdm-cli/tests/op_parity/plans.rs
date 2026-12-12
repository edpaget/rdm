//! The plans family (`rdm-ext-plans`).

use crate::fixture::meta;

read_rows! {
    plan_show: ["plan", "show", "beta-plan", "--project", "fbm"]
        => "plan.show" { "project": "fbm", "slug": "beta-plan" },
    plan_show_no_body: ["plan", "show", "beta-plan", "--no-body", "--project", "fbm"]
        => "plan.show" { "project": "fbm", "slug": "beta-plan", "no_body": true },
    plan_show_at: ["plan", "show", "plain-task-plan", "--at", meta("seed"), "--project", "fbm"]
        => "plan.show" { "project": "fbm", "slug": "plain-task-plan", "at": meta("seed") },
    plan_list: ["plan", "list", "--project", "fbm"]
        => "plan.list" { "project": "fbm" },
    plan_list_implements: ["plan", "list", "--implements", "task/plain-task", "--project", "fbm"]
        => "plan.list" { "project": "fbm", "implements": "task/plain-task" },
    plan_list_status: ["plan", "list", "--status", "superseded", "--project", "fbm"]
        => "plan.list" { "project": "fbm", "status": "superseded" },
}

write_rows! {
    plan_create(output): [
        "plan", "create", "review-task-plan", "--title", "Review task plan",
        "--implements", "task/review-task", "--body", "Plan it.", "--no-edit", "--project", "fbm"
    ] => "plan.create" {
        "project": "fbm", "slug": "review-task-plan", "title": "Review task plan",
        "implements": "task/review-task", "body": "Plan it."
    },
    plan_create_supersedes(output): [
        "plan", "create", "beta-plan-v2", "--implements", "phase/second-roadmap/phase-2-beta",
        "--supersedes", "plan/beta-plan", "--no-edit", "--project", "fbm"
    ] => "plan.create" {
        "project": "fbm", "slug": "beta-plan-v2", "implements": "phase/second-roadmap/phase-2-beta",
        "supersedes": "plan/beta-plan"
    },
    plan_update_title_body(staged): [
        "plan", "update", "beta-plan", "--title", "Beta plan, renamed", "--body", "New body.",
        "--no-edit", "--project", "fbm"
    ] => "plan.update" {
        "project": "fbm", "slug": "beta-plan", "title": "Beta plan, renamed", "body": "New body."
    },
    plan_update_clear_body(staged): [
        "plan", "update", "beta-plan", "--clear-body", "--no-edit", "--project", "fbm"
    ] => "plan.update" { "project": "fbm", "slug": "beta-plan", "clear_body": true },
    plan_delete(staged): ["plan", "delete", "plain-task-plan-v2", "--force", "--project", "fbm"]
        => "plan.delete" { "project": "fbm", "slug": "plain-task-plan-v2", "force": true },
}

refusal_rows! {
    plan_delete_without_force: ["plan", "delete", "plain-task-plan-v2", "--project", "fbm"]
        => "plan.delete" { "project": "fbm", "slug": "plain-task-plan-v2" },
    plan_create_invalid_implements: [
        "plan", "create", "odd-plan", "--implements", "nonsense", "--no-edit", "--project", "fbm"
    ] => "plan.create" { "project": "fbm", "slug": "odd-plan", "implements": "nonsense" },
    plan_create_invalid_supersedes: [
        "plan", "create", "odd-plan", "--implements", "task/review-task", "--supersedes",
        "nonsense", "--no-edit", "--project", "fbm"
    ] => "plan.create" {
        "project": "fbm", "slug": "odd-plan", "implements": "task/review-task",
        "supersedes": "nonsense"
    },
}
