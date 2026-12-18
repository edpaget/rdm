use std::path::Path;

use anyhow::{Context, Result};
use rdm_ext_roadmaps::display;
use rdm_ext_roadmaps::json;

use crate::commands;
use crate::paths;
use crate::table;
use crate::{AppStore, OutputFormat};

/// Lists roadmaps and their progress, optionally across all projects.
///
/// `tags` is a tag filter applied per project: a roadmap is listed only if it
/// carries **every** tag (logical AND). An empty slice imposes no constraint.
///
/// # Errors
///
/// Returns an error if the project cannot be resolved, the store cannot be
/// opened, roadmaps/phases cannot be listed, or serialization fails.
pub fn run(
    root: &Path,
    repo_config: &rdm_core::config::Config,
    format: OutputFormat,
    project: Option<String>,
    all: bool,
    tags: &[String],
) -> Result<()> {
    let store = commands::make_store(root)?;
    let projects = if all {
        rdm_core::ops::project::list_projects(&store).context("failed to list projects")?
    } else {
        let p = paths::resolve_project(project, repo_config)?;
        vec![p]
    };

    // For JSON, collect all projects' summaries into one array.
    let mut all_summaries: Vec<json::RoadmapSummaryJson> = Vec::new();

    for project in &projects {
        if all && format != OutputFormat::Json {
            println!("Project: {project}");
        }
        let entries = collect_entries(&store, project, None, None, tags)?;
        if format == OutputFormat::Json {
            for (doc, phases) in &entries {
                all_summaries.push(json::roadmap_summary_to_json(doc, phases));
            }
        } else {
            print_entries(&entries, format)?;
        }
    }
    if format == OutputFormat::Json {
        println!(
            "{}",
            serde_json::to_string_pretty(&all_summaries).context("failed to serialize roadmaps")?
        );
    }
    commands::maybe_print_uncommitted_hint(&store);
    Ok(())
}

/// The active roadmaps `project` holds, filtered by `sort`, `priority` and
/// `tags`, each with its phases ([`list_entries`] over active roadmaps).
pub(crate) fn collect_entries(
    store: &AppStore,
    project: &str,
    sort: Option<rdm_ext_roadmaps::ops::roadmap::RoadmapSort>,
    priority: Option<rdm_core::model::Priority>,
    tags: &[String],
) -> Result<Vec<rdm_ext_roadmaps::display::RoadmapWithPhases>> {
    list_entries(
        store,
        project,
        &rdm_ext_roadmaps::ops::roadmap::RoadmapQuery {
            archived: false,
            sort,
            priority,
            tags: tags.to_vec(),
        },
    )
}

/// [`rdm_ext_roadmaps::ops::roadmap::roadmaps_with_phases`], with its failure
/// described by the step it failed at.
fn list_entries(
    store: &AppStore,
    project: &str,
    query: &rdm_ext_roadmaps::ops::roadmap::RoadmapQuery,
) -> Result<Vec<rdm_ext_roadmaps::display::RoadmapWithPhases>> {
    rdm_ext_roadmaps::ops::roadmap::roadmaps_with_phases(store, project, query).map_err(|failure| {
        let context = match (failure.archived, failure.roadmap.as_deref()) {
            (true, None) => "failed to list archived roadmaps".to_string(),
            (true, Some(slug)) => format!("failed to list phases for archived roadmap '{slug}'"),
            (false, None) => "failed to list roadmaps".to_string(),
            (false, Some(slug)) => format!("failed to list phases for roadmap '{slug}'"),
        };
        anyhow::Error::new(*failure.error).context(context)
    })
}

pub(crate) fn print_entries(
    entries: &[rdm_ext_roadmaps::display::RoadmapWithPhases],
    format: OutputFormat,
) -> Result<()> {
    match format {
        OutputFormat::Human => print!("{}", display::format_roadmap_list(entries)),
        OutputFormat::Table => print!("{}", table::format_roadmap_table(entries)),
        OutputFormat::Markdown => print!("{}", display::format_roadmap_list_md(entries)),
        OutputFormat::Json => {
            let summaries: Vec<_> = entries
                .iter()
                .map(|(doc, phases)| json::roadmap_summary_to_json(doc, phases))
                .collect();
            println!(
                "{}",
                serde_json::to_string_pretty(&summaries).context("failed to serialize roadmaps")?
            );
        }
    }
    Ok(())
}
