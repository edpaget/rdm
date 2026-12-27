//! The record of a landing: the fields the extension contributes to phases
//! and tasks, and writing them.

use rdm_core::vocabulary::{PHASE, TASK};
use rdm_extkit::schema::string;
use rdm_git::worktree::ItemRef;
use rdm_host::{ExtensionError, FieldSpec, Host};
use rdm_kernel::frontmatter::FieldValue;
use rdm_kernel::kind::DocRef;
use serde_json::json;

use crate::items::to_core;
use crate::landing::Report;

/// `<base>..<head>`: what landed.
const LANDED: &str = "worktrees_landed";
/// The review that approved it.
const APPROVED_BY: &str = "worktrees_approved_by";
/// `<review> <base>..<head>` for each approving review of the item.
const REVIEWED: &str = "worktrees_reviewed";

/// The fields of the record, for each kind of item that lands.
pub(crate) fn fields() -> Vec<FieldSpec> {
    [PHASE, TASK]
        .into_iter()
        .flat_map(|kind| {
            [
                (LANDED, string()),
                (APPROVED_BY, string()),
                (REVIEWED, json!({ "type": "array", "items": string() })),
            ]
            .map(|(field, schema)| FieldSpec {
                kind: kind.to_string(),
                field: field.to_string(),
                schema,
                reference: None,
            })
        })
        .collect()
}

/// The head of the landing that document `item` records, if it landed
/// before.
///
/// # Errors
///
/// The host's, when the document cannot be read.
pub(crate) fn landed_head(
    host: &dyn Host,
    project: &str,
    item: &DocRef,
) -> Result<Option<String>, ExtensionError> {
    let Some(doc) = host.get(project, item, None)? else {
        return Ok(None);
    };
    let landed = doc.values()?.into_iter().find(|(key, _)| key == LANDED);
    Ok(match landed {
        Some((_, Ok(FieldValue::Scalar { text, .. }))) => {
            text.split_once("..").map(|(_, head)| head.to_string())
        }
        _ => None,
    })
}

/// Sets each item of `report`, which nothing is in the way of, to `done` at
/// the landed commit, and adds the record.
///
/// # Errors
///
/// The error of `phase.update` or `task.update`, or the host's when an item
/// cannot be read or written. The host then discards what was staged, so no
/// item is recorded.
// docs/specs/review/landing.md#the-record
pub(crate) fn write(
    host: &mut dyn Host,
    project: &str,
    report: &Report,
) -> Result<(), ExtensionError> {
    let range = format!("{}..{}", report.base, report.head);
    for landing in &report.decision.items {
        let item = ItemRef::parse(&landing.item)
            .map_err(|err| crate::extension::KIT.internal("item", err.to_string()))?;
        let mut done = json!({ "project": project, "status": "done", "commit": report.head });
        let op = match &item {
            ItemRef::Task { slug } => {
                done["slug"] = json!(slug);
                "task.update"
            }
            ItemRef::Phase { roadmap, stem } => {
                done["roadmap"] = json!(roadmap);
                done["stem"] = json!(stem);
                "phase.update"
            }
            // A branch lands with phases or a task, never with this.
            ItemRef::Roadmap { .. } => continue,
        };
        host.call(op, done)?;

        let reference = to_core(&item).doc_ref();
        let mut doc = host.get(project, &reference, None)?.ok_or_else(|| {
            crate::extension::KIT.internal("item", format!("{} is not there", landing.item))
        })?;
        let reviewed: Vec<String> = landing
            .reviews
            .iter()
            .map(|r| format!("{} {}..{}", r.review, r.base, r.head))
            .collect();
        doc.set_field(LANDED, &range)?;
        doc.set_field(APPROVED_BY, &landing.approved_by)?;
        doc.set_field(REVIEWED, &reviewed)?;
        host.put(project, &reference, &doc)?;
    }
    Ok(())
}
