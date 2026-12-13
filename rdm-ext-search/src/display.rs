//! Terminal and Markdown rendering of search results: what `rdm search`
//! prints with `--format human` and `--format markdown`.

use rdm_core::ast;
use rdm_core::display::{RenderFlavor, first_col_right, header_cells, truncate_snippet};

use crate::search::SearchResult;

/// Builds a search results document.
///
/// The terminal flavor renders an empty document for no results (the CLI prints
/// nothing); the Markdown flavor renders a `No results found.` line.
fn build_search_results(results: &[SearchResult], flavor: RenderFlavor) -> ast::Document {
    let mut d = ast::Document::new();
    if results.is_empty() {
        if flavor == RenderFlavor::Markdown {
            d.paragraph("No results found.");
        }
        return d;
    }
    if flavor == RenderFlavor::Markdown {
        d.heading(2, "Search Results");
        d.push(ast::Block::BlankLine);
    }
    let rows = results
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let snippet = truncate_snippet(&r.snippet, 40);
            vec![
                vec![ast::Inline::Text((i + 1).to_string())],
                vec![ast::Inline::Text(r.kind.to_string())],
                vec![ast::Inline::Text(r.title.clone())],
                vec![ast::Inline::Text(r.identifier.clone())],
                vec![ast::Inline::Text(snippet)],
            ]
        })
        .collect();
    d.push(ast::Block::Table {
        headers: header_cells(&["#", "Type", "Title", "Identifier", "Snippet"]),
        rows,
        aligns: first_col_right(flavor),
    });
    d
}

/// Formats search results as a ranked text table.
#[must_use]
pub fn format_search_results(results: &[SearchResult]) -> String {
    build_search_results(results, RenderFlavor::Terminal).to_string()
}

/// Formats search results as a Markdown table.
#[must_use]
pub fn format_search_results_md(results: &[SearchResult]) -> String {
    build_search_results(results, RenderFlavor::Markdown).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use rdm_core::item_ref::ItemKind;

    #[test]
    fn search_results_md_with_results() {
        let results = vec![SearchResult {
            kind: ItemKind::Task,
            identifier: "fix-bug".to_string(),
            project: "acme".to_string(),
            title: "Fix Bug".to_string(),
            snippet: "Fix the login bug".to_string(),
            score: 100,
            tags: None,
            status: None,
            item: None,
        }];
        let output = format_search_results_md(&results);
        assert!(output.contains("## Search Results"));
        assert!(output.contains("|---:"));
        assert!(output.contains("| 1 |"));
        assert!(output.contains("Fix Bug"));
        assert!(output.contains("fix-bug"));
    }

    #[test]
    fn search_results_md_empty() {
        let output = format_search_results_md(&[]);
        assert_eq!(output, "No results found.\n");
    }
}
