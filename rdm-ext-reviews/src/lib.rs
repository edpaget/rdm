#![warn(missing_docs)]
//! rdm-ext-reviews: rdm's built-in `reviews` extension, and the review
//! domain it serves.
//!
//! The crate owns reviews' logic: the review operations ([`ops`]: create,
//! comment, submit, transition, query, delete), comment anchoring
//! ([`anchor`]), change reviews ([`change`]: change targets, follow-ups,
//! hunk parsing, change anchors), each comment's coarsest true target
//! ([`comment_target`]), the needs-review queue and its restamping
//! ([`pending`]), their refusals ([`Error`]), and their JSON ([`json`]) and
//! human output ([`display`]).
//!
//! The crate also owns the `review` kind: its declaration ([`kind`]: the
//! [`KindSpec`](rdm_kernel::kind::KindSpec), its view check, its
//! commit-reference hook, its `rdm describe` entry and its path), its typed
//! view as data ([`model`]: [`Review`](model::Review) and its comments,
//! anchors, states and verdicts) and the reading and writing of review
//! files ([`io`]). What stays in `rdm-core` is what crates that do not
//! depend on this one share: the item-reference grammar
//! (`rdm_core::model::ReviewTarget` and
//! `rdm_core::model::parse_review_target_ref`) and the code-annotation
//! vocabulary in `rdm_core::kind_links`.
//!
//! The crate is reached three ways:
//!
//! - **`review.*` host operations** ([`ReviewsExtension`]): `review.blocked`,
//!   `review.list`, `review.requests`, `review.settled`, `review.gating`, `review.show`,
//!   `review.start`, `review.comment`, `review.submit`, `review.update`,
//!   `review.pending`, `review.restamp`, `review.delete`, and the read-only
//!   `review.annotations`, the review comments anchored on a code location,
//!   which `link.backlinks` calls, and the read-only `review.records`, every
//!   review of a project as recorded ([`json::ReviewRecordJson`]), which
//!   other extensions read reviews through.
//! - **Direct calls** by the adapters that do not run through the host:
//!   `rdm review …`, `rdm backlinks`, and the HTTP server.
//! - **[`comment_annotations`]**, the review half of a code location's
//!   reverse lookup, which the server composes with the links extension's
//!   document links.
//!
//! The crate depends on `rdm-host`, `rdm-kernel`, `rdm-core` and the shared
//! `rdm-extkit`, and on no other extension crate. The `rdm` binary
//! compiles it in behind its default `ext-reviews` cargo feature.

pub mod anchor;
pub mod change;
pub mod comment_target;
pub mod display;
pub mod error;
mod extension;
pub mod io;
pub mod json;
pub mod kind;
pub mod model;
pub mod ops;
pub mod pending;
pub mod selection;

pub use error::{Error, Result};
pub use extension::ReviewsExtension;
pub use ops::comment_annotations;

/// The registry of the kinds core and the extensions that own them
/// declare: what the unit tests read plan-repo files through.
#[cfg(test)]
pub(crate) fn test_kinds() -> &'static rdm_kernel::kind::KindRegistry {
    static KINDS: std::sync::LazyLock<rdm_kernel::kind::KindRegistry> =
        std::sync::LazyLock::new(|| {
            rdm_host::ExtensionHost::builder(rdm_core::vocabulary::base_registry())
                .extension(Box::new(rdm_ext_tasks::TasksExtension::new()))
                .extension(Box::new(rdm_ext_roadmaps::RoadmapsExtension::new()))
                .extension(Box::new(rdm_ext_plans::PlansExtension::new()))
                .extension(Box::new(crate::ReviewsExtension::new()))
                .build()
                .into_kinds()
        });
    &KINDS
}
