#![warn(missing_docs)]
//! rdm-html: what rdm's HTML pages and HAL documents are rendered with,
//! whoever serves them — `rdm-server`'s generic pages and the web
//! extension's.
//!
//! It holds the markdown renderer ([`markdown`]), the classification of a
//! text's `rdm:` links into what a page shows for each ([`links`]), the HAL
//! resource types ([`hal`]), the stylesheet ([`STYLES_CSS`]) and the page
//! frame: `templates/base.html`, which another crate's askama template
//! extends by its path relative to that template
//! (`{% extends "../../rdm-html/templates/base.html" %}`).
//!
//! It implements no extension and serves nothing, so both of its consumers
//! can depend on it, and it on neither.

/// HAL (Hypertext Application Language) response types.
pub mod hal;
/// Classification of a text's resolved `rdm:` links into what a page shows.
pub mod links;
/// Markdown-to-HTML rendering.
pub mod markdown;

/// The stylesheet of every page, which `templates/base.html` inlines unless
/// a page that extends it links it instead.
pub const STYLES_CSS: &str = include_str!("../assets/styles.css");
