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

/// The extensions the unit tests serve requests with.
#[cfg(test)]
#[path = "../tests/support/ext.rs"]
pub(crate) mod test_ext;
