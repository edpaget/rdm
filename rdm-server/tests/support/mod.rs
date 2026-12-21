//! What the server suites serve requests with: the built-in extensions the
//! server's pages read through, as `rdm serve` hands them over.

#![allow(dead_code)]

use std::sync::LazyLock;

use rdm_host::{Extension, ExtensionHost};
use rdm_server::host::ServerHost;

/// The tasks, roadmaps, runs, plans, reviews, projects, search, links and
/// gates extensions, plus, with `git`, the host's plan-repo operations:
/// what every page reads through.
pub fn host() -> ServerHost {
    static HOST: LazyLock<ServerHost> = LazyLock::new(|| host_with(Vec::new));
    HOST.clone()
}

/// [`host`]'s extensions, then the ones `extra` makes for each request.
pub fn host_with(
    extra: impl Fn() -> Vec<Box<dyn Extension>> + Send + Sync + 'static,
) -> ServerHost {
    ServerHost::new(move || {
        let builder = ExtensionHost::builder(rdm_core::vocabulary::base_registry())
            .extension(Box::new(rdm_ext_tasks::TasksExtension::new()))
            .extension(Box::new(rdm_ext_roadmaps::RoadmapsExtension::new()))
            .extension(Box::new(rdm_ext_runs::RunsExtension::new()))
            .extension(Box::new(rdm_ext_plans::PlansExtension::new()))
            .extension(Box::new(rdm_ext_reviews::ReviewsExtension::new()))
            .extension(Box::new(rdm_ext_projects::ProjectsExtension::new()))
            .extension(Box::new(rdm_ext_search::SearchExtension::new()))
            .extension(Box::new(rdm_ext_links::LinksExtension::new()))
            .extension(Box::new(rdm_ext_gates::GatesExtension::new()));
        #[cfg(feature = "git")]
        let builder = builder.repo_operations();
        let mut builder = builder;
        for extension in extra() {
            builder = builder.extension(extension);
        }
        builder.build()
    })
}

/// `store` joined to `host`: how a suite seeds through an extension crate's
/// function that reads other plan items over the host.
pub fn hosted<'a, S: rdm_kernel::store::VersionedStore>(
    store: &'a mut S,
    host: &'a mut ExtensionHost<'static>,
) -> rdm_extkit::items::Hosted<'a, 'static, S> {
    rdm_extkit::items::Hosted::new(store, host, rdm_host::CallContext::new(None))
}
