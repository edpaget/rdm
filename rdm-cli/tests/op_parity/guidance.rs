//! The guidance family (`rdm-ext-guidance`), over the one guidance document
//! the fixture's code repo holds.

use crate::fixture::meta;

read_rows! {
    guidance_list: ["guidance", "list", "--project", "fbm"]
        => "guidance.list" { "project": "fbm" },
    guidance_list_filtered: [
        "guidance", "list", "--stage", "review", "--reviewer", "tests", "--path", "src/lib.rs",
        "--project", "fbm"
    ] => "guidance.list" {
        "project": "fbm", "stage": "review", "reviewers": ["tests"], "paths": ["src/lib.rs"]
    },
    guidance_list_on: ["guidance", "list", "--on", "task/code-task", "--project", "fbm"]
        => "guidance.list" { "project": "fbm", "on": "task/code-task" },
    guidance_show: ["guidance", "show", "--project", "fbm"]
        => "guidance.show" { "project": "fbm" },
    guidance_show_range: [
        "guidance", "show", "--base", meta("code_sha"), "--head", meta("feature_sha"),
        "--project", "fbm"
    ] => "guidance.show" {
        "project": "fbm", "base": meta("code_sha"), "head": meta("feature_sha")
    },
    guidance_show_at: ["guidance", "show", "--at", meta("code_sha"), "--project", "fbm"]
        => "guidance.show" { "project": "fbm", "at": meta("code_sha") },
}

refusal_rows! {
    guidance_change_item: [
        "guidance", "list", "--on", "change/abc1234", "--project", "fbm"
    ] => "guidance.list" { "project": "fbm", "on": "change/abc1234" },
}
