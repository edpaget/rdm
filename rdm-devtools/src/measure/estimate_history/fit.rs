//! Fits the weights and the cuts of a [`TargetFormula`] to what happened to
//! the scored items.
//!
//! It is a logistic regression of rework:
//!
//! ```text
//! logit P(rework) = stratum + difficulty(scores) + g * effort + u * [effort unknown]
//! ```
//!
//! - Each stratum (a project in one era) has an intercept, because projects
//!   are reviewed differently. A stratum in which every item was reworked, or
//!   none, says nothing about their order and is left out.
//! - The effort an item was given counts as -1 (`low`) to 3 (`max`), and `g`
//!   is at most 0. Harder items tend to get more effort, which spares them
//!   rework; without the effort the scores would look worse than they are, and
//!   without its bound the fit could read "hard items got more effort" as
//!   "effort makes rework". An item whose effort is not known has an offset of
//!   its own, `u`, instead of a guess.
//! - The four weights are regularised, by the largest strength whose
//!   cross-validated log loss is within one standard error of the best.
//!
//! The result is a function of the items and the seed alone: they are sorted
//! first, the folds come from a hash, and nothing reads a clock.

pub mod report;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use rdm_core::model::{Difficulty, Effort};
use sha2::{Digest, Sha256};

use super::formula::{Cuts, FitSummary, Scores, TargetFormula, Weights, round6};

/// The fewest items with rework, and the fewest without, a target is fitted
/// on.
pub const MIN_PER_KIND: usize = 30;

/// The strengths of the regularisation that are tried, weakest first.
pub const STRENGTHS: [f64; 7] = [0.003, 0.01, 0.03, 0.1, 0.3, 1.0, 3.0];

/// The folds of the cross-validation.
pub const FOLDS: usize = 5;

/// The strength on the intercepts and the effort terms. It is there only to
/// make the optimum unique when the items do not settle one of them.
const OTHER_STRENGTH: f64 = 0.001;

/// The largest change of a term in the last step. The weights are written to
/// six decimals.
const TOLERANCE: f64 = 1e-9;

/// The most Newton steps. The loss is strictly convex, and fits take a handful.
const MAX_STEPS: usize = 1_000;

/// The most sweeps over the terms for one step. Where two terms go together,
/// it takes thousands.
const MAX_SWEEPS: usize = 100_000;

/// An item before it is scored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Observed {
    /// The label of its project.
    pub project: String,
    /// Its id.
    pub id: String,
    /// What it belongs to and is never parted from: its roadmap, or the task
    /// itself.
    pub unit: String,
    /// Its project in its era.
    pub stratum: String,
    /// The effort its agent was given; `None` when nothing says.
    pub effort: Option<Effort>,
    /// Whether there was rework.
    pub rework: bool,
}

/// An item with its scores.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FitItem {
    /// The item.
    pub observed: Observed,
    /// What the scorer said of it.
    pub scores: Scores,
}

/// Items with rework and without.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Kinds {
    /// Those with.
    pub rework: usize,
    /// Those without.
    pub without: usize,
}

impl Kinds {
    /// All of them.
    #[must_use]
    pub fn items(self) -> usize {
        self.rework + self.without
    }

    /// Whether there are both.
    #[must_use]
    pub fn both(self) -> bool {
        self.rework > 0 && self.without > 0
    }
}

/// How many items of each kind every stratum has.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Census(BTreeMap<String, Kinds>);

impl Census {
    /// Counts `items`.
    #[must_use]
    pub fn of<'a>(items: impl IntoIterator<Item = &'a Observed>) -> Self {
        let mut strata: BTreeMap<String, Kinds> = BTreeMap::new();
        for item in items {
            let kinds = strata.entry(item.stratum.clone()).or_default();
            if item.rework {
                kinds.rework += 1;
            } else {
                kinds.without += 1;
            }
        }
        Self(strata)
    }

    /// The strata, by name.
    #[must_use]
    pub fn strata(&self) -> &BTreeMap<String, Kinds> {
        &self.0
    }

    /// Whether the items of `stratum` are fitted on.
    #[must_use]
    pub fn uses(&self, stratum: &str) -> bool {
        self.0.get(stratum).is_some_and(|k| k.both())
    }

    /// The items of the strata that are fitted on.
    #[must_use]
    pub fn usable(&self) -> Kinds {
        let used = self.0.values().filter(|k| k.both());
        used.fold(Kinds::default(), |sum, k| Kinds {
            rework: sum.rework + k.rework,
            without: sum.without + k.without,
        })
    }

    /// Checks that a target can be fitted on them.
    ///
    /// # Errors
    ///
    /// [`FitError::TooFew`] with fewer than [`MIN_PER_KIND`] usable items of
    /// either kind.
    pub fn check(&self) -> Result<(), FitError> {
        let usable = self.usable();
        if usable.rework < MIN_PER_KIND || usable.without < MIN_PER_KIND {
            Err(FitError::TooFew(usable))
        } else {
            Ok(())
        }
    }
}

/// Why there is no fit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FitError {
    /// There are too few usable items with rework, or without.
    TooFew(Kinds),
    /// All items belong to one roadmap, so none can be held back to choose the
    /// strength by.
    OneUnit,
    /// The weights did not settle.
    NotSettled,
}

impl fmt::Display for FitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooFew(Kinds { rework, without }) => write!(
                f,
                "{rework} usable items with rework and {without} without, where at least {MIN_PER_KIND} of each are needed"
            ),
            Self::OneUnit => f.write_str(
                "every item belongs to the same roadmap, so none can be held back to choose the regularisation by",
            ),
            Self::NotSettled => write!(
                f,
                "the weights did not settle in {MAX_SWEEPS} sweeps"
            ),
        }
    }
}

impl std::error::Error for FitError {}

/// How well a strength did in the cross-validation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tried {
    /// The strength.
    pub strength: f64,
    /// The log loss of an item that was held back, on average.
    pub loss: f64,
    /// The standard error of that average, from its spread over the folds.
    pub se: f64,
}

/// The rating of an item by a formula fitted without its fold.
#[derive(Debug, Clone, PartialEq)]
pub struct OutOfFold {
    /// The item's project.
    pub project: String,
    /// Its id.
    pub id: String,
    /// Its difficulty.
    pub difficulty: f64,
    /// Its level.
    pub level: Difficulty,
}

/// A fitted target, with what a report says of it.
#[derive(Debug, Clone, PartialEq)]
pub struct Fitted {
    /// The formula.
    pub formula: TargetFormula,
    /// `g`, what a step of effort adds; at most 0.
    pub effort: f64,
    /// `u`, what an unknown effort adds.
    pub effort_unknown: f64,
    /// Each strength.
    pub tried: Vec<Tried>,
    /// Every fitted item rated by a formula that had not seen its roadmap, in
    /// the order of project and id.
    pub out_of_fold: Vec<OutOfFold>,
}

/// One term of the regression: its value for each item, the bounds of its
/// coefficient, and the strength it is held back with.
struct Term {
    x: Vec<f64>,
    low: f64,
    high: f64,
    strength: f64,
}

impl Term {
    fn at(&self, item: usize) -> f64 {
        self.x[item]
    }
}

/// The terms of `items`: the four scores, `g`, `u`, and one for each stratum.
fn terms(items: &[&FitItem], strength: f64) -> Vec<Term> {
    let over = |f: &dyn Fn(&FitItem) -> f64| items.iter().map(|i| f(i)).collect::<Vec<f64>>();
    let score = |f: fn(&Scores) -> f64, low, high| Term {
        x: over(&|i| f(&i.scores)),
        low,
        high,
        strength,
    };
    const INF: f64 = f64::INFINITY;
    let other = |x, high| Term {
        x,
        low: -INF,
        high,
        strength: OTHER_STRENGTH,
    };
    let steps = |i: &FitItem| match i.observed.effort {
        Some(Effort::Low) => -1.0,
        None | Some(Effort::Medium) => 0.0,
        Some(Effort::High) => 1.0,
        Some(Effort::Xhigh) => 2.0,
        Some(Effort::Max) => 3.0,
    };
    let is = |yes: bool| f64::from(u8::from(yes));
    let mut terms = vec![
        score(|s| s.ambiguity.centred(), 0.0, INF),
        score(|s| s.subtlety.centred(), 0.0, INF),
        score(|s| s.verification.centred(), -INF, 0.0),
        score(|s| s.coupling.centred(), 0.0, INF),
        other(over(&steps), 0.0),
        other(over(&|i| is(i.observed.effort.is_none())), INF),
    ];
    let strata: BTreeSet<&str> = items.iter().map(|i| i.observed.stratum.as_str()).collect();
    for stratum in strata {
        terms.push(other(over(&|i| is(i.observed.stratum == stratum)), INF));
    }
    terms
}

/// The log loss of an item with this logit.
fn item_loss(logit: f64, rework: bool) -> f64 {
    let z = if rework { -logit } else { logit };
    // ln(1 + e^z), without the overflow.
    z.max(0.0) + (-z.abs()).exp().ln_1p()
}

fn probability(logit: f64) -> f64 {
    1.0 / (1.0 + (-logit).exp())
}

#[allow(
    clippy::cast_precision_loss,
    reason = "a count of items is far below 2^52"
)]
fn float(n: usize) -> f64 {
    n as f64
}

/// The coefficients that minimise the mean log loss of `rework` plus half of
/// each term's strength times the square of its coefficient.
///
/// Each Newton step goes to where the quadratic model of the loss is lowest
/// within the bounds. A step that would not lower the loss is halved. The loss
/// is strictly convex, so where it settles does not depend on where it starts.
fn minimise(terms: &[Term], rework: &[bool]) -> Result<Vec<f64>, FitError> {
    let n = float(rework.len());
    let mut coefficients = vec![0.0; terms.len()];
    let mut logits = vec![0.0; rework.len()];
    for _ in 0..MAX_STEPS {
        let chances: Vec<f64> = logits.iter().map(|l| probability(*l)).collect();
        let mut slopes = Vec::with_capacity(terms.len());
        let mut curvatures = Vec::with_capacity(terms.len());
        for (j, (term, at)) in terms.iter().zip(&coefficients).enumerate() {
            let missed = chances.iter().zip(rework).zip(&term.x);
            let slope: f64 = missed
                .map(|((p, rework), x)| (p - f64::from(u8::from(*rework))) * x)
                .sum();
            slopes.push(slope / n + term.strength * at);
            let bent: Vec<f64> = chances
                .iter()
                .zip(&term.x)
                .map(|(p, x)| p * (1.0 - p) * x)
                .collect();
            let row = terms.iter().enumerate().map(|(k, other)| {
                let sum: f64 = bent.iter().zip(&other.x).map(|(b, x)| b * x).sum();
                sum / n + if j == k { term.strength } else { 0.0 }
            });
            curvatures.push(row.collect::<Vec<f64>>());
        }
        let mut step = lowest(terms, &coefficients, &slopes, &curvatures)?;

        let moves: Vec<f64> = (0..rework.len())
            .map(|i| terms.iter().zip(&step).map(|(t, s)| t.at(i) * s).sum())
            .collect();
        let change = |part: f64| {
            let loss: f64 = logits
                .iter()
                .zip(&moves)
                .zip(rework)
                .map(|((l, m), rework)| item_loss(l + part * m, *rework) - item_loss(*l, *rework))
                .sum();
            let held: f64 = terms
                .iter()
                .zip(&step)
                .zip(&coefficients)
                .map(|((t, s), at)| t.strength * part * s * (at + part * s / 2.0))
                .sum();
            loss / n + held
        };
        let largest = step.iter().fold(0.0_f64, |l, s| l.max(s.abs()));
        let mut part = 1.0;
        // Near the optimum the change is lost in rounding, and the step is
        // sound as it is.
        while largest * part > TOLERANCE && change(part) > 1e-15 {
            part /= 2.0;
        }
        step.iter_mut().for_each(|s| *s *= part);
        for (at, s) in coefficients.iter_mut().zip(&step) {
            *at += s;
        }
        for (logit, m) in logits.iter_mut().zip(&moves) {
            *logit += part * m;
        }
        if largest <= TOLERANCE {
            return Ok(coefficients);
        }
    }
    Err(FitError::NotSettled)
}

/// The step from `coefficients` to where the quadratic with these `slopes` and
/// `curvatures` is lowest within the bounds of the terms. It goes round the
/// terms and moves one at a time.
fn lowest(
    terms: &[Term],
    coefficients: &[f64],
    slopes: &[f64],
    curvatures: &[Vec<f64>],
) -> Result<Vec<f64>, FitError> {
    let mut step = vec![0.0; terms.len()];
    for _ in 0..MAX_SWEEPS {
        let mut largest = 0.0_f64;
        for (j, term) in terms.iter().enumerate() {
            let row = &curvatures[j];
            let slope = slopes[j] + row.iter().zip(&step).map(|(c, s)| c * s).sum::<f64>();
            let from = coefficients[j] + step[j];
            let to = (from - slope / row[j]).clamp(term.low, term.high);
            step[j] = to - coefficients[j];
            largest = largest.max((to - from).abs());
        }
        // Finer than what is asked of the whole, which it is a part of.
        if largest <= TOLERANCE / 10.0 {
            return Ok(step);
        }
    }
    Err(FitError::NotSettled)
}

/// What was fitted on some items at one strength.
struct Regression {
    weights: Weights,
    effort: f64,
    effort_unknown: f64,
    strata: BTreeMap<String, f64>,
}

impl Regression {
    fn fit(items: &[&FitItem], strength: f64) -> Result<Self, FitError> {
        let rework: Vec<bool> = items.iter().map(|i| i.observed.rework).collect();
        let found = minimise(&terms(items, strength), &rework)?;
        let strata: BTreeSet<&str> = items.iter().map(|i| i.observed.stratum.as_str()).collect();
        // In the order of `terms`.
        let mut found = found.into_iter();
        let mut next = || found.next().unwrap_or_default();
        let (ambiguity, subtlety, verification, coupling) = (next(), next(), next(), next());
        Ok(Self {
            weights: Weights {
                ambiguity,
                coupling,
                subtlety,
                verification,
            },
            effort: next(),
            effort_unknown: next(),
            strata: strata.into_iter().map(|s| (s.to_owned(), next())).collect(),
        })
    }

    /// The log loss of `items`, each on its own.
    fn losses(&self, items: &[&FitItem]) -> Vec<f64> {
        let mut coefficients = vec![
            self.weights.ambiguity,
            self.weights.subtlety,
            self.weights.verification,
            self.weights.coupling,
            self.effort,
            self.effort_unknown,
        ];
        let strata: BTreeSet<&str> = items.iter().map(|i| i.observed.stratum.as_str()).collect();
        // One that no other fold has keeps the middle.
        coefficients.extend(
            strata
                .into_iter()
                .map(|s| self.strata.get(s).copied().unwrap_or_default()),
        );
        let terms = terms(items, 0.0);
        let logit = |i: usize| -> f64 {
            terms
                .iter()
                .zip(&coefficients)
                .map(|(term, c)| term.at(i) * c)
                .sum()
        };
        items
            .iter()
            .enumerate()
            .map(|(i, item)| item_loss(logit(i), item.observed.rework))
            .collect()
    }

    /// The formula: the weights as they are written, and the cuts of what they
    /// give `items`.
    fn formula(&self, items: &[&FitItem], seed: u64, strength: f64) -> TargetFormula {
        let rework = items.iter().filter(|i| i.observed.rework).count();
        let mut formula = TargetFormula {
            cuts: None,
            fit: FitSummary {
                items: items.len(),
                rework,
                seed,
                strength,
                without_rework: items.len() - rework,
            },
            weights: self.weights.rounded(),
        };
        let values: Vec<f64> = items
            .iter()
            .map(|i| formula.difficulty(&i.scores))
            .collect();
        formula.cuts = Cuts::of(&values);
        formula
    }
}

/// The fold of each item. A roadmap is in one fold whole, and each fold has as
/// many roadmaps as the next, give or take one.
fn folds(items: &[&FitItem], seed: u64) -> Result<Vec<usize>, FitError> {
    let unit = |i: &FitItem| (i.observed.project.clone(), i.observed.unit.clone());
    let units: BTreeSet<(String, String)> = items.iter().map(|i| unit(i)).collect();
    if units.len() < 2 {
        return Err(FitError::OneUnit);
    }
    let hash = |(project, unit): &(String, String)| -> [u8; 32] {
        Sha256::digest(format!("{seed}\0{project}\0{unit}").as_bytes()).into()
    };
    let mut dealt: Vec<(String, String)> = units.into_iter().collect();
    dealt.sort_by_key(hash);
    let fold: BTreeMap<(String, String), usize> = dealt
        .into_iter()
        .enumerate()
        .map(|(n, unit)| (unit, n % FOLDS))
        .collect();
    Ok(items.iter().map(|i| fold[&unit(i)]).collect())
}

/// The mean of the losses, and its standard error from the means of the folds.
fn summarise(strength: f64, by_fold: &[Vec<f64>]) -> Tried {
    let mean = |xs: &[f64]| xs.iter().sum::<f64>() / float(xs.len());
    let folds: Vec<f64> = by_fold
        .iter()
        .filter(|f| !f.is_empty())
        .map(|f| mean(f))
        .collect();
    let middle = mean(&folds);
    let spread = folds.iter().map(|f| (f - middle).powi(2)).sum::<f64>();
    let variance = spread / float(folds.len() - 1).max(1.0);
    Tried {
        strength,
        loss: mean(&by_fold.concat()),
        se: (variance / float(folds.len())).sqrt(),
    }
}

/// The largest strength whose loss is within one standard error of the lowest.
fn choose(tried: &[Tried]) -> f64 {
    let best = tried.iter().min_by(|a, b| a.loss.total_cmp(&b.loss));
    let limit = best.map_or(f64::INFINITY, |b| b.loss + b.se);
    tried
        .iter()
        .filter(|t| t.loss <= limit)
        .map(|t| t.strength)
        .fold(STRENGTHS[0], f64::max)
}

/// Fits a target on `items`, whose order does not matter. Those of a stratum
/// without both kinds are passed over.
///
/// # Errors
///
/// [`FitError::TooFew`] as for [`Census::check`], [`FitError::OneUnit`] when
/// the usable items all belong to one roadmap or task, and
/// [`FitError::NotSettled`] when the weights do not settle.
pub fn fit(items: &[FitItem], seed: u64) -> Result<Fitted, FitError> {
    let census = Census::of(items.iter().map(|i| &i.observed));
    census.check()?;
    let mut items: Vec<&FitItem> = items
        .iter()
        .filter(|i| census.uses(&i.observed.stratum))
        .collect();
    items.sort_by_key(|i| (&i.observed.project, &i.observed.id));
    let fold_of = folds(&items, seed)?;
    let split = |fold: usize| -> (Vec<&FitItem>, Vec<&FitItem>) {
        let mut parts = (Vec::new(), Vec::new());
        for (item, of) in items.iter().zip(&fold_of) {
            if *of == fold {
                parts.1.push(*item);
            } else {
                parts.0.push(*item);
            }
        }
        parts
    };
    let used: BTreeSet<usize> = fold_of.iter().copied().collect();
    let splits: Vec<(Vec<&FitItem>, Vec<&FitItem>)> = used.into_iter().map(split).collect();

    let mut tried = Vec::new();
    for strength in STRENGTHS {
        let by_fold = splits
            .iter()
            .map(|(others, held)| Ok(Regression::fit(others, strength)?.losses(held)))
            .collect::<Result<Vec<_>, _>>()?;
        tried.push(summarise(strength, &by_fold));
    }
    let strength = choose(&tried);

    let mut out_of_fold = Vec::new();
    for (others, held) in &splits {
        let formula = Regression::fit(others, strength)?.formula(others, seed, strength);
        out_of_fold.extend(held.iter().map(|item| OutOfFold {
            project: item.observed.project.clone(),
            id: item.observed.id.clone(),
            difficulty: formula.difficulty(&item.scores),
            level: formula.level(&item.scores),
        }));
    }
    out_of_fold.sort_by(|a, b| (&a.project, &a.id).cmp(&(&b.project, &b.id)));
    let whole = Regression::fit(&items, strength)?;
    Ok(Fitted {
        formula: whole.formula(&items, seed, strength),
        effort: round6(whole.effort),
        effort_unknown: round6(whole.effort_unknown),
        tried,
        out_of_fold,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::measure::estimate_history::formula::tests::{scores, tenths};
    use crate::measure::estimate_history::stats::spearman;
    use crate::measure::scbench::stats::SplitMix64;

    /// A uniform number from 0 to 1.
    fn uniform(rng: &mut SplitMix64) -> f64 {
        float(rng.index(1 << 20)) / f64::from(1 << 20)
    }

    fn any_scores(rng: &mut SplitMix64) -> Scores {
        scores([(); 5].map(|()| u8::try_from(rng.index(5)).expect("small") + 1))
    }

    /// Item `n`, in roadmap `n / 8`.
    fn item(
        n: usize,
        stratum: &str,
        effort: Option<Effort>,
        rework: bool,
        scores: Scores,
    ) -> FitItem {
        FitItem {
            observed: Observed {
                project: "p".to_owned(),
                id: format!("phase/r{}/{n:05}", n / 8),
                unit: format!("phase/r{}", n / 8),
                stratum: stratum.to_owned(),
                effort,
                rework,
            },
            scores,
        }
    }

    /// The true difficulty of the synthetic items.
    fn truth(s: &Scores) -> f64 {
        1.1 * s.ambiguity.centred() + 0.9 * s.subtlety.centred() - 0.8 * s.verification.centred()
            + 0.5 * s.coupling.centred()
    }

    fn weights(f: &Fitted) -> [f64; 4] {
        let w = f.formula.weights;
        [w.ambiguity, w.subtlety, w.verification, w.coupling]
    }

    /// Scores that lie anywhere between 1 and 5, in tenths.
    fn any_fractions(rng: &mut SplitMix64) -> Scores {
        tenths([(); 5].map(|()| u8::try_from(rng.index(41)).expect("small") + 10))
    }

    #[test]
    fn effort_that_hid_the_difficulty_is_taken_out() {
        for any_scores in [any_scores, any_fractions] {
            takes_the_effort_out(any_scores);
        }
    }

    fn takes_the_effort_out(any_scores: fn(&mut SplitMix64) -> Scores) {
        let mut rng = SplitMix64::new(7);
        let made: Vec<(f64, FitItem)> = (0..2_000)
            .map(|n| {
                let scores = any_scores(&mut rng);
                let difficulty = truth(&scores);
                // Harder items got more effort, though not always, and a step
                // of effort takes away more than it was given for.
                let wanted = difficulty / 0.6 + 2.0 * uniform(&mut rng) - 0.4;
                let (effort, steps) = if wanted < -0.5 {
                    (Effort::Low, -1.0)
                } else if wanted < 0.5 {
                    (Effort::Medium, 0.0)
                } else if wanted < 1.5 {
                    (Effort::High, 1.0)
                } else if wanted < 2.5 {
                    (Effort::Xhigh, 2.0)
                } else {
                    (Effort::Max, 3.0)
                };
                let p = probability(-0.5 + difficulty - 0.9 * steps);
                let rework = uniform(&mut rng) < p;
                (difficulty, item(n, "s", Some(effort), rework, scores))
            })
            .collect();
        let mut by_difficulty: Vec<&(f64, FitItem)> = made.iter().collect();
        by_difficulty.sort_by(|a, b| a.0.total_cmp(&b.0));
        let rework = |of: &[&(f64, FitItem)]| of.iter().filter(|i| i.1.observed.rework).count();
        let (easiest, hardest) = (
            rework(&by_difficulty[..500]),
            rework(&by_difficulty[1500..]),
        );
        assert!(
            hardest <= easiest,
            "the outcome alone must not show the difficulty: {hardest} of the hardest quarter, {easiest} of the easiest"
        );

        let items: Vec<FitItem> = made.into_iter().map(|(_, i)| i).collect();
        let fitted = fit(&items, 1).expect("a fit");
        assert!(fitted.effort < -0.3, "{fitted:?}");
        let unseen: Vec<Scores> = (0..500).map(|_| any_scores(&mut rng)).collect();
        let (rated, true_difficulty): (Vec<f64>, Vec<f64>) = unseen
            .iter()
            .map(|s| (fitted.formula.difficulty(s), truth(s)))
            .unzip();
        let rho = spearman(&rated, &true_difficulty).expect("a correlation");
        assert!(rho >= 0.8, "{rho} {:?}", fitted.formula.weights);
    }

    /// 400 items of two strata whose rework follows `logit` of their scores.
    fn made(logit: impl Fn(&Scores) -> f64) -> Vec<FitItem> {
        let mut rng = SplitMix64::new(11);
        (0..400)
            .map(|n| {
                let s = any_scores(&mut rng);
                let (stratum, at) = [("a", -1.0), ("b", 0.5)][n / 8 % 2];
                let rework = uniform(&mut rng) < probability(at + logit(&s));
                let effort = [None, Some(Effort::Medium), Some(Effort::High)][n % 3];
                item(n, stratum, effort, rework, s)
            })
            .collect()
    }

    #[test]
    fn the_signs_hold_for_items_that_pull_the_other_way() {
        let backwards = fit(&made(|s| -2.0 * truth(s)), 1).expect("a fit");
        assert_eq!(weights(&backwards), [0.0; 4]);
        assert_eq!(backwards.formula.cuts, None);
        let straight = fit(&made(|s| 2.0 * truth(s)), 1).expect("a fit");
        let [a, s, v, c] = weights(&straight);
        assert!(a > 0.0 && s > 0.0 && v < 0.0 && c > 0.0, "{straight:?}");
        // More effort with more rework is not taken for a cause of it.
        let mut items = made(truth);
        for i in &mut items {
            i.observed.effort = Some(if i.observed.rework {
                Effort::Max
            } else {
                Effort::Low
            });
        }
        let bounded = fit(&items, 1).expect("a fit");
        assert_eq!(bounded.effort, 0.0);
        assert!(weights(&bounded)[0] > 0.0, "{bounded:?}");
    }

    #[test]
    fn neither_the_order_of_the_items_nor_their_size_changes_a_fit() {
        let items = made(truth);
        let fitted = fit(&items, 1).expect("a fit");
        let mut moved: Vec<FitItem> = items.iter().rev().cloned().collect();
        for i in &mut moved {
            i.scores.size = crate::measure::estimate_history::formula::Score::WHOLE[0];
        }
        assert_eq!(fit(&moved, 1), Ok(fitted.clone()));
        assert_eq!(fitted.formula.fit.items, 400);
        assert_ne!(
            fit(&items, 2).expect("a fit").out_of_fold,
            fitted.out_of_fold,
            "another seed deals other folds"
        );
    }

    #[test]
    fn a_stratum_of_one_kind_is_left_out() {
        let items = made(truth);
        let fitted = fit(&items, 1).expect("a fit");
        let mut rng = SplitMix64::new(3);
        let mut more = items.clone();
        more.extend((400..460).map(|n| item(n, "c", None, false, any_scores(&mut rng))));
        assert_eq!(fit(&more, 1), Ok(fitted));
        let census = Census::of(more.iter().map(|i| &i.observed));
        assert_eq!(census.usable().items(), 400);
        assert!(!census.uses("c") && census.uses("a"));
    }

    #[test]
    fn a_target_needs_thirty_items_of_each_kind() {
        let of = |rework: usize, without: usize| -> Vec<FitItem> {
            let mut rng = SplitMix64::new(5);
            (0..rework + without)
                .map(|n| item(n, "s", None, n < rework, any_scores(&mut rng)))
                .collect()
        };
        let counted = |items: &[FitItem]| Census::of(items.iter().map(|i| &i.observed)).usable();
        for (rework, without) in [(29, 40), (40, 29), (0, 90)] {
            let items = of(rework, without);
            let refused = fit(&items, 1).expect_err("too few");
            assert_eq!(refused, FitError::TooFew(counted(&items)));
            if rework > 0 {
                assert_eq!(counted(&items), Kinds { rework, without });
            }
        }
        for (rework, without) in [(30, 40), (40, 30)] {
            let items = of(rework, without);
            assert_eq!(counted(&items), Kinds { rework, without });
            assert_eq!(fit(&items, 1).map(|f| f.formula.fit.rework), Ok(rework));
        }
        let e = FitError::TooFew(Kinds {
            rework: 29,
            without: 40,
        });
        assert_eq!(
            e.to_string(),
            "29 usable items with rework and 40 without, where at least 30 of each are needed"
        );
    }

    #[test]
    fn a_roadmap_stays_in_one_fold_and_is_rated_without_itself() {
        let items = made(truth);
        let all: Vec<&FitItem> = items.iter().collect();
        let folds = folds(&all, 1).expect("folds");
        let mut seen: BTreeMap<&str, BTreeSet<usize>> = BTreeMap::new();
        for (i, fold) in items.iter().zip(&folds) {
            seen.entry(&i.observed.unit).or_default().insert(*fold);
        }
        assert!(seen.values().all(|f| f.len() == 1));
        for fold in 0..FOLDS {
            let units = seen.values().filter(|f| f.contains(&fold)).count();
            assert_eq!(units, 10, "50 roadmaps in 5 folds");
        }
        let fitted = fit(&items, 1).expect("a fit");
        assert_eq!(fitted.out_of_fold.len(), 400);

        // What happened to one roadmap moves no rating of its own.
        let mut turned = items.clone();
        for i in turned.iter_mut().filter(|i| i.observed.unit == "phase/r3") {
            i.observed.rework = !i.observed.rework;
        }
        let of_r3 = |f: &Fitted| -> Vec<OutOfFold> {
            let ours = f
                .out_of_fold
                .iter()
                .filter(|o| o.id.starts_with("phase/r3/"));
            ours.cloned().collect()
        };
        let turned = fit(&turned, 1).expect("a fit");
        assert_eq!(turned.formula.fit.strength, fitted.formula.fit.strength);
        assert_eq!(of_r3(&turned), of_r3(&fitted));
        assert_ne!(turned.formula.weights, fitted.formula.weights);

        let mut one = items;
        for i in &mut one {
            i.observed.unit = "phase/r0".to_owned();
        }
        assert_eq!(fit(&one, 1), Err(FitError::OneUnit));
    }

    #[test]
    fn the_strength_is_the_largest_within_one_standard_error_of_the_best() {
        let tried = |losses: [f64; 3]| {
            let mut strengths = STRENGTHS.into_iter();
            losses.map(|loss| Tried {
                strength: strengths.next().expect("a strength"),
                loss,
                se: 0.02,
            })
        };
        assert_eq!(choose(&tried([0.60, 0.50, 0.515])), 0.03);
        assert_eq!(choose(&tried([0.60, 0.50, 0.53])), 0.01);
        assert_eq!(choose(&tried([0.50, 0.60, 0.70])), 0.003);
        let one = summarise(1.0, &[vec![0.1, 0.3], vec![0.6], Vec::new()]);
        assert!((one.loss - 1.0 / 3.0).abs() < 1e-12);
        assert!((one.se - 0.2).abs() < 1e-12, "{one:?}");
    }

    /// The optimum is where every slope is zero, or points out of the bounds.
    #[test]
    fn the_weights_are_at_the_minimum() {
        let items = made(truth);
        let all: Vec<&FitItem> = items.iter().collect();
        let terms = terms(&all, 0.03);
        let rework: Vec<bool> = items.iter().map(|i| i.observed.rework).collect();
        let found = minimise(&terms, &rework).expect("a minimum");
        for (term, c) in terms.iter().zip(&found) {
            let slope: f64 = (0..items.len())
                .map(|i| {
                    let logit: f64 = terms.iter().zip(&found).map(|(t, c)| t.at(i) * c).sum();
                    (probability(logit) - f64::from(u8::from(rework[i]))) * term.at(i)
                })
                .sum::<f64>()
                / 400.0
                + term.strength * c;
            let held = (*c == term.high && slope <= 0.0) || (*c == term.low && slope >= 0.0);
            assert!(slope.abs() < 1e-7 || held, "{slope} at {c}");
        }
    }
}
