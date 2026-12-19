//! Plan rendering: `rdm plan show` and `rdm plan list` in the terminal and
//! Markdown flavors, built on [`rdm_core::display`]'s document builder.

use crate::model::Plan;
use rdm_core::ast;
use rdm_core::display::{RenderFlavor, header_cells, meta_bullet};
use rdm_core::document::Document;
use rdm_extkit::items::ReviewRecord;

/// Builds a single plan detail document.
///
/// `reviews` is the list of reviews targeting the plan, rendered as a
/// `Reviews:` metadata line (omitted when empty), plus a separate `Change
/// reviews:` line for the code reviews implementing this plan — the two
/// lists answer different questions and are never merged.
fn build_plan_detail(
    slug: &str,
    doc: &Document<Plan>,
    revision: Option<&str>,
    reviews: &[ReviewRecord],
    change_reviews: &[ReviewRecord],
    flavor: RenderFlavor,
) -> ast::Document {
    let fm = &doc.frontmatter;
    let mut d = ast::Document::new();
    d.heading(1, &fm.title);
    d.push(ast::Block::BlankLine);

    let implements = format!("rdm:{}", fm.implements.label());
    let supersedes = fm.supersedes.as_ref().map(|r| format!("rdm:{}", r.label()));
    let change_reviews_label = reviews_label(change_reviews);
    let reviews_label = reviews_label(reviews);

    match flavor {
        RenderFlavor::Markdown => {
            let mut items = vec![meta_bullet("Slug", slug)];
            if let Some(sha) = revision {
                items.push(meta_bullet("Revision", sha));
            }
            items.push(meta_bullet("Status", &fm.status.to_string()));
            items.push(meta_bullet("Implements", &implements));
            if let Some(sup) = &supersedes {
                items.push(meta_bullet("Supersedes", sup));
            }
            items.push(meta_bullet("Created", &fm.created.to_string()));
            items.push(meta_bullet("Updated", &fm.updated.to_string()));
            if let Some(label) = &reviews_label {
                items.push(meta_bullet("Reviews", label));
            }
            if let Some(label) = &change_reviews_label {
                items.push(meta_bullet("Change reviews", label));
            }
            d.push(ast::Block::UnorderedList { items });
        }
        RenderFlavor::Terminal => {
            d.paragraph(&format!("Slug: {slug}"));
            if let Some(sha) = revision {
                d.paragraph(&format!("Revision: {sha}"));
            }
            d.paragraph(&format!("Status: {}", fm.status));
            d.paragraph(&format!("Implements: {implements}"));
            if let Some(sup) = &supersedes {
                d.paragraph(&format!("Supersedes: {sup}"));
            }
            d.paragraph(&format!("Created: {}", fm.created));
            d.paragraph(&format!("Updated: {}", fm.updated));
            if let Some(label) = &reviews_label {
                d.paragraph(&format!("Reviews: {label}"));
            }
            if let Some(label) = &change_reviews_label {
                d.paragraph(&format!("Change reviews: {label}"));
            }
        }
    }

    if !doc.body.is_empty() {
        d.push(ast::Block::BlankLine);
        d.raw(&doc.body);
    }

    d
}

/// Renders a `Reviews:`/`Change reviews:` metadata value — `id
/// (state[/verdict])`, comma-joined — or `None` when the list is empty.
fn reviews_label(reviews: &[ReviewRecord]) -> Option<String> {
    if reviews.is_empty() {
        return None;
    }
    Some(
        reviews
            .iter()
            .map(|review| match &review.verdict {
                Some(v) => format!("{} ({}/{v})", review.id, review.state),
                None => format!("{} ({})", review.id, review.state),
            })
            .collect::<Vec<_>>()
            .join(", "),
    )
}

/// Formats a single plan detail view.
#[must_use]
pub fn format_plan_detail(
    slug: &str,
    doc: &Document<Plan>,
    revision: Option<&str>,
    reviews: &[ReviewRecord],
    change_reviews: &[ReviewRecord],
) -> String {
    build_plan_detail(
        slug,
        doc,
        revision,
        reviews,
        change_reviews,
        RenderFlavor::Terminal,
    )
    .to_string()
}

/// Formats a single plan detail as Markdown with heading, bullet metadata,
/// and body.
#[must_use]
pub fn format_plan_detail_md(
    slug: &str,
    doc: &Document<Plan>,
    revision: Option<&str>,
    reviews: &[ReviewRecord],
    change_reviews: &[ReviewRecord],
) -> String {
    build_plan_detail(
        slug,
        doc,
        revision,
        reviews,
        change_reviews,
        RenderFlavor::Markdown,
    )
    .to_string()
}

/// Builds a plan list document (table of slug, title, status, implements).
fn build_plan_list(plans: &[(String, Document<Plan>)], flavor: RenderFlavor) -> ast::Document {
    let mut d = ast::Document::new();
    if plans.is_empty() {
        d.paragraph("No plans found.");
        return d;
    }
    if flavor == RenderFlavor::Markdown {
        d.heading(2, "Plans");
        d.push(ast::Block::BlankLine);
    }
    let rows = plans
        .iter()
        .map(|(slug, pd)| {
            let fm = &pd.frontmatter;
            vec![
                vec![ast::Inline::Text(slug.clone())],
                vec![ast::Inline::Text(fm.title.clone())],
                vec![ast::Inline::Text(fm.status.to_string())],
                vec![ast::Inline::Text(format!("rdm:{}", fm.implements.label()))],
            ]
        })
        .collect();
    d.push(ast::Block::Table {
        headers: header_cells(&["Slug", "Title", "Status", "Implements"]),
        rows,
        aligns: vec![],
    });
    d
}

/// Formats a list of plans as a table with slug, title, status, and
/// implements columns.
#[must_use]
pub fn format_plan_list(plans: &[(String, Document<Plan>)]) -> String {
    build_plan_list(plans, RenderFlavor::Terminal).to_string()
}

/// Formats a list of plans as a Markdown table under a `## Plans` heading.
#[must_use]
pub fn format_plan_list_md(plans: &[(String, Document<Plan>)]) -> String {
    build_plan_list(plans, RenderFlavor::Markdown).to_string()
}

/// The views of the plan commands: each operation's output described in
/// the shared rendering vocabulary ([`rdm_host::View`]), which the adapter
/// renders as text or markdown.
pub mod view {
    use rdm_host::{NextStep, View};
    use serde::Deserialize;
    use serde_json::{Value, json};

    /// A review on a plan, or of the code written against it, as the plan's
    /// output lists it.
    #[derive(Deserialize)]
    struct ReviewRef {
        id: String,
        state: String,
        #[serde(default)]
        verdict: Option<String>,
    }

    /// What `plan.show` returns — and every operation that returns the plan
    /// it wrote — as far as a view reads it.
    #[derive(Deserialize)]
    struct Shown {
        slug: String,
        project: String,
        title: String,
        status: String,
        implements: String,
        #[serde(default)]
        supersedes: Option<String>,
        created: String,
        #[serde(default)]
        updated: Option<String>,
        #[serde(default)]
        body: String,
        #[serde(default)]
        reviews: Vec<ReviewRef>,
        #[serde(default)]
        change_reviews: Vec<ReviewRef>,
        #[serde(default)]
        revision: Option<String>,
    }

    /// One row of `plan.list`.
    #[derive(Deserialize)]
    struct Summary {
        slug: String,
        title: String,
        status: String,
        implements: String,
    }

    fn plan(output: &Value) -> Result<Shown, serde_json::Error> {
        serde_json::from_value(output.clone())
    }

    /// `reviews` as one field value — `id (state[/verdict])`, comma-joined
    /// — or `None` when there are none.
    fn reviews_label(reviews: &[ReviewRef]) -> Option<String> {
        if reviews.is_empty() {
            return None;
        }
        Some(
            reviews
                .iter()
                .map(|review| match &review.verdict {
                    Some(verdict) => format!("{} ({}/{verdict})", review.id, review.state),
                    None => format!("{} ({})", review.id, review.state),
                })
                .collect::<Vec<_>>()
                .join(", "),
        )
    }

    /// `plan.show`: the title, the metadata fields present — the reviews on
    /// the plan and the change reviews of the code written against it as
    /// two fields — and the body when there is one.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` is not a plan.
    pub fn show(output: &Value) -> Result<View, serde_json::Error> {
        let plan = plan(output)?;
        let mut fields = vec![("Slug", plan.slug)];
        if let Some(revision) = plan.revision {
            fields.push(("Revision", revision));
        }
        fields.push(("Status", plan.status));
        fields.push(("Implements", plan.implements));
        if let Some(supersedes) = plan.supersedes {
            fields.push(("Supersedes", supersedes));
        }
        fields.push(("Created", plan.created));
        if let Some(updated) = plan.updated {
            fields.push(("Updated", updated));
        }
        if let Some(label) = reviews_label(&plan.reviews) {
            fields.push(("Reviews", label));
        }
        if let Some(label) = reviews_label(&plan.change_reviews) {
            fields.push(("Change reviews", label));
        }
        let mut view = View::new().heading(1, plan.title).fields(fields);
        if !plan.body.is_empty() {
            view = view.body(plan.body);
        }
        Ok(view)
    }

    /// `plan.list`: a table of slug, title, status and what each plan
    /// implements.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` is not a plan list.
    pub fn list(output: &Value) -> Result<View, serde_json::Error> {
        let plans: Vec<Summary> = serde_json::from_value(output.clone())?;
        Ok(View::new().table(
            ["Slug", "Title", "Status", "Implements"]
                .into_iter()
                .map(str::to_string)
                .collect(),
            plans
                .into_iter()
                .map(|plan| vec![plan.slug, plan.title, plan.status, plan.implements])
                .collect(),
            Some("No plans found.".to_string()),
        ))
    }

    /// `plan.create`: what was created, and how to show it.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` is not a plan.
    pub fn create(output: &Value) -> Result<View, serde_json::Error> {
        let plan = plan(output)?;
        Ok(View::new()
            .paragraph(format!(
                "Created plan '{}' in project '{}'.",
                plan.slug, plan.project
            ))
            .hint(
                format!("show it with `rdm plan show {}`", plan.slug),
                Some(NextStep {
                    op: "plan.show".to_string(),
                    input: json!({ "project": plan.project, "slug": plan.slug }),
                }),
            ))
    }

    /// `plan.update`: which plan was updated, and its status, which only
    /// reviews set.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` is not a plan.
    pub fn update(output: &Value) -> Result<View, serde_json::Error> {
        let plan = plan(output)?;
        Ok(View::new().paragraph(format!(
            "Updated plan '{}' → status: {} (derived from reviews)",
            plan.slug, plan.status
        )))
    }

    /// `plan.delete`: the plan it names — `{deleted: "plan/<slug>"}`.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` names no deleted document.
    pub fn delete(output: &Value) -> Result<View, serde_json::Error> {
        let named: String = serde_json::from_value(output["deleted"].clone())?;
        let slug = named.strip_prefix("plan/").unwrap_or(&named);
        Ok(View::new().paragraph(format!("Deleted plan '{slug}'.")))
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use rdm_host::view::NoSpell;

        fn shown(extra: Value) -> Value {
            let mut plan = json!({
                "slug": "design-auth",
                "project": "fbm",
                "title": "Design auth",
                "status": "approved",
                "implements": "rdm:phase/auth/phase-1-design",
                "created": "2026-03-15",
                "updated": "2026-03-16",
                "body": ""
            });
            plan.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            plan
        }

        #[test]
        fn show_lists_the_fields_present_and_the_body_when_there_is_one() {
            let bare = show(&shown(json!({}))).unwrap().text(&NoSpell);
            assert_eq!(
                bare,
                "# Design auth\n\nSlug: design-auth\nStatus: approved\n\
                 Implements: rdm:phase/auth/phase-1-design\nCreated: 2026-03-15\n\
                 Updated: 2026-03-16\n"
            );
            let full = show(&shown(json!({
                "revision": "abc123",
                "supersedes": "rdm:plan/design-auth-v0",
                "body": "Plan body.",
                "reviews": [
                    { "id": "r1", "author": "a", "state": "submitted", "verdict": "approve" },
                    { "id": "r2", "author": "a", "state": "draft" }
                ],
                "change_reviews": [
                    { "id": "c1", "head": "abc", "state": "submitted", "verdict": "comment" }
                ]
            })))
            .unwrap()
            .markdown(&NoSpell);
            assert_eq!(
                full,
                "# Design auth\n\n- **Slug:** design-auth\n- **Revision:** abc123\n\
                 - **Status:** approved\n- **Implements:** rdm:phase/auth/phase-1-design\n\
                 - **Supersedes:** rdm:plan/design-auth-v0\n- **Created:** 2026-03-15\n\
                 - **Updated:** 2026-03-16\n- **Reviews:** r1 (submitted/approve), r2 (draft)\n\
                 - **Change reviews:** c1 (submitted/comment)\n\nPlan body.\n"
            );
        }

        #[test]
        fn list_is_a_table_or_says_there_are_none() {
            let listed = list(&json!([{
                "slug": "design-auth",
                "title": "Design auth",
                "status": "draft",
                "implements": "rdm:task/fix-login",
                "created": "2026-03-15",
                "updated": "2026-03-15"
            }]))
            .unwrap()
            .text(&NoSpell);
            assert_eq!(
                listed,
                "Slug         Title        Status  Implements\n\
                 design-auth  Design auth  draft   rdm:task/fix-login\n"
            );
            assert_eq!(
                list(&json!([])).unwrap().text(&NoSpell),
                "No plans found.\n"
            );
        }

        #[test]
        fn each_write_says_what_it_wrote() {
            let created = create(&shown(json!({}))).unwrap();
            assert_eq!(
                created.text(&NoSpell),
                "Created plan 'design-auth' in project 'fbm'.\n\n\
                 Hint: show it with `rdm plan show design-auth`\n"
            );
            let rdm_host::Block::Hint { next, .. } = &created.blocks[1] else {
                panic!("{created:?}");
            };
            assert_eq!(
                next.as_ref()
                    .map(|next| (next.op.as_str(), next.input.clone())),
                Some((
                    "plan.show",
                    json!({ "project": "fbm", "slug": "design-auth" })
                ))
            );
            assert_eq!(
                update(&shown(json!({}))).unwrap().text(&NoSpell),
                "Updated plan 'design-auth' → status: approved (derived from reviews)\n"
            );
            assert_eq!(
                delete(&json!({ "deleted": "plan/design-auth" }))
                    .unwrap()
                    .text(&NoSpell),
                "Deleted plan 'design-auth'.\n"
            );
            assert!(delete(&json!({})).is_err());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::PlanStatus;
    use chrono::{DateTime, NaiveDate};
    use rdm_core::item_ref::ItemRef;
    use rdm_core::model::ReviewTarget;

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

    fn make_plan_review_doc(id: &str, plan_slug: &str) -> ReviewRecord {
        ReviewRecord {
            id: id.to_string(),
            author: "reviewer".to_string(),
            target: ReviewTarget::Item(ItemRef::Plan {
                slug: plan_slug.to_string(),
            }),
            state: "submitted".to_string(),
            verdict: Some("approve".to_string()),
            submitted: Some(DateTime::from_timestamp(1_770_000_100, 0).unwrap()),
            implements: None,
            follows: None,
            body: String::new(),
            comments: Vec::new(),
        }
    }

    #[test]
    fn plan_detail_md_renders_metadata_bullets_and_body() {
        let doc = make_plan_doc(
            "design-auth",
            "Design auth",
            PlanStatus::Approved,
            ItemRef::Phase {
                roadmap: "auth".to_string(),
                stem: "phase-1-design".to_string(),
            },
            Some(ItemRef::Plan {
                slug: "design-auth-v0".to_string(),
            }),
        );
        let md = format_plan_detail_md("design-auth", &doc, None, &[], &[]);
        assert!(md.starts_with("# Design auth"), "{md}");
        assert!(md.contains("- **Slug:** design-auth"), "{md}");
        assert!(md.contains("- **Status:** approved"), "{md}");
        assert!(
            md.contains("- **Implements:** rdm:phase/auth/phase-1-design"),
            "{md}"
        );
        assert!(
            md.contains("- **Supersedes:** rdm:plan/design-auth-v0"),
            "{md}"
        );
        assert!(md.contains("- **Created:** 2026-03-15"), "{md}");
        assert!(md.contains("- **Updated:** 2026-03-16"), "{md}");
        // No reviews passed, so the bullet is omitted entirely.
        assert!(!md.contains("**Reviews:**"), "{md}");
        assert!(md.contains("Plan body."), "{md}");
    }

    #[test]
    fn plan_detail_md_omits_supersedes_and_renders_reviews() {
        let doc = make_plan_doc(
            "design-auth",
            "Design auth",
            PlanStatus::Draft,
            ItemRef::Task {
                slug: "fix-login".to_string(),
            },
            None,
        );
        let reviews = vec![make_plan_review_doc("2026-07-01-1430-a1b2", "design-auth")];
        let md = format_plan_detail_md("design-auth", &doc, None, &reviews, &[]);
        assert!(!md.contains("**Supersedes:**"), "{md}");
        assert!(md.contains("- **Implements:** rdm:task/fix-login"), "{md}");
        assert!(
            md.contains("- **Reviews:** 2026-07-01-1430-a1b2 (submitted/approve)"),
            "{md}"
        );
    }

    #[test]
    fn plan_detail_md_renders_change_reviews_and_implements() {
        let doc = make_plan_doc(
            "design-auth",
            "Design auth",
            PlanStatus::Approved,
            ItemRef::Phase {
                roadmap: "auth".to_string(),
                stem: "phase-1-design".to_string(),
            },
            None,
        );
        let change_reviews = vec![make_plan_review_doc("2026-09-01-0900-c0de", "design-auth")];
        let md = format_plan_detail_md("design-auth", &doc, None, &[], &change_reviews);
        // Implements still renders correctly alongside a populated
        // change_reviews list — the two bullets coexist, they are not
        // mutually exclusive.
        assert!(
            md.contains("- **Implements:** rdm:phase/auth/phase-1-design"),
            "{md}"
        );
        assert!(
            md.contains("- **Change reviews:** 2026-09-01-0900-c0de (submitted/approve)"),
            "{md}"
        );
    }

    #[test]
    fn plan_detail_renders_revision_when_given() {
        let doc = make_plan_doc(
            "design-auth",
            "Design auth",
            PlanStatus::Draft,
            ItemRef::Task {
                slug: "fix-login".to_string(),
            },
            None,
        );
        let term = format_plan_detail("design-auth", &doc, Some("abc123"), &[], &[]);
        assert!(term.contains("Revision: abc123"), "{term}");
        let md = format_plan_detail_md("design-auth", &doc, Some("abc123"), &[], &[]);
        assert!(md.contains("**Revision:** abc123"), "{md}");
        let none = format_plan_detail("design-auth", &doc, None, &[], &[]);
        assert!(!none.contains("Revision:"), "{none}");
    }

    #[test]
    fn plan_detail_renders_change_reviews_terminal() {
        let doc = make_plan_doc(
            "design-auth",
            "Design auth",
            PlanStatus::Draft,
            ItemRef::Task {
                slug: "fix-login".to_string(),
            },
            None,
        );
        // Empty change_reviews: the line is omitted entirely.
        let empty = format_plan_detail("design-auth", &doc, None, &[], &[]);
        assert!(!empty.contains("Change reviews:"), "{empty}");

        // Non-empty change_reviews: the line renders alongside Implements.
        let change_reviews = vec![make_plan_review_doc("2026-09-01-0900-c0de", "design-auth")];
        let non_empty = format_plan_detail("design-auth", &doc, None, &[], &change_reviews);
        assert!(
            non_empty.contains("Implements: rdm:task/fix-login"),
            "{non_empty}"
        );
        assert!(
            non_empty.contains("Change reviews: 2026-09-01-0900-c0de (submitted/approve)"),
            "{non_empty}"
        );
    }

    #[test]
    fn plan_list_md_renders_a_table_under_a_heading() {
        let plans = vec![
            (
                "design-auth".to_string(),
                make_plan_doc(
                    "design-auth",
                    "Design auth",
                    PlanStatus::Approved,
                    ItemRef::Task {
                        slug: "fix-login".to_string(),
                    },
                    None,
                ),
            ),
            (
                "design-search".to_string(),
                make_plan_doc(
                    "design-search",
                    "Design search",
                    PlanStatus::Draft,
                    ItemRef::Phase {
                        roadmap: "search".to_string(),
                        stem: "phase-2-index".to_string(),
                    },
                    None,
                ),
            ),
        ];
        let md = format_plan_list_md(&plans);
        assert!(md.contains("## Plans"), "{md}");
        // Column order must stay slug, title, status, implements.
        let header = md
            .lines()
            .find(|l| l.contains("Slug"))
            .unwrap_or_else(|| panic!("no header row in:\n{md}"));
        let cols: Vec<&str> = header.trim_matches('|').split('|').map(str::trim).collect();
        assert_eq!(cols, vec!["Slug", "Title", "Status", "Implements"], "{md}");
        assert!(md.contains("rdm:task/fix-login"), "{md}");
        assert!(md.contains("rdm:phase/search/phase-2-index"), "{md}");
        assert!(md.contains("approved"), "{md}");
        assert!(md.contains("draft"), "{md}");
    }

    #[test]
    fn plan_list_md_reports_the_empty_case() {
        let md = format_plan_list_md(&[]);
        assert!(md.contains("No plans found."), "{md}");
        assert!(!md.contains("## Plans"), "{md}");
    }
}
