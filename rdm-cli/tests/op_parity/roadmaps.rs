//! The roadmaps family (`rdm-ext-roadmaps`): roadmaps, phases, `list`,
//! `next` and `tree`.

use crate::fixture::meta;

read_rows! {
    roadmap_show: ["roadmap", "show", "second-roadmap", "--project", "fbm"]
        => "roadmap.show" { "project": "fbm", "slug": "second-roadmap" },
    roadmap_show_no_body: ["roadmap", "show", "second-roadmap", "--no-body", "--project", "fbm"]
        => "roadmap.show" { "project": "fbm", "slug": "second-roadmap", "no_body": true },
    roadmap_show_at: [
        "roadmap", "show", "second-roadmap", "--at", meta("seed"), "--project", "fbm"
    ] => "roadmap.show" { "project": "fbm", "slug": "second-roadmap", "at": meta("seed") },
    roadmap_list: ["roadmap", "list", "--project", "fbm"]
        => "roadmap.list" { "project": "fbm" },
    roadmap_list_archived: ["roadmap", "list", "--archived", "--project", "fbm"]
        => "roadmap.list" { "project": "fbm", "archived": true },
    roadmap_list_sort_priority: ["roadmap", "list", "--sort", "priority", "--project", "fbm"]
        => "roadmap.list" { "project": "fbm", "sort": "priority" },
    roadmap_list_priority: ["roadmap", "list", "--priority", "high", "--project", "fbm"]
        => "roadmap.list" { "project": "fbm", "priority": "high" },
    roadmap_list_tags: ["roadmap", "list", "--tag", "core", "--tag", "ui", "--project", "fbm"]
        => "roadmap.list" { "project": "fbm", "tag": ["core", "ui"] },
    overview_project: ["list", "--project", "fbm"]
        => "roadmap.overview" { "project": "fbm" },
    overview_all: ["list", "--all"]
        => "roadmap.overview" { "all": true },
    overview_tags: ["list", "--tag", "core", "--project", "fbm"]
        => "roadmap.overview" { "project": "fbm", "tag": ["core"] },
    phase_list: ["phase", "list", "--roadmap", "second-roadmap", "--project", "fbm"]
        => "phase.list" { "project": "fbm", "roadmap": "second-roadmap" },
    phase_list_active: [
        "phase", "list", "--active", "--roadmap", "second-roadmap", "--project", "fbm"
    ] => "phase.list" { "project": "fbm", "roadmap": "second-roadmap", "active": true },
    phase_show_number: ["phase", "show", "2", "--roadmap", "second-roadmap", "--project", "fbm"]
        => "phase.show" { "project": "fbm", "roadmap": "second-roadmap", "stem": "2" },
    phase_show_stem: [
        "phase", "show", "phase-3-gamma", "--roadmap", "second-roadmap", "--project", "fbm"
    ] => "phase.show" { "project": "fbm", "roadmap": "second-roadmap", "stem": "phase-3-gamma" },
    phase_show_no_body: [
        "phase", "show", "2", "--no-body", "--roadmap", "second-roadmap", "--project", "fbm"
    ] => "phase.show" {
        "project": "fbm", "roadmap": "second-roadmap", "stem": "2", "no_body": true
    },
    phase_show_at: [
        "phase", "show", "2", "--at", meta("seed"), "--roadmap", "second-roadmap",
        "--project", "fbm"
    ] => "phase.show" {
        "project": "fbm", "roadmap": "second-roadmap", "stem": "2", "at": meta("seed")
    },
    phase_history: ["phase", "history", "2", "--roadmap", "second-roadmap", "--project", "fbm"]
        => "phase.history" { "project": "fbm", "roadmap": "second-roadmap", "stem": "2" },
    phase_history_archived: [
        "phase", "history", "1", "--roadmap", "old-roadmap", "--project", "fbm"
    ] => "phase.history" { "project": "fbm", "roadmap": "old-roadmap", "stem": "1" },
    next: ["next", "--roadmap", "sample-roadmap", "--project", "fbm"]
        => "phase.next" { "project": "fbm", "roadmap": "sample-roadmap" },
    next_blocked: ["next", "--roadmap", "second-roadmap", "--project", "fbm"]
        => "phase.next" { "project": "fbm", "roadmap": "second-roadmap" },
    tree: ["tree", "--project", "fbm"]
        => "tree.show" { "project": "fbm" },
    tree_active: ["tree", "--active", "--project", "fbm"]
        => "tree.show" { "project": "fbm", "active": true },
}

refusal_rows! {
    roadmap_show_archived: ["roadmap", "show", "old-roadmap", "--project", "fbm"]
        => "roadmap.show" { "project": "fbm", "slug": "old-roadmap" },
    phase_show_archived: ["phase", "show", "1", "--roadmap", "old-roadmap", "--project", "fbm"]
        => "phase.show" { "project": "fbm", "roadmap": "old-roadmap", "stem": "1" },
    roadmap_delete_without_force: ["roadmap", "delete", "done-roadmap", "--project", "fbm"]
        => "roadmap.delete" { "project": "fbm", "slug": "done-roadmap" },
}

write_rows! {
    roadmap_create(output): ["roadmap", "create", "fresh", "--no-edit", "--project", "fbm"]
        => "roadmap.create" { "project": "fbm", "slug": "fresh" },
    roadmap_create_full(output): [
        "roadmap", "create", "fresh", "--title", "Fresh Roadmap", "--priority", "critical",
        "--tags", "core,new", "--body", "A fresh roadmap.", "--no-edit", "--project", "fbm"
    ] => "roadmap.create" {
        "project": "fbm", "slug": "fresh", "title": "Fresh Roadmap", "priority": "critical",
        "tags": ["core", "new"], "body": "A fresh roadmap."
    },
    roadmap_update_title_body(staged): [
        "roadmap", "update", "second-roadmap", "--title", "Second, renamed", "--body",
        "New body.", "--no-edit", "--project", "fbm"
    ] => "roadmap.update" {
        "project": "fbm", "slug": "second-roadmap", "title": "Second, renamed",
        "body": "New body."
    },
    roadmap_update_clear_priority(staged): [
        "roadmap", "update", "second-roadmap", "--clear-priority", "--no-edit", "--project", "fbm"
    ] => "roadmap.update" { "project": "fbm", "slug": "second-roadmap", "clear_priority": true },
    roadmap_update_add_remove_tag(staged): [
        "roadmap", "update", "second-roadmap", "--add-tag", "fresh", "--remove-tag", "ui",
        "--no-edit", "--project", "fbm"
    ] => "roadmap.update" {
        "project": "fbm", "slug": "second-roadmap", "add_tag": ["fresh"], "remove_tag": ["ui"]
    },
    roadmap_update_clear_body(staged): [
        "roadmap", "update", "second-roadmap", "--clear-body", "--no-edit", "--project", "fbm"
    ] => "roadmap.update" { "project": "fbm", "slug": "second-roadmap", "clear_body": true },
    roadmap_depend(staged): [
        "roadmap", "depend", "sample-roadmap", "--on", "done-roadmap", "--project", "fbm"
    ] => "roadmap.depend" { "project": "fbm", "slug": "sample-roadmap", "on": "done-roadmap" },
    roadmap_undepend(staged): [
        "roadmap", "undepend", "second-roadmap", "--on", "sample-roadmap", "--project", "fbm"
    ] => "roadmap.undepend" {
        "project": "fbm", "slug": "second-roadmap", "on": "sample-roadmap"
    },
    roadmap_delete(staged): ["roadmap", "delete", "done-roadmap", "--force", "--project", "fbm"]
        => "roadmap.delete" { "project": "fbm", "slug": "done-roadmap", "force": true },
    roadmap_split(staged): [
        "roadmap", "split", "second-roadmap", "--phases", "5", "6", "--into", "split-off",
        "--title", "Split Off", "--project", "fbm"
    ] => "roadmap.split" {
        "project": "fbm", "slug": "second-roadmap", "phases": ["5", "6"], "into": "split-off",
        "title": "Split Off"
    },
    roadmap_split_depends_on(staged): [
        "roadmap", "split", "second-roadmap", "--phases", "phase-6-zeta", "--into", "split-off",
        "--title", "Split Off", "--depends-on", "--project", "fbm"
    ] => "roadmap.split" {
        "project": "fbm", "slug": "second-roadmap", "phases": ["phase-6-zeta"],
        "into": "split-off", "title": "Split Off", "depends_on": true
    },
    roadmap_archive(staged): ["roadmap", "archive", "done-roadmap", "--project", "fbm"]
        => "roadmap.archive" { "project": "fbm", "slug": "done-roadmap" },
    roadmap_archive_force(staged): [
        "roadmap", "archive", "sample-roadmap", "--force", "--project", "fbm"
    ] => "roadmap.archive" { "project": "fbm", "slug": "sample-roadmap", "force": true },
    roadmap_unarchive(staged): ["roadmap", "unarchive", "old-roadmap", "--project", "fbm"]
        => "roadmap.unarchive" { "project": "fbm", "slug": "old-roadmap" },
    phase_create(output): [
        "phase", "create", "eta", "--no-edit", "--roadmap", "second-roadmap", "--project", "fbm"
    ] => "phase.create" { "project": "fbm", "roadmap": "second-roadmap", "slug": "eta" },
    phase_create_full(output): [
        "phase", "create", "eta", "--title", "Phase eta", "--number", "3", "--tags", "core,ui",
        "--difficulty", "hard", "--model", "large", "--body", "Eta body.", "--no-edit",
        "--roadmap", "second-roadmap", "--project", "fbm"
    ] => "phase.create" {
        "project": "fbm", "roadmap": "second-roadmap", "slug": "eta", "title": "Phase eta",
        "number": 3, "tags": ["core", "ui"], "difficulty": "hard", "model": "large",
        "body": "Eta body."
    },
    phase_remove(staged): [
        "phase", "remove", "6", "--roadmap", "second-roadmap", "--project", "fbm"
    ] => "phase.remove" { "project": "fbm", "roadmap": "second-roadmap", "stem": "6" },
}
