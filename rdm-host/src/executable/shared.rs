//! One executable extension's child process, shared by many hosts.
//!
//! A long-lived embedder — the server, which builds a host per request —
//! wraps each executable extension once in a [`SharedExecutable`] and
//! registers a fresh [`handle`](SharedExecutable::handle) on every host it
//! builds. Every handle speaks to the one child.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use serde_json::Value;

use super::ExecutableExtension;
use super::turn::{Refused, Turn, Turns};
use crate::event::{DEFAULT_CALL_DEADLINE, DEFAULT_EVENT_DEADLINE, Event, Verdict};
use crate::extension::{ErrorClass, Extension, ExtensionError, Fault, RenderRequest, ViewRequest};
use crate::host_api::Host;
use crate::manifest::Manifest;
use crate::view::View;

/// The code of the error a request that got no turn is refused with.
pub(crate) const BUSY: &str = "host.extension-busy";

/// An [`ExecutableExtension`] shared by every host built from its
/// [`handle`](SharedExecutable::handle)s: one child process, started lazily
/// as the extension alone would be, and kept for the life of the last
/// handle and clone.
///
/// - **Manifest.** The first host to read the manifest — from the cache,
///   or by starting the child — keeps it: a later host is built without
///   starting the child or waiting on it. A read that fails is not kept, so
///   the next host tries again. A child started again after a fault whose
///   manifest differs from the kept one — the executable was replaced —
///   fails that call and drops the kept manifest, so the next host reads
///   the new one.
/// - **One call at a time.** The calls, events, renders and views sent to
///   the child take turns, first come first served. A request that involves
///   no handle never waits for one.
/// - **A wait ends.** It is refused at the deadline of the call that waits —
///   the call's own, an event's, a render's or a view's, and at a manifest
///   read the startup deadline — and at once when the request whose turn it
///   is waits, itself or through others, for one this request has: of the
///   requests that wait for each other in a ring, one is refused and the
///   others go on. The refusal is an [`ExtensionError`] of code
///   `host.extension-busy` and class [`Refused`](ErrorClass::Refused), and
///   no [`Fault`]: nothing was sent to the child, which goes on with what it
///   does, and the handle stays usable. A handle's calls must be made on one
///   thread per request, as an [`ExtensionHost`](crate::ExtensionHost)'s
///   are: the thread is what tells one request from another.
/// - **Waiting is not the child's time.** Its deadline starts with its turn,
///   and [`Extension::take_wait`] tells the host what to leave out of the
///   extension's own. A deadline that is fixed
///   ([`Host::deadline_is_fixed`]) is the exception: the wait counts, and is
///   refused at half the time left, so a child that gets its turn has at
///   least the other half.
/// - **Restart after a fault.** A child that crashed, or was killed at its
///   deadline, is dropped, and the host that saw the fault marks the
///   extension unavailable for its own life only; the next host's call
///   starts a new child.
///
/// # Examples
///
/// ```no_run
/// use rdm_host::ExtensionHost;
/// use rdm_host::executable::{ExecutableExtension, ManifestCache, SharedExecutable};
/// use rdm_kernel::KindRegistry;
///
/// let kinds = KindRegistry::new();
/// let shared = SharedExecutable::new(
///     ExecutableExtension::new("/usr/local/bin/rdm-ext-acme")
///         .with_cache(ManifestCache::new("/home/me/.cache/rdm/extensions")),
/// );
/// // One host per request, every one speaking to the same child.
/// for _ in 0..2 {
///     let host = ExtensionHost::builder(&kinds)
///         .extension(shared.handle())
///         .build();
///     assert!(host.refusals().is_empty());
/// }
/// ```
#[derive(Clone)]
pub struct SharedExecutable {
    inner: Arc<Inner>,
}

/// What every handle shares.
struct Inner {
    /// The manifest, once a host has read it; empty until a read
    /// succeeds, and again once the child it describes is replaced. When
    /// both are taken, `process` is taken first.
    manifest: Mutex<Option<Manifest>>,
    /// The extension, and with it the child process.
    process: Turns<ExecutableExtension>,
    /// The extension's path and startup deadline, readable without a turn.
    path: PathBuf,
    startup_deadline: Duration,
}

impl SharedExecutable {
    /// Shares `extension`.
    #[must_use]
    pub fn new(extension: ExecutableExtension) -> SharedExecutable {
        SharedExecutable {
            inner: Arc::new(Inner {
                manifest: Mutex::new(None),
                path: extension.path.clone(),
                startup_deadline: extension.startup_deadline,
                process: Turns::new(extension),
            }),
        }
    }

    /// A handle to register on one host: an [`Extension`] that forwards to
    /// the shared child and keeps the faults it sees for its own host.
    #[must_use]
    pub fn handle(&self) -> Box<dyn Extension> {
        Box::new(Handle {
            inner: Arc::clone(&self.inner),
            fault: None,
            waited: Duration::ZERO,
        })
    }

    /// The running child's process ID, when it has been started and is
    /// running. Waits, without limit, for a call in progress.
    #[must_use]
    pub fn pid(&self) -> Option<u32> {
        self.inner.process.take(None).ok()?.pid()
    }
}

impl Inner {
    /// A turn with the extension, waited for until `deadline`. One passed on
    /// by a holder that panicked is taken like any other: the extension
    /// clears its child on any fault, so its state is sound.
    ///
    /// # Errors
    ///
    /// `host.extension-busy`, when there is none to be had.
    fn turn(&self, deadline: Instant) -> Result<Turn<'_, ExecutableExtension>, ExtensionError> {
        let started = Instant::now();
        self.process.take(Some(deadline)).map_err(|refused| {
            let name = match &*self.manifest() {
                Some(manifest) => format!("`{}`", manifest.name),
                None => format!("at {}", self.path.display()),
            };
            let why = match refused {
                Refused::Deadline => format!(
                    "extension {name} was busy with other requests for the {} ms this call could \
                     wait",
                    super::round_millis(started.elapsed())
                ),
                Refused::Crossed => format!(
                    "extension {name} is busy with a request that itself waits for an extension \
                     this one is calling, so neither could go on"
                ),
            };
            ExtensionError::new(
                BUSY,
                format!("{why}; nothing was sent to it — try again"),
                ErrorClass::Refused,
            )
        })
    }

    /// The kept manifest, locked for no longer than it takes to read or
    /// replace it; poisoning is ignored.
    fn manifest(&self) -> MutexGuard<'_, Option<Manifest>> {
        self.manifest.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// One host's view of a [`SharedExecutable`].
struct Handle {
    inner: Arc<Inner>,
    /// The fault this host's last request ended in, until taken.
    fault: Option<Fault>,
    /// How long this host's last request waited for its turn, until taken.
    waited: Duration,
}

impl Handle {
    /// Waits for a turn with the extension until `deadline` — or, when it is
    /// `fixed` and the wait is taken from the child's own time, for half the
    /// time until then, so that the child has the other half — runs `ask` on
    /// it, then keeps the fault it ended in, taken in the same turn, so no
    /// other host's request can take it. When the extension no longer holds
    /// a registered manifest — the child it started describes itself
    /// differently — the kept manifest is dropped too, so the next host
    /// reads it again.
    fn with<T>(
        &mut self,
        deadline: Instant,
        fixed: bool,
        ask: impl FnOnce(&mut ExecutableExtension) -> Result<T, ExtensionError>,
    ) -> Result<T, ExtensionError> {
        let started = Instant::now();
        let until = if fixed {
            started + deadline.saturating_duration_since(started) / 2
        } else {
            deadline
        };
        let turn = self.inner.turn(until);
        self.waited = started.elapsed();
        let mut extension = turn?;
        extension.waited = self.waited;
        let answer = ask(&mut extension);
        self.fault = extension.take_fault();
        if extension.registered.is_none() {
            *self.inner.manifest() = None;
        }
        answer
    }
}

impl Extension for Handle {
    /// The kept manifest; else the extension's, read in a turn waited for
    /// no longer than the startup deadline, and kept when the read succeeds.
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        if let Some(manifest) = self.inner.manifest().clone() {
            return Ok(manifest);
        }
        let deadline = Instant::now() + self.inner.startup_deadline;
        let mut extension = self.inner.turn(deadline)?;
        // Another host may have read it while this one waited.
        if let Some(manifest) = self.inner.manifest().clone() {
            return Ok(manifest);
        }
        let manifest = extension.manifest()?;
        *self.inner.manifest() = Some(manifest.clone());
        Ok(manifest)
    }

    fn call(
        &mut self,
        op: &str,
        input: Value,
        host: &mut dyn Host,
    ) -> Result<Value, ExtensionError> {
        let deadline = host.deadline();
        let deadline = deadline.unwrap_or_else(|| Instant::now() + DEFAULT_CALL_DEADLINE);
        let fixed = host.deadline_is_fixed();
        self.with(deadline, fixed, |extension| extension.call(op, input, host))
    }

    fn event(&mut self, event: &Event, host: &mut dyn Host) -> Result<Verdict, ExtensionError> {
        let deadline = host.deadline();
        let deadline = deadline.unwrap_or_else(|| Instant::now() + DEFAULT_EVENT_DEADLINE);
        let fixed = host.deadline_is_fixed();
        self.with(deadline, fixed, |extension| extension.event(event, host))
    }

    fn render(&mut self, request: &RenderRequest<'_>) -> Result<String, ExtensionError> {
        self.with(request.deadline, false, |extension| {
            extension.render(request)
        })
    }

    fn view(&mut self, request: &ViewRequest<'_>) -> Result<View, ExtensionError> {
        self.with(request.deadline, false, |extension| extension.view(request))
    }

    fn take_fault(&mut self) -> Option<Fault> {
        self.fault.take()
    }

    fn take_wait(&mut self) -> Duration {
        std::mem::take(&mut self.waited)
    }
}
