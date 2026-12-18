//! The plans extension's errors: the refusals of plan creation, plus every
//! `rdm_core` error the plan logic passes on.
//!
//! [`Error::Core`] is transparent: it prints as the core error prints and
//! hands on the core error's own source, so an error chain reads exactly as
//! it did when the plan logic lived in `rdm-core`. Every refusal's text is
//! the text it had there, byte for byte, and
//! [`Error::into_extension_error`] gives it the code (`plans.<variant>`)
//! and class it had as a core error.

use std::fmt;

use rdm_extkit::{Kit, kebab};
use rdm_host::{ErrorClass, ExtensionError};

/// Errors the plan logic returns.
#[derive(Debug)]
pub enum Error {
    /// An `rdm_core` error: a plan, plan item or project that cannot be
    /// read or written.
    Core(rdm_core::error::Error),
    /// An item operation another extension serves (`task.get`, …) failed
    /// for a reason other than the item's absence: that operation's error,
    /// whose message this one prints and whose code and class it keeps.
    Host(ExtensionError),
    /// The plan a reader named does not exist.
    PlanNotFound(String),
    /// A plan with the requested slug already exists.
    PlanExists(String),
    /// The phase or task a plan would implement does not exist.
    PlanImplementsMissing(String),
    /// A plan's `implements` named a reference kind that cannot be
    /// implemented (only a phase or a task can be).
    PlanImplementsInvalidKind(String),
    /// The plan a new plan would supersede does not exist.
    PlanSupersedesMissing(String),
    /// A plan's `supersedes` named a reference kind that is not a plan
    /// (only `plan/<slug>` can be superseded).
    PlanSupersedesInvalidKind(String),
    /// A plan named itself in its own `supersedes` field.
    PlanSupersedesSelf(String),
}

/// A `Result` whose error is the plans extension's [`Error`].
pub type Result<T> = std::result::Result<T, Error>;

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Core(err) => fmt::Display::fmt(err, f),
            Error::Host(err) => f.write_str(&err.message),
            Error::PlanNotFound(slug) => {
                write!(
                    f,
                    "plan not found: {slug} — list existing plans with `rdm plan list`"
                )
            }
            Error::PlanExists(slug) => {
                write!(
                    f,
                    "plan '{slug}' already exists — choose a different slug, or supersede it with `rdm plan create <new-slug> --supersedes plan/{slug}`"
                )
            }
            Error::PlanImplementsMissing(msg) => {
                write!(
                    f,
                    "plan target not found: {msg} — pass --implements with an existing phase or task"
                )
            }
            Error::PlanImplementsInvalidKind(label) => {
                write!(
                    f,
                    "'{label}' cannot be implemented by a plan — pass --implements phase/<roadmap>/<stem-or-number> or --implements task/<slug>"
                )
            }
            Error::PlanSupersedesMissing(slug) => {
                write!(
                    f,
                    "superseded plan not found: {slug} — pass --supersedes plan/<slug> naming an existing plan"
                )
            }
            Error::PlanSupersedesInvalidKind(label) => {
                write!(
                    f,
                    "'{label}' is not a plan and cannot be superseded — pass --supersedes plan/<slug> naming an existing plan"
                )
            }
            Error::PlanSupersedesSelf(slug) => {
                write!(
                    f,
                    "plan '{slug}' cannot supersede itself — drop --supersedes, or name a different plan"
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

impl From<ExtensionError> for Error {
    fn from(err: ExtensionError) -> Self {
        Error::Host(err)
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
    /// `rdm_extkit::class_of` keeps for core errors: a missing thing is
    /// `not-found`, a state conflict `conflict`, a validation failure of
    /// what the caller passed `invalid-input`.
    #[must_use]
    pub fn class(&self) -> ErrorClass {
        match self {
            Error::Core(err) => rdm_extkit::class_of(err),
            Error::Host(err) => err.class,
            Error::PlanNotFound(..)
            | Error::PlanImplementsMissing(..)
            | Error::PlanSupersedesMissing(..) => ErrorClass::NotFound,
            Error::PlanExists(..) => ErrorClass::Conflict,
            Error::PlanImplementsInvalidKind(..)
            | Error::PlanSupersedesInvalidKind(..)
            | Error::PlanSupersedesSelf(..) => ErrorClass::InvalidInput,
        }
    }

    /// The error as the plans extension reports it from an operation.
    ///
    /// A core error goes through the `plans` kit's core mapping. A plan
    /// refusal keeps its message and gets the code `plans.<variant in
    /// kebab-case>` (`plans.plan-exists`) and its [`class`](Self::class), so
    /// every `plan.*` error code and class is the one it had when the logic
    /// lived in `rdm-core`.
    #[must_use]
    pub fn into_extension_error(self) -> ExtensionError {
        let kit = Kit::new(crate::PlansExtension::NAME);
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
    /// class `rdm_extkit::class_of` gave it there, and the code
    /// `plans.<variant>` the `plans` kit gave it.
    #[test]
    fn every_moved_refusal_keeps_its_class() {
        let cases = [
            (
                Error::PlanNotFound("x".to_string()),
                "plans.plan-not-found",
                ErrorClass::NotFound,
            ),
            (
                Error::PlanExists("x".to_string()),
                "plans.plan-exists",
                ErrorClass::Conflict,
            ),
            (
                Error::PlanImplementsMissing("x".to_string()),
                "plans.plan-implements-missing",
                ErrorClass::NotFound,
            ),
            (
                Error::PlanImplementsInvalidKind("x".to_string()),
                "plans.plan-implements-invalid-kind",
                ErrorClass::InvalidInput,
            ),
            (
                Error::PlanSupersedesMissing("x".to_string()),
                "plans.plan-supersedes-missing",
                ErrorClass::NotFound,
            ),
            (
                Error::PlanSupersedesInvalidKind("x".to_string()),
                "plans.plan-supersedes-invalid-kind",
                ErrorClass::InvalidInput,
            ),
            (
                Error::PlanSupersedesSelf("x".to_string()),
                "plans.plan-supersedes-self",
                ErrorClass::InvalidInput,
            ),
        ];
        for (err, code, class) in cases {
            let message = err.to_string();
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
            Kit::new("plans").core(rdm_core::error::Error::ProjectNotFound("x".to_string()));
        assert_eq!(got.code, expected.code);
        assert_eq!(got.class, expected.class);
        assert_eq!(got.message, expected.message);
    }
}
