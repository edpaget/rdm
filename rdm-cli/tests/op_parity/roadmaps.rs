//! The roadmaps family (`rdm-ext-roadmaps`): roadmaps, phases, `list`,
//! `next` and `tree`.

use crate::fixture::meta;
use crate::harness::Opts;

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
    roadmap_deps: ["roadmap", "deps", "--project", "fbm"]
        => "roadmap.deps" { "project": "fbm" },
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
    // A stem no phase file can have: no revision touched it, so both
    // return an empty history.
    phase_history_slash_stem: [
        "phase", "history", "x/y", "--roadmap", "second-roadmap", "--project", "fbm"
    ] => "phase.history" { "project": "fbm", "roadmap": "second-roadmap", "stem": "x/y" },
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
    roadmap_update_tags_and_add_tag: [
        "roadmap", "update", "second-roadmap", "--tags", "core", "--add-tag", "new", "--no-edit",
        "--project", "fbm"
    ] => "roadmap.update" {
        "project": "fbm", "slug": "second-roadmap", "tags": ["core"], "add_tag": ["new"]
    },
    roadmap_update_tags_and_remove_tag: [
        "roadmap", "update", "second-roadmap", "--tags", "core", "--remove-tag", "ui",
        "--no-edit", "--project", "fbm"
    ] => "roadmap.update" {
        "project": "fbm", "slug": "second-roadmap", "tags": ["core"], "remove_tag": ["ui"]
    },
    roadmap_update_priority_and_clear_priority: [
        "roadmap", "update", "second-roadmap", "--priority", "low", "--clear-priority",
        "--no-edit", "--project", "fbm"
    ] => "roadmap.update" {
        "project": "fbm", "slug": "second-roadmap", "priority": "low", "clear_priority": true
    },
    roadmap_update_body_and_clear_body: [
        "roadmap", "update", "second-roadmap", "--body", "New.", "--clear-body", "--no-edit",
        "--project", "fbm"
    ] => "roadmap.update" {
        "project": "fbm", "slug": "second-roadmap", "body": "New.", "clear_body": true
    },
    roadmap_list_archived_sort: [
        "roadmap", "list", "--archived", "--sort", "priority", "--project", "fbm"
    ] => "roadmap.list" { "project": "fbm", "archived": true, "sort": "priority" },
    roadmap_list_archived_priority: [
        "roadmap", "list", "--archived", "--priority", "high", "--project", "fbm"
    ] => "roadmap.list" { "project": "fbm", "archived": true, "priority": "high" },
    phase_update_tags_and_add_tag: [
        "phase", "update", "6", "--tags", "core", "--add-tag", "new", "--no-edit", "--roadmap",
        "second-roadmap", "--project", "fbm"
    ] => "phase.update" {
        "project": "fbm", "roadmap": "second-roadmap", "stem": "6", "tags": ["core"],
        "add_tag": ["new"]
    },
    phase_update_tags_and_remove_tag: [
        "phase", "update", "6", "--tags", "core", "--remove-tag", "ui", "--no-edit", "--roadmap",
        "second-roadmap", "--project", "fbm"
    ] => "phase.update" {
        "project": "fbm", "roadmap": "second-roadmap", "stem": "6", "tags": ["core"],
        "remove_tag": ["ui"]
    },
    phase_update_commit_non_terminal: [
        "phase", "update", "6", "--status", "in-progress", "--commit", "abc1234", "--no-edit",
        "--roadmap", "second-roadmap", "--project", "fbm"
    ] => "phase.update" {
        "project": "fbm", "roadmap": "second-roadmap", "stem": "6", "status": "in-progress",
        "commit": "abc1234"
    },
    phase_update_commit_without_status: [
        "phase", "update", "6", "--commit", "abc1234", "--no-edit", "--roadmap",
        "second-roadmap", "--project", "fbm"
    ] => "phase.update" {
        "project": "fbm", "roadmap": "second-roadmap", "stem": "6", "commit": "abc1234"
    },
    phase_update_override_not_reviewed: [
        "phase", "update", "6", "--status", "done", "--override-gate", "by hand", "--no-edit",
        "--roadmap", "second-roadmap", "--project", "fbm"
    ] => "phase.update" {
        "project": "fbm", "roadmap": "second-roadmap", "stem": "6", "status": "done"
    }; Opts::default().context("gate.override", "by hand"),
    phase_update_difficulty_and_clear_difficulty: [
        "phase", "update", "6", "--difficulty", "hard", "--clear-difficulty", "--no-edit",
        "--roadmap", "second-roadmap", "--project", "fbm"
    ] => "phase.update" {
        "project": "fbm", "roadmap": "second-roadmap", "stem": "6", "difficulty": "hard",
        "clear_difficulty": true
    },
    phase_update_model_and_clear_model: [
        "phase", "update", "6", "--model", "large", "--clear-model", "--no-edit", "--roadmap",
        "second-roadmap", "--project", "fbm"
    ] => "phase.update" {
        "project": "fbm", "roadmap": "second-roadmap", "stem": "6", "model": "large",
        "clear_model": true
    },
    phase_update_body_and_clear_body: [
        "phase", "update", "6", "--body", "New.", "--clear-body", "--no-edit", "--roadmap",
        "second-roadmap", "--project", "fbm"
    ] => "phase.update" {
        "project": "fbm", "roadmap": "second-roadmap", "stem": "6", "body": "New.",
        "clear_body": true
    },
    phase_update_reason_and_clear_reason: [
        "phase", "update", "4", "--reason", "why", "--clear-reason", "--no-edit", "--roadmap",
        "second-roadmap", "--project", "fbm"
    ] => "phase.update" {
        "project": "fbm", "roadmap": "second-roadmap", "stem": "4", "reason": "why",
        "clear_reason": true
    },
    phase_update_estimate_snapshot_without_difficulty: [
        "phase", "update", "3", "--expected-estimate-snapshot", "snapshot", "--no-edit",
        "--roadmap", "sample-roadmap", "--project", "fbm"
    ] => "phase.update" {
        "project": "fbm", "roadmap": "sample-roadmap", "stem": "3",
        "expected_estimate_snapshot": "snapshot"
    },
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
    phase_renumber_to(staged): [
        "phase", "renumber", "6", "--to", "2", "--roadmap", "second-roadmap", "--project", "fbm"
    ] => "phase.renumber" {
        "project": "fbm", "roadmap": "second-roadmap", "stem": "6", "to": 2
    },
    phase_renumber_order(staged): [
        "phase", "renumber", "--order", "zeta", "5", "4", "3", "2", "alpha", "--roadmap",
        "second-roadmap", "--project", "fbm"
    ] => "phase.renumber" {
        "project": "fbm", "roadmap": "second-roadmap",
        "order": ["zeta", "5", "4", "3", "2", "alpha"]
    },
    phase_split(staged): [
        "phase", "split", "2", "--slug", "beta-two", "--title", "Beta two", "--body",
        "The second half.", "--no-edit", "--roadmap", "second-roadmap", "--project", "fbm"
    ] => "phase.split" {
        "project": "fbm", "roadmap": "second-roadmap", "stem": "2", "slug": "beta-two",
        "title": "Beta two", "body": "The second half."
    },
    phase_split_before_source_body(staged): [
        "phase", "split", "zeta", "--slug", "zeta-zero", "--title", "Zeta zero", "--body",
        "The first half.", "--source-body", "The rest.", "--before", "--no-edit", "--roadmap",
        "second-roadmap", "--project", "fbm"
    ] => "phase.split" {
        "project": "fbm", "roadmap": "second-roadmap", "stem": "zeta", "slug": "zeta-zero",
        "title": "Zeta zero", "body": "The first half.", "source_body": "The rest.",
        "before": true
    },
}

refusal_rows! {
    phase_split_done: [
        "phase", "split", "1", "--slug", "alpha-two", "--title", "Alpha two", "--body", "More.",
        "--no-edit", "--roadmap", "second-roadmap", "--project", "fbm"
    ] => "phase.split" {
        "project": "fbm", "roadmap": "second-roadmap", "stem": "1", "slug": "alpha-two",
        "title": "Alpha two", "body": "More."
    },
    phase_renumber_order_missing: [
        "phase", "renumber", "--order", "1", "2", "--roadmap", "second-roadmap",
        "--project", "fbm"
    ] => "phase.renumber" {
        "project": "fbm", "roadmap": "second-roadmap", "order": ["1", "2"]
    },
}

write_rows! {
    phase_update_status(staged): [
        "phase", "update", "6", "--status", "in-progress", "--no-edit", "--roadmap",
        "second-roadmap", "--project", "fbm"
    ] => "phase.update" {
        "project": "fbm", "roadmap": "second-roadmap", "stem": "6", "status": "in-progress"
    },
    phase_update_title_tags(staged): [
        "phase", "update", "6", "--title", "Zeta, renamed", "--tags", "core,new", "--no-edit",
        "--roadmap", "second-roadmap", "--project", "fbm"
    ] => "phase.update" {
        "project": "fbm", "roadmap": "second-roadmap", "stem": "6", "title": "Zeta, renamed",
        "tags": ["core", "new"]
    },
    phase_update_estimate(staged): [
        "phase", "update", "6", "--difficulty", "hard", "--model", "large", "--no-edit",
        "--roadmap", "second-roadmap", "--project", "fbm"
    ] => "phase.update" {
        "project": "fbm", "roadmap": "second-roadmap", "stem": "6", "difficulty": "hard",
        "model": "large"
    },
    phase_update_clear_difficulty_model(staged): [
        "phase", "update", "2", "--clear-difficulty", "--clear-model", "--no-edit",
        "--roadmap", "second-roadmap", "--project", "fbm"
    ] => "phase.update" {
        "project": "fbm", "roadmap": "second-roadmap", "stem": "2", "clear_difficulty": true,
        "clear_model": true
    },
    phase_update_blocked_reason(staged): [
        "phase", "update", "6", "--status", "blocked", "--reason", "waiting", "--no-edit",
        "--roadmap", "second-roadmap", "--project", "fbm"
    ] => "phase.update" {
        "project": "fbm", "roadmap": "second-roadmap", "stem": "6", "status": "blocked",
        "reason": "waiting"
    },
    phase_update_clear_reason(staged): [
        "phase", "update", "4", "--clear-reason", "--no-edit", "--roadmap", "second-roadmap",
        "--project", "fbm"
    ] => "phase.update" {
        "project": "fbm", "roadmap": "second-roadmap", "stem": "4", "clear_reason": true
    },
    phase_update_commit(staged): [
        "phase", "update", "6", "--status", "done", "--commit", "abc1234", "--no-edit",
        "--roadmap", "second-roadmap", "--project", "fbm"
    ] => "phase.update" {
        "project": "fbm", "roadmap": "second-roadmap", "stem": "6", "status": "done",
        "commit": "abc1234"
    },
}

/// `--expected-estimate-snapshot`: estimate an unestimated phase only when
/// it still reads as the snapshot taken.
#[test]
fn phase_update_conditional_estimate() {
    let snapshot = |repo: &crate::harness::Repo| -> String {
        let shown: serde_json::Value = serde_json::from_str(&repo.cli_json(
            &crate::harness::args(&[
                "phase",
                "show",
                "3",
                "--roadmap",
                "sample-roadmap",
                "--project",
                "fbm",
            ]),
            &Opts::default(),
        ))
        .unwrap();
        shown["estimate_snapshot"].as_str().unwrap().to_string()
    };
    let (a, b) = (crate::harness::fresh(), crate::harness::fresh());
    let (sa, sb) = (snapshot(&a), snapshot(&b));
    assert_eq!(sa, sb);
    crate::harness::write_parity_in(
        &a,
        &b,
        &[
            "phase",
            "update",
            "3",
            "--expected-estimate-snapshot",
            &sa,
            "--difficulty",
            "easy",
            "--no-edit",
            "--roadmap",
            "sample-roadmap",
            "--project",
            "fbm",
        ],
        "phase.update",
        serde_json::json!({
            "project": "fbm", "roadmap": "sample-roadmap", "stem": "3",
            "expected_estimate_snapshot": sb, "difficulty": "easy"
        }),
        crate::harness::Compare::staged(),
        &Opts::default(),
    );
}

/// A conditional estimate sets only the difficulty and body: any other
/// field beside a snapshot that still matches is refused, on both sides.
#[test]
fn phase_update_conditional_estimate_conflicts() {
    let template = crate::harness::fresh();
    let shown: serde_json::Value = serde_json::from_str(&template.cli_json(
        &crate::harness::args(&[
            "phase",
            "show",
            "3",
            "--roadmap",
            "sample-roadmap",
            "--project",
            "fbm",
        ]),
        &Opts::default(),
    ))
    .unwrap();
    let snapshot = shown["estimate_snapshot"].as_str().unwrap();
    for (flag, value, input) in [
        (
            "--status",
            Some("in-progress"),
            serde_json::json!({ "status": "in-progress" }),
        ),
        (
            "--title",
            Some("Renamed"),
            serde_json::json!({ "title": "Renamed" }),
        ),
        (
            "--tags",
            Some("core"),
            serde_json::json!({ "tags": ["core"] }),
        ),
        (
            "--model",
            Some("large"),
            serde_json::json!({ "model": "large" }),
        ),
        (
            "--commit",
            Some("abc1234"),
            serde_json::json!({ "commit": "abc1234" }),
        ),
        (
            "--clear-body",
            None,
            serde_json::json!({ "clear_body": true }),
        ),
    ] {
        let mut cli = vec![
            "phase",
            "update",
            "3",
            "--expected-estimate-snapshot",
            snapshot,
            "--difficulty",
            "easy",
            flag,
        ];
        cli.extend(value);
        cli.extend([
            "--no-edit",
            "--roadmap",
            "sample-roadmap",
            "--project",
            "fbm",
        ]);
        let mut op_input = serde_json::json!({
            "project": "fbm", "roadmap": "sample-roadmap", "stem": "3",
            "expected_estimate_snapshot": snapshot, "difficulty": "easy"
        });
        for (key, value) in input.as_object().unwrap() {
            op_input[key] = value.clone();
        }
        crate::harness::refusal_parity(&cli, "phase.update", op_input, &Opts::default());
    }
}

/// The roadmap worktree, with one commit past `main`.
fn worktree_with_commit(repo: &crate::harness::Repo) {
    repo.commit_in(
        &repo.worktree("roadmap-second-roadmap"),
        "beta.txt",
        "beta\n",
    );
}

const ROADMAP_WT: &str = "code__worktrees/roadmap-second-roadmap";

fn phase_args(extra: &[&str]) -> Vec<String> {
    let mut args = crate::harness::args(&["phase", "update", "2"]);
    args.extend(crate::harness::args(extra));
    args.extend(crate::harness::args(&[
        "--no-edit",
        "--roadmap",
        "second-roadmap",
        "--project",
        "fbm",
    ]));
    args
}

fn phase_input(extra: serde_json::Value) -> serde_json::Value {
    let mut input = serde_json::json!({
        "project": "fbm", "roadmap": "second-roadmap", "stem": "2"
    });
    for (k, v) in extra.as_object().unwrap() {
        input[k] = v.clone();
    }
    input
}

#[test]
fn phase_update_needs_review_stamps() {
    crate::harness::status_row(
        worktree_with_commit,
        ROADMAP_WT,
        &[],
        &[],
        |_| phase_args(&["--status", "needs-review"]),
        "phase.update",
        |_| phase_input(serde_json::json!({ "status": "needs-review" })),
    );
}

#[test]
fn phase_update_needs_review_on_default_branch_warns() {
    crate::harness::status_row(
        |_| {},
        ROADMAP_WT,
        &[],
        &[],
        |_| phase_args(&["--status", "needs-review"]),
        "phase.update",
        |_| phase_input(serde_json::json!({ "status": "needs-review" })),
    );
}

#[test]
fn phase_update_reviewed_gated() {
    crate::harness::status_refusal(
        worktree_with_commit,
        ROADMAP_WT,
        &[("RDM_GATES_REVIEWED", "true")],
        |_| phase_args(&["--status", "reviewed"]),
        "phase.update",
        |_| phase_input(serde_json::json!({ "status": "reviewed" })),
    );
}

#[test]
fn phase_update_reviewed_override() {
    crate::harness::status_row(
        worktree_with_commit,
        ROADMAP_WT,
        &[("RDM_GATES_REVIEWED", "true")],
        &[("gate.override", "reviewed by hand")],
        |_| {
            phase_args(&[
                "--status",
                "reviewed",
                "--override-gate",
                "reviewed by hand",
            ])
        },
        "phase.update",
        |_| phase_input(serde_json::json!({ "status": "reviewed" })),
    );
}

#[test]
fn phase_update_source_binding() {
    let wt = |repo: &crate::harness::Repo| {
        repo.worktree("roadmap-second-roadmap")
            .display()
            .to_string()
    };
    crate::harness::status_row(
        worktree_with_commit,
        ROADMAP_WT,
        &[],
        &[],
        |a| {
            phase_args(&[
                "--status",
                "needs-review",
                "--source",
                &wt(a),
                "--base",
                "main",
            ])
        },
        "phase.update",
        |b| {
            phase_input(serde_json::json!({
                "status": "needs-review", "source": wt(b), "base": "main"
            }))
        },
    );
}

#[test]
fn phase_update_start_commit() {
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
        |a| phase_args(&["--status", "in-progress", "--start-commit", &main(a)]),
        "phase.update",
        |b| {
            phase_input(serde_json::json!({
                "status": "in-progress", "start_commit": main(b)
            }))
        },
    );
}

write_rows! {
    promote_new_roadmap(staged): [
        "promote", "plain-task", "--roadmap-slug", "plain-roadmap", "--project", "fbm"
    ] => "roadmap.promote" {
        "project": "fbm", "task_slug": "plain-task", "roadmap_slug": "plain-roadmap"
    },
    promote_into_existing(staged): [
        "promote", "plain-task", "--into", "second-roadmap", "--body", "Folded in.", "--no-edit",
        "--project", "fbm"
    ] => "roadmap.promote" {
        "project": "fbm", "task_slug": "plain-task", "into": "second-roadmap",
        "body": "Folded in."
    },
}

refusal_rows! {
    promote_neither_target: ["promote", "plain-task", "--project", "fbm"]
        => "roadmap.promote" { "project": "fbm", "task_slug": "plain-task" },
    promote_both_targets: [
        "promote", "plain-task", "--roadmap-slug", "plain-roadmap", "--into", "second-roadmap",
        "--project", "fbm"
    ] => "roadmap.promote" {
        "project": "fbm", "task_slug": "plain-task", "roadmap_slug": "plain-roadmap",
        "into": "second-roadmap"
    },
    promote_new_roadmap_with_body: [
        "promote", "plain-task", "--roadmap-slug", "plain-roadmap", "--body", "Folded.",
        "--project", "fbm"
    ] => "roadmap.promote" {
        "project": "fbm", "task_slug": "plain-task", "roadmap_slug": "plain-roadmap",
        "body": "Folded."
    },
}
