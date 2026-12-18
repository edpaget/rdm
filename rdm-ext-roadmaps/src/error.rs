//! The roadmaps extension's errors: the roadmap and phase refusals, plus
//! every `rdm_core` error the roadmap and phase logic passes on, every host
//! operation error it meets reading an item it does not own, and the
//! kernel's refusal to relocate a document.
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
    /// The task a promote or consolidate named does not exist. Carries the
    /// slug; the text is the tasks extension's own.
    TaskNotFound(String),
    /// No roadmap of the project has this slug.
    RoadmapNotFound(String),
    /// No phase of the roadmap has this stem or number.
    PhaseNotFound(String),
    /// A roadmap slug collided with a reserved prefix (see
    /// [`rdm_core::builtin_kinds::is_reserved_roadmap_slug`]).
    ReservedRoadmapSlug(String),
    /// Adding a dependency would create a cycle.
    CyclicDependency(String),
    /// A specified phase stem is not part of the source roadmap.
    InvalidPhaseSelection(String),
    /// The roadmap has incomplete phases and cannot be archived without force.
    RoadmapHasIncompletePhases(String),
    /// A `phase update --start-commit` targeted a phase that already has a
    /// recorded `started_head`. The field is write-once: the new value is
    /// rejected and the existing one — what `review source` uses — is left
    /// untouched.
    StartHeadAlreadyRecorded {
        /// The already-recorded value.
        existing: String,
    },
    /// A conditional estimate targeted a changed phase or an already-set
    /// estimate.
    PhaseEstimateConflict(String),
    /// The task is already in a terminal status (`done` or `wont-fix`) and
    /// cannot be consolidated into a roadmap — a task can only be folded
    /// once.
    TaskAlreadyConsolidated(String),
    /// A new phase's slug would make its file one another kind stores a
    /// document in — the slug `roadmap`, whose file is the roadmap's own
    /// `roadmap.md`.
    ReservedPhaseSlug {
        /// The refused slug.
        slug: String,
        /// The document stored in that file, as `<kind>/<id>`
        /// (`roadmap/<roadmap>`).
        document: String,
    },
    /// A new phase's slug is not a single path segment: holding a `/` (or a
    /// `\`), it would not name a file directly in the roadmap's directory,
    /// where the phase kind stores every phase.
    NestedPhaseSlug(String),
    /// A new phase's slug is a phase number: its file would be unreachable
    /// by its own stem, which names the phase whose `phase:` field holds
    /// that number.
    NumericPhaseSlug(String),
    /// A new phase's slug is spelled `phase-<n>-<rest>`: its file would
    /// capture identifiers that already name a bare `<rest>` phase.
    LegacyShapedPhaseSlug(String),
    /// A new phase's slug is already claimed by an existing phase stored
    /// under the legacy stem `phase-<n>-<slug>`.
    PhaseSlugShadowsLegacyStem {
        /// The refused slug.
        slug: String,
        /// The existing phase's legacy stem.
        stem: String,
    },
    /// A phase order (`rdm phase renumber --order`) names a stem that is
    /// not a phase of the roadmap.
    PhaseOrderUnknownStem {
        /// The stem named.
        stem: String,
        /// The roadmap being renumbered.
        roadmap: String,
    },
    /// A phase order names one stem more than once.
    PhaseOrderDuplicateStem(String),
    /// A phase order leaves out a phase of the roadmap: it must name every
    /// phase exactly once.
    PhaseOrderMissingStem {
        /// The stem left out.
        stem: String,
        /// The roadmap being renumbered.
        roadmap: String,
    },
    /// A phase position (`rdm phase renumber --to`, or the number an
    /// inserting `rdm phase create --number` would shift a phase to) is not
    /// one of the roadmap's positions.
    PhasePositionOutOfRange {
        /// The position asked for.
        to: u32,
        /// How many phases the roadmap has.
        count: usize,
        /// The roadmap.
        roadmap: String,
    },
    /// `rdm phase split` named a phase that is `done` or `wont-fix`: a
    /// finished phase is not divided.
    SplitTerminalPhase {
        /// The source phase's stem.
        stem: String,
        /// Its terminal status.
        status: crate::model::PhaseStatus,
    },
    /// Promoting a task needs the task kind's declared frontmatter keys, to
    /// tell the task's own keys from the unknown ones it carries onto the
    /// phase, and the host's registry has none: it does not know the task
    /// kind, or its task kind declares no
    /// [`declared_keys`](rdm_core::kind::KindHooks::declared_keys) hook.
    TaskKeysUndeclared,
    /// The kernel refused to relocate a document between layouts. A store
    /// failure is reported as [`Error::Core`] instead; archive and unarchive
    /// check that what they move exists first, so any other refusal is
    /// internal.
    Relocate(rdm_core::kernel::relocate::RelocateError),
}

/// A `Result` whose error is the roadmaps extension's [`Error`].
pub type Result<T> = std::result::Result<T, Error>;

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Core(err) => fmt::Display::fmt(err, f),
            Error::Host(err) => f.write_str(&err.message),
            Error::ReservedRoadmapSlug(slug) => {
                write!(
                    f,
                    "'{slug}' is a reserved prefix and cannot be used as a roadmap slug"
                )
            }
            Error::CyclicDependency(msg) => {
                write!(f, "cyclic dependency: {msg}")
            }
            Error::InvalidPhaseSelection(msg) => {
                write!(f, "invalid phase selection: {msg}")
            }
            Error::RoadmapHasIncompletePhases(slug) => {
                write!(
                    f,
                    "roadmap '{slug}' has incomplete phases — pass --force to archive anyway"
                )
            }
            Error::StartHeadAlreadyRecorded { existing } => write!(
                f,
                "started_head is already recorded as '{existing}' and is write-once — the new \
                 value was not written; that recorded value is what `review source` uses"
            ),
            Error::PhaseEstimateConflict(stem) => write!(
                f,
                "conditional estimate refused for '{stem}': phase changed or difficulty/model is already set; read the phase again before estimating"
            ),
            Error::ReservedPhaseSlug { slug, document } => write!(
                f,
                "'{slug}' cannot be a phase slug: the phase's file would be the one {document} is \
                 stored in, so choose another slug"
            ),
            Error::NestedPhaseSlug(slug) => write!(
                f,
                "'{slug}' cannot be a phase slug: a phase's slug is the name of its file in the \
                 roadmap's directory, so it must be a single path segment, with no `/` or `\\`"
            ),
            Error::NumericPhaseSlug(slug) => write!(
                f,
                "'{slug}' cannot be a phase slug: a number names the phase whose `phase:` field \
                 holds it, so choose a slug with a non-digit"
            ),
            Error::LegacyShapedPhaseSlug(slug) => write!(
                f,
                "'{slug}' cannot be a phase slug: a new phase's file is <slug>.md and its number \
                 is its `phase:` field, so drop the `phase-<n>-` prefix"
            ),
            Error::PhaseSlugShadowsLegacyStem { slug, stem } => write!(
                f,
                "phase slug '{slug}' is already claimed by the existing phase '{stem}' in this \
                 roadmap"
            ),
            Error::PhaseOrderUnknownStem { stem, roadmap } => write!(
                f,
                "phase order names '{stem}', which is not a phase of roadmap '{roadmap}'; \
                 nothing was changed"
            ),
            Error::PhaseOrderDuplicateStem(stem) => write!(
                f,
                "phase order lists '{stem}' more than once; nothing was changed"
            ),
            Error::PhaseOrderMissingStem { stem, roadmap } => write!(
                f,
                "phase order leaves out '{stem}': it must name every phase of roadmap \
                 '{roadmap}' exactly once; nothing was changed"
            ),
            Error::PhasePositionOutOfRange { to, count, roadmap } => write!(
                f,
                "position {to} is out of range: roadmap '{roadmap}' has {count} phase(s), so a \
                 position is 1..={count}; nothing was changed"
            ),
            Error::SplitTerminalPhase { stem, status } => write!(
                f,
                "phase '{stem}' is {status} and cannot be split: reopen it first (rdm phase \
                 update {stem} --status in-progress), or add the new phase beside it with rdm \
                 phase create <slug> --number <n>; nothing was changed"
            ),
            Error::Relocate(err) => fmt::Display::fmt(err, f),
            Error::TaskKeysUndeclared => f.write_str(
                "cannot promote a task: the host's task kind declares no frontmatter keys, so \
                 the task's own keys cannot be told from the ones to carry onto the phase; \
                 nothing was changed",
            ),
            Error::TaskNotFound(slug) => write!(f, "task not found: {slug}"),
            Error::RoadmapNotFound(name) => write!(
                f,
                "roadmap not found: {name} — create it with `rdm roadmap create`"
            ),
            Error::PhaseNotFound(name) => write!(f, "phase not found: {name}"),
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

impl From<rdm_core::kernel::relocate::RelocateError> for Error {
    fn from(err: rdm_core::kernel::relocate::RelocateError) -> Self {
        match err {
            rdm_core::kernel::relocate::RelocateError::Store(err) => Error::Core(err.into()),
            other => Error::Relocate(other),
        }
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
            Error::TaskNotFound(..) | Error::RoadmapNotFound(..) | Error::PhaseNotFound(..) => {
                ErrorClass::NotFound
            }
            Error::ReservedRoadmapSlug(..)
            | Error::InvalidPhaseSelection(..)
            | Error::ReservedPhaseSlug { .. }
            | Error::NestedPhaseSlug(..)
            | Error::NumericPhaseSlug(..)
            | Error::LegacyShapedPhaseSlug(..)
            | Error::PhaseOrderUnknownStem { .. }
            | Error::PhaseOrderDuplicateStem(..)
            | Error::PhaseOrderMissingStem { .. }
            | Error::PhasePositionOutOfRange { .. } => ErrorClass::InvalidInput,
            Error::CyclicDependency(..)
            | Error::PhaseSlugShadowsLegacyStem { .. }
            | Error::RoadmapHasIncompletePhases(..)
            | Error::StartHeadAlreadyRecorded { .. }
            | Error::PhaseEstimateConflict(..)
            | Error::TaskAlreadyConsolidated(..)
            | Error::SplitTerminalPhase { .. } => ErrorClass::Conflict,
            Error::Relocate(..) | Error::TaskKeysUndeclared => ErrorClass::Internal,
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

    /// Every refusal that moved here from `rdm_core::error::Error` keeps the
    /// text and the class `rdm_extkit::class_of` gave it there, and gets the
    /// code `roadmaps.<variant>` the `roadmaps` kit gave it.
    #[test]
    fn every_moved_refusal_keeps_its_text_code_and_class() {
        let cases = [
            (
                Error::ReservedRoadmapSlug("change".to_string()),
                "'change' is a reserved prefix and cannot be used as a roadmap slug",
                "roadmaps.reserved-roadmap-slug",
                ErrorClass::InvalidInput,
            ),
            (
                Error::CyclicDependency("a -> b -> a".to_string()),
                "cyclic dependency: a -> b -> a",
                "roadmaps.cyclic-dependency",
                ErrorClass::Conflict,
            ),
            (
                Error::InvalidPhaseSelection("x".to_string()),
                "invalid phase selection: x",
                "roadmaps.invalid-phase-selection",
                ErrorClass::InvalidInput,
            ),
            (
                Error::RoadmapHasIncompletePhases("rm".to_string()),
                "roadmap 'rm' has incomplete phases — pass --force to archive anyway",
                "roadmaps.roadmap-has-incomplete-phases",
                ErrorClass::Conflict,
            ),
            (
                Error::StartHeadAlreadyRecorded {
                    existing: "abc".to_string(),
                },
                "started_head is already recorded as 'abc' and is write-once — the new value was not written; that recorded value is what `review source` uses",
                "roadmaps.start-head-already-recorded",
                ErrorClass::Conflict,
            ),
            (
                Error::PhaseEstimateConflict("phase-1-x".to_string()),
                "conditional estimate refused for 'phase-1-x': phase changed or difficulty/model is already set; read the phase again before estimating",
                "roadmaps.phase-estimate-conflict",
                ErrorClass::Conflict,
            ),
        ];
        for (err, text, code, class) in cases {
            assert_eq!(err.to_string(), text);
            let ext = err.into_extension_error();
            assert_eq!((ext.code.as_str(), ext.class), (code, class), "{text}");
            assert_eq!(ext.message, text);
        }
    }

    #[test]
    fn a_relocate_store_failure_is_a_core_error() {
        let err = Error::from(rdm_core::kernel::relocate::RelocateError::Store(
            rdm_core::kernel::Error::Io(std::io::Error::other("disk")),
        ));
        assert!(matches!(err, Error::Core(_)), "{err:?}");
    }

    #[test]
    fn a_missing_task_is_not_found_with_the_tasks_extensions_text() {
        let err = Error::TaskNotFound("x".to_string());
        assert_eq!(err.to_string(), "task not found: x");
        let ext = err.into_extension_error();
        assert_eq!(
            (ext.code.as_str(), ext.class),
            ("roadmaps.task-not-found", ErrorClass::NotFound)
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

    #[test]
    fn the_new_phase_slug_refusals_are_distinct() {
        let cases = [
            (
                Error::ReservedPhaseSlug {
                    slug: "roadmap".to_string(),
                    document: "roadmap/r".to_string(),
                },
                "roadmaps.reserved-phase-slug",
                ErrorClass::InvalidInput,
            ),
            (
                Error::NestedPhaseSlug("a/b".to_string()),
                "roadmaps.nested-phase-slug",
                ErrorClass::InvalidInput,
            ),
            (
                Error::NumericPhaseSlug("7".to_string()),
                "roadmaps.numeric-phase-slug",
                ErrorClass::InvalidInput,
            ),
            (
                Error::LegacyShapedPhaseSlug("phase-2-bar".to_string()),
                "roadmaps.legacy-shaped-phase-slug",
                ErrorClass::InvalidInput,
            ),
            (
                Error::PhaseSlugShadowsLegacyStem {
                    slug: "foo".to_string(),
                    stem: "phase-1-foo".to_string(),
                },
                "roadmaps.phase-slug-shadows-legacy-stem",
                ErrorClass::Conflict,
            ),
        ];
        for (err, code, class) in cases {
            let ext = err.into_extension_error();
            assert_eq!((ext.code.as_str(), ext.class), (code, class));
        }
    }

    #[test]
    fn the_reorganizing_refusals_are_distinct() {
        let cases = [
            (
                Error::PhaseOrderUnknownStem {
                    stem: "nope".to_string(),
                    roadmap: "r".to_string(),
                },
                "roadmaps.phase-order-unknown-stem",
                ErrorClass::InvalidInput,
            ),
            (
                Error::PhaseOrderDuplicateStem("a".to_string()),
                "roadmaps.phase-order-duplicate-stem",
                ErrorClass::InvalidInput,
            ),
            (
                Error::PhaseOrderMissingStem {
                    stem: "b".to_string(),
                    roadmap: "r".to_string(),
                },
                "roadmaps.phase-order-missing-stem",
                ErrorClass::InvalidInput,
            ),
            (
                Error::PhasePositionOutOfRange {
                    to: 9,
                    count: 3,
                    roadmap: "r".to_string(),
                },
                "roadmaps.phase-position-out-of-range",
                ErrorClass::InvalidInput,
            ),
            (
                Error::SplitTerminalPhase {
                    stem: "a".to_string(),
                    status: crate::model::PhaseStatus::Done,
                },
                "roadmaps.split-terminal-phase",
                ErrorClass::Conflict,
            ),
        ];
        for (err, code, class) in cases {
            let ext = err.into_extension_error();
            assert_eq!((ext.code.as_str(), ext.class), (code, class));
        }
    }
}
