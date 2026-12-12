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
}
