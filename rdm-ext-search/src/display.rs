//! The search operations' views: what `rdm search`, `rdm tag list` and
//! `rdm backlog report` print with `--format human` and `--format
//! markdown`, through the shared rendering framework, and the snippet
//! truncation a search hit and its view share.

/// Truncates `s` to at most `max_len` bytes, appending `...` when truncated.
///
/// The input is trimmed first. Truncation respects UTF-8 char boundaries: the
/// cut point is moved back to the nearest boundary at or before `max_len`.
///
/// A search hit's snippet and its view's table cell both go through it, so
/// the two read alike.
///
/// # Examples
///
/// ```
/// use rdm_ext_search::display::truncate_snippet;
///
/// assert_eq!(truncate_snippet("  short  ", 40), "short");
/// assert_eq!(truncate_snippet("abcdefghij", 5), "abcde...");
/// ```
#[must_use]
pub fn truncate_snippet(s: &str, max_len: usize) -> String {
    let trimmed = s.trim();
    if trimmed.len() <= max_len {
        return trimmed.to_string();
    }
    let mut end = max_len;
    while end > 0 && !trimmed.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}...", &trimmed[..end])
}

/// Each search operation's output in the shared rendering vocabulary
/// ([`rdm_host::view`]), decoded from the JSON the operation returns.
pub mod view {
    use super::truncate_snippet;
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
mod truncate_tests {
    use super::*;

    #[test]
    fn truncate_snippet_short_is_unchanged() {
        assert_eq!(truncate_snippet("hello", 40), "hello");
    }

    #[test]
    fn truncate_snippet_trims_first() {
        assert_eq!(truncate_snippet("  hi  ", 40), "hi");
    }

    #[test]
    fn truncate_snippet_appends_ellipsis() {
        assert_eq!(truncate_snippet("abcdefghij", 5), "abcde...");
    }

    #[test]
    fn truncate_snippet_respects_char_boundary() {
        // "é" is two bytes; cutting near it must not split the codepoint.
        let s = "abcdé fghij";
        let out = truncate_snippet(s, 5);
        assert!(out.ends_with("..."));
    }
}
