#![warn(missing_docs)]
//! rdm-ext-search: rdm's built-in `search` extension, and the search and
//! backlog logic it serves.
//!
//! The crate owns fuzzy search and the backlog report built on it: the
//! search engine and its filters ([`search`]), the read-only backlog
//! grooming report ([`backlog`]), a search hit's JSON ([`json`]) and its
//! terminal and Markdown rendering ([`display`]). The `rdm search` and
//! `rdm backlog report` commands call these functions directly, and so does
//! the extension.
//!
//! [`SearchExtension`] offers them as host operations — `search.query`
//! (`rdm search`), `backlog.report` (`rdm backlog report`) and `tag.list`
//! (`rdm tag list`, wrapping `rdm_core::ops::tag::tag_list`). Each runs over
//! a [`HostStore`](rdm_host::HostStore), so every read goes through the
//! host, and returns the value the command prints with `--format json`.
//!
//! Search reads the kinds it searches from a kind registry: every kind
//! marked searchable. The commands pass the built-in registry; the
//! operations pass the registry the host was built over
//! ([`Host::kinds`](rdm_host::Host::kinds)), so a searchable kind
//! registered there is searched with no change here.
//!
//! The crate depends on `rdm-host`, `rdm-core` and the shared `rdm-extkit`,
//! and on no other extension crate. The `rdm` binary compiles it in behind
//! its default `ext-search` cargo feature.

pub mod backlog;
pub mod display;
mod error;
mod extension;
pub mod json;
pub mod search;

pub use error::Error;
pub use extension::SearchExtension;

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

    /// Moves task `slug` of `project` to `status` through the task kind's typed
    /// view, stamping `completed` today on a terminal status and clearing it
    /// otherwise.
    pub(crate) fn set_task_status(
        store: &mut impl rdm_core::store::Store,
        project: &str,
        slug: &str,
        status: rdm_core::model::TaskStatus,
    ) -> rdm_core::error::Result<rdm_core::document::Document<rdm_core::model::Task>> {
        let mut doc = rdm_core::io::load_task(store, project, slug)?;
        doc.frontmatter.status = status;
        doc.frontmatter.completed = status
            .is_terminal()
            .then(|| chrono::Local::now().date_naive());
        rdm_core::io::write_task(store, project, slug, &doc)?;
        Ok(doc)
    }
}
