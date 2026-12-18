//! The `plans` extension: the plan commands as host operations over
//! [`crate::ops`].

use crate::json;
use crate::model::PlanStatus;
use crate::ops::{CreatePlan, PlanFilter};
use rdm_core::model::ReviewTarget;
use rdm_core::ops::{BodyUpdate, TitleUpdate};
use rdm_extkit::Kit;
use rdm_extkit::schema::{array_of, boolean, enum_of, object, object_with, project, slug, string};
use rdm_host::{Extension, ExtensionError, Host, HostStore, Manifest, OperationSpec};
use serde::Deserialize;
use serde_json::{Value, json};

/// The built-in `plans` extension.
///
/// It offers the implementation-plan commands as host operations —
/// `plan.create`, `plan.show`, `plan.list`, `plan.update` and
/// `plan.delete` — over the same [`crate::ops`] functions the `rdm plan`
/// commands call, and `plan.apply-verdict`, which has no command: the
/// reviews extension calls it to set a plan's status from the verdict of
/// a review submitted on it ([`crate::ops::apply_verdict`]). Each operation runs them over a [`HostStore`], so every
/// read and write goes through the host. `plan.create`, `plan.show` and
/// `plan.list` return what the command prints with `--format json`;
/// `plan.update` returns the updated plan and `plan.delete` names what it
/// deleted, where the commands print a line of text.
#[derive(Debug, Default)]
pub struct PlansExtension;

impl PlansExtension {
    /// The extension's name.
    pub const NAME: &'static str = "plans";

    /// The extension.
    #[must_use]
    pub fn new() -> PlansExtension {
        PlansExtension
    }
}

const KIT: Kit = Kit::new(PlansExtension::NAME);

const STATUSES: &[&str] = &["draft", "approved", "changes-requested", "superseded"];
const VERDICTS: &[&str] = &["approve", "request-changes", "comment"];

/// The keys every plan (`plan show --format json`) carries.
fn plan_schema() -> Value {
    object_with(&[
        "slug",
        "project",
        "title",
        "status",
        "implements",
        "created",
        "body",
    ])
}

fn operations() -> Vec<OperationSpec> {
    let slug_hints = rdm_extkit::hints(&["slug"], None);
    vec![
        OperationSpec {
            name: "plan.create".to_string(),
            summary: "Create an implementation plan for a phase or task".to_string(),
            input: object(
                &["project", "slug", "implements"],
                json!({
                    "project": project(),
                    "slug": slug(),
                    "title": string(),
                    "implements": slug(),
                    "supersedes": slug(),
                    "body": string()
                }),
            ),
            output: plan_schema(),
            mutates: true,
            hints: rdm_extkit::hints(&["slug"], Some("body")),
            renders: Vec::new(),
            view: false,
        },
        OperationSpec {
            name: "plan.show".to_string(),
            summary: "Show a plan, with the reviews on it and of the code written against it"
                .to_string(),
            input: object(
                &["project", "slug"],
                json!({
                    "project": project(),
                    "slug": slug(),
                    "no_body": boolean(),
                    "at": slug()
                }),
            ),
            output: plan_schema(),
            mutates: false,
            hints: slug_hints.clone(),
            renders: Vec::new(),
            view: false,
        },
        OperationSpec {
            name: "plan.list".to_string(),
            summary: "List plans, by what they implement and by status".to_string(),
            input: object(
                &["project"],
                json!({
                    "project": project(),
                    "implements": slug(),
                    "status": enum_of(STATUSES)
                }),
            ),
            output: array_of(object_with(&["slug", "title", "status", "implements"])),
            mutates: false,
            hints: rdm_extkit::hints(&[], None),
            renders: Vec::new(),
            view: false,
        },
        OperationSpec {
            name: "plan.update".to_string(),
            summary: "Update a plan's title or body".to_string(),
            input: object(
                &["project", "slug"],
                json!({
                    "project": project(),
                    "slug": slug(),
                    "title": string(),
                    "body": string(),
                    "clear_body": boolean()
                }),
            ),
            output: plan_schema(),
            mutates: true,
            hints: slug_hints.clone(),
            renders: Vec::new(),
            view: false,
        },
        OperationSpec {
            name: "plan.delete".to_string(),
            summary: "Delete a plan; irreversible, so `force` must be set".to_string(),
            input: object(
                &["project", "slug"],
                json!({
                    "project": project(),
                    "slug": slug(),
                    "force": boolean()
                }),
            ),
            output: object_with(&["deleted"]),
            mutates: true,
            hints: slug_hints,
            renders: Vec::new(),
            view: false,
        },
        OperationSpec {
            name: "plan.apply-verdict".to_string(),
            summary: "Set a plan's status from the verdict of a review submitted on it".to_string(),
            input: object(
                &["project", "slug", "verdict"],
                json!({
                    "project": project(),
                    "slug": slug(),
                    "verdict": enum_of(VERDICTS)
                }),
            ),
            output: plan_schema(),
            mutates: true,
            hints: rdm_extkit::hints(&[], None),
            renders: Vec::new(),
            view: false,
        },
    ]
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateInput {
    project: String,
    slug: String,
    title: Option<String>,
    implements: String,
    supersedes: Option<String>,
    body: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ShowInput {
    project: String,
    slug: String,
    #[serde(default)]
    no_body: bool,
    at: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ListInput {
    project: String,
    implements: Option<String>,
    status: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UpdateInput {
    project: String,
    slug: String,
    title: Option<String>,
    body: Option<String>,
    #[serde(default)]
    clear_body: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ApplyVerdictInput {
    project: String,
    slug: String,
    verdict: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DeleteInput {
    project: String,
    slug: String,
    #[serde(default)]
    force: bool,
}

/// An item reference (`phase/<roadmap>/<stem-or-number>`, `task/<slug>`,
/// `plan/<slug>`) from input `field`, refused as the command refuses it.
fn item_ref(raw: &str, field: &str) -> Result<ReviewTarget, ExtensionError> {
    raw.parse::<ReviewTarget>().map_err(|e| {
        KIT.invalid_input(format!(
            "{field} '{raw}' is not a valid item reference ({e}) — pass \
             phase/<roadmap>/<stem-or-number>, task/<slug>, or plan/<slug>"
        ))
    })
}

impl Extension for PlansExtension {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        KIT.manifest(env!("CARGO_PKG_VERSION"), operations())
    }

    fn kinds(&self) -> Vec<rdm_core::kind::KindSpec> {
        vec![crate::kind::PLAN_KIND]
    }

    fn call(&mut self, op: &str, raw: Value, host: &mut dyn Host) -> Result<Value, ExtensionError> {
        let mut store = HostStore::new(host);
        match op {
            "plan.create" => {
                let CreateInput {
                    project,
                    slug,
                    title,
                    implements,
                    supersedes,
                    body,
                } = KIT.input(raw)?;
                let title = title.unwrap_or_else(|| slug.clone());
                let implements = item_ref(&implements, "implements")?;
                let supersedes = supersedes
                    .as_deref()
                    .map(|raw| item_ref(raw, "supersedes"))
                    .transpose()?;
                let doc = crate::ops::create_plan(
                    &mut store,
                    CreatePlan {
                        project: &project,
                        slug: &slug,
                        title: &title,
                        implements,
                        supersedes,
                        body: body.as_deref(),
                    },
                )
                .map_err(crate::Error::into_extension_error)?;
                KIT.output(json::plan_to_json(&slug, &doc, &[], None))
            }
            "plan.show" => {
                let ShowInput {
                    project,
                    slug,
                    no_body,
                    at,
                } = KIT.input(raw)?;
                let view =
                    crate::ops::plan_view(&mut store, &project, &slug, at.as_deref(), no_body)
                        .map_err(crate::Error::into_extension_error)?;
                KIT.output(view)
            }
            "plan.list" => {
                let ListInput {
                    project,
                    implements,
                    status,
                } = KIT.input(raw)?;
                let implements = implements
                    .as_deref()
                    .map(|raw| item_ref(raw, "implements"))
                    .transpose()?;
                let status = KIT.parse::<PlanStatus>(status)?;
                let all = crate::io::list_plans(&store, &project)
                    .map_err(crate::Error::into_extension_error)?;
                let filtered = crate::ops::filter_plans(
                    store.host_ref().kinds(),
                    &store,
                    &project,
                    all,
                    &PlanFilter { implements, status },
                )
                .map_err(crate::Error::into_extension_error)?;
                KIT.output(
                    filtered
                        .iter()
                        .map(|(slug, doc)| json::plan_summary_to_json(slug, doc))
                        .collect::<Vec<_>>(),
                )
            }
            "plan.update" => {
                let UpdateInput {
                    project,
                    slug,
                    title,
                    body,
                    clear_body,
                } = KIT.input(raw)?;
                let title = TitleUpdate::from_args(title);
                let body = BodyUpdate::from_args(body, clear_body).map_err(|e| KIT.core(e))?;
                let doc = crate::ops::update_plan(&mut store, &project, &slug, title, body)
                    .map_err(crate::Error::into_extension_error)?;
                KIT.output(json::plan_to_json(&slug, &doc, &[], None))
            }
            "plan.apply-verdict" => {
                let ApplyVerdictInput {
                    project,
                    slug,
                    verdict,
                } = KIT.input(raw)?;
                let verdict = verdict
                    .parse::<crate::ops::PlanVerdict>()
                    .map_err(|err| KIT.invalid_input(err.to_string()))?;
                let doc = crate::ops::apply_verdict(&mut store, &project, &slug, verdict)
                    .map_err(crate::Error::into_extension_error)?;
                KIT.output(json::plan_to_json(&slug, &doc, &[], None))
            }
            "plan.delete" => {
                let DeleteInput {
                    project,
                    slug,
                    force,
                } = KIT.input(raw)?;
                if !force {
                    return Err(KIT.invalid_input(format!(
                        "deleting a plan is irreversible — pass force to confirm deletion of \
                         '{slug}'"
                    )));
                }
                crate::ops::delete_plan(&mut store, &project, &slug)
                    .map_err(crate::Error::into_extension_error)?;
                Ok(json!({ "deleted": format!("plan/{slug}") }))
            }
            other => Err(KIT.unknown_operation(other)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_manifest_registers() {
        let kinds = rdm_core::vocabulary::base_registry();
        let host = rdm_host::ExtensionHost::builder(kinds)
            .extension(Box::new(PlansExtension::new()))
            .build();
        assert!(host.refusals().is_empty(), "{:?}", host.refusals());
        for op in [
            "plan.create",
            "plan.show",
            "plan.list",
            "plan.update",
            "plan.delete",
            "plan.apply-verdict",
        ] {
            assert_eq!(host.operation(op).map(|(ext, _)| ext), Some("plans"));
        }
    }
}
