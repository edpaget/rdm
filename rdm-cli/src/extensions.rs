//! The binary's extension host: the built-in extensions compiled in by
//! cargo feature, registered on the base registry, then the executable
//! extensions the user's global config trusts.
//!
//! An executable extension is registered only from a trust entry,
//! `[extensions.trusted.<name>] path = "<absolute path>"` in the global
//! config (written by `rdm ext trust`), under the name it is trusted as —
//! never because a plan repo names it or it is on `PATH`. It runs with the
//! user's authority. Built-ins are registered first, so one always wins a
//! clash of names.
//!
//! A plan repo may require extensions (`[extensions.required]` in its
//! `rdm.toml`, plus `gates` whenever it enables `gates.reviewed`);
//! [`ensure_requirements`] refuses every command on it but `rdm ext` while
//! one is unmet.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::LazyLock;

use rdm_core::config::GlobalConfig;
#[cfg(feature = "server")]
use rdm_core::config::QuickFilter;
#[cfg(feature = "server")]
use rdm_host::SharedExecutable;
use rdm_host::{
    ExecutableExtension, Extension, ExtensionHost, ExtensionHostBuilder, Manifest, ManifestCache,
    RefusalReason, Unmet, UnmetRequirement,
};
use rdm_kernel::kind::KindRegistry;

/// A builder over `rdm_core::vocabulary::base_registry()` with every built-in
/// extension this build compiled in: the `kernel` extension always, then,
/// in this order, `roadmaps` under
/// `ext-roadmaps`, `tasks` under the `ext-tasks` feature, `projects` under
/// `ext-projects`, `models` under `ext-models`, `search` under `ext-search`,
/// `plans` under `ext-plans`, `reviews` under `ext-reviews`, `runs` under
/// `ext-runs`, `links` under `ext-links`, `agent-config` under
/// `ext-agent-config`, `gates` under `ext-gates`, `worktrees` under
/// `ext-worktrees`, `web` under `ext-web`, `guidance` under `ext-guidance`,
/// `citations` under `ext-citations` and `agents` under `ext-agents`.
/// The kind registry lists the kinds in the order the extensions declaring
/// them are registered: `roadmap`, `phase`, `task`, `plan`, `review`, `run`.
fn builtins() -> ExtensionHostBuilder<'static> {
    let builder = builtins_but_web();
    #[cfg(feature = "ext-web")]
    let builder = builder.extension(Box::new(rdm_ext_web::WebExtension::new()));
    builder
}

/// [`builtins`] without `web`, which the server's host configures.
fn builtins_but_web() -> ExtensionHostBuilder<'static> {
    let builder = ExtensionHost::builder(rdm_core::vocabulary::base_registry());
    // The host's own plan-repo operations, over a git plan repo.
    #[cfg(feature = "git")]
    let builder = builder.repo_operations();
    #[cfg(feature = "ext-roadmaps")]
    let builder = builder.extension(Box::new(rdm_ext_roadmaps::RoadmapsExtension::new()));
    #[cfg(feature = "ext-tasks")]
    let builder = builder.extension(Box::new(rdm_ext_tasks::TasksExtension::new()));
    #[cfg(feature = "ext-projects")]
    let builder = builder.extension(Box::new(rdm_ext_projects::ProjectsExtension::new()));
    #[cfg(feature = "ext-models")]
    let builder = builder.extension(Box::new(rdm_ext_models::ModelsExtension::new()));
    #[cfg(feature = "ext-search")]
    let builder = builder.extension(Box::new(rdm_ext_search::SearchExtension::new()));
    #[cfg(feature = "ext-plans")]
    let builder = builder.extension(Box::new(rdm_ext_plans::PlansExtension::new()));
    #[cfg(feature = "ext-reviews")]
    let builder = builder.extension(Box::new(rdm_ext_reviews::ReviewsExtension::new()));
    #[cfg(feature = "ext-runs")]
    let builder = builder.extension(Box::new(rdm_ext_runs::RunsExtension::new()));
    #[cfg(feature = "ext-links")]
    let builder = builder.extension(Box::new(rdm_ext_links::LinksExtension::new()));
    #[cfg(feature = "ext-agent-config")]
    let builder = builder.extension(Box::new(rdm_ext_agent_config::AgentConfigExtension::new()));
    #[cfg(feature = "ext-gates")]
    let builder = builder.extension(Box::new(rdm_ext_gates::GatesExtension::new()));
    #[cfg(feature = "ext-worktrees")]
    let builder = builder.extension(Box::new(rdm_ext_worktrees::WorktreesExtension::new()));
    #[cfg(feature = "ext-guidance")]
    let builder = builder.extension(Box::new(rdm_ext_guidance::GuidanceExtension));
    #[cfg(feature = "ext-citations")]
    let builder = builder.extension(Box::new(rdm_ext_citations::CitationsExtension::new()));
    #[cfg(feature = "ext-agents")]
    let builder = builder.extension(Box::new(rdm_ext_agents::AgentsExtension::new()));
    builder
}

/// The kinds of document this build reads: those its built-in extensions
/// declare, over the base registry
/// (`rdm_core::vocabulary::base_registry()`, which declares none), as the
/// host of [`builtins`] assembles them.
///
/// The registry every command opens its store with and reads documents
/// against. An executable extension cannot declare a kind, so it is the
/// registry of [`host`] too, without reading the global config.
///
/// [`builtins`] must never call it: it is built from them, once.
pub(crate) fn kinds() -> &'static KindRegistry {
    static KINDS: LazyLock<KindRegistry> = LazyLock::new(|| builtins().build().into_kinds());
    &KINDS
}

/// The executable extension at `path`, its manifest kept in `cache` when
/// given.
fn executable(path: &Path, cache: Option<&ManifestCache>) -> ExecutableExtension {
    let extension = ExecutableExtension::new(path);
    match cache {
        Some(cache) => extension.with_cache(cache.clone()),
        None => extension,
    }
}

/// `builder` with each executable extension `global` trusts, in name
/// order, under its trusted name, its manifest kept in `cache` when given.
fn with_trusted<'k>(
    mut builder: ExtensionHostBuilder<'k>,
    global: &GlobalConfig,
    cache: Option<&ManifestCache>,
) -> ExtensionHostBuilder<'k> {
    for (name, path) in global.trusted_extensions() {
        builder = builder.named_extension(name, Box::new(executable(path, cache)));
    }
    builder
}

/// The extension host: the built-ins, then the executable extensions
/// `global` trusts, their manifests cached under
/// `rdm_core::root::extension_cache_dir()` (no cache when it is `None`).
pub(crate) fn host(global: &GlobalConfig) -> ExtensionHost<'static> {
    let cache = rdm_core::root::extension_cache_dir().map(ManifestCache::new);
    with_trusted(builtins(), global, cache.as_ref()).build()
}

/// [`host`], for a first-party command whose changes a trusted executable
/// may subscribe to: one that writes, or an operation of the host's own
/// `repo` extension. `None` when `global` trusts none, so that
/// [`builtin_host`] does as well and no second host is built.
pub(crate) fn trusted_host(global: &GlobalConfig) -> Option<ExtensionHost<'static>> {
    global.trusted_extensions().next()?;
    Some(host(global))
}

/// Warns on stderr about each executable extension `global` trusts that
/// `host` refused to register, so none of its subscribers sees what the
/// command about to run writes.
pub(crate) fn warn_unregistered(host: &ExtensionHost<'_>, global: &GlobalConfig) {
    for refusal in host.refusals() {
        let name = &refusal.extension;
        if trusted_path(global, name).is_some() {
            eprintln!(
                "warning: trusted extension `{name}` does not see this write: {}",
                refusal.reason
            );
        }
    }
}

/// The host of this build's built-in extensions alone, with no executable
/// extension: building it starts nothing. Every command line is parsed
/// against the first-party commands its operations generate. They run on it
/// too, but for one that writes, which runs on [`trusted_host`], and one that
/// only shows documents' contributed fields, which runs on [`fields_host`].
pub(crate) fn builtin_host() -> ExtensionHost<'static> {
    builtins().build()
}

/// [`builtin_host`] with the frontmatter fields the executable extensions
/// `global` trusts contribute, and nothing else of theirs: what a read-only
/// first-party command that shows a document's contributed fields runs on
/// (one that writes runs on [`trusted_host`]). `None` when they contribute
/// none, so that [`builtin_host`] does as well and no second host is built.
///
/// None of their operations or subscriptions is registered, so the command
/// runs as it does without them, but each is judged on its whole manifest
/// ([`ExtensionHostBuilder::fields_of`]): one [`host`] refuses contributes
/// nothing here either. An executable starts only when the manifest cache
/// does not hold its manifest.
pub(crate) fn fields_host(global: &GlobalConfig) -> Option<ExtensionHost<'static>> {
    let cache = rdm_core::root::extension_cache_dir().map(ManifestCache::new);
    let builtin = builtin_names();
    // One trusted under a built-in's name is refused, never started; one
    // whose manifest cannot be read contributes nothing.
    let manifests: Vec<(&str, Manifest)> = global
        .trusted_extensions()
        .filter(|(name, _)| !builtin.contains(name))
        .filter_map(|(name, path)| {
            let manifest = executable(path, cache.as_ref()).manifest().ok()?;
            Some((name, manifest))
        })
        .collect();
    if manifests
        .iter()
        .all(|(_, manifest)| manifest.fields.is_empty())
    {
        return None;
    }
    let with_fields = manifests
        .into_iter()
        .fold(builtins(), |builder, (name, manifest)| {
            builder.fields_of(name, manifest)
        });
    Some(with_fields.build())
}

/// The host `rdm serve` hands the server: [`host`]'s extensions — the
/// built-ins, then the trusted executables, in that order — with each
/// trusted executable wrapped once in a [`SharedExecutable`], so every
/// request's host speaks to one child process per executable, started
/// lazily and restarted after a fault.
///
/// `web`, in a build that has it, is mounted at `/`, and shows
/// `quick_filters` instead of the plan repo's when given. Without it the
/// server answers its generic routes and every extension's under `/x/`.
#[cfg(feature = "server")]
pub(crate) fn server_host(
    global: &GlobalConfig,
    quick_filters: Option<Vec<QuickFilter>>,
) -> rdm_server::host::ServerHost {
    let cache = rdm_core::root::extension_cache_dir().map(ManifestCache::new);
    let shared: Vec<(String, SharedExecutable)> = global
        .trusted_extensions()
        .map(|(name, path)| {
            let extension = executable(path, cache.as_ref());
            (name.to_string(), SharedExecutable::new(extension))
        })
        .collect();
    #[cfg(not(feature = "ext-web"))]
    let _ = quick_filters;
    let host = rdm_server::host::ServerHost::new(move || {
        let builder = builtins_but_web();
        #[cfg(feature = "ext-web")]
        let builder = {
            let web = rdm_ext_web::WebExtension::new();
            builder.extension(Box::new(match &quick_filters {
                Some(quick_filters) => web.with_quick_filters(quick_filters.clone()),
                None => web,
            }))
        };
        let mut builder = builder;
        for (name, extension) in &shared {
            builder = builder.named_extension(name.clone(), extension.handle());
        }
        builder
    });
    #[cfg(feature = "ext-web")]
    let host = host
        .mount_at(rdm_ext_web::WebExtension::NAME, "/")
        .layout(rdm_ext_web::WebExtension::LAYOUT);
    host
}

/// [`host`] without a manifest cache, so registering it starts every
/// trusted executable: what `rdm ext doctor` checks.
pub(crate) fn doctor_host(global: &GlobalConfig) -> ExtensionHost<'static> {
    with_trusted(builtins(), global, None).build()
}

/// The names of the extensions this build compiles in — `kernel`, the
/// host's own `repo` in a `git` build, and each built-in its cargo features
/// enable — without building a host: their
/// operations are the derived CLI's to expose, never generated commands.
pub(crate) fn builtin_names() -> BTreeSet<&'static str> {
    #[allow(unused_mut)]
    let mut names = BTreeSet::from([rdm_host::KernelExtension::NAME]);
    #[cfg(feature = "git")]
    names.insert(rdm_host::RepoExtension::NAME);
    #[cfg(feature = "ext-tasks")]
    names.insert(rdm_ext_tasks::TasksExtension::NAME);
    #[cfg(feature = "ext-projects")]
    names.insert(rdm_ext_projects::ProjectsExtension::NAME);
    #[cfg(feature = "ext-models")]
    names.insert(rdm_ext_models::ModelsExtension::NAME);
    #[cfg(feature = "ext-search")]
    names.insert(rdm_ext_search::SearchExtension::NAME);
    #[cfg(feature = "ext-plans")]
    names.insert(rdm_ext_plans::PlansExtension::NAME);
    #[cfg(feature = "ext-runs")]
    names.insert(rdm_ext_runs::RunsExtension::NAME);
    #[cfg(feature = "ext-links")]
    names.insert(rdm_ext_links::LinksExtension::NAME);
    #[cfg(feature = "ext-roadmaps")]
    names.insert(rdm_ext_roadmaps::RoadmapsExtension::NAME);
    #[cfg(feature = "ext-reviews")]
    names.insert(rdm_ext_reviews::ReviewsExtension::NAME);
    #[cfg(feature = "ext-agent-config")]
    names.insert(rdm_ext_agent_config::AgentConfigExtension::NAME);
    #[cfg(feature = "ext-gates")]
    names.insert(rdm_ext_gates::GatesExtension::NAME);
    #[cfg(feature = "ext-worktrees")]
    names.insert(rdm_ext_worktrees::WorktreesExtension::NAME);
    #[cfg(feature = "ext-web")]
    names.insert(rdm_ext_web::WebExtension::NAME);
    #[cfg(feature = "ext-guidance")]
    names.insert(rdm_ext_guidance::GuidanceExtension::NAME);
    #[cfg(feature = "ext-citations")]
    names.insert(rdm_ext_citations::CitationsExtension::NAME);
    #[cfg(feature = "ext-agents")]
    names.insert(rdm_ext_agents::AgentsExtension::NAME);
    names
}

/// Whether `name` is an extension this build compiles in — `kernel` or a
/// built-in — so a trusted executable of the name is never started.
pub(crate) fn is_builtin(name: &str) -> bool {
    builtins()
        .build()
        .extensions()
        .iter()
        .any(|manifest| manifest.name == name)
}

/// Whether the extension `host` gave `unmet`'s name is a built-in: one was
/// given (registered or refused), and either nothing is trusted as it or
/// the trusted executable was refused as `DuplicateExtension` — the
/// built-ins are given first, so only a built-in takes a trusted name.
fn builtin_holds(unmet: &UnmetRequirement, trusted: bool, host: &ExtensionHost<'_>) -> bool {
    match unmet.reason {
        Unmet::Absent => false,
        Unmet::OutOfRange { .. } | Unmet::Refused(_) => {
            !trusted
                || host.refusals().iter().any(|refusal| {
                    refusal.extension == unmet.name
                        && refusal.reason == RefusalReason::DuplicateExtension
                })
        }
    }
}

/// The path `global` trusts as `name`, if any.
fn trusted_path(global: &GlobalConfig, name: &str) -> Option<String> {
    global
        .trusted_extensions()
        .find(|(trusted, _)| *trusted == name)
        .map(|(_, path)| path.display().to_string())
}

/// Why `unmet` is unmet in `host`, for a person: whether it is trusted on
/// this machine, and where — or, when a built-in holds its name, that the
/// built-in is the cause, whatever is trusted as it.
pub(crate) fn describe_unmet(
    unmet: &UnmetRequirement,
    global: &GlobalConfig,
    host: &ExtensionHost<'_>,
) -> String {
    let trusted = trusted_path(global, &unmet.name);
    let builtin = builtin_holds(unmet, trusted.is_some(), host);
    let why = match (&unmet.reason, trusted) {
        (Unmet::Absent, _) => "not trusted on this machine".to_string(),
        (Unmet::OutOfRange { found }, Some(path)) if !builtin => {
            format!("trusted at {path}, but it is version {found}")
        }
        (Unmet::Refused(reason), Some(path)) if !builtin => {
            format!("trusted at {path}, but it was not registered: {reason}")
        }
        (Unmet::OutOfRange { found }, _) => format!(
            "the built-in is version {found}, and a built-in wins over a trusted executable — \
             use an rdm whose built-in `{}` is in range",
            unmet.name
        ),
        (Unmet::Refused(reason), _) => format!(
            "the built-in was not registered: {reason} — a built-in wins over a trusted \
             executable, so use an rdm whose built-in `{}` registers",
            unmet.name
        ),
    };
    format!("{} {}: {why}", unmet.name, unmet.range)
}

/// The `rdm ext trust` command that could meet `unmet` in `host`, or `None`
/// when a built-in holds its name, which no trusted executable can take.
pub(crate) fn trust_hint(
    unmet: &UnmetRequirement,
    global: &GlobalConfig,
    host: &ExtensionHost<'_>,
) -> Option<String> {
    let trusted = trusted_path(global, &unmet.name).is_some();
    (!builtin_holds(unmet, trusted, host)).then(|| trust_command(&unmet.name))
}

/// Refuses a plan repo at `root` that requires an extension this machine
/// does not provide: one not trusted (nor compiled in), trusted but not
/// registered — missing at its path, failing to start, misnamed — or
/// registered at a version outside the range. The error names each such
/// extension, its range and why, and the `rdm ext trust` command for each
/// one a trusted executable could meet — none for one a built-in holds.
///
/// A repo requiring nothing costs nothing: no host is built.
///
/// # Errors
///
/// The refusal above, or the repo's malformed `[extensions]` table
/// ([`rdm_core::root::required_extensions`]) — a requirement that cannot be
/// read refuses too, rather than being skipped.
pub(crate) fn ensure_requirements(root: &Path, global: &GlobalConfig) -> anyhow::Result<()> {
    if rdm_core::root::required_extensions(root)?.is_empty() {
        return Ok(());
    }
    ensure_requirements_in(root, global, &host(global))
}

/// [`ensure_requirements`] against a host already built — a generated
/// command's — instead of one built for the check.
///
/// # Errors
///
/// As [`ensure_requirements`].
pub(crate) fn ensure_requirements_in(
    root: &Path,
    global: &GlobalConfig,
    host: &ExtensionHost<'_>,
) -> anyhow::Result<()> {
    ensure_requirements_in_with_env(root, global, host, |k| std::env::var(k).ok())
}

/// [`ensure_requirements_in`] with the environment injected: the
/// requirements the repo implies (`gates` when `gates.reviewed` is enabled)
/// are resolved under `env`, and an unmet one the repo does not declare
/// says why it is required.
///
/// # Errors
///
/// As [`ensure_requirements`].
pub(crate) fn ensure_requirements_in_with_env(
    root: &Path,
    global: &GlobalConfig,
    host: &ExtensionHost<'_>,
    env: impl Fn(&str) -> Option<String>,
) -> anyhow::Result<()> {
    let required = rdm_core::root::required_extensions_with_env(root, &env)?;
    if required.is_empty() {
        return Ok(());
    }
    let unmet = host.unmet_requirements(&required);
    if unmet.is_empty() {
        return Ok(());
    }
    let implied = rdm_core::root::implied_requirements(root, &env);
    let mut message = format!("{REFUSAL_HEADING}:");
    for unmet in &unmet {
        message.push_str(&format!("\n  {}", describe_unmet(unmet, global, host)));
        if implied.contains_key(&unmet.name) {
            message.push_str(IMPLIED_BY_GATE);
        }
    }
    let hints: Vec<String> = unmet
        .iter()
        .filter_map(|unmet| trust_hint(unmet, global, host))
        .collect();
    if !hints.is_empty() {
        message.push_str("\nTrust an executable for each:");
        for hint in &hints {
            message.push_str(&format!("\n  {hint}"));
        }
    }
    message.push_str(
        "\n`rdm ext doctor` checks the trusted extensions; `rdm ext` commands still work on \
         this repo.",
    );
    anyhow::bail!(message)
}

/// How the refusal of a repo with unmet required extensions begins.
const REFUSAL_HEADING: &str = "this plan repo requires extensions this machine does not provide";

/// Why an unmet requirement the repo does not declare is required.
const IMPLIED_BY_GATE: &str = " — required because `gates.reviewed` is enabled for this repo";

/// The command that trusts an executable as `name`.
fn trust_command(name: &str) -> String {
    format!("rdm ext trust {name} --path <executable>")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A temp plan root whose `rdm.toml` is `toml`.
    fn root_with(toml: &str) -> tempfile::TempDir {
        let dir = tempfile::TempDir::new().unwrap();
        std::fs::write(dir.path().join("rdm.toml"), toml).unwrap();
        dir
    }

    /// The kernel alone: what a build without `ext-gates` registers under
    /// the name `gates`.
    fn kernel_only() -> ExtensionHost<'static> {
        ExtensionHost::builder(rdm_core::vocabulary::base_registry()).build()
    }

    #[test]
    fn a_gates_enabled_repo_is_refused_without_the_gates_extension() {
        let global = GlobalConfig::default();
        for toml in [
            "[gates]\nreviewed = true\n",
            "[projects.x.gates]\nreviewed = true\n",
        ] {
            let root = root_with(toml);
            let err =
                ensure_requirements_in_with_env(root.path(), &global, &kernel_only(), |_| None)
                    .expect_err("a gates-enabled repo needs the gates extension")
                    .to_string();
            assert!(err.starts_with(REFUSAL_HEADING), "{toml}: {err}");
            assert!(
                err.contains("gates *"),
                "{toml}: names the requirement: {err}"
            );
            assert!(
                err.contains("`gates.reviewed`"),
                "{toml}: says why it is required: {err}"
            );
        }
    }

    #[test]
    fn a_repo_with_the_gate_off_requires_nothing() {
        let global = GlobalConfig::default();
        for toml in ["", "[gates]\nreviewed = false\n"] {
            let root = root_with(toml);
            ensure_requirements_in_with_env(root.path(), &global, &kernel_only(), |_| None)
                .unwrap_or_else(|err| panic!("{toml:?}: {err}"));
        }
    }

    #[test]
    fn the_injected_env_reaches_the_requirement_check() {
        let global = GlobalConfig::default();
        let root = root_with("[gates]\nreviewed = false\n");
        let on = |k: &str| (k == "RDM_REVIEWED_GATE").then(|| "true".to_string());
        let err = ensure_requirements_in_with_env(root.path(), &global, &kernel_only(), on)
            .expect_err("the env turns the gate on, so the extension is required")
            .to_string();
        assert!(err.contains("gates *"), "{err}");
    }

    #[cfg(feature = "ext-gates")]
    #[test]
    fn a_gates_enabled_repo_opens_with_the_builtin() {
        let global = GlobalConfig::default();
        let root = root_with("[gates]\nreviewed = true\n");
        ensure_requirements_in_with_env(root.path(), &global, &host(&global), |_| None).unwrap();
        assert!(builtin_names().contains("gates"));
    }

    #[cfg(feature = "ext-agent-config")]
    #[test]
    fn agent_config_is_a_registered_builtin() {
        let host = host(&GlobalConfig::default());
        assert!(
            host.extensions()
                .iter()
                .any(|manifest| manifest.name == "agent-config"),
            "the host does not register agent-config"
        );
        assert!(builtin_names().contains("agent-config"));
    }
}
