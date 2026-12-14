use std::path::Path;

use anyhow::{Context, Result, bail};
use rdm_ext_roadmaps::tree;
use rdm_extkit::items::TopLevel;

use crate::OutputFormat;
use crate::commands;
use crate::paths;

/// Shows a hierarchical tree of a project's roadmaps, phases, and tasks.
///
/// # Errors
///
/// Returns an error if the project cannot be resolved, the tree cannot be
/// built, serialization fails, or `--format table` is requested.
pub fn run(
    root: &Path,
    repo_config: &rdm_core::config::Config,
    global_config: &rdm_core::config::GlobalConfig,
    format: OutputFormat,
    project: Option<String>,
    active: bool,
) -> Result<()> {
    let mut store = commands::make_store(root)?;
    let project = paths::resolve_project(project, repo_config)?;
    let mut host = crate::extensions::host(global_config);
    let tasks = rdm_extkit::items::PlanItems::new(TopLevel::new(
        &mut host,
        &mut store,
        rdm_host::CallContext::new(None),
    ))
    .task_leaves(&project, active)
    .context("failed to build tree")?;
    let node = tree::build_tree(&store, &project, &tree::TreeFilter { active }, &tasks)
        .context("failed to build tree")?;
    match format {
        OutputFormat::Human => print!("{}", tree::format_tree(&node)),
        OutputFormat::Markdown => print!("{}", tree::format_tree_md(&node)),
        OutputFormat::Json => {
            println!(
                "{}",
                serde_json::to_string_pretty(&node).context("failed to serialize tree")?
            );
        }
        OutputFormat::Table => bail!(
            "--format table is not supported for 'tree'; use --format human, --format json, --format markdown, or omit --format"
        ),
    }
    commands::maybe_print_uncommitted_hint(&store);
    Ok(())
}
