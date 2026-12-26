//! How the run and cost commands describe their output: the views of every
//! `rdm run …` and `rdm cost …` command ([`view`]), and the status label
//! the cost report shares.
//!
//! Pure functions — no I/O. Each view is built in the host's shared
//! rendering vocabulary ([`rdm_host::View`]) from the operation's JSON
//! output, which the CLI renders as text or Markdown.

use crate::model::Run;

/// The run's status as listings render it: an incomplete (still `open`)
/// run reads `open (incomplete)`, a finished run its bare status.
///
/// The label rule the cost report shares with the run views.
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
///     session_uuids: vec![],
///     args: None,
///     status: RunStatus::Open,
///     started: rdm_kernel::Timestamp::now(),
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

/// The run and cost commands' views, in the shared rendering vocabulary:
/// what `rdm run …` and `rdm cost …` print in their text and Markdown
/// formats, built from the operations' JSON output.
pub mod view {
    use std::collections::HashSet;

    use rdm_extkit::with_contributed_fields;
    use rdm_host::View;
    use rdm_kernel::Timestamp;
    use serde::Deserialize;
    use serde_json::Value;

    /// A run, as far as its views read it.
    #[derive(Deserialize)]
    struct Run {
        id: String,
        driver: String,
        #[serde(default)]
        roadmap: Option<String>,
        #[serde(default)]
        task: Option<String>,
        #[serde(default)]
        args: Option<String>,
        status: String,
        started: Timestamp,
        #[serde(default)]
        ended: Option<Timestamp>,
        #[serde(default)]
        stop_reason: Option<String>,
        complete: bool,
        #[serde(default)]
        units: Vec<Unit>,
    }

    /// One unit entry of a run.
    #[derive(Deserialize)]
    struct Unit {
        unit: String,
        attempt: u32,
        started: Timestamp,
        #[serde(default)]
        ended: Option<Timestamp>,
        #[serde(default)]
        outcome: Option<String>,
        complete: bool,
        #[serde(default)]
        rounds: Vec<Round>,
    }

    /// One round entry of a unit.
    #[derive(Deserialize)]
    struct Round {
        step: String,
        model: String,
        effort: String,
        round: u32,
        #[serde(default)]
        provider: Option<String>,
    }

    impl Run {
        fn target(&self) -> String {
            match (&self.roadmap, &self.task) {
                (Some(roadmap), _) => format!("roadmap/{roadmap}"),
                (None, Some(task)) => format!("task/{task}"),
                (None, None) => String::new(),
            }
        }

        /// The status as a listing reads it: an incomplete run is labelled.
        fn status_label(&self) -> String {
            if self.complete {
                self.status.clone()
            } else {
                format!("{} (incomplete)", self.status)
            }
        }
    }

    impl Round {
        fn line(&self) -> String {
            let mut line = format!(
                "round {} {}: {} @ {}",
                self.round, self.step, self.model, self.effort
            );
            if let Some(provider) = &self.provider {
                line.push_str(&format!(" (provider: {provider})"));
            }
            line
        }
    }

    /// A run timestamp, RFC 3339 to the millisecond.
    fn time(at: Timestamp) -> String {
        format!("{at:.3}")
    }

    fn run(output: &Value) -> Result<Run, serde_json::Error> {
        serde_json::from_value(output.clone())
    }

    /// The sessions a run names, in its JSON or in a cost report's: each
    /// once, whichever key names it, as `Run::sessions` has them.
    fn sessions(run: &Value) -> Vec<&str> {
        let noted = run["session_uuids"].as_array().into_iter().flatten();
        let mut seen = HashSet::new();
        std::iter::once(&run["session_uuid"])
            .chain(noted)
            .filter_map(Value::as_str)
            .filter(|id| seen.insert(*id))
            .collect()
    }

    /// `run.record`: the bare id, so `id=$(rdm run record …)` captures it.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` is not a run.
    pub fn record(output: &Value) -> Result<View, serde_json::Error> {
        Ok(View::new().paragraph(run(output)?.id))
    }

    /// `run.unit-start`: the unit it started, the last of the run's.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` is not a run.
    pub fn unit_start(output: &Value) -> Result<View, serde_json::Error> {
        let run = run(output)?;
        Ok(match run.units.last() {
            Some(unit) => View::new().paragraph(format!(
                "Started {} (attempt {}) in run {}",
                unit.unit, unit.attempt, run.id
            )),
            None => View::new(),
        })
    }

    /// `run.unit-end`: the unit it ended, the one that ended last.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` is not a run.
    pub fn unit_end(output: &Value) -> Result<View, serde_json::Error> {
        let run = run(output)?;
        let ended = run
            .units
            .iter()
            .filter(|unit| unit.ended.is_some())
            .max_by_key(|unit| unit.ended);
        Ok(match ended {
            Some(unit) => View::new().paragraph(format!(
                "Ended {} (attempt {}): {}",
                unit.unit,
                unit.attempt,
                unit.outcome.as_deref().unwrap_or("(no outcome)")
            )),
            None => View::new(),
        })
    }

    /// `run.round`: the round it recorded, the last of the open unit's.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` is not a run.
    pub fn round(output: &Value) -> Result<View, serde_json::Error> {
        let run = run(output)?;
        let recorded = run
            .units
            .iter()
            .find(|unit| !unit.complete)
            .and_then(|unit| unit.rounds.last().map(|round| (unit, round)));
        Ok(match recorded {
            Some((unit, round)) => View::new().paragraph(format!(
                "Recorded {} round {} ({} @ {}) on {} (attempt {}) in run {}",
                round.step, round.round, round.model, round.effort, unit.unit, unit.attempt, run.id
            )),
            None => View::new(),
        })
    }

    /// `run.close`: the run it closed, and how.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` is not a run.
    pub fn close(output: &Value) -> Result<View, serde_json::Error> {
        let run = run(output)?;
        Ok(View::new().paragraph(format!("Closed run {} ({})", run.id, run.status)))
    }

    /// `run.list`: a table of the runs, an open one labelled incomplete.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` is not a list of runs.
    pub fn list(output: &Value) -> Result<View, serde_json::Error> {
        let runs: Vec<Run> = serde_json::from_value(output.clone())?;
        let columns = ["Id", "Driver", "Target", "Status", "Started", "Units"];
        Ok(View::new().table(
            columns.iter().map(ToString::to_string).collect(),
            runs.iter()
                .map(|run| {
                    vec![
                        run.id.clone(),
                        run.driver.clone(),
                        run.target(),
                        run.status_label(),
                        time(run.started),
                        run.units.len().to_string(),
                    ]
                })
                .collect(),
            Some("No runs.".to_string()),
        ))
    }

    /// `run.show`: the run's fields, then a table of its units with their
    /// rounds.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` is not a run.
    pub fn show(output: &Value) -> Result<View, serde_json::Error> {
        let run = run(output)?;
        let status = if run.complete {
            run.status.clone()
        } else {
            format!("{} — incomplete (never closed)", run.status)
        };
        let mut fields = vec![
            ("Driver", run.driver.clone()),
            ("Target", run.target()),
            match sessions(output)[..] {
                [] => ("Session", "none (cannot be joined to spend)".to_string()),
                [one] => ("Session", one.to_string()),
                ref several => ("Sessions", several.len().to_string()),
            },
        ];
        if let Some(args) = &run.args {
            fields.push(("Args", args.clone()));
        }
        fields.push(("Status", status));
        fields.push(("Started", time(run.started)));
        if let Some(ended) = run.ended {
            fields.push(("Ended", time(ended)));
        }
        if let Some(reason) = &run.stop_reason {
            fields.push(("Stop reason", reason.clone()));
        }
        let columns = ["Unit", "Started", "Ended", "Outcome", "Rounds"];
        let rows = run
            .units
            .iter()
            .map(|unit| {
                let (ended, outcome) = match unit.ended {
                    Some(ended) => (
                        time(ended),
                        unit.outcome
                            .clone()
                            .unwrap_or_else(|| "(no outcome)".to_string()),
                    ),
                    None => (String::new(), "incomplete".to_string()),
                };
                let rounds: Vec<String> = unit.rounds.iter().map(Round::line).collect();
                vec![
                    format!("{} (attempt {})", unit.unit, unit.attempt),
                    time(unit.started),
                    ended,
                    outcome,
                    rounds.join("; "),
                ]
            })
            .collect();
        Ok(View::new()
            .heading(1, format!("Run {}", run.id))
            .fields(with_contributed_fields(fields, output))
            .table(
                columns.iter().map(ToString::to_string).collect(),
                rows,
                Some("No units.".to_string()),
            ))
    }

    /// The token-class columns of a usage summary, after the label.
    const USAGE: [&str; 7] = [
        "requests",
        "input",
        "output",
        "cache_write_5m",
        "cache_write_1h",
        "cache_read",
        "total",
    ];

    /// `value[key]` as text: a string bare, a number as written, nothing
    /// for null or absent.
    fn text(value: &Value, key: &str) -> String {
        match &value[key] {
            Value::String(text) => text.clone(),
            Value::Null => String::new(),
            other => other.to_string(),
        }
    }

    /// `value[key]` as text, `-` when null or absent.
    fn or_dash(value: &Value, key: &str) -> String {
        match text(value, key) {
            text if text.is_empty() => "-".to_string(),
            text => text,
        }
    }

    /// A usage summary's cells, in [`USAGE`] order.
    fn usage(summary: &Value) -> Vec<String> {
        USAGE.iter().map(|key| text(summary, key)).collect()
    }

    /// `label`'s row of a usage table.
    fn labelled(label: &str, summary: &Value) -> Vec<String> {
        std::iter::once(label.to_string())
            .chain(usage(summary))
            .collect()
    }

    /// The columns of a usage table whose first column is `first`.
    fn usage_columns(first: &[&str]) -> Vec<String> {
        first
            .iter()
            .chain(USAGE.iter())
            .map(ToString::to_string)
            .collect()
    }

    /// `value[key]` as an array, empty when absent.
    fn items<'a>(value: &'a Value, key: &str) -> &'a [Value] {
        value[key].as_array().map_or(&[], Vec::as_slice)
    }

    /// Milliseconds as `1h02m03s`, `2m03s` or `3s`.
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

    /// A model table: one row per model, then the total.
    fn models(view: View, report: &Value) -> View {
        let mut rows: Vec<Vec<String>> = items(report, "models")
            .iter()
            .map(|row| labelled(&text(row, "model"), row))
            .collect();
        rows.push(labelled("total", &report["totals"]));
        view.heading(2, "Tokens by model")
            .table(usage_columns(&["model"]), rows, None)
    }

    /// The report's `warnings`, under a heading, when it has any.
    fn warnings(view: View, report: &Value) -> View {
        let warnings: Vec<String> = items(report, "warnings")
            .iter()
            .filter_map(|warning| warning.as_str().map(ToString::to_string))
            .collect();
        if warnings.is_empty() {
            view
        } else {
            view.heading(2, "Warnings").list(warnings)
        }
    }

    /// `cost.session`: the session (or Workflow run), tokens by model, the
    /// spend sources, any unanchored entries and Workflow runs, then the
    /// report's warnings.
    ///
    /// # Errors
    ///
    /// Never: every value reads as text. The signature matches the other
    /// views.
    pub fn session_cost(report: &Value) -> Result<View, serde_json::Error> {
        let scope = match text(&report["scope"], "kind").as_str() {
            "workflow_run" => format!("Workflow run {}", text(&report["scope"], "run_id")),
            _ => "whole session".to_string(),
        };
        let mut view = View::new()
            .heading(
                1,
                format!(
                    "Session {} (project {})",
                    text(report, "session_id"),
                    text(report, "project_slug")
                ),
            )
            .fields(vec![("Scope", scope)]);
        view = models(view, report);
        let sources = items(report, "sources")
            .iter()
            .map(|source| {
                let label = match text(source, "agent_type") {
                    kind if kind.is_empty() => text(source, "label"),
                    kind => format!("{} [{kind}]", text(source, "label")),
                };
                let mut flags = Vec::new();
                if source["errored"].as_bool() == Some(true) {
                    flags.push("errored".to_string());
                }
                if source["cached"].as_bool() == Some(true) {
                    flags.push("cached".to_string());
                }
                if let Some(dropped) = source["duplicates_dropped"].as_u64().filter(|n| *n > 0) {
                    flags.push(format!("{dropped} dup dropped"));
                }
                let anchor = match text(source, "anchor") {
                    anchor if anchor.is_empty() => "unanchored".to_string(),
                    anchor => anchor,
                };
                vec![
                    text(source, "kind"),
                    text(source, "id"),
                    label,
                    anchor,
                    if flags.is_empty() {
                        "-".to_string()
                    } else {
                        flags.join(",")
                    },
                    text(&source["totals"], "requests"),
                    text(&source["totals"], "total"),
                ]
            })
            .collect();
        let columns = [
            "kind", "id", "label", "anchor", "flags", "requests", "total",
        ];
        view = view.heading(2, "Sources").table(
            columns.iter().map(ToString::to_string).collect(),
            sources,
            Some("(none)".to_string()),
        );
        let unanchored: Vec<String> = items(report, "unanchored")
            .iter()
            .map(|entry| {
                format!(
                    "{} {}: {}",
                    text(entry, "kind"),
                    text(entry, "id"),
                    text(entry, "label")
                )
            })
            .collect();
        if !unanchored.is_empty() {
            view = view.heading(2, "Unanchored").list(unanchored);
        }
        let runs: Vec<String> = items(report, "workflow_runs")
            .iter()
            .map(|run| {
                let anchor = match text(run, "anchor") {
                    anchor if anchor.is_empty() => "unanchored".to_string(),
                    anchor => format!("anchored {anchor}"),
                };
                let name = match text(run, "workflow_name") {
                    name if name.is_empty() => "(no name)".to_string(),
                    name => name,
                };
                let sidecar = match text(run, "sidecar_total_tokens") {
                    tokens if tokens.is_empty() => "none".to_string(),
                    tokens => tokens,
                };
                format!(
                    "{} {name}: {anchor}, {} agent(s), sidecar totalTokens (not the cost basis): \
                     {sidecar}",
                    text(run, "run_id"),
                    text(run, "agent_count"),
                )
            })
            .collect();
        if !runs.is_empty() {
            view = view.heading(2, "Workflow runs").list(runs);
        }
        Ok(warnings(view, report))
    }

    /// An unattributed item's cause, as its tagged JSON reads.
    fn cause(cause: &Value) -> String {
        match text(cause, "kind").as_str() {
            "unit-incomplete" => format!(
                "unit-incomplete ({} attempt {})",
                text(cause, "unit"),
                text(cause, "attempt")
            ),
            other => other.to_string(),
        }
    }

    /// The unattributed items of `key`, labelled by their `first` column.
    fn unattributed(
        report: &Value,
        key: &str,
        first: (&str, &str),
    ) -> (Vec<String>, Vec<Vec<String>>) {
        let columns = [first.0, "kind", "id", "label", "cause", "requests", "total"];
        let rows = items(report, key)
            .iter()
            .map(|item| {
                vec![
                    text(item, first.1),
                    text(item, "kind"),
                    text(item, "id"),
                    text(item, "label"),
                    cause(&item["cause"]),
                    text(&item["usage"], "requests"),
                    text(&item["usage"], "total"),
                ]
            })
            .collect();
        (columns.iter().map(ToString::to_string).collect(), rows)
    }

    /// Why `run` of a cost report was not counted, in whole or in part;
    /// `None` when it was.
    fn not_counted(run: &Value) -> Option<String> {
        let join = &run["join"];
        match text(join, "state").as_str() {
            "missing" => Some(text(join, "reason")),
            "unjoinable" => Some("it names no session".to_string()),
            "partial" => {
                let missing = items(join, "missing");
                let named: Vec<String> = missing
                    .iter()
                    .map(|session| {
                        format!(
                            "{} ({})",
                            text(session, "session_uuid"),
                            text(session, "reason")
                        )
                    })
                    .collect();
                Some(format!(
                    "{} of its {} sessions: {}",
                    missing.len(),
                    sessions(run).len(),
                    named.join(", ")
                ))
            }
            _ => None,
        }
    }

    /// What is known of a session that the report could not read.
    const NO_TRANSCRIPT: &str = "A session has no transcript here if another agent than Claude \
                                 Code ran in it, or if the transcript was deleted or is on \
                                 another computer. A run through pi can also name a session that \
                                 was only used before the run.";

    /// `cost.report`: the run counts, tokens by model, the buckets, the
    /// phases by total tokens, what went unattributed, what was excluded,
    /// the runs, those that were not counted, in whole or in part, then the
    /// report's warnings.
    ///
    /// # Errors
    ///
    /// Never: every value reads as text. The signature matches the other
    /// views.
    pub fn cost_report(report: &Value) -> Result<View, serde_json::Error> {
        let mut view = View::new().heading(
            1,
            format!(
                "Roadmap {} (project {})",
                text(report, "roadmap"),
                text(report, "project")
            ),
        );
        let counts = &report["counts"];
        if counts["runs"].as_u64().unwrap_or(0) == 0 {
            view = view.paragraph("No runs recorded for this roadmap.");
            return Ok(warnings(view, report));
        }
        let partial = match counts["partial"].as_u64() {
            Some(partial) => format!("{partial} partial, "),
            None => String::new(),
        };
        view = view.fields(vec![(
            "Runs",
            format!(
                "{} ({} joined, {partial}{} missing, {} unjoinable; {} open (incomplete))",
                text(counts, "runs"),
                text(counts, "joined"),
                text(counts, "missing"),
                text(counts, "unjoinable"),
                text(counts, "incomplete")
            ),
        )]);
        view = models(view, report);
        let buckets = &report["buckets"];
        view = view.heading(2, "Buckets").table(
            usage_columns(&["bucket"]),
            vec![
                labelled("phases", &buckets["phases"]),
                labelled("run overhead", &buckets["overhead"]),
                labelled("unattributed (runs)", &buckets["unattributed"]),
                labelled("unattributed (sessions)", &buckets["session_unattributed"]),
                labelled("total", &report["totals"]),
            ],
            None,
        );
        let phases = items(report, "phases");
        let rows = phases
            .iter()
            .map(|phase| {
                let incomplete = phase["has_incomplete_attempt"].as_bool() == Some(true);
                let wall = duration(phase["wall_clock_ms"].as_u64().unwrap_or(0));
                std::iter::once(text(phase, "stem"))
                    .chain([
                        text(phase, "attempts"),
                        format!("{wall}{}", if incomplete { "*" } else { "" }),
                    ])
                    .chain(usage(&phase["usage"]))
                    .collect()
            })
            .collect();
        view = view.heading(2, "Phases, by total tokens").table(
            usage_columns(&["phase", "attempts", "wall_clock"]),
            rows,
            Some("(none)".to_string()),
        );
        if phases
            .iter()
            .any(|phase| phase["has_incomplete_attempt"].as_bool() == Some(true))
        {
            view = view.paragraph(
                "* an attempt never ended: its wall clock is partial and its spend is unattributed",
            );
        }
        let (columns, rows) = unattributed(report, "unattributed", ("run", "run_id"));
        view = view.heading(2, "Unattributed in runs").table(
            columns,
            rows,
            Some("(none)".to_string()),
        );
        let (columns, rows) =
            unattributed(report, "session_unattributed", ("session", "session_uuid"));
        view = view
            .heading(
                2,
                "Unattributed in sessions (no anchor or timestamp; counted once per session)",
            )
            .table(columns, rows, Some("(none)".to_string()));
        let excluded = &report["excluded"];
        view = view.heading(2, "Excluded").paragraph(format!(
            "Outside this roadmap's runs; not in any total: {} source(s), {} main request(s), {} \
             tokens",
            text(excluded, "sources"),
            text(excluded, "main_requests"),
            text(&excluded["usage"], "total")
        ));
        let runs = items(report, "runs");
        let columns = [
            "id",
            "driver",
            "status",
            "session",
            "join",
            "started",
            "ended",
            "wall_clock",
            "total",
        ];
        let rows = runs
            .iter()
            .map(|run| {
                let state = text(&run["join"], "state");
                let total = match state.as_str() {
                    // Not `0`, which would say that the run cost nothing.
                    "missing" | "unjoinable" => "not counted".to_string(),
                    _ => text(&run["totals"], "total"),
                };
                vec![
                    text(run, "id"),
                    text(run, "driver"),
                    text(run, "status_label"),
                    match sessions(run)[..] {
                        [] => "-".to_string(),
                        [one] => one.to_string(),
                        ref several => format!("{} sessions", several.len()),
                    },
                    state,
                    text(run, "started"),
                    or_dash(run, "ended"),
                    run["wall_clock_ms"]
                        .as_u64()
                        .map_or_else(|| "-".to_string(), duration),
                    total,
                ]
            })
            .collect();
        view = view.heading(2, "Runs").table(
            columns.iter().map(ToString::to_string).collect(),
            rows,
            None,
        );
        let lines: Vec<String> = runs
            .iter()
            .filter_map(|run| Some(format!("{}: {}", text(run, "id"), not_counted(run)?)))
            .collect();
        if !lines.is_empty() {
            view = view
                .heading(2, "Not counted")
                .list(lines)
                .paragraph(NO_TRANSCRIPT);
        }
        Ok(warnings(view, report))
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use serde_json::json;

        fn run_output(complete: bool) -> Value {
            json!({
                "id": "r1",
                "project": "p",
                "driver": "autopilot",
                "roadmap": "alpha",
                "status": if complete { "closed" } else { "open" },
                "started": "2026-09-24T15:30:12.345Z",
                "complete": complete,
                "units": [
                    {
                        "unit": "one",
                        "attempt": 1,
                        "started": "2026-09-24T15:31:00Z",
                        "ended": "2026-09-24T15:40:00Z",
                        "outcome": "reviewed",
                        "complete": true,
                        "rounds": []
                    },
                    {
                        "unit": "one",
                        "attempt": 2,
                        "started": "2026-09-24T15:41:00Z",
                        "complete": false,
                        "rounds": [
                            { "step": "implement", "model": "opus", "effort": "high", "round": 0 }
                        ]
                    }
                ]
            })
        }

        fn text_of(view: &View) -> String {
            view.text(&rdm_host::NoSpell)
        }

        #[test]
        fn a_recorded_run_prints_its_bare_id() {
            assert_eq!(text_of(&record(&run_output(false)).unwrap()), "r1\n");
        }

        #[test]
        fn each_mutation_names_what_it_did() {
            let open = run_output(false);
            assert_eq!(
                text_of(&unit_start(&open).unwrap()),
                "Started one (attempt 2) in run r1\n"
            );
            assert_eq!(
                text_of(&unit_end(&open).unwrap()),
                "Ended one (attempt 1): reviewed\n"
            );
            assert_eq!(
                text_of(&round(&open).unwrap()),
                "Recorded implement round 0 (opus @ high) on one (attempt 2) in run r1\n"
            );
            assert_eq!(
                text_of(&close(&run_output(true)).unwrap()),
                "Closed run r1 (closed)\n"
            );
        }

        #[test]
        fn a_listing_labels_an_open_run_incomplete_and_an_empty_one_says_so() {
            let listed = text_of(&list(&json!([run_output(false)])).unwrap());
            assert!(listed.contains("open (incomplete)"), "{listed}");
            assert!(listed.contains("roadmap/alpha"), "{listed}");
            assert_eq!(text_of(&list(&json!([])).unwrap()), "No runs.\n");
        }

        #[test]
        fn a_shown_run_has_a_row_for_a_contributed_field() {
            let mut output = run_output(true);
            output["contributed"] = json!([{ "extension": "acme-dag", "field": "acme_weight", "value": 3, "problems": [{ "pointer": "", "problem": "too light" }] }]);
            let shown = show(&output).unwrap().text(&rdm_host::NoSpell);
            assert!(
                shown.contains("\nacme_weight (acme-dag): 3 (invalid: too light)\n"),
                "{shown}"
            );
        }

        #[test]
        fn a_shown_run_lists_its_units_with_their_rounds() {
            let shown = text_of(&show(&run_output(false)).unwrap());
            assert!(
                shown.contains("Status: open — incomplete (never closed)"),
                "{shown}"
            );
            assert!(
                shown.contains("Session: none (cannot be joined to spend)"),
                "{shown}"
            );
            assert!(shown.contains("round 0 implement: opus @ high"), "{shown}");
            assert!(shown.contains("one (attempt 2)"), "{shown}");
        }

        #[test]
        fn a_shown_run_names_its_session_or_counts_several() {
            let shown = |uuid: Value, uuids: Value| {
                let mut run = run_output(true);
                run["session_uuid"] = uuid;
                run["session_uuids"] = uuids;
                text_of(&show(&run).unwrap())
            };
            let recorded = shown(json!("s1"), Value::Null);
            assert!(recorded.contains("\nSession: s1\n"), "{recorded}");
            let noted = shown(Value::Null, json!(["s2"]));
            assert!(noted.contains("\nSession: s2\n"), "{noted}");
            let several = shown(json!("s1"), json!(["s2", "s1", "s3"]));
            assert!(several.contains("\nSessions: 3\n"), "{several}");
        }

        #[test]
        fn a_run_prints_its_times_cut_to_the_millisecond() {
            let run = json!({
                "id": "r1",
                "driver": "autopilot",
                "roadmap": "alpha",
                "status": "closed",
                "started": "2026-09-24T15:30:12Z",
                "ended": "2026-09-24T16:30:12.999999Z",
                "complete": true,
                "units": [{
                    "unit": "one",
                    "attempt": 1,
                    "started": "2026-09-24T15:31:00.120Z",
                    "ended": "2026-09-24T15:40:00.123900Z",
                    "outcome": "reviewed",
                    "complete": true
                }]
            });
            let shown = text_of(&show(&run).unwrap());
            for time in [
                "Started: 2026-09-24T15:30:12.000Z\n",
                "Ended: 2026-09-24T16:30:12.999Z\n",
                "2026-09-24T15:31:00.120Z ",
                "2026-09-24T15:40:00.123Z ",
            ] {
                assert!(shown.contains(time), "{time:?} in {shown}");
            }
            let listed = text_of(&list(&json!([run])).unwrap());
            assert!(listed.contains("2026-09-24T15:30:12.000Z "), "{listed}");
        }

        #[test]
        fn a_report_with_no_runs_says_so_and_prints_its_warnings() {
            let report = json!({
                "project": "p",
                "roadmap": "alpha",
                "counts": { "runs": 0 },
                "warnings": ["something odd"]
            });
            let printed = text_of(&cost_report(&report).unwrap());
            assert!(
                printed.contains("No runs recorded for this roadmap."),
                "{printed}"
            );
            assert!(printed.contains("something odd"), "{printed}");
        }

        #[test]
        fn durations_render_compactly() {
            assert_eq!(duration(0), "0s");
            assert_eq!(duration(59_999), "59s");
            assert_eq!(duration(90_000), "1m30s");
            assert_eq!(duration(3_723_000), "1h02m03s");
        }
    }
}
