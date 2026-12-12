//! The search family (`rdm-ext-search`).

read_rows! {
    search_query: ["search", "phase", "--project", "fbm"]
        => "search.query" { "query": "phase", "project": "fbm" },
    search_types_status: [
        "search", "task", "--type", "task,phase", "--status", "done", "--project", "fbm"
    ] => "search.query" {
        "query": "task", "type": ["task", "phase"], "status": "done", "project": "fbm"
    },
    search_tags: ["search", "", "--tag", "core", "--tag", "ui", "--project", "fbm"]
        => "search.query" { "query": "", "tag": ["core", "ui"], "project": "fbm" },
    search_limit_min_score: [
        "search", "roadmap", "--limit", "2", "--min-score-ratio", "0", "--project", "fbm"
    ] => "search.query" {
        "query": "roadmap", "limit": 2, "min_score_ratio": 0.0, "project": "fbm"
    },
    search_all_projects: ["search", "fixture"]
        => "search.query" { "query": "fixture" },
    backlog_report: ["backlog", "report", "--project", "fbm"]
        => "backlog.report" { "project": "fbm" },
    backlog_report_tag_older_than: [
        "backlog", "report", "--tag", "core", "--older-than", "0", "--project", "fbm"
    ] => "backlog.report" { "project": "fbm", "tag": "core", "older_than": 0 },
    tag_list: ["tag", "list", "--project", "fbm"]
        => "tag.list" { "project": "fbm" },
}
