//! How the worktrees extension reaches plan items: only through the host's
//! item operations, never by reading the store, so whichever extensions
//! serve roadmaps, phases and tasks answer for them.
//!
//! The reading itself is the shared [`rdm_extkit::items`] helper
//! ([`Calls`], [`PlanItems`], [`TopLevel`]), re-exported here: each
//! question reads the item alone — `phase.get`, `task.get`, `roadmap.get` —
//! and a roadmap's progress through `roadmap.show`. This module adds the
//! worktree-flavoured half: validating the item a worktree is keyed to
//! ([`resolve`], refusing with [`WorktreeItemError`]), the state
//! `rdm worktree current` reports ([`state`]), and the conversions between
//! `rdm-git`'s item grammar and rdm-core's ([`to_core`], [`from_core`]).

use rdm_core::item_ref::ItemRef;
use rdm_host::ExtensionError;

pub use rdm_extkit::items::{
    Calls, PlanItems, TopLevel, is_absent, is_phase_number, is_stem_alias,
};

/// Why [`resolve`] refused an item reference.
///
/// Each refusal's message names the listing command that shows what does
/// exist; a failed lookup's is the item operation's own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorktreeItemError {
    /// A phase identifier (a number or stem) did not resolve against the
    /// roadmap's phases.
    UnknownPhase {
        /// The roadmap slug.
        roadmap: String,
        /// The phase identifier as given.
        stem: String,
    },
    /// The phase identifier resolved to a stem, but no such phase exists.
    PhaseNotFound {
        /// The roadmap slug.
        roadmap: String,
        /// The resolved phase stem.
        stem: String,
    },
    /// No such task exists.
    TaskNotFound {
        /// The task slug.
        slug: String,
    },
    /// No such roadmap exists.
    RoadmapNotFound {
        /// The roadmap slug.
        roadmap: String,
    },
    /// The item is of a kind no worktree is ever keyed to.
    NoWorktree {
        /// The item's kind-prefixed label.
        item: String,
    },
    /// The item could not be read for a reason other than its absence —
    /// its document does not parse, or no extension offers the item
    /// operation: that operation's error, whose message this one prints.
    Lookup(ExtensionError),
}

impl std::fmt::Display for WorktreeItemError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            WorktreeItemError::UnknownPhase { roadmap, stem } => write!(
                f,
                "unknown item '{roadmap}/{stem}' — check `rdm phase list`"
            ),
            WorktreeItemError::PhaseNotFound { roadmap, stem } => write!(
                f,
                "phase '{roadmap}/{stem}' not found — check `rdm phase list`"
            ),
            WorktreeItemError::TaskNotFound { slug } => {
                write!(f, "task '{slug}' not found — check `rdm task list`")
            }
            WorktreeItemError::RoadmapNotFound { roadmap } => {
                write!(
                    f,
                    "roadmap '{roadmap}' not found — check `rdm roadmap list`"
                )
            }
            WorktreeItemError::NoWorktree { item } => write!(
                f,
                "'{item}' has no worktree — use <roadmap>, <roadmap>/<phase>, or task/<slug>"
            ),
            WorktreeItemError::Lookup(err) => f.write_str(&err.message),
        }
    }
}

impl std::error::Error for WorktreeItemError {}

/// Validates that the item a worktree is to be keyed to exists,
/// resolving a phase number to its stem. The returned item is the
/// canonical one: a phase carries its resolved stem. Only the item is
/// read (and, for a phase number, its roadmap's phases).
///
/// # Errors
///
/// [`WorktreeItemError::UnknownPhase`] when a phase number does not
/// resolve, [`WorktreeItemError::PhaseNotFound`],
/// [`WorktreeItemError::TaskNotFound`] or
/// [`WorktreeItemError::RoadmapNotFound`] when the item does not
/// exist, [`WorktreeItemError::NoWorktree`] for an [`ItemRef::Plan`],
/// and [`WorktreeItemError::Lookup`] with the item operation's error
/// when it fails for any other reason.
pub fn resolve<C: Calls>(
    items: &mut PlanItems<C>,
    project: &str,
    item: ItemRef,
) -> std::result::Result<ItemRef, WorktreeItemError> {
    let Some(got) = items.get(project, &item) else {
        return Err(WorktreeItemError::NoWorktree { item: item.label() });
    };
    match (item, got) {
        (ItemRef::Phase { roadmap, stem }, Ok(phase)) => match phase["stem"].as_str() {
            Some(resolved) => Ok(ItemRef::Phase {
                roadmap,
                stem: resolved.to_string(),
            }),
            None => Err(WorktreeItemError::PhaseNotFound { roadmap, stem }),
        },
        (item, Ok(_)) => Ok(item),
        (_, Err(err)) if !is_absent(&err) => Err(WorktreeItemError::Lookup(err)),
        (ItemRef::Phase { roadmap, stem }, Err(_)) => Err(if is_phase_number(&stem) {
            WorktreeItemError::UnknownPhase { roadmap, stem }
        } else {
            WorktreeItemError::PhaseNotFound { roadmap, stem }
        }),
        (ItemRef::Task { slug }, Err(_)) => Err(WorktreeItemError::TaskNotFound { slug }),
        (ItemRef::Roadmap { roadmap }, Err(_)) => {
            Err(WorktreeItemError::RoadmapNotFound { roadmap })
        }
        (item @ ItemRef::Plan { .. }, Err(_)) => {
            Err(WorktreeItemError::NoWorktree { item: item.label() })
        }
    }
}

/// The state of the roadmap, phase or task `target` names, as
/// `rdm worktree current` reports it: a phase's or task's status (read
/// alone), or a roadmap's progress (read with its phases). `None` for a
/// plan or change target, or an item that cannot be read.
pub fn state<C: Calls>(
    items: &mut PlanItems<C>,
    project: &str,
    target: &rdm_core::model::ReviewTarget,
) -> Option<crate::json::ItemStateJson> {
    let rdm_core::model::ReviewTarget::Item(item) = target else {
        return None;
    };
    let read = items.with_state(project, item)?.ok()?;
    crate::json::ItemStateJson::from_show(target, &read)
}

/// Converts a worktree item reference (`rdm-git`'s `<roadmap>`,
/// `<roadmap>/<phase>`, `task/<slug>` grammar) to rdm-core's kind-prefixed
/// one, the type worktree policy takes.
#[must_use]
pub fn to_core(item: &rdm_git::worktree::ItemRef) -> ItemRef {
    use rdm_git::worktree::ItemRef as Git;
    match item {
        Git::Phase { roadmap, stem } => ItemRef::Phase {
            roadmap: roadmap.clone(),
            stem: stem.clone(),
        },
        Git::Task { slug } => ItemRef::Task { slug: slug.clone() },
        Git::Roadmap { roadmap } => ItemRef::Roadmap {
            roadmap: roadmap.clone(),
        },
    }
}

/// Converts a core item reference back to a worktree one. Only a roadmap,
/// phase or task names a worktree; anything else is refused as
/// [`WorktreeItemError::NoWorktree`] words it.
///
/// # Errors
///
/// `rdm_git::worktree::WorktreeError::NotFound` for a plan.
pub fn from_core(item: ItemRef) -> rdm_git::worktree::Result<rdm_git::worktree::ItemRef> {
    use rdm_git::worktree::ItemRef as Git;
    match item {
        ItemRef::Phase { roadmap, stem } => Ok(Git::Phase { roadmap, stem }),
        ItemRef::Task { slug } => Ok(Git::Task { slug }),
        ItemRef::Roadmap { roadmap } => Ok(Git::Roadmap { roadmap }),
        other @ ItemRef::Plan { .. } => Err(rdm_git::worktree::WorktreeError::NotFound(
            WorktreeItemError::NoWorktree {
                item: other.label(),
            }
            .to_string(),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn to_core_maps_each_variant_with_fields_preserved() {
        use rdm_git::worktree::ItemRef as Git;
        assert_eq!(
            to_core(&Git::Phase {
                roadmap: "auth".to_string(),
                stem: "phase-1-design".to_string(),
            }),
            ItemRef::Phase {
                roadmap: "auth".to_string(),
                stem: "phase-1-design".to_string(),
            }
        );
        assert_eq!(
            to_core(&Git::Task {
                slug: "fix-bug".to_string(),
            }),
            ItemRef::Task {
                slug: "fix-bug".to_string(),
            }
        );
        assert_eq!(
            to_core(&Git::Roadmap {
                roadmap: "auth".to_string(),
            }),
            ItemRef::Roadmap {
                roadmap: "auth".to_string(),
            }
        );
    }
}
