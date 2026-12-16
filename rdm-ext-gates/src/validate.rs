//! The `validate` backstop: every host-run changeset that moves an existing
//! phase or task into `reviewed` is checked against the gate.
//!
//! A subscriber sees only the operation name, the call context and the
//! changed documents, so it can check what the documents and the plan repo
//! show and nothing more:
//!
//! - **Gate disabled:** an override in the call context is refused, as
//!   [`Error::GateOverrideGateDisabled`]; otherwise the write is accepted.
//! - **Gate enabled, override in the context:** the override must be well
//!   formed (a string reason that is not blank, an actor) and recorded in the
//!   new document's `gate_override` with that reason and actor.
//! - **Gate enabled, no override:** preconditions (a) and (b) must hold, with
//!   no worktree observation — the HEAD match and (c) need the writer's
//!   checkout, which a subscriber does not have.
//!
//! This is never stricter than `gate.check` on a write `gate.check`
//! approved: an override decision is recorded by that same write; a
//! satisfied decision found an approving review at the observed HEAD, and
//! with no observation every approving candidate counts as at HEAD while
//! the search continues past broken follow-ups; and a status update writes
//! no plan or review.
//!
//! Created and deleted documents (create, archive, split, relocate) are not
//! transitions, so they are never gated.

use rdm_core::builtin_kinds::{PHASE, TASK};
use rdm_core::item_ref::ItemRef;
use rdm_core::kernel::Doc;
use rdm_core::model::GateOverride;
use rdm_core::store::Store;
use rdm_extkit::items::Calls;
use rdm_host::{CallContext, Change, ChangeAction, Event, Reason, Verdict};
use serde::Deserialize;

use crate::error::Error;
use crate::extension::gate_enabled;
use crate::gate::{GATE_OVERRIDE, ReviewedGate, check_reviewed_gate};

/// The `reviewed` status as a document's frontmatter spells it.
const REVIEWED: &str = "reviewed";

/// `event`'s verdict: [`Verdict::Refuse`] with a reason for each change
/// that moves an item into `reviewed` without satisfying the gate, else
/// [`Verdict::Accept`]. The gate's plans and reviews are read through
/// `store`'s nested `plan.list` and `review.records` calls.
pub(crate) fn validate<S: Store + Calls>(event: &Event, store: &mut S) -> Verdict {
    let reasons: Vec<Reason> = event
        .changes
        .iter()
        .filter_map(|change| {
            let (project, item) = entering_reviewed(change)?;
            let doc = format!("{}/{}", change.kind, change.id);
            let new = change.delta.as_ref().and_then(|d| d.new.as_deref());
            check_change(&mut *store, &event.context, &project, &item, new)
                .err()
                .map(|message| Reason {
                    doc: Some(doc),
                    message,
                })
        })
        .collect();
    if reasons.is_empty() {
        Verdict::Accept
    } else {
        Verdict::Refuse(reasons)
    }
}

/// The project and item of `change` when it modifies an existing phase or
/// task from a status other than `reviewed` to `reviewed`; `None` for every
/// other change.
fn entering_reviewed(change: &Change) -> Option<(String, ItemRef)> {
    let delta = change.delta.as_ref()?;
    if delta.action != ChangeAction::Modified {
        return None;
    }
    let status = |text: Option<&str>| {
        text.and_then(|text| Doc::parse(text).ok())
            .and_then(|doc| rdm_core::query::scalar(&doc, "status").ok().flatten())
    };
    let before = status(delta.old.as_deref());
    let after = status(delta.new.as_deref());
    if after.as_deref() != Some(REVIEWED) || before.as_deref() == Some(REVIEWED) {
        return None;
    }
    let item = match change.kind.as_str() {
        PHASE => {
            let (roadmap, stem) = change.id.split_once('/')?;
            ItemRef::Phase {
                roadmap: roadmap.to_string(),
                stem: stem.to_string(),
            }
        }
        TASK => ItemRef::Task {
            slug: change.id.clone(),
        },
        _ => return None,
    };
    Some((change.project.clone()?, item))
}

/// The document text's `gate_override` entry, when it has one that parses.
fn recorded_override(new: Option<&str>) -> Option<GateOverride> {
    #[derive(Deserialize)]
    struct Recorded {
        gate_override: GateOverride,
    }
    let doc = Doc::parse(new?).ok()?;
    let entry = doc.entry("gate_override")?;
    rdm_core::kernel::frontmatter::from_frontmatter::<Recorded>(entry)
        .ok()
        .map(|recorded| recorded.gate_override)
}

/// Checks one transition of `item` into `reviewed`; the refusal's message
/// on failure.
fn check_change<S: Store + Calls>(
    store: &mut S,
    context: &CallContext,
    project: &str,
    item: &ItemRef,
    new: Option<&str>,
) -> Result<(), String> {
    let enabled = gate_enabled(&*store, project).map_err(|e| e.to_string())?;
    if !enabled {
        if context.get(GATE_OVERRIDE).is_some() {
            return Err(Error::GateOverrideGateDisabled.to_string());
        }
        return Ok(());
    }
    let gate = ReviewedGate::from_context(true, None, context).map_err(|e| e.to_string())?;
    match gate.override_request() {
        Some(request) => {
            if request.reason.trim().is_empty() {
                return Err(Error::GateOverrideEmptyReason.to_string());
            }
            match recorded_override(new) {
                Some(recorded)
                    if recorded.reason == request.reason && recorded.actor == request.actor =>
                {
                    Ok(())
                }
                _ => Err(format!(
                    "the reviewed gate's override for {} is not recorded in gate_override — \
                     a write that moves an item into `reviewed` under `{GATE_OVERRIDE}` must \
                     record the override's reason and actor in the item's `gate_override`; \
                     update the status with `phase.update` or `task.update`, which record it",
                    item.label()
                )),
            }
        }
        None => check_reviewed_gate(store, project, item, &gate)
            .map(drop)
            .map_err(|e| e.to_string()),
    }
}
