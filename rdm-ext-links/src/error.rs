//! The links extension's errors: the refusals of link resolution, backlinks
//! and the code-location reverse lookup, plus every `rdm_core` error that
//! logic passes on.
//!
//! [`Error::Core`] is transparent: it prints as the core error prints and
//! hands on the core error's own source, so an error chain reads exactly as
//! it did when the link logic lived in `rdm-core`. Every refusal's text is
//! the text it had there, byte for byte, and
//! [`Error::into_extension_error`] gives it the code (`links.<variant>`)
//! and class it had as a core error.

use std::fmt;

use rdm_extkit::{Kit, kebab};
use rdm_host::{ErrorClass, ExtensionError};

/// Errors the link resolution, backlinks and reverse-lookup logic returns.
#[derive(Debug)]
pub enum Error {
    /// An `rdm_core` error: a document, project or configuration that
    /// cannot be read, a source repository that fails.
    Core(rdm_core::error::Error),
    /// An `rdm backlinks` reference named the source repository
    /// (`rdm:src…`/`src…`) in a form that is not a backlinks target: a path
    /// that does not normalize, or an unparseable commit link. Or it named
    /// one part of a document, not the document.
    InvalidBacklinkTarget {
        /// The reference as given.
        reference: String,
        /// Why it is not a backlinks target, and what to write instead.
        reason: String,
    },
    /// A document reference names a kind the registry it was parsed against
    /// does not know, so rdm cannot locate it. Only reachable from a
    /// reference parsed against another registry.
    UnregisteredKind(String),
    /// A source-side lookup (a reverse lookup from a code location) named a
    /// revision that does not resolve to a commit in the source repository.
    ///
    /// Distinct from `rdm_ext_reviews::Error::ChangeRevisionNotFound`, whose message
    /// prescribes a `--on change/…` remedy.
    SourceRevisionNotFound {
        /// The revision as given (or `HEAD`, for an unborn one).
        rev: String,
        /// Where the repository was read from, when the implementation can
        /// name it (see [`rdm_kernel::source::SourceRepo::location`]).
        location: Option<String>,
    },
    /// A source-side lookup named a path that does not exist at the
    /// revision it was checked at.
    ///
    /// Distinct from
    /// [`rdm_core::error::Error::ChangePathNotInRevision`], whose message
    /// prescribes a `--path`/`--quote` remedy.
    SourcePathNotFound {
        /// Repo-relative path that was looked up.
        path: String,
        /// The revision it was checked at.
        rev: String,
    },
    /// A source-side lookup named a directory or a submodule rather than a
    /// file.
    SourcePathNotAFile {
        /// Repo-relative path that was looked up.
        path: String,
        /// The revision it was checked at.
        rev: String,
        /// The object kind it actually named.
        found: rdm_kernel::source::SourceObjectKind,
    },
    /// A source-side lookup named a heading its file does not have at the
    /// revision it was checked at.
    SourceHeadingNotFound {
        /// Repo-relative path of the file.
        path: String,
        /// The slug of the heading that was looked up.
        heading: String,
        /// The revision it was checked at.
        rev: String,
    },
}

/// A `Result` whose error is the links extension's [`Error`].
pub type Result<T> = std::result::Result<T, Error>;

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Core(err) => err.fmt(f),
            Error::InvalidBacklinkTarget { reference, reason } => {
                write!(f, "invalid backlinks target '{reference}': {reason}")
            }
            Error::UnregisteredKind(label) => {
                write!(f, "'{label}' names a kind of document rdm does not know")
            }
            Error::SourceRevisionNotFound { rev, location } => match location {
                Some(location) => write!(
                    f,
                    "'{rev}' does not name a commit in the source repository (read from {location}) — fetch it, or name a revision this checkout has"
                ),
                None => write!(
                    f,
                    "'{rev}' does not name a commit in the source repository — fetch it, or name a revision this checkout has"
                ),
            },
            Error::SourcePathNotFound { path, rev } => {
                write!(
                    f,
                    "'{path}' does not exist at {rev} in the source repository — check the path (it is relative to the source repository root)"
                )
            }
            Error::SourcePathNotAFile { path, rev, found } => {
                let noun = match found {
                    rdm_kernel::source::SourceObjectKind::Tree => "a directory",
                    rdm_kernel::source::SourceObjectKind::Gitlink => "a submodule",
                    rdm_kernel::source::SourceObjectKind::Blob => "not a file",
                };
                write!(f, "'{path}' is {noun} at {rev} — name a file")
            }
            Error::SourceHeadingNotFound { path, heading, rev } => {
                write!(
                    f,
                    "'{path}' has no heading '#{heading}' at {rev} in the source repository — name a heading by its slug (lowercase, spaces as '-', punctuation dropped)"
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

impl From<rdm_kernel::Error> for Error {
    fn from(err: rdm_kernel::Error) -> Self {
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
    /// `rdm_extkit::class_of` keeps for core errors: a missing revision,
    /// path or heading is `not-found`, a reference or lookup the caller cannot make
    /// `invalid-input`.
    #[must_use]
    pub fn class(&self) -> ErrorClass {
        match self {
            Error::Core(err) => rdm_extkit::class_of(err),
            Error::SourceRevisionNotFound { .. }
            | Error::SourcePathNotFound { .. }
            | Error::SourceHeadingNotFound { .. } => ErrorClass::NotFound,
            Error::InvalidBacklinkTarget { .. }
            | Error::UnregisteredKind(_)
            | Error::SourcePathNotAFile { .. } => ErrorClass::InvalidInput,
        }
    }

    /// The error as the links extension reports it from an operation.
    ///
    /// A core error goes through the `links` kit's core mapping. A links
    /// refusal keeps its message and gets the code `links.<variant in
    /// kebab-case>` (`links.source-path-not-found`) and its
    /// [`class`](Self::class), so every `link.*` error code and class is the
    /// one it had when the logic lived in `rdm-core`.
    #[must_use]
    pub fn into_extension_error(self) -> ExtensionError {
        let kit = Kit::new(crate::LinksExtension::NAME);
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
    fn a_core_error_keeps_the_kit_code_and_class() {
        let core = rdm_core::error::Error::ProjectNotFound("p".to_string());
        let expected =
            Kit::new("links").core(rdm_core::error::Error::ProjectNotFound("p".to_string()));
        let got = Error::from(core).into_extension_error();
        assert_eq!(got.code, expected.code);
        assert_eq!(got.class, expected.class);
        assert_eq!(got.message, expected.message);
    }

    /// Every refusal that moved here from `rdm_core::error::Error` keeps its
    /// text, the class `rdm_extkit::class_of` gave it there, and the code
    /// `links.<variant>` the `links` kit gave it; one added here follows the
    /// same rule.
    #[test]
    fn every_refusal_has_its_text_code_and_class() {
        let cases = [
            (
                Error::InvalidBacklinkTarget {
                    reference: "rdm:src/a@".to_string(),
                    reason: "name a revision".to_string(),
                },
                "links.invalid-backlink-target",
                ErrorClass::InvalidInput,
                "invalid backlinks target 'rdm:src/a@': name a revision",
            ),
            (
                Error::UnregisteredKind("widget/x".to_string()),
                "links.unregistered-kind",
                ErrorClass::InvalidInput,
                "'widget/x' names a kind of document rdm does not know",
            ),
            (
                Error::SourceRevisionNotFound {
                    rev: "deadbeef".to_string(),
                    location: Some("/srv/source".to_string()),
                },
                "links.source-revision-not-found",
                ErrorClass::NotFound,
                "'deadbeef' does not name a commit in the source repository (read from /srv/source) — fetch it, or name a revision this checkout has",
            ),
            (
                Error::SourceRevisionNotFound {
                    rev: "deadbeef".to_string(),
                    location: None,
                },
                "links.source-revision-not-found",
                ErrorClass::NotFound,
                "'deadbeef' does not name a commit in the source repository — fetch it, or name a revision this checkout has",
            ),
            (
                Error::SourcePathNotFound {
                    path: "src/nope.rs".to_string(),
                    rev: "main".to_string(),
                },
                "links.source-path-not-found",
                ErrorClass::NotFound,
                "'src/nope.rs' does not exist at main in the source repository — check the path (it is relative to the source repository root)",
            ),
            (
                Error::SourcePathNotAFile {
                    path: "src".to_string(),
                    rev: "main".to_string(),
                    found: rdm_kernel::source::SourceObjectKind::Tree,
                },
                "links.source-path-not-a-file",
                ErrorClass::InvalidInput,
                "'src' is a directory at main — name a file",
            ),
            (
                Error::SourcePathNotAFile {
                    path: "vendor/lib".to_string(),
                    rev: "main".to_string(),
                    found: rdm_kernel::source::SourceObjectKind::Gitlink,
                },
                "links.source-path-not-a-file",
                ErrorClass::InvalidInput,
                "'vendor/lib' is a submodule at main — name a file",
            ),
            (
                Error::SourceHeadingNotFound {
                    path: "docs/guide.md".to_string(),
                    heading: "setup".to_string(),
                    rev: "main".to_string(),
                },
                "links.source-heading-not-found",
                ErrorClass::NotFound,
                "'docs/guide.md' has no heading '#setup' at main in the source repository — name a heading by its slug (lowercase, spaces as '-', punctuation dropped)",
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

    /// Wrapping a long `write!` literal across source lines without a `\`
    /// continuation bakes the source indentation into the message. The
    /// source-lookup refusals are operator-facing (CLI stderr, and the
    /// server's problem-detail body), so their rendering is gated here.
    #[test]
    fn operator_facing_source_lookup_messages_render_without_space_runs() {
        let rendered: Vec<(&str, String)> = vec![
            (
                "SourceRevisionNotFound (named location)",
                Error::SourceRevisionNotFound {
                    rev: "main".to_string(),
                    location: Some("/srv/source".to_string()),
                }
                .to_string(),
            ),
            (
                "SourceRevisionNotFound (no location)",
                Error::SourceRevisionNotFound {
                    rev: "main".to_string(),
                    location: None,
                }
                .to_string(),
            ),
            (
                "SourcePathNotFound",
                Error::SourcePathNotFound {
                    path: "src/nope.rs".to_string(),
                    rev: "a".repeat(40),
                }
                .to_string(),
            ),
            (
                "SourcePathNotAFile",
                Error::SourcePathNotAFile {
                    path: "src".to_string(),
                    rev: "a".repeat(40),
                    found: rdm_kernel::source::SourceObjectKind::Tree,
                }
                .to_string(),
            ),
            (
                "SourceHeadingNotFound",
                Error::SourceHeadingNotFound {
                    path: "docs/guide.md".to_string(),
                    heading: "setup".to_string(),
                    rev: "a".repeat(40),
                }
                .to_string(),
            ),
        ];

        for (name, message) in &rendered {
            assert!(
                !message.contains("  "),
                "{name} renders a run of consecutive spaces — rejoin the write! literal or use a \\ \
                 line continuation: {message:?}"
            );
            assert!(
                !message.contains('\n'),
                "{name} renders an embedded newline, which breaks single-line CLI stderr and the \
                 server's problem-detail body: {message:?}"
            );
        }
    }
}
