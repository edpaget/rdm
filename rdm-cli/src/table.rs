#[cfg(feature = "ext-runs")]
use rdm_core::document::Document;
#[cfg(feature = "ext-runs")]
use rdm_ext_runs::model::Run;
use tabled::builder::Builder;
use tabled::settings::peaker::Priority;
use tabled::settings::{Style, Width};

fn terminal_width() -> usize {
    terminal_size::terminal_size()
        .map(|(w, _)| w.0 as usize)
        .unwrap_or(120)
}

/// Renders runs as a table; an `open` run's status reads `open (incomplete)`.
#[cfg(feature = "ext-runs")]
pub fn format_run_table(runs: &[(String, Document<Run>)]) -> String {
    if runs.is_empty() {
        return "No runs found.\n".to_string();
    }
    let rows = runs
        .iter()
        .map(|(id, doc)| {
            let fm = &doc.frontmatter;
            vec![
                id.clone(),
                fm.driver.to_string(),
                fm.target.label(),
                rdm_ext_runs::display::status_label(fm),
                fm.started
                    .to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
                fm.units.len().to_string(),
            ]
        })
        .collect();
    build_table_dyn(
        vec!["ID", "Driver", "Target", "Status", "Started", "Units"],
        rows,
    )
}

#[cfg(feature = "ext-worktrees")]
pub fn build_table<const N: usize>(headers: [&str; N], rows: Vec<[String; N]>) -> String {
    build_table_dyn(headers.to_vec(), rows.into_iter().map(Vec::from).collect())
}

/// Builds a table with a column count only known at runtime.
///
/// Same styling and truncation policy as [`build_table`]; used by the
/// generated commands' tables, whose column count is only known at runtime.
pub fn build_table_dyn(headers: Vec<&str>, rows: Vec<Vec<String>>) -> String {
    let mut builder = Builder::default();
    builder.push_record(headers);
    for row in rows {
        builder.push_record(row);
    }
    let mut table = builder.build();
    table
        .with(Style::rounded())
        .with(Width::truncate(terminal_width()).priority(Priority::max(false)));
    format!("{table}\n")
}
