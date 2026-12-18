//! Task rendering: the views of the task operations' output ([`view`]),
//! which `rdm task …` renders through the shared rendering framework, and
//! the string formatters `rdm task show` and `rdm task list` used before
//! them, built on [`rdm_core::display`]'s document builder.

use crate::model::Task;
use rdm_core::ast;
use rdm_core::display::{
    RenderFlavor, gate_override_label, has_tags, header_cells, join_tags, meta_bullet, plans_label,
};
use rdm_core::document::Document;
use rdm_core::json::PlanRefJson;

/// Builds a single task detail document.
fn build_task_detail(
    slug: &str,
    doc: &Document<Task>,
    revision: Option<&str>,
    plans: &[PlanRefJson],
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
    plans: &[PlanRefJson],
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
    plans: &[PlanRefJson],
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
    use crate::model::TaskStatus;
    use chrono::NaiveDate;
    use rdm_core::model::Priority;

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
            plan_ref("design-auth", "Design auth", "draft"),
            plan_ref("design-auth-v2", "Design auth v2", "superseded"),
        ];
        let populated = format_task_detail_md_with_plans("fix-login", &doc, None, &plans);
        assert!(
            populated.contains("- **Plans:** design-auth (draft), design-auth-v2 (superseded)"),
            "{populated}"
        );
    }

    fn plan_ref(slug: &str, title: &str, status: &str) -> PlanRefJson {
        PlanRefJson {
            slug: slug.to_string(),
            title: title.to_string(),
            status: status.to_string(),
        }
    }
}

/// The views of the task operations' output (`Extension::view`): each
/// decodes the operation's JSON output and describes it in the shared
/// rendering vocabulary, which the adapter renders as text or markdown.
pub mod view {
    use chrono::{DateTime, Utc};
    use rdm_core::display::{gate_override_label, plans_label};
    use rdm_core::json::PlanRefJson;
    use rdm_core::model::GateOverride;
    use rdm_host::{NextStep, View};
    use serde::Deserialize;
    use serde_json::{Value, json};

    /// What `task.show` (and `task.create`) returns, as far as a view reads it.
    #[derive(Deserialize)]
    struct Shown {
        slug: String,
        project: String,
        title: String,
        status: String,
        priority: String,
        created: String,
        #[serde(default)]
        revision: Option<String>,
        #[serde(default)]
        completed: Option<String>,
        #[serde(default)]
        commit: Option<String>,
        #[serde(default)]
        close_reason: Option<String>,
        #[serde(default)]
        gate_override: Option<GateOverride>,
        #[serde(default)]
        tags: Option<Vec<String>>,
        #[serde(default)]
        plans: Vec<PlanRefJson>,
        #[serde(default)]
        body: String,
    }

    /// One row of `task.list`.
    #[derive(Deserialize)]
    struct Summary {
        slug: String,
        title: String,
        status: String,
        priority: String,
        #[serde(default)]
        tags: Option<Vec<String>>,
    }

    /// One entry of `task.history`.
    #[derive(Deserialize)]
    struct Revision {
        sha: String,
        committed_at: DateTime<Utc>,
        summary: String,
        state: String,
        #[serde(default)]
        frontmatter: Option<Value>,
    }

    /// `task.show`: the title, the metadata fields present, then the body
    /// when there is one.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` is not a task.
    pub fn show(output: &Value) -> Result<View, serde_json::Error> {
        let task: Shown = serde_json::from_value(output.clone())?;
        let mut fields = vec![("Slug", task.slug)];
        if let Some(revision) = task.revision {
            fields.push(("Revision", revision));
        }
        fields.push(("Status", task.status));
        fields.push(("Priority", task.priority));
        fields.push(("Created", task.created));
        if let Some(completed) = task.completed {
            fields.push(("Completed", completed));
        }
        if let Some(commit) = task.commit {
            fields.push(("Commit", commit));
        }
        if let Some(reason) = task.close_reason {
            fields.push(("Close reason", reason));
        }
        if let Some(gate_override) = &task.gate_override {
            fields.push(("Gate override", gate_override_label(gate_override)));
        }
        if let Some(tags) = task.tags {
            fields.push(("Tags", tags.join(", ")));
        }
        if let Some(plans) = plans_label(&task.plans) {
            fields.push(("Plans", plans));
        }
        let view = View::new().heading(1, task.title).fields(fields);
        Ok(if task.body.is_empty() {
            view
        } else {
            view.body(task.body)
        })
    }

    /// `task.list`: a table of slug, title, status and priority, with a
    /// tags column only when a listed task is tagged.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` is not a task list.
    pub fn list(output: &Value) -> Result<View, serde_json::Error> {
        let tasks: Vec<Summary> = serde_json::from_value(output.clone())?;
        let tagged = tasks
            .iter()
            .any(|task| task.tags.as_ref().is_some_and(|tags| !tags.is_empty()));
        let mut columns = vec!["Slug", "Title", "Status", "Priority"];
        if tagged {
            columns.push("Tags");
        }
        let rows = tasks
            .into_iter()
            .map(|task| {
                let mut row = vec![task.slug, task.title, task.status, task.priority];
                if tagged {
                    row.push(task.tags.unwrap_or_default().join(", "));
                }
                row
            })
            .collect();
        Ok(View::new().table(
            columns.into_iter().map(str::to_string).collect(),
            rows,
            Some("No tasks found.".to_string()),
        ))
    }

    /// `task.history`: one row per committed revision, oldest first — its
    /// short SHA, commit time, status (or `(removed)` / `(unparseable)`)
    /// and commit summary.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` is not a history.
    pub fn history(output: &Value) -> Result<View, serde_json::Error> {
        let revisions: Vec<Revision> = serde_json::from_value(output.clone())?;
        let rows = revisions
            .into_iter()
            .map(|revision| {
                let status = match revision.state.as_str() {
                    "removed" => "(removed)".to_string(),
                    _ => revision
                        .frontmatter
                        .as_ref()
                        .and_then(|frontmatter| frontmatter.get("status"))
                        .and_then(Value::as_str)
                        .map_or_else(|| "(unparseable)".to_string(), str::to_string),
                };
                vec![
                    revision.sha.chars().take(8).collect(),
                    revision.committed_at.format("%Y-%m-%d %H:%M").to_string(),
                    status,
                    revision.summary,
                ]
            })
            .collect();
        Ok(View::new().table(
            ["Revision", "Committed", "Status", "Summary"]
                .into_iter()
                .map(str::to_string)
                .collect(),
            rows,
            None,
        ))
    }

    /// `task.create`: what was created, and how to show it.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` is not a task.
    pub fn create(output: &Value) -> Result<View, serde_json::Error> {
        let task: Shown = serde_json::from_value(output.clone())?;
        Ok(View::new()
            .paragraph(format!(
                "Created task '{}' in project '{}'.",
                task.slug, task.project
            ))
            .hint(
                format!("show it with `rdm task show {}`", task.slug),
                Some(NextStep {
                    op: "task.show".to_string(),
                    input: json!({ "project": task.project, "slug": task.slug }),
                }),
            ))
    }

    /// `task.update`: the task's status and priority after the write.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` is not `{task}`.
    pub fn update(output: &Value) -> Result<View, serde_json::Error> {
        let task: Shown = serde_json::from_value(output["task"].clone())?;
        Ok(View::new().paragraph(format!(
            "Updated task '{}' → status: {}, priority: {}",
            task.slug, task.status, task.priority
        )))
    }

    /// `task.merge`: how many tasks were folded into the survivor, or that
    /// none were.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` is not `{survivor, closed}`.
    pub fn merge(output: &Value) -> Result<View, serde_json::Error> {
        #[derive(Deserialize)]
        struct Merged {
            survivor: Shown,
            closed: usize,
        }
        let Merged { survivor, closed } = serde_json::from_value(output.clone())?;
        Ok(View::new().paragraph(if closed == 0 {
            format!(
                "No tasks merged into '{}' — all specified sources were already folded.",
                survivor.slug
            )
        } else {
            format!("Merged {closed} task(s) into '{}'.", survivor.slug)
        }))
    }

    #[cfg(test)]
    mod tests {
        use rdm_host::{Block, NoSpell};

        use super::*;

        fn task(extra: Value) -> Value {
            let mut task = json!({
                "kind": "task", "slug": "fix", "ref": "task/fix", "review_ref": "task/fix",
                "project": "p", "title": "Fix it", "status": "open", "priority": "high",
                "created": "2026-01-02", "body": ""
            });
            for (key, value) in extra.as_object().unwrap() {
                task[key] = value.clone();
            }
            task
        }

        #[test]
        fn show_lists_only_the_fields_present_and_the_body_when_there_is_one() {
            let bare = show(&task(json!({}))).unwrap();
            assert_eq!(
                bare.text(&NoSpell),
                "# Fix it\n\nSlug: fix\nStatus: open\nPriority: high\nCreated: 2026-01-02\n"
            );
            let full = show(&task(json!({
                "revision": "abc", "completed": "2026-01-03", "commit": "c0ffee",
                "close_reason": "dup",
                "gate_override": { "reason": "trust me", "actor": "ed", "at": "2026-01-03" },
                "tags": ["a", "b"],
                "plans": [{ "slug": "pl", "title": "Plan", "status": "approved" }],
                "body": "Body.\n"
            })))
            .unwrap();
            assert_eq!(
                full.markdown(&NoSpell),
                "# Fix it\n\n- **Slug:** fix\n- **Revision:** abc\n- **Status:** open\n\
                 - **Priority:** high\n- **Created:** 2026-01-02\n- **Completed:** 2026-01-03\n\
                 - **Commit:** c0ffee\n- **Close reason:** dup\n\
                 - **Gate override:** trust me (by ed, 2026-01-03)\n- **Tags:** a, b\n\
                 - **Plans:** pl (approved)\n\nBody.\n"
            );
        }

        #[test]
        fn list_has_a_tags_column_only_when_a_task_is_tagged() {
            let row = |slug: &str, tags: Option<&[&str]>| {
                let mut summary = json!({
                    "slug": slug, "ref": "", "review_ref": "", "title": slug,
                    "status": "open", "priority": "low", "created": "2026-01-02"
                });
                if let Some(tags) = tags {
                    summary["tags"] = json!(tags);
                }
                summary
            };
            let untagged = list(&json!([row("a", None), row("b", Some(&[]))])).unwrap();
            assert_eq!(
                untagged.text(&NoSpell),
                "Slug  Title  Status  Priority\na     a      open    low\nb     b      open    low\n"
            );
            let tagged = list(&json!([row("a", None), row("b", Some(&["x", "y"]))])).unwrap();
            assert_eq!(
                tagged.markdown(&NoSpell),
                "| Slug | Title | Status | Priority | Tags |\n| --- | --- | --- | --- | --- |\n\
                 | a | a | open | low |  |\n| b | b | open | low | x, y |\n"
            );
            assert_eq!(
                list(&json!([])).unwrap().text(&NoSpell),
                "No tasks found.\n"
            );
        }

        #[test]
        fn history_shows_each_revision_and_a_removed_or_unparseable_one_as_such() {
            let view = history(&json!([
                {
                    "sha": "0123456789", "committed_at": "2026-01-02T03:04:05Z",
                    "summary": "create", "state": "parsed",
                    "frontmatter": { "status": "open" }, "body": ""
                },
                {
                    "sha": "abcdef0123", "committed_at": "2026-01-03T00:00:00Z",
                    "summary": "break", "state": "unparseable", "error": "bad"
                },
                {
                    "sha": "fedcba9876", "committed_at": "2026-01-04T00:00:00Z",
                    "summary": "drop", "state": "removed"
                }
            ]))
            .unwrap();
            assert_eq!(
                view.text(&NoSpell),
                "Revision  Committed         Status         Summary\n\
                 01234567  2026-01-02 03:04  open           create\n\
                 abcdef01  2026-01-03 00:00  (unparseable)  break\n\
                 fedcba98  2026-01-04 00:00  (removed)      drop\n"
            );
        }

        #[test]
        fn create_update_and_merge_say_what_was_written() {
            let created = create(&task(json!({}))).unwrap();
            assert_eq!(
                created.blocks.last(),
                Some(&Block::Hint {
                    text: "show it with `rdm task show fix`".to_string(),
                    next: Some(NextStep {
                        op: "task.show".to_string(),
                        input: json!({ "project": "p", "slug": "fix" }),
                    }),
                })
            );
            assert_eq!(
                created.text(&NoSpell),
                "Created task 'fix' in project 'p'.\n\nHint: show it with `rdm task show fix`\n"
            );
            assert_eq!(
                update(&json!({ "task": task(json!({})) }))
                    .unwrap()
                    .text(&NoSpell),
                "Updated task 'fix' → status: open, priority: high\n"
            );
            let merged = |closed: usize| {
                merge(&json!({ "survivor": task(json!({})), "closed": closed }))
                    .unwrap()
                    .text(&NoSpell)
            };
            assert_eq!(merged(2), "Merged 2 task(s) into 'fix'.\n");
            assert_eq!(
                merged(0),
                "No tasks merged into 'fix' — all specified sources were already folded.\n"
            );
        }
    }
}
