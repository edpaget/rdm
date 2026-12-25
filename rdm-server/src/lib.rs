#![warn(missing_docs)]
//! rdm-server: rdm over HTTP.
//!
//! The server names no extension. Its embedder hands it a host
//! ([`host::ServerHost`]), and it serves what that host offers:
//!
//! - every operation at `/ops` ([`handlers::ops`]) and every document at
//!   `/projects/{project}/docs` ([`handlers::docs`]);
//! - the routes and assets extensions declare, at `/x/<extension>/` or where
//!   the embedder mounts them. The project pages are such routes, the `web`
//!   extension's, which `rdm serve` mounts at `/`.
//!
//! The JSON behind an operation is the source of truth for every mutation;
//! the HTML pages are a presentation of it.

// The test support shared with the integration suites names this crate.
#[cfg(test)]
extern crate self as rdm_server;

/// What each request may do, decided in one layer in front of the routes.
pub mod access;
/// Content negotiation via the `Accept` header.
pub mod content_type;
/// The fallback handler serving the routes and assets extensions declare.
pub(crate) mod contributed;
/// Error handling: core errors to RFC 9457 Problem Details responses.
pub mod error;
/// The request-forgery check every request passes.
pub mod forgery;
/// The isolated `git` the unit tests run.
#[cfg(all(test, feature = "git"))]
#[path = "../../rdm-git/src/git_test_support.rs"]
mod git_test_support;
/// HTTP request handlers.
pub mod handlers;
/// The operator's service that says what each request may do.
pub mod hook;
/// The extension host the server is given, and handlers read plan items
/// through.
pub mod host;
/// Reaching a service on this machine, and none but that.
pub mod loopback;
/// RFC 9457 Problem Details for HTTP APIs.
pub mod problem;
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
