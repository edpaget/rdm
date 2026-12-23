//! What an extension contributes to the server's own pages: the slots of
//! those pages ([`SLOTS`]) its manifest fills, each with one of its
//! operations.
//!
//! An extension's pages of its own are routes, not slots: see
//! [`http`](crate::http) and [`RouteSpec::title`](crate::http::RouteSpec::title).

use serde::{Deserialize, Serialize};

use crate::manifest::{Manifest, ManifestError};

/// The named places in the server's pages an extension may fill:
///
/// - `task.aside`, `phase.aside`: beside a task or a phase;
/// - `roadmap.header`: under a roadmap's title;
/// - `nav`: the extensions' navigation of every page;
/// - `search.result`: in each hit of a search.
pub const SLOTS: [&str; 5] = [
    "task.aside",
    "phase.aside",
    "roadmap.header",
    "nav",
    "search.result",
];

/// One slot an extension fills ([`Manifest::slots`]), and the operation that
/// answers with what goes there.
///
/// # Examples
///
/// ```
/// use rdm_host::SlotSpec;
/// use serde_json::json;
///
/// let slot: SlotSpec =
///     serde_json::from_value(json!({ "slot": "task.aside", "op": "acme.task-aside" })).unwrap();
/// assert_eq!(slot, SlotSpec::new("task.aside", "acme.task-aside"));
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlotSpec {
    /// The slot, one of [`SLOTS`].
    pub slot: String,
    /// The operation, one of the same manifest's: read-only, and not a local
    /// one.
    pub op: String,
}

impl SlotSpec {
    /// Slot `slot`, filled by operation `op`.
    #[must_use]
    pub fn new(slot: impl Into<String>, op: impl Into<String>) -> SlotSpec {
        SlotSpec {
            slot: slot.into(),
            op: op.into(),
        }
    }

    /// Why `manifest` may not declare it, if it may not, leaving its other
    /// slots aside.
    fn problem(&self, manifest: &Manifest) -> Option<String> {
        if !SLOTS.contains(&self.slot.as_str()) {
            return Some(format!(
                "there is no such slot — the slots are {}",
                SLOTS.map(|slot| format!("`{slot}`")).join(", ")
            ));
        }
        let Some(op) = manifest.operations.iter().find(|op| op.name == self.op) else {
            return Some(format!(
                "its operation `{}` is not one this manifest declares",
                self.op
            ));
        };
        if op.hints.local {
            return Some(format!(
                "its operation `{}` is local: it acts on the machine it runs on, so it is not \
                 run for a page",
                self.op
            ));
        }
        op.mutates.then(|| {
            format!(
                "its operation `{}` mutates, and showing a page only reads",
                self.op
            )
        })
    }
}

/// Checks the slots `manifest` fills: each on its own, then that none is
/// filled twice.
pub(crate) fn check(manifest: &Manifest) -> Result<(), ManifestError> {
    for (index, spec) in manifest.slots.iter().enumerate() {
        let twice = manifest.slots[..index]
            .iter()
            .any(|other| other.slot == spec.slot);
        let why = spec.problem(manifest).or_else(|| {
            twice.then(|| {
                "it is filled twice — an extension fills a slot once, with one operation"
                    .to_string()
            })
        });
        if let Some(why) = why {
            return Err(ManifestError::InvalidSlot {
                slot: spec.slot.clone(),
                why,
            });
        }
    }
    Ok(())
}
