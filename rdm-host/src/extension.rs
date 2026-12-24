//! The [`Extension`] trait every extension implements, the
//! [`ExtensionError`] it fails with, the [`Warning`] it may record, and the
//! [`Fault`] a transport reports.

use std::fmt;
use std::time::{Duration, Instant};

use rdm_kernel::kind::KindSpec;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::Error;
use crate::event::{Event, Verdict};
use crate::host_api::Host;
use crate::manifest::{Manifest, RenderFormat};
use crate::view::View;

/// A request to render an operation's output in one of the formats its
/// spec declares ([`OperationSpec::renders`](crate::manifest::OperationSpec::renders)):
/// what [`Extension::render`] is handed.
#[derive(Debug, Clone, Copy)]
pub struct RenderRequest<'a> {
    /// The operation whose output it is.
    pub op: &'a str,
    /// The format to render it in.
    pub format: RenderFormat,
    /// The operation's output, as the successful call returned it.
    pub output: &'a Value,
    /// When the answer is due: the host's call deadline from the moment it
    /// asked. Enforced for an executable extension, advisory for a
    /// built-in, as for a call.
    pub deadline: Instant,
}

/// A request to describe an operation's output in the shared rendering
/// vocabulary, for an operation whose spec declares
/// [`view`](crate::manifest::OperationSpec::view): what
/// [`Extension::view`] is handed.
#[derive(Debug, Clone, Copy)]
pub struct ViewRequest<'a> {
    /// The operation whose output it is.
    pub op: &'a str,
    /// The operation's output, as the successful call returned it.
    pub output: &'a Value,
    /// When the answer is due, as for a [`RenderRequest`].
    pub deadline: Instant,
}

/// A unit that contributes operations, and may declare kinds of document.
///
/// The host calls [`manifest`](Self::manifest) once, at registration, then
/// [`kinds`](Self::kinds) once,
/// [`call`](Self::call) for each operation the manifest declares, and
/// [`event`](Self::event) for each event its manifest subscribes to. An
/// extension reaches documents, the source repository and other
/// extensions' operations only through the [`Host`] it is handed.
///
/// The trait is the same whatever the transport. A built-in extension is a
/// crate implementing it, compiled into the binary; an executable
/// extension is a child process the host speaks to over a pipe, through an
/// implementation of this trait that forwards each method to it. The
/// registry, the dispatcher and event delivery treat both alike. The child
/// side, [`protocol::serve`](crate::protocol::serve), runs any
/// implementation of this trait over stdin and stdout, so an extension
/// written in Rust runs on either transport unchanged.
pub trait Extension: Send {
    /// What the extension declares about itself.
    ///
    /// # Errors
    ///
    /// An [`ExtensionError`] when the extension cannot describe itself; the
    /// host then refuses it.
    fn manifest(&mut self) -> Result<Manifest, ExtensionError>;

    /// The kinds the extension declares and owns.
    ///
    /// The host asks once, at registration, and registers them after the
    /// kinds its builder was given
    /// ([`ExtensionHost::kinds`](crate::registry::ExtensionHost::kinds)),
    /// so link checking, backlinks, tag counts and document queries read
    /// their documents as they read any other kind's. When one of them
    /// cannot be registered, the extension is refused
    /// ([`RefusalReason::InvalidKind`](crate::registry::RefusalReason::InvalidKind))
    /// and none is.
    ///
    /// The default declares none. An executable extension cannot declare a
    /// kind: a kind's checks and hooks are functions, which do not cross
    /// the pipe.
    ///
    /// # Examples
    ///
    /// ```
    /// use rdm_host::{Extension, ExtensionError, ExtensionHost, Host, Manifest};
    /// use rdm_kernel::kind::{KindHooks, KindRegistry, KindSpec, Layout, Roles};
    /// use serde_json::Value;
    ///
    /// struct Widgets;
    ///
    /// impl Extension for Widgets {
    ///     fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
    ///         Ok(Manifest {
    ///             name: "widgets".to_string(),
    ///             version: semver::Version::new(1, 0, 0),
    ///             api: semver::VersionReq::STAR,
    ///             requires: Default::default(),
    ///             operations: Vec::new(),
    ///             subscriptions: Vec::new(),
    ///             routes: Vec::new(),
    ///             assets: Vec::new(),
    ///             slots: Vec::new(),
    ///             fields: Vec::new(),
    ///         })
    ///     }
    ///
    ///     fn kinds(&self) -> Vec<KindSpec> {
    ///         vec![KindSpec {
    ///             name: "widget",
    ///             id: "{widget}",
    ///             layouts: &[Layout {
    ///                 name: "active",
    ///                 template: "projects/{project}/widgets/{widget}.md",
    ///             }],
    ///             aliases: &[],
    ///             roles: Roles::default(),
    ///             references: &[],
    ///             view_check: None,
    ///             hooks: KindHooks::default(),
    ///             parts: None,
    ///         }]
    ///     }
    ///
    ///     fn call(
    ///         &mut self,
    ///         _op: &str,
    ///         _input: Value,
    ///         _host: &mut dyn Host,
    ///     ) -> Result<Value, ExtensionError> {
    ///         Ok(Value::Null)
    ///     }
    /// }
    ///
    /// let base = KindRegistry::new();
    /// let host = ExtensionHost::builder(&base).extension(Box::new(Widgets)).build();
    /// assert!(host.kinds().kind("widget").is_some());
    /// ```
    fn kinds(&self) -> Vec<KindSpec> {
        Vec::new()
    }

    /// Runs operation `op` on `input`, which the host has already
    /// validated against the operation's input schema.
    ///
    /// # Errors
    ///
    /// An [`ExtensionError`] when the operation fails. Every write the
    /// operation staged is then discarded with the rest of the top-level
    /// call.
    fn call(
        &mut self,
        op: &str,
        input: Value,
        host: &mut dyn Host,
    ) -> Result<Value, ExtensionError>;

    /// Handles `event`, one the manifest subscribes to, and answers
    /// whether to let the write stand.
    ///
    /// `host` is read-only while an event is delivered: writing through
    /// it fails with [`Error::WriteInEvent`] (or, through the store port,
    /// `rdm_kernel::Error::WriteRefused`), and calling a mutating operation
    /// is refused; read-only operations may be called. The call's context
    /// is `event.context`, and [`Host::context`] too.
    ///
    /// The default handles no event: it fails, so an extension that
    /// subscribes without implementing this refuses every `pre-write` and
    /// `validate` it is sent rather than accepting them unseen.
    ///
    /// # Errors
    ///
    /// An [`ExtensionError`] when it cannot decide. For `pre-write` and
    /// `validate` that refuses the write, as [`Verdict::Refuse`] does; for
    /// `post-write` and `post-commit` it is reported.
    fn event(&mut self, event: &Event, host: &mut dyn Host) -> Result<Verdict, ExtensionError> {
        let _ = host;
        Err(ExtensionError::new(
            "host.event-not-handled",
            format!(
                "the extension subscribes to `{}` but does not handle events — implement \
                 `Extension::event`",
                event.event
            ),
            ErrorClass::Internal,
        ))
    }

    /// Renders an operation's output as text in a format its spec
    /// declares in [`renders`](crate::manifest::OperationSpec::renders).
    ///
    /// The host asks only after the operation has succeeded, and only for
    /// a declared format. Rendering is pure: it is handed no [`Host`], so
    /// it reads nothing and writes nothing beyond `request.output`.
    ///
    /// The default renders nothing: it fails with
    /// `host.render-not-handled`, so an extension that declares `renders`
    /// without implementing this fails every render it is asked for.
    ///
    /// # Errors
    ///
    /// An [`ExtensionError`] when it cannot render the output; an adapter
    /// then falls back to a rendering of its own.
    fn render(&mut self, request: &RenderRequest<'_>) -> Result<String, ExtensionError> {
        Err(ExtensionError::new(
            "host.render-not-handled",
            format!(
                "the extension declares that it renders `{}` as {} but does not render \
                 output — implement `Extension::render`",
                request.op, request.format
            ),
            ErrorClass::Internal,
        ))
    }

    /// Describes an operation's output in the shared rendering vocabulary,
    /// for an operation whose spec declares
    /// [`view`](crate::manifest::OperationSpec::view); the adapter renders
    /// the [`View`] as text or markdown.
    ///
    /// The host asks only after the operation has succeeded, and only when
    /// its spec declares `view`. Like rendering, it is pure: it is handed no
    /// [`Host`].
    ///
    /// The default describes nothing: it fails with `host.view-not-handled`.
    ///
    /// # Errors
    ///
    /// An [`ExtensionError`] when it cannot describe the output; an adapter
    /// then falls back to a generic view.
    fn view(&mut self, request: &ViewRequest<'_>) -> Result<View, ExtensionError> {
        Err(ExtensionError::new(
            "host.view-not-handled",
            format!(
                "the extension declares that it describes `{}`'s output but does not — \
                 implement `Extension::view`",
                request.op
            ),
            ErrorClass::Internal,
        ))
    }

    /// The transport fault the last [`call`](Self::call),
    /// [`event`](Self::event), [`render`](Self::render) or
    /// [`view`](Self::view) ended in, if any, taken so it is reported once.
    ///
    /// The host asks after every call and every event. A fault means the
    /// extension can no longer be trusted: the host marks it unavailable for
    /// the rest of its life and fails the call with
    /// [`Error::DeadlineExceeded`] or [`Error::ExtensionCrashed`] (for an
    /// event, [`SubscriberFailure::DeadlineExceeded`] or
    /// [`SubscriberFailure::Crashed`](crate::event::SubscriberFailure::Crashed)),
    /// whatever the call itself returned.
    ///
    /// The default reports none: a built-in extension has no transport to
    /// fail. An executable extension reports a child it killed for missing
    /// its deadline, or one that exited or broke the protocol.
    ///
    /// [`SubscriberFailure::DeadlineExceeded`]: crate::event::SubscriberFailure::DeadlineExceeded
    fn take_fault(&mut self) -> Option<Fault> {
        None
    }

    /// Takes how long the last call or event waited before the extension
    /// was asked at all: for another request's turn with a process they
    /// share.
    ///
    /// The host asks after every event, and leaves the time out when it
    /// judges whether the subscriber kept to the event deadline.
    ///
    /// The default is none: only a handle of a
    /// [`SharedExecutable`](crate::executable::SharedExecutable) waits.
    fn take_wait(&mut self) -> Duration {
        Duration::ZERO
    }
}

/// A transport fault: why an extension's answer could not be had.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "fault", rename_all = "kebab-case")]
pub enum Fault {
    /// It did not answer by its deadline, and was stopped.
    DeadlineExceeded {
        /// The deadline, in milliseconds.
        deadline_ms: u64,
        /// How long it had run when it was stopped, in milliseconds.
        elapsed_ms: u64,
    },
    /// It exited, closed its output, or broke the protocol before it
    /// answered.
    Crashed {
        /// What happened.
        message: String,
    },
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Fault::DeadlineExceeded {
                deadline_ms,
                elapsed_ms,
            } => write!(
                f,
                "it did not answer within its {deadline_ms} ms deadline and was stopped after \
                 {elapsed_ms} ms"
            ),
            Fault::Crashed { message } => f.write_str(message),
        }
    }
}

/// The status class an [`ExtensionError`] declares, which an adapter maps
/// to an exit status or an HTTP status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ErrorClass {
    /// The input was wrong.
    InvalidInput,
    /// Something named does not exist.
    NotFound,
    /// The request conflicts with what exists (a duplicate, a stale write).
    Conflict,
    /// The request was refused by a rule.
    Refused,
    /// Something outside this machine that the operation needs failed or did
    /// not answer: a git remote, a service.
    Upstream,
    /// Anything else.
    Internal,
}

impl From<&rdm_kernel::SyncError> for ErrorClass {
    /// The class of a failed synchronisation with a remote: `upstream` when
    /// the remote, or the way to it, failed; otherwise what the plan repo's
    /// own state or the request made of it.
    fn from(err: &rdm_kernel::SyncError) -> Self {
        use rdm_kernel::SyncError as S;
        match err {
            S::Failed { .. } | S::TimedOut { .. } | S::Stopped { .. } => ErrorClass::Upstream,
            S::UnknownRemote { .. } => ErrorClass::NotFound,
            S::Busy | S::InTheWay { .. } | S::Rejected { .. } => ErrorClass::Conflict,
            S::NoBranch
            | S::NoRemoteBranch { .. }
            | S::InProgress { .. }
            | S::CannotMerge { .. }
            | S::Unwritable { .. } => ErrorClass::Refused,
        }
    }
}

/// An operation's failure: a namespaced code, an actionable message and a
/// status class.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtensionError {
    /// A code namespaced by the extension (`tasks.task-not-found`), or by
    /// `host.` for a failure the host raised.
    pub code: String,
    /// What went wrong and what to do about it.
    pub message: String,
    /// The status class.
    pub class: ErrorClass,
}

impl ExtensionError {
    /// An error of `code`, `message` and `class`.
    pub fn new(code: impl Into<String>, message: impl Into<String>, class: ErrorClass) -> Self {
        ExtensionError {
            code: code.into(),
            message: message.into(),
            class,
        }
    }

    /// An error of `code` and `class` whose message is `err` with its cause
    /// chain: `err`'s `Display`, then each [`source`](std::error::Error::source)
    /// in turn as `": {source}"` — `outer: middle: root cause`, as anyhow's
    /// `{:#}` renders an error.
    ///
    /// A source whose text the message rendered so far already ends with is
    /// skipped, so an error that both prints its payload and returns it as
    /// its source (`I/O error: disk`, source `disk`) is not repeated.
    #[must_use]
    pub fn from_error(
        code: impl Into<String>,
        err: &(dyn std::error::Error + 'static),
        class: ErrorClass,
    ) -> Self {
        let mut message = err.to_string();
        let mut source = err.source();
        while let Some(cause) = source {
            let text = cause.to_string();
            if !message.ends_with(&text) {
                message.push_str(": ");
                message.push_str(&text);
            }
            source = cause.source();
        }
        ExtensionError::new(code, message, class)
    }
}

impl fmt::Display for ExtensionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ExtensionError {}

/// A problem the operation worked around: a namespaced code
/// (`models.unknown-key`) and an actionable message.
///
/// Shaped like an [`ExtensionError`] without a class: the operation
/// succeeded, so there is no status to map. An operation records one
/// through [`Host::warn`]; a successful top-level call returns every one
/// its operations recorded in
/// [`CallOutcome::warnings`](crate::dispatch::CallOutcome::warnings).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Warning {
    /// A code namespaced by the extension (`models.unknown-key`).
    pub code: String,
    /// What was worked around and what to do about it.
    pub message: String,
}

impl Warning {
    /// A warning of `code` and `message`.
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Warning {
            code: code.into(),
            message: message.into(),
        }
    }
}

impl fmt::Display for Warning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

/// A host error as an extension reports it, so an extension can
/// propagate one with `?`.
///
/// An [`Error::Extension`] (a nested operation's own failure) keeps that
/// extension's error as it was; any other host error gets the code
/// `host.<variant>` (`host.reentrant`), its message and its class.
impl From<&Error> for ExtensionError {
    fn from(err: &Error) -> Self {
        match err {
            Error::Extension { error, .. } => error.clone(),
            other => {
                ExtensionError::from_error(format!("host.{}", other.code()), other, other.class())
            }
        }
    }
}

impl From<Error> for ExtensionError {
    fn from(err: Error) -> Self {
        ExtensionError::from(&err)
    }
}

impl From<rdm_kernel::Error> for ExtensionError {
    fn from(err: rdm_kernel::Error) -> Self {
        ExtensionError::from(Error::Kernel(err))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An error whose message is `.0` and whose source is `.1`.
    #[derive(Debug)]
    struct Chained(&'static str, Option<Box<Chained>>);

    impl fmt::Display for Chained {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str(self.0)
        }
    }

    impl std::error::Error for Chained {
        fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
            self.1.as_deref().map(|e| e as _)
        }
    }

    fn outer() -> Chained {
        Chained("outer", Some(Box::new(Chained("root cause", None))))
    }

    #[test]
    fn from_error_renders_the_source_chain() {
        let err = ExtensionError::from_error("x.failed", &outer(), ErrorClass::Internal);
        assert_eq!(err.message, "outer: root cause");
        assert_eq!(err.code, "x.failed");
        assert_eq!(err.class, ErrorClass::Internal);
    }

    #[test]
    fn from_error_skips_a_cause_the_message_already_ends_with() {
        let err = Chained("I/O error: disk", Some(Box::new(Chained("disk", None))));
        let err = ExtensionError::from_error("x.io", &err, ErrorClass::Internal);
        assert_eq!(err.message, "I/O error: disk");
    }

    #[test]
    fn a_host_error_keeps_its_cause_chain() {
        let err = Error::Kernel(rdm_kernel::Error::Io(std::io::Error::other(outer())));
        let message = ExtensionError::from(&err).message;
        assert!(message.contains("root cause"), "{message}");
    }
}
