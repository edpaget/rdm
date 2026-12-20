//! The `rdm:` link grammar over rdm's own kinds.
//!
//! The grammar itself — [`Link`], [`LinkParseError`], [`parse_in`],
//! [`extract_links_in`] and [`LinkDiagnostic`] — is the kernel's
//! (`rdm_kernel::link`), re-exported here. A caller parses a document
//! reference against the registry its host assembled.
//!
//! What a link resolves to, and which documents link to a target, are
//! answered by the links extension (`rdm_ext_links::ops`) over the
//! [edge table](crate::edge).

pub use rdm_kernel::link::*;
