//! `rdm backlinks` — list documents referencing a document of any kind, and
//! documents and review comments annotating a source-repository commit or
//! path.
//!
//! Top-level (not nested under `link`) per the phase body's "top-level for
//! discoverability". The reference is parsed by
//! [`rdm_core::ops::links::parse_backlink_target`] — a plan item the same
//! way `rdm review --on` reads one, a review, a run or any other registered
//! kind's document as a link names it, a commit as `rdm:src@<sha>`, or a
//! path as `rdm:src/<path>[@<rev>][#L<a>[-L<b>]]`. An item is answered by
//! the store-only [`rdm_core::ops::links::backlinks`]; a commit or a path by
//! [`rdm_core::ops::links::code_annotations`], which reads the project's
//! source checkout (found the way `rdm review --on change/…` finds it).

use anyhow::{Context, Result};
use rdm_core::config::Config;
use rdm_core::ops::links::BacklinkTarget;
use rdm_core::{display, json};

use crate::extensions::kinds;
use crate::paths;
use crate::{AppStore, OutputFormat};

/// Runs `rdm backlinks <reference>`.
///
/// # Errors
///
/// Returns an error if the project or reference cannot be resolved, the
/// backlink scan fails, or serialization fails. A commit or path reference
/// also fails when no source checkout can be found for the project, when
/// its revision or path does not exist there, when the path is not a file,
/// or on a build without git support.
pub fn run(
    store: &mut AppStore,
    repo_config: &Config,
    format: OutputFormat,
    reference: String,
    project: Option<String>,
) -> Result<()> {
    let project = paths::resolve_project(project, repo_config)?;
    let parsed = rdm_core::ops::links::parse_backlink_target(kinds(), &reference, |item| {
        Ok(rdm_core::model::parse_review_target_ref(
            crate::extensions::kinds(),
            store,
            &project,
            item,
        )?
        .document()?
        .doc_ref())
    });
    let target = match parsed {
        Ok(target) => target,
        // A `change/<sha>` reference is well formed; it names no document
        // whose backlinks could be found.
        Err(e @ rdm_core::error::Error::ChangeTargetHasNoDocument(_)) => {
            return Err(anyhow::Error::new(e).context("failed to find backlinks"));
        }
        Err(e) => return Err(anyhow::Error::new(e).context("failed to resolve reference")),
    };
    if !matches!(target, BacklinkTarget::Item(_)) {
        return run_code(store, &project, format, &target);
    }
    let entries = rdm_core::ops::links::backlinks(kinds(), store, &project, &target)
        .context("failed to find backlinks")?;
    let label = target.label();

    match format {
        OutputFormat::Json => {
            let arr: Vec<_> = entries.iter().map(json::backlink_entry_to_json).collect();
            println!(
                "{}",
                serde_json::to_string_pretty(&arr).context("failed to serialize backlinks")?
            );
        }
        OutputFormat::Human | OutputFormat::Table | OutputFormat::Markdown => {
            print!("{}", display::format_backlinks(&label, &entries));
        }
    }
    Ok(())
}

/// `rdm backlinks` for a commit or path target: every document and review
/// comment annotating that code location, read against the project's source
/// checkout.
#[cfg(feature = "git")]
fn run_code(
    store: &AppStore,
    project: &str,
    format: OutputFormat,
    target: &BacklinkTarget,
) -> Result<()> {
    let source = crate::source_repo::discover_source_repo(store, project)?;
    // The review comments anchored on the location are the reviews
    // extension's; a build without it lists document links only.
    #[cfg(feature = "ext-reviews")]
    let annotations = rdm_ext_reviews::code_annotations(kinds(), store, &source, project, target)
        .context("failed to find code annotations")?;
    #[cfg(not(feature = "ext-reviews"))]
    let annotations = rdm_core::ops::links::code_annotations(
        kinds(),
        store,
        &source,
        project,
        target,
        Vec::new(),
    )
    .context("failed to find code annotations")?;
    match format {
        OutputFormat::Json => {
            let arr: Vec<_> = annotations
                .iter()
                .map(json::code_annotation_to_json)
                .collect();
            println!(
                "{}",
                serde_json::to_string_pretty(&arr)
                    .context("failed to serialize code annotations")?
            );
        }
        OutputFormat::Human | OutputFormat::Table | OutputFormat::Markdown => {
            print!(
                "{}",
                display::format_code_annotations(&target.label(), &annotations)
            );
        }
    }
    Ok(())
}

/// A build without git support cannot read a source checkout, so a commit
/// or path target is refused outright rather than answered as empty.
#[cfg(not(feature = "git"))]
fn run_code(
    _store: &AppStore,
    _project: &str,
    _format: OutputFormat,
    _target: &BacklinkTarget,
) -> Result<()> {
    anyhow::bail!("a source-repository backlinks target (rdm:src…) needs a build with git support")
}
