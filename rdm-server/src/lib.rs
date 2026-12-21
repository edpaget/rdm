#![warn(missing_docs)]
//! rdm-server: REST API layer over rdm-core.
//!
//! The JSON API (HAL+JSON over `application/json`) is the source of truth for
//! every mutation. The HTML pages are a thin presentation layer; interactive
//! editing is delivered by a small embedded JavaScript client served at
//! `/static/edit.js` that intercepts `<form data-rdm-edit>` submissions and
//! PATCHes the resource as JSON. Users with JavaScript disabled retain
//! read-only access to every page.

/// Code-location annotation views and the shared comment-degradation label.
pub mod annotation_views;
/// Content negotiation via the `Accept` header.
pub mod content_type;
/// Error handling: core errors to RFC 9457 Problem Details responses.
pub mod error;
/// HAL+JSON response helpers and content negotiation guards.
pub mod extract;
/// HAL (Hypertext Application Language) response types.
pub mod hal;
/// HTTP request handlers.
pub mod handlers;
/// The extension host handlers read plan items through.
pub mod host;
/// Classification of resolved `rdm:` links into renderable actions, and
/// "Referenced by" backlink views.
pub mod link_render;
/// Markdown-to-HTML rendering.
pub mod markdown;
/// RFC 9457 Problem Details for HTTP APIs.
pub mod problem;
/// Shared assembly of the detail pages' Reviews sections.
pub mod review_views;
/// Axum router construction.
pub mod router;
/// Selection→anchor derivation for the web select-to-anchor flow.
pub mod selection;
/// Source-repository discovery for change-review anchor resolution.
pub mod source_repo;
/// Shared application state.
pub mod state;
/// Askama template structs for HTML pages.
pub mod templates;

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
                .extension(Box::new(rdm_ext_reviews::ReviewsExtension::new()))
                .build()
                .into_kinds()
        });
    &KINDS
}
