//! The `gates` extension: its manifest, the `gate.check` and
//! `gate.approvals` operations and the
//! `validate` subscription on phases and tasks.

use rdm_core::item_ref::ItemRef;
use rdm_core::worktree::WorktreeObservation;
use rdm_extkit::Kit;
use rdm_extkit::schema::{object, object_with, project};
use rdm_host::{
    EventDetail, EventName, Extension, ExtensionError, Host, HostStore, Manifest, OperationSpec,
    Subscription, Verdict,
};
use rdm_kernel::store::Store;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::gate::{GateDecision, ReviewedGate, approvals, check_reviewed_gate};

/// The built-in `gates` extension.
#[derive(Debug, Default)]
pub struct GatesExtension;

impl GatesExtension {
    /// The extension's name.
    pub const NAME: &'static str = rdm_core::config::GATES_EXTENSION;

    /// The extension.
    #[must_use]
    pub fn new() -> GatesExtension {
        GatesExtension
    }
}

const KIT: Kit = Kit::new(GatesExtension::NAME);

fn gate_check_spec() -> OperationSpec {
    OperationSpec {
        name: "gate.check".to_string(),
        summary: "Evaluate the reviewed transition gate for one phase or task write".to_string(),
        input: object(
            &["project", "item"],
            json!({
                "project": project(),
                "item": { "type": "object" },
                "observed": { "type": "object" }
            }),
        ),
        output: object_with(&["decision"]),
        mutates: false,
        hints: rdm_extkit::hints(&[], None),
        renders: Vec::new(),
        view: false,
    }
}

fn gate_approvals_spec() -> OperationSpec {
    OperationSpec {
        name: "gate.approvals".to_string(),
        summary: "The change reviews that approve each of some items, and what each covers"
            .to_string(),
        input: object(
            &["project", "items"],
            json!({
                "project": project(),
                "items": { "type": "array", "items": { "type": "object" } }
            }),
        ),
        output: json!({
            "type": "array",
            "items": { "type": "array", "items": object_with(&["review", "head"]) }
        }),
        mutates: false,
        hints: rdm_extkit::hints(&[], None),
        renders: Vec::new(),
        view: false,
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ApprovalsInput {
    project: String,
    items: Vec<ItemRef>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CheckInput {
    project: String,
    item: ItemRef,
    observed: Option<WorktreeObservation>,
}

/// Whether the `reviewed` gate is enabled for `project`, as every surface
/// resolves it: `rdm.toml` read through `store` (missing or unparsable is
/// the default config) and the process environment.
pub(crate) fn gate_enabled(store: &impl Store, project: &str) -> rdm_core::error::Result<bool> {
    rdm_core::config::resolve_reviewed_gate(
        Some(project),
        &rdm_core::io::load_config(store).unwrap_or_default(),
        |k| std::env::var(k).ok(),
    )
}

/// `decision` as `gate.check` returns it.
fn decision_json(decision: GateDecision) -> Result<Value, ExtensionError> {
    let mut out = Map::new();
    match decision {
        GateDecision::NotApplicable => {
            out.insert("decision".to_string(), json!("not-applicable"));
        }
        GateDecision::Satisfied { plan, review_id } => {
            out.insert("decision".to_string(), json!("satisfied"));
            out.insert("plan".to_string(), json!(plan));
            out.insert("review_id".to_string(), json!(review_id));
        }
        GateDecision::Overridden(over) => {
            out.insert("decision".to_string(), json!("overridden"));
            out.insert("override".to_string(), KIT.output(over)?);
        }
    }
    Ok(Value::Object(out))
}

impl Extension for GatesExtension {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        KIT.manifest_with(
            env!("CARGO_PKG_VERSION"),
            vec![gate_check_spec(), gate_approvals_spec()],
            vec![Subscription {
                event: EventName::Validate,
                kinds: vec![
                    rdm_core::vocabulary::PHASE.to_string(),
                    rdm_core::vocabulary::TASK.to_string(),
                ],
                detail: EventDetail::Full,
            }],
        )
    }

    fn call(&mut self, op: &str, raw: Value, host: &mut dyn Host) -> Result<Value, ExtensionError> {
        match op {
            "gate.check" => {
                let CheckInput {
                    project,
                    item,
                    observed,
                } = KIT.input(raw)?;
                let mut store = HostStore::new(host);
                let enabled = gate_enabled(&store, &project).map_err(|e| KIT.core(e))?;
                let gate =
                    ReviewedGate::from_context(enabled, observed, store.host_ref().context())
                        .map_err(crate::Error::into_extension_error)?;
                let decision = check_reviewed_gate(&mut store, &project, &item, &gate)
                    .map_err(crate::Error::into_extension_error)?;
                decision_json(decision)
            }
            "gate.approvals" => {
                let ApprovalsInput { project, items } = KIT.input(raw)?;
                let approvals = approvals(&mut HostStore::new(host), &project, &items)
                    .map_err(crate::Error::into_extension_error)?;
                KIT.output(approvals)
            }
            other => Err(KIT.unknown_operation(other)),
        }
    }

    fn event(
        &mut self,
        event: &rdm_host::Event,
        host: &mut dyn Host,
    ) -> Result<Verdict, ExtensionError> {
        if event.event != EventName::Validate {
            return Ok(Verdict::Accept);
        }
        let mut store = HostStore::new(host);
        Ok(crate::validate::validate(event, &mut store))
    }
}
