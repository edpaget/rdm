//! JSON and Markdown renderings of a [`Scored`] ratings file.
//!
//! Both hold labels, eras, effort levels, model names and numbers only, never
//! an item or a project's name, so that all of either may be copied into
//! `docs/estimator-history-eval.md`.

use std::fmt::Write as _;

use serde::Serialize;

use super::score::{Coverage, EffortScore, Scored, Side, SizeScore, TargetScore};
use super::stats::{Agreement, Aucs, Estimate};
use super::target::Target;

/// The `instrument` value of a score report.
pub const INSTRUMENT: &str = "rdm-measure estimate-eval score";

/// `x` to four decimals.
#[must_use]
pub fn round4(x: f64) -> f64 {
    // Adding zero turns a negative zero into zero.
    (x * 10_000.0).round() / 10_000.0 + 0.0
}

/// A value with its 95% interval, rounded to four decimals.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Figure {
    /// The value; `null` where it is undefined.
    pub value: Option<f64>,
    /// The interval's lower end; `null` where there is no interval.
    pub low: Option<f64>,
    /// Its upper end.
    pub high: Option<f64>,
}

impl From<Estimate> for Figure {
    fn from(e: Estimate) -> Self {
        Self {
            value: e.value.map(round4),
            low: e.interval.map(|(low, _)| round4(low)),
            high: e.interval.map(|(_, high)| round4(high)),
        }
    }
}

/// Who rated.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct SideReport<'a> {
    estimator_lib_sha256: &'a str,
    models: Vec<&'a str>,
    repeats: usize,
}

impl<'a> SideReport<'a> {
    fn of(side: &'a Side) -> Self {
        Self {
            estimator_lib_sha256: &side.estimator_lib_sha256,
            models: side.models.iter().map(String::as_str).collect(),
            repeats: side.repeats,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
struct AgreementReport {
    items: usize,
    equal_pairs: f64,
    all_equal: f64,
    mean_difference: f64,
}

impl From<Agreement> for AgreementReport {
    fn from(a: Agreement) -> Self {
        Self {
            items: a.items,
            equal_pairs: round4(a.equal_pairs),
            all_equal: round4(a.all_equal),
            mean_difference: round4(a.mean_difference),
        }
    }
}

/// One stratum, all combined, or the items of one effort level.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct RowReport<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    stratum: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    effort: Option<&'a str>,
    items: usize,
    rework: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    ungraded: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    uncompared: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    auc: Option<Figure>,
    #[serde(skip_serializing_if = "Option::is_none")]
    baseline_auc: Option<Figure>,
    #[serde(skip_serializing_if = "Option::is_none")]
    difference: Option<Figure>,
    #[serde(skip_serializing_if = "Option::is_none")]
    rho: Option<Figure>,
    #[serde(skip_serializing_if = "Option::is_none")]
    agreement: Option<AgreementReport>,
}

impl RowReport<'_> {
    fn of(aucs: &Aucs) -> Self {
        Self {
            items: aucs.items,
            rework: aucs.rework,
            auc: Some(aucs.auc.into()),
            baseline_auc: aucs.baseline.map(Figure::from),
            difference: aucs.difference.map(Figure::from),
            ..Self::default()
        }
    }

    fn covering(self, coverage: &Coverage, compared: bool) -> Self {
        Self {
            ungraded: Some(coverage.ungraded),
            uncompared: compared.then_some(coverage.uncompared),
            agreement: coverage.agreement.map(AgreementReport::from),
            ..self
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct SizeReport<'a> {
    stratum: &'a str,
    items: usize,
    rho: Option<f64>,
}

/// The smallest true difference these items would show.
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
struct EffectReport {
    value: Option<f64>,
    /// Whose standard error it is from: that of the combined `difference`, or
    /// that of the combined `auc` when there is nothing to compare with.
    from: &'static str,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct TargetReport<'a> {
    target: Target,
    strata: Vec<RowReport<'a>>,
    combined: RowReport<'a>,
    /// The strata without an AUC, which the combined figures leave out.
    no_auc: &'a [String],
    minimum_detectable: EffectReport,
    effort: Vec<RowReport<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    size: Option<Vec<SizeReport<'a>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    stopped_without_rework: Option<usize>,
}

impl<'a> TargetReport<'a> {
    fn of(score: &'a TargetScore, compared: bool) -> Self {
        let stats = &score.stats;
        let strata = stats.strata.iter().zip(&score.coverage);
        let effort = |e: &'a EffortScore| RowReport {
            effort: Some(e.effort),
            items: e.items,
            rework: e.rework,
            ..RowReport::of(&e.combined)
        };
        let size = |s: &'a SizeScore| SizeReport {
            stratum: &s.stratum,
            items: s.items,
            rho: s.rho.map(round4),
        };
        Self {
            target: score.target,
            strata: strata
                .map(|(s, coverage)| {
                    RowReport {
                        stratum: Some(&s.name),
                        rho: Some(s.rho.into()),
                        ..RowReport::of(&s.aucs)
                    }
                    .covering(coverage, compared)
                })
                .collect(),
            combined: RowReport::of(&stats.combined).covering(&score.overall, compared),
            no_auc: &stats.no_auc,
            minimum_detectable: EffectReport {
                value: stats.minimum_detectable.map(round4),
                from: if stats.combined.difference.is_some() {
                    "difference"
                } else {
                    "auc"
                },
            },
            effort: score.effort.iter().map(effort).collect(),
            size: score.size.as_ref().map(|s| s.iter().map(size).collect()),
            stopped_without_rework: (score.target == Target::Planning)
                .then_some(score.stopped_without_rework),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Report<'a> {
    instrument: &'static str,
    ratings: SideReport<'a>,
    #[serde(skip_serializing_if = "Option::is_none")]
    baseline: Option<SideReport<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    warning: Option<&'static str>,
    targets: Vec<TargetReport<'a>>,
}

impl<'a> Report<'a> {
    fn of(scored: &'a Scored) -> Self {
        let baseline = scored.baseline.as_ref();
        let differ = baseline.is_some_and(|b| b.models != scored.side.models);
        Self {
            instrument: INSTRUMENT,
            ratings: SideReport::of(&scored.side),
            baseline: baseline.map(SideReport::of),
            // Not refused: a rater that is no model differs by design.
            warning: differ.then_some(
                "the two sides were rated by different models, so their difference is not the prompt's alone",
            ),
            targets: scored
                .targets
                .iter()
                .map(|t| TargetReport::of(t, baseline.is_some()))
                .collect(),
        }
    }
}

/// Pretty JSON with the struct field order (stable across runs).
///
/// # Errors
///
/// When serialization fails.
pub fn render_json(scored: &Scored) -> Result<String, String> {
    serde_json::to_string_pretty(&Report::of(scored))
        .map(|s| s + "\n")
        .map_err(|e| e.to_string())
}

const NONE: &str = "n/a";

fn number(v: Option<f64>) -> String {
    v.map_or_else(|| NONE.to_owned(), |x| format!("{x:.4}"))
}

fn figure(f: Option<Figure>) -> String {
    match f {
        Some(Figure {
            value: Some(value),
            low: Some(low),
            high: Some(high),
        }) => format!("{value:.4} [{low:.4}, {high:.4}]"),
        Some(Figure {
            value: Some(value), ..
        }) => format!("{value:.4} [{NONE}]"),
        _ => NONE.to_owned(),
    }
}

fn table(out: &mut String, header: &[&str], rows: impl Iterator<Item = Vec<String>>) {
    let _ = writeln!(out, "| {} |", header.join(" | "));
    let _ = writeln!(out, "|{}", "---|".repeat(header.len()));
    for row in rows {
        let _ = writeln!(out, "| {} |", row.join(" | "));
    }
    out.push('\n');
}

fn aucs(row: &RowReport, compared: bool) -> Vec<String> {
    let mut cells = vec![figure(row.auc)];
    if compared {
        cells.extend([figure(row.baseline_auc), figure(row.difference)]);
    }
    cells
}

fn target_section(out: &mut String, t: &TargetReport, compared: bool) {
    let _ = writeln!(out, "### {}\n", t.target);
    let auc_columns: &[&str] = if compared {
        &["AUC", "Baseline AUC", "Difference"]
    } else {
        &["AUC"]
    };
    let mut header = vec!["Stratum", "Items", "Rework", "Ungraded"];
    if compared {
        header.push("Uncompared");
    }
    header.extend(auc_columns);
    header.extend(["Rho", "Equal pairs", "All equal", "Levels apart"]);
    let row = |r: &RowReport| {
        let mut cells = vec![
            r.stratum.unwrap_or("combined").to_owned(),
            r.items.to_string(),
            r.rework.to_string(),
        ];
        cells.extend(
            [r.ungraded, r.uncompared]
                .iter()
                .flatten()
                .map(usize::to_string),
        );
        cells.extend(aucs(r, compared));
        cells.push(match r.stratum {
            Some(_) => figure(r.rho),
            None => "-".to_owned(),
        });
        let of = |f: &dyn Fn(AgreementReport) -> f64| number(r.agreement.map(f));
        cells.extend([
            of(&|a| a.equal_pairs),
            of(&|a| a.all_equal),
            of(&|a| a.mean_difference),
        ]);
        cells
    };
    table(out, &header, t.strata.iter().chain([&t.combined]).map(row));

    if !t.no_auc.is_empty() {
        let _ = writeln!(
            out,
            "Without an AUC, and not in the combined figures: {}.\n",
            t.no_auc.join(", ")
        );
    }
    let _ = writeln!(
        out,
        "Minimum detectable difference: {}, from the standard error of {}.\n",
        number(t.minimum_detectable.value),
        if t.minimum_detectable.from == "auc" {
            "the combined AUC"
        } else {
            "the combined difference"
        }
    );
    if let Some(n) = t.stopped_without_rework {
        let _ = writeln!(
            out,
            "Planning parked or escalated without rework, and counted as clean: {n}.\n"
        );
    }

    let mut header = vec!["Effort", "Items", "Rework"];
    header.extend(auc_columns);
    let row = |r: &RowReport| {
        let effort = r.effort.unwrap_or_default().to_owned();
        let mut cells = vec![effort, r.items.to_string(), r.rework.to_string()];
        cells.extend(aucs(r, compared));
        cells
    };
    table(out, &header, t.effort.iter().map(row));

    if let Some(size) = &t.size {
        let row = |s: &SizeReport| vec![s.stratum.to_owned(), s.items.to_string(), number(s.rho)];
        let header = ["Stratum", "Items with a size", "Rho(size, peak context)"];
        table(out, &header, size.iter().map(row));
    }
}

fn side_line(out: &mut String, name: &str, side: &SideReport) {
    let _ = writeln!(
        out,
        "{name}: {} repeat(s), by {}.\n",
        side.repeats,
        if side.models.is_empty() {
            "an unnamed rater".to_owned()
        } else {
            side.models.join(", ")
        }
    );
}

/// The Markdown rendering: who rated, then a section for each target.
#[must_use]
pub fn render_markdown(scored: &Scored) -> String {
    let report = Report::of(scored);
    let mut out = String::new();
    side_line(&mut out, "Ratings", &report.ratings);
    if let Some(baseline) = &report.baseline {
        side_line(&mut out, "Baseline", baseline);
    }
    if let Some(warning) = report.warning {
        let _ = writeln!(out, "Warning: {warning}.\n");
    }
    for t in &report.targets {
        target_section(&mut out, t, report.baseline.is_some());
    }
    out.truncate(out.trim_end().len());
    out.push('\n');
    out
}
