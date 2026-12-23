//! The `plans` extension: the plan commands as host operations over
//! [`crate::ops`].

use crate::json;
use crate::model::PlanStatus;
use crate::ops::{CreatePlan, PlanFilter};
use rdm_core::model::ReviewTarget;
use rdm_core::ops::{BodyUpdate, TitleUpdate};
use rdm_extkit::Kit;
use rdm_extkit::schema::{
    array_of, boolean, described, enum_of, object, object_with, project, slug, string,
    with_contributed,
};
use rdm_host::{
    AdapterFlag, AdapterHints, BodyInput, CommandHint, Extension, ExtensionError, Host, HostStore,
    Manifest, OperationSpec, View, ViewRequest,
};
use rdm_kernel::kind::DocRef;
use serde::Deserialize;
use serde_json::{Value, json};

/// The built-in `plans` extension.
///
/// Its operations `plan.create`, `plan.show`, `plan.list`, `plan.update`
/// and `plan.delete` are the `rdm plan` commands, generated from their
/// specs and printed through their views ([`crate::display::view`]), over
/// the [`crate::ops`] functions; `plan.apply-verdict` has no command: the
/// reviews extension calls it to set a plan's status from the verdict of a
/// review submitted on it ([`crate::ops::apply_verdict`]). Each operation
/// runs over a [`HostStore`], so every read and write goes through the
/// host. `plan.create`, `plan.show`, `plan.update` and `plan.apply-verdict`
/// return the plan, `plan.list` the plans' summaries and `plan.delete`
/// names what it deleted.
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

/// The keys every plan (`plan show --format json`) carries, and the ones it
/// may: `body` is the property `plan show --numbered` prints.
fn plan_schema() -> Value {
    json!({
        "type": "object",
        "required": ["slug", "project", "title", "status", "implements", "created", "body"],
        "properties": {
            "slug": string(),
            "project": string(),
            "title": string(),
            "status": enum_of(STATUSES),
            "implements": string(),
            "supersedes": string(),
            "created": string(),
            "updated": string(),
            "body": string(),
            "reviews": array_of(json!({ "type": "object" })),
            "change_reviews": array_of(json!({ "type": "object" })),
            "revision": string()
        }
    })
}

struct Op {
    name: &'static str,
    summary: &'static str,
    required: &'static [&'static str],
    properties: Value,
    output: Value,
    mutates: bool,
    hints: AdapterHints,
}

/// `op`'s spec. An operation that is a command describes its output in the
/// shared rendering vocabulary ([`PlansExtension::view`]).
fn spec(op: Op) -> OperationSpec {
    OperationSpec {
        name: op.name.to_string(),
        summary: op.summary.to_string(),
        input: object(op.required, op.properties),
        output: op.output,
        mutates: op.mutates,
        view: op.hints.command.is_some(),
        hints: op.hints,
        renders: Vec::new(),
    }
}

/// The hints of an `rdm plan <verb>` command: placed as `plan <verb>`, its
/// `project` resolved as every command resolves one, and `positional` in
/// order.
fn command(positional: &[&str]) -> AdapterHints {
    AdapterHints::default()
        .positional(positional)
        .project("project")
        .command(CommandHint::default())
}

/// The help of `--no-edit` on a command whose body is never edited.
const NO_EDIT_HELP: &str = "Suppress interactive editor for body content";

/// The help of `--numbered` on `plan show`.
const NUMBERED_HELP: &str = "Print only the body, each line prefixed with its 1-based number \
(`cat -n` style: the number right-aligned in 6 columns, a tab, then the line) — the numbering \
`review comment --line` anchors to. Composes with `--at`; refused with `--format json`/`table`";

/// The help of the `--implements` filter and reference.
const IMPLEMENTS_HELP: &str =
    "The phase or task this plan implements: `phase/<roadmap>/<stem-or-number>` or `task/<slug>`";

#[allow(clippy::too_many_lines)]
fn operations() -> Vec<OperationSpec> {
    let project_property = |description: &str| described(project(), description);
    [
        Op {
            name: "plan.create",
            summary: "Create an implementation plan for a phase or task",
            required: &["project", "slug", "implements"],
            properties: json!({
                "project": project_property("Project to create the plan in"),
                "slug": described(slug(), "Plan slug"),
                "title": described(string(), "Human-readable title"),
                "implements": described(slug(), IMPLEMENTS_HELP),
                "supersedes": described(
                    slug(),
                    "An earlier plan this one replaces (`plan/<slug>`). Creating this plan \
                     marks the named one `superseded`"
                ),
                "body": described(
                    string(),
                    "Body content for the plan. Accepts any text verbatim (backticks, \
                     em-dashes, other Unicode/punctuation included) and always takes \
                     precedence over stdin — stdin is never read once this is set"
                )
            }),
            output: plan_schema(),
            mutates: true,
            hints: command(&["slug"])
                .body("body", BodyInput::Editor)
                .command(CommandHint::default().group_about("Manage implementation plans")),
        },
        Op {
            name: "plan.show",
            summary: "Show a plan, with the reviews on it and of the code written against it",
            required: &["project", "slug"],
            properties: json!({
                "project": project_property("Project the plan belongs to"),
                "slug": described(slug(), "Plan slug"),
                "no_body": described(boolean(), "Suppress body content in output"),
                "at": described(slug(), "Read the body as it was at a specific git revision")
            }),
            output: with_contributed(plan_schema()),
            mutates: false,
            hints: command(&["slug"])
                .adapter_flag(AdapterFlag::numbered(
                    "numbered",
                    "body",
                    Some(NUMBERED_HELP),
                ))
                .conflict("numbered", "no_body"),
        },
        Op {
            name: "plan.list",
            summary: "List plans, by what they implement and by status",
            required: &["project"],
            properties: json!({
                "project": project_property("Project to list plans for"),
                "implements": described(
                    slug(),
                    "Only plans implementing this phase or task \
                     (`phase/<roadmap>/<stem-or-number>` or `task/<slug>`)"
                ),
                "status": described(
                    enum_of(STATUSES),
                    "Filter by status (draft, approved, changes-requested, superseded)"
                )
            }),
            output: array_of(object_with(&["slug", "title", "status", "implements"])),
            mutates: false,
            hints: command(&[]),
        },
        Op {
            name: "plan.update",
            summary: "Update a plan's title or body",
            required: &["project", "slug"],
            properties: json!({
                "project": project_property("Project the plan belongs to"),
                "slug": described(slug(), "Plan slug"),
                "title": described(
                    string(),
                    "New title (renames the plan in place; the slug is unchanged)"
                ),
                "body": described(
                    string(),
                    "Body content for the plan. Accepts any text verbatim and always takes \
                     precedence over stdin — `update` never reads stdin at all"
                ),
                "clear_body": described(
                    boolean(),
                    "Clear an existing body (replace it with an empty string)"
                )
            }),
            output: plan_schema(),
            mutates: true,
            hints: command(&["slug"])
                .body("body", BodyInput::Flag)
                .conflict("body", "clear_body")
                .adapter_flag(AdapterFlag::ignored("no-edit", Some(NO_EDIT_HELP)))
                .command(CommandHint::default().about(
                    "A plan's status is derived from reviews (`rdm review submit --verdict`) \
                     and from a later plan's `--supersedes`, so there is no `--status` flag.",
                )),
        },
        Op {
            name: "plan.delete",
            summary: "Delete a plan; irreversible, so `force` must be set",
            required: &["project", "slug"],
            properties: json!({
                "project": project_property("Project the plan belongs to"),
                "slug": described(slug(), "Plan slug to delete"),
                "force": described(boolean(), "Confirm deletion (required)")
            }),
            output: object_with(&["deleted"]),
            mutates: true,
            hints: command(&["slug"]),
        },
        Op {
            name: "plan.apply-verdict",
            summary: "Set a plan's status from the verdict of a review submitted on it",
            required: &["project", "slug", "verdict"],
            properties: json!({
                "project": project(),
                "slug": slug(),
                "verdict": enum_of(VERDICTS)
            }),
            output: plan_schema(),
            mutates: true,
            hints: rdm_extkit::hints(&[], None),
        },
    ]
    .into_iter()
    .map(spec)
    .collect()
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

    fn kinds(&self) -> Vec<rdm_kernel::kind::KindSpec> {
        vec![crate::kind::PLAN_KIND]
    }

    fn view(&mut self, request: &ViewRequest<'_>) -> Result<View, ExtensionError> {
        use crate::display::view;
        let output = request.output;
        let built = match request.op {
            "plan.show" => view::show(output),
            "plan.list" => view::list(output),
            "plan.create" => view::create(output),
            "plan.update" => view::update(output),
            "plan.delete" => view::delete(output),
            other => return Err(KIT.unknown_operation(other)),
        };
        built.map_err(|err| {
            KIT.internal(
                "unreadable-output",
                format!(
                    "`{}` returned output its view cannot read: {err}",
                    request.op
                ),
            )
        })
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
                let shown = KIT.output(view)?;
                let doc = DocRef::new("plan", slug);
                KIT.with_contributed(store.host_ref(), &project, &doc, shown)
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
        // The five plan commands shape as `rdm plan <verb>`, each described
        // through the shared vocabulary; `plan.apply-verdict`, which the
        // reviews extension calls, is no command.
        let reserved = ["root", "format", "no-index", "help", "body"];
        for op in [
            "plan.create",
            "plan.show",
            "plan.list",
            "plan.update",
            "plan.delete",
        ] {
            let (_, spec) = host.operation(op).unwrap();
            let shape = rdm_host::adapter::CommandShape::new(spec, &reserved)
                .unwrap_or_else(|err| panic!("{op}: {err}"));
            let (group, verb) = op.split_once('.').unwrap();
            assert_eq!(shape.path, [group, verb]);
            assert_eq!(shape.project.as_deref(), Some("project"), "{op}");
            assert!(spec.view, "{op}");
        }
        let (_, spec) = host.operation("plan.apply-verdict").unwrap();
        assert!(spec.hints.command.is_none());
        assert!(!spec.view);
    }
}
