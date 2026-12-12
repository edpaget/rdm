//! The [`Extension`] trait a built-in extension implements, and the
//! [`ExtensionError`] it fails with.

use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::Error;
use crate::host_api::Host;
use crate::manifest::Manifest;

/// A unit that contributes operations, compiled into the binary.
///
/// The host calls [`manifest`](Self::manifest) once, at registration, and
/// [`call`](Self::call) for each operation the manifest declares. An
/// extension reaches documents, the source repository and other
/// extensions' operations only through the [`Host`] it is handed.
pub trait Extension: Send {
    /// What the extension declares about itself.
    ///
    /// # Errors
    ///
    /// An [`ExtensionError`] when the extension cannot describe itself; the
    /// host then refuses it.
    fn manifest(&mut self) -> Result<Manifest, ExtensionError>;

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
    /// Anything else.
    Internal,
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
}

impl fmt::Display for ExtensionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ExtensionError {}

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
            other => ExtensionError::new(
                format!("host.{}", other.code()),
                other.to_string(),
                other.class(),
            ),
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
