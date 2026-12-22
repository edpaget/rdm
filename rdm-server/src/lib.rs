#![warn(missing_docs)]
//! rdm-server: REST API layer over rdm-core.
//!
//! The JSON API (HAL+JSON over `application/json`) is the source of truth for
//! every mutation. The HTML pages are a thin presentation layer; interactive
//! editing is delivered by a small embedded JavaScript client served at
//! `/static/edit.js` that intercepts `<form data-rdm-edit>` submissions and
//! PATCHes the resource as JSON. Users with JavaScript disabled retain
//! read-only access to every page.

// The test support shared with the integration suites names this crate.
#[cfg(test)]
extern crate self as rdm_server;

/// Code-location annotation views and the shared comment-degradation label.
pub mod annotation_views;
/// Content negotiation via the `Accept` header.
pub mod content_type;
/// The fallback handler serving the routes and assets extensions declare.
pub(crate) mod contributed;
/// Error handling: core errors to RFC 9457 Problem Details responses.
pub mod error;
/// HAL+JSON response helpers and content negotiation guards.
pub mod extract;
/// The request-forgery check every unsafe request passes.
pub(crate) mod forgery;
/// HTTP request handlers.
pub mod handlers;
/// The extension host the server is given, and handlers read plan items
/// through.
pub mod host;
/// The links of the server's pages, and "Referenced by" backlink views.
pub mod link_render;
/// RFC 9457 Problem Details for HTTP APIs.
pub mod problem;
/// Shared assembly of the detail pages' Reviews sections.
pub mod review_views;
/// Axum router construction.
pub mod router;
/// Source-repository discovery for change-review anchor resolution.
pub mod source_repo;
/// Shared application state.
pub mod state;
/// Askama template structs for HTML pages.
pub mod templates;

/// The host the unit tests serve requests with: the tasks, roadmaps, runs,
/// plans, reviews, projects, search, links and gates extensions, plus, with
/// `git`, the host's plan-repo operations.
#[cfg(test)]
pub(crate) fn test_host() -> host::ServerHost {
    static HOST: std::sync::LazyLock<host::ServerHost> = std::sync::LazyLock::new(|| {
        host::ServerHost::new(|| {
            let builder = rdm_host::ExtensionHost::builder(rdm_core::vocabulary::base_registry())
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
            builder
        })
    });
    HOST.clone()
}

/// `store` joined to `host`: how a unit test seeds through an extension
/// crate's function that reads other plan items over the host.
#[cfg(test)]
pub(crate) fn test_hosted<'a, S: rdm_kernel::store::VersionedStore>(
    store: &'a mut S,
    host: &'a mut rdm_host::ExtensionHost<'static>,
) -> rdm_extkit::items::Hosted<'a, 'static, S> {
    rdm_extkit::items::Hosted::new(store, host, rdm_host::CallContext::new(None))
}

/// The registry of the kinds [`test_host`] registers: what the unit tests
/// read plan-repo files through.
#[cfg(test)]
pub(crate) fn test_kinds() -> &'static rdm_kernel::kind::KindRegistry {
    test_host().kinds()
}

/// A [`host::Session`] over [`test_host`] and the plan repo at `root`, for a
/// request on project `demo`: what the unit tests drive operations with.
#[cfg(test)]
pub(crate) fn test_session_at(root: &std::path::Path) -> host::Session {
    let state = state::AppState {
        host: test_host(),
        loopback_only: false,
        plan_root: root.to_path_buf(),
        quick_filters: Vec::new(),
        ..Default::default()
    };
    host::test_session(&state, host::RequestCall::new("demo", None))
}

/// Operation `op`'s output on `input`, over the plan repo at `root`: how
/// the unit tests seed what an operation writes.
#[cfg(test)]
pub(crate) fn test_call(
    root: &std::path::Path,
    op: &str,
    input: serde_json::Value,
) -> serde_json::Value {
    test_session_at(root)
        .call(op, input)
        .unwrap_or_else(|err| panic!("{op}: {}", err.message))
        .output
}
