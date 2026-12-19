//! Terminal and Markdown rendering of search results: what `rdm search`
//! prints with `--format human` and `--format markdown`.

use rdm_core::ast;
use rdm_core::display::{RenderFlavor, first_col_right, header_cells, truncate_snippet};

use crate::search::SearchResult;

/// Builds a search results document.
///
/// The terminal flavor renders an empty document for no results (the CLI prints
/// nothing); the Markdown flavor renders a `No results found.` line.
fn build_search_results(results: &[SearchResult], flavor: RenderFlavor) -> ast::Document {
    let mut d = ast::Document::new();
    if results.is_empty() {
        if flavor == RenderFlavor::Markdown {
            d.paragraph("No results found.");
        }
        return d;
    }
    if flavor == RenderFlavor::Markdown {
        d.heading(2, "Search Results");
        d.push(ast::Block::BlankLine);
    }
    let rows = results
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let snippet = truncate_snippet(&r.snippet, 40);
            vec![
                vec![ast::Inline::Text((i + 1).to_string())],
                vec![ast::Inline::Text(r.kind.clone())],
                vec![ast::Inline::Text(r.title.clone())],
                vec![ast::Inline::Text(r.identifier.clone())],
                vec![ast::Inline::Text(snippet)],
            ]
        })
        .collect();
    d.push(ast::Block::Table {
        headers: header_cells(&["#", "Type", "Title", "Identifier", "Snippet"]),
        rows,
        aligns: first_col_right(flavor),
    });
    d
}

/// Formats search results as a ranked text table.
#[must_use]
pub fn format_search_results(results: &[SearchResult]) -> String {
    build_search_results(results, RenderFlavor::Terminal).to_string()
}

/// Formats search results as a Markdown table.
#[must_use]
pub fn format_search_results_md(results: &[SearchResult]) -> String {
    build_search_results(results, RenderFlavor::Markdown).to_string()
}

/// Each search operation's output in the shared rendering vocabulary
/// ([`rdm_host::view`]), decoded from the JSON the operation returns.
pub mod view {
    use rdm_core::display::truncate_snippet;
    use rdm_host::View;
    use serde::Deserialize;
    use serde_json::Value;

    /// One hit of `search.query`, as far as its view reads it.
    #[derive(Deserialize)]
    struct Hit {
        kind: String,
        title: String,
        #[serde(default)]
        identifier: String,
        #[serde(default)]
        snippet: String,
    }

    /// One tag of `tag.list`.
    #[derive(Deserialize)]
    struct Tag {
        tag: String,
        count: u64,
        #[serde(default)]
        roadmaps: u64,
        #[serde(default)]
        tasks: u64,
    }

    /// What `backlog.report` returns.
    #[derive(Deserialize)]
    struct Report {
        #[serde(default)]
        stale_tasks: Vec<StaleTask>,
        #[serde(default)]
        duplicate_clusters: Vec<DuplicateCluster>,
        #[serde(default)]
        tag_clusters: Vec<TagCluster>,
        #[serde(default)]
        archivable_roadmaps: Vec<ArchivableRoadmap>,
    }

    #[derive(Deserialize)]
    struct StaleTask {
        slug: String,
        title: String,
        status: String,
        age_days: i64,
        created: String,
    }

    /// A task named in a cluster.
    #[derive(Deserialize)]
    struct Member {
        slug: String,
        title: String,
    }

    #[derive(Deserialize)]
    struct DuplicateCluster {
        members: Vec<Member>,
    }

    #[derive(Deserialize)]
    struct TagCluster {
        tag: String,
        tasks: Vec<Member>,
    }

    #[derive(Deserialize)]
    struct ArchivableRoadmap {
        roadmap: String,
        title: String,
        phase_count: u64,
    }

    fn decode<T: for<'de> Deserialize<'de>>(output: &Value) -> Result<T, serde_json::Error> {
        serde_json::from_value(output.clone())
    }

    fn columns(names: &[&str]) -> Vec<String> {
        names.iter().map(ToString::to_string).collect()
    }

    /// `search.query`: one row per hit, best first — its rank, kind, title,
    /// identifier and the start of the matching text, on one line — or that
    /// nothing matched.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` is not a list of search hits.
    pub fn search(output: &Value) -> Result<View, serde_json::Error> {
        let hits: Vec<Hit> = decode(output)?;
        let rows = hits
            .iter()
            .enumerate()
            .map(|(index, hit)| {
                vec![
                    (index + 1).to_string(),
                    hit.kind.clone(),
                    hit.title.clone(),
                    hit.identifier.clone(),
                    truncate_snippet(
                        &hit.snippet.split_whitespace().collect::<Vec<_>>().join(" "),
                        40,
                    ),
                ]
            })
            .collect();
        Ok(View::new().table(
            columns(&["#", "Type", "Title", "Identifier", "Snippet"]),
            rows,
            Some("No results found.".to_string()),
        ))
    }

    /// `tag.list`: one row per tag in use, most-used first, with how many
    /// roadmaps and tasks carry it — or that no tag is in use.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` is not a list of tag counts.
    pub fn tags(output: &Value) -> Result<View, serde_json::Error> {
        let tags: Vec<Tag> = decode(output)?;
        let rows = tags
            .iter()
            .map(|tag| {
                vec![
                    tag.tag.clone(),
                    tag.count.to_string(),
                    tag.roadmaps.to_string(),
                    tag.tasks.to_string(),
                ]
            })
            .collect();
        Ok(View::new().table(
            columns(&["Tag", "Count", "Roadmaps", "Tasks"]),
            rows,
            Some("No tags in use.".to_string()),
        ))
    }

    /// `view` with a level-2 heading and `items` under it, or `empty` when
    /// there are none.
    fn section(view: View, heading: &str, items: Vec<String>, empty: &str) -> View {
        let view = view.heading(2, heading);
        if items.is_empty() {
            view.paragraph(empty)
        } else {
            view.list(items)
        }
    }

    /// `task (title)` for each of `members`, comma-separated.
    fn members(members: &[Member]) -> String {
        members
            .iter()
            .map(|member| format!("{} ({})", member.slug, member.title))
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// `backlog.report`: a section each for stale tasks, likely-duplicate
    /// clusters, tag clusters and archivable roadmaps, each a list or the
    /// sentence saying it has none.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` is not a backlog report.
    pub fn backlog(output: &Value) -> Result<View, serde_json::Error> {
        let report: Report = decode(output)?;
        let mut view = section(
            View::new(),
            "Stale tasks",
            report
                .stale_tasks
                .iter()
                .map(|t| {
                    format!(
                        "{} — {} ({}, {} days old, created {})",
                        t.slug, t.title, t.status, t.age_days, t.created
                    )
                })
                .collect(),
            "No stale tasks.",
        );
        view = section(
            view,
            "Duplicate clusters",
            report
                .duplicate_clusters
                .iter()
                .map(|cluster| members(&cluster.members))
                .collect(),
            "No duplicate clusters.",
        );
        view = section(
            view,
            "Tag clusters",
            report
                .tag_clusters
                .iter()
                .map(|cluster| format!("{}: {}", cluster.tag, members(&cluster.tasks)))
                .collect(),
            "No tag clusters.",
        );
        Ok(section(
            view,
            "Archivable roadmaps",
            report
                .archivable_roadmaps
                .iter()
                .map(|r| format!("{} — {} ({} phases)", r.roadmap, r.title, r.phase_count))
                .collect(),
            "No archivable roadmaps.",
        ))
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use rdm_host::NoSpell;
        use serde_json::json;

        #[test]
        fn search_hits_are_ranked_rows_and_none_says_so() {
            let long = "x".repeat(60);
            let text = search(&json!([
                { "kind": "task", "identifier": "fix-bug", "project": "p", "title": "Fix Bug",
                  "snippet": "Fix the login bug", "score": 100 },
                { "kind": "roadmap", "identifier": "alpha", "project": "p", "title": "Alpha",
                  "snippet": long, "score": 50 },
            ]))
            .unwrap()
            .text(&NoSpell);
            let lines: Vec<&str> = text.lines().collect();
            assert!(lines[0].starts_with("#  Type"), "{text}");
            assert!(lines[1].starts_with("1  task"), "{text}");
            assert!(lines[1].contains("fix-bug"), "{text}");
            assert!(lines[2].starts_with("2  roadmap"), "{text}");
            assert!(
                lines[2].ends_with(&format!("{}...", "x".repeat(40))),
                "{text}"
            );
            let multiline = search(&json!([
                { "kind": "review", "identifier": "r1", "title": "R", "snippet": "One.\n\n\nTwo." }
            ]))
            .unwrap()
            .text(&NoSpell);
            assert!(multiline.ends_with("One. Two.\n"), "{multiline}");
            let markdown = search(&json!([])).unwrap().markdown(&NoSpell);
            assert_eq!(markdown, "No results found.\n");
        }

        #[test]
        fn tags_are_counted_rows_and_none_says_so() {
            let text = tags(&json!([
                { "tag": "web-ui", "count": 5, "roadmaps": 1, "tasks": 4 },
                { "tag": "cli", "count": 3, "roadmaps": 0, "tasks": 3 },
            ]))
            .unwrap()
            .text(&NoSpell);
            assert_eq!(
                text,
                "Tag     Count  Roadmaps  Tasks\nweb-ui  5      1         4\ncli     3      0         3\n"
            );
            assert_eq!(
                tags(&json!([])).unwrap().text(&NoSpell),
                "No tags in use.\n"
            );
        }

        #[test]
        fn a_backlog_report_has_four_sections_each_listed_or_empty() {
            let text = backlog(&json!({
                "stale_tasks": [{ "slug": "old", "title": "Old", "status": "open",
                                  "created": "2026-01-01", "age_days": 90 }],
                "duplicate_clusters": [{ "members": [
                    { "slug": "a", "title": "A" }, { "slug": "b", "title": "B" }
                ] }],
                "tag_clusters": [],
                "archivable_roadmaps": [{ "roadmap": "done", "title": "Done", "phase_count": 2 }],
            }))
            .unwrap()
            .text(&NoSpell);
            assert_eq!(
                text,
                "## Stale tasks\n\nold — Old (open, 90 days old, created 2026-01-01)\n\n\
                 ## Duplicate clusters\n\na (A), b (B)\n\n\
                 ## Tag clusters\n\nNo tag clusters.\n\n\
                 ## Archivable roadmaps\n\ndone — Done (2 phases)\n"
            );
            let markdown = backlog(&json!({
                "stale_tasks": [], "duplicate_clusters": [], "tag_clusters": [
                    { "tag": "ui", "tasks": [{ "slug": "a", "title": "A" }] }
                ], "archivable_roadmaps": []
            }))
            .unwrap()
            .markdown(&NoSpell);
            assert!(markdown.contains("No stale tasks."), "{markdown}");
            assert!(markdown.contains("- ui: a (A)"), "{markdown}");
            assert!(markdown.contains("No archivable roadmaps."), "{markdown}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_results_md_with_results() {
        let results = vec![SearchResult {
            kind: "task".to_string(),
            identifier: "fix-bug".to_string(),
            project: "acme".to_string(),
            title: "Fix Bug".to_string(),
            snippet: "Fix the login bug".to_string(),
            score: 100,
            tags: None,
            status: None,
            item: None,
        }];
        let output = format_search_results_md(&results);
        assert!(output.contains("## Search Results"));
        assert!(output.contains("|---:"));
        assert!(output.contains("| 1 |"));
        assert!(output.contains("Fix Bug"));
        assert!(output.contains("fix-bug"));
    }

    #[test]
    fn search_results_md_empty() {
        let output = format_search_results_md(&[]);
        assert_eq!(output, "No results found.\n");
    }
}
