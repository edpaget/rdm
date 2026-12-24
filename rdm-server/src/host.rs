//! The extension host the server reads and writes plan items through.
//!
//! The server names no extension of its own: its embedder hands it a
//! [`ServerHost`] — under `rdm serve`, the CLI's host, every compiled
//! built-in then the trusted executables — and the server builds one host
//! from it per request ([`ServerHost::host`]). A handler reads and writes
//! plan items only through that host's operations, each one top-level call
//! of a [`Session`] ([`AppState::session`]).
//!
//! Every read of stored documents goes through the kinds that host
//! registers ([`ServerHost::kinds`]): core's, and those the extensions on
//! it declare.

use std::sync::{Arc, Mutex, PoisonError};

use rdm_core::vocabulary::base_registry;
use rdm_host::adapter::{self, ACCESS_CONTEXT, SYNC_CONTEXT, UNCOMMITTED_CONTEXT, Uncommitted};
use rdm_host::{
    CallContext, CallOutcome, EdgeCache, ErrorClass, ExtensionError, ExtensionHost,
    ExtensionHostBuilder, HistoryIndex, HttpMounts, Ports, RepoExtension, Resolved, RouteOutcome,
    RouteRequest, RouteSpec,
};
use rdm_kernel::kind::KindRegistry;
use rdm_kernel::store::VersionedStore;
use serde_json::{Value, json};

use crate::access::{Access, lacks};
use crate::source_repo::WorkspaceOwner;
use crate::state::AppState;

/// How a server builds the host each request is served by, and the kinds
/// that host registers.
///
/// Built once, at startup. Building it builds one host, whose kinds are
/// kept for the server's life — an executable extension cannot declare a
/// kind, so they never change — and leaked, because a store reads
/// through a `&'static` registry: one small allocation per server.
///
/// Every host it builds checks each operation call, at every depth, against
/// what the server serves over HTTP: no operation that acts on the server's
/// own machine (`local`), and no `project.update` naming a source repository
/// that could be a path on it. So an extension's operation does no more for
/// an HTTP caller than the caller could ask for by name.
///
/// Every host it builds mounts the routes and assets its extensions declare:
/// at `/x/<extension>/`, or where [`mount_at`](Self::mount_at) says. The
/// server's own paths are its own, so an extension that declares one of
/// them, or one another extension has taken, is refused and listed at `/ops`.
///
/// # Examples
///
/// ```
/// use rdm_host::{Extension, ExtensionError, ExtensionHost, Host, Manifest};
/// use rdm_server::host::ServerHost;
/// use serde_json::{Value, json};
///
/// struct Hello;
///
/// impl Extension for Hello {
///     fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
///         let manifest = json!({
///             "name": "hello",
///             "version": "1.0.0",
///             "api": "^0.1.8",
///             "operations": [{
///                 "name": "hello.say",
///                 "summary": "Says hello",
///                 "input": {},
///                 "output": {},
///                 "mutates": false,
///             }],
///         });
///         Ok(serde_json::from_value(manifest).unwrap())
///     }
///
///     fn call(&mut self, _: &str, _: Value, _: &mut dyn Host) -> Result<Value, ExtensionError> {
///         Ok(json!("hello"))
///     }
/// }
///
/// let host = ServerHost::new(|| {
///     ExtensionHost::builder(rdm_core::vocabulary::base_registry()).extension(Box::new(Hello))
/// });
/// assert!(host.host().operation("hello.say").is_some());
/// ```
#[derive(Clone)]
pub struct ServerHost {
    build: Arc<dyn Fn() -> ExtensionHostBuilder<'static> + Send + Sync>,
    mounts: HttpMounts,
    layout: Option<String>,
    kinds: &'static KindRegistry,
}

/// The generic page of a document ([`crate::handlers::docs`]): where every
/// document without a contributed page is linked.
pub(crate) const DOCS_PAGE: &str = "/projects/{project}/docs/{kind}/{id}";

/// Where the server's own pages link home on `host`: `/` when an extension
/// serves it, else the operations page.
pub(crate) fn home(host: &ExtensionHost<'_>) -> &'static str {
    match host.resolve("GET", "/") {
        Resolved::Route { .. } => "/",
        _ => "/ops",
    }
}

/// The paths the server answers itself, which no extension may declare, and
/// where the extensions' own go.
fn server_mounts() -> HttpMounts {
    [
        "/healthz",
        "/ops",
        "/ops/{*rest}",
        "/projects/{project}/docs",
        "/projects/{project}/docs/{*rest}",
    ]
    .into_iter()
    .fold(HttpMounts::new("/x", DOCS_PAGE), HttpMounts::reserve)
}

impl ServerHost {
    /// The server host `build` describes: it is called once now, for the
    /// kinds, then once per request. A guard it installs
    /// ([`ExtensionHostBuilder::call_guard`]) is replaced by the server's.
    pub fn new(build: impl Fn() -> ExtensionHostBuilder<'static> + Send + Sync + 'static) -> Self {
        ServerHost {
            build: Arc::new(build),
            mounts: server_mounts(),
            layout: None,
            kinds: base_registry(),
        }
        .with_kinds()
    }

    /// Mounts extension `extension`'s routes and assets at `at` — `/` for
    /// the root — instead of `/x/<extension>`. The host is built once more,
    /// for the kinds.
    #[must_use]
    pub fn mount_at(mut self, extension: &str, at: &str) -> Self {
        self.mounts = self.mounts.mount(extension, at);
        self.with_kinds()
    }

    /// Puts the pages extensions declare with a title in the layout operation
    /// `op` answers with: it takes a [`LayoutRequest`] and gives a
    /// [`LayoutAnswer`]. Without one, or when it fails, they are in a frame of
    /// the server's own, without navigation.
    ///
    /// [`LayoutRequest`]: rdm_host::ui::LayoutRequest
    /// [`LayoutAnswer`]: rdm_host::ui::LayoutAnswer
    #[must_use]
    pub fn layout(mut self, op: &str) -> Self {
        self.layout = Some(op.to_string());
        self
    }

    /// The operation of [`layout`](Self::layout), if one was named.
    pub(crate) fn layout_op(&self) -> Option<&str> {
        self.layout.as_deref()
    }

    /// The server host with the kinds its extensions declare, which depend
    /// on the mounts: an extension refused for a route declares none.
    fn with_kinds(mut self) -> Self {
        self.kinds = Box::leak(Box::new(self.host().into_kinds()));
        self
    }

    /// The kernel alone, over the base registry: no extension, so no
    /// operation but the kernel's and no kind but core's. What
    /// [`AppState::default`] serves.
    #[must_use]
    pub fn kernel_only() -> Self {
        ServerHost {
            build: Arc::new(|| ExtensionHost::builder(base_registry())),
            mounts: server_mounts(),
            layout: None,
            kinds: base_registry(),
        }
    }

    /// A fresh host for one request.
    #[must_use]
    pub fn host(&self) -> ExtensionHost<'static> {
        (self.build)()
            .call_guard(crate::handlers::ops::serves)
            .http(self.mounts.clone())
            .build()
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

/// The detail of the 404 for an operation the host does not register:
/// what `/ops` and every route whose primary read is unregistered answer.
#[must_use]
pub fn unknown_operation(name: &str) -> String {
    format!("no operation named `{name}` is registered — `GET /ops` lists them")
}

/// The host built to tell what a request would run, before the request is let
/// in ([`crate::access`]): the handler that runs it takes this one, so what
/// was asked about is what runs.
///
/// One that nobody takes is dropped on a blocking thread, since dropping a
/// host may wait for an extension's process to end.
#[derive(Clone)]
pub struct BuiltHost(Arc<Kept>);

struct Kept(Mutex<Option<ExtensionHost<'static>>>);

impl BuiltHost {
    pub(crate) fn new(host: ExtensionHost<'static>) -> BuiltHost {
        BuiltHost(Arc::new(Kept(Mutex::new(Some(host)))))
    }

    /// The host, the first time.
    pub(crate) fn take(&self) -> Option<ExtensionHost<'static>> {
        let mut kept = self.0.0.lock().unwrap_or_else(PoisonError::into_inner);
        kept.take()
    }
}

impl Drop for Kept {
    fn drop(&mut self) {
        let kept = self.0.get_mut().unwrap_or_else(PoisonError::into_inner);
        if let Some(host) = kept.take()
            && let Ok(runtime) = tokio::runtime::Handle::try_current()
        {
            runtime.spawn_blocking(move || drop(host));
        }
    }
}

/// What one request's host calls share: what the request may do and who is
/// calling, the project whose workspace they are given, and the context
/// entries the request sets.
#[derive(Debug, Clone)]
pub struct RequestCall {
    /// The project whose source repository the calls' workspace attaches;
    /// none attaches no source.
    pub project: Option<String>,
    /// What the request may do, and who is calling.
    pub access: Access,
    /// Context entries, by key (`gate.override`).
    pub entries: Vec<(String, Value)>,
}

impl RequestCall {
    /// The calls of a request on `project` with `access`, with no entries.
    #[must_use]
    pub fn new(project: impl Into<String>, access: Access) -> Self {
        RequestCall {
            project: Some(project.into()),
            access,
            entries: Vec::new(),
        }
    }

    /// The calls with entry `key` set to `value`.
    #[must_use]
    pub fn with_entry(mut self, key: &str, value: Value) -> Self {
        self.entries.push((key.to_string(), value));
        self
    }
}

/// One request's host calls: a host and a store built for the request, the
/// context every call carries, and the workspace every call is given.
///
/// Made by [`AppState::session`], which runs the request's calls on a
/// blocking thread and applies the mutation policy once after them.
///
/// Every call is held to the request's [`Access`]: one of a request that may
/// not write stages nothing, whatever its operations declare, and is told, as
/// [`ACCESS_CONTEXT`], what the request can do.
pub struct Session {
    host: ExtensionHost<'static>,
    kinds: &'static KindRegistry,
    store: Box<dyn VersionedStore + Send + Sync>,
    context: CallContext,
    workspace: WorkspaceOwner,
    edge_cache: Arc<EdgeCache>,
    history: Option<HistoryIndex>,
    access: Access,
    /// Why the request may not write, when it may not.
    writes_refused: Option<String>,
    /// Whether requests may sync ([`AppState::sync`]).
    syncs: bool,
    /// The remote an operation that names none uses.
    default_remote: Option<String>,
    mutated: bool,
}

impl Session {
    /// A session over `state`'s host and store for `request`.
    fn new(state: &AppState, request: RequestCall) -> Session {
        Session::over(state, state.host(), request)
    }

    /// A session over `host`, one `state` built, and `state`'s store.
    pub(crate) fn over(
        state: &AppState,
        host: ExtensionHost<'static>,
        request: RequestCall,
    ) -> Session {
        let store = state.store();
        let remotes = rdm_core::config::ConfiguredRemotes::at(&state.plan_root);
        let access = request.access;
        let mut context = CallContext::new(access.actor().map(str::to_string));
        for (key, value) in request.entries {
            context = context
                .with_entry(key, value)
                .expect("the server sets only well-formed context keys");
        }
        // After the request's own entries, which cannot name it either.
        let context = context
            .with_entry(ACCESS_CONTEXT, json!(state.usable_level(&access)))
            .expect("the server sets only well-formed context keys");
        let default_remote = remotes.default.clone();
        let context = rdm_host::repo_ops::with_remotes(context, remotes.status, remotes.default);
        let workspace =
            WorkspaceOwner::for_project(&store, &state.plan_root, request.project.as_deref());
        Session {
            host,
            kinds: state.kinds(),
            store,
            context,
            workspace,
            edge_cache: state.edge_cache.clone(),
            history: state.history.clone(),
            writes_refused: state.refuses_writes(&access),
            access,
            syncs: state.sync.is_some(),
            default_remote,
            mutated: false,
        }
    }

    /// Tells the session's calls which files of the server's changeset are
    /// not committed ([`UNCOMMITTED_CONTEXT`]), as they are now. It tells
    /// them nothing when the host registers no plan-repo operations or the
    /// store keeps no plan repo: there is nothing to commit with.
    ///
    /// A changeset that cannot be read fails no call. The calls are told
    /// that, and the error, which can name files of the server's, goes to
    /// stderr as a `WARN:` line.
    pub(crate) fn note_uncommitted(&mut self) {
        if self.host.operation("repo.commit").is_none() {
            return;
        }
        let Some(repo) = self.store.plan_repo() else {
            return;
        };
        let uncommitted = match repo.changeset_status() {
            Ok(files) => Uncommitted::from(files),
            Err(err) => {
                eprintln!("WARN: the uncommitted changes could not be read: {err}");
                Uncommitted::Unreadable
            }
        };
        self.context = std::mem::take(&mut self.context)
            .with_entry(UNCOMMITTED_CONTEXT, json!(uncommitted))
            .expect("the server sets only well-formed context keys");
    }

    /// Tells the session's calls how far the plan repo is from its default
    /// remote ([`SYNC_CONTEXT`]), as of the last fetch: it reads two
    /// references, and never the network. It tells them nothing when no
    /// request may sync, the host registers no plan-repo operations or the
    /// store keeps no plan repo.
    ///
    /// What cannot be read fails no call, as in
    /// [`note_uncommitted`](Self::note_uncommitted).
    pub(crate) fn note_sync(&mut self) {
        if !self.syncs || self.host.operation("remote.fetch").is_none() {
            return;
        }
        let Some(repo) = self.store.plan_repo() else {
            return;
        };
        let sync = match self.default_remote.clone().filter(|name| !name.is_empty()) {
            None => adapter::Sync::NoDefault,
            Some(remote) => match repo.sync_status(&remote) {
                Ok(Some(status)) => adapter::Sync::Known {
                    remote,
                    branch: status.branch,
                    ahead: status.ahead,
                    behind: status.behind,
                },
                Ok(None) => adapter::Sync::Unknown { remote },
                Err(err) => {
                    eprintln!("WARN: how far the plan repo is from its remote is unknown: {err}");
                    adapter::Sync::Unreadable
                }
            },
        };
        self.context = std::mem::take(&mut self.context)
            .with_entry(SYNC_CONTEXT, json!(sync))
            .expect("the server sets only well-formed context keys");
    }

    /// Runs operation `op` on `input` as one top-level call, with the
    /// session's context and workspace.
    ///
    /// An operation of the host's own (`repo.commit`) changes the plan repo
    /// without staging anything, so its level is checked here, against the
    /// policy of [`/ops`](crate::handlers::ops); one that policy does not
    /// serve is refused whatever the request may do.
    ///
    /// The reports a call's event subscribers raise, and the slots of its
    /// page extensions failed to fill, go to stderr as `WARN:` lines.
    ///
    /// # Errors
    ///
    /// The call's failure as an [`ExtensionError`]; an operation the host
    /// does not register is [`ErrorClass::NotFound`], worded as
    /// [`unknown_operation`], and one the request may not run, or a write it
    /// may not make, is `host.call-not-served`.
    pub fn call(&mut self, op: &str, input: Value) -> Result<CallOutcome, ExtensionError> {
        let Some((extension, spec)) = self.host.operation(op) else {
            return Err(ExtensionError::new(
                "server.unknown-operation",
                unknown_operation(op),
                ErrorClass::NotFound,
            ));
        };
        if extension == RepoExtension::NAME {
            let refused = match crate::handlers::ops::host_operation_level(op, self.syncs) {
                Some(level) => (self.access.level() < level).then(|| lacks(level)),
                None => Some("it is not served over HTTP".to_string()),
            };
            if let Some(reason) = refused {
                let op = op.to_string();
                return Err(ExtensionError::from(&rdm_host::Error::CallNotServed {
                    op,
                    reason,
                }));
            }
        }
        let mutates = spec.mutates;
        let mut ports = Ports::new(&mut self.store, &self.context)
            .with_workspace(self.workspace.ports())
            .with_edge_cache(&self.edge_cache);
        ports.history = self.history.as_ref();
        ports.writes_refused = self.writes_refused.clone();
        let outcome = self
            .host
            .call(ports, op, input)
            .map_err(ExtensionError::from)?;
        for report in &outcome.reports {
            eprintln!("WARN: {op}: {report}");
        }
        for failure in &outcome.fragment_failures {
            eprintln!("WARN: {op}: {failure}");
        }
        self.mutated |= mutates;
        Ok(outcome)
    }

    /// Serves `request` with `route`, which the session's host resolved it
    /// to, as one top-level call ([`ExtensionHost::serve_route`]), with the
    /// session's context and workspace. The reports its event subscribers
    /// raise and the slots extensions failed to fill go to stderr, as
    /// [`call`](Self::call)'s do.
    ///
    /// # Errors
    ///
    /// The call's failure.
    pub(crate) fn serve_route(
        &mut self,
        route: &RouteSpec,
        request: &RouteRequest,
    ) -> Result<RouteOutcome, ExtensionError> {
        let mut ports = Ports::new(&mut self.store, &self.context)
            .with_workspace(self.workspace.ports())
            .with_edge_cache(&self.edge_cache);
        ports.history = self.history.as_ref();
        ports.writes_refused = self.writes_refused.clone();
        let outcome = self
            .host
            .serve_route(ports, route, request)
            .map_err(ExtensionError::from)?;
        for report in &outcome.reports {
            eprintln!("WARN: {}: {report}", route.op);
        }
        for failure in &outcome.fragment_failures {
            eprintln!("WARN: {}: {failure}", route.op);
        }
        Ok(outcome)
    }

    /// [`call`](Self::call)'s output, or `None` when the host does not
    /// register `op`: for a page section an extension the host lacks
    /// leaves out.
    ///
    /// # Errors
    ///
    /// The call's failure.
    pub fn optional(&mut self, op: &str, input: Value) -> Result<Option<Value>, ExtensionError> {
        if self.host.operation(op).is_none() {
            return Ok(None);
        }
        self.call(op, input).map(|outcome| Some(outcome.output))
    }

    /// The kinds of document the session's host registers.
    #[must_use]
    pub fn kinds(&self) -> &'static KindRegistry {
        self.kinds
    }

    /// The session's host.
    #[must_use]
    pub fn host(&self) -> &ExtensionHost<'static> {
        &self.host
    }

    /// Whether the plan repo has committed history to read: not when it is no
    /// git repository, has no commit yet or cannot be read.
    #[must_use]
    pub fn has_history(&self) -> bool {
        self.store.head_sha().is_ok()
    }

    /// Whether an operation that mutates succeeded in this session.
    #[must_use]
    pub fn mutated(&self) -> bool {
        self.mutated
    }
}

impl rdm_html::links::Reads for Session {
    fn optional(&mut self, op: &str, input: Value) -> Result<Option<Value>, ExtensionError> {
        Session::optional(self, op, input)
    }

    fn kinds(&self) -> &KindRegistry {
        self.kinds
    }
}

impl AppState {
    /// Runs `f`, which builds a host, reads the store or calls an extension,
    /// on a blocking thread: any of these can wait — for a child process to
    /// start, for another request's turn with it, for the disk — and must
    /// not hold up a worker another request needs.
    ///
    /// # Errors
    ///
    /// An internal [`ExtensionError`] when `f` panicked.
    pub(crate) async fn blocking<T: Send + 'static>(
        &self,
        f: impl FnOnce(&AppState) -> T + Send + 'static,
    ) -> Result<T, ExtensionError> {
        let state = self.clone();
        tokio::task::spawn_blocking(move || f(&state))
            .await
            .map_err(|err| {
                ExtensionError::new(
                    "server.call-panicked",
                    format!("the call failed: {err}"),
                    ErrorClass::Internal,
                )
            })
    }

    /// Runs `f` over `session`; then, when an operation that mutates
    /// succeeded in it, applies the mutation policy once
    /// ([`AppState::post_mutate`]).
    pub(crate) fn run<T>(&self, mut session: Session, f: impl FnOnce(&mut Session) -> T) -> T {
        let answer = f(&mut session);
        if session.mutated() {
            self.post_mutate();
        }
        answer
    }

    /// Runs `f` over a [`Session`] for `request` on a blocking thread, so a
    /// request that waits on an executable extension never holds up a
    /// worker another request needs; then, when an operation that mutates
    /// succeeded in it, applies the mutation policy once
    /// ([`AppState::post_mutate`]).
    ///
    /// # Errors
    ///
    /// An internal [`ExtensionError`] when the blocking thread panicked.
    pub async fn session<T: Send + 'static>(
        &self,
        request: RequestCall,
        f: impl FnOnce(&mut Session) -> T + Send + 'static,
    ) -> Result<T, ExtensionError> {
        self.blocking(move |state| state.run(Session::new(state, request), f))
            .await
    }
}

#[cfg(test)]
mod tests {
    use axum::body::to_bytes;
    use axum::http::Request;
    use rdm_host::adapter::AccessLevel;
    use serde_json::json;
    use tempfile::TempDir;
    use tower::ServiceExt;

    use super::*;
    use crate::access::AccessPolicy;
    #[cfg(feature = "git")]
    use crate::git_test_support::git;
    use crate::router::build_router;

    /// The access of a request with `level`, by nobody in particular.
    fn access(level: AccessLevel) -> Access {
        AccessPolicy::Open(level)
            .decide(&axum::http::HeaderMap::new(), true)
            .unwrap()
    }

    /// The access of a request to a server with the default policy.
    fn anyone() -> Access {
        access(AccessLevel::Commit)
    }

    /// A plan repo on disk holding project `demo`, and a server state over
    /// it.
    fn setup() -> (TempDir, AppState) {
        let dir = TempDir::new().unwrap();
        let mut store = rdm_store_fs::FsStore::new(dir.path());
        rdm_core::ops::init::init(&mut store).unwrap();
        rdm_core::ops::project::create_project(&mut store, "demo", "Demo").unwrap();
        rdm_kernel::store::Store::commit(&mut store).unwrap();
        let state = AppState {
            host: crate::test_ext::host(),
            loopback_only: false,
            plan_root: dir.path().to_path_buf(),
            ..Default::default()
        };
        (dir, state)
    }

    /// `POST /ops/{op}` of `input`, with `headers`; the response's status
    /// and body.
    async fn post_op(
        state: &AppState,
        op: &str,
        input: Value,
        headers: &[(&str, &str)],
    ) -> (u16, Value) {
        let mut request =
            Request::post(format!("/ops/{op}")).header("content-type", "application/json");
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let response = build_router(state.clone())
            .oneshot(
                request
                    .body(axum::body::Body::from(input.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = response.status().as_u16();
        let body = to_bytes(response.into_body(), 1 << 20).await.unwrap();
        (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
    }

    #[tokio::test]
    async fn the_actor_header_is_the_calls_actor() {
        let (_dir, state) = setup();
        let (status, started) =
            post_op(&state, "note.sign", json!({}), &[("x-rdm-actor", "  ed  ")]).await;
        assert_eq!(status, 200, "{started}");
        assert_eq!(started["output"]["author"], "ed", "{started}");

        // No header (or a blank one) is no actor.
        let (status, refused) =
            post_op(&state, "note.sign", json!({}), &[("x-rdm-actor", " ")]).await;
        assert_eq!(status, 400, "{refused}");
    }

    #[test]
    fn a_session_runs_calls_on_one_store_and_reports_whether_it_mutated() {
        let (_dir, state) = setup();
        let mut session = Session::new(&state, RequestCall::new("demo", anyone()));
        session
            .call("note.list", json!({ "project": "demo" }))
            .unwrap();
        assert!(!session.mutated(), "a read mutates nothing");
        assert!(!session.has_history(), "the plan repo is a bare directory");
        let err = session
            .call("nothing.here", json!({}))
            .expect_err("an unregistered operation is refused");
        assert_eq!(err.class, ErrorClass::NotFound);
        assert_eq!(err.message, unknown_operation("nothing.here"));
        assert_eq!(
            session.optional("nothing.here", json!({})).unwrap(),
            None,
            "an optional read of an unregistered operation is none"
        );
        session
            .call(
                "note.create",
                json!({ "project": "demo", "slug": "t", "title": "T" }),
            )
            .unwrap();
        assert!(session.mutated());
        let shown = session
            .call("note.show", json!({ "project": "demo", "slug": "t" }))
            .unwrap()
            .output;
        assert_eq!(shown["title"], "T", "{shown}");
    }

    /// The host's own operations change the plan repo without staging a write,
    /// so a session holds them to their level itself.
    #[cfg(feature = "git")]
    #[test]
    fn a_session_runs_a_plan_repo_operation_at_its_level_only() {
        let (dir, state) = autocommitting();
        let staged = dir.path().join("projects/demo/notes/a.md");
        std::fs::create_dir_all(staged.parent().unwrap()).unwrap();
        let mut store = state.store();
        rdm_kernel::store::Store::write(
            &mut store,
            &rdm_kernel::store::RelPath::new("projects/demo/notes/a.md").unwrap(),
            "---\ntitle: A\nstatus: open\n---\n".to_string(),
        )
        .unwrap();
        rdm_kernel::store::Store::commit(&mut store).unwrap();
        let before = commits(&dir);

        for level in [AccessLevel::Read, AccessLevel::Write] {
            let mut session = Session::new(&state, RequestCall::new("demo", access(level)));
            session.call("repo.status", json!({})).unwrap();
            for (op, input) in [
                ("repo.commit", json!({})),
                ("repo.discard", json!({ "force": true })),
            ] {
                let err = session.call(op, input).unwrap_err();
                assert_eq!(err.code, "host.call-not-served", "{op} at {level}");
                assert!(err.message.contains("`commit` level"), "{err}");
            }
        }
        assert_eq!(commits(&dir), before, "nothing was committed");
        assert!(staged.exists(), "nothing was discarded");

        // What the server serves nobody is refused at every level.
        let mut session = Session::new(&state, RequestCall::new("demo", access(AccessLevel::Sync)));
        for (op, input) in [
            ("repo.resolve", json!({ "file": "x" })),
            ("remote.list", json!({})),
            ("session.gc", json!({})),
        ] {
            let err = session.call(op, input).unwrap_err();
            assert_eq!(err.code, "host.call-not-served", "{op}");
        }
        session.call("repo.commit", json!({})).unwrap();
        assert_eq!(commits(&dir), before + 1);
    }

    #[test]
    fn a_session_s_calls_are_told_what_the_request_can_do() {
        let (_dir, state) = setup();
        for level in AccessLevel::ALL {
            // The request's own entries do not decide it.
            let request =
                RequestCall::new("demo", access(level)).with_entry(ACCESS_CONTEXT, json!("sync"));
            let session = Session::new(&state, request);
            // This server lets no request sync.
            let usable = level.min(AccessLevel::Commit);
            assert_eq!(rdm_host::adapter::access(&session.context), Some(usable));
        }
    }

    /// A git plan repo holding project `demo`, committed, and a server state
    /// over it that autocommits its changeset.
    #[cfg(feature = "git")]
    fn autocommitting() -> (TempDir, AppState) {
        use rdm_kernel::store::Store;
        use rdm_store_git::GitStore;

        let dir = TempDir::new().unwrap();
        let mut store = GitStore::init(dir.path()).unwrap();
        rdm_core::ops::init::init(&mut store).unwrap();
        rdm_core::ops::project::create_project(&mut store, "demo", "Demo").unwrap();
        Store::commit(&mut store).unwrap();
        store.commit_whole_tree("seed").unwrap();
        let state = AppState {
            host: crate::test_ext::host(),
            loopback_only: false,
            plan_root: dir.path().to_path_buf(),
            mutation_policy: crate::state::MutationPolicy::Autocommit,
            ..Default::default()
        }
        .with_store_factory(std::sync::Arc::new(
            |root: &std::path::Path,
             changeset: Option<&rdm_kernel::session::SessionId>,
             kinds: &'static KindRegistry| {
                let store = GitStore::new(root).unwrap().with_kinds(kinds);
                Box::new(match changeset {
                    Some(id) => store.with_session_id(id.clone()),
                    None => store,
                }) as Box<dyn VersionedStore + Send + Sync>
            },
        ))
        .with_resolved_changeset(Some("session-test".to_string()));
        (dir, state)
    }

    /// How many commits the plan repo at `dir` has.
    #[cfg(feature = "git")]
    fn commits(dir: &TempDir) -> usize {
        let out = git(dir.path(), &["rev-list", "--count", "HEAD"]);
        String::from_utf8_lossy(&out.stdout).trim().parse().unwrap()
    }

    #[cfg(feature = "git")]
    #[tokio::test]
    async fn a_session_posts_mutate_once_after_a_successful_mutation() {
        let (dir, state) = autocommitting();
        let before = commits(&dir);

        state
            .session(RequestCall::new("demo", anyone()), |session| {
                session.call("note.list", json!({ "project": "demo" }))
            })
            .await
            .unwrap()
            .unwrap();
        assert_eq!(commits(&dir), before, "a read lands nothing");

        state
            .session(RequestCall::new("demo", anyone()), |session| {
                session.call(
                    "note.create",
                    json!({ "project": "demo", "slug": "", "title": "T" }),
                )
            })
            .await
            .unwrap()
            .expect_err("a refused write is a failure");
        assert_eq!(commits(&dir), before, "a failed write lands nothing");

        state
            .session(RequestCall::new("demo", anyone()), |session| {
                for slug in ["a", "b"] {
                    session.call(
                        "note.create",
                        json!({ "project": "demo", "slug": slug, "title": slug }),
                    )?;
                }
                Ok::<_, ExtensionError>(())
            })
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            commits(&dir),
            before + 1,
            "two writes in one session land as one commit"
        );
        let out = git(dir.path(), &["show", "--name-only", "--format=", "HEAD"]);
        let files = String::from_utf8_lossy(&out.stdout);
        assert!(files.contains("notes/a.md"), "{files}");
        assert!(files.contains("notes/b.md"), "{files}");
    }
}
