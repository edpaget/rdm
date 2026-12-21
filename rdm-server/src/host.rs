//! The extension host the server reads and writes plan items through.
//!
//! The server names no extension of its own: its embedder hands it a
//! [`ServerHost`] — under `rdm serve`, the CLI's host, every compiled
//! built-in then the trusted executables — and the server builds one host
//! from it per request ([`ServerHost::host`]). A handler never reads a
//! task, roadmap or phase it does not own through `rdm_core`: it hands the
//! function it calls the request's store joined to that host ([`hosted`]).
//!
//! Every read of stored documents goes through the kinds that host
//! registers ([`ServerHost::kinds`]): core's, and those the extensions on
//! it declare.

use std::sync::Arc;

use rdm_core::vocabulary::base_registry;
use rdm_extkit::items::Hosted;
use rdm_host::{CallContext, CallOutcome, ErrorClass, ExtensionError, ExtensionHost, Ports};
use rdm_kernel::kind::KindRegistry;
use rdm_kernel::store::VersionedStore;
use serde_json::Value;

use crate::state::AppState;

/// How a server builds the host each request is served by, and the kinds
/// that host registers.
///
/// Built once, at startup. Building it builds one host, whose kinds are
/// kept for the server's life — an executable extension cannot declare a
/// kind, so they never change — and leaked, because a store reads
/// through a `&'static` registry: one small allocation per server.
///
/// # Examples
///
/// ```
/// use rdm_host::ExtensionHost;
/// use rdm_server::host::ServerHost;
///
/// let host = ServerHost::new(|| {
///     ExtensionHost::builder(rdm_core::vocabulary::base_registry())
///         .extension(Box::new(rdm_ext_tasks::TasksExtension::new()))
///         .build()
/// });
/// assert!(host.kinds().kind("task").is_some());
/// assert!(host.host().operation("task.create").is_some());
/// ```
#[derive(Clone)]
pub struct ServerHost {
    build: Arc<dyn Fn() -> ExtensionHost<'static> + Send + Sync>,
    kinds: &'static KindRegistry,
}

impl ServerHost {
    /// The server host `build` makes: it is called once now, for the
    /// kinds, then once per request.
    pub fn new(build: impl Fn() -> ExtensionHost<'static> + Send + Sync + 'static) -> Self {
        let kinds: &'static KindRegistry = Box::leak(Box::new(build().into_kinds()));
        ServerHost {
            build: Arc::new(build),
            kinds,
        }
    }

    /// The kernel alone, over the base registry: no extension, so no
    /// operation but the kernel's and no kind but core's. What
    /// [`AppState::default`] serves.
    #[must_use]
    pub fn kernel_only() -> Self {
        ServerHost {
            build: Arc::new(|| ExtensionHost::builder(base_registry()).build()),
            kinds: base_registry(),
        }
    }

    /// A fresh host for one request.
    #[must_use]
    pub fn host(&self) -> ExtensionHost<'static> {
        (self.build)()
    }

    /// The kinds of document the server reads: those the host registers.
    #[must_use]
    pub fn kinds(&self) -> &'static KindRegistry {
        self.kinds
    }
}

impl std::fmt::Debug for ServerHost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ServerHost").finish_non_exhaustive()
    }
}

/// `store` joined to `host`: the store a handler writes, through which the
/// function it calls reads plan items over `host`.
pub fn hosted<'a, S: VersionedStore>(
    store: &'a mut S,
    host: &'a mut ExtensionHost<'static>,
) -> Hosted<'a, 'static, S> {
    Hosted::new(store, host, CallContext::new(None))
}

/// Runs operation `op` on `input` as one top-level call over a fresh host
/// and the request's store, on a blocking thread, so a request that waits
/// on an executable extension never holds up a worker another request
/// needs.
///
/// The call's context carries the remotes the plan repo's config names
/// (read on each call), as the CLI's does, and no actor; the call attaches
/// no workspace.
///
/// # Errors
///
/// The call's failure as an [`ExtensionError`], or an internal one when
/// the blocking thread panicked.
pub async fn call_blocking(
    state: &AppState,
    op: &str,
    input: Value,
) -> Result<CallOutcome, ExtensionError> {
    let state = state.clone();
    let op = op.to_string();
    tokio::task::spawn_blocking(move || {
        let mut store = state.store();
        let remotes = rdm_core::config::ConfiguredRemotes::at(&state.plan_root);
        let context = rdm_host::repo_ops::with_remotes(
            CallContext::new(None),
            remotes.status,
            remotes.default,
        );
        state
            .host()
            .call(Ports::new(&mut store, &context), &op, input)
            .map_err(ExtensionError::from)
    })
    .await
    .unwrap_or_else(|err| {
        Err(ExtensionError::new(
            "server.call-panicked",
            format!("the call failed: {err}"),
            ErrorClass::Internal,
        ))
    })
}
