#![warn(missing_docs)]
//! rdm-ext-plans: rdm's built-in `plans` extension, and the plan domain it
//! serves.
//!
//! The crate owns plans' logic: the plan operations ([`ops`]: create with
//! supersede, filter, show assembly, update, delete), their refusals
//! ([`Error`]), and their JSON ([`json`]) and human output ([`display`]).
//!
//! What stays in `rdm-core` is the `plan` kind's declaration and its typed
//! view as data — `rdm_core::model::{Plan, PlanStatus}`,
//! `rdm_core::io::{load_plan, load_plan_at, write_plan, list_plans}`, and
//! the back-reference reader `rdm_core::io::plans_implementing` — because
//! core's kind registry reads it and no extension can contribute a kind
//! yet. Every other extension reads plans through this crate's `plan.*`
//! operations (phases and tasks list theirs through `plan.list`), and this
//! crate reads reviews through the reviews extension's `review.records`. A plan's
//! verdict-derived status is written here ([`ops::set_plan_status`]), when
//! the reviews extension calls `plan.apply-verdict` on submitting an
//! `approve` or `request-changes` review of the plan.
//!
//! The crate is reached two ways:
//!
//! - **`plan.*` host operations** ([`PlansExtension`]): `plan.create`,
//!   `plan.show`, `plan.list`, `plan.update` and `plan.delete`, and the
//!   operation-only `plan.apply-verdict`.
//! - **Direct calls** by `rdm plan …`, which does not run through the host.
//!
//! The crate depends on `rdm-host`, `rdm-core` and the shared
//! `rdm-extkit`, and on no other extension crate. The `rdm` binary
//! compiles it in behind its default `ext-plans` cargo feature.

pub mod display;
pub mod error;
mod extension;
pub mod json;
pub mod ops;

pub use error::{Error, Result};
pub use extension::PlansExtension;

/// The registry of the kinds core and the tasks and plans extensions
/// declare: what the unit tests read task and plan files through.
#[cfg(test)]
pub(crate) fn test_kinds() -> &'static rdm_core::kind::KindRegistry {
    static KINDS: std::sync::LazyLock<rdm_core::kind::KindRegistry> =
        std::sync::LazyLock::new(|| {
            rdm_host::ExtensionHost::builder(rdm_core::builtin_kinds::builtin())
                .extension(Box::new(rdm_ext_tasks::TasksExtension::new()))
                .extension(Box::new(crate::PlansExtension::new()))
                .build()
                .into_kinds()
        });
    &KINDS
}
