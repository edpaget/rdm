//! The worktrees extension's errors: the review-source refusals the probe
//! raises, a status write's worktree refusals, a plan-item lookup that
//! failed, plus every `rdm_core` error the worktree logic passes on.
//!
//! [`Error::Core`] is transparent: it prints as the core error prints and
//! hands on the core error's own source, so an error chain reads exactly as
//! it did when the worktree logic lived in `rdm-core`. Every refusal's text
//! is the text it had there, byte for byte, and
//! [`Error::into_extension_error`] gives it the code (`worktrees.<variant>`)
//! and the class it had as a core error.

use std::fmt;

use rdm_extkit::{Kit, kebab};
use rdm_host::{ErrorClass, ExtensionError};

/// Errors the worktree logic returns.
#[derive(Debug)]
pub enum Error {
    /// An `rdm_core` error: a repository that cannot be queried
    /// (`rdm_core::error::Error::Git`), a review target that does not
    /// parse, or anything else core reports.
    Core(rdm_core::error::Error),
    /// A probe bound to one item (via a review source selection) was asked
    /// about a different item. A caller bug, not a repository failure —
    /// deliberately distinct from `rdm_core::error::Error::Git`, so a caller
    /// can tell a mismatch from "the repository cannot be queried".
    ReviewSourceItemMismatch {
        /// Label of the item the probe is bound to.
        expected: String,
        /// Label of the item it was asked about.
        found: String,
    },
    /// A registered source checkout has been switched off the branch it was
    /// registered on, so it no longer holds the work the probe was asked
    /// about. Distinct from `rdm_core::error::Error::Git` for the same
    /// reason as [`Error::ReviewSourceItemMismatch`].
    ReviewSourceBranchChanged {
        /// Absolute path of the registered checkout.
        path: String,
        /// The branch it was registered on.
        expected: String,
        /// The branch it is on now, as observed.
        found: String,
    },
    /// A registered source checkout is in detached-HEAD state, so it is on
    /// no branch and cannot be matched to the branch it was registered on.
    /// Operator-fixable, and distinct from `rdm_core::error::Error::Git`
    /// for the same reason as [`Error::ReviewSourceBranchChanged`].
    ReviewSourceDetached {
        /// Absolute path of the registered checkout.
        path: String,
        /// The branch it was registered on.
        expected: String,
    },
    /// A status write's worktree side refused (an unbindable source, an
    /// invalid `--start-commit`), with its message.
    Refused(String),
    /// A plan-item operation (`phase.get`, `task.get`, `roadmap.get`,
    /// `roadmap.show`) failed; its error, passed on unchanged.
    Lookup(ExtensionError),
}

/// A `Result` whose error is the worktrees extension's [`Error`].
pub type Result<T> = std::result::Result<T, Error>;

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Core(err) => fmt::Display::fmt(err, f),
            Error::ReviewSourceItemMismatch { expected, found } => {
                write!(
                    f,
                    "this worktree probe is bound to {expected}, but was asked about {found} — \
                     re-bind the probe to the item being inspected (one probe answers for one \
                     review source)"
                )
            }
            Error::ReviewSourceBranchChanged {
                path,
                expected,
                found,
            } => {
                write!(
                    f,
                    "the registered checkout {path} was registered on branch '{expected}' but is \
                     now on '{found}' — run `git switch {expected}` in it, or re-register the \
                     checkout with `rdm worktree add`"
                )
            }
            Error::ReviewSourceDetached { path, expected } => {
                write!(
                    f,
                    "the registered checkout {path} is in detached-HEAD state; it was \
                     registered on branch '{expected}' — run `git switch {expected}` in it, or \
                     re-register the checkout with `rdm worktree add`"
                )
            }
            Error::Refused(message) => f.write_str(message),
            Error::Lookup(err) => f.write_str(&err.message),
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
    /// The `rdm_core::error::Error::Git` error for `message`, the variant
    /// reserved for "the repository cannot be queried".
    pub(crate) fn git(message: impl Into<String>) -> Error {
        Error::Core(rdm_core::error::Error::Git(message.into()))
    }

    /// The class of this error: a core error's from the one table
    /// `rdm_extkit::class_of` keeps; the three review-source refusals and a
    /// status write's refusal `invalid-input`, as they were when the logic
    /// lived in `rdm-core`; a failed lookup its own.
    #[must_use]
    pub fn class(&self) -> ErrorClass {
        match self {
            Error::Core(err) => rdm_extkit::class_of(err),
            Error::ReviewSourceItemMismatch { .. }
            | Error::ReviewSourceBranchChanged { .. }
            | Error::ReviewSourceDetached { .. }
            | Error::Refused(_) => ErrorClass::InvalidInput,
            Error::Lookup(err) => err.class,
        }
    }

    /// The error as the worktrees extension reports it from an operation.
    ///
    /// A core error goes through the `worktrees` kit's core mapping; a
    /// failed lookup is the item operation's own error, unchanged. Every
    /// other refusal keeps its message and gets the code `worktrees.<variant
    /// in kebab-case>` (`worktrees.review-source-detached`) and its
    /// [`class`](Self::class).
    #[must_use]
    pub fn into_extension_error(self) -> ExtensionError {
        let kit = Kit::new(crate::WorktreesExtension::NAME);
        match self {
            Error::Core(err) => kit.core(err),
            Error::Lookup(err) => err,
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
        let core = rdm_core::error::Error::Git("boom".to_string());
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
    /// class `rdm_extkit::class_of` gave it there (`invalid-input`, which is
    /// also what `rdm op call` reported for it), and gets the code
    /// `worktrees.<variant>`.
    #[test]
    fn every_moved_refusal_keeps_its_class() {
        let cases = [
            (
                Error::ReviewSourceItemMismatch {
                    expected: "task/foo".to_string(),
                    found: "task/bar".to_string(),
                },
                "worktrees.review-source-item-mismatch",
            ),
            (
                Error::ReviewSourceBranchChanged {
                    path: "/wt/foo".to_string(),
                    expected: "roadmap/foo".to_string(),
                    found: "main".to_string(),
                },
                "worktrees.review-source-branch-changed",
            ),
            (
                Error::ReviewSourceDetached {
                    path: "/wt/foo".to_string(),
                    expected: "roadmap/foo".to_string(),
                },
                "worktrees.review-source-detached",
            ),
            (Error::Refused("no".to_string()), "worktrees.refused"),
        ];
        for (err, code) in cases {
            let message = err.to_string();
            assert_eq!(err.class(), ErrorClass::InvalidInput, "{code}");
            let ext = err.into_extension_error();
            assert_eq!(ext.code, code);
            assert_eq!(ext.class, ErrorClass::InvalidInput, "{code}");
            assert_eq!(ext.message, message, "{code}");
        }
    }

    #[test]
    fn a_failed_lookup_is_passed_on_unchanged() {
        let lookup = ExtensionError::new(
            "roadmaps.phase-not-found",
            "phase not found: 9",
            ErrorClass::NotFound,
        );
        let err = Error::Lookup(lookup.clone());
        assert_eq!(err.to_string(), "phase not found: 9");
        assert_eq!(err.into_extension_error(), lookup);
    }

    /// Wrapping a long `write!` literal across source lines without a `\`
    /// continuation bakes the source indentation into the message. Every
    /// review-source mismatch is operator-facing (CLI stderr, and an
    /// operation's error), so the rendering is gated here for all of them.
    #[test]
    fn operator_facing_gate_and_review_source_messages_render_without_space_runs() {
        let rendered = [
            Error::ReviewSourceItemMismatch {
                expected: "task/foo".to_string(),
                found: "task/bar".to_string(),
            }
            .to_string(),
            Error::ReviewSourceBranchChanged {
                path: "/wt/foo".to_string(),
                expected: "roadmap/foo".to_string(),
                found: "main".to_string(),
            }
            .to_string(),
            Error::ReviewSourceDetached {
                path: "/wt/foo".to_string(),
                expected: "roadmap/foo".to_string(),
            }
            .to_string(),
        ];
        for message in rendered {
            assert!(!message.contains("  "), "a run of spaces in: {message}");
        }
    }
}
