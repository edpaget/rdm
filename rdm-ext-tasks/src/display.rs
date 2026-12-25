//! Task rendering: the views of the task operations' output, which `rdm
//! task …` renders through the shared rendering framework
//! (`rdm_host::view`).

/// The views of the task operations' output (`Extension::view`): each
/// decodes the operation's JSON output and describes it in the shared
/// rendering vocabulary, which the adapter renders as text or markdown.
pub mod view {
    use rdm_core::display::{gate_override_label, has_tags, join_tags, plans_label};
    use rdm_core::json::PlanRefJson;
    use rdm_core::model::GateOverride;
    use rdm_extkit::text::visible;
    use rdm_extkit::with_contributed_fields;
    use rdm_host::{NextStep, View};
    use rdm_kernel::Timestamp;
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
        fingerprints: Vec<String>,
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
        committed_at: Timestamp,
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
        // One row each: a path or a symbol can hold a comma.
        for fingerprint in task.fingerprints {
            fields.push(("Fingerprint", visible(&fingerprint).into_owned()));
        }
        if let Some(plans) = plans_label(&task.plans) {
            fields.push(("Plans", plans));
        }
        let view = View::new()
            .heading(1, task.title)
            .fields(with_contributed_fields(fields, output));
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
        let tagged = tasks.iter().any(|task| has_tags(&task.tags));
        let mut columns = vec!["Slug", "Title", "Status", "Priority"];
        if tagged {
            columns.push("Tags");
        }
        let rows = tasks
            .into_iter()
            .map(|task| {
                let mut row = vec![task.slug, task.title, task.status, task.priority];
                if tagged {
                    row.push(join_tags(task.tags.as_deref()));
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
                    revision
                        .committed_at
                        .as_jiff()
                        .strftime("%Y-%m-%d %H:%M")
                        .to_string(),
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

    /// A task that carries some of the fingerprints `task.create` was given.
    #[derive(Deserialize)]
    struct Carrier {
        slug: String,
        status: String,
        fingerprints: Vec<String>,
    }

    /// A line for each fingerprint of each of `carriers`.
    fn carried(carriers: &[Carrier]) -> Vec<String> {
        carriers
            .iter()
            .flat_map(|task| {
                task.fingerprints
                    .iter()
                    .map(move |key| format!("{} ({}): {}", task.slug, task.status, visible(key)))
            })
            .collect()
    }

    /// `task.create`: what was created, and how to show it; or, when a given
    /// fingerprint was known, the tasks that carry one and which are known.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` is neither a task nor the report of
    /// one that was not created.
    pub fn create(output: &Value) -> Result<View, serde_json::Error> {
        if output["outcome"] == "exists" {
            return exists(output);
        }
        #[derive(Deserialize)]
        struct Created {
            #[serde(flatten)]
            task: Shown,
            #[serde(default)]
            earlier: Vec<Carrier>,
        }
        let Created { task, earlier } = serde_json::from_value(output.clone())?;
        let mut view = View::new().paragraph(format!(
            "Created task '{}' in project '{}'.",
            task.slug, task.project
        ));
        if !earlier.is_empty() {
            view = view
                .paragraph("Earlier tasks that are done:")
                .list(carried(&earlier));
        }
        Ok(view.hint(
            format!("show it with `rdm task show {}`", task.slug),
            Some(NextStep {
                op: "task.show".to_string(),
                input: json!({ "project": task.project, "slug": task.slug }),
            }),
        ))
    }

    /// [`create`], when a given fingerprint was known.
    fn exists(output: &Value) -> Result<View, serde_json::Error> {
        #[derive(Deserialize)]
        struct Exists {
            project: String,
            tasks: Vec<Carrier>,
            known: Vec<String>,
            unknown: Vec<String>,
        }
        let report: Exists = serde_json::from_value(output.clone())?;
        // One row each: a path or a symbol can hold a comma.
        let known = report.known.iter().map(|key| ("Known", visible(key)));
        let unknown = report.unknown.iter().map(|key| ("Unknown", visible(key)));
        Ok(View::new()
            .paragraph(format!(
                "No task created in project '{}'. These tasks carry a given fingerprint:",
                report.project
            ))
            .list(carried(&report.tasks))
            .fields(known.chain(unknown)))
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
                "fingerprints": ["R-1:src/a.rs:Map<K, V>::get", "R-1:src/b.rs:"],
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
                 - **Fingerprint:** R-1:src/a.rs:Map<K, V>::get\n\
                 - **Fingerprint:** R-1:src/b.rs:\n\
                 - **Plans:** pl (approved)\n\nBody.\n"
            );
        }

        #[test]
        fn show_has_a_row_for_each_contributed_field_naming_its_extension() {
            let shown = show(&task(json!({
                "contributed": [
                    { "extension": "acme-dag", "field": "acme_blocks", "value": ["rdm:task/a", "rdm:task/b"] },
                    { "extension": "acme-dag", "field": "acme_weight", "value": "soon",
                      "problems": [{ "pointer": "", "problem": "expected integer" }] }
                ]
            })))
            .unwrap();
            assert_eq!(
                shown.text(&NoSpell),
                "# Fix it\n\nSlug: fix\nStatus: open\nPriority: high\nCreated: 2026-01-02\n\
                 acme_blocks (acme-dag): rdm:task/a, rdm:task/b\n\
                 acme_weight (acme-dag): soon (invalid: expected integer)\n"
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

        /// `create` of a filed task names the `done` tasks that carried a
        /// fingerprint, with a line for each one they have.
        #[test]
        fn create_names_the_earlier_tasks() {
            let earlier = json!([{
                "slug": "old", "ref": "task/old", "title": "Old", "status": "done",
                "fingerprints": ["k, 1", "k2"]
            }]);
            let filed = |earlier: Value| {
                create(&task(json!({ "outcome": "created", "earlier": earlier })))
                    .unwrap()
                    .text(&NoSpell)
            };
            assert_eq!(
                filed(earlier),
                "Created task 'fix' in project 'p'.\n\nEarlier tasks that are done:\n\n\
                 old (done): k, 1\nold (done): k2\n\n\
                 Hint: show it with `rdm task show fix`\n"
            );
            assert_eq!(
                filed(json!([])),
                "Created task 'fix' in project 'p'.\n\nHint: show it with `rdm task show fix`\n"
            );
        }

        #[test]
        fn create_says_that_no_task_was_created_and_which_carry_a_fingerprint() {
            let exists = |unknown: Value| {
                create(&json!({
                    "outcome": "exists", "project": "p",
                    "tasks": [
                        { "slug": "a", "ref": "task/a", "title": "A", "status": "open",
                          "fingerprints": ["k1"] },
                        { "slug": "b", "ref": "task/b", "title": "B", "status": "wont-fix",
                          "fingerprints": ["k1", "k2"] }
                    ],
                    "known": ["k1", "k2"], "unknown": unknown
                }))
                .unwrap()
                .text(&NoSpell)
            };
            const CARRIERS: &str = "No task created in project 'p'. These tasks carry a given \
                 fingerprint:\n\na (open): k1\nb (wont-fix): k1\nb (wont-fix): k2\n\n\
                 Known: k1\nKnown: k2\n";
            assert_eq!(exists(json!([])), CARRIERS);
            assert_eq!(exists(json!(["k3"])), format!("{CARRIERS}Unknown: k3\n"));
        }

        /// A key holds paths and headings of source text, which could forge a
        /// row, steer a terminal or turn a line around.
        #[test]
        fn a_fingerprint_is_shown_without_what_would_forge_a_row_or_steer_a_terminal() {
            const KEY: &str = "R:a\nKnown: b\u{1b}[2J\u{202e}c";
            const SHOWN: &str = "R:a\\nKnown: b\\u{1b}[2J\\u{202e}c";
            let carrier = |status: &str| {
                json!([{ "slug": "old", "ref": "task/old", "title": "Old", "status": status,
                         "fingerprints": [KEY] }])
            };

            let shown = show(&task(json!({ "fingerprints": [KEY] }))).unwrap();
            assert_eq!(
                shown.text(&NoSpell),
                format!(
                    "# Fix it\n\nSlug: fix\nStatus: open\nPriority: high\nCreated: 2026-01-02\n\
                     Fingerprint: {SHOWN}\n"
                )
            );
            assert_eq!(
                shown.markdown(&NoSpell),
                format!(
                    "# Fix it\n\n- **Slug:** fix\n- **Status:** open\n- **Priority:** high\n\
                     - **Created:** 2026-01-02\n- **Fingerprint:** {SHOWN}\n"
                )
            );

            let created = task(json!({ "outcome": "created", "earlier": carrier("done") }));
            assert_eq!(
                create(&created).unwrap().text(&NoSpell),
                format!(
                    "Created task 'fix' in project 'p'.\n\nEarlier tasks that are done:\n\n\
                     old (done): {SHOWN}\n\nHint: show it with `rdm task show fix`\n"
                )
            );

            let exists = json!({
                "outcome": "exists", "project": "p", "tasks": carrier("open"),
                "known": [KEY], "unknown": [KEY]
            });
            assert_eq!(
                create(&exists).unwrap().text(&NoSpell),
                format!(
                    "No task created in project 'p'. These tasks carry a given fingerprint:\n\n\
                     old (open): {SHOWN}\n\nKnown: {SHOWN}\nUnknown: {SHOWN}\n"
                )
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
                    label: None,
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
