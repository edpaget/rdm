#![warn(missing_docs)]
//! rdm-ext-citations: which code comments of a project's source repository
//! cite which sections of its documents, and the tour of a change in the order
//! of those sections.
//!
//! A citation is a document's path and a heading, written in a comment:
//!
//! ```text
//! // specs/landing.md#refuse-a-stale-review
//! // Compares the reviewed head with the branch tip.
//! ```
//!
//! Only the code names the document; the document never names the code.
//!
//! What a language looks like is known to its definition alone:
//!
//! - [`language`]: the interface a language is read through, and the
//!   [`Languages`](language::Languages) a host knows;
//! - [`outline`]: a file's comments and items, and which item each comment
//!   covers, whatever the language;
//! - [`tree_sitter`]: a language read through a tree-sitter grammar, which
//!   makes adding one a matter of data;
//! - [`rust`]: that data for Rust, the one language rdm ships.
//!
//! [`citation`] finds the citations in a comment and the text that goes with
//! each. [`diff`] finds the lines two versions of a file do not share, and
//! [`place`] what explains each of them.
//!
//! [`CitationsExtension`] offers three lookups over one committed revision of
//! the source repository as the host operations `citation.to`,
//! `citation.from` and `citation.list`, from which the commands `rdm citation
//! to`, `from` and `list` are generated: their JSON is [`json`]'s and their
//! text [`display`]'s. `tour.show` is `rdm tour`, with the JSON of
//! [`tour_json`] and the text of [`tour_display`], and `tour.page` answers the
//! route of the same tour as a page. [`Error`] is what they refuse.
//!
//! The source paths a *plan item* cites are something else, and the guidance
//! extension's (`rdm_ext_guidance::citations`): there a document of the plan
//! repo names code, here code names a document of its own repository.
//!
//! The crate depends on `rdm-host`, `rdm-core`, `rdm-kernel` and the shared
//! `rdm-extkit`, and on no other extension crate. The `rdm` binary compiles it
//! in behind its default `ext-citations` cargo feature.

mod changed;
pub mod citation;
pub mod diff;
pub mod display;
pub mod document;
mod error;
mod extension;
mod gather;
pub mod json;
pub mod language;
mod lines;
mod lookup;
pub mod outline;
mod outlines;
mod page;
pub mod place;
mod present;
mod range;
mod room;
pub mod rust;
mod scan;
mod tour;
pub mod tour_display;
pub mod tour_json;
pub mod tree_sitter;

pub use error::{Error, Result};
pub use extension::CitationsExtension;

/// The helpers that namespace this extension's errors and warnings.
pub(crate) const KIT: rdm_extkit::Kit = rdm_extkit::Kit::new(CitationsExtension::NAME);
