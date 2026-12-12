//! The binary's extension host: the built-in extensions compiled in by
//! cargo feature, registered on rdm's own kinds.

use rdm_host::ExtensionHost;

/// The extension host over `rdm_core::builtin_kinds::builtin()`, with every
/// built-in extension this build compiled in: the `kernel` extension
/// always, `reviews` under `ext-reviews`, `roadmaps` under `ext-roadmaps`, `links` under `ext-links`, `runs` under `ext-runs`, `plans` under `ext-plans`, `search` under `ext-search`, `tasks` under the `ext-tasks` feature and `projects` under
/// `ext-projects`.
pub(crate) fn builtin_host() -> ExtensionHost<'static> {
    let builder = ExtensionHost::builder(rdm_core::builtin_kinds::builtin());
    #[cfg(feature = "ext-tasks")]
    let builder = builder.extension(Box::new(rdm_ext_tasks::TasksExtension::new()));
    #[cfg(feature = "ext-projects")]
    let builder = builder.extension(Box::new(rdm_ext_projects::ProjectsExtension::new()));
    #[cfg(feature = "ext-search")]
    let builder = builder.extension(Box::new(rdm_ext_search::SearchExtension::new()));
    #[cfg(feature = "ext-plans")]
    let builder = builder.extension(Box::new(rdm_ext_plans::PlansExtension::new()));
    #[cfg(feature = "ext-runs")]
    let builder = builder.extension(Box::new(rdm_ext_runs::RunsExtension::new()));
    #[cfg(feature = "ext-links")]
    let builder = builder.extension(Box::new(rdm_ext_links::LinksExtension::new()));
    #[cfg(feature = "ext-roadmaps")]
    let builder = builder.extension(Box::new(rdm_ext_roadmaps::RoadmapsExtension::new()));
    #[cfg(feature = "ext-reviews")]
    let builder = builder.extension(Box::new(rdm_ext_reviews::ReviewsExtension::new()));
    builder.build()
}
