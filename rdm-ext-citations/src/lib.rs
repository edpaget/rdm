#![warn(missing_docs)]
//! rdm-ext-citations: which code comments of a project's source repository
//! cite which sections of its documents.
//!
//! A citation is a document's path and a heading, written in a comment:
//!
//! ```text
//! // docs/landing.md#refuse-a-stale-review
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
//! each.

pub mod citation;
pub mod language;
mod lines;
pub mod outline;
pub mod rust;
pub mod tree_sitter;
