#![warn(missing_docs)]
//! rdm-ext-guidance: a project's guidance documents — the rules its source
//! repository states for the agents that plan, implement and review it —
//! parsed, checked and selected.
//!
//! Guidance lives in the source repository, not the plan repo, so this crate
//! declares no document kind. It reads one revision of that repository
//! through the read-only source port ([`tree::Tree`]), never the working
//! tree.
//!
//! - [`document`]: a guidance document's frontmatter and anchors, and every
//!   problem that makes one invalid;
//! - [`scope`]: the path globs a document applies to, and how a queried path
//!   matches them;
//! - [`citations`]: the source paths a plan item's body cites;
//! - [`select`]: which documents a stage, a reviewer and a set of paths pick
//!   out;
//! - `units`: each rule in each module its document covers, ranked, for a
//!   sweep that looks for violations;
//! - [`Error`]: what can be refused.
//!
//! [`GuidanceExtension`] offers the selection as the host operations
//! `guidance.list` and `guidance.show`, and the units as `guidance.units`.
//! `rdm guidance list`, `rdm guidance show` and `rdm guidance units` are
//! generated from them: their JSON is [`json`]'s and their text
//! [`display`]'s.
//!
//! The crate depends on `rdm-host`, `rdm-kernel`, `rdm-core` and the shared
//! `rdm-extkit`, and on no other extension crate. The `rdm` binary compiles it
//! in behind its default `ext-guidance` cargo feature.

pub mod citations;
pub mod display;
pub mod document;
mod error;
mod extension;
pub mod json;
pub mod scope;
pub mod select;
pub mod tree;
mod units;

pub use error::{Error, NotSwept, Result, RevisionRole};
pub use extension::GuidanceExtension;

/// The helpers that namespace this extension's errors and warnings.
pub(crate) const KIT: rdm_extkit::Kit = rdm_extkit::Kit::new(GuidanceExtension::NAME);

/// The markdown options every body is parsed with: GitHub's, as the
/// kernel's `rdm:` link walk parses them.
pub(crate) fn markdown_options() -> pulldown_cmark::Options {
    use pulldown_cmark::Options;
    Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_GFM
}
