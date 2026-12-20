#![warn(missing_docs)]
//! rdm-ext-plans: rdm's built-in `plans` extension, and the plan domain it
//! serves.
//!
//! The crate owns plans' logic: the plan operations ([`ops`]: create with
//! supersede, filter, show assembly, update, delete), their refusals
//! ([`Error`]), and their JSON ([`json`]) and views ([`display`]).
//!
//! The extension declares the `plan` kind ([`rdm_host::Extension::kinds`]),
//! and the crate holds its declaration and typed view: the spec
//! [`kind::PLAN_KIND`] with its path builder [`kind::plan_path`], the
//! frontmatter [`model::Plan`] and its [`model::PlanStatus`], the readers
//! and writer [`io::load_plan`], [`io::load_plan_at`], [`io::write_plan`]
//! and [`io::list_plans`], the back-reference reader
//! [`io::plans_implementing`], and the error [`Error::PlanNotFound`] those
//! readers raise. A registry knows the kind only once this extension is on
//! its host: `rdm_core::vocabulary::base_registry()` alone does not. Every
//! other extension reads plans through this crate's `plan.*`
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
//! The crate depends on `rdm-host`, `rdm-kernel`, `rdm-core` and the shared
//! `rdm-extkit`, and on no other extension crate. The `rdm` binary
//! compiles it in behind its default `ext-plans` cargo feature.

pub mod display;
pub mod error;
mod extension;
pub mod io;
pub mod json;
pub mod kind;
pub mod model;
pub mod ops;

pub use error::{Error, Result};
pub use extension::PlansExtension;

/// The registry of the kinds core and the extensions that own them
/// declare: what the unit tests read plan-repo files through.
#[cfg(test)]
pub(crate) fn test_kinds() -> &'static rdm_kernel::kind::KindRegistry {
    static KINDS: std::sync::LazyLock<rdm_kernel::kind::KindRegistry> =
        std::sync::LazyLock::new(|| {
            rdm_host::ExtensionHost::builder(rdm_core::vocabulary::base_registry())
                .extension(Box::new(rdm_ext_tasks::TasksExtension::new()))
                .extension(Box::new(rdm_ext_roadmaps::RoadmapsExtension::new()))
                .extension(Box::new(crate::PlansExtension::new()))
                .build()
                .into_kinds()
        });
    &KINDS
}
