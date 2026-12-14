//! The extension host the server reads plan items through.
//!
//! A handler never reads a task, roadmap or phase it does not own through
//! `rdm_core`: it hands the function it calls the request's store joined to
//! a host ([`hosted`]), and every such read goes through that host's
//! `task.*`, `roadmap.*` and `phase.*` operations — served by the tasks and
//! roadmaps extensions, the built-ins the server registers. A host is built
//! per request ([`host`]); building one registers in-process extensions
//! only, so it starts nothing.

use rdm_core::builtin_kinds::builtin;
use rdm_core::store::VersionedStore;
use rdm_extkit::items::Hosted;
use rdm_host::{CallContext, ExtensionHost};

/// A host serving the task, roadmap and phase item operations, over the
/// built-in kinds.
#[must_use]
pub fn host() -> ExtensionHost<'static> {
    ExtensionHost::builder(builtin())
        .extension(Box::new(rdm_ext_tasks::TasksExtension::new()))
        .extension(Box::new(rdm_ext_roadmaps::RoadmapsExtension::new()))
        .build()
}

/// `store` joined to `host`: the store a handler writes, through which the
/// function it calls reads plan items over `host`.
pub fn hosted<'a, S: VersionedStore>(
    store: &'a mut S,
    host: &'a mut ExtensionHost<'static>,
) -> Hosted<'a, 'static, S> {
    Hosted::new(store, host, CallContext::new(None))
}
