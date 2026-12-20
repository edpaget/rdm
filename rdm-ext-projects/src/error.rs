//! The projects extension's errors: the refusals of a project source
//! update, plus every `rdm_core` error that logic passes on.
//!
//! [`Error::Core`] is transparent: it prints as the core error prints and
//! hands on the core error's own source, so an error chain reads exactly as
//! it did when the source update lived in `rdm-core`. Every refusal's text is
//! the text it had there, byte for byte, and
//! [`Error::into_extension_error`] gives it the code (`projects.<variant>`)
//! and class it had as a core error.

use std::fmt;

use rdm_extkit::{Kit, kebab};
use rdm_host::{ErrorClass, ExtensionError};

/// Errors a project source update returns.
#[derive(Debug)]
pub enum Error {
    /// An `rdm_core` error: a project that does not exist, a contradictory
    /// update, a store that cannot be written.
    Core(rdm_core::error::Error),
    /// A project source update named no change to make: neither a repository
    /// locator, nor a default branch, nor a request to clear the source.
    ProjectSourceUpdateEmpty(String),
    /// A project source update supplied only a default branch, and the project
    /// has no configured source repository for that branch to belong to.
    ProjectSourceRepoMissing(String),
}

/// A `Result` whose error is the projects extension's [`Error`].
pub type Result<T> = std::result::Result<T, Error>;

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Core(err) => err.fmt(f),
            Error::ProjectSourceUpdateEmpty(name) => write!(
                f,
                "nothing to update for project '{name}'; pass --source-repo <locator>, --source-branch <branch>, or --clear-source"
            ),
            Error::ProjectSourceRepoMissing(name) => write!(
                f,
                "project '{name}' has no source repository configured; pass --source-repo <locator> alongside --source-branch"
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
    /// `rdm_extkit::class_of` keeps for core errors: an update that names
    /// nothing is `invalid-input`, a branch with no repository to belong to
    /// `not-found`.
    #[must_use]
    pub fn class(&self) -> ErrorClass {
        match self {
            Error::Core(err) => rdm_extkit::class_of(err),
            Error::ProjectSourceUpdateEmpty(_) => ErrorClass::InvalidInput,
            Error::ProjectSourceRepoMissing(_) => ErrorClass::NotFound,
        }
    }

    /// The error as the projects extension reports it from an operation.
    ///
    /// A core error goes through the `projects` kit's core mapping. A
    /// projects refusal keeps its message and gets the code
    /// `projects.<variant in kebab-case>`
    /// (`projects.project-source-repo-missing`) and its
    /// [`class`](Self::class), so every `project.update` error code and class
    /// is the one it had when the logic lived in `rdm-core`.
    #[must_use]
    pub fn into_extension_error(self) -> ExtensionError {
        let kit = Kit::new(crate::ProjectsExtension::NAME);
        match self {
            Error::Core(err) => kit.core(err),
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

    #[test]
    fn a_core_error_keeps_the_kit_code_and_class() {
        let core = rdm_core::error::Error::ConflictingUpdate {
            field: "source".to_string(),
        };
        let expected = Kit::new("projects").core(rdm_core::error::Error::ConflictingUpdate {
            field: "source".to_string(),
        });
        let got = Error::from(core).into_extension_error();
        assert_eq!(got.code, expected.code);
        assert_eq!(got.class, expected.class);
        assert_eq!(got.message, expected.message);
    }

    /// Every refusal that moved here from `rdm_core::error::Error` keeps its
    /// text, the class `rdm_extkit::class_of` gave it there, and the code
    /// `projects.<variant>` the `projects` kit gave it.
    #[test]
    fn every_moved_refusal_keeps_its_text_code_and_class() {
        let cases = [
            (
                Error::ProjectSourceUpdateEmpty("rdm".to_string()),
                "projects.project-source-update-empty",
                ErrorClass::InvalidInput,
                "nothing to update for project 'rdm'; pass --source-repo <locator>, --source-branch <branch>, or --clear-source",
            ),
            (
                Error::ProjectSourceRepoMissing("rdm".to_string()),
                "projects.project-source-repo-missing",
                ErrorClass::NotFound,
                "project 'rdm' has no source repository configured; pass --source-repo <locator> alongside --source-branch",
            ),
        ];
        for (err, code, class, message) in cases {
            assert_eq!(err.to_string(), message);
            assert_eq!(err.class(), class, "{message}");
            let ext = err.into_extension_error();
            assert_eq!(ext.code, code, "{message}");
            assert_eq!(ext.class, class, "{message}");
            assert_eq!(ext.message, message);
        }
    }
}
