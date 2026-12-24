//! The citations family (`rdm-ext-citations`), over the document and the
//! source file citing it that the fixture's code repo holds.

use crate::fixture::meta;

read_rows! {
    citation_to: ["citation", "to", "docs/answer.md#the-answer", "--project", "fbm"]
        => "citation.to" { "project": "fbm", "target": "docs/answer.md#the-answer" },
    citation_from: ["citation", "from", "src/answer.rs", "--project", "fbm"]
        => "citation.from" { "project": "fbm", "path": "src/answer.rs" },
    citation_list: ["citation", "list", "--project", "fbm"]
        => "citation.list" { "project": "fbm" },
    citation_list_at: ["citation", "list", "--at", meta("code_sha"), "--project", "fbm"]
        => "citation.list" { "project": "fbm", "at": meta("code_sha") },
    tour: ["tour", "--project", "fbm"] => "tour.show" { "project": "fbm" },
    tour_range: [
        "tour", "--base", meta("code_sha"), "--head", meta("feature_sha"), "--project", "fbm"
    ] => "tour.show" {
        "project": "fbm", "base": meta("code_sha"), "head": meta("feature_sha")
    },
}

refusal_rows! {
    citation_to_no_document: ["citation", "to", "src/answer.rs", "--project", "fbm"]
        => "citation.to" { "project": "fbm", "target": "src/answer.rs" },
    tour_unknown_revision: ["tour", "--base", "nowhere", "--project", "fbm"]
        => "tour.show" { "project": "fbm", "base": "nowhere" },
}
