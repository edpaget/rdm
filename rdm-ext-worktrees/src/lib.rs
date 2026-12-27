#![warn(missing_docs)]
//! rdm-ext-worktrees: rdm's built-in `worktrees` extension, and the
//! worktree domain it serves.
//!
//! The crate owns worktree policy: the read-only probe that observes an
//! item's worktree for the `reviewed` gate ([`probe`]), the review-source
//! pin a review of an item binds ([`source`]), the worktree side of a
//! `phase update`/`task update` status write ([`status`]), how it reaches
//! plan items ([`items`]), the `rdm worktree` compositions over `rdm-git`
//! ([`commands`]), whether a branch can land ([`landing`]), with their JSON
//! ([`json`]) and views ([`display`]), and `rdm verify run` ([`verify`]), plus its refusals
//! ([`Error`]).
//!
//! What stays in `rdm-core` is the observation vocabulary
//! (`rdm_core::worktree::{WorktreeCheck, WorktreeObservation}`), the data
//! this crate answers in and the gates extension reads — the two may not
//! depend on each other — and the phase/task half of a status write
//! (`rdm_core::ops::status_write`: the stamp, the needs-review warning, and
//! the `SourceBinding`/`WorktreeStatus` it exchanges with this crate). The
//! git mechanics (`ItemRef`, adding, listing and removing worktrees,
//! `GitWorktreeRepo`) are `rdm-git`'s.
//!
//! The crate is reached through its host operations
//! ([`WorktreesExtension`]): `review.source` and `worktree.status`, which
//! the `phase.update` and `task.update` operations call for the worktree
//! side of their write, and the local operations `worktree.add`,
//! `worktree.list`, `worktree.current`, `worktree.land-check`,
//! `worktree.land-record`, `worktree.remove`, `worktree.prune`, `worktree.throwaway`,
//! `worktree.throwaway-remove` and `verify.run`, which the generated
//! `rdm worktree …` and `rdm verify run` commands run.
//!
//! It reads plan items only through the host's item operations
//! (the shared `rdm_extkit::items::PlanItems`, re-exported as
//! [`items::PlanItems`]): each item alone through `phase.get`, `task.get`
//! and `roadmap.get`, and a roadmap's progress through `roadmap.show` —
//! never the store. Which change reviews approve a phase it asks
//! `gate.approvals`.
//! It depends on `rdm-host`, `rdm-kernel`, `rdm-core`, the shared `rdm-extkit`, and on
//! `rdm-git` for the code-repository compositions behind its local
//! operations and for that ref (its other operations read git only through
//! the host's workspace ports) — and on no other extension crate. The
//! `rdm` binary compiles it in behind its default `ext-worktrees` cargo
//! feature.

pub mod commands;
pub mod display;
pub mod error;
mod extension;
pub mod items;
pub mod json;
mod keeping;
pub mod landing;
pub mod probe;
mod record;
pub mod source;
pub mod status;
pub mod verify;

pub use error::{Error, Result};
pub use extension::WorktreesExtension;
pub use items::{Calls, PlanItems, TopLevel};
