//! The citations extension's errors: its refusals, plus every `rdm_core`
//! error it passes on.
//!
//! [`Error::Core`] is transparent: it prints as the core error prints and
//! hands on the core error's own source.

use std::fmt;

use rdm_extkit::glob::PathError;
use rdm_host::{ErrorClass, ExtensionError};

use crate::KIT;
use crate::language::ParseError;
use crate::present::{visible, visible_lines};

/// Errors the citation operations return.
#[derive(Debug)]
pub enum Error {
    /// An `rdm_core` error: a project that does not exist, a config value
    /// that does not validate, a source repository that cannot be read.
    Core(rdm_core::error::Error),
    /// No source repository to read code from.
    NoSourceRepo {
        /// Why there is none.
        reason: String,
    },
    /// A revision the source repository does not hold.
    RevisionMissing {
        /// The revision as given.
        rev: String,
        /// The repository looked in.
        location: String,
        /// The input that names it.
        input: &'static str,
    },
    /// A revision in the history of no branch and no tag, nor of `HEAD`.
    RevisionUnreachable {
        /// The revision as given.
        rev: String,
        /// The repository it is in.
        location: String,
        /// The input that names it.
        input: &'static str,
    },
    /// A range whose base is to be found from a default branch the source
    /// repository does not have.
    NoDefaultBranch {
        /// The branch.
        branch: String,
        /// The repository looked in.
        location: String,
        /// The project whose source it is.
        project: String,
    },
    /// A range whose base is to be found, between revisions with no common
    /// ancestor.
    NoCommonBase {
        /// The range's head.
        head: String,
        /// The branch it was compared with.
        branch: String,
    },
    /// No review source to take an item's range from.
    NoReviewSource {
        /// The item as given.
        item: String,
        /// Why there is none.
        reason: &'static str,
    },
    /// A configured `citations.documents` that is not a usable glob.
    InvalidLocation {
        /// The configured value.
        pattern: String,
        /// Why it was refused, worded to follow the pattern.
        reason: String,
    },
    /// A document asked about that no code comment can cite.
    NotADocument {
        /// The path as given.
        path: String,
        /// The glob the documents match.
        documents: String,
    },
    /// A source file the revision does not hold.
    FileMissing {
        /// The path as given.
        path: String,
        /// The revision looked in.
        revision: String,
    },
    /// A path that names something else than a file.
    NotAFile {
        /// The path as given.
        path: String,
        /// What it names, with its article.
        what: &'static str,
    },
    /// A path or a section that is spelled as neither can be.
    InvalidPath {
        /// The value as given.
        path: String,
        /// Why it was refused, worded to follow it.
        reason: String,
    },
    /// A language definition that cannot be used.
    Language(ParseError),
}

/// A `Result` whose error is the citations extension's [`Error`].
pub type Result<T> = std::result::Result<T, Error>;

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Core(err) => fmt::Display::fmt(err, f),
            Error::NoSourceRepo { reason } => write!(
                f,
                "citations are read from the project's source repository, and there is none to \
                 read: {reason}"
            ),
            Error::RevisionMissing {
                rev,
                location,
                input,
            } => write!(
                f,
                "the revision `{rev}` is not in {location} — fetch it, or name another with \
                 `{input}`"
            ),
            Error::RevisionUnreachable {
                rev,
                location,
                input,
            } => write!(
                f,
                "the revision `{rev}` is in {location} but on no branch, remote-tracking branch \
                 or tag, so what it holds is not shown — create a branch at it, or name another \
                 with `{input}`"
            ),
            Error::NoDefaultBranch {
                branch,
                location,
                project,
            } => write!(
                f,
                "the source's default branch `{branch}`, which a range starts from, is not in \
                 {location} — set another with `rdm project update {project} --source-branch \
                 <branch>`, or name the start with --base"
            ),
            Error::NoCommonBase { head, branch } => write!(
                f,
                "no commit to start from is both in `{head}` and in the source's default branch \
                 `{branch}` — name one with --base"
            ),
            Error::NoReviewSource { item, reason } => write!(
                f,
                "the range `{item}` is reviewed at cannot be found: {reason} — pass the `base` \
                 and `head` that `rdm review source --on {item}` prints"
            ),
            Error::InvalidLocation { pattern, reason } => {
                write!(f, "`citations.documents` is `{pattern}`, which {reason}")
            }
            Error::NotADocument { path, documents } => write!(
                f,
                "`{path}` is not a document code can cite: `citations.documents` takes the \
                 markdown files `{documents}` matches — name one of them, or change the key with \
                 `rdm config set`"
            ),
            Error::FileMissing { path, revision } => write!(
                f,
                "`{path}` is not in revision {revision} — check the path, or name another \
                 revision with `at`"
            ),
            Error::NotAFile { path, what } => {
                write!(f, "`{path}` is {what} — name a source file")
            }
            Error::InvalidPath { path, reason } => write!(
                f,
                "`{path}` {reason} — write a path from the source repository's root"
            ),
            Error::Language(err) => fmt::Display::fmt(err, f),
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

impl From<PathError> for Error {
    fn from(PathError { path, reason }: PathError) -> Self {
        Error::InvalidPath { path, reason }
    }
}

impl From<ParseError> for Error {
    fn from(err: ParseError) -> Self {
        Error::Language(err)
    }
}

/// The error as the extension reports it from an operation: a name in it may
/// be copied from the source repository, so its message is safe to show.
// docs/citations.md#the-commands
// A core error keeps its line feeds, as git's messages can have several lines;
// an own refusal is one line.
impl From<Error> for ExtensionError {
    fn from(err: Error) -> ExtensionError {
        let (code, class) = match err {
            Error::Core(err) => {
                let mut reported = KIT.core(err);
                reported.message = visible_lines(&reported.message);
                return reported;
            }
            Error::NoSourceRepo { .. } => ("no-source-repo", ErrorClass::Refused),
            Error::RevisionMissing { .. } => ("revision-missing", ErrorClass::NotFound),
            Error::RevisionUnreachable { .. } => ("revision-unreachable", ErrorClass::Refused),
            Error::NoDefaultBranch { .. } => ("no-default-branch", ErrorClass::Refused),
            Error::NoCommonBase { .. } => ("no-common-base", ErrorClass::Refused),
            Error::NoReviewSource { .. } => ("no-review-source", ErrorClass::Refused),
            Error::InvalidLocation { .. } => ("invalid-location", ErrorClass::InvalidInput),
            Error::NotADocument { .. } => ("not-a-document", ErrorClass::InvalidInput),
            Error::FileMissing { .. } => ("file-missing", ErrorClass::NotFound),
            Error::NotAFile { .. } => ("not-a-file", ErrorClass::InvalidInput),
            Error::InvalidPath { .. } => ("invalid-path", ErrorClass::InvalidInput),
            Error::Language(_) => ("language", ErrorClass::Internal),
        };
        let message = visible(&err.to_string()).into_owned();
        ExtensionError::new(format!("{}.{code}", KIT.ns()), message, class)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_refusal_has_its_code_and_class_and_names_its_cause() {
        let text = str::to_string;
        for (err, code, class, needles) in [
            (
                Error::NoSourceRepo {
                    reason: text("nothing configured"),
                },
                "citations.no-source-repo",
                ErrorClass::Refused,
                &["nothing configured"][..],
            ),
            (
                Error::RevisionMissing {
                    rev: text("v9"),
                    location: text("/src/demo"),
                    input: "at",
                },
                "citations.revision-missing",
                ErrorClass::NotFound,
                &["`v9`", "/src/demo", "`at`"],
            ),
            (
                Error::RevisionUnreachable {
                    rev: text("stash"),
                    location: text("/src/demo"),
                    input: "head",
                },
                "citations.revision-unreachable",
                ErrorClass::Refused,
                &["`stash`", "/src/demo", "create a branch", "`head`"],
            ),
            (
                Error::NoDefaultBranch {
                    branch: text("trunk"),
                    location: text("/src/demo"),
                    project: text("demo"),
                },
                "citations.no-default-branch",
                ErrorClass::Refused,
                &[
                    "`trunk`",
                    "/src/demo",
                    "`rdm project update demo --source-branch <branch>`",
                    "--base",
                ],
            ),
            (
                Error::NoCommonBase {
                    head: text("topic"),
                    branch: text("trunk"),
                },
                "citations.no-common-base",
                ErrorClass::Refused,
                &["`topic`", "`trunk`", "--base"],
            ),
            (
                Error::NoReviewSource {
                    item: text("task/fix"),
                    reason: "no worktrees here",
                },
                "citations.no-review-source",
                ErrorClass::Refused,
                &[
                    "no worktrees here",
                    "`rdm review source --on task/fix`",
                    "`base`",
                ],
            ),
            (
                Error::InvalidLocation {
                    pattern: text("docs["),
                    reason: text("is not a valid glob"),
                },
                "citations.invalid-location",
                ErrorClass::InvalidInput,
                &["`citations.documents`", "`docs[`", "is not a valid glob"],
            ),
            (
                Error::NotADocument {
                    path: text("README.md"),
                    documents: text("docs/**/*.md"),
                },
                "citations.not-a-document",
                ErrorClass::InvalidInput,
                &["`README.md`", "`docs/**/*.md`", "citations.documents"],
            ),
            (
                Error::FileMissing {
                    path: text("src/x.rs"),
                    revision: text("abc"),
                },
                "citations.file-missing",
                ErrorClass::NotFound,
                &["`src/x.rs`", "abc", "`at`"],
            ),
            (
                Error::NotAFile {
                    path: text("src"),
                    what: "a directory",
                },
                "citations.not-a-file",
                ErrorClass::InvalidInput,
                &["`src`", "a directory"],
            ),
            (
                PathError {
                    path: text("/x"),
                    reason: text("is absolute"),
                }
                .into(),
                "citations.invalid-path",
                ErrorClass::InvalidInput,
                &["`/x`", "is absolute"],
            ),
            (
                ParseError::Unusable(text("no query")).into(),
                "citations.language",
                ErrorClass::Internal,
                &["no query"],
            ),
        ] {
            let reported = ExtensionError::from(err);
            assert_eq!(reported.code, code);
            assert_eq!(reported.class, class, "{code}");
            for needle in needles {
                assert!(
                    reported.message.contains(needle),
                    "{needle}: {}",
                    reported.message
                );
            }
        }
    }

    #[test]
    fn a_refusal_writes_out_what_steers_a_terminal() {
        let reported = ExtensionError::from(Error::NotAFile {
            path: "src/a\u{1b}[2J\nb".to_string(),
            what: "a directory",
        });
        assert_eq!(
            reported.message,
            "`src/a\\u{1b}[2J\\nb` is a directory — name a source file"
        );
    }

    #[test]
    fn a_core_error_keeps_its_lines_and_writes_out_the_rest() {
        let git = rdm_kernel::Error::Git("a\u{1b}[2J\nb".to_string());
        let reported = ExtensionError::from(Error::from(git));
        let lines: Vec<&str> = reported.message.split('\n').collect();
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert!(lines[0].ends_with("a\\u{1b}[2J"), "{lines:?}");
        assert_eq!(lines[1], "b");
    }

    #[test]
    fn a_core_error_keeps_its_message_and_class() {
        let core = || rdm_core::error::Error::ProjectNotFound("nope".to_string());
        let reported = ExtensionError::from(Error::from(core()));
        assert_eq!(reported.code, "citations.project-not-found");
        assert_eq!(reported.class, ErrorClass::NotFound);
        assert_eq!(Error::from(core()).to_string(), core().to_string());
        let kernel = Error::from(rdm_kernel::Error::Git("broken".to_string()));
        assert!(kernel.to_string().contains("broken"));
    }
}
