//! How the worktrees extension reaches plan items: only through the host's
//! item operations, never by reading the store, so whichever extensions
//! serve roadmaps, phases and tasks answer for them.
//!
//! [`Calls`] is one way to make an operation call: from inside an
//! operation, through its [`HostStore`]; from outside one (the `rdm`
//! commands, tests), as a top-level call ([`TopLevel`]). [`PlanItems`]
//! answers the questions worktree policy asks of an item — does it exist
//! (resolving a phase number to its stem), is it done, what `started_head`
//! did it record — each with one item operation.
//!
//! Each question reads the item alone — `phase.get`, `task.get`,
//! `roadmap.get` — so a document elsewhere in the project that does not
//! parse (a sibling phase, a plan) cannot fail it. Only a roadmap's
//! done-ness and progress read more: its own phases, through
//! `roadmap.show`. A phase number is resolved against its roadmap's phases.
//!
//! An item that does not exist is the serving extension's own `not-found`
//! error ([`is_absent`]). Every other failure — the item's document does
//! not parse, no extension offers the operation — is passed on as the
//! operation reported it, never read as the item's absence.

use rdm_core::item_ref::ItemRef;
use rdm_core::store::VersionedStore;
use rdm_host::{CallContext, ErrorClass, ExtensionError, ExtensionHost, HostStore, Ports};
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

/// Whether `err` is the serving extension's report that the item it was
/// asked for does not exist: class `not-found`, raised by the extension
/// (`roadmaps.phase-not-found`, `tasks.task-not-found`, …) rather than by
/// the host. The host's own `not-found` — no registered extension offers
/// the operation (`host.unknown-operation`) — says nothing about the item,
/// so it is a failure like any other.
#[must_use]
pub fn is_absent(err: &ExtensionError) -> bool {
    err.class == ErrorClass::NotFound && !err.code.starts_with("host.")
}

/// Why [`PlanItems::resolve`] refused an item reference.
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

/// Plan items as the host's item operations report them.
pub struct PlanItems<C> {
    calls: C,
}

impl<C: Calls> PlanItems<C> {
    /// Items read through `calls`.
    pub fn new(calls: C) -> PlanItems<C> {
        PlanItems { calls }
    }

    /// `item` in `project` read alone — `phase.get`, `task.get` or
    /// `roadmap.get` — reading no other document but, for a phase number,
    /// its roadmap's phases; `None` for a plan.
    fn get(
        &mut self,
        project: &str,
        item: &ItemRef,
    ) -> Option<std::result::Result<Value, ExtensionError>> {
        let (op, input) = match item {
            ItemRef::Phase { roadmap, stem } => (
                "phase.get",
                json!({ "project": project, "roadmap": roadmap, "stem": stem }),
            ),
            ItemRef::Task { slug } => ("task.get", json!({ "project": project, "slug": slug })),
            ItemRef::Roadmap { roadmap } => (
                "roadmap.get",
                json!({ "project": project, "slug": roadmap }),
            ),
            ItemRef::Plan { .. } => return None,
        };
        Some(self.calls.call(op, input))
    }

    /// What `item`'s state is read from: a phase or task alone (as
    /// [`get`](Self::get) reads it), a roadmap with its own phases
    /// (`roadmap.show`, without its body), whose statuses its done-ness and
    /// progress are; `None` for a plan.
    fn with_state(
        &mut self,
        project: &str,
        item: &ItemRef,
    ) -> Option<std::result::Result<Value, ExtensionError>> {
        match item {
            ItemRef::Roadmap { roadmap } => Some(self.calls.call(
                "roadmap.show",
                json!({ "project": project, "slug": roadmap, "no_body": true }),
            )),
            other => self.get(project, other),
        }
    }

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
    pub fn resolve(
        &mut self,
        project: &str,
        item: ItemRef,
    ) -> std::result::Result<ItemRef, WorktreeItemError> {
        let Some(got) = self.get(project, &item) else {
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
            (ItemRef::Phase { roadmap, stem }, Err(_)) => Err(if is_stem_alias(&stem) {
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

    /// Whether `item` is already `done`: a phase or task whose status is
    /// `done`, a roadmap with phases every one of which is terminal. A
    /// phase or task is read alone; a roadmap with its own phases, so one
    /// of them that does not parse leaves it not done. An item that does
    /// not exist or cannot be read, and a plan (which keys no worktree), is
    /// not done — so `rdm worktree prune` never removes a worktree on a
    /// read error.
    pub fn is_done(&mut self, project: &str, item: &ItemRef) -> bool {
        let Some(Ok(read)) = self.with_state(project, item) else {
            return false;
        };
        match item {
            ItemRef::Phase { .. } | ItemRef::Task { .. } => read["status"] == "done",
            ItemRef::Roadmap { .. } => {
                let total = read["total_phases"].as_u64().unwrap_or(0);
                total > 0 && read["done_phases"].as_u64() == Some(total)
            }
            ItemRef::Plan { .. } => false,
        }
    }

    /// The `started_head` the phase or task `item` recorded, read from the
    /// item alone: `None` when it recorded none, when it does not exist (it
    /// records nothing), and for any other kind of item.
    ///
    /// # Errors
    ///
    /// [`Error::Lookup`] with the item operation's error when the item
    /// cannot be read for any other reason — its document does not parse,
    /// no extension offers the operation — so a failed read never passes
    /// for "no `started_head`", which would widen a review's range to the
    /// merge-base with the default branch.
    pub fn started_head(&mut self, project: &str, item: &ItemRef) -> Result<Option<String>> {
        if !matches!(item, ItemRef::Phase { .. } | ItemRef::Task { .. }) {
            return Ok(None);
        }
        match self.get(project, item) {
            Some(Ok(read)) => Ok(read["started_head"].as_str().map(str::to_string)),
            Some(Err(err)) if !is_absent(&err) => Err(Error::Lookup(err)),
            Some(Err(_)) | None => Ok(None),
        }
    }

    /// The stem of the phase `identifier` (a stem or a number) names in
    /// `roadmap`, which must exist.
    ///
    /// # Errors
    ///
    /// [`Error::Lookup`] with `phase.get`'s error when it does not, or
    /// cannot be read.
    pub fn phase_stem(&mut self, project: &str, roadmap: &str, identifier: &str) -> Result<String> {
        let item = ItemRef::Phase {
            roadmap: roadmap.to_string(),
            stem: identifier.to_string(),
        };
        let read = self
            .get(project, &item)
            .expect("a phase is read")
            .map_err(Error::Lookup)?;
        Ok(read["stem"].as_str().unwrap_or(identifier).to_string())
    }

    /// The state of the roadmap, phase or task `target` names, as
    /// `rdm worktree current` reports it: a phase's or task's status (read
    /// alone), or a roadmap's progress (read with its phases). `None` for a
    /// plan or change target, or an item that cannot be read.
    pub fn state(
        &mut self,
        project: &str,
        target: &rdm_core::model::ReviewTarget,
    ) -> Option<crate::json::ItemStateJson> {
        let rdm_core::model::ReviewTarget::Item(item) = target else {
            return None;
        };
        let read = self.with_state(project, item)?.ok()?;
        crate::json::ItemStateJson::from_show(target, &read)
    }

    /// Whether the roadmap `slug` exists in `project`, reading its own
    /// document alone.
    ///
    /// # Errors
    ///
    /// [`Error::Lookup`] with `roadmap.get`'s error when it fails for any
    /// reason but the roadmap's absence.
    pub fn roadmap_exists(&mut self, project: &str, slug: &str) -> Result<bool> {
        let item = ItemRef::Roadmap {
            roadmap: slug.to_string(),
        };
        match self.get(project, &item).expect("a roadmap is read") {
            Ok(_) => Ok(true),
            Err(err) if is_absent(&err) => Ok(false),
            Err(err) => Err(Error::Lookup(err)),
        }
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

    #[test]
    fn only_the_serving_extensions_not_found_is_the_items_absence() {
        let error = |code: &str, class| ExtensionError::new(code, "message", class);
        assert!(is_absent(&error(
            "roadmaps.phase-not-found",
            ErrorClass::NotFound
        )));
        assert!(is_absent(&error(
            "tasks.task-not-found",
            ErrorClass::NotFound
        )));
        assert!(!is_absent(&error(
            "host.unknown-operation",
            ErrorClass::NotFound
        )));
        assert!(!is_absent(&error(
            "roadmaps.frontmatter-parse",
            ErrorClass::InvalidInput
        )));
    }
}
