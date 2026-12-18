//! The runs extension's errors: the run-record refusals, plus every
//! `rdm_core` error the run operations pass on.
//!
//! [`Error::Core`] is transparent: it prints as the core error prints and
//! hands on the core error's own source, so an error chain reads exactly as
//! it did when these operations lived in `rdm-core`.

use std::fmt;

use rdm_extkit::{Kit, kebab};
use rdm_host::{ErrorClass, ExtensionError};

use crate::model::RunStatus;

/// Errors the run-record operations return.
#[derive(Debug)]
pub enum Error {
    /// An `rdm_core` error: a missing project, roadmap, phase or task, a
    /// read or write failure, malformed frontmatter.
    Core(rdm_core::error::Error),
    /// An item operation another extension serves (`task.get`, …) failed
    /// for a reason other than the item's absence: that operation's error,
    /// whose message this one prints and whose code and class it keeps.
    Host(ExtensionError),
    /// The specified run record was not found.
    RunNotFound(String),
    /// The task a run targets does not exist. Carries the slug; the text is
    /// the tasks extension's own.
    TaskNotFound(String),
    /// No roadmap of the project has this slug; the text is the roadmaps
    /// extension's own.
    RoadmapNotFound(String),
    /// No phase of the roadmap has this stem or number; the text is the
    /// roadmaps extension's own.
    PhaseNotFound(String),
    /// Repeated run-id generation attempts all collided with existing run
    /// files.
    RunIdExhausted,
    /// A unit or close write targeted a run that is already closed or
    /// abandoned.
    RunNotOpen {
        /// The terminal run.
        run_id: String,
        /// Its current (terminal) status.
        status: RunStatus,
    },
    /// `unit-start` was called while another unit entry of the run is still
    /// open; a run's unit windows never overlap.
    RunUnitAlreadyOpen {
        /// The run.
        run_id: String,
        /// The unit whose entry is still open.
        unit: String,
        /// That entry's attempt ordinal.
        attempt: u32,
    },
    /// `unit-end` was called on a run with no open unit entry.
    RunNoOpenUnit(String),
    /// A task run's unit named something other than the run's task.
    RunUnitMismatch {
        /// The run.
        run_id: String,
        /// The unit that was named.
        unit: String,
        /// The task slug the run drives, which is the only valid unit.
        expected: String,
    },
    /// A unit's outcome was empty.
    RunOutcomeEmpty,
    /// A round entry's model was empty or whitespace-only.
    RunRoundModelEmpty,
    /// A run's stop reason was empty or whitespace-only.
    RunStopReasonEmpty,
}

/// A `Result` whose error is the runs extension's [`Error`].
pub type Result<T> = std::result::Result<T, Error>;

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Core(err) => fmt::Display::fmt(err, f),
            Error::Host(err) => f.write_str(&err.message),
            Error::RunNotFound(id) => {
                write!(f, "run not found: {id} — list runs with `rdm run list`")
            }
            Error::TaskNotFound(slug) => write!(f, "task not found: {slug}"),
            Error::RoadmapNotFound(name) => write!(
                f,
                "roadmap not found: {name} — create it with `rdm roadmap create`"
            ),
            Error::PhaseNotFound(name) => write!(f, "phase not found: {name}"),
            Error::RunIdExhausted => {
                write!(
                    f,
                    "failed to generate a unique run id after repeated attempts — re-run `rdm run record`"
                )
            }
            Error::RunNotOpen { run_id, status } => {
                write!(
                    f,
                    "run '{run_id}' is {status} — a closed or abandoned run accepts no further unit or close writes; record a new one with `rdm run record`"
                )
            }
            Error::RunUnitAlreadyOpen {
                run_id,
                unit,
                attempt,
            } => {
                write!(
                    f,
                    "run '{run_id}' still has unit '{unit}' (attempt {attempt}) open — end it with `rdm run unit-end {run_id} --outcome <outcome>` before starting another"
                )
            }
            Error::RunNoOpenUnit(run_id) => {
                write!(
                    f,
                    "run '{run_id}' has no open unit — start one with `rdm run unit-start {run_id} --unit <stem-or-number>`"
                )
            }
            Error::RunUnitMismatch {
                run_id,
                unit,
                expected,
            } => {
                write!(
                    f,
                    "unit '{unit}' is not part of run '{run_id}', which drives task '{expected}' — pass `--unit {expected}`"
                )
            }
            Error::RunOutcomeEmpty => {
                write!(
                    f,
                    "a unit outcome cannot be empty — pass a non-empty `--outcome` (e.g. reviewed, rework, escalated)"
                )
            }
            Error::RunRoundModelEmpty => {
                write!(
                    f,
                    "a round entry's model cannot be empty — pass the model id rdm requested with `--model`"
                )
            }
            Error::RunStopReasonEmpty => {
                write!(
                    f,
                    "a run's stop reason cannot be empty — pass a non-empty `--stop-reason` saying why the run stopped (e.g. done, blocked, interrupted)"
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

impl Error {
    /// The error as the runs extension reports it from an operation.
    ///
    /// A core error goes through `kit`'s core mapping. A run refusal keeps
    /// its message and gets the code `<ns>.<variant in kebab-case>`
    /// (`runs.run-not-found`) and the class rdm-extkit's table gave it while
    /// it was a core error: a missing run is `not-found`, a write the run's
    /// state forbids is `conflict`, an empty outcome, model or stop reason
    /// is `invalid-input`, and an exhausted id is `internal`.
    #[must_use]
    pub fn into_extension_error(self, kit: Kit) -> ExtensionError {
        let class = match &self {
            Error::Core(_) | Error::Host(_) => None,
            Error::RunNotFound(_)
            | Error::TaskNotFound(_)
            | Error::RoadmapNotFound(_)
            | Error::PhaseNotFound(_) => Some(ErrorClass::NotFound),
            Error::RunNotOpen { .. }
            | Error::RunUnitAlreadyOpen { .. }
            | Error::RunNoOpenUnit(_)
            | Error::RunUnitMismatch { .. } => Some(ErrorClass::Conflict),
            Error::RunOutcomeEmpty | Error::RunRoundModelEmpty | Error::RunStopReasonEmpty => {
                Some(ErrorClass::InvalidInput)
            }
            Error::RunIdExhausted => Some(ErrorClass::Internal),
        };
        match (self, class) {
            (Error::Core(err), _) => kit.core(err),
            (Error::Host(err), _) => err,
            (err, class) => {
                let debug = format!("{err:?}");
                let variant: String = debug
                    .chars()
                    .take_while(char::is_ascii_alphanumeric)
                    .collect();
                ExtensionError::new(
                    format!("{}.{}", kit.ns(), kebab(&variant)),
                    err.to_string(),
                    class.unwrap_or(ErrorClass::Internal),
                )
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KIT: Kit = Kit::new("runs");

    #[test]
    fn a_core_error_prints_and_chains_as_the_core_error_does() {
        let core = rdm_core::error::Error::ProjectNotFound("x".to_string());
        let message = core.to_string();
        let err = Error::from(core);
        assert_eq!(err.to_string(), message);
        assert!(std::error::Error::source(&err).is_none());

        let core = rdm_core::error::Error::Io(std::io::Error::other("disk"));
        let cause = std::error::Error::source(&core)
            .expect("a core I/O error has a source")
            .to_string();
        let err = Error::from(core);
        let source =
            std::error::Error::source(&err).expect("Error::Core passes the source through");
        assert_eq!(source.to_string(), cause);
        assert_eq!(source.to_string(), "disk");
    }

    #[test]
    fn a_run_refusal_keeps_its_code_and_class() {
        let cases = [
            (
                Error::RunNotFound("r1".to_string()),
                "runs.run-not-found",
                ErrorClass::NotFound,
            ),
            (
                Error::TaskNotFound("t1".to_string()),
                "runs.task-not-found",
                ErrorClass::NotFound,
            ),
            (
                Error::RunNoOpenUnit("r1".to_string()),
                "runs.run-no-open-unit",
                ErrorClass::Conflict,
            ),
            (
                Error::RunUnitMismatch {
                    run_id: "r1".to_string(),
                    unit: "a".to_string(),
                    expected: "b".to_string(),
                },
                "runs.run-unit-mismatch",
                ErrorClass::Conflict,
            ),
            (
                Error::RunStopReasonEmpty,
                "runs.run-stop-reason-empty",
                ErrorClass::InvalidInput,
            ),
            (
                Error::RunIdExhausted,
                "runs.run-id-exhausted",
                ErrorClass::Internal,
            ),
        ];
        for (err, code, class) in cases {
            let message = err.to_string();
            let ext = err.into_extension_error(KIT);
            assert_eq!(ext.code, code);
            assert_eq!(ext.class, class);
            assert_eq!(ext.message, message);
        }
    }

    #[test]
    fn a_core_error_maps_through_the_kit() {
        let ext = Error::from(rdm_core::error::Error::ProjectNotFound("x".to_string()))
            .into_extension_error(KIT);
        assert_eq!(ext.code, "runs.project-not-found");
        assert_eq!(ext.class, ErrorClass::NotFound);
    }

    #[test]
    fn a_missing_roadmap_or_phase_is_a_not_found_run_refusal() {
        let cases = [
            (
                Error::RoadmapNotFound("x".to_string()),
                "runs.roadmap-not-found",
                "roadmap not found: x — create it with `rdm roadmap create`",
            ),
            (
                Error::PhaseNotFound("x".to_string()),
                "runs.phase-not-found",
                "phase not found: x",
            ),
        ];
        for (err, code, message) in cases {
            let ext = err.into_extension_error(KIT);
            assert_eq!(ext.code, code);
            assert_eq!(ext.class, ErrorClass::NotFound);
            assert_eq!(ext.message, message);
        }
    }
}
