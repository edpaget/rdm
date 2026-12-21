//! The extension host the server reads plan items through.
//!
//! A handler never reads a task, roadmap or phase it does not own through
//! `rdm_core`: it hands the function it calls the request's store joined to
//! a host ([`hosted`]), and every such read goes through that host's
//! `task.*`, `roadmap.*`, `phase.*`, `plan.*` and `review.*` operations —
//! served by the built-in extensions the server registers. A host is built
//! per request ([`host`]); building one registers in-process extensions
//! only, so it starts nothing.
//!
//! Every read of stored documents goes through the kinds that host
//! registers ([`kinds`]): core's, and those the extensions on it declare.

use std::sync::LazyLock;

use rdm_core::vocabulary::base_registry;
use rdm_extkit::items::Hosted;
use rdm_host::{CallContext, ExtensionHost};
use rdm_kernel::kind::KindRegistry;
use rdm_kernel::store::VersionedStore;

/// The one host every handler reads and writes plan items through, over
/// the base registry: the tasks, roadmaps, runs, plans and reviews
/// extensions, which declare every kind the server reads.
/// Run records are among the documents whose links and backlinks the
/// server shows; the `reviewed` gate, the review submits and search read
/// plans and reviews through its `plan.*` and `review.*` operations.
/// With the `git` feature it also serves the host's own plan-repo
/// operations (`repo.*`, `session.*`, `remote.*`).
#[must_use]
pub fn host() -> ExtensionHost<'static> {
    let builder = ExtensionHost::builder(base_registry())
        .extension(Box::new(rdm_ext_tasks::TasksExtension::new()))
        .extension(Box::new(rdm_ext_roadmaps::RoadmapsExtension::new()))
        .extension(Box::new(rdm_ext_runs::RunsExtension::new()))
        .extension(Box::new(rdm_ext_plans::PlansExtension::new()))
        .extension(Box::new(rdm_ext_reviews::ReviewsExtension::new()));
    // The host's own plan-repo operations, over a git plan repo.
    #[cfg(feature = "git")]
    let builder = builder.repo_operations();
    builder.build()
}

/// The kinds of document the server reads: those [`host`] registers,
/// assembled once per process.
///
/// # Examples
///
/// ```
/// let kinds = rdm_server::host::kinds();
/// for kind in ["task", "plan", "review"] {
///     assert!(kinds.kind(kind).is_some(), "{kind}");
/// }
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
