//! The guidance extension's errors: its refusals, plus every `rdm_core`
//! error it passes on.
//!
//! [`Error::Core`] is transparent: it prints as the core error prints and
//! hands on the core error's own source.

use std::fmt;

use rdm_extkit::glob::PathError;
use rdm_extkit::text::visible;
use rdm_host::{ErrorClass, ExtensionError};

use crate::KIT;
use crate::document::Problem;

/// Which revision a selection asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RevisionRole {
    /// The one documents are read from (`--at`).
    At,
    /// The one the review `--at-review` names was judged by.
    AtReview,
    /// A range's base (`--base`).
    Base,
    /// A range's head (`--head`).
    Head,
    /// The project's default branch.
    DefaultBranch,
}

/// Errors the guidance operations return.
#[derive(Debug)]
pub enum Error {
    /// An `rdm_core` error: a config value that does not validate, a source
    /// repository that cannot be read, a revision written in a way the caller
    /// may not use.
    Core(rdm_core::error::Error),
    /// No source repository to read guidance from.
    NoSourceRepo {
        /// Why there is none.
        reason: String,
    },
    /// A range asked of a host that attaches no way to compare two revisions
    /// of the source repository, as `rdm serve`'s does not.
    RangeUnavailable,
    /// A revision the source repository does not hold, as far as it tells the
    /// caller.
    RevisionMissing {
        /// The revision as given.
        rev: String,
        /// Which revision it was.
        role: RevisionRole,
        /// The repository looked in.
        location: String,
    },
    /// Files at the guidance location that are not valid guidance
    /// documents.
    InvalidDocuments(Vec<Problem>),
    /// A configured guidance location that is not a usable glob.
    InvalidLocation {
        /// The configured value.
        pattern: String,
        /// Why it was refused, worded to follow the pattern.
        reason: String,
    },
    /// A queried path that is not a path of the source repository.
    InvalidPath {
        /// The path as given.
        path: String,
        /// Why it was refused, worded to follow the path.
        reason: String,
    },
    /// A `change/` reference where a plan item is wanted: a change has no
    /// body to cite source paths.
    InvalidItem {
        /// The reference as given.
        reference: String,
    },
    /// `--at-review` names no review of the project.
    ReviewNotFound {
        /// The review id as given.
        id: String,
    },
    /// `--rule` names an ID that no guidance document has.
    RuleNotFound {
        /// The ID as given.
        rule: String,
    },
    /// `--rule` names a rule that a sweep does not look for.
    RuleNotSwept {
        /// The rule.
        rule: String,
        /// The path of its document.
        document: String,
        /// Why it is not looked for.
        why: NotSwept,
    },
    /// The source repository was cloned without some of the commits that the
    /// units are ranked by.
    HistoryIncomplete {
        /// The revision the commits lead to.
        revision: String,
        /// How many days before it are asked about.
        days: u32,
    },
}

/// Why a sweep does not look for a rule that is named.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotSwept {
    /// Its document is a premise.
    Premise,
    /// Its document is not for reviews.
    NotForReview,
}

/// A `Result` whose error is the guidance extension's [`Error`].
pub type Result<T> = std::result::Result<T, Error>;

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Core(err) => fmt::Display::fmt(err, f),
            Error::NoSourceRepo { reason } => write!(
                f,
                "guidance is read from the project's source repository, and there is none to \
                 read: {reason}"
            ),
            Error::RangeUnavailable => f.write_str(
                "the files changed between `base` and `head` cannot be listed here — name them \
                 with `paths`, and the revision to read the documents at with `at`",
            ),
            Error::RevisionMissing {
                rev,
                role,
                location,
            } => {
                let (what, next) = match role {
                    RevisionRole::At => ("the `at` revision", "fetch it, or name another"),
                    RevisionRole::AtReview => (
                        "the revision the `at_review` review was judged by",
                        "fetch it, or name another with `at`",
                    ),
                    RevisionRole::Base => ("the `base` revision", "fetch it, or name another"),
                    RevisionRole::Head => ("the `head` revision", "fetch it, or name another"),
                    RevisionRole::DefaultBranch => (
                        "the project's default branch",
                        "name one with `at`, or set the project's source branch with `rdm project \
                         update <project> --source-branch <branch>`",
                    ),
                };
                write!(f, "{what} `{rev}` is not in {location} — {next}")
            }
            Error::InvalidDocuments(problems) => {
                f.write_str("the project's guidance is invalid:")?;
                for problem in problems {
                    write!(f, "\n  {problem}")?;
                }
                Ok(())
            }
            Error::InvalidLocation { pattern, reason } => {
                write!(f, "`guidance.documents` is `{pattern}`, which {reason}")
            }
            Error::InvalidPath { path, reason } => write!(
                f,
                "`{path}` {reason} — write a path from the source repository's root"
            ),
            Error::InvalidItem { reference } => write!(
                f,
                "`{reference}` is a change, which cites no source paths — name its \
                 range with `base` and `head`"
            ),
            Error::ReviewNotFound { id } => write!(
                f,
                "the project has no review `{id}` — `rdm review list` prints the ids"
            ),
            Error::RuleNotFound { rule } => write!(
                f,
                "no guidance document has the rule `{rule}` — `rdm guidance list` prints the \
                 rules of each"
            ),
            Error::RuleNotSwept {
                rule,
                document,
                why,
            } => {
                let document = visible(document);
                match why {
                    NotSwept::Premise => write!(
                        f,
                        "`{rule}` in {document} is a premise, a fact and no rule to look for — \
                         name a rule of an `architecture` or `practice` document"
                    ),
                    NotSwept::NotForReview => write!(
                        f,
                        "`{rule}` is in {document}, whose `stages` do not include `review` — add \
                         it there, or name another rule"
                    ),
                }
            }
            Error::HistoryIncomplete { revision, days } => write!(
                f,
                "the source repository is a shallow clone and lacks some of the commits in the \
                 {days} days before {revision} — run `git fetch --unshallow` in it, or give a \
                 smaller `days` if it reaches back more than a day before that commit"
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

/// The error as the extension reports it from an operation.
impl From<Error> for ExtensionError {
    fn from(err: Error) -> ExtensionError {
        let (code, class) = match err {
            Error::Core(err) => return KIT.core(err),
            Error::NoSourceRepo { .. } => ("no-source-repo", ErrorClass::Refused),
            Error::RangeUnavailable => ("range-unavailable", ErrorClass::Refused),
            Error::RevisionMissing { .. } => ("revision-missing", ErrorClass::NotFound),
            Error::InvalidDocuments(_) => ("invalid-document", ErrorClass::InvalidInput),
            Error::InvalidLocation { .. } => ("invalid-location", ErrorClass::InvalidInput),
            Error::InvalidPath { .. } => ("invalid-path", ErrorClass::InvalidInput),
            Error::InvalidItem { .. } => ("invalid-item", ErrorClass::InvalidInput),
            Error::ReviewNotFound { .. } => ("review-not-found", ErrorClass::NotFound),
            Error::RuleNotFound { .. } => ("rule-not-found", ErrorClass::NotFound),
            Error::RuleNotSwept { .. } => ("rule-not-swept", ErrorClass::InvalidInput),
            Error::HistoryIncomplete { .. } => ("history-incomplete", ErrorClass::Refused),
        };
        ExtensionError::new(format!("{}.{code}", KIT.ns()), err.to_string(), class)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_refusal_has_its_code_and_class_and_names_its_cause() {
        let missing = |role| Error::RevisionMissing {
            rev: "v9".to_string(),
            role,
            location: "/src/demo".to_string(),
        };
        let not_swept = |why| Error::RuleNotSwept {
            rule: "TDD-1".to_string(),
            document: "docs/a\u{1b}.md".to_string(),
            why,
        };
        for (err, code, class, needles) in [
            (
                Error::NoSourceRepo {
                    reason: "nothing configured".to_string(),
                },
                "guidance.no-source-repo",
                ErrorClass::Refused,
                &["nothing configured"][..],
            ),
            (
                Error::RangeUnavailable,
                "guidance.range-unavailable",
                ErrorClass::Refused,
                &["`base`", "`head`", "`paths`", "`at`"],
            ),
            (
                missing(RevisionRole::Base),
                "guidance.revision-missing",
                ErrorClass::NotFound,
                &["`base`", "`v9`", "/src/demo"],
            ),
            (
                missing(RevisionRole::AtReview),
                "guidance.revision-missing",
                ErrorClass::NotFound,
                &["`at_review`", "`v9`", "/src/demo", "`at`"],
            ),
            (
                missing(RevisionRole::DefaultBranch),
                "guidance.revision-missing",
                ErrorClass::NotFound,
                &["default branch", "`v9`", "/src/demo", "`at`"],
            ),
            (
                Error::InvalidDocuments(vec![
                    Problem::new("a.md", "one"),
                    Problem::new("b.md", "two"),
                ]),
                "guidance.invalid-document",
                ErrorClass::InvalidInput,
                &["a.md: one", "b.md: two"],
            ),
            (
                Error::InvalidLocation {
                    pattern: "docs[".to_string(),
                    reason: "is not a valid glob".to_string(),
                },
                "guidance.invalid-location",
                ErrorClass::InvalidInput,
                &["guidance.documents", "`docs[`"],
            ),
            (
                Error::InvalidPath {
                    path: "/x".to_string(),
                    reason: "is absolute".to_string(),
                },
                "guidance.invalid-path",
                ErrorClass::InvalidInput,
                &["`/x`", "is absolute"],
            ),
            (
                Error::InvalidItem {
                    reference: "change/abc".to_string(),
                },
                "guidance.invalid-item",
                ErrorClass::InvalidInput,
                &["`change/abc`", "`base`"],
            ),
            (
                Error::ReviewNotFound {
                    id: "2020-01-01-0000-0000".to_string(),
                },
                "guidance.review-not-found",
                ErrorClass::NotFound,
                &["`2020-01-01-0000-0000`", "rdm review list"],
            ),
            (
                Error::RuleNotFound {
                    rule: "TDD-9".to_string(),
                },
                "guidance.rule-not-found",
                ErrorClass::NotFound,
                &["`TDD-9`", "rdm guidance list"],
            ),
            (
                not_swept(NotSwept::Premise),
                "guidance.rule-not-swept",
                ErrorClass::InvalidInput,
                &["`TDD-1`", "docs/a\\u{1b}.md", "premise"],
            ),
            (
                not_swept(NotSwept::NotForReview),
                "guidance.rule-not-swept",
                ErrorClass::InvalidInput,
                &["`TDD-1`", "docs/a\\u{1b}.md", "`stages`", "`review`"],
            ),
            (
                Error::HistoryIncomplete {
                    revision: "abc123".to_string(),
                    days: 90,
                },
                "guidance.history-incomplete",
                ErrorClass::Refused,
                &[
                    "90 days",
                    "abc123",
                    "git fetch --unshallow",
                    "smaller `days`",
                    "more than a day",
                ],
            ),
        ] {
            let reported = ExtensionError::from(err);
            assert_eq!(reported.code, code);
            assert_eq!(reported.class, class);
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
    fn a_core_error_keeps_its_message_and_class() {
        let core = || rdm_core::error::Error::InvalidConfigValue {
            key: "guidance.documents".to_string(),
            value: "/x".to_string(),
            valid: "a glob".to_string(),
        };
        let reported = ExtensionError::from(Error::from(core()));
        assert_eq!(reported.code, "guidance.invalid-config-value");
        assert_eq!(reported.class, ErrorClass::InvalidInput);
        assert_eq!(Error::from(core()).to_string(), core().to_string());
        let kernel = Error::from(rdm_kernel::Error::Git("broken".to_string()));
        assert!(kernel.to_string().contains("broken"));
    }
}
