//! The registry a host starts from: [`base_registry`] under its old name.
//!
//! Core declares no kind. Every kind rdm stores — `task`, `plan`, `roadmap`,
//! `phase`, `review` and `run` — is declared by the extension that owns it,
//! and the extension host registers them on this registry. This module is
//! removed next; [`base_registry`] and the names re-exported here are in
//! [`vocabulary`](crate::vocabulary).
//!
//! A project is not a kind: it is the scope every layout binds as
//! `{project}`, and `project.md` and `rdm.toml` stay where
//! [`paths`](crate::paths) puts them.
//!
//! [`base_registry`]: crate::vocabulary::base_registry

use crate::kind::KindRegistry;

pub use crate::vocabulary::{
    ACTIVE, ARCHIVE, CHANGE, IMPLEMENTS, PHASE, PLAN, RESERVED_ROADMAP_SLUGS, REVIEW, ROADMAP,
    TASK, is_reserved_roadmap_slug, legacy_phase_remainder, phase_stem_alias_form,
};

/// The registry a host starts from, with [`CHANGE`] reserved and no kind
/// registered: [`base_registry`](crate::vocabulary::base_registry).
///
/// To register a kind on it, register it on a clone.
///
/// # Examples
///
/// ```
/// use rdm_core::builtin_kinds::{CHANGE, builtin};
///
/// assert_eq!(builtin().kinds().count(), 0);
/// assert!(builtin().reserved(CHANGE).is_some());
/// ```
#[must_use]
pub fn builtin() -> &'static KindRegistry {
    crate::vocabulary::base_registry()
}
