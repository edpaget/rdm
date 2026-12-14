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

/// Tasks written as the task kind's typed view, for tests that need one
/// without the tasks extension.
#[cfg(test)]
pub(crate) mod test_task {
    /// A task [`seed_task`] writes. `priority` defaults to medium, `tags` to
    /// none and `body` to empty.
    #[derive(Debug, Clone)]
    pub(crate) struct SeedTask<'a> {
        pub(crate) project: &'a str,
        pub(crate) slug: &'a str,
        pub(crate) title: &'a str,
        pub(crate) priority: rdm_core::model::Priority,
        pub(crate) tags: Option<Vec<String>>,
        pub(crate) body: Option<&'a str>,
    }

    impl Default for SeedTask<'_> {
        fn default() -> Self {
            SeedTask {
                project: "",
                slug: "",
                title: "",
                priority: rdm_core::model::Priority::Medium,
                tags: None,
                body: None,
            }
        }
    }

    /// Writes `req` as an open task created today, straight through the task
    /// kind's typed view: the task operations live in the tasks extension.
    pub(crate) fn seed_task(
        store: &mut impl rdm_core::store::Store,
        req: SeedTask<'_>,
    ) -> rdm_core::error::Result<rdm_core::document::Document<rdm_core::model::Task>> {
        let doc = rdm_core::document::Document {
            frontmatter: rdm_core::model::Task {
                project: req.project.to_string(),
                title: req.title.to_string(),
                status: rdm_core::model::TaskStatus::Open,
                priority: req.priority,
                created: chrono::Local::now().date_naive(),
                tags: rdm_core::tags::normalize_optional_tags(req.tags),
                completed: None,
                commit: None,
                review_sha: None,
                review_branch: None,
                started_head: None,
                close_reason: None,
                gate_override: None,
            },
            body: req.body.unwrap_or_default().to_string(),
            unknown: rdm_core::document::UnknownKeys::default(),
        };
        rdm_core::io::write_task(store, req.project, req.slug, &doc)?;
        Ok(doc)
    }
}
