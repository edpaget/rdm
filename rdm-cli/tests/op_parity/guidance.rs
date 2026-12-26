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
    guidance_units: ["guidance", "units", "--project", "fbm"]
        => "guidance.units" { "project": "fbm" },
    guidance_units_filtered: [
        "guidance", "units", "--rule", "TDD-1", "--top", "1", "--depth", "2", "--days", "30",
        "--max-lines", "40", "--spread", "--at", meta("code_sha"), "--project", "fbm"
    ] => "guidance.units" {
        "project": "fbm", "rules": ["TDD-1"], "top": 1, "depth": 2, "days": 30,
        "max_lines": 40, "spread": true, "at": meta("code_sha")
    },
}

refusal_rows! {
    guidance_change_item: [
        "guidance", "list", "--on", "change/abc1234", "--project", "fbm"
    ] => "guidance.list" { "project": "fbm", "on": "change/abc1234" },
    guidance_unknown_rule: ["guidance", "units", "--rule", "TDD-9", "--project", "fbm"]
        => "guidance.units" { "project": "fbm", "rules": ["TDD-9"] },
}
