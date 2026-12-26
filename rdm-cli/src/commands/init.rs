use std::path::Path;

use anyhow::{Context, Result, bail};
use rdm_core::config::GlobalConfig;
use rdm_core::root::GlobalConfigFile;

use crate::commands;
use crate::paths;

/// Initializes a new plan repo (or clones a remote one with `--remote`).
///
/// # Errors
///
/// Returns an error if `--default-format` is invalid, or the user's
/// configuration it goes in cannot be read; if the repo cannot be
/// created/cloned/initialized, or required config writes fail.
pub fn run(
    root: &Path,
    default_project: Option<String>,
    default_format: Option<String>,
    #[cfg(feature = "git")] remote: Option<String>,
) -> Result<()> {
    // Validate --default-format before any side effects.
    if let Some(ref fmt) = default_format {
        use rdm_core::config::VALID_FORMATS;
        if !VALID_FORMATS.contains(&fmt.as_str()) {
            bail!(
                "invalid default_format '{}' — valid values: {}",
                fmt,
                VALID_FORMATS.join(", ")
            );
        }
        // It could not be saved.
        paths::load_global_config_strict()?;
    }

    #[cfg(feature = "git")]
    if let Some(ref url) = remote {
        // Clone path: fetch remote repo into root. Opening the store FIRST is
        // load-bearing: the config write below must go through it.
        let mut store = rdm_store_git::GitStore::clone_remote(url, root, None)
            .map(|s| s.with_kinds(crate::extensions::kinds()))
            .context("failed to clone remote plan repo")?;

        // Validate and load config: must be a valid rdm plan repo (has rdm.toml).
        let mut config = rdm_core::io::load_config(&store)
            .context("not a valid rdm plan repo — cloned repository has no rdm.toml")?;
        config.remote = Some(rdm_core::config::RemoteConfig {
            default: Some("origin".to_string()),
        });

        // Write `rdm.toml` THROUGH the store so the write is journaled. A raw
        // `fs::write` here would belong to no changeset, and the scoped commit
        // below would then be a silent no-op — the config change would sit on
        // disk, uncommitted, forever.
        rdm_core::io::save_config(&mut store, &config).context("failed to update repo config")?;
        store
            .commit_changeset(Some("rdm: configure remote.default = origin"), &[])
            .context("failed to commit remote config")?;

        let has_global = save_global(default_format.as_deref())?;

        // Print banner and summary.
        let b = "\x1b[38;2;74;144;217m";
        let r = "\x1b[0m";
        println!(
            "\n\
             {b}██████▄    ██████▄    ██▄    ▄██{r}\n\
             \n\
             {b}██   ██    ██   ██    ████  ████{r}\n\
             \n\
             {b}██████▀    ██    ██   ██ ████ ██{r}\n\
             \n\
             {b}██▀▀█      ██    ██   ██  ██  ██{r}\n\
             \n\
             {b}██  ▀█     ██   ██    ██      ██{r}\n\
             \n\
             {b}██   █▄    ██████▀    ██      ██{r}\n"
        );
        println!("Cloned plan repo from {url}");
        println!("  location: {}", root.display());
        println!("  repo config: {}/rdm.toml", root.display());
        if has_global && let Some(gp) = paths::global_config_path() {
            println!("  global config: {}", gp.display());
        }
        println!("  default remote: origin");
        if let Some(ref fmt) = default_format {
            println!("  default format: {fmt}");
        }
        println!();
        println!("Next steps:");
        println!("  rdm roadmap list   # see available roadmaps");
        println!("  rdm task list      # see open tasks");
        println!("  rdm pull           # fetch latest changes");

        return Ok(());
    }

    // Create root directory recursively.
    std::fs::create_dir_all(root)
        .with_context(|| format!("failed to create {}", root.display()))?;

    // Build repo config from flags.
    let init_config = rdm_core::config::Config {
        default_project: default_project.clone(),
        ..Default::default()
    };

    let mut store = commands::make_init_store(root)?;
    rdm_core::ops::init::init_with_config(&mut store, init_config)
        .context("failed to initialize plan repo")?;

    // Create project directory if --default-project was given.
    if let Some(ref proj) = default_project {
        rdm_core::ops::mutate(&mut store, |s| {
            rdm_core::ops::project::create_project(s, proj, proj)
        })
        .with_context(|| format!("failed to create project '{proj}'"))?;
    }

    let has_global = save_global(default_format.as_deref())?;

    // Print banner and summary.
    let b = "\x1b[38;2;74;144;217m";
    let r = "\x1b[0m";
    println!(
        "\n\
         {b}██████▄    ██████▄    ██▄    ▄██{r}\n\
         \n\
         {b}██   ██    ██   ██    ████  ████{r}\n\
         \n\
         {b}██████▀    ██    ██   ██ ████ ██{r}\n\
         \n\
         {b}██▀▀█      ██    ██   ██  ██  ██{r}\n\
         \n\
         {b}██  ▀█     ██   ██    ██      ██{r}\n\
         \n\
         {b}██   █▄    ██████▀    ██      ██{r}\n"
    );
    println!("Initialized plan repo at {}", root.display());
    println!("  repo config: {}/rdm.toml", root.display());
    if has_global && let Some(gp) = paths::global_config_path() {
        println!("  global config: {}", gp.display());
    }
    if let Some(ref proj) = default_project {
        println!("  default project: {proj}");
    }
    if let Some(ref fmt) = default_format {
        println!("  default format: {fmt}");
    }
    println!();
    println!("Next steps:");
    if default_project.is_none() {
        println!("  rdm project create <name>  # create a project");
    }
    println!("  rdm roadmap create <slug>  # create a roadmap");
    println!("  rdm task create <slug>     # create a task");
    Ok(())
}

/// Saves `default_format` in the user's configuration when given, and else
/// creates that configuration when there is none. Returns whether there is a
/// usable one afterwards, which does not mean that it was written.
///
/// # Errors
///
/// Returns an error if a given format could not be saved. Without one,
/// nothing that goes wrong here is an error.
fn save_global(default_format: Option<&str>) -> Result<bool> {
    if let Some(format) = default_format {
        return paths::load_global_config_strict()
            .and_then(|mut global| {
                global.default_format = Some(format.to_string());
                paths::save_global_config(&global)
            })
            .map(|()| true)
            .context("failed to save global config");
    }
    // docs/specs/plan-data/configuration.md#reading-and-setting: a file that
    // exists is left as it is. Only a missing one is written, because writing
    // back what was read drops comments and unknown keys, and all of a file
    // that cannot be read.
    Ok(match rdm_core::root::read_global_config() {
        GlobalConfigFile::Loaded(_) => true,
        GlobalConfigFile::Missing => paths::save_global_config(&GlobalConfig::default()).is_ok(),
        GlobalConfigFile::Unreadable { .. } | GlobalConfigFile::Invalid { .. } => false,
    })
}
