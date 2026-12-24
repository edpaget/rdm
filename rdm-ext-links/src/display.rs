//! How the links extension's operations describe their output for a
//! person.

/// Each link operation's output in the shared rendering vocabulary
/// ([`rdm_host::view`]), decoded from the JSON the operation returns.
pub mod view {
    use rdm_host::View;
    use serde::Deserialize;
    use serde_json::Value;

    /// What `link.check` returns, as far as its view reads it.
    #[derive(Deserialize)]
    struct Report {
        #[serde(default)]
        on: Option<String>,
        links_checked: u64,
        #[serde(default)]
        code_links_checked: u64,
        #[serde(default)]
        commit_links_checked: u64,
        #[serde(default)]
        dangling: Vec<Finding>,
        #[serde(default)]
        diagnostics: Vec<Finding>,
        #[serde(default)]
        missing_at_rev: Vec<Finding>,
        #[serde(default)]
        missing_headings: Vec<Finding>,
        #[serde(default)]
        unresolved_commits: Vec<Finding>,
        #[serde(default)]
        path_verification_skipped: Option<String>,
    }

    /// One finding of a `link.check` report: the document it is in and what
    /// is wrong, each section reading its own keys.
    #[derive(Deserialize)]
    struct Finding {
        document: String,
        #[serde(default)]
        uri: String,
        #[serde(default)]
        target: String,
        #[serde(default)]
        error: String,
        #[serde(default)]
        path: String,
        #[serde(default)]
        heading: String,
        #[serde(default)]
        rev: String,
        #[serde(default)]
        field: Option<String>,
    }

    /// One resolved link: `link.resolve`'s output, and each entry of
    /// `link.list`'s with its `uri`.
    #[derive(Deserialize)]
    struct Resolved {
        #[serde(default)]
        uri: Option<String>,
        kind: String,
        #[serde(default)]
        path: Option<String>,
        #[serde(default)]
        rev: Option<String>,
        #[serde(default)]
        line: Option<u64>,
        #[serde(default)]
        end_line: Option<u64>,
        #[serde(default)]
        heading: Option<String>,
        #[serde(default)]
        web_url: Option<String>,
        #[serde(default)]
        exists: Option<bool>,
        #[serde(default)]
        reason: Option<String>,
        #[serde(default)]
        reviewed: Option<String>,
        #[serde(default)]
        comment: Option<Comment>,
    }

    /// The comment a review link names, and its anchor's resolution.
    #[derive(Deserialize)]
    struct Comment {
        id: u64,
        #[serde(default)]
        resolution: Value,
    }

    /// One entry of `link.backlinks`' output: a referring document, or a
    /// document or review comment annotating a code location.
    #[derive(Deserialize)]
    struct Backlink {
        document: String,
        kind: String,
        #[serde(default)]
        range_start: Option<u64>,
        #[serde(default)]
        field: Option<String>,
        #[serde(default)]
        via: Option<String>,
        #[serde(default)]
        found_in: Option<String>,
        #[serde(default)]
        link: Option<String>,
        #[serde(default)]
        level: Option<String>,
        #[serde(default)]
        reason: Option<String>,
        #[serde(default)]
        reason_note: Option<String>,
        #[serde(default)]
        unverified: bool,
    }

    /// What `migrate.links` returns.
    #[derive(Deserialize)]
    struct Migration {
        dry_run: bool,
        #[serde(default)]
        documents: Vec<Migrated>,
        #[serde(default)]
        min_rdm_version: Option<String>,
        #[serde(default)]
        skipped: Vec<Skipped>,
    }

    /// One document `migrate.links` respells.
    #[derive(Deserialize)]
    struct Migrated {
        path: String,
        #[serde(default)]
        fields: Vec<String>,
    }

    /// One bare reference `migrate.links` leaves as written.
    #[derive(Deserialize)]
    struct Skipped {
        path: String,
        field: String,
        value: String,
        reason: String,
    }

    fn decode<T: for<'de> Deserialize<'de>>(output: &Value) -> Result<T, serde_json::Error> {
        serde_json::from_value(output.clone())
    }

    fn columns(names: &[&str]) -> Vec<String> {
        names.iter().map(ToString::to_string).collect()
    }

    /// `view` with a level-2 heading and a table of `rows` under it, when
    /// there are any rows.
    fn section(view: View, heading: &str, header: &[&str], rows: Vec<Vec<String>>) -> View {
        if rows.is_empty() {
            return view;
        }
        view.heading(2, heading).table(columns(header), rows, None)
    }

    /// `link.check`: how many links were checked, then a heading and a table
    /// for each kind of finding — dangling links, parse errors, code links
    /// missing at their revision, code links to a heading their file lacks
    /// there, and commit links that did not resolve
    /// (reported, never failing) — then how many problems were found, or
    /// that every link resolves, and why path verification was skipped.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` is not a link-check report.
    pub fn check(output: &Value) -> Result<View, serde_json::Error> {
        let report: Report = decode(output)?;
        let scope = report.on.as_deref().unwrap_or("project");
        let mut view = View::new().paragraph(format!(
            "{scope}: {} link(s) checked ({} code link(s), {} commit link(s)).",
            report.links_checked, report.code_links_checked, report.commit_links_checked
        ));
        view = section(
            view,
            "Dangling links",
            &["Document", "Link", "Target"],
            report
                .dangling
                .iter()
                .map(|d| vec![d.document.clone(), d.uri.clone(), d.target.clone()])
                .collect(),
        );
        view = section(
            view,
            "Parse errors",
            &["Document", "Link", "Error"],
            report
                .diagnostics
                .iter()
                .map(|d| vec![d.document.clone(), d.uri.clone(), d.error.clone()])
                .collect(),
        );
        view = section(
            view,
            "Missing at revision",
            &["Document", "Path", "Rev"],
            report
                .missing_at_rev
                .iter()
                .map(|m| vec![m.document.clone(), m.path.clone(), m.rev.clone()])
                .collect(),
        );
        view = section(
            view,
            "Missing headings",
            &["Document", "Path", "Heading", "Rev"],
            report
                .missing_headings
                .iter()
                .map(|m| {
                    vec![
                        m.document.clone(),
                        m.path.clone(),
                        m.heading.clone(),
                        m.rev.clone(),
                    ]
                })
                .collect(),
        );
        view = section(
            view,
            "Unresolved commits (reported, not failing)",
            &["Document", "Link", "Rev"],
            report
                .unresolved_commits
                .iter()
                .map(|c| {
                    let document = match &c.field {
                        Some(field) => format!("{} [{field}]", c.document),
                        None => c.document.clone(),
                    };
                    vec![document, c.uri.clone(), c.rev.clone()]
                })
                .collect(),
        );
        let broken = report.dangling.len()
            + report.diagnostics.len()
            + report.missing_at_rev.len()
            + report.missing_headings.len();
        view = if broken == 0 {
            view.paragraph("All links resolve cleanly.")
        } else {
            view.paragraph(format!("{broken} problem(s) found."))
        };
        if let Some(skipped) = report.path_verification_skipped {
            view = view.fields([("Note", format!("path verification skipped: {skipped}"))]);
        }
        Ok(view)
    }

    /// Where a resolved link points: an item's path, a code link's
    /// `path@rev#La-Lb` or `path@rev#heading`, a commit's revision, or why it did not resolve —
    /// with its web URL, when it has one.
    fn target(resolved: &Resolved) -> String {
        let mut text = match resolved.kind.as_str() {
            "item" => resolved.path.clone().unwrap_or_default(),
            "code" => {
                let mut text = resolved.path.clone().unwrap_or_default();
                if let Some(rev) = &resolved.rev {
                    text.push_str(&format!("@{rev}"));
                }
                if let Some(fragment) = lines(resolved).or_else(|| resolved.heading.clone()) {
                    text.push_str(&format!("#{fragment}"));
                }
                text
            }
            "commit" => format!("commit {}", resolved.rev.as_deref().unwrap_or("?")),
            _ => format!(
                "unresolved ({})",
                resolved.reason.as_deref().unwrap_or("unknown")
            ),
        };
        if let Some(url) = &resolved.web_url {
            text.push_str(&format!(" ({url})"));
        }
        text
    }

    /// A code link's lines, `L<a>` or `L<a>-L<b>`.
    fn lines(resolved: &Resolved) -> Option<String> {
        let start = resolved.line?;
        Some(match resolved.end_line {
            Some(end) if end != start => format!("L{start}-L{end}"),
            _ => format!("L{start}"),
        })
    }

    fn yes_no(value: bool) -> &'static str {
        if value { "yes" } else { "no" }
    }

    /// `link.list`: one row per outgoing link — the link, its kind, whether
    /// an item it names exists, and where it points.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` is not a list of resolved links.
    pub fn list(output: &Value) -> Result<View, serde_json::Error> {
        let links: Vec<Resolved> = decode(output)?;
        let rows = links
            .iter()
            .map(|link| {
                vec![
                    link.uri.clone().unwrap_or_default(),
                    link.kind.clone(),
                    link.exists.map(yes_no).unwrap_or_default().to_string(),
                    target(link),
                ]
            })
            .collect();
        Ok(View::new().table(
            columns(&["Link", "Kind", "Exists", "Target"]),
            rows,
            Some("No outgoing links.".to_string()),
        ))
    }

    /// `link.resolve`: the link's kind and every part of its resolution it
    /// has — path, revision, lines or heading, whether it exists, its web URL, why it
    /// did not resolve — and, for a link to a review, what the review is of
    /// and the resolution of the comment it names.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` is not a resolved link.
    pub fn resolve(output: &Value) -> Result<View, serde_json::Error> {
        let resolved: Resolved = decode(output)?;
        let mut fields = vec![("Kind", resolved.kind.clone())];
        if let Some(path) = &resolved.path {
            fields.push(("Path", path.clone()));
        }
        if let Some(rev) = &resolved.rev {
            fields.push(("Rev", rev.clone()));
        }
        if let Some(lines) = lines(&resolved) {
            fields.push(("Lines", lines));
        }
        if let Some(heading) = &resolved.heading {
            fields.push(("Heading", heading.clone()));
        }
        if let Some(exists) = resolved.exists {
            fields.push(("Exists", yes_no(exists).to_string()));
        }
        if let Some(url) = &resolved.web_url {
            fields.push(("Web URL", url.clone()));
        }
        if let Some(reason) = &resolved.reason {
            fields.push(("Reason", reason.clone()));
        }
        if let Some(reviewed) = &resolved.reviewed {
            fields.push(("Reviews", reviewed.clone()));
        }
        if let Some(comment) = &resolved.comment {
            let state = comment.resolution["state"].as_str().unwrap_or("unknown");
            let mut text = format!("{}: {state}", comment.id);
            if let (Some(start), Some(end)) = (
                comment.resolution["range_start"].as_u64(),
                comment.resolution["range_end"].as_u64(),
            ) {
                text.push_str(&format!(" {start}..{end}"));
            }
            fields.push(("Comment", text));
        }
        Ok(View::new().fields(fields))
    }

    /// Where in a referring document a backlink was found: its body, a
    /// frontmatter field (and the document it was reached through), or a
    /// review comment's own anchor.
    fn provenance(entry: &Backlink) -> String {
        match (&entry.field, &entry.via, entry.range_start) {
            (Some(field), Some(via), _) => format!("{field} via {via}"),
            (Some(field), None, _) => field.clone(),
            (None, _, Some(_)) => "body".to_string(),
            (None, _, None) => entry
                .found_in
                .clone()
                .unwrap_or_else(|| "anchor".to_string()),
        }
    }

    /// How coarsely an annotation is anchored, and why when it is coarser
    /// than its anchor: `range`, `file: drifted`, `commit, unverified`.
    fn level(entry: &Backlink) -> String {
        let mut text = entry.level.clone().unwrap_or_default();
        match (entry.reason.as_deref(), &entry.reason_note) {
            (Some("ineligible"), Some(note)) => text.push_str(&format!(": {note}")),
            (Some(reason), _) => text.push_str(&format!(": {reason}")),
            (None, _) => {}
        }
        if entry.unverified {
            text.push_str(", unverified");
        }
        text
    }

    /// `link.backlinks`: one row per referring document — its kind, which
    /// document (or review comment) it is, and where in it the reference was
    /// found — or, for a code location, one row per annotation with the
    /// annotated link and how coarsely it is anchored.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` is not a list of backlinks.
    pub fn backlinks(output: &Value) -> Result<View, serde_json::Error> {
        let entries: Vec<Backlink> = decode(output)?;
        let empty = Some("No backlinks found.".to_string());
        if entries.iter().any(|entry| entry.link.is_some()) {
            let rows = entries
                .iter()
                .map(|entry| {
                    vec![
                        entry.document.clone(),
                        provenance(entry),
                        entry.link.clone().unwrap_or_default(),
                        level(entry),
                    ]
                })
                .collect();
            return Ok(View::new().table(
                columns(&["Document", "Where", "Link", "Level"]),
                rows,
                empty,
            ));
        }
        let rows = entries
            .iter()
            .map(|entry| {
                vec![
                    entry.kind.clone(),
                    entry.document.clone(),
                    provenance(entry),
                ]
            })
            .collect();
        Ok(View::new().table(columns(&["Kind", "Document", "Where"]), rows, empty))
    }

    /// `migrate.links`: the documents respelled (or that would be) with the
    /// fields respelled in each, the `min_rdm_version` raise, and each bare
    /// reference left as written, with why, to respell by hand.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` is not a link migration.
    pub fn migrate(output: &Value) -> Result<View, serde_json::Error> {
        let migration: Migration = decode(output)?;
        let (rewrite, raise, leave) = if migration.dry_run {
            ("Would rewrite", "Would raise", "Would leave")
        } else {
            ("Rewrote", "Raised", "Left")
        };
        let mut view = View::new();
        if migration.documents.is_empty() {
            view = view.paragraph("No bare references to migrate.");
        } else {
            view = view
                .paragraph(format!(
                    "{rewrite} {} document(s):",
                    migration.documents.len()
                ))
                .list(
                    migration
                        .documents
                        .iter()
                        .map(|doc| format!("{} ({})", doc.path, doc.fields.join(", ")))
                        .collect(),
                );
        }
        if let Some(version) = migration.min_rdm_version {
            view = view.paragraph(format!("{raise} min_rdm_version in rdm.toml to {version}."));
        }
        if !migration.skipped.is_empty() {
            view = view
                .paragraph(format!(
                    "{leave} {} bare reference(s) as written, to edit by hand:",
                    migration.skipped.len()
                ))
                .list(
                    migration
                        .skipped
                        .iter()
                        .map(|skip| {
                            let why = match skip.reason.as_str() {
                                "alias" => "aliased",
                                "multi-line-block" => "multi-line block scalar",
                                other => other,
                            };
                            format!("{} {}: {:?} ({why})", skip.path, skip.field, skip.value)
                        })
                        .collect(),
                );
        }
        Ok(view)
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use rdm_host::NoSpell;
        use serde_json::json;

        fn finding(document: &str, extra: Value) -> Value {
            let mut finding = json!({ "document": document, "kind": "task" });
            for (key, value) in extra.as_object().unwrap() {
                finding[key] = value.clone();
            }
            finding
        }

        #[test]
        fn a_clean_check_says_every_link_resolves() {
            let text = check(&json!({
                "links_checked": 3, "code_links_checked": 1, "commit_links_checked": 0,
                "dangling": [], "diagnostics": [], "missing_at_rev": [], "unresolved_commits": [],
                "broken": false
            }))
            .unwrap()
            .text(&NoSpell);
            assert_eq!(
                text,
                "project: 3 link(s) checked (1 code link(s), 0 commit link(s)).\n\n\
                 All links resolve cleanly.\n"
            );
            let scoped = check(&json!({
                "on": "task/t", "links_checked": 1, "dangling": [], "diagnostics": [],
                "missing_at_rev": [], "unresolved_commits": [],
                "path_verification_skipped": "not inside a checkout"
            }))
            .unwrap()
            .text(&NoSpell);
            assert!(scoped.starts_with("task/t: 1 link(s) checked"), "{scoped}");
            assert!(
                scoped.ends_with("Note: path verification skipped: not inside a checkout\n"),
                "{scoped}"
            );
        }

        #[test]
        fn a_broken_check_lists_each_kind_of_finding_under_its_heading() {
            let view = check(&json!({
                "links_checked": 4,
                "dangling": [finding("task/a", json!({ "uri": "rdm:task/gone", "target": "task/gone" }))],
                "diagnostics": [finding("task/b", json!({ "uri": "rdm:foo/bar", "error": "unknown kind" }))],
                "missing_at_rev": [finding("task/c", json!({ "path": "src/x.rs", "rev": "abc" }))],
                "missing_headings": [finding("task/d", json!({ "path": "docs/g.md", "heading": "setup", "rev": "abc" }))],
                "unresolved_commits": [finding("review/r1", json!({ "uri": "rdm:src@dead", "rev": "dead", "field": "applied_commit" }))],
            }))
            .unwrap();
            let text = view.text(&NoSpell);
            for expected in [
                "## Dangling links",
                "task/a    rdm:task/gone  task/gone",
                "## Parse errors",
                "unknown kind",
                "## Missing at revision",
                "src/x.rs",
                "## Missing headings",
                "task/d    docs/g.md  setup    abc",
                "## Unresolved commits (reported, not failing)",
                "review/r1 [applied_commit]",
                "4 problem(s) found.",
            ] {
                assert!(text.contains(expected), "{expected:?} not in\n{text}");
            }
            // An unresolved commit alone is no problem.
            let text = check(&json!({
                "links_checked": 1, "dangling": [], "diagnostics": [], "missing_at_rev": [],
                "unresolved_commits": [finding("task/a", json!({ "uri": "rdm:src@dead", "rev": "dead" }))],
            }))
            .unwrap()
            .text(&NoSpell);
            assert!(text.contains("## Unresolved commits"), "{text}");
            assert!(text.contains("All links resolve cleanly."), "{text}");
        }

        #[test]
        fn a_list_is_one_row_per_link_and_says_when_there_are_none() {
            let text = list(&json!([
                { "uri": "rdm:task/a", "kind": "item", "path": "projects/p/tasks/a.md", "exists": true },
                { "uri": "rdm:src/x.rs@abc#L2-L4", "kind": "code", "path": "x.rs", "rev": "abc",
                  "line": 2, "end_line": 4, "web_url": "https://w/x" },
                { "uri": "rdm:src/g.md@abc#usage", "kind": "code", "path": "g.md", "rev": "abc",
                  "heading": "usage" },
                { "uri": "rdm:src@abc", "kind": "commit", "rev": "abc" },
                { "uri": "rdm:task/b", "kind": "broken", "reason": "no project" },
            ]))
            .unwrap()
            .text(&NoSpell);
            for expected in [
                "Link",
                "projects/p/tasks/a.md",
                "yes",
                "x.rs@abc#L2-L4 (https://w/x)",
                " g.md@abc#usage",
                "commit abc",
                "unresolved (no project)",
            ] {
                assert!(text.contains(expected), "{expected:?} not in\n{text}");
            }
            assert_eq!(
                list(&json!([])).unwrap().text(&NoSpell),
                "No outgoing links.\n"
            );
        }

        #[test]
        fn a_resolved_review_link_names_what_is_reviewed_and_its_comment() {
            let text = resolve(&json!({
                "kind": "item", "path": "projects/p/reviews/r1.md", "exists": true,
                "reviewed": "task/t",
                "comment": { "id": 2, "resolution": { "state": "resolved", "range_start": 8, "range_end": 22 } }
            }))
            .unwrap()
            .text(&NoSpell);
            assert_eq!(
                text,
                "Kind: item\nPath: projects/p/reviews/r1.md\nExists: yes\nReviews: task/t\n\
                 Comment: 2: resolved 8..22\n"
            );
            let code = resolve(&json!({ "kind": "code", "path": "a.rs", "rev": "abc", "line": 5 }))
                .unwrap()
                .text(&NoSpell);
            assert_eq!(code, "Kind: code\nPath: a.rs\nRev: abc\nLines: L5\n");
            let heading = resolve(&json!({ "kind": "code", "path": "g.md", "heading": "usage" }))
                .unwrap()
                .text(&NoSpell);
            assert_eq!(heading, "Kind: code\nPath: g.md\nHeading: usage\n");
        }

        #[test]
        fn backlinks_name_each_document_and_where_it_refers() {
            let text = backlinks(&json!([
                { "document": "task/a", "kind": "task", "task": "a", "range_start": 1, "range_end": 9 },
                { "document": "plan/p", "kind": "plan", "plan": "p", "field": "implements" },
                { "document": "review/r1", "kind": "review", "id": "r1", "field": "implements", "via": "rdm:plan/p" },
            ]))
            .unwrap()
            .text(&NoSpell);
            for expected in ["task/a", "body", "plan/p", "implements via rdm:plan/p"] {
                assert!(text.contains(expected), "{expected:?} not in\n{text}");
            }
            assert_eq!(
                backlinks(&json!([])).unwrap().text(&NoSpell),
                "No backlinks found.\n"
            );
            let code = backlinks(&json!([
                { "document": "review/r1#comment-1", "kind": "review", "id": "r1", "comment": 1,
                  "found_in": "anchor", "link": "rdm:src/a.rs@abc", "level": "file",
                  "reason": "drifted", "unverified": true },
            ]))
            .unwrap()
            .text(&NoSpell);
            for expected in [
                "review/r1#comment-1",
                "anchor",
                "rdm:src/a.rs@abc",
                "file: drifted, unverified",
            ] {
                assert!(code.contains(expected), "{expected:?} not in\n{code}");
            }
        }

        #[test]
        fn a_migration_lists_what_it_rewrote_and_left() {
            let text = migrate(&json!({
                "dry_run": true,
                "documents": [{ "path": "projects/p/roadmaps/r/roadmap.md", "fields": ["phases"] }],
                "min_rdm_version": "1.2.0",
                "skipped": [{ "path": "projects/p/plans/x.md", "field": "implements", "value": "task/t",
                              "reason": "alias", "project": "p", "kind": "plan", "id": "x" }],
            }))
            .unwrap()
            .text(&NoSpell);
            assert_eq!(
                text,
                "Would rewrite 1 document(s):\n\n\
                 projects/p/roadmaps/r/roadmap.md (phases)\n\n\
                 Would raise min_rdm_version in rdm.toml to 1.2.0.\n\n\
                 Would leave 1 bare reference(s) as written, to edit by hand:\n\n\
                 projects/p/plans/x.md implements: \"task/t\" (aliased)\n"
            );
            assert_eq!(
                migrate(&json!({ "dry_run": false, "documents": [], "min_rdm_version": null, "skipped": [] }))
                    .unwrap()
                    .text(&NoSpell),
                "No bare references to migrate.\n"
            );
        }
    }
}
