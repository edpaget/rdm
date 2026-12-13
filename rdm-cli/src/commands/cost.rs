//! `rdm cost` — the tokens a Claude Code session, or one Workflow run in it,
//! spent.
//!
//! A thin adapter over the runs extension: it picks the selector, builds the
//! filesystem source from the environment, and prints the report
//! `rdm_ext_runs::render` renders.

use anyhow::{Result, bail};
use rdm_ext_runs::render::render_session_report;
use rdm_transcript::FsTranscriptSource;
use rdm_transcript::transcript::{
    locate_session, locate_workflow_run, reap_session, reap_workflow_run,
};

use super::CLAUDE_SESSION_ENV as SESSION_ENV;
use crate::OutputFormat;

enum Selector {
    Session(String),
    WorkflowRun(String),
}

fn select(session: Option<String>, workflow_run: Option<String>) -> Result<Selector> {
    if let Some(s) = session {
        return Ok(Selector::Session(s));
    }
    if let Some(r) = workflow_run {
        return Ok(Selector::WorkflowRun(r));
    }
    match std::env::var(SESSION_ENV) {
        Ok(s) if !s.is_empty() => Ok(Selector::Session(s)),
        _ => bail!(
            "no session to report: pass --session <uuid> or --workflow-run <wf_id>, or run inside a Claude Code session so {SESSION_ENV} is set"
        ),
    }
}

/// Runs `rdm cost`.
///
/// # Errors
///
/// Returns an error when no selector is given and `CLAUDE_CODE_SESSION_ID`
/// is unset, when Claude Code's data directory cannot be resolved, or when
/// the session or run cannot be located or read.
pub fn run(
    session: Option<String>,
    workflow_run: Option<String>,
    format: OutputFormat,
) -> Result<()> {
    let selector = select(session, workflow_run)?;
    let src = FsTranscriptSource::from_env()?;
    let report = match selector {
        Selector::Session(id) => reap_session(&src, &locate_session(&src, &id)?)?,
        Selector::WorkflowRun(id) => reap_workflow_run(&src, &locate_workflow_run(&src, &id)?)?,
    };
    match format {
        OutputFormat::Json => println!("{}", serde_json::to_string_pretty(&report)?),
        OutputFormat::Human | OutputFormat::Table | OutputFormat::Markdown => {
            print!("{}", render_session_report(&report));
            for w in &report.warnings {
                eprintln!("warning: {w}");
            }
        }
    }
    Ok(())
}
