//! Task rendering: `rdm task show` and `rdm task list` in the terminal and
//! Markdown flavors, built on [`rdm_core::display`]'s document builder and
//! the metadata helpers it shares with phase detail.

use rdm_core::ast;
use rdm_core::display::{
    RenderFlavor, gate_override_label, has_tags, header_cells, join_tags, meta_bullet, plans_label,
};
use rdm_core::document::Document;
use rdm_core::model::{Plan, Task};

/// Builds a single task detail document.
fn build_task_detail(
    slug: &str,
    doc: &Document<Task>,
    revision: Option<&str>,
    plans: &[(String, Document<Plan>)],
    flavor: RenderFlavor,
) -> ast::Document {
    let fm = &doc.frontmatter;
    let mut d = ast::Document::new();
    d.heading(1, &fm.title);
    d.push(ast::Block::BlankLine);

    match flavor {
        RenderFlavor::Markdown => {
            let mut items = vec![meta_bullet("Slug", slug)];
            if let Some(sha) = revision {
                items.push(meta_bullet("Revision", sha));
            }
            items.push(meta_bullet("Status", &fm.status.to_string()));
            items.push(meta_bullet("Priority", &fm.priority.to_string()));
            items.push(meta_bullet("Created", &fm.created.to_string()));
            if let Some(completed) = &fm.completed {
                items.push(meta_bullet("Completed", &completed.to_string()));
            }
            if let Some(commit) = &fm.commit {
                items.push(meta_bullet("Commit", commit));
            }
            if let Some(reason) = &fm.close_reason {
                items.push(meta_bullet("Close reason", reason));
            }
            if let Some(o) = &fm.gate_override {
                items.push(meta_bullet("Gate override", &gate_override_label(o)));
            }
            if let Some(tags) = &fm.tags {
                items.push(meta_bullet("Tags", &tags.join(", ")));
            }
            if let Some(label) = plans_label(plans) {
                items.push(meta_bullet("Plans", &label));
            }
            d.push(ast::Block::UnorderedList { items });
        }
        RenderFlavor::Terminal => {
            d.paragraph(&format!("Slug: {slug}"));
            if let Some(sha) = revision {
                d.paragraph(&format!("Revision: {sha}"));
            }
            d.paragraph(&format!("Status: {}", fm.status));
            d.paragraph(&format!("Priority: {}", fm.priority));
            d.paragraph(&format!("Created: {}", fm.created));
            if let Some(completed) = &fm.completed {
                d.paragraph(&format!("Completed: {completed}"));
            }
            if let Some(commit) = &fm.commit {
                d.paragraph(&format!("Commit: {commit}"));
            }
            if let Some(reason) = &fm.close_reason {
                d.paragraph(&format!("Close reason: {reason}"));
            }
            if let Some(o) = &fm.gate_override {
                d.paragraph(&format!("Gate override: {}", gate_override_label(o)));
            }
            if let Some(tags) = &fm.tags {
                d.paragraph(&format!("Tags: {}", tags.join(", ")));
            }
            if let Some(label) = plans_label(plans) {
                d.paragraph(&format!("Plans: {label}"));
            }
        }
    }

    if !doc.body.is_empty() {
        d.push(ast::Block::BlankLine);
        d.raw(&doc.body);
    }

    d
}

/// Formats a single task detail view.
///
/// When `revision` is `Some`, a `Revision: <sha>` line is rendered near
/// the top of the output to signal a historical view.
pub fn format_task_detail(slug: &str, doc: &Document<Task>, revision: Option<&str>) -> String {
    build_task_detail(slug, doc, revision, &[], RenderFlavor::Terminal).to_string()
}

/// [`format_task_detail`] with the implementation plans that implement this
/// task rendered as a `Plans:` metadata line.
///
/// The plan list always reflects **current** state, even under a historical
/// `revision` — only the body is read at a past SHA.
#[must_use]
pub fn format_task_detail_with_plans(
    slug: &str,
    doc: &Document<Task>,
    revision: Option<&str>,
    plans: &[(String, Document<Plan>)],
) -> String {
    build_task_detail(slug, doc, revision, plans, RenderFlavor::Terminal).to_string()
}

/// Formats a single task detail as Markdown with heading, bullet metadata, and body.
///
/// When `revision` is `Some`, a `- **Revision:** <sha>` bullet is rendered
/// near the top of the output to signal a historical view.
#[must_use]
pub fn format_task_detail_md(slug: &str, doc: &Document<Task>, revision: Option<&str>) -> String {
    build_task_detail(slug, doc, revision, &[], RenderFlavor::Markdown).to_string()
}

/// [`format_task_detail_md`] with a `- **Plans:**` bullet. See
/// [`format_task_detail_with_plans`] for the current-state caveat.
#[must_use]
pub fn format_task_detail_md_with_plans(
    slug: &str,
    doc: &Document<Task>,
    revision: Option<&str>,
    plans: &[(String, Document<Plan>)],
) -> String {
    build_task_detail(slug, doc, revision, plans, RenderFlavor::Markdown).to_string()
}

/// Builds a task list document (table of slug, title, status, priority).
///
/// Both flavors share this one table. A trailing `Tags` column is appended
/// after `Priority` only when at least one listed task carries a non-empty tag
/// list; cells are comma-space joined (`bug, ui`) and untagged rows render an
/// empty cell. The existing column order is never disturbed.
fn build_task_list(tasks: &[(String, Document<Task>)], flavor: RenderFlavor) -> ast::Document {
    let mut d = ast::Document::new();
    if tasks.is_empty() {
        d.paragraph("No tasks found.");
        return d;
    }
    if flavor == RenderFlavor::Markdown {
        d.heading(2, "Tasks");
        d.push(ast::Block::BlankLine);
    }
    let show_tags = tasks.iter().any(|(_, td)| has_tags(&td.frontmatter.tags));
    let rows = tasks
        .iter()
        .map(|(slug, td)| {
            let fm = &td.frontmatter;
            let mut row = vec![
                vec![ast::Inline::Text(slug.clone())],
                vec![ast::Inline::Text(fm.title.clone())],
                vec![ast::Inline::Text(fm.status.to_string())],
                vec![ast::Inline::Text(fm.priority.to_string())],
            ];
            if show_tags {
                row.push(vec![ast::Inline::Text(join_tags(fm.tags.as_deref()))]);
            }
            row
        })
        .collect();
    let mut headers = vec!["Slug", "Title", "Status", "Priority"];
    if show_tags {
        headers.push("Tags");
    }
    d.push(ast::Block::Table {
        headers: header_cells(&headers),
        rows,
        aligns: vec![],
    });
    d
}

/// Formats a list of tasks as a table with slug, title, status, and priority columns.
pub fn format_task_list(tasks: &[(String, Document<Task>)]) -> String {
    build_task_list(tasks, RenderFlavor::Terminal).to_string()
}

/// Formats a list of tasks as a Markdown table.
#[must_use]
pub fn format_task_list_md(tasks: &[(String, Document<Task>)]) -> String {
    build_task_list(tasks, RenderFlavor::Markdown).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;
    use rdm_core::item_ref::ItemRef;
    use rdm_core::model::{PlanStatus, Priority, TaskStatus};

    fn make_task_doc(
        title: &str,
        status: TaskStatus,
        priority: Priority,
        tags: Option<Vec<String>>,
    ) -> Document<Task> {
        Document {
            frontmatter: Task {
                project: "fbm".to_string(),
                title: title.to_string(),
                status,
                priority,
                created: NaiveDate::from_ymd_opt(2026, 3, 15).unwrap(),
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
        }
    }

    #[test]
    fn task_list_omits_tags_column_when_no_tags() {
        let tasks = vec![(
            "plain".to_string(),
            make_task_doc("Plain", TaskStatus::Open, Priority::Medium, None),
        )];
        let out = format_task_list(&tasks);
        assert!(!out.contains("Tags"), "unexpected Tags column in:\n{out}");
        let md = format_task_list_md(&tasks);
        assert!(!md.contains("Tags"), "unexpected Tags column in:\n{md}");
    }

    #[test]
    fn task_list_shows_tags_column_when_any_row_tagged() {
        let tasks = vec![
            (
                "tagged".to_string(),
                make_task_doc(
                    "Tagged",
                    TaskStatus::Open,
                    Priority::Medium,
                    Some(vec!["bug".to_string(), "ui".to_string()]),
                ),
            ),
            (
                "plain".to_string(),
                make_task_doc("Plain", TaskStatus::Open, Priority::Medium, None),
            ),
        ];
        for out in [format_task_list(&tasks), format_task_list_md(&tasks)] {
            assert!(out.contains("Tags"), "missing Tags column in:\n{out}");
            assert!(out.contains("bug, ui"), "missing joined tags in:\n{out}");
        }
    }

    #[test]
    fn task_detail_basic() {
        let doc = make_task_doc("Fix the bug", TaskStatus::Open, Priority::High, None);
        let output = format_task_detail("fix-bug", &doc, None);
        assert!(output.contains("# Fix the bug"));
        assert!(output.contains("Slug: fix-bug"));
        assert!(output.contains("Status: open"));
        assert!(output.contains("Priority: high"));
        assert!(output.contains("Created: 2026-03-15"));
        assert!(!output.contains("Tags:"));
    }

    #[test]
    fn task_detail_with_tags() {
        let doc = make_task_doc(
            "Fix",
            TaskStatus::Open,
            Priority::Low,
            Some(vec!["bug".to_string(), "urgent".to_string()]),
        );
        let output = format_task_detail("fix", &doc, None);
        assert!(output.contains("Tags: bug, urgent"));
    }

    #[test]
    fn task_detail_with_body() {
        let mut doc = make_task_doc("Fix", TaskStatus::Open, Priority::Low, None);
        doc.body = "Some details.\n".to_string();
        let output = format_task_detail("fix", &doc, None);
        assert!(output.contains("Some details."));
    }

    #[test]
    fn task_list_with_entries() {
        let tasks = vec![
            (
                "fix-bug".to_string(),
                make_task_doc("Fix Bug", TaskStatus::Open, Priority::High, None),
            ),
            (
                "add-feature".to_string(),
                make_task_doc(
                    "Add Feature",
                    TaskStatus::InProgress,
                    Priority::Medium,
                    None,
                ),
            ),
        ];
        let output = format_task_list(&tasks);
        assert!(output.contains("| Slug | Title | Status | Priority |"));
        assert!(output.contains("| fix-bug | Fix Bug | open | high |"));
        assert!(output.contains("| add-feature | Add Feature | in-progress | medium |"));
    }

    #[test]
    fn task_list_empty() {
        let output = format_task_list(&[]);
        assert_eq!(output, "No tasks found.\n");
    }

    #[test]
    fn task_detail_md_basic() {
        let doc = make_task_doc("Fix the bug", TaskStatus::Open, Priority::High, None);
        let output = format_task_detail_md("fix-bug", &doc, None);
        assert!(output.contains("# Fix the bug"));
        assert!(output.contains("- **Slug:** fix-bug"));
        assert!(output.contains("- **Status:** open"));
        assert!(output.contains("- **Priority:** high"));
        assert!(output.contains("- **Created:** 2026-03-15"));
        assert!(!output.contains("- **Tags:**"));
    }

    #[test]
    fn task_detail_md_with_tags() {
        let doc = make_task_doc(
            "Fix",
            TaskStatus::Open,
            Priority::Low,
            Some(vec!["bug".to_string(), "urgent".to_string()]),
        );
        let output = format_task_detail_md("fix", &doc, None);
        assert!(output.contains("- **Tags:** bug, urgent"));
    }

    #[test]
    fn task_detail_md_with_body() {
        let mut doc = make_task_doc("Fix", TaskStatus::Open, Priority::Low, None);
        doc.body = "Some details.\n".to_string();
        let output = format_task_detail_md("fix", &doc, None);
        assert!(output.contains("Some details."));
    }

    #[test]
    fn task_list_md_with_entries() {
        let tasks = vec![
            (
                "fix-bug".to_string(),
                make_task_doc("Fix Bug", TaskStatus::Open, Priority::High, None),
            ),
            (
                "add-feature".to_string(),
                make_task_doc(
                    "Add Feature",
                    TaskStatus::InProgress,
                    Priority::Medium,
                    None,
                ),
            ),
        ];
        let output = format_task_list_md(&tasks);
        assert!(output.contains("## Tasks"));
        assert!(output.contains("| Slug | Title | Status | Priority |"));
        assert!(output.contains("|---"));
        assert!(output.contains("| fix-bug | Fix Bug | open | high |"));
        assert!(output.contains("| add-feature | Add Feature | in-progress | medium |"));
    }

    #[test]
    fn task_list_md_empty() {
        let output = format_task_list_md(&[]);
        assert_eq!(output, "No tasks found.\n");
    }

    #[test]
    fn task_detail_md_with_plans_adds_a_plans_bullet_only_when_populated() {
        let doc = make_task_doc("Fix login", TaskStatus::Open, Priority::Medium, None);
        let empty = format_task_detail_md_with_plans("fix-login", &doc, None, &[]);
        assert!(!empty.contains("**Plans:**"), "{empty}");
        assert_eq!(empty, format_task_detail_md("fix-login", &doc, None));

        let plans = vec![
            (
                "design-auth".to_string(),
                make_plan_doc(
                    "design-auth",
                    "Design auth",
                    PlanStatus::Draft,
                    ItemRef::Task {
                        slug: "fix-login".to_string(),
                    },
                    None,
                ),
            ),
            (
                "design-auth-v2".to_string(),
                make_plan_doc(
                    "design-auth-v2",
                    "Design auth v2",
                    PlanStatus::Superseded,
                    ItemRef::Task {
                        slug: "fix-login".to_string(),
                    },
                    None,
                ),
            ),
        ];
        let populated = format_task_detail_md_with_plans("fix-login", &doc, None, &plans);
        assert!(
            populated.contains("- **Plans:** design-auth (draft), design-auth-v2 (superseded)"),
            "{populated}"
        );
    }

    fn make_plan_doc(
        slug: &str,
        title: &str,
        status: PlanStatus,
        implements: ItemRef,
        supersedes: Option<ItemRef>,
    ) -> Document<Plan> {
        Document {
            frontmatter: Plan {
                project: "fbm".to_string(),
                plan: slug.to_string(),
                title: title.to_string(),
                implements,
                supersedes,
                status,
                created: NaiveDate::from_ymd_opt(2026, 3, 15).unwrap(),
                updated: NaiveDate::from_ymd_opt(2026, 3, 16).unwrap(),
            },
            body: "Plan body.".to_string(),
            unknown: rdm_core::document::UnknownKeys::default(),
        }
    }
}
