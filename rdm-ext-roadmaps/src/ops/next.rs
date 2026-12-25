//! Next-actionable-phase selection.
//!
//! Resolves, deterministically and side-effect-free, the single phase that
//! should be worked on next *within one roadmap*. An autonomous roadmap loop
//! drives off this contract instead of eyeballing `phase list`.
//!
//! A phase parked as `blocked` stops the roadmap: no phase behind it is
//! offered, and the answer names the parked phases with their reasons instead.
//! So every caller stops there, and none needs a rule of its own.
//!
//! Scope is one roadmap at a time: callers name the roadmap. Choosing *which*
//! roadmap to advance stays a human decision — there is no project-wide scan or
//! cross-roadmap traversal here.

use serde::Serialize;

use crate::error::{Error, Result};
use crate::model::PhaseStatus;
use crate::ops::roadmap::{RoadmapStatus, computed_status};
use rdm_core::model::{Difficulty, ModelTier};
use rdm_kernel::store::Store;

/// A `blocked` phase that stops the roadmap.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ParkedPhase {
    /// Phase number (1-based ordering).
    pub number: u32,
    /// Phase file stem.
    pub stem: String,
    /// Why the phase was parked, if recorded.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blocked_reason: Option<String>,
}

/// A phase selected as the next actionable item in a roadmap.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NextPhase {
    /// Roadmap slug the phase belongs to.
    pub roadmap: String,
    /// Phase number (1-based ordering).
    pub number: u32,
    /// Phase file stem (e.g. `phase-2-indexing`).
    pub stem: String,
    /// Current status (`not-started` or `in-progress`).
    pub status: PhaseStatus,
    /// Estimated difficulty, if assessed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub difficulty: Option<Difficulty>,
    /// Model tier that should run the phase, if assigned.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<ModelTier>,
}

/// The result of resolving the next actionable phase in a roadmap.
///
/// Serializes with an internally-tagged `result` discriminator:
/// - [`NextActionable::Phase`] → `{"result":"phase", ...NextPhase fields}`
/// - [`NextActionable::StoppedAtParkedPhase`] →
///   `{"result":"stopped-at-parked-phase","parked":[...]}`
/// - [`NextActionable::BlockedOnDependencies`] →
///   `{"result":"blocked-on-dependencies","unmet":[...]}`
/// - [`NextActionable::Nothing`] → `{"result":"nothing"}`
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "result", rename_all = "kebab-case")]
pub enum NextActionable {
    /// The next phase to work on.
    Phase(NextPhase),
    /// A `blocked` phase stands before the next one, or is all that is left;
    /// no phase in this roadmap should be started until a person has dealt
    /// with it.
    StoppedAtParkedPhase {
        /// The `blocked` phases before the first `not-started` or
        /// `in-progress` one, or all of them when there is none, in number
        /// order. Never empty.
        parked: Vec<ParkedPhase>,
    },
    /// One or more dependency roadmaps are not yet complete; no phase in this
    /// roadmap should be started. `unmet` lists the blocking dependency slugs
    /// in declaration order.
    BlockedOnDependencies {
        /// Dependency roadmap slugs that are not yet complete (in order).
        unmet: Vec<String>,
    },
    /// Dependencies (if any) are met and no phase is parked, but none is
    /// actionable — every phase is terminal or awaits its review or landing.
    Nothing,
}

/// Resolves the next actionable phase in a single roadmap.
///
/// The phases are scanned in number order up to the first whose status is
/// `not-started` or `in-progress`. If the scan meets a `blocked` phase on the
/// way, returns [`NextActionable::StoppedAtParkedPhase`] with every one it met.
/// Only the status decides: a resumed phase keeps its `blocked_reason` but is
/// not parked, and a `blocked` phase after the one the scan ends at is ignored.
///
/// The dependencies are checked next: for each slug in the roadmap's
/// `dependencies`, the dependency is *met* iff that roadmap exists and every
/// one of its phases is terminal ([`RoadmapStatus::Done`]). A missing
/// dependency roadmap counts as unmet. If any dependency is unmet, returns
/// [`NextActionable::BlockedOnDependencies`] with the unmet slugs in
/// declaration order.
///
/// Otherwise the phase the scan ended at is returned (an in-progress phase
/// naturally outranks a later not-started one because it has the lower number).
/// Phases in `needs-review`, `reviewed`, `done`, or `wont-fix` are skipped. If
/// none qualify, returns [`NextActionable::Nothing`].
///
/// # Errors
///
/// Returns [`Error::RoadmapNotFound`] if the named `roadmap` does not exist.
/// Returns [`Error::Core`] wrapping [`rdm_core::error::Error::Io`] or
/// [`rdm_core::error::Error::FrontmatterMissing`]/[`rdm_core::error::Error::FrontmatterParse`]
/// if reading the roadmap or one of its phase files fails. A missing *dependency* roadmap is never an
/// error — it is treated as an unmet dependency.
pub fn next_actionable(store: &impl Store, project: &str, roadmap: &str) -> Result<NextActionable> {
    let doc = crate::io::load_roadmap(store, project, roadmap)?;

    let mut parked = Vec::new();
    let mut next = None;
    for (stem, phase_doc) in crate::io::list_phases(store, project, roadmap)? {
        let phase = phase_doc.frontmatter;
        match phase.status {
            PhaseStatus::NotStarted | PhaseStatus::InProgress => {
                next = Some(NextPhase {
                    roadmap: roadmap.to_string(),
                    number: phase.phase,
                    stem,
                    status: phase.status,
                    difficulty: phase.difficulty,
                    model: phase.model,
                });
                break;
            }
            PhaseStatus::Blocked => parked.push(ParkedPhase {
                number: phase.phase,
                stem,
                blocked_reason: phase.blocked_reason,
            }),
            PhaseStatus::NeedsReview
            | PhaseStatus::Reviewed
            | PhaseStatus::Done
            | PhaseStatus::WontFix => {}
        }
    }

    // docs/specs/lane/autopilot.md#the-next-phase: a parked phase is answered
    // before an unmet dependency, and instead of the phase behind it, so that
    // no caller can start one. A park needs a person, while a dependency may
    // finish by itself.
    if !parked.is_empty() {
        return Ok(NextActionable::StoppedAtParkedPhase { parked });
    }

    if let Some(deps) = &doc.frontmatter.dependencies {
        let mut unmet = Vec::new();
        for dep in deps {
            if !dependency_met(store, project, dep)? {
                unmet.push(dep.clone());
            }
        }
        if !unmet.is_empty() {
            return Ok(NextActionable::BlockedOnDependencies { unmet });
        }
    }

    Ok(next.map_or(NextActionable::Nothing, NextActionable::Phase))
}

/// Returns whether a dependency roadmap is complete (all phases terminal).
///
/// A missing dependency roadmap is treated as unmet rather than an error: the
/// `RoadmapNotFound` from `list_phases` is caught and folded into `Ok(false)`.
fn dependency_met(store: &impl Store, project: &str, dep: &str) -> Result<bool> {
    match crate::io::list_phases(store, project, dep) {
        Ok(phases) => {
            let statuses: Vec<PhaseStatus> =
                phases.iter().map(|(_, d)| d.frontmatter.status).collect();
            Ok(computed_status(&statuses) == RoadmapStatus::Done)
        }
        Err(Error::RoadmapNotFound(_)) => Ok(false),
        Err(e) => Err(e),
    }
}
