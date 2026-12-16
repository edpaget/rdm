//! The search extension's errors: a core error the search and backlog
//! logic passes on, or the error of a host item operation it read through.
//!
//! Both are transparent: an error prints as the error it wraps, so a
//! message reads exactly as it did when the backlog read tasks through
//! `rdm-core`.

use std::fmt;

use rdm_extkit::Kit;
use rdm_host::ExtensionError;

/// Errors the search and the backlog report return.
#[derive(Debug)]
pub enum Error {
    /// An `rdm_core` error: a project, roadmap or phase that cannot be read.
    Core(rdm_core::error::Error),
    /// A host item operation (`task.records`, `review.records`) failed:
    /// that operation's
    /// error, whose message this one prints and whose code and class it
    /// keeps.
    Host(ExtensionError),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Core(err) => fmt::Display::fmt(err, f),
            Error::Host(err) => f.write_str(&err.message),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            // Transparent: the core error's own source, not the core error,
            // so a chain does not print its message twice.
            Error::Core(err) => std::error::Error::source(err),
            Error::Host(_) => None,
        }
    }
}

impl From<rdm_core::error::Error> for Error {
    fn from(err: rdm_core::error::Error) -> Self {
        Error::Core(err)
    }
}

impl From<ExtensionError> for Error {
    fn from(err: ExtensionError) -> Self {
        Error::Host(err)
    }
}

impl Error {
    /// The error as the search extension reports it from an operation: a
    /// core error through `kit`'s core mapping, a host operation's error as
    /// that operation reported it.
    #[must_use]
    pub fn into_extension_error(self, kit: Kit) -> ExtensionError {
        match self {
            Error::Core(err) => kit.core(err),
            Error::Host(err) => err,
        }
    }
}
