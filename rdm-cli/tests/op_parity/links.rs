//! The links family (`rdm-ext-links`).

use crate::fixture::meta;
use crate::harness::Opts;

read_rows! {
    link_check_project: ["link", "check", "--project", "fbm"]
        => "link.check" { "project": "fbm" }; Opts::default().cli_may_fail(),
    link_check_on: ["link", "check", "--on", "task/reviewed-task", "--project", "fbm"]
        => "link.check" { "project": "fbm", "on": "task/reviewed-task" };
        Opts::default().cli_may_fail(),
    link_check_outside_checkout: ["link", "check", "--on", "task/code-task", "--project", "fbm"]
        => "link.check" { "project": "fbm", "on": "task/code-task" };
        Opts::default().cli_may_fail(),
    link_check_code_links: ["link", "check", "--on", "task/code-task", "--project", "fbm"]
        => "link.check" { "project": "fbm", "on": "task/code-task" };
        Opts::default().cwd(crate::fixture::code()).cli_may_fail(),
    link_check_in_another_checkout: [
        "link", "check", "--on", "task/code-task", "--project", "fbm"
    ] => "link.check" { "project": "fbm", "on": "task/code-task" };
        Opts::default().cwd("plan").cli_may_fail(),
    link_list: ["link", "list", "--on", "task/code-task", "--project", "fbm"]
        => "link.list" { "project": "fbm", "on": "task/code-task" },
    link_resolve: ["link", "resolve", "rdm:roadmap/second-roadmap", "--project", "fbm"]
        => "link.resolve" { "project": "fbm", "uri": "rdm:roadmap/second-roadmap" },
    link_resolve_missing_item: ["link", "resolve", "rdm:task/no-such-task", "--project", "fbm"]
        => "link.resolve" { "project": "fbm", "uri": "rdm:task/no-such-task" },
    link_resolve_review: [
        "link", "resolve", format!("rdm:review/{}", meta("review_rc")), "--project", "fbm"
    ] => "link.resolve" {
        "project": "fbm", "uri": format!("rdm:review/{}", meta("review_rc"))
    },
    link_resolve_review_comment: [
        "link", "resolve", format!("rdm:review/{}#c1", meta("review_rc")), "--project", "fbm"
    ] => "link.resolve" {
        "project": "fbm", "uri": format!("rdm:review/{}#c1", meta("review_rc"))
    },
    link_resolve_change_review_comment: [
        "link", "resolve", format!("rdm:review/{}#c1", meta("review_change")), "--project", "fbm"
    ] => "link.resolve" {
        "project": "fbm", "uri": format!("rdm:review/{}#c1", meta("review_change"))
    }; Opts::default().cwd(crate::fixture::code()),
    backlinks_item: ["backlinks", "task/fixture-task-open", "--project", "fbm"]
        => "link.backlinks" { "project": "fbm", "reference": "task/fixture-task-open" },
    backlinks_commit: [
        "backlinks", format!("rdm:src@{}", meta("code_sha")), "--project", "fbm"
    ] => "link.backlinks" {
        "project": "fbm", "reference": format!("rdm:src@{}", meta("code_sha"))
    }; Opts::default().cwd(crate::fixture::code()),
    backlinks_path: ["backlinks", "rdm:src/src/lib.rs", "--project", "fbm"]
        => "link.backlinks" { "project": "fbm", "reference": "rdm:src/src/lib.rs" },
    backlinks_change_head: [
        "backlinks", format!("rdm:src@{}", meta("feature_sha")), "--project", "fbm"
    ] => "link.backlinks" {
        "project": "fbm", "reference": format!("rdm:src@{}", meta("feature_sha"))
    }; Opts::default().cwd(crate::fixture::code()),
}

write_rows! {
    migrate_links(output): ["migrate", "links"] => "migrate.links" {},
    migrate_links_dry_run(output_unstaged): ["migrate", "links", "--dry-run"]
        => "migrate.links" { "dry_run": true },
}
