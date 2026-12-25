//! JSON and Markdown renderings of a [`ScoreReport`].
//!
//! The Markdown rendering is the one `docs/estimator-history-eval.md`'s
//! baseline section is pasted from, so the doc and the golden JSON come from
//! one scoring run.

use std::fmt::Write as _;

use super::score::{EraScore, ScoreReport, TailEntry};

/// Pretty JSON with the struct field order (stable across runs).
///
/// # Errors
///
/// When serialization fails.
pub fn render_json(report: &ScoreReport) -> Result<String, String> {
    serde_json::to_string_pretty(report)
        .map(|s| s + "\n")
        .map_err(|e| e.to_string())
}

fn opt_f(v: Option<f64>) -> String {
    v.map_or_else(|| "n/a".to_owned(), |x| format!("{x:.4}"))
}

fn tail_table(out: &mut String, rows: &[TailEntry]) {
    if rows.is_empty() {
        out.push_str("_None._\n\n");
        return;
    }
    out.push_str(
        "| Project | Item | Rating | Recorded | Burden | Plan CR | Code CR | Bounces | Parks | Escalations |\n\
         |---|---|---|---|---|---|---|---|---|---|\n",
    );
    for t in rows {
        let o = &t.outcome;
        let _ = writeln!(
            out,
            "| {} | `{}` — {} | {} | {} | {} | {} | {} | {} | {} | {} |",
            t.project,
            t.id,
            t.title.replace('|', "\\|"),
            t.rating,
            t.recorded_difficulty.as_deref().unwrap_or("-"),
            t.burden,
            o.plan_changes_requested,
            o.code_changes_requested,
            o.review_bounces,
            o.parks,
            o.escalations,
        );
    }
    out.push('\n');
}

fn era_row(out: &mut String, e: &EraScore) {
    let _ = writeln!(
        out,
        "| {} | {} | {} | {} | {} ({}) | {} ({}) | {} |",
        e.era,
        e.n_rated,
        e.n_ungraded,
        opt_f(e.rho_burden),
        opt_f(e.reference_rho_burden),
        e.n_reference,
        opt_f(e.rho_tokens),
        e.n_tokens,
        e.p75_burden
            .map_or_else(|| "n/a".to_owned(), |p| p.to_string()),
    );
}

/// The Markdown rendering: a per-era table, then each era's misrated tails.
#[must_use]
pub fn render_markdown(report: &ScoreReport) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "Ratings: {} ({} with no corpus item).\n",
        report.n_ratings,
        report.unmatched_ratings.len()
    );
    out.push_str(
        "| Era | n rated | n ungraded | rho(rating, burden) | reference rho(recorded, burden) (n) | rho(rating, tokens) (n) | P75 burden |\n\
         |---|---|---|---|---|---|---|\n",
    );
    for e in &report.eras {
        era_row(&mut out, e);
    }
    out.push('\n');
    for e in &report.eras {
        let _ = writeln!(
            out,
            "#### {}: underrated (rated trivial/easy, burden >= P75)\n",
            e.era
        );
        tail_table(&mut out, &e.underrated);
        let _ = writeln!(out, "#### {}: overrated (rated hard, zero burden)\n", e.era);
        tail_table(&mut out, &e.overrated);
    }
    out
}
