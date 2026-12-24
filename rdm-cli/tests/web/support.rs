//! What the web suites serve requests with: the built-in extensions, as
//! `rdm serve` hands them over, and the server's sessions over them.

use std::path::Path;
use std::sync::LazyLock;

use rdm_host::{Extension, ExtensionError, ExtensionHost};
use rdm_kernel::kind::KindRegistry;
use rdm_server::access::AccessPolicy;
use rdm_server::host::{RequestCall, ServerHost, Session};
use rdm_server::state::AppState;
use serde_json::Value;

/// The built-in extensions, in the order `rdm serve` registers them:
/// what every page reads through.
pub fn host() -> ServerHost {
    static HOST: LazyLock<ServerHost> = LazyLock::new(|| host_with(Vec::new));
    HOST.clone()
}

/// [`host`]'s extensions, then the ones `extra` makes for each request.
pub fn host_with(
    extra: impl Fn() -> Vec<Box<dyn Extension>> + Send + Sync + 'static,
) -> ServerHost {
    let host = ServerHost::new(move || {
        let builder = ExtensionHost::builder(rdm_core::vocabulary::base_registry());
        #[cfg(feature = "git")]
        let builder = builder.repo_operations();
        let builder = builder
            .extension(Box::new(rdm_ext_roadmaps::RoadmapsExtension::new()))
            .extension(Box::new(rdm_ext_tasks::TasksExtension::new()))
            .extension(Box::new(rdm_ext_projects::ProjectsExtension::new()))
            .extension(Box::new(rdm_ext_models::ModelsExtension::new()))
            .extension(Box::new(rdm_ext_search::SearchExtension::new()))
            .extension(Box::new(rdm_ext_plans::PlansExtension::new()))
            .extension(Box::new(rdm_ext_reviews::ReviewsExtension::new()))
            .extension(Box::new(rdm_ext_runs::RunsExtension::new()))
            .extension(Box::new(rdm_ext_links::LinksExtension::new()));
        #[cfg(feature = "ext-agent-config")]
        let builder =
            builder.extension(Box::new(rdm_ext_agent_config::AgentConfigExtension::new()));
        let builder = builder.extension(Box::new(rdm_ext_gates::GatesExtension::new()));
        #[cfg(feature = "ext-worktrees")]
        let builder = builder.extension(Box::new(rdm_ext_worktrees::WorktreesExtension::new()));
        let mut builder = builder.extension(Box::new(rdm_ext_web::WebExtension::new()));
        for extension in extra() {
            builder = builder.extension(extension);
        }
        builder
    });
    host.mount_at("web", "/").layout("web.layout")
}

/// `store` joined to `host`: how a suite seeds through an extension crate's
/// function that reads other plan items over the host.
pub fn hosted<'a, S: rdm_kernel::store::VersionedStore>(
    store: &'a mut S,
    host: &'a mut ExtensionHost<'static>,
) -> rdm_extkit::items::Hosted<'a, 'static, S> {
    rdm_extkit::items::Hosted::new(store, host, rdm_host::CallContext::new(None))
}

/// The registry of the kinds [`host`] registers.
pub fn kinds() -> &'static KindRegistry {
    host().kinds()
}

/// The server's sessions over [`host`] and one plan repo, for requests on
/// project `demo`.
pub struct TestSession(AppState);

impl TestSession {
    /// Runs `f` over a session of its own, on a thread of its own, so that
    /// an async test may call it too.
    pub fn run<T: Send + 'static>(
        &self,
        f: impl FnOnce(&mut Session) -> Result<T, ExtensionError> + Send + 'static,
    ) -> Result<T, ExtensionError> {
        let access = AccessPolicy::default()
            .decide(&Default::default(), true)
            .expect("an open server refuses nobody");
        let request = RequestCall::new("demo", access);
        let run = || {
            tokio::runtime::Runtime::new()
                .unwrap()
                .block_on(self.0.session(request, f))
                .and_then(|answer| answer)
        };
        std::thread::scope(|scope| scope.spawn(run).join())
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
    }
}

/// The sessions over the plan repo at `root`.
pub fn session_at(root: &Path) -> TestSession {
    TestSession(AppState {
        host: host(),
        loopback_only: false,
        plan_root: root.to_path_buf(),
        ..Default::default()
    })
}

/// Operation `op`'s output on `input`, over the plan repo at `root`: how a
/// suite seeds what an operation writes.
pub fn call(root: &Path, op: &str, input: Value) -> Value {
    let name = op.to_string();
    session_at(root)
        .run(move |session| session.call(&name, input))
        .unwrap_or_else(|err| panic!("{op}: {}", err.message))
        .output
}
