//! The tasks extension's errors: a missing task and the refusals of merging tasks, plus every `rdm_core` error the task logic passes on.
//!
//! [`Error::Core`] is transparent: it prints as the core error prints and
//! hands on the core error's own source, so an error chain reads exactly as
//! it did when the task logic lived in `rdm-core`. Every refusal's text is
//! the text it had there, byte for byte, and
//! [`Error::into_extension_error`] gives it the code (`tasks.<variant>`)
//! and class it had as a core error.

use std::fmt;

use rdm_extkit::{Kit, kebab};
use rdm_host::{ErrorClass, ExtensionError};

/// Errors the task logic returns.
#[derive(Debug)]
pub enum Error {
    /// An `rdm_core` error: a task, roadmap, phase or project that cannot be
    /// read or written.
    Core(rdm_core::error::Error),
    /// The task a reader named does not exist. Carries the slug.
    TaskNotFound(String),
    /// A host operation reading an item another extension owns failed:
    /// that operation's error, whose message this one prints and whose code
    /// and class it keeps.
    Host(ExtensionError),
    /// A task merge named the survivor as one of its own sources — a task
    /// cannot be merged into itself. Carries the offending slug.
    TaskMergeIntoSelf(String),
    /// A task merge was requested with no source tasks to fold in.
    TaskMergeNoSources,
    /// A `task update --start-commit` targeted a task that already has a
    /// recorded `started_head`. The field is write-once: the new value is
    /// rejected and the existing one — what `review source` uses — is left
    /// untouched.
    StartHeadAlreadyRecorded {
        /// The already-recorded value.
        existing: String,
    },
}

/// A `Result` whose error is the tasks extension's [`Error`].
pub type Result<T> = std::result::Result<T, Error>;

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Core(err) => fmt::Display::fmt(err, f),
            Error::Host(err) => f.write_str(&err.message),
            Error::TaskNotFound(slug) => write!(f, "task not found: {slug}"),
            Error::TaskMergeIntoSelf(slug) => {
                write!(
                    f,
                    "cannot merge task '{slug}' into itself — remove it from --from"
                )
            }
            Error::TaskMergeNoSources => {
                write!(
                    f,
                    "no source tasks to merge — pass at least one --from <slug>"
                )
            }
            Error::StartHeadAlreadyRecorded { existing } => write!(
                f,
                "started_head is already recorded as '{existing}' and is write-once — the new \
                 value was not written; that recorded value is what `review source` uses"
            ),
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

impl From<ExtensionError> for Error {
    fn from(err: ExtensionError) -> Self {
        Error::Host(err)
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

impl Error {
    /// The class this error had as an `rdm_core` error, from the one table
    /// `rdm_extkit::class_of` keeps for core errors: a state conflict is
    /// `conflict`, a validation failure of what the caller passed
    /// `invalid-input`; a host error keeps its own.
    #[must_use]
    pub fn class(&self) -> ErrorClass {
        match self {
            Error::Core(err) => rdm_extkit::class_of(err),
            Error::Host(err) => err.class,
            Error::TaskNotFound(_) => ErrorClass::NotFound,
            Error::TaskMergeIntoSelf(..) | Error::TaskMergeNoSources => ErrorClass::InvalidInput,
            Error::StartHeadAlreadyRecorded { .. } => ErrorClass::Conflict,
        }
    }

    /// The error as the tasks extension reports it from an operation.
    ///
    /// A core error goes through the `tasks` kit's core mapping, and a host
    /// error is returned as the operation reported it. A task
    /// refusal keeps its message and gets the code `tasks.<variant in
    /// kebab-case>` (`tasks.task-merge-into-self`) and its
    /// [`class`](Self::class), so every `task.*` error code and class is the
    /// one it had when the logic lived in `rdm-core`.
    #[must_use]
    pub fn into_extension_error(self) -> ExtensionError {
        let kit = Kit::new(crate::TasksExtension::NAME);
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
    fn a_host_error_prints_its_message_and_keeps_its_code_and_class() {
        let host = ExtensionError::new("plans.bad", "it broke", ErrorClass::Conflict);
        let err = Error::from(host);
        assert_eq!(err.to_string(), "it broke");
        assert!(std::error::Error::source(&err).is_none());
        let ext = err.into_extension_error();
        assert_eq!(
            (ext.code.as_str(), ext.class),
            ("plans.bad", ErrorClass::Conflict)
        );
    }

    #[test]
    fn a_core_error_prints_and_chains_as_the_core_error_does() {
        let core = rdm_core::error::Error::ProjectNotFound("x".to_string());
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

    /// Every refusal that moved here from `rdm_core::error::Error` keeps the
    /// text and the class `rdm_extkit::class_of` gave it there, and the code
    /// `tasks.<variant>` the `tasks` kit gave it.
    #[test]
    fn every_moved_refusal_keeps_its_text_code_and_class() {
        let cases = [
            (
                Error::TaskNotFound("x".to_string()),
                "task not found: x",
                "tasks.task-not-found",
                ErrorClass::NotFound,
            ),
            (
                Error::TaskMergeIntoSelf("x".to_string()),
                "cannot merge task 'x' into itself — remove it from --from",
                "tasks.task-merge-into-self",
                ErrorClass::InvalidInput,
            ),
            (
                Error::TaskMergeNoSources,
                "no source tasks to merge — pass at least one --from <slug>",
                "tasks.task-merge-no-sources",
                ErrorClass::InvalidInput,
            ),
            (
                Error::StartHeadAlreadyRecorded {
                    existing: "abc".to_string(),
                },
                "started_head is already recorded as 'abc' and is write-once — the new value was not written; that recorded value is what `review source` uses",
                "tasks.start-head-already-recorded",
                ErrorClass::Conflict,
            ),
        ];
        for (err, message, code, class) in cases {
            assert_eq!(err.to_string(), message, "{code}");
            assert_eq!(err.class(), class, "{code}");
            let ext = err.into_extension_error();
            assert_eq!(ext.code, code);
            assert_eq!(ext.class, class, "{code}");
            assert_eq!(ext.message, message, "{code}");
        }
    }

    #[test]
    fn a_core_error_keeps_the_kits_code_and_class() {
        let err = Error::from(rdm_core::error::Error::ProjectNotFound("x".to_string()));
        let got = err.into_extension_error();
        let expected =
            Kit::new("tasks").core(rdm_core::error::Error::ProjectNotFound("x".to_string()));
        assert_eq!(got.code, expected.code);
        assert_eq!(got.class, expected.class);
        assert_eq!(got.message, expected.message);
    }
}
