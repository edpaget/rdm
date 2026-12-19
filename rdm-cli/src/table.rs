use tabled::builder::Builder;
use tabled::settings::peaker::Priority;
use tabled::settings::{Style, Width};

fn terminal_width() -> usize {
    terminal_size::terminal_size()
        .map(|(w, _)| w.0 as usize)
        .unwrap_or(120)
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
