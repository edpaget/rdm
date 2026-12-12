use std::path::PathBuf;

use anyhow::{Context, Result, bail};

use rdm_core::config::{Config, GlobalConfig};

use crate::ConfigCommand;
use crate::commands::make_store;
use crate::paths;

pub fn run(
    command: ConfigCommand,
    cli_root: &Option<PathBuf>,
    global_config: &rdm_core::config::GlobalConfig,
) -> Result<()> {
    match command {
        ConfigCommand::Get { key, raw, project } => {
            // The repo config is loaded only when a layer needs it, so a key
            // an environment override decides never reads `rdm.toml`.
            let resolved = rdm_core::config::resolve_key(
                &key,
                project.as_deref(),
                || load_repo_config_or_default(cli_root, global_config),
                global_config,
                |k| std::env::var(k).ok(),
            )?;

            match resolved {
                // `--raw` prints the value ALONE: no source annotation, and
                // nothing at all when the key is unset. A consumer that pipes
                // the output into another command (the dispatch verify gate
                // resolves `dispatch.verify` this way) gets a value it can run
                // verbatim instead of one it has to parse.
                Some(resolved) if raw => println!("{}", resolved.value),
                Some(resolved) => println!("{}  (source: {})", resolved.value, resolved.source),
                None if raw => {}
                None => println!("(not set)"),
            }
        }
        ConfigCommand::Set {
            key,
            value,
            global,
            project,
        } => {
            if global {
                rdm_core::config::validate_key(&key)?;
                if paths::is_repo_only(&key) {
                    bail!("'{key}' can only be set in repo config — omit --global");
                }
                let mut config = global_config.clone();
                paths::set_global_config_field(&mut config, &key, &value)?;
                paths::save_global_config(&config)?;
                println!("Set {key} = {value} in global config");
            } else {
                // Refuse an unknown or misplaced key before resolving the
                // plan repo at all.
                rdm_core::config::check_settable(&key, project.as_deref())?;
                let root = paths::resolve_root(cli_root.clone(), global_config)?;
                let root = paths::expand_root(root)?;
                let mut config = paths::load_repo_config(&root);
                rdm_core::config::set_key(&mut config, &key, &value, project.as_deref())?;
                let mut store = make_store(&root)?;
                rdm_core::io::save_config(&mut store, &config)
                    .context("failed to write repo config")?;
                match project {
                    Some(project) => {
                        println!("Set {key} = {value} in project config for '{project}'");
                    }
                    None => println!("Set {key} = {value} in repo config"),
                }
            }
        }
        ConfigCommand::List { project } => {
            let repo_config = load_repo_config_or_default(cli_root, global_config);
            let resolved = rdm_core::config::resolve_keys(
                project.as_deref(),
                &repo_config,
                global_config,
                |k| std::env::var(k).ok(),
            );
            let max_key_len = resolved.iter().map(|(k, _)| k.len()).max().unwrap_or(0);

            for (key, resolved) in resolved {
                match resolved {
                    Ok(Some(resolved)) => println!(
                        "{key:<max_key_len$}  {}  (source: {})",
                        resolved.value, resolved.source
                    ),
                    Ok(None) => println!("{key:<max_key_len$}  (not set)"),
                    // One key's bad environment override (e.g. an invalid
                    // `RDM_REVIEWED_GATE`) is reported on that key's row
                    // rather than hiding every other key's value.
                    Err(e) => println!("{key:<max_key_len$}  (error: {e})"),
                }
            }
        }
    }
    Ok(())
}

/// Loads the repo config, falling back to the default when no root resolves.
fn load_repo_config_or_default(cli_root: &Option<PathBuf>, global: &GlobalConfig) -> Config {
    match paths::resolve_root(cli_root.clone(), global) {
        Ok(root) => paths::load_repo_config(&root),
        Err(_) => Config::default(),
    }
}
