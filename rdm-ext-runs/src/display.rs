//! Terminal and Markdown rendering of run records: `rdm run show` and
//! `rdm run list` in their human and Markdown formats, and the status label
//! every run listing shares.
//!
//! Pure functions — no I/O. Each view builds an [`ast::Document`] for a
//! [`RenderFlavor`], with `rdm-core`'s shared metadata and table helpers, so
//! it reads exactly like core's other views.

use rdm_core::ast;
use rdm_core::display::{RenderFlavor, header_cells, meta_bullet};
use rdm_core::document::Document;

use crate::model::{Run, RunRound, RunUnit};

/// The run's status as list and detail output render it: an incomplete
/// (still `open`) run reads `open (incomplete)`, a finished run its bare
/// status.
///
/// The single label rule shared by the renderers, the CLI table and the
/// cost report.
///
/// # Examples
///
/// ```
/// use rdm_ext_runs::model::{Run, RunDriver, RunStatus, RunTarget};
///
/// let mut run = Run {
///     id: "r1".into(),
///     project: "demo".into(),
///     driver: RunDriver::Autopilot,
///     target: RunTarget::Roadmap("auth".into()),
///     session_uuid: None,
///     args: None,
///     status: RunStatus::Open,
///     started: chrono::Utc::now(),
///     ended: None,
///     stop_reason: None,
///     units: vec![],
/// };
/// assert_eq!(rdm_ext_runs::display::status_label(&run), "open (incomplete)");
/// run.status = RunStatus::Closed;
/// assert_eq!(rdm_ext_runs::display::status_label(&run), "closed");
/// ```
#[must_use]
pub fn status_label(run: &Run) -> String {
    if run.is_complete() {
        run.status.to_string()
    } else {
        format!("{} (incomplete)", run.status)
    }
}

/// Renders a run timestamp as RFC 3339 with millisecond precision.
fn run_time(at: chrono::DateTime<chrono::Utc>) -> String {
    at.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

/// One unit entry as a single line: `<unit> (attempt N): <start> → <end> — <outcome>`,
/// or `… → — incomplete` for a unit that never ended.
fn run_unit_line(u: &RunUnit) -> String {
    match (u.ended, u.outcome.as_deref()) {
        (Some(ended), outcome) => format!(
            "{} (attempt {}): {} → {} — {}",
            u.unit,
            u.attempt,
            run_time(u.started),
            run_time(ended),
            outcome.unwrap_or("(no outcome)")
        ),
        (None, _) => format!(
            "{} (attempt {}): {} → — incomplete",
            u.unit,
            u.attempt,
            run_time(u.started)
        ),
    }
}

/// One round entry as a single line:
/// `round <n> <step>: <model> @ <effort>`, suffixed with
/// ` (provider: <p>)` when the entry names a provider.
fn run_round_line(r: &RunRound) -> String {
    let mut line = format!("round {} {}: {} @ {}", r.round, r.step, r.model, r.effort);
    if let Some(provider) = &r.provider {
        line.push_str(&format!(" (provider: {provider})"));
    }
    line
}

/// Builds a run detail document: header fields, then one line per unit,
/// each followed by its round entries (indented in the terminal; in
/// Markdown, follow-on bullets prefixed with the unit's label).
fn build_run_detail(doc: &Document<Run>, flavor: RenderFlavor) -> ast::Document {
    let fm = &doc.frontmatter;
    let mut d = ast::Document::new();
    let status = if fm.is_complete() {
        fm.status.to_string()
    } else {
        format!("{} — incomplete (never closed)", fm.status)
    };
    let session = fm
        .session_uuid
        .clone()
        .unwrap_or_else(|| "none (cannot be joined to spend)".to_string());
    let mut fields: Vec<(&str, String)> = vec![
        ("Run", fm.id.clone()),
        ("Driver", fm.driver.to_string()),
        ("Target", fm.target.label()),
        ("Session", session),
    ];
    if let Some(args) = &fm.args {
        fields.push(("Args", args.clone()));
    }
    fields.push(("Status", status));
    fields.push(("Started", run_time(fm.started)));
    if let Some(ended) = fm.ended {
        fields.push(("Ended", run_time(ended)));
    }
    if let Some(reason) = &fm.stop_reason {
        fields.push(("Stop reason", reason.clone()));
    }
    let units: Vec<String> = fm.units.iter().map(run_unit_line).collect();
    let rounds: Vec<Vec<String>> = fm
        .units
        .iter()
        .map(|u| u.rounds.iter().map(run_round_line).collect())
        .collect();
    match flavor {
        RenderFlavor::Markdown => {
            d.heading(2, &format!("Run {}", fm.id));
            d.push(ast::Block::BlankLine);
            d.push(ast::Block::UnorderedList {
                items: fields
                    .iter()
                    .skip(1)
                    .map(|(label, value)| meta_bullet(label, value))
                    .collect(),
            });
            d.push(ast::Block::BlankLine);
            d.heading(3, "Units");
            d.push(ast::Block::BlankLine);
            if units.is_empty() {
                d.paragraph("No units.");
            } else {
                let mut items = Vec::new();
                for ((line, unit), unit_rounds) in units.iter().zip(&fm.units).zip(&rounds) {
                    items.push(vec![ast::Inline::text(line)]);
                    for round in unit_rounds {
                        items.push(vec![ast::Inline::text(&format!(
                            "{} (attempt {}) {round}",
                            unit.unit, unit.attempt
                        ))]);
                    }
                }
                d.push(ast::Block::UnorderedList { items });
            }
        }
        RenderFlavor::Terminal => {
            let mut out = String::new();
            for (label, value) in &fields {
                out.push_str(&format!("{label}: {value}\n"));
            }
            if units.is_empty() {
                out.push_str("Units: none\n");
            } else {
                out.push_str("Units:\n");
                for (u, unit_rounds) in units.iter().zip(&rounds) {
                    out.push_str(&format!("  {u}\n"));
                    for round in unit_rounds {
                        out.push_str(&format!("    {round}\n"));
                    }
                }
            }
            d.raw(&out);
        }
    }
    d
}

/// Formats a run record for the terminal: header fields (an `open` run is
/// labelled incomplete), then one line per unit with its attempt, window and
/// outcome.
#[must_use]
pub fn format_run_detail(doc: &Document<Run>) -> String {
    build_run_detail(doc, RenderFlavor::Terminal).to_string()
}

/// Formats a run record as Markdown: bullet metadata and a unit list.
#[must_use]
pub fn format_run_detail_md(doc: &Document<Run>) -> String {
    build_run_detail(doc, RenderFlavor::Markdown).to_string()
}

/// Builds a run list document (table of id, driver, target, status,
/// started, unit count).
fn build_run_list(runs: &[(String, Document<Run>)], flavor: RenderFlavor) -> ast::Document {
    let mut d = ast::Document::new();
    if runs.is_empty() {
        d.paragraph("No runs found.");
        return d;
    }
    if flavor == RenderFlavor::Markdown {
        d.heading(2, "Runs");
        d.push(ast::Block::BlankLine);
    }
    let rows = runs
        .iter()
        .map(|(id, rd)| {
            let fm = &rd.frontmatter;
            vec![
                vec![ast::Inline::Text(id.clone())],
                vec![ast::Inline::Text(fm.driver.to_string())],
                vec![ast::Inline::Text(fm.target.label())],
                vec![ast::Inline::Text(status_label(fm))],
                vec![ast::Inline::Text(run_time(fm.started))],
                vec![ast::Inline::Text(fm.units.len().to_string())],
            ]
        })
        .collect();
    d.push(ast::Block::Table {
        headers: header_cells(&["ID", "Driver", "Target", "Status", "Started", "Units"]),
        rows,
        aligns: vec![],
    });
    d
}

/// Formats a list of runs as a table; an `open` run's status reads
/// `open (incomplete)`.
#[must_use]
pub fn format_run_list(runs: &[(String, Document<Run>)]) -> String {
    build_run_list(runs, RenderFlavor::Terminal).to_string()
}

/// Formats a list of runs as a Markdown table under a `## Runs` heading.
#[must_use]
pub fn format_run_list_md(runs: &[(String, Document<Run>)]) -> String {
    build_run_list(runs, RenderFlavor::Markdown).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::DateTime;

    fn sample_run_doc(status: crate::model::RunStatus) -> Document<Run> {
        use crate::model::{RunDriver, RunTarget};
        let at = |s: &str| {
            DateTime::parse_from_rfc3339(s)
                .unwrap()
                .with_timezone(&chrono::Utc)
        };
        Document {
            frontmatter: Run {
                id: "2026-09-24-1530-a1b2".to_string(),
                project: "rdm".to_string(),
                driver: RunDriver::Autopilot,
                target: RunTarget::Roadmap("alpha".to_string()),
                session_uuid: None,
                args: None,
                status,
                started: at("2026-09-24T15:30:12.345Z"),
                ended: None,
                stop_reason: None,
                units: vec![
                    RunUnit {
                        unit: "phase-1-one".to_string(),
                        attempt: 1,
                        started: at("2026-09-24T15:31:00Z"),
                        ended: Some(at("2026-09-24T15:40:00Z")),
                        outcome: Some("reviewed".to_string()),
                        rounds: vec![],
                    },
                    RunUnit {
                        unit: "phase-1-one".to_string(),
                        attempt: 2,
                        started: at("2026-09-24T15:41:00Z"),
                        ended: None,
                        outcome: None,
                        rounds: vec![],
                    },
                ],
            },
            body: String::new(),
            unknown: rdm_core::document::UnknownKeys::default(),
        }
    }

    #[test]
    fn run_detail_labels_an_open_run_and_its_open_unit_incomplete() {
        let out = format_run_detail(&sample_run_doc(crate::model::RunStatus::Open));
        assert!(
            out.contains("Status: open — incomplete (never closed)"),
            "{out}"
        );
        assert!(
            out.contains("Session: none (cannot be joined to spend)"),
            "{out}"
        );
        assert!(
            out.contains(
                "phase-1-one (attempt 1): 2026-09-24T15:31:00.000Z → 2026-09-24T15:40:00.000Z — reviewed"
            ),
            "{out}"
        );
        assert!(
            out.contains("phase-1-one (attempt 2): 2026-09-24T15:41:00.000Z → — incomplete"),
            "{out}"
        );
        let closed = format_run_detail(&sample_run_doc(crate::model::RunStatus::Closed));
        assert!(closed.contains("Status: closed\n"), "{closed}");
    }

    #[test]
    fn run_detail_renders_round_entries_beneath_their_unit_in_both_flavors() {
        use crate::model::{RunRound, RunStatus};
        use rdm_core::model::Effort;
        let plain = sample_run_doc(RunStatus::Open);
        let plain_terminal = format_run_detail(&plain);
        let plain_md = format_run_detail_md(&plain);
        assert_eq!(
            plain_terminal,
            "Run: 2026-09-24-1530-a1b2\n\
             Driver: autopilot\n\
             Target: roadmap/alpha\n\
             Session: none (cannot be joined to spend)\n\
             Status: open — incomplete (never closed)\n\
             Started: 2026-09-24T15:30:12.345Z\n\
             Units:\n  \
             phase-1-one (attempt 1): 2026-09-24T15:31:00.000Z → 2026-09-24T15:40:00.000Z — reviewed\n  \
             phase-1-one (attempt 2): 2026-09-24T15:41:00.000Z → — incomplete\n"
        );
        assert!(
            plain_md.ends_with(
                "### Units\n\n\
                 - phase-1-one (attempt 1): 2026-09-24T15:31:00.000Z → 2026-09-24T15:40:00.000Z — reviewed\n\
                 - phase-1-one (attempt 2): 2026-09-24T15:41:00.000Z → — incomplete\n"
            ),
            "{plain_md}"
        );

        let mut doc = plain;
        doc.frontmatter.units[1].rounds = vec![
            RunRound {
                step: "implement".to_string(),
                model: "opus".to_string(),
                effort: Effort::Medium,
                round: 0,
                provider: None,
            },
            RunRound {
                step: "implement-rework".to_string(),
                model: "fable".to_string(),
                effort: Effort::High,
                round: 1,
                provider: Some("anthropic".to_string()),
            },
        ];
        let terminal = format_run_detail(&doc);
        assert!(
            terminal.ends_with(
                "  phase-1-one (attempt 2): 2026-09-24T15:41:00.000Z → — incomplete\n    \
                 round 0 implement: opus @ medium\n    \
                 round 1 implement-rework: fable @ high (provider: anthropic)\n"
            ),
            "{terminal}"
        );
        let md = format_run_detail_md(&doc);
        assert!(
            md.ends_with(
                "- phase-1-one (attempt 2): 2026-09-24T15:41:00.000Z → — incomplete\n\
                 - phase-1-one (attempt 2) round 0 implement: opus @ medium\n\
                 - phase-1-one (attempt 2) round 1 implement-rework: fable @ high (provider: anthropic)\n"
            ),
            "{md}"
        );
    }

    #[test]
    fn run_list_marks_open_runs_incomplete() {
        let runs = vec![(
            "2026-09-24-1530-a1b2".to_string(),
            sample_run_doc(crate::model::RunStatus::Open),
        )];
        let out = format_run_list(&runs);
        assert!(out.contains("open (incomplete)"), "{out}");
        assert!(out.contains("roadmap/alpha"), "{out}");
        assert!(format_run_list_md(&runs).contains("## Runs"));
        assert!(format_run_list(&[]).contains("No runs found."));
    }
}
