//! What `rdm tour` prints with `--format human`, `table` and `markdown`,
//! decoded from the JSON `tour.show` returns ([`crate::tour_json`]).

use std::fmt::Write as _;

use rdm_extkit::text::visible;
use rdm_host::View;
use serde::Deserialize as _;
use serde_json::Value;

use crate::present::{
    Changed, OwnText, Row, above_changes, at_head, covers, item_lines, linking, lists, numbered,
    omitted, place, rows_width, said, section, section_ref, sign, status, subsections, summary,
    unexplained, width, without_blank,
};
use crate::tour_json::{CodeJson, RunJson, StopJson, TourJson};

/// `tour.show`: each stop with its section, its code and what links it, and
/// at the end what the tour cannot explain.
///
/// # Errors
///
/// The decode error, when `output` is not what the operation returns.
pub fn show(output: &Value) -> Result<View, serde_json::Error> {
    let tour = TourJson::deserialize(output)?;
    let mut fields = vec![
        ("Base", tour.base.clone()),
        ("Head", tour.head.clone()),
        ("Documents", tour.documents.clone()),
    ];
    if let Some(note) = &tour.note {
        fields.push(("Note", visible(note).into_owned()));
    }
    if let Some(note) = &tour.links_note {
        fields.push(("Plan documents", format!("unavailable: {}", visible(note))));
    }
    let mut view = View::new()
        .heading(1, "Tour of a change")
        .fields(fields)
        .paragraph(summary(&tour));
    let changed = Changed::new(&tour);
    for stop in &tour.stops {
        view = self::stop(view, stop, changed.own_text(stop));
    }
    Ok(not_explained(view, &tour, &changed))
}

fn stop(view: View, stop: &StopJson, own_text: OwnText<'_>) -> View {
    let title = stop
        .title
        .as_deref()
        .map_or(String::new(), |title| format!(" — {}", visible(title)));
    let mut view = view.heading(
        2,
        format!(
            "{}{title} ({})",
            section(&stop.document, stop.heading.as_deref()),
            status(stop.status)
        ),
    );
    let OwnText { whole, said, rows } = own_text;
    if let Some(text) = whole {
        view = view.quote(text);
    }
    if !stop.subsections.is_empty() {
        view = view.paragraph(format!("Subsections, not shown: {}", subsections(stop)));
    }
    if !rows.is_empty() {
        view = view.heading(3, format!("Its text: {}", visible(&stop.document)));
    }
    view = said.into_iter().fold(view, View::paragraph);
    if !rows.is_empty() {
        view = view.body(section_rows(&rows));
    }
    for code in &stop.code {
        view = self::code(view, code);
    }
    match stop.linked_from.as_deref() {
        None => view.paragraph("Linked from: unavailable"),
        Some([]) => view,
        Some(links) => {
            let names: Vec<String> = links.iter().map(linking).collect();
            view.paragraph(format!("Linked from: {}", names.join(", ")))
        }
    }
}

fn code(view: View, code: &CodeJson) -> View {
    let mut view = view.heading(
        3,
        format!(
            "{}: {}{}",
            visible(&code.path),
            covers(&code.covers),
            at_head(code.at_head)
        ),
    );
    let citations = code
        .citations
        .iter()
        .map(|citation| format!("Line {}: {}", citation.line, said(&citation.text)))
        .collect();
    view = view.list(citations);
    if !code.changes.is_empty() {
        view = view
            .paragraph(above_changes(&code.covers))
            .body(changes(&code.changes));
    }
    if let Some(at) = &code.shown_at {
        view = view.paragraph(format!("Its changes are shown at {}.", section_ref(at)));
    }
    if code.narrower_lines > 0 {
        view = view.paragraph(format!(
            "Changed lines in it shown with a nearer citation: {}.",
            code.narrower_lines
        ));
    }
    view
}

/// `runs` a line each, with its sign and number, indented to be code in
/// markdown. It is that only after a paragraph or a heading, so the caller puts
/// one before it: after a list it would be text of the last item.
// docs/specs/plan-data/tour-output.md#text
// This makes the changed lines code blocks in `--format markdown`. No line can
// end a block that has no fence, whatever the source holds.
fn changes<'r>(runs: impl IntoIterator<Item = &'r RunJson>) -> String {
    let (runs, blank) = without_blank(runs);
    let width = width(runs.iter().map(|run| run.end));
    let mut out = String::new();
    for (run, item) in runs.iter().zip(item_lines(&runs)) {
        if let Some(item) = item {
            let _ = writeln!(out, "    {item}");
        }
        write_run(&mut out, run, width);
    }
    if !blank.is_empty() {
        let blank: Vec<String> = blank.into_iter().map(place).collect();
        let _ = writeln!(out, "    (blank: {})", blank.join(", "));
    }
    out
}

/// Adds the lines of `run` to `out`, with their numbers in a column of
/// `width`.
fn write_run(out: &mut String, run: &RunJson, width: usize) {
    match numbered(run) {
        Some(lines) => {
            let sign = sign(run.side);
            for (number, line) in lines {
                let number = format!("{sign}{number}");
                let _ = writeln!(out, "    {number:>width$}  {line}");
            }
        }
        None => {
            let _ = writeln!(out, "    {}  (too much to show)", place(run));
        }
    }
    if run.no_newline {
        let _ = writeln!(out, "    {:width$}  (no line feed at the end)", "");
    }
}

/// The text of a section, `rows`, as [`changes`] has changed code. It needs the
/// same before it.
fn section_rows(rows: &[Row<'_>]) -> String {
    let width = rows_width(rows);
    let mut out = String::new();
    for row in rows {
        match row {
            Row::Run(run) => write_run(&mut out, run, width),
            Row::Unchanged(number, line) => {
                let _ = writeln!(out, "    {number:>width$}  {line}");
            }
            Row::LeftOut => {
                let _ = writeln!(out, "    {:>width$}", "…");
            }
        }
    }
    out
}

/// The last part: what no citation explains, each list named when it is empty
/// too.
fn not_explained<'t>(view: View, tour: &'t TourJson, changed: &Changed<'t>) -> View {
    let code = &tour.not_explained.code;
    let mut view = view
        .heading(2, "What this tour cannot explain")
        .heading(3, "Changed code no citation covers");
    if code.is_empty() {
        view = view.paragraph("None.");
    }
    for file in code {
        for found in changed.items(file) {
            // A name such as `<!--.rs` would open a block in a paragraph. In a
            // heading it ends with its line.
            view = view
                .heading(4, unexplained(&file.path, &found))
                .body(changes(found.runs));
        }
    }

    for (title, items) in lists(&tour.not_explained) {
        view = view.heading(3, title);
        view = if items.is_empty() {
            view.paragraph("None.")
        } else {
            let items = items.into_iter();
            view.list(items.map(|item| item.label + &item.rest).collect())
        };
    }
    omitted(&tour.omitted)
        .into_iter()
        .fold(view, |view, (_, said)| view.paragraph(said))
}
