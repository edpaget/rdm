//! The human output of the spend commands: `rdm cost` (one session or
//! Workflow run, [`render_session_report`]) and `rdm cost report` (one
//! roadmap, [`render_cost_report`]), as aligned plain-text tables.

use chrono::{DateTime, SecondsFormat, Utc};
use rdm_transcript::transcript::{ReportScope, SessionReport, UsageSummary};

use crate::cost_report::{RoadmapCostReport, RunJoin};

fn anchor_text(anchor: Option<DateTime<Utc>>) -> String {
    anchor.map_or_else(
        || "unanchored".to_owned(),
        |a| a.to_rfc3339_opts(SecondsFormat::AutoSi, true),
    )
}

/// Pads `rows` into aligned columns; columns from `numeric_from` on are
/// right-aligned.
fn table(headers: &[&str], rows: &[Vec<String>], numeric_from: usize) -> String {
    let mut widths: Vec<usize> = headers.iter().map(|h| h.chars().count()).collect();
    for row in rows {
        for (w, cell) in widths.iter_mut().zip(row) {
            *w = (*w).max(cell.chars().count());
        }
    }
    let line = |cells: Vec<&str>| {
        let padded: Vec<String> = cells
            .iter()
            .zip(&widths)
            .enumerate()
            .map(|(i, (c, w))| {
                if i >= numeric_from {
                    format!("{c:>w$}")
                } else {
                    format!("{c:<w$}")
                }
            })
            .collect();
        format!("  {}\n", padded.join("  ").trim_end())
    };
    let mut out = line(headers.to_vec());
    for row in rows {
        out.push_str(&line(row.iter().map(String::as_str).collect()));
    }
    out
}

fn usage_cells(u: &UsageSummary) -> Vec<String> {
    [
        u.requests,
        u.usage.input,
        u.usage.output,
        u.usage.cache_write_5m,
        u.usage.cache_write_1h,
        u.usage.cache_read,
        u.total,
    ]
    .iter()
    .map(u64::to_string)
    .collect()
}

/// Renders `rdm cost`'s human output: the session (or Workflow run) header,
/// tokens by model, the spend sources, and any unanchored entries and
/// Workflow runs.
///
/// Warnings are not included; the caller prints them on stderr.
#[must_use]
pub fn render_session_report(report: &SessionReport) -> String {
    let mut out = format!(
        "Session {} (project {})\n",
        report.session_id, report.project_slug
    );
    match &report.scope {
        ReportScope::Session => out.push_str("Scope: whole session\n"),
        ReportScope::WorkflowRun { run_id } => {
            out.push_str(&format!("Scope: Workflow run {run_id}\n"));
        }
    }

    out.push_str("\nTokens by model\n");
    let mut rows: Vec<Vec<String>> = report
        .models
        .iter()
        .map(|m| {
            let mut row = vec![m.model.clone()];
            row.extend(usage_cells(&m.usage));
            row
        })
        .collect();
    let mut total = vec!["total".to_owned()];
    total.extend(usage_cells(&report.totals));
    rows.push(total);
    out.push_str(&table(
        &[
            "model",
            "requests",
            "input",
            "output",
            "cache_write_5m",
            "cache_write_1h",
            "cache_read",
            "total",
        ],
        &rows,
        1,
    ));

    out.push_str("\nSources\n");
    if report.sources.is_empty() {
        out.push_str("  (none)\n");
    } else {
        let rows: Vec<Vec<String>> = report
            .sources
            .iter()
            .map(|s| {
                let label = match &s.agent_type {
                    Some(t) => format!("{} [{t}]", s.label),
                    None => s.label.clone(),
                };
                let mut flags = Vec::new();
                if s.errored {
                    flags.push("errored".to_owned());
                }
                if s.cached {
                    flags.push("cached".to_owned());
                }
                if s.duplicates_dropped > 0 {
                    flags.push(format!("{} dup dropped", s.duplicates_dropped));
                }
                vec![
                    s.kind.to_string(),
                    s.id.clone(),
                    label,
                    anchor_text(s.anchor),
                    if flags.is_empty() {
                        "-".to_owned()
                    } else {
                        flags.join(",")
                    },
                    s.totals.requests.to_string(),
                    s.totals.total.to_string(),
                ]
            })
            .collect();
        out.push_str(&table(
            &[
                "kind", "id", "label", "anchor", "flags", "requests", "total",
            ],
            &rows,
            5,
        ));
    }

    if !report.unanchored.is_empty() {
        out.push_str("\nUnanchored\n");
        for u in &report.unanchored {
            out.push_str(&format!("  {} {}: {}\n", u.kind, u.id, u.label));
        }
    }

    if !report.workflow_runs.is_empty() {
        out.push_str("\nWorkflow runs\n");
        for r in &report.workflow_runs {
            out.push_str(&format!(
                "  {} {}: {}, {} agent(s), sidecar totalTokens (not the cost basis): {}\n",
                r.run_id,
                r.workflow_name.as_deref().unwrap_or("(no name)"),
                r.anchor.map_or_else(
                    || "unanchored".to_owned(),
                    |a| format!("anchored {}", anchor_text(Some(a)))
                ),
                r.agent_count,
                r.sidecar_total_tokens
                    .map_or_else(|| "none".to_owned(), |t| t.to_string()),
            ));
        }
    }
    out
}

const USAGE_HEADERS: [&str; 7] = [
    "requests",
    "input",
    "output",
    "cache_write_5m",
    "cache_write_1h",
    "cache_read",
    "total",
];

fn time(t: DateTime<Utc>) -> String {
    t.to_rfc3339_opts(SecondsFormat::AutoSi, true)
}

/// Milliseconds as `1h02m03s`, `2m03s` or `3s`; sub-second remainders are
/// dropped.
fn duration(ms: u64) -> String {
    let secs = ms / 1000;
    let (h, m, s) = (secs / 3600, (secs / 60) % 60, secs % 60);
    if h > 0 {
        format!("{h}h{m:02}m{s:02}s")
    } else if m > 0 {
        format!("{m}m{s:02}s")
    } else {
        format!("{s}s")
    }
}

fn labelled(label: &str, usage: &UsageSummary) -> Vec<String> {
    let mut row = vec![label.to_owned()];
    row.extend(usage_cells(usage));
    row
}

fn join_state(join: &RunJoin) -> &'static str {
    match join {
        RunJoin::Joined => "joined",
        RunJoin::Missing { .. } => "missing",
        RunJoin::Unjoinable => "unjoinable",
    }
}

/// Renders `rdm cost report`'s human output for `project`'s `report`: the
/// run counts, tokens by model, the buckets, the phases by total tokens,
/// what went unattributed, what was excluded, the runs and any missing
/// sessions.
///
/// Warnings are not included; the caller prints them on stderr.
#[must_use]
pub fn render_cost_report(project: &str, report: &RoadmapCostReport) -> String {
    let mut out = format!("Roadmap {} (project {project})\n", report.roadmap);
    let c = &report.counts;
    if c.runs == 0 {
        out.push_str("No runs recorded for this roadmap.\n");
        return out;
    }
    out.push_str(&format!(
        "Runs: {} ({} joined, {} missing, {} unjoinable; {} open (incomplete))\n",
        c.runs, c.joined, c.missing, c.unjoinable, c.incomplete
    ));

    fn with_first(first: &str) -> Vec<&str> {
        let mut h = vec![first];
        h.extend(USAGE_HEADERS);
        h
    }

    out.push_str("\nTokens by model\n");
    let mut rows: Vec<Vec<String>> = report
        .models
        .iter()
        .map(|m| labelled(&m.model, &m.usage))
        .collect();
    rows.push(labelled("total", &report.totals));
    out.push_str(&table(&with_first("model"), &rows, 1));

    out.push_str("\nBuckets\n");
    let b = &report.buckets;
    let rows = vec![
        labelled("phases", &b.phases),
        labelled("run overhead", &b.overhead),
        labelled("unattributed (runs)", &b.unattributed),
        labelled("unattributed (sessions)", &b.session_unattributed),
        labelled("total", &report.totals),
    ];
    out.push_str(&table(&with_first("bucket"), &rows, 1));

    out.push_str("\nPhases, by total tokens\n");
    if report.phases.is_empty() {
        out.push_str("  (none)\n");
    } else {
        let mut headers = vec!["phase", "attempts", "wall_clock"];
        headers.extend(USAGE_HEADERS);
        let rows: Vec<Vec<String>> = report
            .phases
            .iter()
            .map(|p| {
                let mut row = vec![
                    p.stem.clone(),
                    p.attempts.to_string(),
                    format!(
                        "{}{}",
                        duration(p.wall_clock_ms),
                        if p.has_incomplete_attempt { "*" } else { "" }
                    ),
                ];
                row.extend(usage_cells(&p.usage));
                row
            })
            .collect();
        out.push_str(&table(&headers, &rows, 1));
        if report.phases.iter().any(|p| p.has_incomplete_attempt) {
            out.push_str(
                "  * an attempt never ended: its wall clock is partial and its spend is unattributed\n",
            );
        }
    }

    out.push_str("\nUnattributed in runs\n");
    if report.unattributed.is_empty() {
        out.push_str("  (none)\n");
    } else {
        let rows: Vec<Vec<String>> = report
            .unattributed
            .iter()
            .map(|u| {
                vec![
                    u.run_id.clone(),
                    u.kind.to_string(),
                    u.id.clone(),
                    u.label.clone(),
                    u.cause.to_string(),
                    u.usage.requests.to_string(),
                    u.usage.total.to_string(),
                ]
            })
            .collect();
        out.push_str(&table(
            &["run", "kind", "id", "label", "cause", "requests", "total"],
            &rows,
            5,
        ));
    }

    out.push_str("\nUnattributed in sessions (no anchor or timestamp; counted once per session)\n");
    if report.session_unattributed.is_empty() {
        out.push_str("  (none)\n");
    } else {
        let rows: Vec<Vec<String>> = report
            .session_unattributed
            .iter()
            .map(|u| {
                vec![
                    u.session_uuid.clone(),
                    u.kind.to_string(),
                    u.id.clone(),
                    u.label.clone(),
                    u.cause.to_string(),
                    u.usage.requests.to_string(),
                    u.usage.total.to_string(),
                ]
            })
            .collect();
        out.push_str(&table(
            &[
                "session", "kind", "id", "label", "cause", "requests", "total",
            ],
            &rows,
            5,
        ));
    }

    let e = &report.excluded;
    out.push_str(&format!(
        "\nExcluded (outside this roadmap's runs; not in any total): {} source(s), {} main request(s), {} tokens\n",
        e.sources, e.main_requests, e.usage.total
    ));

    out.push_str("\nRuns\n");
    let rows: Vec<Vec<String>> = report
        .runs
        .iter()
        .map(|r| {
            vec![
                r.id.clone(),
                r.driver.to_string(),
                r.status_label.clone(),
                r.session_uuid.clone().unwrap_or_else(|| "-".to_owned()),
                join_state(&r.join).to_owned(),
                time(r.started),
                r.ended.map_or_else(|| "-".to_owned(), time),
                r.wall_clock_ms.map_or_else(|| "-".to_owned(), duration),
                r.totals.total.to_string(),
            ]
        })
        .collect();
    out.push_str(&table(
        &[
            "id",
            "driver",
            "status",
            "session",
            "join",
            "started",
            "ended",
            "wall_clock",
            "total",
        ],
        &rows,
        7,
    ));

    let missing: Vec<(&str, &str)> = report
        .runs
        .iter()
        .filter_map(|r| match &r.join {
            RunJoin::Missing { reason } => Some((r.id.as_str(), reason.as_str())),
            _ => None,
        })
        .collect();
    if !missing.is_empty() {
        out.push_str("\nMissing sessions\n");
        for (id, reason) in missing {
            out.push_str(&format!("  {id}: {}\n", reason.replace('\n', "\n    ")));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::duration;

    #[test]
    fn durations_render_compactly() {
        assert_eq!(duration(0), "0s");
        assert_eq!(duration(59_999), "59s");
        assert_eq!(duration(90_000), "1m30s");
        assert_eq!(duration(3_723_000), "1h02m03s");
    }
}
