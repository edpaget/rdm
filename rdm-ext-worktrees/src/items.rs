//! How the worktrees extension reaches plan items: only through the host's
//! item operations — `phase.show`, `task.show` and `roadmap.show` — never by
//! reading the store, so whichever extensions serve roadmaps, phases and
//! tasks answer for them.
//!
//! [`Calls`] is one way to make an operation call: from inside an
//! operation, through its [`HostStore`]; from outside one (the `rdm`
//! commands, tests), as a top-level call ([`TopLevel`]). [`PlanItems`]
//! answers the questions worktree policy asks of an item — does it exist
//! (resolving a phase number to its stem), is it done, what `started_head`
//! did it record — each with one item operation.

use rdm_core::item_ref::ItemRef;
use rdm_core::store::VersionedStore;
use rdm_host::{CallContext, ExtensionError, ExtensionHost, HostStore, Ports};
use serde_json::{Value, json};

use crate::error::{Error, Result};

/// One way to call a host operation.
pub trait Calls {
    /// Runs operation `op` on `input`, returning its output.
    ///
    /// # Errors
    ///
    /// The operation's failure, as an operation reports it.
    fn call(&mut self, op: &str, input: Value) -> std::result::Result<Value, ExtensionError>;
}

impl<T: Calls + ?Sized> Calls for &mut T {
    fn call(&mut self, op: &str, input: Value) -> std::result::Result<Value, ExtensionError> {
        (**self).call(op, input)
    }
}

/// A nested call, from inside an operation.
impl Calls for HostStore<'_> {
    fn call(&mut self, op: &str, input: Value) -> std::result::Result<Value, ExtensionError> {
        self.host().call(op, input).map_err(ExtensionError::from)
    }
}

/// Top-level calls on a host over a store, each one call of its own with
/// no workspace attached: how a caller outside any operation reads items.
pub struct TopLevel<'a, 'k, S> {
    host: &'a mut ExtensionHost<'k>,
    store: &'a mut S,
    context: CallContext,
}

impl<'a, 'k, S> TopLevel<'a, 'k, S> {
    /// Calls on `host` over `store`, each under `context`.
    pub fn new(
        host: &'a mut ExtensionHost<'k>,
        store: &'a mut S,
        context: CallContext,
    ) -> TopLevel<'a, 'k, S> {
        TopLevel {
            host,
            store,
            context,
        }
    }
}

impl<S: VersionedStore> Calls for TopLevel<'_, '_, S> {
    fn call(&mut self, op: &str, input: Value) -> std::result::Result<Value, ExtensionError> {
        self.host
            .call(Ports::new(&mut *self.store, &self.context), op, input)
            .map(|outcome| outcome.output)
            .map_err(ExtensionError::from)
    }
}

/// Whether `identifier` is in the form of the `phase` kind's `stem` alias
/// (a phase number), so it names a phase only once resolved to a stem.
#[must_use]
pub fn is_stem_alias(identifier: &str) -> bool {
    rdm_core::builtin_kinds::builtin()
        .kind(rdm_core::builtin_kinds::PHASE)
        .and_then(|kind| kind.alias_for("stem", identifier))
        .is_some()
}

/// Why [`PlanItems::resolve`] refused an item reference.
///
/// Each variant's message names the listing command that shows what does
/// exist.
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
        }
    }
}

impl std::error::Error for WorktreeItemError {}

/// Plan items as the host's item operations report them.
pub struct PlanItems<C> {
    calls: C,
}

impl<C: Calls> PlanItems<C> {
    /// Items read through `calls`.
    pub fn new(calls: C) -> PlanItems<C> {
        PlanItems { calls }
    }

    /// `phase.show`, `task.show` or `roadmap.show` of `item` in `project`,
    /// without its body; `None` for a plan.
    fn show(
        &mut self,
        project: &str,
        item: &ItemRef,
    ) -> Option<std::result::Result<Value, ExtensionError>> {
        let (op, input) = match item {
            ItemRef::Phase { roadmap, stem } => (
                "phase.show",
                json!({ "project": project, "roadmap": roadmap, "stem": stem, "no_body": true }),
            ),
            ItemRef::Task { slug } => (
                "task.show",
                json!({ "project": project, "slug": slug, "no_body": true }),
            ),
            ItemRef::Roadmap { roadmap } => (
                "roadmap.show",
                json!({ "project": project, "slug": roadmap, "no_body": true }),
            ),
            ItemRef::Plan { .. } => return None,
        };
        Some(self.calls.call(op, input))
    }

    /// Validates that the item a worktree is to be keyed to exists,
    /// resolving a phase number to its stem. The returned item is the
    /// canonical one: a phase carries its resolved stem.
    ///
    /// # Errors
    ///
    /// [`WorktreeItemError::UnknownPhase`] when a phase number does not
    /// resolve, [`WorktreeItemError::PhaseNotFound`],
    /// [`WorktreeItemError::TaskNotFound`] or
    /// [`WorktreeItemError::RoadmapNotFound`] when the item does not
    /// exist, and [`WorktreeItemError::NoWorktree`] for an
    /// [`ItemRef::Plan`].
    pub fn resolve(
        &mut self,
        project: &str,
        item: ItemRef,
    ) -> std::result::Result<ItemRef, WorktreeItemError> {
        let shown = self.show(project, &item);
        match (item, shown) {
            (ItemRef::Phase { roadmap, stem }, Some(Ok(phase))) => match phase["stem"].as_str() {
                Some(resolved) => Ok(ItemRef::Phase {
                    roadmap,
                    stem: resolved.to_string(),
                }),
                None => Err(WorktreeItemError::PhaseNotFound { roadmap, stem }),
            },
            (ItemRef::Phase { roadmap, stem }, _) => Err(if is_stem_alias(&stem) {
                WorktreeItemError::UnknownPhase { roadmap, stem }
            } else {
                WorktreeItemError::PhaseNotFound { roadmap, stem }
            }),
            (ItemRef::Task { slug }, Some(Ok(_))) => Ok(ItemRef::Task { slug }),
            (ItemRef::Task { slug }, _) => Err(WorktreeItemError::TaskNotFound { slug }),
            (ItemRef::Roadmap { roadmap }, Some(Ok(_))) => Ok(ItemRef::Roadmap { roadmap }),
            (ItemRef::Roadmap { roadmap }, _) => {
                Err(WorktreeItemError::RoadmapNotFound { roadmap })
            }
            (item @ ItemRef::Plan { .. }, _) => {
                Err(WorktreeItemError::NoWorktree { item: item.label() })
            }
        }
    }

    /// Whether `item` is already `done`: a phase or task whose status is
    /// `done`, a roadmap with phases every one of which is terminal. An
    /// item that does not exist or cannot be read, and a plan (which keys
    /// no worktree), is not done — so `rdm worktree prune` never removes a
    /// worktree on a read error.
    pub fn is_done(&mut self, project: &str, item: &ItemRef) -> bool {
        let Some(Ok(shown)) = self.show(project, item) else {
            return false;
        };
        match item {
            ItemRef::Phase { .. } | ItemRef::Task { .. } => shown["status"] == "done",
            ItemRef::Roadmap { .. } => {
                let total = shown["total_phases"].as_u64().unwrap_or(0);
                total > 0 && shown["done_phases"].as_u64() == Some(total)
            }
            ItemRef::Plan { .. } => false,
        }
    }

    /// The `started_head` the phase or task `item` recorded, if any; `None`
    /// for any other item, or one that cannot be read.
    pub fn started_head(&mut self, project: &str, item: &ItemRef) -> Option<String> {
        if !matches!(item, ItemRef::Phase { .. } | ItemRef::Task { .. }) {
            return None;
        }
        let shown = self.show(project, item)?.ok()?;
        shown["started_head"].as_str().map(str::to_string)
    }

    /// The stem of the phase `identifier` (a stem or a number) names in
    /// `roadmap`, which must exist.
    ///
    /// # Errors
    ///
    /// [`Error::Lookup`] with `phase.show`'s error when it does not.
    pub fn phase_stem(&mut self, project: &str, roadmap: &str, identifier: &str) -> Result<String> {
        let item = ItemRef::Phase {
            roadmap: roadmap.to_string(),
            stem: identifier.to_string(),
        };
        let shown = self
            .show(project, &item)
            .expect("a phase is shown")
            .map_err(Error::Lookup)?;
        Ok(shown["stem"].as_str().unwrap_or(identifier).to_string())
    }

    /// The state of the roadmap, phase or task `target` names, as
    /// `rdm worktree current` reports it: a phase's or task's status, or a
    /// roadmap's progress. `None` for a plan or change target, or an item
    /// that cannot be read.
    pub fn state(
        &mut self,
        project: &str,
        target: &rdm_core::model::ReviewTarget,
    ) -> Option<crate::json::ItemStateJson> {
        let rdm_core::model::ReviewTarget::Item(item) = target else {
            return None;
        };
        let shown = self.show(project, item)?.ok()?;
        crate::json::ItemStateJson::from_show(target, &shown)
    }

    /// Whether the roadmap `slug` exists in `project`.
    pub fn roadmap_exists(&mut self, project: &str, slug: &str) -> bool {
        let item = ItemRef::Roadmap {
            roadmap: slug.to_string(),
        };
        matches!(self.show(project, &item), Some(Ok(_)))
    }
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

    #[test]
    fn a_phase_number_is_the_stem_alias_and_a_stem_is_not() {
        assert!(is_stem_alias("2"));
        assert!(!is_stem_alias("phase-2-ship"));
    }
}
