//! The extension host the server reads plan items through.
//!
//! A handler never reads a task, roadmap or phase it does not own through
//! `rdm_core`: it hands the function it calls the request's store joined to
//! a host ([`hosted`]), and every such read goes through that host's
//! `task.*`, `roadmap.*` and `phase.*` operations — served by the tasks and
//! roadmaps extensions, the built-ins the server registers. A host is built
//! per request ([`host`]); building one registers in-process extensions
//! only, so it starts nothing.
//!
//! Every read of stored documents goes through the kinds that host
//! registers ([`kinds`]): core's, and those the extensions on it declare.

use std::sync::LazyLock;

use rdm_core::builtin_kinds::builtin;
use rdm_core::kind::KindRegistry;
use rdm_core::store::VersionedStore;
use rdm_extkit::items::Hosted;
use rdm_host::{CallContext, ExtensionHost};

/// A host serving the task, roadmap and phase item operations, over core's
/// kinds. It registers the runs extension too, so run records are among the
/// documents whose links and backlinks the server shows.
#[must_use]
pub fn host() -> ExtensionHost<'static> {
    ExtensionHost::builder(builtin())
        .extension(Box::new(rdm_ext_tasks::TasksExtension::new()))
        .extension(Box::new(rdm_ext_roadmaps::RoadmapsExtension::new()))
        .extension(Box::new(rdm_ext_runs::RunsExtension::new()))
        .build()
}

/// [`host`] with the plans and reviews extensions too: the host a handler
/// whose function reads plans or reviews, or writes a plan, through the
/// host's `plan.*` and `review.*` operations is handed.
///
/// It is separate from [`host`] so that [`host`], and the [`kinds`] built
/// from it, stay exactly what every other handler reads. Neither extension
/// declares a kind or subscribes to anything, so registering them adds
/// operations only. Five handlers use it: the phase and task status
/// updates, whose `reviewed` gate reads plans and reviews; the two review
/// submits, which apply a plan review's verdict to the plan; and search,
/// which reads reviews. A handler reaching a `plan.*` or `review.*`
/// operation over [`host`] finds it unoffered.
#[must_use]
pub fn reviewing_host() -> ExtensionHost<'static> {
    ExtensionHost::builder(builtin())
        .extension(Box::new(rdm_ext_tasks::TasksExtension::new()))
        .extension(Box::new(rdm_ext_roadmaps::RoadmapsExtension::new()))
        .extension(Box::new(rdm_ext_runs::RunsExtension::new()))
        .extension(Box::new(rdm_ext_plans::PlansExtension::new()))
        .extension(Box::new(rdm_ext_reviews::ReviewsExtension::new()))
        .build()
}

/// The kinds of document the server reads: those [`host`] registers,
/// assembled once per process.
///
/// # Examples
///
/// ```
/// assert!(rdm_server::host::kinds().kind("task").is_some());
/// ```
#[must_use]
pub fn kinds() -> &'static KindRegistry {
    static KINDS: LazyLock<KindRegistry> = LazyLock::new(|| host().into_kinds());
    &KINDS
}

/// `store` joined to `host`: the store a handler writes, through which the
/// function it calls reads plan items over `host`.
pub fn hosted<'a, S: VersionedStore>(
    store: &'a mut S,
    host: &'a mut ExtensionHost<'static>,
) -> Hosted<'a, 'static, S> {
    Hosted::new(store, host, CallContext::new(None))
}
