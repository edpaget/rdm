//! The extension host the server reads plan items through.
//!
//! A handler never reads a task through `rdm_core`: it hands the function
//! it calls the request's store joined to a host ([`hosted`]), and every
//! task read goes through that host's `task.*` operations — served by the
//! tasks extension, the only built-in the server registers. A host is built
//! per request ([`host`]); building one registers in-process extensions
//! only, so it starts nothing.

use rdm_core::builtin_kinds::builtin;
use rdm_core::store::VersionedStore;
use rdm_extkit::items::Hosted;
use rdm_host::{CallContext, ExtensionHost};

/// A host serving the task item operations, over the built-in kinds.
#[must_use]
pub fn host() -> ExtensionHost<'static> {
    ExtensionHost::builder(builtin())
        .extension(Box::new(rdm_ext_tasks::TasksExtension::new()))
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
