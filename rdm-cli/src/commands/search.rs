use std::path::Path;

use anyhow::{Context, Result};
use rdm_core::item_ref::ItemKind;
use rdm_ext_search::search::{self, ItemStatus, SearchFilter};
use rdm_ext_search::{display, json};

use crate::commands;
use crate::table;
use crate::{ItemKindArg, OutputFormat};

/// Searches across roadmaps, phases, and tasks.
///
/// # Errors
///
/// Returns an error if the status filter is invalid, the store cannot be
/// opened, the search fails, or serialization fails.
#[allow(clippy::too_many_arguments)]
pub fn run(
    root: &Path,
    global_config: &rdm_core::config::GlobalConfig,
    format: OutputFormat,
    query: String,
    kinds: Vec<ItemKindArg>,
    status: Option<String>,
    project: Option<String>,
    tags: Vec<String>,
    limit: usize,
    min_score_ratio: f64,
) -> Result<()> {
    let mut store = commands::make_store(root)?;
    let kinds: Vec<ItemKind> = kinds.into_iter().map(ItemKind::from).collect();
    let item_status = status
        .as_deref()
        .map(|s| ItemStatus::parse_for_kinds(s, &kinds, crate::extensions::kinds()))
        .transpose()?;
    let filter = SearchFilter {
        kinds,
        project,
        status: item_status,
        tags: Some(tags),
        min_score_ratio: Some(min_score_ratio),
    };
    let mut host = crate::extensions::host(global_config);
    let results = search::search(
        &mut commands::hosted(&mut store, &mut host),
        crate::extensions::kinds(),
        &query,
        &filter,
    )
    .context("search failed")?;
    let results: Vec<_> = results.into_iter().take(limit).collect();

    match format {
        OutputFormat::Human => {
            if results.is_empty() {
                println!("No results found for '{query}'.");
            } else {
                print!("{}", display::format_search_results(&results));
            }
        }
        OutputFormat::Table => {
            if results.is_empty() {
                println!("No results found for '{query}'.");
            } else {
                print!("{}", table::format_search_table(&results));
            }
        }
        OutputFormat::Markdown => {
            if results.is_empty() {
                println!("No results found for '{query}'.");
            } else {
                print!("{}", display::format_search_results_md(&results));
            }
        }
        OutputFormat::Json => {
            let json_results: Vec<_> = results.iter().map(json::search_result_to_json).collect();
            println!(
                "{}",
                serde_json::to_string_pretty(&json_results)
                    .context("failed to serialize results")?
            );
        }
    }
    commands::maybe_print_uncommitted_hint(&store);
    Ok(())
}
