//! `rdm worktree`: the worktrees extension's compositions
//! (`rdm_ext_worktrees::commands`), printed with its JSON and human output.
//! Plan items are read through the extension host's item operations.

use std::path::Path;

use anyhow::{Context, Result};
use rdm_core::config::{Config, GlobalConfig};
use rdm_ext_worktrees::json::{WorktreeJson, prune_json};
use rdm_ext_worktrees::{PlanItems, TopLevel, commands, display};
use rdm_git::worktree::{PruneOptions, RemoveOptions, WorktreeInfo};

use crate::OutputFormat;
use crate::WorktreeCommand;
use crate::paths;
use crate::table;

/// The plan items in the plan repo at `root`, read through the host's item
/// operations (see `rdm_ext_worktrees::items`).
struct Items {
    host: rdm_host::ExtensionHost<'static>,
    store: crate::AppStore,
}

impl Items {
    fn open(root: &Path, global_config: &GlobalConfig) -> Result<Items> {
        Ok(Items {
            host: crate::extensions::host(global_config),
            store: super::make_store(root)?,
        })
    }

    fn plan_items(&mut self) -> PlanItems<TopLevel<'_, 'static, crate::AppStore>> {
        PlanItems::new(TopLevel::new(
            &mut self.host,
            &mut self.store,
            rdm_host::CallContext::new(None),
        ))
    }
}

fn cwd() -> Result<std::path::PathBuf> {
    std::env::current_dir().context("cannot determine current directory")
}

fn print_json(value: &impl serde::Serialize) -> Result<()> {
    println!("{}", serde_json::to_string_pretty(value)?);
    Ok(())
}

/// Dispatches a `rdm worktree` subcommand.
#[allow(clippy::too_many_lines)]
pub fn run(
    command: WorktreeCommand,
    root: &Path,
    repo_config: &Config,
    global_config: &GlobalConfig,
    format: OutputFormat,
) -> Result<()> {
    let json = matches!(format, OutputFormat::Json);
    match command {
        WorktreeCommand::Add {
            item,
            base,
            project,
        } => {
            let project = paths::resolve_project(project, repo_config)?;
            let mut items = Items::open(root, global_config)?;
            let info = commands::add(
                &mut items.plan_items(),
                &project,
                &cwd()?,
                root,
                &item,
                base.as_deref(),
            )
            .map_err(map_err)?;
            if json {
                print_json(&WorktreeJson {
                    created: Some(info.created),
                    ..WorktreeJson::of(&info)
                })?;
            } else {
                let (out, note) = display::added(&info);
                print!("{out}");
                if let Some(note) = note {
                    eprint!("{note}");
                }
            }
        }
        WorktreeCommand::List => {
            let worktrees = commands::list(&cwd()?).map_err(map_err)?;
            match format {
                OutputFormat::Json => {
                    let arr: Vec<_> = worktrees
                        .iter()
                        .map(|w| WorktreeJson {
                            dirty: Some(w.dirty),
                            ..WorktreeJson::of(w)
                        })
                        .collect();
                    print_json(&arr)?;
                }
                OutputFormat::Table => print!("{}", format_table(&worktrees)),
                _ => print!("{}", display::list(&worktrees)),
            }
        }
        WorktreeCommand::Current { project } => {
            let current = commands::current(&cwd()?).map_err(map_err)?;
            if json {
                let value = current.as_ref().map(|c| {
                    let target = c.item_ref().map(|i| {
                        rdm_core::model::ReviewTarget::from(rdm_ext_worktrees::items::to_core(&i))
                    });
                    // Best-effort: no project, no plan repo, or an unreadable
                    // item leaves the state out rather than failing the command.
                    let state = target.as_ref().and_then(|t| {
                        let project = paths::resolve_project(project, repo_config).ok()?;
                        let mut items = Items::open(root, global_config).ok()?;
                        rdm_ext_worktrees::items::state(&mut items.plan_items(), &project, t)
                    });
                    WorktreeJson {
                        rdm_managed: Some(c.rdm_managed),
                        state,
                        ..WorktreeJson::new(&c.item, &c.branch, &c.path, target)
                    }
                });
                print_json(&value)?;
            } else {
                print!("{}", display::current(current.as_ref()));
            }
        }
        WorktreeCommand::Remove {
            target,
            delete_branch,
            force,
            project,
        } => {
            let project = paths::resolve_project(project, repo_config)?;
            let mut items = Items::open(root, global_config)?;
            let removed = commands::remove(
                &mut items.plan_items(),
                &project,
                &cwd()?,
                &target,
                RemoveOptions {
                    force,
                    delete_branch,
                },
            )
            .map_err(map_err)?;
            if json {
                print_json(&WorktreeJson {
                    branch_deleted: Some(removed.branch_deleted),
                    ..WorktreeJson::of(&removed.info)
                })?;
            } else {
                print!("{}", display::removed(&target));
            }
        }
        WorktreeCommand::Prune {
            project,
            delete_branch,
            force,
            dry_run,
        } => {
            let project = paths::resolve_project(project, repo_config)?;
            let mut items = Items::open(root, global_config)?;
            let results = commands::prune(
                &mut items.plan_items(),
                &project,
                &cwd()?,
                PruneOptions {
                    delete_branch,
                    force,
                    dry_run,
                },
            )
            .map_err(map_err)?;
            if json {
                print_json(&prune_json(&results))?;
            } else {
                print!("{}", display::pruned(&results, dry_run));
            }
        }
    }
    Ok(())
}

fn format_table(worktrees: &[WorktreeInfo]) -> String {
    if worktrees.is_empty() {
        return "No rdm worktrees.\n".to_string();
    }
    let rows = worktrees
        .iter()
        .map(|w| {
            [
                w.item.clone(),
                w.branch.clone(),
                w.path.display().to_string(),
                if w.dirty { "yes".into() } else { "no".into() },
            ]
        })
        .collect();
    table::build_table(["Item", "Branch", "Path", "Dirty"], rows)
}

/// Maps a worktree command's error (`rdm_git::worktree::WorktreeError`, or
/// `rdm_ext_worktrees::commands::ResolveError` from `add`) to an anyhow
/// error, preserving its actionable `Display` message.
fn map_err(err: impl std::fmt::Display) -> anyhow::Error {
    anyhow::anyhow!("{err}")
}
