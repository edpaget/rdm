//! Executable extensions: an extension that is a separate program, run as a
//! child process the host speaks the executable protocol
//! ([`protocol`](crate::protocol)) to over its stdin and stdout.
//!
//! This module is transport machinery, not plan data: it spawns processes
//! and reads and writes its own cache files, and never touches the plan
//! repo — every document an executable extension reads or writes goes
//! through the [`Host`] of the call it serves, as a built-in's does.
//!
//! [`ExecutableExtension`] implements [`Extension`], so the registry, the
//! dispatcher and event delivery run unchanged for it:
//!
//! - **Lazy start.** The child is started on the first operation call or
//!   event delivered to it — or at registration, to read its manifest,
//!   when the [`ManifestCache`] has no entry for it — and reused for the
//!   rest of the host's life (under the CLI, one command). With a cached
//!   manifest, a command that involves none of its operations or events
//!   never starts it.
//! - **Deadlines.** Every request carries its deadline as `deadline_ms`; a
//!   child that does not answer by it is killed and reaped, and the call
//!   or event fails with [`Fault::DeadlineExceeded`]. The child is judged
//!   on its own time: its deadline moves back by the time the host spends
//!   answering each of its `host/*` requests, a nested call included,
//!   which runs on a deadline of its own, and by the time the request
//!   waited for its turn with a [`SharedExecutable`]'s child. A child that exits,
//!   closes its output or breaks the protocol is [`Fault::Crashed`]. Either
//!   way the host keeps it unavailable for the rest of its life.
//! - **Shutdown.** Dropping the extension closes the child's stdin — the
//!   protocol's shutdown — and kills it if it has not exited within a
//!   grace of one second.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::event::{DEFAULT_CALL_DEADLINE, Event, Verdict};
use crate::extension::{ErrorClass, Extension, ExtensionError, Fault, RenderRequest, ViewRequest};
use crate::host_api::Host;
use crate::manifest::{API_VERSION, Manifest};
use crate::protocol::methods::{
    EventParams, InitializeParams, InitializeResult, OpCallParams, OpRenderParams, OpRenderResult,
    OpViewParams, OpViewResult,
};
use crate::protocol::{RpcError, code, method};
use crate::view::View;

mod cache;
mod connection;
mod shared;
mod turn;

pub use cache::{ManifestCache, Mtime, Stamp};
use connection::{Answer, Connection, round_millis};
pub(crate) use shared::BUSY;
pub use shared::SharedExecutable;

/// How long a child may take to answer `initialize` when its manifest is
/// read at registration, before any call gives a deadline.
pub const DEFAULT_STARTUP_DEADLINE: Duration = Duration::from_secs(10);

/// How long a child is given to exit once its stdin is closed.
const SHUTDOWN_GRACE: Duration = Duration::from_secs(1);

/// An extension that is an executable, run as a child process over the
/// executable protocol. See the [module docs](self).
///
/// # Examples
///
/// ```no_run
/// use rdm_host::ExtensionHost;
/// use rdm_host::executable::{ExecutableExtension, ManifestCache};
/// use rdm_kernel::KindRegistry;
///
/// let kinds = KindRegistry::new();
/// let cache = ManifestCache::new("/home/me/.cache/rdm/extensions");
/// let host = ExtensionHost::builder(&kinds)
///     .extension(Box::new(
///         ExecutableExtension::new("/usr/local/bin/rdm-ext-acme").with_cache(cache),
///     ))
///     .build();
/// for (extension, op) in host.operations() {
///     println!("{extension}: {}", op.name);
/// }
/// ```
pub struct ExecutableExtension {
    path: PathBuf,
    cache: Option<ManifestCache>,
    startup_deadline: Duration,
    /// The manifest the host registered it under, from the cache or from
    /// the child; cleared when a child started later describes itself
    /// differently, until the manifest is read again.
    registered: Option<Manifest>,
    /// The running child, once started.
    child: Option<Connection>,
    /// The fault the last call or event ended in, until taken.
    fault: Option<Fault>,
    /// How long the next request waited for its turn with the child, which
    /// is not the child's time.
    waited: Duration,
}

impl ExecutableExtension {
    /// The executable at `path`, started with no arguments, inheriting
    /// the environment and working directory.
    pub fn new(path: impl Into<PathBuf>) -> ExecutableExtension {
        ExecutableExtension {
            path: path.into(),
            cache: None,
            startup_deadline: DEFAULT_STARTUP_DEADLINE,
            registered: None,
            child: None,
            fault: None,
            waited: Duration::ZERO,
        }
    }

    /// Reads and keeps its manifest in `cache`.
    #[must_use]
    pub fn with_cache(mut self, cache: ManifestCache) -> ExecutableExtension {
        self.cache = Some(cache);
        self
    }

    /// Sets how long the child may take to answer `initialize` when its
    /// manifest is read at registration; [`DEFAULT_STARTUP_DEADLINE`] when
    /// not set.
    #[must_use]
    pub fn startup_deadline(mut self, deadline: Duration) -> ExecutableExtension {
        self.startup_deadline = deadline;
        self
    }

    /// The executable's path, as given.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The running child's process ID, when it has been started and is
    /// running.
    #[must_use]
    pub fn pid(&self) -> Option<u32> {
        self.child.as_ref().map(Connection::pid)
    }

    /// Starts the child and reads its manifest, within `deadline`.
    fn start(&self, started: Instant, deadline: Instant) -> Result<(Connection, Manifest), Start> {
        let mut child = Connection::spawn(&self.path).map_err(|err| {
            if err.kind() == std::io::ErrorKind::NotFound {
                Start::NotFound(err.to_string())
            } else {
                Start::SpawnFailed(err.to_string())
            }
        })?;
        let params = serde_json::to_value(InitializeParams {
            api: API_VERSION.to_string(),
        })
        .unwrap_or(Value::Null);
        let answer = child
            .exchange(method::INITIALIZE, params, started, deadline, false, None)
            .map_err(Start::Fault)?;
        let manifest = match answer.outcome {
            Ok(result) => match serde_json::from_value::<InitializeResult>(result) {
                Ok(InitializeResult { manifest }) => manifest,
                Err(err) => {
                    child.kill();
                    return Err(Start::Failed(format!(
                        "its answer to `initialize` is not a manifest: {err}"
                    )));
                }
            },
            Err(err) => {
                child.kill();
                return Err(match extension_error(&err) {
                    Some(error) => Start::Refused(error),
                    None => Start::Failed(format!("it answered `initialize` with {err}")),
                });
            }
        };
        Ok((child, manifest))
    }

    /// The running child, started now — and checked against the
    /// registered manifest — if it is not yet; the fault to report when it
    /// cannot be.
    fn running(&mut self, started: Instant, deadline: Instant) -> Result<&mut Connection, Fault> {
        if self.child.is_none() {
            let (mut child, manifest) =
                self.start(started, deadline).map_err(|start| match start {
                    Start::Fault(fault) => fault,
                    other => Fault::Crashed {
                        message: other.to_string(),
                    },
                })?;
            if self
                .registered
                .as_ref()
                .is_some_and(|registered| *registered != manifest)
            {
                child.kill();
                if let Some(cache) = &self.cache {
                    cache.forget(&self.path);
                }
                self.registered = None;
                return Err(Fault::Crashed {
                    message: format!(
                        "its manifest changed since it was registered — the executable at {} \
                         was replaced since its manifest was read or cached; the cache entry \
                         is dropped, so the next host to register it reads it again (the next \
                         command, or under `rdm serve` the next request)",
                        self.path.display()
                    ),
                });
            }
            self.child = Some(child);
        }
        Ok(self.child.as_mut().expect("the child was just started"))
    }

    /// Sends request `method` with `params` to the running child, starting
    /// it first if need be, answering its `host/*` requests through `host`.
    /// The deadline is `host`'s, else `default_deadline` from now; with no
    /// `host`, the request takes no `host/*` request — one is a protocol
    /// violation — and its deadline is `given`. A deadline set before the
    /// request had its turn with the child moves back by the wait, unless it
    /// is fixed ([`Host::deadline_is_fixed`]).
    fn request(
        &mut self,
        method_name: &str,
        params: impl FnOnce(u64) -> Value,
        host: Option<&mut dyn Host>,
        default_deadline: Duration,
        given: Option<Instant>,
    ) -> Result<Answer, ExtensionError> {
        let started = Instant::now();
        let waited = std::mem::take(&mut self.waited);
        let fixed = host.as_deref().is_some_and(Host::deadline_is_fixed);
        let waited = if fixed { Duration::ZERO } else { waited };
        let deadline = host
            .as_deref()
            .and_then(Host::deadline)
            .or(given)
            .map_or_else(|| started + default_deadline, |at| at + waited);
        let outcome = self.running(started, deadline).and_then(|child| {
            let remaining = deadline.saturating_duration_since(Instant::now());
            child.exchange(
                method_name,
                params(round_millis(remaining)),
                started,
                deadline,
                fixed,
                host,
            )
        });
        match outcome {
            Ok(answer) => Ok(answer),
            Err(fault) => {
                self.child = None;
                let error = ExtensionError::new(
                    "host.extension-fault",
                    fault.to_string(),
                    ErrorClass::Internal,
                );
                self.fault = Some(fault);
                Err(error)
            }
        }
    }
}

/// The [`ExtensionError`] a `-32001` error carries.
fn extension_error(err: &RpcError) -> Option<ExtensionError> {
    if err.code != code::EXTENSION_ERROR {
        return None;
    }
    serde_json::from_value(err.data.clone()?).ok()
}

/// An extension's answer that is no `-32001` error, as an
/// [`ExtensionError`].
fn protocol_error(method_name: &str, err: &RpcError) -> ExtensionError {
    ExtensionError::new(
        "host.extension-protocol-error",
        format!("the extension answered `{method_name}` with {err}"),
        ErrorClass::Internal,
    )
}

/// Why a child could not be started and initialized.
enum Start {
    /// The executable does not exist.
    NotFound(String),
    /// It could not be spawned.
    SpawnFailed(String),
    /// Its `initialize` failed with its own error.
    Refused(ExtensionError),
    /// Its `initialize` answer was not a manifest.
    Failed(String),
    /// It missed the deadline, exited or broke the protocol.
    Fault(Fault),
}

impl std::fmt::Display for Start {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Start::NotFound(why) => write!(f, "it could not be started: {why}"),
            Start::SpawnFailed(why) => write!(f, "it could not be started: {why}"),
            Start::Refused(error) => write!(f, "it failed to describe itself: {error}"),
            Start::Failed(why) => f.write_str(why),
            Start::Fault(fault) => fault.fmt(f),
        }
    }
}

impl Extension for ExecutableExtension {
    /// The cached manifest when the cache holds a matching entry, without
    /// starting the child; otherwise the child's answer to `initialize`,
    /// within the startup deadline, stored in the cache. The child is then
    /// kept running for the calls to come.
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        if let Some(manifest) = self
            .cache
            .as_ref()
            .and_then(|cache| cache.lookup(&self.path))
        {
            self.registered = Some(manifest.clone());
            return Ok(manifest);
        }
        let stamp = self.cache.as_ref().and_then(|_| Stamp::of(&self.path).ok());
        let started = Instant::now();
        let (child, manifest) = self
            .start(started, started + self.startup_deadline)
            .map_err(|start| {
                let path = self.path.display();
                match start {
                    Start::NotFound(why) => ExtensionError::new(
                        "host.executable-not-found",
                        format!(
                            "executable extension {path} was not found ({why}) — install it or \
                             remove it from the configuration"
                        ),
                        ErrorClass::NotFound,
                    ),
                    Start::SpawnFailed(why) => ExtensionError::new(
                        "host.extension-start-failed",
                        format!(
                            "executable extension {path} could not be started ({why}) — check \
                             that it is an executable for this machine"
                        ),
                        ErrorClass::Internal,
                    ),
                    Start::Refused(error) => error,
                    other => ExtensionError::new(
                        "host.initialize-failed",
                        format!(
                            "executable extension {path} did not answer `initialize`: {other} — \
                             report it to the extension's maintainer"
                        ),
                        ErrorClass::Internal,
                    ),
                }
            })?;
        if let (Some(cache), Some(stamp)) = (&self.cache, &stamp) {
            // The cache is an optimisation: a failure to write it is a miss
            // next time.
            let _ = cache.store(stamp, &manifest);
        }
        self.registered = Some(manifest.clone());
        self.child = Some(child);
        Ok(manifest)
    }

    fn call(
        &mut self,
        op: &str,
        input: Value,
        host: &mut dyn Host,
    ) -> Result<Value, ExtensionError> {
        let context = host.context().clone();
        let op_name = op.to_string();
        let answer = self.request(
            method::OP_CALL,
            |deadline_ms| {
                serde_json::to_value(OpCallParams {
                    op: op_name,
                    input,
                    context,
                    deadline_ms,
                })
                .unwrap_or(Value::Null)
            },
            Some(&mut *host),
            DEFAULT_CALL_DEADLINE,
            None,
        )?;
        match answer.outcome {
            Ok(value) => {
                for warning in answer.warnings {
                    host.warn(warning);
                }
                Ok(value)
            }
            Err(err) => Err(extension_error(&err).unwrap_or_else(|| protocol_error(op, &err))),
        }
    }

    fn event(&mut self, event: &Event, host: &mut dyn Host) -> Result<Verdict, ExtensionError> {
        let answer = self.request(
            method::EVENT,
            |deadline_ms| {
                serde_json::to_value(EventParams {
                    event: event.clone(),
                    deadline_ms,
                })
                .unwrap_or(Value::Null)
            },
            Some(host),
            crate::event::DEFAULT_EVENT_DEADLINE,
            None,
        )?;
        match answer.outcome {
            Ok(value) => serde_json::from_value(value).map_err(|err| {
                ExtensionError::new(
                    "host.extension-protocol-error",
                    format!("the extension answered `event` with no verdict: {err}"),
                    ErrorClass::Internal,
                )
            }),
            Err(err) => {
                Err(extension_error(&err).unwrap_or_else(|| protocol_error(method::EVENT, &err)))
            }
        }
    }

    /// Sends `op/render`, which takes no `host/*` request, within the
    /// request's deadline. A child that does not know the method (`-32601`)
    /// fails with `host.extension-protocol-error`.
    fn render(&mut self, request: &RenderRequest<'_>) -> Result<String, ExtensionError> {
        let answer = self.request(
            method::OP_RENDER,
            |deadline_ms| {
                serde_json::to_value(OpRenderParams {
                    op: request.op.to_string(),
                    format: request.format,
                    output: request.output.clone(),
                    deadline_ms,
                })
                .unwrap_or(Value::Null)
            },
            None,
            DEFAULT_CALL_DEADLINE,
            Some(request.deadline),
        )?;
        match answer.outcome {
            Ok(value) => serde_json::from_value::<OpRenderResult>(value)
                .map(|result| result.text)
                .map_err(|err| {
                    ExtensionError::new(
                        "host.extension-protocol-error",
                        format!("the extension answered `op/render` with no text: {err}"),
                        ErrorClass::Internal,
                    )
                }),
            Err(err) => {
                Err(extension_error(&err)
                    .unwrap_or_else(|| protocol_error(method::OP_RENDER, &err)))
            }
        }
    }

    /// Sends `op/view`, which takes no `host/*` request, within the
    /// request's deadline. A child that does not know the method (`-32601`)
    /// fails with `host.extension-protocol-error`.
    fn view(&mut self, request: &ViewRequest<'_>) -> Result<View, ExtensionError> {
        let answer = self.request(
            method::OP_VIEW,
            |deadline_ms| {
                serde_json::to_value(OpViewParams {
                    op: request.op.to_string(),
                    output: request.output.clone(),
                    deadline_ms,
                })
                .unwrap_or(Value::Null)
            },
            None,
            DEFAULT_CALL_DEADLINE,
            Some(request.deadline),
        )?;
        match answer.outcome {
            Ok(value) => serde_json::from_value::<OpViewResult>(value)
                .map(|result| result.view)
                .map_err(|err| {
                    ExtensionError::new(
                        "host.extension-protocol-error",
                        format!("the extension answered `op/view` with no view: {err}"),
                        ErrorClass::Internal,
                    )
                }),
            Err(err) => {
                Err(extension_error(&err).unwrap_or_else(|| protocol_error(method::OP_VIEW, &err)))
            }
        }
    }

    fn take_fault(&mut self) -> Option<Fault> {
        self.fault.take()
    }
}

impl Drop for ExecutableExtension {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            child.shut_down(SHUTDOWN_GRACE);
        }
    }
}
