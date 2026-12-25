//! The report of a fit, in Markdown. It holds labels, eras, model names and
//! numbers, never an item or a project's name.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use super::{Census, FitError, Fitted, MIN_PER_KIND};
use crate::measure::estimate_history::formula::{ScorerId, Scores};
use crate::measure::estimate_history::report::{figure, number, table};
use crate::measure::estimate_history::scores::Figures;
use crate::measure::estimate_history::stats::{Figure, StrataStats};
use crate::measure::estimate_history::target::Target;
use crate::measure::refuter_agreement::paired::std_dev;

/// What there is to say of one target.
#[derive(Debug)]
pub struct Section {
    /// Its dev items.
    pub census: Census,
    /// How the scoring went, when there was any.
    pub scored: Option<Scored>,
    /// The fit; `None` before there was one, else why there is none.
    pub fitted: Result<Option<Fitted>, FitError>,
    /// How well the levels rank the items that were held back.
    pub out_of_fold: Option<StrataStats>,
    /// The same for the difficulty before it is cut into levels.
    pub uncut: Option<StrataStats>,
    /// The comparison with the difficulty that items carried.
    pub recorded: Option<Recorded>,
}

/// The scoring of the items to fit on.
#[derive(Debug)]
pub struct Scored {
    /// The items.
    pub items: usize,
    /// What the scorer took.
    pub figures: Figures,
    /// The scores.
    pub scores: Vec<Scores>,
}

/// The formula beside the difficulty that held-out items of new projects
/// carried.
#[derive(Debug)]
pub struct Recorded {
    /// The items.
    pub items: usize,
    /// The formula's figures, with the carried difficulty as the baseline.
    pub stats: StrataStats,
}

/// The report.
#[derive(Debug)]
pub struct Report {
    /// The scorer; `None` when none was asked.
    pub scorer: Option<ScorerId>,
    /// The seed of the folds.
    pub seed: u64,
    /// The calls made, those of them that failed, and those that the scores
    /// file spared; `None` when nothing was scored.
    pub run: Option<(usize, usize, usize)>,
    /// Whether the comparison with the carried difficulty was asked for.
    pub compared: bool,
    /// A section for each target.
    pub sections: BTreeMap<Target, Section>,
}

impl Report {
    /// The text.
    #[must_use]
    pub fn render(&self) -> String {
        let mut out = "# Fit of the estimator's formula\n\n".to_owned();
        if let Some(id) = &self.scorer {
            let _ = writeln!(out, "- Scorer: `{}`", id.model);
            let digest = id.digest.as_deref().unwrap_or("none, it is not local");
            let _ = writeln!(out, "- Digest of its weights: {digest}");
            let _ = writeln!(out, "- Definition: {}", id.definition_sha256);
            let _ = writeln!(out, "- Longest input: {} characters", id.max_input_chars);
        }
        let _ = writeln!(out, "- Seed of the folds: {}", self.seed);
        if let Some((calls, failed, cached)) = self.run {
            let _ = writeln!(
                out,
                "- Calls made: {calls}, of which {failed} failed; taken from the scores file: {cached}"
            );
        }
        out.push('\n');
        for (target, section) in &self.sections {
            let _ = writeln!(out, "## {target}\n");
            section.render(&mut out, self.compared);
        }
        out
    }
}

impl Section {
    fn render(&self, out: &mut String, compared: bool) {
        let rows = self.census.strata().iter().map(|(name, kinds)| {
            let used = if kinds.both() { "yes" } else { "no" };
            vec![
                name.clone(),
                kinds.items().to_string(),
                kinds.rework.to_string(),
                kinds.without.to_string(),
                used.to_owned(),
            ]
        });
        table(
            out,
            &["Stratum", "Items", "With rework", "Without", "Fitted on"],
            rows,
        );
        let usable = self.census.usable();
        let _ = writeln!(
            out,
            "Usable items: {} with rework and {} without. At least {MIN_PER_KIND} of each are needed. A stratum without both kinds cannot tell which of its items are harder, and is left out.\n",
            usable.rework, usable.without
        );
        if let Some(scored) = &self.scored {
            scored.render(out);
        }
        match &self.fitted {
            Err(why) => {
                let _ = writeln!(out, "**No coefficients**: {why}.\n");
            }
            Ok(None) => {}
            Ok(Some(fitted)) => self.render_fit(out, fitted),
        }
        match &self.recorded {
            Some(recorded) if recorded.items > 0 => recorded.render(out),
            _ if compared => out.push_str(
                "No held-out item of a project that the study does not have carried a difficulty, so there is nothing to compare with.\n\n",
            ),
            _ => {}
        }
    }

    fn render_fit(&self, out: &mut String, fitted: &Fitted) {
        let formula = &fitted.formula;
        let w = formula.weights;
        out.push_str("### Weights\n\n");
        let weights = [
            ("ambiguity", w.ambiguity),
            ("subtlety", w.subtlety),
            ("verification", w.verification),
            ("coupling", w.coupling),
        ];
        table(
            out,
            &["Score", "Weight"],
            weights
                .iter()
                .map(|(n, w)| vec![(*n).to_owned(), format!("{w:.6}")]),
        );
        let _ = writeln!(
            out,
            "A step of effort adds {:.6} and an effort that is not known {:.6}. Neither is part of the formula. At 0, more effort did not go with less rework, and nothing was corrected for it.\n",
            fitted.effort, fitted.effort_unknown
        );

        out.push_str("### Strength of the regularisation\n\n");
        let tried = fitted.tried.iter().map(|t| {
            let chosen = if t.strength == formula.fit.strength {
                "chosen"
            } else {
                ""
            };
            vec![
                t.strength.to_string(),
                format!("{:.6}", t.loss),
                format!("{:.6}", t.se),
                chosen.to_owned(),
            ]
        });
        table(out, &["Strength", "Log loss", "Standard error", ""], tried);

        out.push_str("### Levels\n\n");
        match formula.cuts {
            None => out
                .push_str("The formula tells no two items apart, so every one is `moderate`.\n\n"),
            Some(cuts) => {
                let [easy, moderate, hard]: [f64; 3] = cuts.into();
                let _ = writeln!(
                    out,
                    "`easy` begins at {easy}, `moderate` at {moderate} and `hard` at {hard}."
                );
                if easy == moderate || moderate == hard {
                    out.push_str("Two of them are equal, so fewer than four levels are given.\n");
                }
                out.push('\n');
            }
        }
        if let Some(scored) = &self.scored {
            let mut counts: BTreeMap<String, usize> = BTreeMap::new();
            for scores in &scored.scores {
                *counts.entry(formula.level(scores).to_string()).or_default() += 1;
            }
            let levels = ["trivial", "easy", "moderate", "hard"];
            let row = levels.iter().map(|l| {
                let count = counts.get(*l).copied().unwrap_or_default();
                count.to_string()
            });
            table(out, &levels, [row.collect()].into_iter());
        }

        out.push_str("### Items that were held back\n\n");
        out.push_str(
            "Each item is rated by a formula that was fitted without its roadmap. The strength was chosen on all of them, which flatters these figures a little.\n\n",
        );
        if let (Some(levels), Some(uncut)) = (&self.out_of_fold, &self.uncut) {
            let auc = |s: &StrataStats, i: Option<usize>| {
                let aucs = i.map_or(s.combined, |i| s.strata[i].aucs);
                figure(Some(Figure::from(aucs.auc)))
            };
            let strata = levels.strata.iter().enumerate().map(|(i, s)| {
                vec![
                    s.name.clone(),
                    s.aucs.items.to_string(),
                    s.aucs.rework.to_string(),
                    auc(levels, Some(i)),
                    auc(uncut, Some(i)),
                ]
            });
            let combined = vec![
                "combined".to_owned(),
                levels.combined.items.to_string(),
                levels.combined.rework.to_string(),
                auc(levels, None),
                auc(uncut, None),
            ];
            table(
                out,
                &[
                    "Stratum",
                    "Items",
                    "Rework",
                    "AUC of the levels",
                    "AUC before the cuts",
                ],
                strata.chain([combined]),
            );
        }
    }
}

impl Scored {
    fn render(&self, out: &mut String) {
        let figures = &self.figures;
        let _ = writeln!(
            out,
            "Scored: {} of {} items, {} of them on a shortened text. Without scores: {}.",
            self.scores.len(),
            self.items,
            figures.shortened,
            self.items - self.scores.len()
        );
        let seconds = figures
            .seconds
            .map_or_else(|| "unknown".to_owned(), |s| format!("{s:.2}"));
        let _ = writeln!(
            out,
            "Seconds an item: {seconds}. Peak memory: {}.\n",
            figures.peak()
        );
        let rows = Scores::NAMES.iter().enumerate().map(|(n, name)| {
            let given = || self.scores.iter().map(|s| s.all()[n]);
            let mut cells = vec![(*name).to_owned()];
            cells.extend((1..=5).map(|v| given().filter(|s| s.nearest() == v).count().to_string()));
            let values: Vec<f64> = given().map(|s| s.get()).collect();
            cells.push(number(std_dev(&values)));
            cells
        });
        table(
            out,
            &["Score", "1", "2", "3", "4", "5", "Standard deviation"],
            rows,
        );
    }
}

impl Recorded {
    fn render(&self, out: &mut String) {
        let combined = &self.stats.combined;
        let cell = |e| figure(Option::map(e, Figure::from));
        out.push_str("### Beside the difficulty that items carried\n\n");
        let _ = writeln!(
            out,
            "**This decides nothing.** {} held-out items of projects that the study does not have, {} with rework. Combined AUC of the formula: {}; of the carried difficulty: {}; difference: {}.\n",
            self.items,
            combined.rework,
            cell(Some(combined.auc)),
            cell(combined.baseline),
            cell(combined.difference)
        );
    }
}
