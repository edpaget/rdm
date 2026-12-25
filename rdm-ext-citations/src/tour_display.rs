//! What `rdm tour` prints with `--format human`, `table` and `markdown`,
//! decoded from the JSON `tour.show` returns ([`crate::tour_json`]).

use std::fmt::Write as _;

use rdm_host::View;
use serde::Deserialize as _;
use serde_json::Value;

use crate::present::{
    Changed, TEXT_CHANGES_LEFT_OUT, above_changes, at_head, covers, item_lines, linking, lists,
    numbered, omitted, place, said, section, section_ref, sign, status, subsections, summary,
    text_changes, unexplained, visible, visible_lines, whole_text, without_blank,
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
    for stop in &tour.stops {
        view = self::stop(view, stop);
    }
    Ok(not_explained(view, &tour))
}

fn stop(view: View, stop: &StopJson) -> View {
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
    view = match &stop.text {
        Some(text) => view.quote(visible_lines(text)),
        None => view.paragraph(format!(
            "Lines {}-{}, too much to show.",
            stop.lines.start, stop.lines.end
        )),
    };
    if !stop.subsections.is_empty() {
        view = view.paragraph(format!("Subsections, not shown: {}", subsections(stop)));
    }
    if let Some(change) = whole_text(stop) {
        view = view.paragraph(change);
    } else if stop.text_changes.is_none() {
        view = view.paragraph(TEXT_CHANGES_LEFT_OUT);
    } else if !text_changes(stop).is_empty() {
        view = view
            .heading(3, format!("Its text: {}", visible(&stop.document)))
            .body(changes(text_changes(stop)));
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
// docs/tours.md#tours-of-a-change
// This makes the changed lines code blocks in `--format markdown`. No line can
// end a block that has no fence, whatever the source holds.
fn changes<'r>(runs: impl IntoIterator<Item = &'r RunJson>) -> String {
    let (runs, blank) = without_blank(runs);
    let last = runs.iter().map(|run| run.end).max().unwrap_or(0);
    let width = last.to_string().len() + 1;
    let mut out = String::new();
    for (run, item) in runs.iter().zip(item_lines(&runs)) {
        if let Some(item) = item {
            let _ = writeln!(out, "    {item}");
        }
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
    if !blank.is_empty() {
        let blank: Vec<String> = blank.into_iter().map(place).collect();
        let _ = writeln!(out, "    (blank: {})", blank.join(", "));
    }
    out
}

/// The last part: what no citation explains, each list named when it is empty
/// too.
fn not_explained(view: View, tour: &TourJson) -> View {
    let code = &tour.not_explained.code;
    let mut view = view
        .heading(2, "What this tour cannot explain")
        .heading(3, "Changed code no citation covers");
    if code.is_empty() {
        view = view.paragraph("None.");
    }
    let changed = Changed::new(tour);
    for file in code {
        for found in changed.items(file) {
            // A name such as `<!--.rs` would open a block in a paragraph. In a
            // heading it ends with its line.
            view = view
                .heading(4, unexplained(&file.path, found.item))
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
