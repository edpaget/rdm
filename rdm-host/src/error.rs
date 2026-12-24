//! The host's error type.

use std::fmt;

use crate::event::{EventFailure, EventName};
use crate::extension::{ErrorClass, ExtensionError};
use crate::schema::Violation;
use crate::ui::SLOTS;

/// Errors the host raises: refusing or failing an operation call, or a
/// [`Host`](crate::host_api::Host) method.
#[derive(Debug)]
pub enum Error {
    /// No registered extension offers the operation.
    UnknownOperation {
        /// The operation named.
        op: String,
    },
    /// The input does not satisfy the operation's input schema; the
    /// operation did not run.
    InvalidInput {
        /// The operation.
        op: String,
        /// Every way the input fails the schema.
        violations: Vec<Violation>,
    },
    /// The operation's output does not satisfy its output schema.
    InvalidOutput {
        /// The operation.
        op: String,
        /// Every way the output fails the schema.
        violations: Vec<Violation>,
    },
    /// A nested call into an extension already on the call stack; the
    /// operation did not run.
    Reentrant {
        /// The operation called.
        op: String,
        /// The extension that offers it.
        extension: String,
        /// The extensions on the call stack, outermost first.
        stack: Vec<String>,
    },
    /// A nested call failed after its subtree staged a write. The store has
    /// no savepoints, so the whole top-level call fails, even when the
    /// caller handled the nested failure.
    NestedCallFailed {
        /// The top-level operation.
        op: String,
        /// The nested operation that failed.
        nested: String,
        /// Its failure.
        source: ExtensionError,
    },
    /// An operation declared read-only staged writes.
    ReadOnlyOperationWrote {
        /// The operation.
        op: String,
        /// The paths it wrote or deleted, in path order.
        paths: Vec<String>,
    },
    /// An extension's operation failed.
    Extension {
        /// The extension.
        extension: String,
        /// The operation.
        op: String,
        /// Its failure.
        error: ExtensionError,
    },
    /// A document reference names no registered kind, or its ID does not
    /// fit the kind's ID template.
    InvalidDocRef {
        /// The reference, `<kind>/<id>`.
        doc: String,
    },
    /// The document does not exist in any of its kind's layouts.
    DocumentNotFound {
        /// The reference, `<kind>/<id>`.
        doc: String,
    },
    /// The kind declares no layout of that name.
    UnknownLayout {
        /// The kind.
        kind: String,
        /// The layout named.
        layout: String,
    },
    /// A workspace read of a repository facet the caller did not attach.
    NoRepository {
        /// The role read.
        role: crate::workspace::RepoRole,
        /// The facet read.
        facet: crate::workspace::RepoFacet,
    },
    /// Subscribers to a refusing event (`pre-write` or `validate`) refused
    /// the operation's writes; every write was discarded.
    Refused {
        /// The top-level operation.
        op: String,
        /// The event that refused.
        event: EventName,
        /// Every subscriber failure, in delivery order.
        failures: Vec<EventFailure>,
    },
    /// A document write was refused before it was staged: a `pre-write`
    /// subscriber refused it, or an earlier write of the call was refused.
    /// The whole top-level call fails with [`Error::Refused`] whatever the
    /// writer does with this error.
    WriteRefused {
        /// The store-relative path.
        path: String,
        /// The document, `<kind>/<id>`, when the path is one.
        doc: Option<String>,
    },
    /// A document write would give a field an extension contributes to the
    /// kind a value the field may not hold. The write was not staged, and
    /// the call may go on: it can write the document again with another
    /// value.
    InvalidField {
        /// The document, `<kind>/<id>`.
        doc: String,
        /// The frontmatter key.
        field: String,
        /// The extension that contributes it.
        extension: String,
        /// Every way the value is invalid.
        violations: Vec<Violation>,
    },
    /// A write, or a call to a mutating operation, while an extension fills a
    /// slot of a page ([`Host::fragments`](crate::host_api::Host::fragments)):
    /// showing a page only reads.
    WriteInFragment,
    /// [`Host::fragments`](crate::host_api::Host::fragments) was asked for a
    /// slot that is none of [`SLOTS`](crate::ui::SLOTS).
    UnknownSlot {
        /// The slot.
        slot: String,
    },
    /// A write, or a call to a mutating operation, while an event is
    /// delivered: events read and never write.
    WriteInEvent {
        /// The event being delivered.
        event: EventName,
    },
    /// The extension crashed earlier and is unavailable for the rest of the
    /// host's life; the operation did not run.
    ExtensionUnavailable {
        /// The extension.
        extension: String,
        /// The operation called.
        op: String,
    },
    /// An executable extension did not answer an operation call by its
    /// deadline and was stopped; every write was discarded, and the
    /// extension is unavailable for the rest of the host's life.
    DeadlineExceeded {
        /// The extension.
        extension: String,
        /// The operation called.
        op: String,
        /// The deadline, in milliseconds.
        deadline_ms: u64,
        /// How long it had run when it was stopped, in milliseconds.
        elapsed_ms: u64,
    },
    /// An executable extension exited, closed its output or broke the
    /// protocol during an operation call; every write was discarded, and
    /// the extension is unavailable for the rest of the host's life.
    ExtensionCrashed {
        /// The extension.
        extension: String,
        /// The operation called.
        op: String,
        /// What happened.
        message: String,
    },
    /// A host operation was called over a store that keeps no
    /// version-control state: its [`plan_repo`](rdm_kernel::VersionedStore::plan_repo)
    /// is `None`. Nothing ran.
    NoPlanRepo {
        /// The operation.
        op: String,
    },
    /// A host operation was called from inside another call — by an
    /// extension's operation or event handler — rather than at top level.
    /// It is refused before it runs, so the caller's call is not poisoned.
    TopLevelOnly {
        /// The operation.
        op: String,
    },
    /// The adapter does not serve the operation, or not with this input, to
    /// the call it runs in
    /// ([`ExtensionHostBuilder::call_guard`](crate::ExtensionHostBuilder::call_guard));
    /// or it is called to fill a slot of a page, and the time that may take
    /// is spent ([`Host::deadline_is_fixed`](crate::host_api::Host::deadline_is_fixed)).
    /// It is refused before it runs, so the caller's call is not poisoned.
    ///
    /// Or the call may not write
    /// ([`Ports::without_writes`](crate::Ports::without_writes)): a mutating
    /// operation is refused before it runs likewise, and one that is not but
    /// writes all the same fails the whole call.
    CallNotServed {
        /// The operation.
        op: String,
        /// Why.
        reason: String,
    },
    /// The kernel or the store failed.
    Kernel(rdm_kernel::Error),
}

impl Error {
    /// The variant's kebab-case name, the part of an
    /// [`ExtensionError`] code after `host.`.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Error::UnknownOperation { .. } => "unknown-operation",
            Error::InvalidInput { .. } => "invalid-input",
            Error::InvalidOutput { .. } => "invalid-output",
            Error::Reentrant { .. } => "reentrant",
            Error::NestedCallFailed { .. } => "nested-call-failed",
            Error::ReadOnlyOperationWrote { .. } => "read-only-operation-wrote",
            Error::Extension { .. } => "extension",
            Error::InvalidDocRef { .. } => "invalid-doc-ref",
            Error::DocumentNotFound { .. } => "document-not-found",
            Error::UnknownLayout { .. } => "unknown-layout",
            Error::NoRepository { .. } => "no-repository",
            Error::Refused { .. } => "refused",
            Error::WriteRefused { .. } => "write-refused",
            Error::InvalidField { .. } => "invalid-field",
            Error::WriteInEvent { .. } => "write-in-event",
            Error::WriteInFragment => "write-in-fragment",
            Error::UnknownSlot { .. } => "unknown-slot",
            Error::ExtensionUnavailable { .. } => "extension-unavailable",
            Error::DeadlineExceeded { .. } => "deadline-exceeded",
            Error::ExtensionCrashed { .. } => "extension-crashed",
            Error::NoPlanRepo { .. } => "no-plan-repo",
            Error::TopLevelOnly { .. } => "top-level-only",
            Error::CallNotServed { .. } => "call-not-served",
            Error::Kernel(_) => "kernel",
        }
    }

    /// The status class of the failure.
    #[must_use]
    pub fn class(&self) -> ErrorClass {
        match self {
            Error::UnknownOperation { .. } | Error::DocumentNotFound { .. } => ErrorClass::NotFound,
            Error::InvalidInput { .. }
            | Error::InvalidField { .. }
            | Error::InvalidDocRef { .. }
            | Error::UnknownLayout { .. }
            | Error::UnknownSlot { .. } => ErrorClass::InvalidInput,
            Error::Reentrant { .. }
            | Error::NoRepository { .. }
            | Error::Refused { .. }
            | Error::WriteRefused { .. }
            | Error::WriteInEvent { .. }
            | Error::WriteInFragment
            | Error::ExtensionUnavailable { .. }
            | Error::NoPlanRepo { .. }
            | Error::TopLevelOnly { .. }
            | Error::CallNotServed { .. } => ErrorClass::Refused,
            Error::NestedCallFailed { source, .. } => source.class,
            Error::Extension { error, .. } => error.class,
            Error::InvalidOutput { .. }
            | Error::ReadOnlyOperationWrote { .. }
            | Error::DeadlineExceeded { .. }
            | Error::ExtensionCrashed { .. } => ErrorClass::Internal,
            Error::Kernel(err) => match err {
                rdm_kernel::Error::HistoryUnavailable
                | rdm_kernel::Error::RevisionUnknown { .. }
                | rdm_kernel::Error::BodyAtRevisionMissing { .. } => ErrorClass::NotFound,
                rdm_kernel::Error::StaleWrite { .. }
                | rdm_kernel::Error::ChangesetPathOverwritten { .. }
                | rdm_kernel::Error::ChangesetDeletePathRecreated { .. }
                | rdm_kernel::Error::PlanRepoBusy { .. } => ErrorClass::Conflict,
                rdm_kernel::Error::InvalidPath(_)
                | rdm_kernel::Error::InvalidTag(_)
                | rdm_kernel::Error::InvalidRevisionInput(_) => ErrorClass::InvalidInput,
                rdm_kernel::Error::WriteRefused { .. } => ErrorClass::Refused,
                rdm_kernel::Error::Sync(err) => ErrorClass::from(err),
                _ => ErrorClass::Internal,
            },
        }
    }
}

/// `violations` joined for a message.
pub(crate) fn joined(violations: &[crate::schema::Violation]) -> String {
    violations
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("; ")
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::UnknownOperation { op } => write!(
                f,
                "no registered extension offers operation `{op}` — list the registered \
                 operations to find its name"
            ),
            Error::InvalidInput { op, violations } => write!(
                f,
                "invalid input for operation `{op}` — {}; nothing ran",
                joined(violations)
            ),
            Error::InvalidOutput { op, violations } => write!(
                f,
                "operation `{op}` returned output its schema does not allow — {}; its writes \
                 were discarded. This is a defect in the extension that offers it",
                joined(violations)
            ),
            Error::Reentrant {
                op,
                extension,
                stack,
            } => write!(
                f,
                "refused the call to `{op}`: extension `{extension}` is already on the call \
                 stack ({}), and an extension cannot be re-entered",
                stack.join(" -> ")
            ),
            Error::NestedCallFailed { op, nested, source } => write!(
                f,
                "operation `{op}` failed because its nested call to `{nested}` failed after \
                 staging writes; every write was discarded. The nested failure: {source}"
            ),
            Error::ReadOnlyOperationWrote { op, paths } => write!(
                f,
                "operation `{op}` is declared read-only but staged writes to {}; nothing was \
                 written. This is a defect in the extension that offers it",
                paths.join(", ")
            ),
            Error::Extension { error, .. } => write!(f, "{error}"),
            Error::InvalidDocRef { doc } => write!(
                f,
                "`{doc}` names no document: its kind is not registered or its ID does not \
                 fit the kind's ID shape"
            ),
            Error::DocumentNotFound { doc } => write!(f, "document `{doc}` does not exist"),
            Error::UnknownLayout { kind, layout } => {
                write!(f, "kind `{kind}` has no layout named `{layout}`")
            }
            Error::NoRepository { role, facet } => write!(
                f,
                "no {role} repository ({facet}) is attached to this call — run it from inside \
                 the project's source checkout"
            ),
            Error::Refused {
                op,
                event,
                failures,
            } => {
                write!(
                    f,
                    "operation `{op}` was refused on `{event}`; every write was discarded"
                )?;
                for failure in failures {
                    write!(f, "\n  - {failure}")?;
                }
                Ok(())
            }
            Error::WriteRefused { path, doc } => write!(
                f,
                "the write to {} was refused before it was staged; the operation will fail \
                 and discard every write",
                doc.as_deref().unwrap_or(path)
            ),
            Error::InvalidField {
                doc,
                field,
                extension,
                violations,
            } => write!(
                f,
                "cannot write `{doc}`: its field `{field}`, which extension `{extension}` adds, \
                 is invalid — {}; the write was not staged. Correct the value, or remove the field",
                joined(violations)
            ),
            Error::WriteInFragment => f.write_str(
                "extensions cannot write while filling a slot of a page: showing a page only \
                 reads — write from an operation or a route of your own",
            ),
            Error::UnknownSlot { slot } => write!(
                f,
                "there is no slot `{slot}` — the slots are {}",
                SLOTS.map(|slot| format!("`{slot}`")).join(", ")
            ),
            Error::WriteInEvent { event } => write!(
                f,
                "cannot write while handling `{event}`: events read and never write — stage \
                 the change in an operation instead"
            ),
            Error::ExtensionUnavailable { extension, op } => write!(
                f,
                "refused the call to `{op}`: extension `{extension}` crashed or was stopped \
                 earlier and stays unavailable for the rest of this command (under `rdm \
                 serve`, of this request)"
            ),
            Error::DeadlineExceeded {
                extension,
                op,
                deadline_ms,
                elapsed_ms,
            } => write!(
                f,
                "extension `{extension}` did not answer `{op}` within its {deadline_ms} ms \
                 deadline and was stopped after {elapsed_ms} ms; every write was discarded. The \
                 next command (under `rdm serve`, the next request) starts it again — report it \
                 to the extension's maintainer"
            ),
            Error::ExtensionCrashed {
                extension,
                op,
                message,
            } => write!(
                f,
                "extension `{extension}` crashed during `{op}`: {message}; every write was \
                 discarded. The next command (under `rdm serve`, the next request) starts it \
                 again — report it to the extension's maintainer"
            ),
            Error::NoPlanRepo { op } => write!(
                f,
                "operation `{op}` acts on the plan repo's version control, and this store \
                 keeps no version-control state — run it over a git plan repo"
            ),
            Error::TopLevelOnly { op } => write!(
                f,
                "refused the call to `{op}`: it is a host operation, which runs only as a \
                 top-level call, never from inside an extension's operation or event handler"
            ),
            Error::CallNotServed { op, reason } => {
                write!(f, "refused the call to `{op}`: {reason}")
            }
            Error::Kernel(err) => write!(f, "{err}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        // `Display` already writes a kernel error whole, so it is
        // transparent: its own source, not itself, comes next in a chain.
        match self {
            Error::Kernel(err) => std::error::Error::source(err),
            _ => None,
        }
    }
}

impl From<rdm_kernel::Error> for Error {
    fn from(err: rdm_kernel::Error) -> Self {
        Error::Kernel(err)
    }
}

/// The host's result type.
pub type Result<T> = std::result::Result<T, Error>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_read_of_history_that_is_not_there_is_not_found() {
        for err in [
            rdm_kernel::Error::HistoryUnavailable,
            rdm_kernel::Error::RevisionUnknown {
                sha: "abc".to_string(),
            },
            rdm_kernel::Error::BodyAtRevisionMissing {
                path: "a.md".to_string(),
                sha: "abc".to_string(),
            },
        ] {
            let message = err.to_string();
            let err = ExtensionError::from(err);
            assert_eq!(err.class, ErrorClass::NotFound, "{message}");
            assert_eq!(err.message, message);
        }
    }

    #[test]
    fn a_failed_sync_is_the_upstreams_fault_only_when_the_remote_failed() {
        use rdm_kernel::{SyncError, SyncStep};
        let remote = || "origin".to_string();
        for (err, class) in [
            (
                SyncError::Failed {
                    step: SyncStep::Fetch,
                    remote: remote(),
                    detail: "could not resolve host".to_string(),
                    unattended: true,
                },
                ErrorClass::Upstream,
            ),
            (
                SyncError::TimedOut {
                    step: SyncStep::Push,
                    remote: remote(),
                    limit_secs: 45,
                },
                ErrorClass::Upstream,
            ),
            (SyncError::Busy, ErrorClass::Conflict),
            (
                SyncError::UnknownRemote { remote: remote() },
                ErrorClass::NotFound,
            ),
            (SyncError::NoBranch, ErrorClass::Refused),
        ] {
            let message = err.to_string();
            let err = ExtensionError::from(rdm_kernel::Error::from(err));
            assert_eq!(err.class, class, "{message}");
            assert_eq!(err.message, message);
        }
    }
}
