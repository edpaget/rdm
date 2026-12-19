#[cfg(any(feature = "ext-roadmaps", feature = "ext-runs"))]
use rdm_core::document::Document;
#[cfg(feature = "ext-roadmaps")]
use rdm_ext_roadmaps::display::RoadmapWithPhases;
#[cfg(feature = "ext-runs")]
use rdm_ext_runs::model::Run;
#[cfg(feature = "ext-search")]
use rdm_ext_search::search::SearchResult;
use tabled::builder::Builder;
use tabled::settings::peaker::Priority;
use tabled::settings::{Style, Width};

fn terminal_width() -> usize {
    terminal_size::terminal_size()
        .map(|(w, _)| w.0 as usize)
        .unwrap_or(120)
}

/// Renders roadmaps as a table.
///
/// A trailing `Tags` column is appended after `Priority` only when at least
/// one listed roadmap carries a non-empty tag list; untagged rows render an
/// empty cell.
#[cfg(feature = "ext-roadmaps")]
pub fn format_roadmap_table(entries: &[RoadmapWithPhases]) -> String {
    if entries.is_empty() {
        return "No roadmaps found.\n".to_string();
    }
    let show_tags = entries
        .iter()
        .any(|(doc, _)| has_tags(&doc.frontmatter.tags));
    let rows = entries
        .iter()
        .map(|(doc, phases)| {
            let total = phases.len();
            let done = phases
                .iter()
                .filter(|(_, p)| p.frontmatter.status.is_terminal())
                .count();
            let mut row = vec![
                doc.frontmatter.roadmap.clone(),
                doc.frontmatter.title.clone(),
                format!("{done}/{total} phases done"),
                doc.frontmatter
                    .priority
                    .map(|p| p.to_string())
                    .unwrap_or_default(),
            ];
            if show_tags {
                row.push(join_tags(doc.frontmatter.tags.as_deref()));
            }
            row
        })
        .collect();
    let mut headers = vec!["Slug", "Title", "Progress", "Priority"];
    if show_tags {
        headers.push("Tags");
    }
    build_table_dyn(headers, rows)
}

/// Renders runs as a table; an `open` run's status reads `open (incomplete)`.
#[cfg(feature = "ext-runs")]
pub fn format_run_table(runs: &[(String, Document<Run>)]) -> String {
    if runs.is_empty() {
        return "No runs found.\n".to_string();
    }
    let rows = runs
        .iter()
        .map(|(id, doc)| {
            let fm = &doc.frontmatter;
            vec![
                id.clone(),
                fm.driver.to_string(),
                fm.target.label(),
                rdm_ext_runs::display::status_label(fm),
                fm.started
                    .to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
                fm.units.len().to_string(),
            ]
        })
        .collect();
    build_table_dyn(
        vec!["ID", "Driver", "Target", "Status", "Started", "Units"],
        rows,
    )
}

#[cfg(feature = "ext-search")]
pub fn format_search_table(results: &[SearchResult]) -> String {
    if results.is_empty() {
        return "No results found.\n".to_string();
    }
    let rows = results
        .iter()
        .enumerate()
        .map(|(i, r)| {
            [
                (i + 1).to_string(),
                capitalized(&r.kind),
                r.title.clone(),
                r.identifier.clone(),
                r.snippet.clone(),
            ]
        })
        .collect();
    build_table(["#", "Type", "Title", "Identifier", "Snippet"], rows)
}

/// A kind name with its first character uppercased, as the search table's
/// Type column shows it (`task` is `Task`).
#[cfg(feature = "ext-search")]
fn capitalized(kind: &str) -> String {
    let mut chars = kind.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// Returns whether `tags` holds at least one tag — the gate for emitting a
/// conditional trailing `Tags` column.
#[cfg(feature = "ext-roadmaps")]
fn has_tags(tags: &Option<Vec<String>>) -> bool {
    tags.as_ref().is_some_and(|t| !t.is_empty())
}

/// Renders a tag list as a comma-space joined cell (`bug, ui`); absent or
/// empty tags render as the empty string.
#[cfg(feature = "ext-roadmaps")]
fn join_tags(tags: Option<&[String]>) -> String {
    tags.map(|t| t.join(", ")).unwrap_or_default()
}

#[cfg(any(
    feature = "ext-roadmaps",
    feature = "ext-search",
    feature = "ext-worktrees"
))]
pub fn build_table<const N: usize>(headers: [&str; N], rows: Vec<[String; N]>) -> String {
    build_table_dyn(headers.to_vec(), rows.into_iter().map(Vec::from).collect())
}

/// Builds a table with a column count only known at runtime.
///
/// Same styling and truncation policy as [`build_table`]; used by the views
/// that append a conditional trailing `Tags` column, which cannot be expressed
/// with the const-generic column count.
pub fn build_table_dyn(headers: Vec<&str>, rows: Vec<Vec<String>>) -> String {
    let mut builder = Builder::default();
    builder.push_record(headers);
    for row in rows {
        builder.push_record(row);
    }
    let mut table = builder.build();
    table
        .with(Style::rounded())
        .with(Width::truncate(terminal_width()).priority(Priority::max(false)));
    format!("{table}\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roadmap_entry(slug: &str, tags: Option<Vec<String>>) -> RoadmapWithPhases {
        use rdm_ext_roadmaps::model::Roadmap;
        let doc = Document {
            frontmatter: Roadmap {
                project: "fbm".to_string(),
                roadmap: slug.to_string(),
                title: slug.to_string(),
                phases: Vec::new(),
                dependencies: None,
                priority: None,
                tags,
            },
            body: String::new(),
            unknown: rdm_core::document::UnknownKeys::default(),
        };
        (doc, Vec::new())
    }

    #[test]
    fn roadmap_table_appends_tags_column_only_when_tagged() {
        let untagged = vec![roadmap_entry("plain-rm", None)];
        let out = format_roadmap_table(&untagged);
        assert!(!out.contains("Tags"), "unexpected Tags column in:\n{out}");

        let mixed = vec![
            roadmap_entry("tagged-rm", Some(vec!["bug".to_string(), "ui".to_string()])),
            roadmap_entry("plain-rm", None),
        ];
        let out = format_roadmap_table(&mixed);
        assert!(out.contains("Tags"), "missing Tags column in:\n{out}");
        assert!(out.contains("bug, ui"), "missing joined tags in:\n{out}");
    }
}
