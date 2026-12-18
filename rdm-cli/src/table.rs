#[cfg(any(
    feature = "ext-roadmaps",
    feature = "ext-tasks",
    feature = "ext-plans",
    feature = "ext-runs",
    all(feature = "git", feature = "ext-reviews")
))]
use rdm_core::document::Document;
#[cfg(feature = "ext-plans")]
use rdm_ext_plans::model::Plan;
#[cfg(all(feature = "git", feature = "ext-reviews"))]
use rdm_ext_reviews::model::Review;
#[cfg(feature = "ext-roadmaps")]
use rdm_ext_roadmaps::display::RoadmapWithPhases;
#[cfg(feature = "ext-roadmaps")]
use rdm_ext_roadmaps::model::Phase;
#[cfg(feature = "ext-runs")]
use rdm_ext_runs::model::Run;
#[cfg(feature = "ext-search")]
use rdm_ext_search::search::SearchResult;
#[cfg(feature = "ext-tasks")]
use rdm_ext_tasks::model::Task;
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

#[cfg(feature = "ext-roadmaps")]
pub fn format_phase_table(phases: &[(String, Document<Phase>)]) -> String {
    if phases.is_empty() {
        return "No phases yet.\n".to_string();
    }
    let rows = phases
        .iter()
        .map(|(stem, doc)| {
            [
                doc.frontmatter.phase.to_string(),
                doc.frontmatter.title.clone(),
                doc.frontmatter.status.to_string(),
                stem.clone(),
            ]
        })
        .collect();
    build_table(["#", "Phase", "Status", "Stem"], rows)
}

/// Renders tasks as a table.
///
/// A trailing `Tags` column is appended after `Priority` only when at least
/// one listed task carries a non-empty tag list; untagged rows render an
/// empty cell.
#[cfg(feature = "ext-tasks")]
pub fn format_task_table(tasks: &[(String, Document<Task>)]) -> String {
    if tasks.is_empty() {
        return "No tasks found.\n".to_string();
    }
    let show_tags = tasks.iter().any(|(_, doc)| has_tags(&doc.frontmatter.tags));
    let rows = tasks
        .iter()
        .map(|(slug, doc)| {
            let mut row = vec![
                slug.clone(),
                doc.frontmatter.title.clone(),
                doc.frontmatter.status.to_string(),
                doc.frontmatter.priority.to_string(),
            ];
            if show_tags {
                row.push(join_tags(doc.frontmatter.tags.as_deref()));
            }
            row
        })
        .collect();
    let mut headers = vec!["Slug", "Title", "Status", "Priority"];
    if show_tags {
        headers.push("Tags");
    }
    build_table_dyn(headers, rows)
}

/// Renders implementation plans as a table.
#[cfg(feature = "ext-plans")]
pub fn format_plan_table(plans: &[(String, Document<Plan>)]) -> String {
    if plans.is_empty() {
        return "No plans found.\n".to_string();
    }
    let rows = plans
        .iter()
        .map(|(slug, doc)| {
            let fm = &doc.frontmatter;
            vec![
                slug.clone(),
                fm.title.clone(),
                fm.status.to_string(),
                format!("rdm:{}", fm.implements.label()),
            ]
        })
        .collect();
    build_table_dyn(vec!["Slug", "Title", "Status", "Implements"], rows)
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

#[cfg(all(feature = "git", feature = "ext-reviews"))]
pub fn format_review_table(reviews: &[(String, Document<Review>)]) -> String {
    if reviews.is_empty() {
        return "No reviews found.\n".to_string();
    }
    let rows = reviews
        .iter()
        .map(|(id, doc)| {
            let fm = &doc.frontmatter;
            let open = fm
                .comments
                .iter()
                .filter(|c| !c.status.is_terminal())
                .count();
            [
                id.clone(),
                fm.target.label(),
                fm.state.to_string(),
                fm.verdict.map(|v| v.to_string()).unwrap_or_default(),
                fm.author.clone(),
                format!("{open}/{} open", fm.comments.len()),
            ]
        })
        .collect();
    build_table(
        ["Id", "Target", "State", "Verdict", "Author", "Comments"],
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
#[cfg(any(feature = "ext-roadmaps", feature = "ext-tasks"))]
fn has_tags(tags: &Option<Vec<String>>) -> bool {
    tags.as_ref().is_some_and(|t| !t.is_empty())
}

/// Renders a tag list as a comma-space joined cell (`bug, ui`); absent or
/// empty tags render as the empty string.
#[cfg(any(feature = "ext-roadmaps", feature = "ext-tasks"))]
fn join_tags(tags: Option<&[String]>) -> String {
    tags.map(|t| t.join(", ")).unwrap_or_default()
}

#[cfg(any(
    feature = "ext-roadmaps",
    feature = "ext-search",
    feature = "ext-worktrees",
    all(feature = "git", feature = "ext-reviews")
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
    use chrono::TimeZone;
    use rdm_core::item_ref::ItemRef;
    use rdm_core::model::ReviewTarget;
    use rdm_ext_reviews::model::{
        Review, ReviewComment, ReviewCommentStatus, ReviewState, Verdict,
    };

    #[cfg(feature = "ext-tasks")]
    fn task_doc(slug: &str, tags: Option<Vec<String>>) -> (String, Document<Task>) {
        use rdm_core::model::Priority;
        use rdm_ext_tasks::model::TaskStatus;
        let doc = Document {
            frontmatter: Task {
                project: "fbm".to_string(),
                title: slug.to_string(),
                status: TaskStatus::Open,
                priority: Priority::Medium,
                created: chrono::NaiveDate::from_ymd_opt(2026, 3, 15).unwrap(),
                tags,
                completed: None,
                commit: None,
                review_sha: None,
                review_branch: None,
                started_head: None,
                close_reason: None,
                gate_override: None,
            },
            body: String::new(),
            unknown: rdm_core::document::UnknownKeys::default(),
        };
        (slug.to_string(), doc)
    }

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

    #[cfg(feature = "ext-tasks")]
    #[test]
    fn task_table_appends_tags_column_only_when_tagged() {
        let untagged = vec![task_doc("plain", None)];
        let out = format_task_table(&untagged);
        assert!(!out.contains("Tags"), "unexpected Tags column in:\n{out}");

        let mixed = vec![
            task_doc("tagged", Some(vec!["bug".to_string(), "ui".to_string()])),
            task_doc("plain", None),
        ];
        let out = format_task_table(&mixed);
        assert!(out.contains("Tags"), "missing Tags column in:\n{out}");
        assert!(out.contains("bug, ui"), "missing joined tags in:\n{out}");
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

    #[cfg(feature = "ext-tasks")]
    #[test]
    fn tags_column_omitted_for_empty_tag_lists() {
        let tasks = vec![task_doc("empty", Some(vec![]))];
        let out = format_task_table(&tasks);
        assert!(!out.contains("Tags"), "unexpected Tags column in:\n{out}");
    }

    fn review_doc() -> (String, Document<Review>) {
        let doc = Document {
            frontmatter: Review {
                id: "rev-1".to_string(),
                author: "ed".to_string(),
                target: ReviewTarget::Item(ItemRef::Task {
                    slug: "fix-login".to_string(),
                }),
                state: ReviewState::Submitted,
                verdict: Some(Verdict::RequestChanges),
                created: chrono::Utc.with_ymd_and_hms(2026, 7, 2, 12, 0, 0).unwrap(),
                submitted: None,
                created_commit: None,
                comments: vec![
                    ReviewComment {
                        anchor_state: None,
                        intended_path: None,
                        document: None,
                        id: 1,
                        doc: None,
                        status: ReviewCommentStatus::Open,
                        applied_commit: None,
                        applied_commit_repo: None,
                        anchor: None,
                        body: "Tighten this.".to_string(),
                        reply: None,
                    },
                    ReviewComment {
                        anchor_state: None,
                        intended_path: None,
                        document: None,
                        id: 2,
                        doc: None,
                        status: ReviewCommentStatus::Addressed,
                        applied_commit: None,
                        applied_commit_repo: None,
                        anchor: None,
                        body: "Handled.".to_string(),
                        reply: None,
                    },
                ],
                implements: None,
                change_branch: None,
                follows: None,
            },
            body: String::new(),
            unknown: rdm_core::document::UnknownKeys::default(),
        };
        ("rev-1".to_string(), doc)
    }

    #[test]
    fn review_table_renders_headers_and_row_fields() {
        let out = format_review_table(&[review_doc()]);
        for header in ["Id", "Target", "State", "Verdict", "Author", "Comments"] {
            assert!(out.contains(header), "missing header {header:?} in:\n{out}");
        }
        assert!(out.contains("rev-1"), "missing id in:\n{out}");
        assert!(out.contains("task/fix-login"), "missing target in:\n{out}");
        assert!(out.contains("submitted"), "missing state in:\n{out}");
        assert!(
            out.contains("request-changes"),
            "missing verdict in:\n{out}"
        );
        assert!(out.contains("ed"), "missing author in:\n{out}");
        assert!(
            out.contains("1/2 open"),
            "missing open/total comment count in:\n{out}"
        );
    }

    #[test]
    fn review_table_empty_prints_placeholder() {
        assert_eq!(format_review_table(&[]), "No reviews found.\n");
    }
}
