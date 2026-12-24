//! The reviews family (`rdm-ext-reviews`).

use crate::fixture::{code, meta};
use crate::harness::Opts;

read_rows! {
    review_list: ["review", "list", "--project", "fbm"]
        => "review.list" { "project": "fbm" },
    review_list_on: ["review", "list", "--on", "roadmap/second-roadmap", "--project", "fbm"]
        => "review.list" { "project": "fbm", "on": "roadmap/second-roadmap" },
    review_list_state_verdict: [
        "review", "list", "--state", "submitted", "--verdict", "request-changes",
        "--project", "fbm"
    ] => "review.list" {
        "project": "fbm", "state": "submitted", "verdict": "request-changes"
    },
    review_list_author: ["review", "list", "--author", "fixture-author", "--project", "fbm"]
        => "review.list" { "project": "fbm", "author": "fixture-author" },
    review_list_mine: ["review", "list", "--mine", "--project", "fbm"]
        => "review.list" { "project": "fbm", "mine": true },
    review_list_open_comments: ["review", "list", "--open-comments", "--project", "fbm"]
        => "review.list" { "project": "fbm", "open_comments": true },
    review_requests: ["review", "requests", "--project", "fbm"]
        => "review.requests" { "project": "fbm" },
    review_show: ["review", "show", meta("review_rc"), "--project", "fbm"]
        => "review.show" { "project": "fbm", "review_id": meta("review_rc") },
    review_show_no_body: ["review", "show", meta("review_rc"), "--no-body", "--project", "fbm"]
        => "review.show" { "project": "fbm", "review_id": meta("review_rc"), "no_body": true },
    review_show_change: ["review", "show", meta("review_change"), "--project", "fbm"]
        => "review.show" { "project": "fbm", "review_id": meta("review_change") };
        Opts::default().cwd(code()),
    review_settled: [
        "review", "settled", "--on", "phase/second-roadmap/2", "--project", "fbm"
    ] => "review.settled" { "project": "fbm", "on": "phase/second-roadmap/2" },
    review_settled_no_body: [
        "review", "settled", "--on", "phase/second-roadmap/2", "--no-body", "--project", "fbm"
    ] => "review.settled" {
        "project": "fbm", "on": "phase/second-roadmap/2", "no_body": true
    },
    review_gating: [
        "review", "gating", "--on", "phase/second-roadmap/2", "--project", "fbm"
    ] => "review.gating" { "project": "fbm", "on": "phase/second-roadmap/2" },
    review_gating_no_body: [
        "review", "gating", "--on", "phase/second-roadmap/2", "--no-body", "--project", "fbm"
    ] => "review.gating" {
        "project": "fbm", "on": "phase/second-roadmap/2", "no_body": true
    },
    review_blocked: ["review", "blocked", "--project", "fbm"]
        => "review.blocked" { "project": "fbm" },
}

write_rows! {
    review_start_task(output): [
        "review", "start", "--on", "task/plain-task", "--body", "Looking.", "--no-edit",
        "--project", "fbm"
    ] => "review.start" { "project": "fbm", "on": "task/plain-task", "body": "Looking." },
    review_start_roadmap_with_author(output): [
        "review", "start", "--on", "roadmap/sample-roadmap", "--author", "someone",
        "--no-edit", "--project", "fbm"
    ] => "review.start" {
        "project": "fbm", "on": "roadmap/sample-roadmap", "author": "someone"
    },
    review_comment_quote(staged): [
        "review", "comment", meta("review_draft"), "--quote", "Third line", "--body", "Hm.",
        "--no-edit", "--project", "fbm"
    ] => "review.comment" {
        "project": "fbm", "review_id": meta("review_draft"), "quote": "Third line", "body": "Hm."
    },
    review_comment_quote_occurrence(staged): [
        "review", "comment", meta("review_draft"), "--quote", "mentions alpha", "--occurrence",
        "2", "--body", "The second.", "--no-edit", "--project", "fbm"
    ] => "review.comment" {
        "project": "fbm", "review_id": meta("review_draft"), "quote": "mentions alpha",
        "occurrence": 2, "body": "The second."
    },
    review_comment_near_line(staged): [
        "review", "comment", meta("review_draft"), "--quote", "mentions alpha", "--near-line",
        "1", "--body", "The first.", "--no-edit", "--project", "fbm"
    ] => "review.comment" {
        "project": "fbm", "review_id": meta("review_draft"), "quote": "mentions alpha",
        "near_line": 1, "body": "The first."
    },
    review_comment_line_range(staged): [
        "review", "comment", meta("review_draft"), "--line", "1-2", "--body", "Both.",
        "--no-edit", "--project", "fbm"
    ] => "review.comment" {
        "project": "fbm", "review_id": meta("review_draft"), "line": "1-2", "body": "Both."
    },
    review_comment_whole_document(staged): [
        "review", "comment", meta("review_draft"), "--body", "Overall fine.", "--no-edit",
        "--project", "fbm"
    ] => "review.comment" {
        "project": "fbm", "review_id": meta("review_draft"), "body": "Overall fine."
    },
    review_comment_anchor_state(staged): [
        "review", "comment", meta("review_draft"), "--anchor-state", "outside-hunk", "--body",
        "Out of range.", "--no-edit", "--project", "fbm"
    ] => "review.comment" {
        "project": "fbm", "review_id": meta("review_draft"), "anchor_state": "outside-hunk",
        "body": "Out of range."
    },
    review_comment_roadmap_phase_doc(staged): [
        "review", "comment", meta("review_roadmap_draft"), "--doc", "phase/2", "--body",
        "On beta.", "--no-edit", "--project", "fbm"
    ] => "review.comment" {
        "project": "fbm", "review_id": meta("review_roadmap_draft"), "doc": "phase/2",
        "body": "On beta."
    },
    review_comment_anchor_failure_whole_document(output): [
        "review", "comment", meta("review_draft"), "--quote", "not in the body",
        "--on-anchor-failure", "whole-document", "--body", "Kept anyway.", "--no-edit",
        "--project", "fbm"
    ] => "review.comment" {
        "project": "fbm", "review_id": meta("review_draft"), "quote": "not in the body",
        "on_anchor_failure": "whole-document", "body": "Kept anyway."
    },
    review_submit(staged): [
        "review", "submit", meta("review_roadmap_draft"), "--verdict", "approve", "--body",
        "Fine.", "--no-edit", "--project", "fbm"
    ] => "review.submit" {
        "project": "fbm", "review_id": meta("review_roadmap_draft"), "verdict": "approve",
        "body": "Fine."
    },
    review_submit_with_body(staged): [
        "review", "submit", meta("review_draft"), "--verdict", "comment", "--body",
        "A summary.", "--no-edit", "--project", "fbm"
    ] => "review.submit" {
        "project": "fbm", "review_id": meta("review_draft"), "verdict": "comment",
        "body": "A summary."
    },
    review_update_comment_status_reply(output): [
        "review", "update", meta("review_rc"), "--comment", "1", "--status", "addressed",
        "--reply", "Done.", "--project", "fbm"
    ] => "review.update" {
        "project": "fbm", "review_id": meta("review_rc"), "comment": 1, "status": "addressed",
        "reply": "Done."
    },
    review_update_state_addressed(output): [
        "review", "update", meta("review_change"), "--comment", "1", "--status", "wont-fix",
        "--reply", "Intended.", "--state", "addressed", "--project", "fbm"
    ] => "review.update" {
        "project": "fbm", "review_id": meta("review_change"), "comment": 1,
        "status": "wont-fix", "reply": "Intended.", "state": "addressed"
    },
    review_update_dismissed(output): [
        "review", "update", meta("review_rc"), "--state", "dismissed", "--project", "fbm"
    ] => "review.update" {
        "project": "fbm", "review_id": meta("review_rc"), "state": "dismissed"
    },
    review_delete_draft(staged): [
        "review", "delete", meta("review_draft"), "--project", "fbm"
    ] => "review.delete" { "project": "fbm", "review_id": meta("review_draft") },
    review_delete_force(staged): [
        "review", "delete", meta("review_rc"), "--force", "--project", "fbm"
    ] => "review.delete" { "project": "fbm", "review_id": meta("review_rc"), "force": true },
}

write_rows! {
    review_update_applied_commit_source(output): [
        "review", "update", meta("review_change"), "--comment", "1", "--status", "addressed",
        "--applied-commit", &meta("feature_sha")[..12], "--project", "fbm"
    ] => "review.update" {
        "project": "fbm", "review_id": meta("review_change"), "comment": 1,
        "status": "addressed", "applied_commit": &meta("feature_sha")[..12]
    }; Opts::default().cwd(code()),
    review_update_applied_commit_plan(output): [
        "review", "update", meta("review_rc"), "--comment", "2", "--status", "addressed",
        "--applied-commit", meta("seed"), "--project", "fbm"
    ] => "review.update" {
        "project": "fbm", "review_id": meta("review_rc"), "comment": 2,
        "status": "addressed", "applied_commit": meta("seed")
    },
}

refusal_rows! {
    review_update_applied_commit_unknown: [
        "review", "update", meta("review_rc"), "--comment", "2", "--status", "addressed",
        "--applied-commit", "0123456789abcdef", "--project", "fbm"
    ] => "review.update" {
        "project": "fbm", "review_id": meta("review_rc"), "comment": 2,
        "status": "addressed", "applied_commit": "0123456789abcdef"
    },
    review_update_status_without_comment: [
        "review", "update", meta("review_rc"), "--status", "addressed", "--project", "fbm"
    ] => "review.update" {
        "project": "fbm", "review_id": meta("review_rc"), "status": "addressed"
    },
    review_update_reply_without_comment: [
        "review", "update", meta("review_rc"), "--reply", "Done.", "--project", "fbm"
    ] => "review.update" { "project": "fbm", "review_id": meta("review_rc"), "reply": "Done." },
    review_update_applied_commit_without_comment: [
        "review", "update", meta("review_rc"), "--state", "dismissed", "--applied-commit",
        meta("seed"), "--project", "fbm"
    ] => "review.update" {
        "project": "fbm", "review_id": meta("review_rc"), "state": "dismissed",
        "applied_commit": meta("seed")
    },
    review_update_nothing: ["review", "update", meta("review_rc"), "--project", "fbm"]
        => "review.update" { "project": "fbm", "review_id": meta("review_rc") },
    review_update_comment_alone: [
        "review", "update", meta("review_rc"), "--comment", "1", "--project", "fbm"
    ] => "review.update" { "project": "fbm", "review_id": meta("review_rc"), "comment": 1 },
    review_list_mine_and_author: [
        "review", "list", "--mine", "--author", "someone", "--project", "fbm"
    ] => "review.list" { "project": "fbm", "mine": true, "author": "someone" },
    review_start_follows_and_base: [
        "review", "start", "--on", "change/HEAD", "--follows", meta("review_change"), "--base",
        "main", "--no-edit", "--project", "fbm"
    ] => "review.start" {
        "project": "fbm", "on": "change/HEAD", "follows": meta("review_change"), "base": "main"
    },
    review_start_base_on_item: [
        "review", "start", "--on", "task/plain-task", "--base", "main", "--no-edit",
        "--project", "fbm"
    ] => "review.start" { "project": "fbm", "on": "task/plain-task", "base": "main" },
    review_start_implements_on_item: [
        "review", "start", "--on", "task/plain-task", "--implements", "rdm:plan/beta-plan",
        "--no-edit", "--project", "fbm"
    ] => "review.start" {
        "project": "fbm", "on": "task/plain-task", "implements": "rdm:plan/beta-plan"
    },
    review_start_follows_on_item: [
        "review", "start", "--on", "task/plain-task", "--follows", meta("review_change"),
        "--no-edit", "--project", "fbm"
    ] => "review.start" {
        "project": "fbm", "on": "task/plain-task", "follows": meta("review_change")
    },
    review_start_rechecked_without_follows: [
        "review", "start", "--on", "change/HEAD", "--rechecked", "rdm:review/a#c1,rdm:review/a#c2",
        "--no-edit", "--project", "fbm"
    ] => "review.start" {
        "project": "fbm", "on": "change/HEAD",
        "rechecked": ["rdm:review/a#c1", "rdm:review/a#c2"]
    },
    review_comment_gating_on_item: [
        "review", "comment", meta("review_draft"), "--gating", "--body", "Hm.", "--no-edit",
        "--project", "fbm"
    ] => "review.comment" {
        "project": "fbm", "review_id": meta("review_draft"), "gating": true, "body": "Hm."
    },
    review_comment_occurrence_without_quote: [
        "review", "comment", meta("review_draft"), "--occurrence", "2", "--body", "Hm.",
        "--no-edit", "--project", "fbm"
    ] => "review.comment" {
        "project": "fbm", "review_id": meta("review_draft"), "occurrence": 2, "body": "Hm."
    },
    review_comment_near_line_without_quote: [
        "review", "comment", meta("review_draft"), "--near-line", "1", "--body", "Hm.",
        "--no-edit", "--project", "fbm"
    ] => "review.comment" {
        "project": "fbm", "review_id": meta("review_draft"), "near_line": 1, "body": "Hm."
    },
    review_comment_path_without_quote: [
        "review", "comment", meta("review_draft"), "--path", "a.txt", "--body", "Hm.",
        "--no-edit", "--project", "fbm"
    ] => "review.comment" {
        "project": "fbm", "review_id": meta("review_draft"), "path": "a.txt", "body": "Hm."
    },
    review_comment_near_line_and_occurrence: [
        "review", "comment", meta("review_draft"), "--quote", "mentions alpha", "--occurrence",
        "2", "--near-line", "1", "--body", "Hm.", "--no-edit", "--project", "fbm"
    ] => "review.comment" {
        "project": "fbm", "review_id": meta("review_draft"), "quote": "mentions alpha",
        "occurrence": 2, "near_line": 1, "body": "Hm."
    },
    review_comment_line_and_quote: [
        "review", "comment", meta("review_draft"), "--quote", "Third line", "--line", "1",
        "--body", "Hm.", "--no-edit", "--project", "fbm"
    ] => "review.comment" {
        "project": "fbm", "review_id": meta("review_draft"), "quote": "Third line",
        "line": "1", "body": "Hm."
    },
    review_comment_anchor_state_and_quote: [
        "review", "comment", meta("review_draft"), "--quote", "Third line", "--anchor-state",
        "outside-hunk", "--body", "Hm.", "--no-edit", "--project", "fbm"
    ] => "review.comment" {
        "project": "fbm", "review_id": meta("review_draft"), "quote": "Third line",
        "anchor_state": "outside-hunk", "body": "Hm."
    },
    review_comment_document_and_quote: [
        "review", "comment", meta("review_draft"), "--quote", "Third line", "--document",
        "task/plain-task", "--body", "Hm.", "--no-edit", "--project", "fbm"
    ] => "review.comment" {
        "project": "fbm", "review_id": meta("review_draft"), "quote": "Third line",
        "document": "task/plain-task", "body": "Hm."
    },
    review_comment_on_anchor_failure_without_anchor: [
        "review", "comment", meta("review_draft"), "--on-anchor-failure", "whole-document",
        "--body", "Hm.", "--no-edit", "--project", "fbm"
    ] => "review.comment" {
        "project": "fbm", "review_id": meta("review_draft"),
        "on_anchor_failure": "whole-document", "body": "Hm."
    },
    review_comment_blank_body: [
        "review", "comment", meta("review_draft"), "--body", "  ", "--no-edit", "--project", "fbm"
    ] => "review.comment" { "project": "fbm", "review_id": meta("review_draft"), "body": "  " },
}

mod workspace {
    //! The review commands that read the invoking checkout or the source
    //! repository, over copies with their own code repo and worktrees.

    use crate::harness::{Compare, Opts, Repo, args, env_read, env_write, status_refusal};
    use serde_json::{Value, json};

    const ROADMAP_WT: &str = "code__worktrees/roadmap-second-roadmap";
    const TASK_WT: &str = "code__worktrees/task-review-task";

    /// Phase 2 marked needs-review from the roadmap worktree (stamped with
    /// its branch), after one commit there.
    fn stamped(repo: &Repo) {
        repo.commit_in(
            &repo.worktree("roadmap-second-roadmap"),
            "beta.txt",
            "beta\n",
        );
        repo.ok(
            &args(&[
                "phase",
                "update",
                "2",
                "--status",
                "needs-review",
                "--no-edit",
                "--roadmap",
                "second-roadmap",
                "--project",
                "fbm",
            ]),
            &Opts::default().cwd(ROADMAP_WT),
        );
    }

    fn head_of(repo: &Repo, worktree: &str) -> String {
        repo.git(&repo.worktree(worktree), &["rev-parse", "HEAD"])
            .trim()
            .to_string()
    }

    /// The id of this copy's change review on `change/<head>`.
    fn change_review(repo: &Repo, head: &str) -> String {
        let reviews: Value = serde_json::from_str(&repo.cli_json(
            &args(&[
                "review",
                "list",
                "--on",
                &format!("change/{head}"),
                "--project",
                "fbm",
            ]),
            &Opts::default(),
        ))
        .unwrap();
        reviews[0]["id"]
            .as_str()
            .expect("a change review")
            .to_string()
    }

    #[test]
    fn review_pending_in_scope() {
        env_read(
            stamped,
            ROADMAP_WT,
            |_| args(&["review", "pending", "--project", "fbm"]),
            "review.pending",
            |_| json!({ "project": "fbm" }),
        );
    }

    #[test]
    fn review_pending_out_of_scope() {
        env_read(
            stamped,
            TASK_WT,
            |_| args(&["review", "pending", "--project", "fbm"]),
            "review.pending",
            |_| json!({ "project": "fbm" }),
        );
    }

    #[test]
    fn review_source_default_base() {
        env_read(
            stamped,
            ROADMAP_WT,
            |_| {
                args(&[
                    "review",
                    "source",
                    "--on",
                    "phase/second-roadmap/2",
                    "--project",
                    "fbm",
                ])
            },
            "review.source",
            |_| json!({ "project": "fbm", "on": "phase/second-roadmap/2" }),
        );
    }

    #[test]
    fn review_source_no_code() {
        env_read(
            |_| {},
            ROADMAP_WT,
            |_| {
                args(&[
                    "review",
                    "source",
                    "--on",
                    "phase/second-roadmap/2",
                    "--no-code",
                    "--project",
                    "fbm",
                ])
            },
            "review.source",
            |_| json!({ "project": "fbm", "on": "phase/second-roadmap/2", "no_code": true }),
        );
    }

    #[test]
    fn review_restamp() {
        env_write(
            |repo| {
                stamped(repo);
                repo.commit_in(
                    &repo.worktree("roadmap-second-roadmap"),
                    "more.txt",
                    "more\n",
                );
            },
            ROADMAP_WT,
            |_| args(&["review", "restamp", "--project", "fbm"]),
            "review.restamp",
            |_| json!({ "project": "fbm" }),
            Compare::output(),
        );
    }

    fn task_commit(repo: &Repo) {
        repo.commit_in(&repo.worktree("task-review-task"), "task.txt", "task\n");
    }

    #[test]
    fn review_start_change_head() {
        env_write(
            task_commit,
            TASK_WT,
            |a| {
                args(&[
                    "review",
                    "start",
                    "--on",
                    &format!("change/{}", head_of(a, "task-review-task")),
                    "--implements",
                    "rdm:plan/beta-plan",
                    "--no-edit",
                    "--project",
                    "fbm",
                ])
            },
            "review.start",
            |b| {
                json!({
                    "project": "fbm",
                    "on": format!("change/{}", head_of(b, "task-review-task")),
                    "implements": "rdm:plan/beta-plan"
                })
            },
            Compare::output(),
        );
    }

    /// `<copy>/code__worktrees/manual-beta`: a worktree of the code repo
    /// made with plain git (no rdm marker) on phase 2's branch-convention
    /// name, with one commit.
    const MANUAL_WT: &str = "code__worktrees/manual-beta";

    fn manual_branch(repo: &Repo) {
        let path = repo.worktree("manual-beta");
        repo.git(
            &repo.code(),
            &[
                "worktree",
                "add",
                "--quiet",
                "-b",
                "phase/second-roadmap/phase-2-beta",
                path.to_str().expect("a utf-8 path"),
                "main",
            ],
        );
        repo.commit_in(&path, "manual.txt", "manual\n");
    }

    /// With no `implements`, the plan is inferred from the checkout's item:
    /// here read from its branch name, as the checkout carries no marker.
    #[test]
    fn review_start_change_infers_implements_from_branch() {
        env_write(
            manual_branch,
            MANUAL_WT,
            |a| {
                args(&[
                    "review",
                    "start",
                    "--on",
                    &format!("change/{}", head_of(a, "manual-beta")),
                    "--no-edit",
                    "--project",
                    "fbm",
                ])
            },
            "review.start",
            |b| {
                json!({
                    "project": "fbm",
                    "on": format!("change/{}", head_of(b, "manual-beta")),
                })
            },
            Compare::output(),
        );
    }

    /// Inferring from registered worktree `worktree`, prepared by `setup`,
    /// whose item has no single plan: both sides refuse.
    fn inference_refusal(worktree: &str, setup: fn(&Repo)) {
        status_refusal(
            setup,
            &format!("code__worktrees/{worktree}"),
            &[],
            |a| {
                args(&[
                    "review",
                    "start",
                    "--on",
                    &format!("change/{}", head_of(a, worktree)),
                    "--no-edit",
                    "--project",
                    "fbm",
                ])
            },
            "review.start",
            |b| {
                json!({
                    "project": "fbm",
                    "on": format!("change/{}", head_of(b, worktree)),
                })
            },
        );
    }

    /// A task worktree whose task has no approved plan.
    #[test]
    fn review_start_change_infers_no_approved_plan() {
        inference_refusal("task-review-task", task_commit);
    }

    /// A whole roadmap's worktree, which has no single plan.
    #[test]
    fn review_start_change_infers_whole_roadmap() {
        inference_refusal("roadmap-second-roadmap", |repo| {
            repo.commit_in(
                &repo.worktree("roadmap-second-roadmap"),
                "beta.txt",
                "beta\n",
            );
        });
    }

    /// A submitted change review of the first commit, then a second commit
    /// to follow it up with.
    fn followed(repo: &Repo) {
        task_commit(repo);
        let head = head_of(repo, "task-review-task");
        let opts = Opts::default().cwd(TASK_WT);
        repo.ok(
            &args(&[
                "review",
                "start",
                "--on",
                &format!("change/{head}"),
                "--implements",
                "rdm:plan/beta-plan",
                "--no-edit",
                "--project",
                "fbm",
            ]),
            &opts,
        );
        let id = change_review(repo, &head);
        repo.ok(
            &args(&[
                "review",
                "submit",
                &id,
                "--verdict",
                "request-changes",
                "--body",
                "Again.",
                "--no-edit",
                "--project",
                "fbm",
            ]),
            &opts,
        );
        repo.commit_in(&repo.worktree("task-review-task"), "fix.txt", "fix\n");
    }

    fn first_head(repo: &Repo) -> String {
        repo.git(&repo.worktree("task-review-task"), &["rev-parse", "HEAD~1"])
            .trim()
            .to_string()
    }

    #[test]
    fn review_start_change_follows() {
        env_write(
            followed,
            TASK_WT,
            |a| {
                let id = change_review(a, &first_head(a));
                args(&[
                    "review",
                    "start",
                    "--on",
                    &format!("change/{}", head_of(a, "task-review-task")),
                    "--follows",
                    &id,
                    "--no-edit",
                    "--project",
                    "fbm",
                ])
            },
            "review.start",
            |b| {
                json!({
                    "project": "fbm",
                    "on": format!("change/{}", head_of(b, "task-review-task")),
                    "follows": change_review(b, &first_head(b))
                })
            },
            Compare::output(),
        );
    }

    /// A draft change review of a commit adding `task.txt`.
    fn drafted(repo: &Repo) {
        task_commit(repo);
        repo.ok(
            &args(&[
                "review",
                "start",
                "--on",
                &format!("change/{}", head_of(repo, "task-review-task")),
                "--implements",
                "rdm:plan/beta-plan",
                "--no-edit",
                "--project",
                "fbm",
            ]),
            &Opts::default().cwd(TASK_WT),
        );
    }

    #[test]
    fn review_comment_change_path() {
        env_write(
            drafted,
            TASK_WT,
            |a| {
                let id = change_review(a, &head_of(a, "task-review-task"));
                args(&[
                    "review",
                    "comment",
                    &id,
                    "--quote",
                    "task",
                    "--path",
                    "task.txt",
                    "--body",
                    "Why this file?",
                    "--no-edit",
                    "--project",
                    "fbm",
                ])
            },
            "review.comment",
            |b| {
                json!({
                    "project": "fbm",
                    "review_id": change_review(b, &head_of(b, "task-review-task")),
                    "quote": "task", "path": "task.txt", "body": "Why this file?"
                })
            },
            Compare::staged(),
        );
    }
}
