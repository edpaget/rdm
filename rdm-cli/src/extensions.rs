//! The binary's extension host: the built-in extensions compiled in by
//! cargo feature, registered on rdm's own kinds, then the executable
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
//! `rdm.toml`); [`ensure_requirements`] refuses every command on it but
//! `rdm ext` while one is unmet.

use std::path::Path;

use rdm_core::config::GlobalConfig;
use rdm_host::{
    ExecutableExtension, ExtensionHost, ExtensionHostBuilder, ManifestCache, Unmet,
    UnmetRequirement,
};

/// A builder over `rdm_core::builtin_kinds::builtin()` with every built-in
/// extension this build compiled in: the `kernel` extension always,
/// `reviews` under `ext-reviews`, `roadmaps` under `ext-roadmaps`, `links`
/// under `ext-links`, `runs` under `ext-runs`, `plans` under `ext-plans`,
/// `search` under `ext-search`, `tasks` under the `ext-tasks` feature and
/// `projects` under `ext-projects`.
fn builtins() -> ExtensionHostBuilder<'static> {
    let builder = ExtensionHost::builder(rdm_core::builtin_kinds::builtin());
    #[cfg(feature = "ext-tasks")]
    let builder = builder.extension(Box::new(rdm_ext_tasks::TasksExtension::new()));
    #[cfg(feature = "ext-projects")]
    let builder = builder.extension(Box::new(rdm_ext_projects::ProjectsExtension::new()));
    #[cfg(feature = "ext-search")]
    let builder = builder.extension(Box::new(rdm_ext_search::SearchExtension::new()));
    #[cfg(feature = "ext-plans")]
    let builder = builder.extension(Box::new(rdm_ext_plans::PlansExtension::new()));
    #[cfg(feature = "ext-runs")]
    let builder = builder.extension(Box::new(rdm_ext_runs::RunsExtension::new()));
    #[cfg(feature = "ext-links")]
    let builder = builder.extension(Box::new(rdm_ext_links::LinksExtension::new()));
    #[cfg(feature = "ext-roadmaps")]
    let builder = builder.extension(Box::new(rdm_ext_roadmaps::RoadmapsExtension::new()));
    #[cfg(feature = "ext-reviews")]
    let builder = builder.extension(Box::new(rdm_ext_reviews::ReviewsExtension::new()));
    builder
}

/// `builder` with each executable extension `global` trusts, in name
/// order, under its trusted name, its manifest kept in `cache` when given.
fn with_trusted<'k>(
    mut builder: ExtensionHostBuilder<'k>,
    global: &GlobalConfig,
    cache: Option<&ManifestCache>,
) -> ExtensionHostBuilder<'k> {
    for (name, path) in global.trusted_extensions() {
        let mut extension = ExecutableExtension::new(path);
        if let Some(cache) = cache {
            extension = extension.with_cache(cache.clone());
        }
        builder = builder.named_extension(name, Box::new(extension));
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

/// [`host`] without a manifest cache, so registering it starts every
/// trusted executable: what `rdm ext doctor` checks.
pub(crate) fn doctor_host(global: &GlobalConfig) -> ExtensionHost<'static> {
    with_trusted(builtins(), global, None).build()
}

/// Why `unmet` is unmet, for a person: whether it is trusted on this
/// machine, and where.
pub(crate) fn describe_unmet(unmet: &UnmetRequirement, global: &GlobalConfig) -> String {
    let trusted = global
        .trusted_extensions()
        .find(|(name, _)| *name == unmet.name)
        .map(|(_, path)| path.display().to_string());
    let why = match (&unmet.reason, trusted) {
        (Unmet::Absent, _) => "not trusted on this machine".to_string(),
        (Unmet::OutOfRange { found }, Some(path)) => {
            format!("trusted at {path}, but it is version {found}")
        }
        (Unmet::OutOfRange { found }, None) => format!(
            "the built-in is version {found}, and a built-in wins over a trusted executable — \
             use an rdm whose built-in `{}` is in range",
            unmet.name
        ),
        (Unmet::Refused(reason), Some(path)) => {
            format!("trusted at {path}, but it was not registered: {reason}")
        }
        (Unmet::Refused(reason), None) => format!("it was not registered: {reason}"),
    };
    format!("{} {}: {why}", unmet.name, unmet.range)
}

/// Refuses a plan repo at `root` that requires an extension this machine
/// does not provide: one not trusted (nor compiled in), trusted but not
/// registered — missing at its path, failing to start, misnamed — or
/// registered at a version outside the range. The error names each such
/// extension, its range and why, and the `rdm ext trust` command for each.
///
/// A repo requiring nothing costs nothing: no host is built.
///
/// # Errors
///
/// The refusal above, or the repo's malformed `[extensions]` table
/// ([`rdm_core::root::required_extensions`]) — a requirement that cannot be
/// read refuses too, rather than being skipped.
pub(crate) fn ensure_requirements(root: &Path, global: &GlobalConfig) -> anyhow::Result<()> {
    let required = rdm_core::root::required_extensions(root)?;
    if required.is_empty() {
        return Ok(());
    }
    let unmet = host(global).unmet_requirements(&required);
    if unmet.is_empty() {
        return Ok(());
    }
    let mut message = format!("{REFUSAL_HEADING}:");
    for unmet in &unmet {
        message.push_str(&format!("\n  {}", describe_unmet(unmet, global)));
    }
    message.push_str("\nTrust an executable for each:");
    for unmet in &unmet {
        message.push_str(&format!("\n  {}", trust_command(&unmet.name)));
    }
    message.push_str(
        "\n`rdm ext doctor` checks the trusted extensions; `rdm ext` commands still work on \
         this repo.",
    );
    anyhow::bail!(message)
}

/// How the refusal of a repo with unmet required extensions begins.
const REFUSAL_HEADING: &str = "this plan repo requires extensions this machine does not provide";

/// The command that trusts an executable as `name`.
pub(crate) fn trust_command(name: &str) -> String {
    format!("rdm ext trust {name} --path <executable>")
}
