//! The roadmaps extension's errors: the refusal of consolidating a task
//! twice, plus every `rdm_core` error the roadmap and phase logic passes on
//! and every host operation error it meets reading an item it does not own.
//!
//! [`Error::Core`] is transparent: it prints as the core error prints and
//! hands on the core error's own source, so an error chain reads exactly as
//! it did when the logic lived in `rdm-core`. [`Error::Host`] prints the
//! operation's message and keeps its code and class. Every refusal's text
//! is the text it had before it moved here, byte for byte, and
//! [`Error::into_extension_error`] gives it the code
//! (`roadmaps.<variant>`) and class it had.

use std::fmt;

use rdm_extkit::{Kit, kebab};
use rdm_host::{ErrorClass, ExtensionError};

/// Errors the roadmap and phase logic returns.
#[derive(Debug)]
pub enum Error {
    /// An `rdm_core` error: a roadmap, phase or project that cannot be read
    /// or written.
    Core(rdm_core::error::Error),
    /// A host operation reading or writing an item another extension owns
    /// failed for a reason other than the item's absence: that operation's
    /// error, whose message this one prints and whose code and class it
    /// keeps.
    Host(ExtensionError),
    /// The task is already in a terminal status (`done` or `wont-fix`) and
    /// cannot be consolidated into a roadmap — a task can only be folded
    /// once.
    TaskAlreadyConsolidated(String),
}

/// A `Result` whose error is the roadmaps extension's [`Error`].
pub type Result<T> = std::result::Result<T, Error>;

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Core(err) => fmt::Display::fmt(err, f),
            Error::Host(err) => f.write_str(&err.message),
            Error::TaskAlreadyConsolidated(slug) => {
                write!(
                    f,
                    "task '{slug}' is already terminal and cannot be consolidated into a roadmap"
                )
            }
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            // Transparent: the core error's own source, not the core error,
            // so a chain does not print its message twice.
            Error::Core(err) => std::error::Error::source(err),
            _ => None,
        }
    }
}

impl From<rdm_core::error::Error> for Error {
    fn from(err: rdm_core::error::Error) -> Self {
        Error::Core(err)
    }
}

impl From<rdm_core::kernel::Error> for Error {
    fn from(err: rdm_core::kernel::Error) -> Self {
        Error::Core(err.into())
    }
}

impl From<std::io::Error> for Error {
    fn from(err: std::io::Error) -> Self {
        Error::Core(err.into())
    }
}

impl From<ExtensionError> for Error {
    fn from(err: ExtensionError) -> Self {
        Error::Host(err)
    }
}

impl Error {
    /// The class this error had as an `rdm_core` error, from the one table
    /// `rdm_extkit::class_of` keeps for core errors; a host error keeps its
    /// own.
    #[must_use]
    pub fn class(&self) -> ErrorClass {
        match self {
            Error::Core(err) => rdm_extkit::class_of(err),
            Error::Host(err) => err.class,
            Error::TaskAlreadyConsolidated(..) => ErrorClass::Conflict,
        }
    }

    /// The error as the roadmaps extension reports it from an operation.
    ///
    /// A core error goes through the `roadmaps` kit's core mapping; a host
    /// error is passed on as the operation reported it. A refusal keeps its
    /// message and gets the code `roadmaps.<variant in kebab-case>`
    /// (`roadmaps.task-already-consolidated`) and its
    /// [`class`](Self::class).
    #[must_use]
    pub fn into_extension_error(self) -> ExtensionError {
        let kit = Kit::new(crate::RoadmapsExtension::NAME);
        match self {
            Error::Core(err) => kit.core(err),
            Error::Host(err) => err,
            err => {
                let debug = format!("{err:?}");
                let variant: String = debug
                    .chars()
                    .take_while(char::is_ascii_alphanumeric)
                    .collect();
                let class = err.class();
                ExtensionError::new(
                    format!("{}.{}", kit.ns(), kebab(&variant)),
                    err.to_string(),
                    class,
                )
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_core_error_prints_and_chains_as_the_core_error_does() {
        let core = rdm_core::error::Error::RoadmapNotFound("x".to_string());
        let message = core.to_string();
        let err = Error::from(core);
        assert_eq!(err.to_string(), message);
        assert!(std::error::Error::source(&err).is_none());

        let core = rdm_core::error::Error::Io(std::io::Error::other("disk"));
        let err = Error::from(core);
        let source =
            std::error::Error::source(&err).expect("Error::Core passes the source through");
        assert_eq!(source.to_string(), "disk");
    }

    #[test]
    fn a_host_error_prints_its_message_and_keeps_its_code_and_class() {
        let host = ExtensionError::new("tasks.bad", "it broke", ErrorClass::Conflict);
        let err = Error::from(host);
        assert_eq!(err.to_string(), "it broke");
        let ext = err.into_extension_error();
        assert_eq!(
            (ext.code.as_str(), ext.class),
            ("tasks.bad", ErrorClass::Conflict)
        );
    }

    #[test]
    fn consolidating_twice_is_a_conflict_with_its_old_text() {
        let err = Error::TaskAlreadyConsolidated("x".to_string());
        assert_eq!(
            err.to_string(),
            "task 'x' is already terminal and cannot be consolidated into a roadmap"
        );
        let ext = err.into_extension_error();
        assert_eq!(
            (ext.code.as_str(), ext.class),
            ("roadmaps.task-already-consolidated", ErrorClass::Conflict)
        );
    }
}
