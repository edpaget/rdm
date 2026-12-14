//! Plan rendering: `rdm plan show` and `rdm plan list` in the terminal and
//! Markdown flavors, built on [`rdm_core::display`]'s document builder.

use rdm_core::ast;
use rdm_core::display::{RenderFlavor, header_cells, meta_bullet};
use rdm_core::document::Document;
use rdm_core::model::{Plan, Review};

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
    reviews: &[(String, Document<Review>)],
    change_reviews: &[(String, Document<Review>)],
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
fn reviews_label(reviews: &[(String, Document<Review>)]) -> Option<String> {
    if reviews.is_empty() {
        return None;
    }
    Some(
        reviews
            .iter()
            .map(|(id, rd)| match rd.frontmatter.verdict {
                Some(v) => format!("{id} ({}/{v})", rd.frontmatter.state),
                None => format!("{id} ({})", rd.frontmatter.state),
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
    reviews: &[(String, Document<Review>)],
    change_reviews: &[(String, Document<Review>)],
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
    reviews: &[(String, Document<Review>)],
    change_reviews: &[(String, Document<Review>)],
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

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{DateTime, NaiveDate};
    use rdm_core::item_ref::ItemRef;
    use rdm_core::model::{PlanStatus, ReviewState, ReviewTarget, Verdict};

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

    fn make_plan_review_doc(id: &str, plan_slug: &str) -> Document<Review> {
        Document {
            frontmatter: Review {
                id: id.to_string(),
                author: "reviewer".to_string(),
                target: ReviewTarget::Item(ItemRef::Plan {
                    slug: plan_slug.to_string(),
                }),
                state: ReviewState::Submitted,
                verdict: Some(Verdict::Approve),
                created: DateTime::from_timestamp(1_770_000_000, 0).unwrap(),
                submitted: Some(DateTime::from_timestamp(1_770_000_100, 0).unwrap()),
                created_commit: None,
                comments: Vec::new(),
                implements: None,
                change_branch: None,
                follows: None,
            },
            body: String::new(),
            unknown: rdm_core::document::UnknownKeys::default(),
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
        let reviews = vec![(
            "2026-07-01-1430-a1b2".to_string(),
            make_plan_review_doc("2026-07-01-1430-a1b2", "design-auth"),
        )];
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
        let change_reviews = vec![(
            "2026-09-01-0900-c0de".to_string(),
            make_plan_review_doc("2026-09-01-0900-c0de", "design-auth"),
        )];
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
        let change_reviews = vec![(
            "2026-09-01-0900-c0de".to_string(),
            make_plan_review_doc("2026-09-01-0900-c0de", "design-auth"),
        )];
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
