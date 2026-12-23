//! Plan rendering: the `rdm plan` commands' output described in the shared
//! rendering vocabulary.

/// The views of the plan commands: each operation's output described in
/// the shared rendering vocabulary ([`rdm_host::View`]), which the adapter
/// renders as text or markdown.
pub mod view {
    use rdm_extkit::with_contributed_fields;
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
        let mut view = View::new()
            .heading(1, plan.title)
            .fields(with_contributed_fields(fields, output));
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
        fn show_has_a_row_for_a_contributed_field() {
            let shown = show(&shown(json!({ "contributed": json!([{ "extension": "acme-dag", "field": "acme_weight", "value": 3, "problems": [{ "pointer": "", "problem": "too light" }] }]) }))).unwrap().text(&NoSpell);
            assert!(
                shown.contains("\nacme_weight (acme-dag): 3 (invalid: too light)\n"),
                "{shown}"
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
