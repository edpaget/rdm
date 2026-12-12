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
