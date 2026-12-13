//! Domain operations for plan repo entities.
//!
//! Each sub-module groups the CRUD operations for one entity type.
//! All functions take `&impl Store` or `&mut impl Store` and are
//! usable with any [`Store`](crate::store::Store) implementation.

/// Read-only backlog grooming report: stale tasks, duplicate clusters, tag
/// clusters, archivable roadmaps.
pub mod backlog;
/// The write-time `reviewed` transition gate: approved plan, approving change
/// review, clean worktree.
pub mod gate;
/// Revision history of a phase or task: every committed revision, parsed.
pub mod history;
/// Shared timestamp-id generation and collision probing for id-keyed kinds
/// (reviews here, runs in the runs extension).
pub mod id;
/// Plan repo initialization.
pub mod init;
/// Resolution of parsed `rdm:` links (item existence, code-link rev/URL)
/// and backlink discovery (what references a given target).
pub mod links;
/// `rdm migrate links`: respell a plan repo's bare references as `rdm:`
/// links, surgically, in one changeset.
pub mod migrate;
/// Next-actionable-phase selection for a single roadmap.
pub mod next;
/// Phase operations: list, create, update, remove, resolve.
pub mod phase;
/// Implementation-plan operations: create, list, update, delete, and the
/// review-derived status flips.
pub mod plan;
/// Project operations: create, list.
pub mod project;
/// Review operations: enumerate items awaiting review.
pub mod review;
/// Review-document operations: create, comment, submit, transition, list,
/// delete.
pub mod reviews;
/// Roadmap operations: create, update, delete, list, archive, split, dependencies.
pub mod roadmap;
/// Run-record operations: record, unit start/end, close, list.
pub mod runs;
/// What `phase update`/`task update` read from the invoking environment
/// before a status write.
pub mod status_write;
/// Tag inventory: tags in use across a project's roadmaps and tasks, with
/// counts.
pub mod tag;
/// Task operations: create, update, list, promote.
pub mod task;
/// Request types for the `update` operations (`BodyUpdate` / `TitleUpdate` /
/// `TagsUpdate` / `PriorityUpdate` / `DifficultyUpdate` / `ModelTierUpdate` /
/// `ReasonUpdate`).
pub mod update;

pub use gate::{GateDecision, GateOverrideRequest, ReviewedGate, check_reviewed_gate};
pub use links::{backlinks, build_web_url, resolve_code_link, resolve_item_link, resolve_link};
pub use phase::CreatePhase;
pub use plan::CreatePlan;
pub use reviews::CreateReview;
pub use roadmap::CreateRoadmap;
pub use runs::CreateRun;
pub use task::CreateTask;
pub use update::{
    BodyUpdate, DifficultyUpdate, GateOverrideUpdate, ModelTierUpdate, PriorityUpdate,
    ReasonUpdate, TagsUpdate, TitleUpdate,
};

use crate::error::Result;
use crate::store::Store;

/// Runs a mutating operation as a single transaction: one entity write, one
/// flush.
///
/// This is the one seam every frontend (CLI, server) should route
/// mutations through. The mutating ops in this module are *commit-free* — they
/// stage their writes but never commit — so `mutate` owns the single flush.
///
/// `f` receives the store and performs the entity write (e.g.
/// [`roadmap::create_roadmap`]). The single trailing [`Store::commit`] flushes
/// the staged writes to disk without creating a git commit; landing a real
/// commit is the separate, explicit responsibility of the store's commit-now
/// pathway.
///
/// A mutation touches only the paths `f` authored: no derived file exists any
/// longer, so the changeset a mutation produces always contains authored
/// paths only.
///
/// # Errors
///
/// Propagates any error from `f` or from the commit. On error nothing is
/// committed; the caller may discard the staged changes.
pub fn mutate<S: Store, T>(store: &mut S, f: impl FnOnce(&mut S) -> Result<T>) -> Result<T> {
    let out = f(store)?;
    store.commit()?;
    Ok(out)
}
