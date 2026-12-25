//! The statistics of the estimator's evaluation, as pure functions: the AUC of
//! a rating against rework, its combination over strata, Spearman's rho, the
//! paired bootstrap over roadmaps, and the difference that could have been
//! detected.
//!
//! `docs/estimator-history-eval.md` § "Statistics" defines them. Nothing here
//! reads a file or a clock, and every random stream is seeded from the name of
//! its target and stratum.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::measure::jsnum::percentile;
use crate::measure::refuter_agreement::paired::{
    cluster_resample, estimable_mdd, mdd_of_se, percentile_interval, std_dev,
};
use crate::measure::scbench::stats::{SplitMix64, keyed_seed};

/// Bootstrap draws per stratum.
pub const DRAWS: usize = 10_000;

/// The fewest items with rework, and the fewest without, an interval is given
/// for.
pub const MIN_PER_CLASS: usize = 5;

/// The share of the draws, in percent, in which a statistic must be defined
/// for an interval of it to be given.
pub const MIN_DEFINED_PERCENT: usize = 95;

/// The rating of an item that was rated `repeats` times, `graded` being the
/// repeats that gave a rating: their median, for an even number the mean of
/// the middle two. `None` unless more than half of the repeats did.
// docs/estimator-history-eval.md#the-rating-of-an-item
#[must_use]
pub fn median_rating(graded: &[f64], repeats: usize) -> Option<f64> {
    (graded.len() * 2 > repeats).then(|| percentile(graded, 0.5))
}

/// Average (1-based) ranks, ties sharing the mean of their positions.
fn ranks(xs: &[f64]) -> Vec<f64> {
    let mut order: Vec<usize> = (0..xs.len()).collect();
    order.sort_by(|&a, &b| xs[a].total_cmp(&xs[b]));
    let mut out = vec![0.0; xs.len()];
    let mut i = 0;
    while i < order.len() {
        let mut j = i;
        while j + 1 < order.len() && xs[order[j + 1]] == xs[order[i]] {
            j += 1;
        }
        #[allow(clippy::cast_precision_loss)]
        let avg = (i + j) as f64 / 2.0 + 1.0;
        for &k in &order[i..=j] {
            out[k] = avg;
        }
        i = j + 1;
    }
    out
}

/// Spearman's rho: the Pearson correlation of average ranks (so ties are
/// handled). `None` when the lengths differ, n < 3, or either side has no
/// variance.
#[must_use]
pub fn spearman(xs: &[f64], ys: &[f64]) -> Option<f64> {
    if xs.len() != ys.len() || xs.len() < 3 {
        return None;
    }
    let (rx, ry) = (ranks(xs), ranks(ys));
    #[allow(clippy::cast_precision_loss)]
    let n = xs.len() as f64;
    let (mx, my) = (rx.iter().sum::<f64>() / n, ry.iter().sum::<f64>() / n);
    let (mut sxy, mut sxx, mut syy) = (0.0, 0.0, 0.0);
    for (a, b) in rx.iter().zip(&ry) {
        sxy += (a - mx) * (b - my);
        sxx += (a - mx) * (a - mx);
        syy += (b - my) * (b - my);
    }
    if sxx == 0.0 || syy == 0.0 {
        return None;
    }
    Some(sxy / (sxx * syy).sqrt())
}

/// How well the repeated ratings of the same items agree.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Agreement {
    /// The items with at least two ratings.
    pub items: usize,
    /// The share of an item's pairs of repeats that are equal, on average over
    /// the items.
    pub equal_pairs: f64,
    /// The share of the items whose repeats are all equal.
    pub all_equal: f64,
    /// How many levels a pair of an item's repeats is apart, on average over
    /// the items.
    pub mean_difference: f64,
}

/// The agreement of `items`, each given as the ratings its repeats gave.
/// `None` when none has two.
// docs/estimator-history-eval.md#agreement
#[allow(clippy::cast_precision_loss)]
#[must_use]
pub fn agreement(items: &[Vec<f64>]) -> Option<Agreement> {
    let mut sum = Agreement {
        items: 0,
        equal_pairs: 0.0,
        all_equal: 0.0,
        mean_difference: 0.0,
    };
    for ratings in items.iter().filter(|r| r.len() >= 2) {
        let apart: Vec<f64> = ratings
            .iter()
            .enumerate()
            .flat_map(|(i, a)| ratings[i + 1..].iter().map(move |b| (a - b).abs()))
            .collect();
        let equal = apart.iter().filter(|d| **d == 0.0).count();
        sum.items += 1;
        sum.equal_pairs += equal as f64 / apart.len() as f64;
        sum.all_equal += f64::from(u8::from(equal == apart.len()));
        sum.mean_difference += apart.iter().sum::<f64>() / apart.len() as f64;
    }
    let n = sum.items as f64;
    (sum.items > 0).then(|| Agreement {
        items: sum.items,
        equal_pairs: sum.equal_pairs / n,
        all_equal: sum.all_equal / n,
        mean_difference: sum.mean_difference / n,
    })
}

/// One rated item.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    /// What is resampled as a whole: the item's roadmap, or the task itself.
    pub unit: String,
    /// The burden. Above zero it is rework.
    pub burden: u32,
    /// The rating.
    pub rating: f64,
    /// The baseline's rating of the same item, in a comparison.
    pub baseline: Option<f64>,
}

/// The rated items of one project in one era.
#[derive(Debug, Clone, PartialEq)]
pub struct Stratum {
    /// Its name.
    pub name: String,
    /// Its items.
    pub rows: Vec<Row>,
}

/// A statistic with what its draws say of its uncertainty.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Estimate {
    /// The value; `None` where the statistic is undefined.
    pub value: Option<f64>,
    /// The 95% percentile interval; `None` where none is given.
    pub interval: Option<(f64, f64)>,
    /// The standard deviation of the defined draws.
    pub se: Option<f64>,
}

/// `x` to four decimals.
#[must_use]
pub fn round4(x: f64) -> f64 {
    // Adding zero turns a negative zero into zero.
    (x * 10_000.0).round() / 10_000.0 + 0.0
}

/// A value with its 95% interval, rounded to four decimals.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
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

/// The AUC of a rating, and in a comparison the baseline's and the difference.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Aucs {
    /// The items.
    pub items: usize,
    /// Those with rework.
    pub rework: usize,
    /// The rating's AUC.
    pub auc: Estimate,
    /// The baseline's, in a comparison.
    pub baseline: Option<Estimate>,
    /// The rating's minus the baseline's, in a comparison.
    pub difference: Option<Estimate>,
}

/// The statistics of one stratum.
#[derive(Debug, Clone, PartialEq)]
pub struct StratumStats {
    /// Its name.
    pub name: String,
    /// Its AUCs.
    pub aucs: Aucs,
    /// Spearman's rho of the rating against the burden.
    pub rho: Estimate,
}

/// Strata scored, and combined.
#[derive(Debug, Clone, PartialEq)]
pub struct StrataStats {
    /// Each stratum, in the order given.
    pub strata: Vec<StratumStats>,
    /// The strata that have an AUC, combined.
    pub combined: Aucs,
    /// The names of those that have none.
    pub no_auc: Vec<String>,
    /// The smallest true difference between two ratings that these items would
    /// show, from the combined difference in a comparison and otherwise from
    /// the combined AUC.
    pub minimum_detectable: Option<f64>,
}

/// How many (rework, no rework) pairs of items the ratings put in the right
/// order, a tie counting half. The sums are of whole and half pairs, so that
/// equal ratings differ by exactly zero, however the strata are weighted.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Wins {
    rating: f64,
    baseline: f64,
    pairs: f64,
}

impl Wins {
    #[allow(clippy::cast_precision_loss)]
    fn of(rows: &[&Row], paired: bool) -> Self {
        let rework = rows.iter().filter(|r| r.burden > 0).count();
        let pairs = (rework * (rows.len() - rework)) as f64;
        let won = |rating: &dyn Fn(&Row) -> f64| {
            if pairs == 0.0 {
                return 0.0;
            }
            let ranks = ranks(&rows.iter().map(|r| rating(r)).collect::<Vec<_>>());
            let of_rework: f64 = rows
                .iter()
                .zip(&ranks)
                .filter(|(r, _)| r.burden > 0)
                .map(|(_, rank)| rank)
                .sum();
            // Less what the rework items rank above one another.
            of_rework - (rework * (rework + 1)) as f64 / 2.0
        };
        Self {
            rating: won(&|r| r.rating),
            baseline: if paired {
                won(&|r| r.baseline.unwrap_or(r.rating))
            } else {
                0.0
            },
            pairs,
        }
    }

    // docs/estimator-history-eval.md#strata-and-weights: the mean of the AUCs
    // weighted by their pairs is the sum of what they won over the sum of
    // their pairs, and a stratum without pairs adds nothing to either.
    fn sum(parts: impl Iterator<Item = Self>) -> Self {
        parts.fold(Self::default(), |a, b| Self {
            rating: a.rating + b.rating,
            baseline: a.baseline + b.baseline,
            pairs: a.pairs + b.pairs,
        })
    }

    fn share(&self, won: f64) -> Option<f64> {
        (self.pairs > 0.0).then(|| won / self.pairs)
    }

    fn auc(&self) -> Option<f64> {
        self.share(self.rating)
    }

    fn baseline_auc(&self) -> Option<f64> {
        self.share(self.baseline)
    }

    fn difference(&self) -> Option<f64> {
        self.share(self.rating - self.baseline)
    }
}

/// The AUC of `rating` over (rating, burden) pairs: the probability that an
/// item with rework is rated above one without, a tie counting half. `None`
/// without at least one of each.
#[must_use]
pub fn auc(rated: &[(f64, u32)]) -> Option<f64> {
    let rows: Vec<Row> = rated
        .iter()
        .map(|&(rating, burden)| Row {
            unit: String::new(),
            burden,
            rating,
            baseline: None,
        })
        .collect();
    Wins::of(&rows.iter().collect::<Vec<_>>(), false).auc()
}

fn rho(rows: &[&Row]) -> Option<f64> {
    let (ratings, burdens): (Vec<f64>, Vec<f64>) =
        rows.iter().map(|r| (r.rating, f64::from(r.burden))).unzip();
    spearman(&ratings, &burdens)
}

/// `value` with what `draws` say of it. `enough` is whether there are items
/// enough of each class for an interval.
// docs/estimator-history-eval.md#bootstrap: when an interval is `n/a`. The
// standard error does not depend on it.
fn estimate(
    value: Option<f64>,
    draws: impl Iterator<Item = Option<f64>>,
    enough: bool,
) -> Estimate {
    let defined: Vec<f64> = draws.flatten().collect();
    let interval = (enough && defined.len() * 100 >= DRAWS * MIN_DEFINED_PERCENT)
        .then(|| percentile_interval(&defined))
        .flatten();
    Estimate {
        value,
        interval,
        se: std_dev(&defined),
    }
}

fn aucs(items: usize, rework: usize, whole: &Wins, draws: &[Wins], paired: bool) -> Aucs {
    let enough = rework >= MIN_PER_CLASS && items - rework >= MIN_PER_CLASS;
    let of =
        |stat: &dyn Fn(&Wins) -> Option<f64>| estimate(stat(whole), draws.iter().map(stat), enough);
    Aucs {
        items,
        rework,
        auc: of(&Wins::auc),
        baseline: paired.then(|| of(&Wins::baseline_auc)),
        difference: paired.then(|| of(&Wins::difference)),
    }
}

/// What one stratum's resamples gave.
struct Drawn {
    stats: StratumStats,
    whole: Wins,
    draws: Vec<Wins>,
}

// docs/estimator-history-eval.md#bootstrap: the roadmaps are resampled, and
// each resample gives every statistic of the stratum its value for that draw.
fn draw(target: &str, stratum: &Stratum, paired: bool) -> Drawn {
    let mut units: BTreeMap<&str, Vec<&Row>> = BTreeMap::new();
    for row in &stratum.rows {
        units.entry(&row.unit).or_default().push(row);
    }
    let units: Vec<Vec<&Row>> = units.into_values().collect();
    let all: Vec<&Row> = units.concat();
    let mut rng = SplitMix64::new(keyed_seed(&format!(
        "rdm-estimate-eval\0{target}\0{}",
        stratum.name
    )));
    let mut draws = Vec::with_capacity(DRAWS);
    let mut rhos = Vec::with_capacity(DRAWS);
    let mut rows = Vec::with_capacity(all.len());
    for _ in 0..DRAWS {
        rows.clear();
        for i in cluster_resample(units.len(), &mut rng) {
            rows.extend_from_slice(&units[i]);
        }
        draws.push(Wins::of(&rows, paired));
        rhos.push(rho(&rows));
    }
    let whole = Wins::of(&all, paired);
    let rework = all.iter().filter(|r| r.burden > 0).count();
    let aucs = aucs(all.len(), rework, &whole, &draws, paired);
    let enough = rework >= MIN_PER_CLASS && all.len() - rework >= MIN_PER_CLASS;
    Drawn {
        stats: StratumStats {
            name: stratum.name.clone(),
            aucs,
            rho: estimate(rho(&all), rhos.into_iter(), enough),
        },
        whole,
        draws,
    }
}

/// Scores `strata` for the target named `target`, each alone and all combined.
/// It is a comparison when every item has a baseline rating.
#[must_use]
pub fn score_strata(target: &str, strata: &[Stratum]) -> StrataStats {
    let mut rows = strata.iter().flat_map(|s| &s.rows).peekable();
    let paired = rows.peek().is_some() && rows.all(|r| r.baseline.is_some());
    let drawn: Vec<Drawn> = strata.iter().map(|s| draw(target, s, paired)).collect();
    let (with_auc, without): (Vec<&Drawn>, Vec<&Drawn>) =
        drawn.iter().partition(|d| d.whole.pairs > 0.0);
    let draws: Vec<Wins> = (0..DRAWS)
        .map(|i| Wins::sum(with_auc.iter().map(|d| d.draws[i])))
        .collect();
    let count = |f: &dyn Fn(&Aucs) -> usize| with_auc.iter().map(|d| f(&d.stats.aucs)).sum();
    let combined = aucs(
        count(&|a| a.items),
        count(&|a| a.rework),
        &Wins::sum(with_auc.iter().map(|d| d.whole)),
        &draws,
        paired,
    );
    let no_auc = without.iter().map(|d| d.stats.name.clone()).collect();
    StrataStats {
        minimum_detectable: minimum_detectable(combined.difference.unwrap_or(combined.auc).se),
        combined,
        no_auc,
        strata: drawn.into_iter().map(|d| d.stats).collect(),
    }
}

/// The true difference that a comparison with standard error `se` finds with
/// 80% power at two-sided 5%; `None` when there is no error to go by.
// docs/estimator-history-eval.md#minimum-detectable-effect
#[must_use]
pub fn minimum_detectable(se: Option<f64>) -> Option<f64> {
    estimable_mdd(se.map(mdd_of_se))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(unit: &str, burden: u32, rating: f64) -> Row {
        Row {
            unit: unit.to_owned(),
            burden,
            rating,
            baseline: None,
        }
    }

    fn stratum(name: &str, rows: Vec<Row>) -> Stratum {
        Stratum {
            name: name.to_owned(),
            rows,
        }
    }

    /// One item with rework and one without. Rated right, the first is hard
    /// and the second trivial; rated wrong, the other way round.
    fn roadmap(unit: &str, right: bool, baseline_right: bool) -> Vec<Row> {
        let rate = |right: bool, rework: bool| if right == rework { 3.0 } else { 0.0 };
        [true, false]
            .map(|rework| Row {
                baseline: Some(rate(baseline_right, rework)),
                ..row(unit, u32::from(rework), rate(right, rework))
            })
            .into()
    }

    fn close(got: Option<f64>, want: f64) {
        assert!(
            got.is_some_and(|g| (g - want).abs() < 1e-12),
            "{got:?} {want}"
        );
    }

    fn within(e: &Estimate, low: f64, high: f64) {
        let (l, h) = e.interval.expect("an interval");
        close(Some(l), low);
        close(Some(h), high);
    }

    #[test]
    fn an_item_is_rated_by_the_median_of_more_than_half_its_repeats() {
        assert_eq!(median_rating(&[3.0, 0.0, 1.0], 3), Some(1.0));
        assert_eq!(median_rating(&[3.0, 0.0, 2.0, 1.0], 4), Some(1.5));
        assert_eq!(median_rating(&[2.0, 3.0], 3), Some(2.5));
        assert_eq!(median_rating(&[2.0, 3.0], 4), None, "half is not enough");
        assert_eq!(median_rating(&[2.0], 1), Some(2.0));
        assert_eq!(median_rating(&[], 1), None);
        assert_eq!(median_rating(&[], 0), None);
    }

    #[test]
    fn agreement_is_over_the_items_rated_twice() {
        assert_eq!(agreement(&[vec![], vec![2.0]]), None);
        // Of the pairs of 0, 0, 3 one is equal and the two others are 3 apart.
        let items = [vec![0.0, 0.0, 3.0], vec![1.0, 1.0], vec![2.0]];
        let a = agreement(&items).expect("two items");
        assert_eq!((a.items, a.all_equal, a.mean_difference), (2, 0.5, 1.0));
        assert!((a.equal_pairs - 2.0 / 3.0).abs() < 1e-12, "{a:?}");
    }

    #[test]
    fn auc_of_known_rankings() {
        assert_eq!(auc(&[(0.0, 0), (1.0, 0), (2.0, 1), (3.0, 4)]), Some(1.0));
        assert_eq!(auc(&[(3.0, 0), (2.0, 0), (1.0, 1), (0.0, 2)]), Some(0.0));
        assert_eq!(auc(&[(2.0, 0), (2.0, 1), (2.0, 0)]), Some(0.5));
        // Rework at 1 and 3 against clean at 1, 2 and 0.5: 1 ties, loses and
        // wins (1.5); 3 wins all three. 4.5 of 6.
        let tied = [(1.0, 1), (3.0, 2), (1.0, 0), (2.0, 0), (0.5, 0)];
        assert_eq!(auc(&tied), Some(0.75));
        assert_eq!(auc(&[(1.0, 1), (2.0, 3)]), None);
        assert_eq!(auc(&[(1.0, 0)]), None);
        assert_eq!(auc(&[]), None);
    }

    #[test]
    fn strata_combine_by_their_pairs_and_one_without_rework_is_left_out() {
        // 2 x 3 pairs, all won, and 1 x 2 pairs, all lost: the mean is 3:1.
        let six = stratum(
            "six",
            vec![
                row("a", 1, 3.0),
                row("b", 1, 3.0),
                row("c", 0, 0.0),
                row("d", 0, 0.0),
                row("e", 0, 0.0),
            ],
        );
        let two = stratum(
            "two",
            vec![row("a", 1, 0.0), row("b", 0, 3.0), row("c", 0, 3.0)],
        );
        let clean = stratum("clean", vec![row("a", 0, 1.0), row("b", 0, 2.0)]);
        let s = score_strata("t", &[six, clean, two]);
        assert_eq!(s.combined.auc.value, Some(0.75));
        assert_eq!((s.combined.items, s.combined.rework), (8, 3));
        assert_eq!(s.no_auc, ["clean"]);
        assert_eq!(s.strata[1].aucs.auc, Estimate::default());
        assert_eq!(s.combined.baseline, None);
        assert_eq!(s.combined.difference, None);
    }

    /// Five roadmaps, of which the rating has three right and the baseline
    /// another three, one of them in common.
    fn five_roadmaps() -> Stratum {
        let rows = [
            ("a", true, true),
            ("b", true, false),
            ("c", true, false),
            ("d", false, true),
            ("e", false, true),
        ];
        let rows = rows.map(|(unit, r, b)| roadmap(unit, r, b));
        stratum("five", rows.concat())
    }

    #[test]
    fn intervals_are_the_percentiles_of_the_enumerated_draws() {
        // In a draw of n roadmaps of which g are rated right, a right one wins
        // over itself and over every other right one, and ties with the wrong
        // ones: (g*g + g*(n-g)) / (n*n) = g/n of the pairs.
        //
        // The rating: g is binomial (5, 3/5), with P(0) = 0.0102,
        // P(<=1) = 0.0870 and P(5) = 0.0778. So the 2.5th percentile is at 1
        // and the 97.5th at 5.
        //
        // The difference is d/5, d being +1 for each draw of b or c and -1 for
        // each of d or e: P(-5) = (2/5)^5 = 0.0102 and P(-4) = 5 (2/5)^4 (1/5)
        // = 0.0256, together 0.0358. So the percentiles are at -4 and +4. If
        // the two sides were resampled apart they would be at -3 and +3:
        // P(<=-4) would be 0.0102 * (0.0778 + 0.2592) + 0.0768 * 0.0778
        // = 0.0094.
        let alone = score_strata("planning", &[five_roadmaps()]);
        let five = &alone.strata[0].aucs;
        close(five.auc.value, 0.6);
        within(&five.auc, 0.2, 1.0);
        let difference = five.difference.expect("a comparison");
        close(difference.value, 0.0);
        within(&difference, -0.8, 0.8);
        assert_eq!(alone.combined, *five);

        // Beside them a stratum of two roadmaps that the rating has right and
        // the baseline wrong, in every draw: 4 pairs to the other's 25. The
        // AUC is (25 g/5 + 4) / 29, the difference (25 d/5 + 4) / 29.
        let two = stratum(
            "two",
            [roadmap("a", true, false), roadmap("b", true, false)].concat(),
        );
        let both = score_strata("planning", &[five_roadmaps(), two]);
        close(both.combined.auc.value, 19.0 / 29.0);
        within(&both.combined.auc, 9.0 / 29.0, 1.0);
        let difference = both.combined.difference.expect("a comparison");
        close(difference.value, 4.0 / 29.0);
        within(&difference, -16.0 / 29.0, 24.0 / 29.0);
        // Two items with rework are too few for an interval of their own.
        assert_eq!(both.strata[1].aucs.auc.interval, None);
        assert_eq!(both.strata[1].aucs.auc.value, Some(1.0));
    }

    #[test]
    fn a_stratum_weighs_what_it_has_in_each_draw() {
        // `half`: roadmap a has five of each class, all in order, and b five
        // clean items rated as high as a's rework. aa (1/4) gives 100 pairs,
        // all won; ab (1/2) gives 50, 37.5 won; bb (1/4) none. `lost` always
        // has 25 pairs, all lost. So the combined draws are 100/125, 37.5/75
        // and 0/25.
        let five = |unit: &str, burden, rating| vec![row(unit, burden, rating); 5];
        let half = stratum(
            "half",
            [five("a", 1, 3.0), five("a", 0, 0.0), five("b", 0, 3.0)].concat(),
        );
        let lost = stratum("lost", [five("z", 1, 0.0), five("z", 0, 3.0)].concat());
        let s = score_strata("t", &[half, lost]);
        close(s.combined.auc.value, 37.5 / 75.0);
        within(&s.combined.auc, 0.0, 0.8);
        // Mean 0.45, variance 0.0825.
        let se = s.combined.auc.se.expect("an error");
        assert!((se - 0.0825_f64.sqrt()).abs() < 0.01, "{se}");
        // `half` alone is undefined in a quarter of its draws.
        assert_eq!(s.strata[0].aucs.auc.interval, None);
        assert_eq!(s.strata[0].rho.interval, None);
        assert!(s.strata[0].aucs.auc.se.is_some());
    }

    #[test]
    fn a_constant_difference_has_a_point_interval_and_detects_nothing() {
        let rows = |unit: &str| roadmap(unit, true, false);
        let s = score_strata(
            "t",
            &[stratum("s", ["a", "b", "c", "d", "e"].map(rows).concat())],
        );
        let difference = s.combined.difference.expect("a comparison");
        assert_eq!(difference.value, Some(1.0));
        assert_eq!(difference.interval, Some((1.0, 1.0)));
        assert_eq!(s.minimum_detectable, None, "an error of zero");
    }

    #[test]
    fn every_stratum_draws_from_its_own_repeatable_stream() {
        let other = Stratum {
            name: "other".to_owned(),
            ..five_roadmaps()
        };
        let alone = score_strata("planning", &[five_roadmaps()]);
        assert_eq!(alone, score_strata("planning", &[five_roadmaps()]));
        let both = score_strata("planning", &[other, five_roadmaps()]);
        assert_eq!(both.strata[1], alone.strata[0]);
        // The same items under another name or target: other draws.
        let se = |s: &StratumStats| s.aucs.auc.se;
        assert_ne!(se(&both.strata[0]), se(&alone.strata[0]));
        let implementation = score_strata("implementation", &[five_roadmaps()]);
        assert_ne!(se(&implementation.strata[0]), se(&alone.strata[0]));
    }

    #[test]
    fn an_interval_needs_five_items_of_each_class() {
        let with = |rework: u32, clean: u32| {
            let rows = (0..rework)
                .map(|i| row(&format!("r{i}"), i + 1, f64::from(i % 4)))
                .chain((0..clean).map(|i| row(&format!("c{i}"), 0, f64::from(i % 3))))
                .collect();
            let s = score_strata("t", &[stratum("s", rows)]);
            let one = &s.strata[0];
            assert!(one.aucs.auc.value.is_some() && one.rho.value.is_some());
            (
                one.aucs.auc.interval.is_some(),
                one.rho.interval.is_some(),
                s.combined.auc.interval.is_some(),
            )
        };
        assert_eq!(with(4, 12), (false, false, false));
        assert_eq!(with(12, 4), (false, false, false));
        assert_eq!(with(5, 12), (true, true, true));
        assert_eq!(with(12, 5), (true, true, true));
    }

    #[test]
    fn an_interval_needs_95_percent_of_the_draws_to_be_defined() {
        // Two of n roadmaps have rework, five items each. A draw that holds
        // neither has no figure, which happens to (1 - 2/n)^n of the draws: at
        // n = 4 to 6.25% and at n = 3 to 3.70%, with standard errors of 0.24
        // and 0.19 over 10,000 draws. So 93.75% and 96.30% are defined.
        let with = |n: usize| {
            let rows = (0..n).flat_map(|i| {
                let unit = format!("r{i}");
                let reworked = vec![row(&unit, 1, 3.0); if i < 2 { 5 } else { 0 }];
                [reworked, vec![row(&unit, 0, 0.0); 5]].concat()
            });
            let s = score_strata("t", &[stratum("s", rows.collect())]);
            let one = &s.strata[0];
            assert_eq!((one.aucs.rework, one.aucs.items), (10, 10 + 5 * n));
            [one.aucs.auc, one.rho, s.combined.auc].map(|e| e.interval)
        };
        assert_eq!(with(4), [None; 3]);
        assert_eq!(with(3), [Some((1.0, 1.0)); 3]);
    }

    #[test]
    fn spearman_known_values() {
        let up = [1.0, 2.0, 3.0, 4.0, 5.0];
        assert_eq!(spearman(&up, &[2.0, 4.0, 6.0, 8.0, 10.0]), Some(1.0));
        assert_eq!(spearman(&up, &[5.0, 4.0, 3.0, 2.0, 1.0]), Some(-1.0));
        // Hand-computed tie case: x ranks [1.5,1.5,3,4], y ranks [1,2,3,4];
        // Pearson of those = 4.5 / sqrt(4.5 * 5) = 0.948683...
        let rho = spearman(&[1.0, 1.0, 2.0, 3.0], &[1.0, 2.0, 3.0, 4.0]).unwrap();
        assert!((rho - 0.948_683_298).abs() < 1e-6, "{rho}");
    }

    #[test]
    fn spearman_is_none_for_tiny_or_constant_inputs() {
        assert_eq!(spearman(&[1.0, 2.0], &[1.0, 2.0]), None);
        assert_eq!(spearman(&[1.0, 1.0, 1.0], &[1.0, 2.0, 3.0]), None);
        assert_eq!(spearman(&[1.0, 2.0, 3.0], &[1.0, 2.0]), None);
    }

    #[test]
    fn rho_is_spearmans_of_the_rating_against_the_burden() {
        // The ranks are 1.5, 1.5, 3, 4 and 1, 2, 3, 4: 4.5 / sqrt(4.5 * 5).
        let rows = [(1.0, 0), (1.0, 1), (2.0, 2), (3.0, 3)];
        let rows = rows.map(|(rating, burden)| row("a", burden, rating));
        let s = score_strata("t", &[stratum("s", rows.to_vec())]);
        close(s.strata[0].rho.value, 4.5 / 22.5_f64.sqrt());
    }

    #[test]
    fn the_detectable_effect_is_2_8016_standard_errors() {
        let effect = minimum_detectable(Some(0.1)).expect("an effect");
        assert!((effect - 0.280_16).abs() < 1e-5, "{effect}");
        assert_eq!(minimum_detectable(Some(0.0)), None);
        assert_eq!(minimum_detectable(None), None);
        // Of the difference in a comparison, else of the AUC.
        let paired = score_strata("t", &[five_roadmaps()]);
        let difference = paired.combined.difference.expect("a comparison");
        assert_eq!(paired.minimum_detectable, minimum_detectable(difference.se));
        let mut alone = five_roadmaps();
        for r in &mut alone.rows {
            r.baseline = None;
        }
        let alone = score_strata("t", &[alone]);
        assert_eq!(
            alone.minimum_detectable,
            minimum_detectable(alone.combined.auc.se)
        );
        assert_ne!(alone.minimum_detectable, paired.minimum_detectable);
    }

    #[test]
    fn nothing_rated_gives_no_figure() {
        let s = score_strata("t", &[]);
        assert_eq!(s.combined, Aucs::default());
        assert_eq!(s.minimum_detectable, None);
    }
}
