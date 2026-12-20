#![warn(missing_docs)]
//! rdm-ext-search: rdm's built-in `search` extension, and the search and
//! backlog logic it serves.
//!
//! The crate owns fuzzy search and the backlog report built on it: the
//! search engine and its filters ([`search`]), the read-only backlog
//! grooming report ([`backlog`]), the tag inventory ([`tag`]), a search
//! hit's JSON ([`json`]), snippet truncation
//! ([`display::truncate_snippet`]) and each operation's view
//! ([`display::view`]).
//!
//! [`SearchExtension`] offers them as host operations — `search.query`
//! (`rdm search`), `backlog.report` (`rdm backlog report`) and `tag.list`
//! (`rdm tag list`, wrapping [`tag::tag_list`]) — from which
//! those commands are generated. Each runs over a
//! [`HostStore`](rdm_host::HostStore), so every read goes through the host,
//! and returns the value the command prints with `--format json`; its view
//! describes the text and markdown.
//!
//! Search reads the kinds it searches from a kind registry: every kind
//! marked searchable. The operations pass the registry the host was built over
//! ([`Host::kinds`](rdm_host::Host::kinds)), so a searchable kind
//! registered there is searched with no change here.
//!
//! The crate depends on `rdm-host`, `rdm-kernel`, `rdm-core` and the shared `rdm-extkit`,
//! and on no other extension crate. The `rdm` binary compiles it in behind
//! its default `ext-search` cargo feature.

pub mod backlog;
pub mod display;
mod error;
mod extension;
pub mod json;
pub mod search;
pub mod tag;

pub use error::Error;
pub use extension::SearchExtension;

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
