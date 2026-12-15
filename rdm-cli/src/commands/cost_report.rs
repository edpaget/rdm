//! `rdm cost report --roadmap <slug>` — what a roadmap's recorded runs spent,
//! joined to their sessions by time window.
//!
//! A thin adapter over the runs extension: it loads the project's run
//! records, builds the filesystem transcript source from the environment,
//! calls `rdm_ext_runs::cost_report` and prints the rendered report.

use anyhow::{Context, Result};
use rdm_core::config::Config;
use rdm_ext_runs::cost_report::cost_report;
use rdm_ext_runs::model::Run;
use rdm_ext_runs::render::render_cost_report;
use rdm_ext_runs::{json, ops};
use rdm_transcript::FsTranscriptSource;

use crate::paths;
use crate::{AppStore, OutputFormat};

/// Runs `rdm cost report`.
///
/// # Errors
///
/// Returns an error when the project cannot be resolved or its run records
/// cannot be read, or when Claude Code's data directory cannot be resolved.
/// A run whose session cannot be found is not an error: it is reported as
/// missing.
pub fn run(
    store: &AppStore,
    repo_config: &Config,
    roadmap: &str,
    project: Option<String>,
    format: OutputFormat,
) -> Result<()> {
    let project = paths::resolve_project(project, repo_config)?;
    let runs: Vec<Run> = ops::list_runs(store, &project)
        .context("failed to list runs")?
        .into_iter()
        .map(|(_, doc)| doc.frontmatter)
        .collect();
    let src = FsTranscriptSource::from_env()?;
    let report = cost_report(roadmap, &runs, &src);
    match format {
        OutputFormat::Json => println!(
            "{}",
            serde_json::to_string_pretty(&json::cost_report_to_json(&project, &report))
                .context("failed to serialize the cost report")?
        ),
        OutputFormat::Human | OutputFormat::Table | OutputFormat::Markdown => {
            print!("{}", render_cost_report(&project, &report));
            for w in &report.warnings {
                eprintln!("warning: {w}");
            }
        }
    }
    Ok(())
}
