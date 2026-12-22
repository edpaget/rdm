//! The markdown renderer's selection annotations against the reviews
//! extension, which reads them back.

use rdm_html::markdown::render_markdown_annotated;

/// Extracts each annotated span's `(start, end)` from rendered HTML, in
/// document order.
fn annotated_ranges(html: &str) -> Vec<(usize, usize)> {
    html.split("data-so=\"")
        .skip(1)
        .map(|rest| {
            let (start, rest) = rest.split_once('"').unwrap();
            let (_, rest) = rest.split_once("data-se=\"").unwrap();
            let (end, _) = rest.split_once('"').unwrap();
            (start.parse().unwrap(), end.parse().unwrap())
        })
        .collect()
}

/// The annotated renderer wraps exactly the runs the reviews
/// extension's selection-to-anchor derivation reads, in order.
#[test]
fn source_runs_match_annotated_offsets() {
    let src = "# H\n\npara with `code` and **bold** plus AT&amp;T.\n\n- item une\n";
    let runs = rdm_ext_reviews::selection::source_runs(src);
    let spans = annotated_ranges(&render_markdown_annotated(src));
    assert_eq!(
        runs.iter()
            .map(|r| (r.range.start, r.range.end))
            .collect::<Vec<_>>(),
        spans,
        "source_runs and the annotated renderer must agree run-for-run"
    );
}
