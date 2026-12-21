//! One executable extension's child process, shared by many hosts.
//!
//! A long-lived embedder — the server, which builds a host per request —
//! wraps each executable extension once in a [`SharedExecutable`] and
//! registers a fresh [`handle`](SharedExecutable::handle) on every host it
//! builds. Every handle speaks to the one child.

use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use serde_json::Value;

use super::ExecutableExtension;
use crate::event::{Event, Verdict};
use crate::extension::{Extension, ExtensionError, Fault, RenderRequest, ViewRequest};
use crate::host_api::Host;
use crate::manifest::Manifest;
use crate::view::View;

/// An [`ExecutableExtension`] shared by every host built from its
/// [`handle`](SharedExecutable::handle)s: one child process, started lazily
/// as the extension alone would be, and kept for the life of the last
/// handle and clone.
///
/// - **Manifest.** The first handle's host reads the manifest — from the
///   cache, or by starting the child — and it is kept: a later host is
///   built without starting the child or waiting on it.
/// - **One call at a time.** A lock per process serialises the calls,
///   events, renders and views sent to it. A request that involves no
///   handle never takes the lock. Two requests that call two shared
///   executables, each through the other, can deadlock: a wait has no
///   deadline yet.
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
    /// The manifest, read once.
    manifest: OnceLock<Result<Manifest, ExtensionError>>,
    /// The extension, and with it the child process.
    process: Mutex<ExecutableExtension>,
}

impl SharedExecutable {
    /// Shares `extension`.
    #[must_use]
    pub fn new(extension: ExecutableExtension) -> SharedExecutable {
        SharedExecutable {
            inner: Arc::new(Inner {
                manifest: OnceLock::new(),
                process: Mutex::new(extension),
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
        })
    }

    /// The running child's process ID, when it has been started and is
    /// running. Waits for a call in progress.
    #[must_use]
    pub fn pid(&self) -> Option<u32> {
        self.inner.lock().pid()
    }
}

impl Inner {
    /// The extension, locked. A lock poisoned by a panicking holder is
    /// taken anyway: the extension clears its child on any fault, so its
    /// state is sound.
    fn lock(&self) -> MutexGuard<'_, ExecutableExtension> {
        self.process
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// One host's view of a [`SharedExecutable`].
struct Handle {
    inner: Arc<Inner>,
    /// The fault this host's last request ended in, until taken.
    fault: Option<Fault>,
}

impl Handle {
    /// Runs `ask` on the locked extension, then keeps the fault it ended
    /// in, taken under the same lock, so no other host's request can take
    /// it.
    fn with<T>(&mut self, ask: impl FnOnce(&mut ExecutableExtension) -> T) -> T {
        let mut extension = self.inner.lock();
        let answer = ask(&mut extension);
        self.fault = extension.take_fault();
        answer
    }
}

impl Extension for Handle {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        self.inner
            .manifest
            .get_or_init(|| self.inner.lock().manifest())
            .clone()
    }

    fn call(
        &mut self,
        op: &str,
        input: Value,
        host: &mut dyn Host,
    ) -> Result<Value, ExtensionError> {
        self.with(|extension| extension.call(op, input, host))
    }

    fn event(&mut self, event: &Event, host: &mut dyn Host) -> Result<Verdict, ExtensionError> {
        self.with(|extension| extension.event(event, host))
    }

    fn render(&mut self, request: &RenderRequest<'_>) -> Result<String, ExtensionError> {
        self.with(|extension| extension.render(request))
    }

    fn view(&mut self, request: &ViewRequest<'_>) -> Result<View, ExtensionError> {
        self.with(|extension| extension.view(request))
    }

    fn take_fault(&mut self) -> Option<Fault> {
        self.fault.take()
    }
}
