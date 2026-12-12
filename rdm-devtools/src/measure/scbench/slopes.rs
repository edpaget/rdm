//! The pure estimators behind the report's paired comparison
//! ([`super::report::PairedComparison`]): a per-(problem, seed) slope of a
//! metric against the checkpoint index, the paired difference of two arms
//! by problem with a cluster bootstrap over problems, the 20% token-match
//! rule, and a slope difference priced per million additional tokens.
//!
//! **Pairing.** Arm A is set against arm B by problem. Per problem `p`,
//! `D_p = mean_s v_A(p,s) − mean_s v_B(p,s)`, each mean over the seeds that
//! arm has a value for (at least one on each side). The pair is the
//! problem, not the seed: seed `k` of two arms are independent agent
//! sessions ([`super::stats`]). The estimate is `mean_p D_p`, so every
//! problem weighs the same.
//!
//! **Interval.** [`RESAMPLES`] cluster resamples of the problems
//! ([`cluster_resample`]), each the mean of the drawn `D_p`; the 95%
//! [`percentile_interval`] of those means. The generator is seeded from the
//! statistic's key ([`seed_for`]), so the interval is reproducible. There is
//! none below two problems.
//!
//! **Variance components.** `S²` is the sample variance of `D_p`. `Ŵ_X` is
//! arm X's pooled within-problem variance of its per-seed values,
//! `Σ_p Σ_s (v − v̄_p)² / Σ_p (n_p − 1)` over its paired problems with at
//! least two seeds; `Ŵ = Ŵ_A + Ŵ_B` is the seed variance of a one-seed
//! paired difference, unknown when either arm has no such problem. The
//! between-problem variance is `V̂ = max(0, S² − Ŵ_A/m̄_A − Ŵ_B/m̄_B)`, with
//! `m̄_X` the arm's mean seeds per paired problem, and `S²` itself when `Ŵ`
//! is unknown. `V̂` and `Ŵ` feed the sweep projection ([`super::power`]).
//!
//! **One arm alone.** [`arm_variance`] gives the same components for a single
//! arm's series, unpaired, so a one-arm pilot can size a later paired sweep:
//! `S²_A` (the variance of the arm's per-problem means), `Ŵ_A` (its pooled
//! seed variance) and `V̂_A = max(0, S²_A − Ŵ_A/m̄_A)`.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::stats::{RESAMPLES, SplitMix64, mean, seed_for};
use crate::measure::refuter_agreement::paired::{
    Z80, Z975, cluster_resample, percentile_interval, std_dev,
};

/// A problem's token spend matches the baseline arm's when it is within
/// this fraction of the baseline's spend ([`token_matched`]).
pub const TOKEN_MATCH_TOLERANCE: f64 = 0.20;

/// Per problem, one value per seed (in seed order).
pub type ProblemSeries = BTreeMap<String, Vec<f64>>;

/// Per lane stage, a [`ProblemSeries`] of the stage's tokens.
pub type StageSeries = BTreeMap<String, ProblemSeries>;

/// The ordinary least-squares slope of `y` against `x` over `points`:
/// `Σ(x−x̄)(y−ȳ) / Σ(x−x̄)²`. `None` with fewer than two points or no
/// spread in `x`.
pub fn ols_slope(points: &[(f64, f64)]) -> Option<f64> {
    if points.len() < 2 {
        return None;
    }
    let xs: Vec<f64> = points.iter().map(|p| p.0).collect();
    let ys: Vec<f64> = points.iter().map(|p| p.1).collect();
    let (x_bar, y_bar) = (mean(&xs)?, mean(&ys)?);
    let sxx: f64 = xs.iter().map(|x| (x - x_bar) * (x - x_bar)).sum();
    if sxx == 0.0 {
        return None;
    }
    let sxy: f64 = points.iter().map(|(x, y)| (x - x_bar) * (y - y_bar)).sum();
    Some(sxy / sxx)
}

/// One arm's paired difference from the baseline arm, by problem.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PairedDelta {
    /// `mean_p D_p`.
    pub estimate: f64,
    /// The problem bootstrap interval's lower bound; `null` below two
    /// problems.
    pub ci_low: Option<f64>,
    /// The interval's upper bound.
    pub ci_high: Option<f64>,
    /// The number of paired problems.
    pub problems: usize,
    /// Whether the interval excludes 0 (a reading aid, not a
    /// multiple-comparison-corrected test).
    pub excludes_zero: bool,
    /// `S²`, the sample variance of the per-problem differences; `null`
    /// below two problems.
    pub per_problem_variance: Option<f64>,
    /// `Ŵ`, the seed variance of a one-seed paired difference; `null` when
    /// either arm has no paired problem with two seeds.
    pub seed_variance: Option<f64>,
    /// `V̂`, the between-problem variance of the true difference; `null`
    /// below two problems.
    pub between_problem_variance: Option<f64>,
    /// The minimum difference this many problems detect at 80% power,
    /// two-sided α = 0.05: `(z.975 + z.80)·√(S²/n)`; `null` below two
    /// problems.
    pub mdd: Option<f64>,
}

/// Arm X's pooled within-problem variance over `problems` (those with two
/// or more seeds), and its mean seeds per problem; the variance is `None`
/// when no problem has two seeds.
fn within(series: &ProblemSeries, problems: &[&String]) -> (Option<f64>, f64) {
    let (mut ss, mut df, mut seeds) = (0.0, 0usize, 0usize);
    for p in problems {
        let xs = &series[*p];
        seeds += xs.len();
        if xs.len() >= 2 {
            let m = mean(xs).unwrap_or(0.0);
            ss += xs.iter().map(|x| (x - m) * (x - m)).sum::<f64>();
            df += xs.len() - 1;
        }
    }
    #[allow(clippy::cast_precision_loss)]
    let w = (df > 0).then(|| ss / df as f64);
    #[allow(clippy::cast_precision_loss)]
    let m = seeds as f64 / problems.len().max(1) as f64;
    (w, m)
}

/// Arm `a` set against arm `b` by problem, over the problems both have a
/// value for, its interval drawn from `key`'s stream; `None` when no
/// problem pairs.
pub fn paired_by_problem(key: &str, a: &ProblemSeries, b: &ProblemSeries) -> Option<PairedDelta> {
    let problems: Vec<&String> = a
        .iter()
        .filter(|(p, xs)| !xs.is_empty() && b.get(*p).is_some_and(|ys| !ys.is_empty()))
        .map(|(p, _)| p)
        .collect();
    let d: Vec<f64> = problems
        .iter()
        .map(|p| mean(&a[*p]).unwrap_or(0.0) - mean(&b[*p]).unwrap_or(0.0))
        .collect();
    let estimate = mean(&d)?;
    let ci = (d.len() >= 2)
        .then(|| {
            let mut rng = SplitMix64::new(seed_for(key));
            let draws: Vec<f64> = (0..RESAMPLES)
                .map(|_| {
                    let idx = cluster_resample(d.len(), &mut rng);
                    #[allow(clippy::cast_precision_loss)]
                    let m = idx.iter().map(|&i| d[i]).sum::<f64>() / idx.len() as f64;
                    m
                })
                .collect();
            percentile_interval(&draws)
        })
        .flatten();
    let s2 = std_dev(&d).map(|s| s * s);
    let ((w_a, m_a), (w_b, m_b)) = (within(a, &problems), within(b, &problems));
    let seed_variance = w_a.zip(w_b).map(|(x, y)| x + y);
    let between = s2.map(|s2| match w_a.zip(w_b) {
        Some((w_a, w_b)) => (s2 - w_a / m_a - w_b / m_b).max(0.0),
        None => s2,
    });
    #[allow(clippy::cast_precision_loss)]
    let mdd = s2.map(|s2| (Z975 + Z80) * (s2 / d.len() as f64).sqrt());
    Some(PairedDelta {
        estimate,
        ci_low: ci.map(|c| c.0),
        ci_high: ci.map(|c| c.1),
        problems: d.len(),
        excludes_zero: ci.is_some_and(|(lo, hi)| lo > 0.0 || hi < 0.0),
        per_problem_variance: s2,
        seed_variance,
        between_problem_variance: between,
        mdd,
    })
}

/// One problem's values in one arm ([`ArmVariance::per_problem`]).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProblemVariance {
    /// The problem.
    pub problem: String,
    /// One value per seed, in seed order.
    pub values: Vec<f64>,
    /// The mean of `values`.
    pub mean: f64,
    /// The sample variance of `values`; `null` below two seeds.
    pub variance: Option<f64>,
}

/// One arm's spread of a per-problem, per-seed series, unpaired
/// ([`arm_variance`]).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArmVariance {
    /// The problems with at least one value.
    pub problems: usize,
    /// `m̄_A`, the mean number of seeds per problem.
    pub mean_seeds: f64,
    /// The mean over problems of the per-problem mean.
    pub mean: f64,
    /// `S²_A`, the sample variance of the per-problem means; `null` below
    /// two problems.
    pub between_problem_variance: Option<f64>,
    /// `Ŵ_A`, the pooled within-problem (seed) variance; `null` when no
    /// problem has two seeds.
    pub seed_variance: Option<f64>,
    /// `V̂_A = max(0, S²_A − Ŵ_A/m̄_A)`, the variance of the problems' true
    /// levels; `S²_A` when `Ŵ_A` is unknown, `null` when `S²_A` is.
    pub level_variance: Option<f64>,
    /// Each problem's values, in problem order.
    pub per_problem: Vec<ProblemVariance>,
}

/// The sample variance `Σ(x − x̄)² / (n − 1)`; `None` below two values.
fn sample_variance(xs: &[f64]) -> Option<f64> {
    let m = mean(xs).filter(|_| xs.len() >= 2)?;
    #[allow(clippy::cast_precision_loss)]
    let df = (xs.len() - 1) as f64;
    Some(xs.iter().map(|x| (x - m) * (x - m)).sum::<f64>() / df)
}

/// `series`' spread as one arm alone, over the problems with at least one
/// value; `None` when there are none.
pub fn arm_variance(series: &ProblemSeries) -> Option<ArmVariance> {
    let problems: Vec<&String> = series
        .iter()
        .filter(|(_, xs)| !xs.is_empty())
        .map(|(p, _)| p)
        .collect();
    let per_problem: Vec<ProblemVariance> = problems
        .iter()
        .map(|p| {
            let values = series[*p].clone();
            ProblemVariance {
                problem: (*p).clone(),
                mean: mean(&values).unwrap_or(0.0),
                variance: sample_variance(&values),
                values,
            }
        })
        .collect();
    let means: Vec<f64> = per_problem.iter().map(|p| p.mean).collect();
    let overall = mean(&means)?;
    let between = sample_variance(&means);
    let (seed_variance, mean_seeds) = within(series, &problems);
    let level = between.map(|s2| match seed_variance {
        Some(w) => (s2 - w / mean_seeds).max(0.0),
        None => s2,
    });
    Some(ArmVariance {
        problems: problems.len(),
        mean_seeds,
        mean: overall,
        between_problem_variance: between,
        seed_variance,
        level_variance: level,
        per_problem,
    })
}

/// Whether an arm's token spend `a` on a problem is within
/// [`TOKEN_MATCH_TOLERANCE`] of the baseline's `b` (inclusive, relative to
/// `b`); `false` when either is missing or `b` is not positive.
pub fn token_matched(a: Option<f64>, b: Option<f64>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) if b > 0.0 => (a - b).abs() <= TOKEN_MATCH_TOLERANCE * b,
        _ => false,
    }
}

/// Every stage's paired token difference; `None` unless both arms record
/// stages.
pub fn stage_differences(
    key: &str,
    a: Option<&StageSeries>,
    b: Option<&StageSeries>,
) -> Option<BTreeMap<String, Option<PairedDelta>>> {
    let (a, b) = (a?, b?);
    let empty = ProblemSeries::new();
    Some(
        a.keys()
            .chain(b.keys())
            .map(|s| {
                let d = paired_by_problem(
                    &format!("{key}/{s}"),
                    a.get(s).unwrap_or(&empty),
                    b.get(s).unwrap_or(&empty),
                );
                (s.clone(), d)
            })
            .collect(),
    )
}

/// Why a slope difference is or is not priced per million tokens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PerTokenStatus {
    /// Either the slope or the token difference is missing.
    NoData,
    /// The token difference has fewer than two problems, so no interval.
    NoInterval,
    /// The token difference's interval contains 0.
    TokensIncludeZero,
    /// The token difference's interval lies below 0: the arm spends less.
    FewerTokens,
    /// Priced.
    Priced,
}

/// A slope difference per million additional tokens.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PerMillionTokens {
    /// Whether and why not it is priced.
    pub status: PerTokenStatus,
    /// `slope / (tokens / 1e6)` when `priced`; it has no interval.
    pub value: Option<f64>,
}

/// `slope`'s estimate per million of `tokens`' estimate, withheld unless
/// the token difference's interval lies above 0.
pub fn per_million_tokens(
    slope: Option<&PairedDelta>,
    tokens: Option<&PairedDelta>,
) -> PerMillionTokens {
    let withheld = |status| PerMillionTokens {
        status,
        value: None,
    };
    let (Some(slope), Some(tokens)) = (slope, tokens) else {
        return withheld(PerTokenStatus::NoData);
    };
    let (Some(_), Some(hi)) = (tokens.ci_low, tokens.ci_high) else {
        return withheld(PerTokenStatus::NoInterval);
    };
    if !tokens.excludes_zero {
        withheld(PerTokenStatus::TokensIncludeZero)
    } else if hi < 0.0 {
        withheld(PerTokenStatus::FewerTokens)
    } else {
        PerMillionTokens {
            status: PerTokenStatus::Priced,
            value: Some(slope.estimate / (tokens.estimate / 1e6)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn series(rows: &[(&str, &[f64])]) -> ProblemSeries {
        rows.iter()
            .map(|(p, xs)| ((*p).to_owned(), xs.to_vec()))
            .collect()
    }

    #[test]
    fn ols_slope_fits_a_line_and_needs_two_points() {
        let line: Vec<(f64, f64)> = (0..4)
            .map(|k| (f64::from(k), 2.0 + 0.5 * f64::from(k)))
            .collect();
        assert!((ols_slope(&line).expect("slope") - 0.5).abs() < 1e-12);
        // A gap keeps its true index: points at 0, 1 and 3.
        let gapped = [(0.0, 1.0), (1.0, 2.0), (3.0, 4.0)];
        assert!((ols_slope(&gapped).expect("slope") - 1.0).abs() < 1e-12);
        // Noisy: y = 0, 2, 1, 3 over k = 0..3 has slope 0.8.
        let noisy = [(0.0, 0.0), (1.0, 2.0), (2.0, 1.0), (3.0, 3.0)];
        assert!((ols_slope(&noisy).expect("slope") - 0.8).abs() < 1e-12);
        assert_eq!(ols_slope(&[(0.0, 1.0)]), None);
        assert_eq!(ols_slope(&[]), None);
        assert_eq!(ols_slope(&[(1.0, 1.0), (1.0, 2.0)]), None);
    }

    #[test]
    fn paired_by_problem_bootstraps_over_problems() {
        let one = paired_by_problem(
            "k",
            &series(&[("p", &[1.0, 2.0])]),
            &series(&[("p", &[0.0])]),
        )
        .expect("one problem");
        assert_eq!(one.problems, 1);
        assert_eq!((one.ci_low, one.ci_high), (None, None));
        assert!(!one.excludes_zero);
        assert_eq!(one.mdd, None);

        let a = series(&[("p", &[1.0, 3.0]), ("q", &[2.0, 2.5]), ("r", &[0.0, 1.0])]);
        let b = series(&[("p", &[1.5, 2.0]), ("q", &[2.0, 3.0]), ("r", &[0.5, 0.25])]);
        let first = paired_by_problem("k", &a, &b).expect("paired");
        assert_eq!(first, paired_by_problem("k", &a, &b).expect("paired"));
        assert_eq!(first.problems, 3);

        let same = paired_by_problem("k", &a, &a).expect("paired");
        let (lo, hi) = (same.ci_low.expect("lo"), same.ci_high.expect("hi"));
        assert!(lo <= 0.0 && 0.0 <= hi, "{lo} {hi}");
        assert!(!same.excludes_zero);

        // A problem only one arm has is not paired.
        let unmatched =
            paired_by_problem("k", &a, &series(&[("p", &[0.0]), ("z", &[9.0])])).expect("paired");
        assert_eq!(unmatched.problems, 1);
        assert_eq!(paired_by_problem("k", &a, &series(&[("z", &[1.0])])), None);
    }

    #[test]
    fn paired_variance_components_split_problem_and_seed_noise() {
        // D_p = 1, 3 (S² = 2); within: A has pooled variance 0.5 over its
        // two problems (seeds 1/2 and 3/4), B 0 (constant seeds); m̄ = 2.
        let a = series(&[("p", &[1.0, 2.0]), ("q", &[3.0, 4.0])]);
        let b = series(&[("p", &[0.5, 0.5]), ("q", &[0.5, 0.5])]);
        let d = paired_by_problem("k", &a, &b).expect("paired");
        assert!((d.estimate - 2.0).abs() < 1e-12);
        let close = |x: Option<f64>, want: f64| x.is_some_and(|x| (x - want).abs() < 1e-12);
        assert!(close(d.per_problem_variance, 2.0), "{d:?}");
        assert!(close(d.seed_variance, 0.5), "{d:?}");
        assert!(close(d.between_problem_variance, 1.75), "{d:?}");
        let mdd = d.mdd.expect("mdd");
        assert!((mdd - (Z975 + Z80) * (2.0_f64 / 2.0).sqrt()).abs() < 1e-12);

        // One seed per problem: no seed variance, V̂ = S².
        let single = paired_by_problem(
            "k",
            &series(&[("p", &[1.0]), ("q", &[3.0])]),
            &series(&[("p", &[0.0]), ("q", &[0.0])]),
        )
        .expect("paired");
        assert_eq!(single.seed_variance, None);
        assert_eq!(single.between_problem_variance, single.per_problem_variance);
    }

    #[test]
    fn arm_variance_splits_one_arms_problem_and_seed_spread() {
        // Means p 1, q 3, r 5: mean 3, S² = (4 + 0 + 4) / 2 = 4. Seed
        // variances: p none (one seed), q 2, r 8; pooled Ŵ = (2 + 8) / 2 = 5.
        // m̄ = 5/3, so V̂ = 4 − 5 / (5/3) = 1.
        let v = arm_variance(&series(&[
            ("p", &[1.0]),
            ("q", &[2.0, 4.0]),
            ("r", &[3.0, 7.0]),
            ("empty", &[]),
        ]))
        .expect("variance");
        let close = |x: Option<f64>, want: f64| x.is_some_and(|x| (x - want).abs() < 1e-12);
        assert_eq!(v.problems, 3);
        assert!(close(Some(v.mean_seeds), 5.0 / 3.0), "{v:?}");
        assert!(close(Some(v.mean), 3.0), "{v:?}");
        assert!(close(v.between_problem_variance, 4.0), "{v:?}");
        assert!(close(v.seed_variance, 5.0), "{v:?}");
        assert!(close(v.level_variance, 1.0), "{v:?}");
        assert_eq!(
            v.per_problem,
            [
                ProblemVariance {
                    problem: "p".to_owned(),
                    values: vec![1.0],
                    mean: 1.0,
                    variance: None,
                },
                ProblemVariance {
                    problem: "q".to_owned(),
                    values: vec![2.0, 4.0],
                    mean: 3.0,
                    variance: Some(2.0),
                },
                ProblemVariance {
                    problem: "r".to_owned(),
                    values: vec![3.0, 7.0],
                    mean: 5.0,
                    variance: Some(8.0),
                },
            ]
        );

        // The level variance is floored at 0.
        let noisy =
            arm_variance(&series(&[("p", &[0.0, 10.0]), ("q", &[1.0, 9.0])])).expect("variance");
        assert_eq!(noisy.level_variance, Some(0.0));

        // One seed everywhere: no seed variance, V̂ = S².
        let single = arm_variance(&series(&[("p", &[1.0]), ("q", &[3.0])])).expect("variance");
        assert_eq!(single.seed_variance, None);
        assert!(close(single.between_problem_variance, 2.0), "{single:?}");
        assert_eq!(single.level_variance, single.between_problem_variance);

        // One problem: no between-problem or level variance.
        let one = arm_variance(&series(&[("p", &[1.0, 3.0])])).expect("variance");
        assert_eq!(one.between_problem_variance, None);
        assert_eq!(one.level_variance, None);
        assert!(close(one.seed_variance, 2.0), "{one:?}");

        assert_eq!(arm_variance(&series(&[("p", &[])])), None);
        assert_eq!(arm_variance(&ProblemSeries::new()), None);
    }

    /// Per (problem, seed), the slope of `c + slope·k` over k = 0..3 with a
    /// distinct intercept `c`.
    fn fitted(slope_of: &dyn Fn(usize) -> f64, salt: f64) -> ProblemSeries {
        (0..4)
            .map(|p| {
                let seeds = (0..3)
                    .map(|s| {
                        #[allow(clippy::cast_precision_loss)]
                        let c = salt + p as f64 * 1.7 + s as f64 * 0.31;
                        let points: Vec<(f64, f64)> = (0..4)
                            .map(|k| (f64::from(k), c + slope_of(p) * f64::from(k)))
                            .collect();
                        ols_slope(&points).expect("slope")
                    })
                    .collect();
                (format!("p{p}"), seeds)
            })
            .collect()
    }

    #[test]
    fn paired_by_problem_recovers_a_known_slope_difference() {
        let a = fitted(&|_| 0.3, 5.0);
        let b = fitted(&|_| 0.1, -2.0);
        let d = paired_by_problem("synthetic", &a, &b).expect("paired");
        assert!((d.estimate - 0.2).abs() < 1e-12, "{d:?}");
        assert_eq!(d.problems, 4);
        let (lo, hi) = (d.ci_low.expect("lo"), d.ci_high.expect("hi"));
        assert!(
            (lo - 0.2).abs() < 1e-12 && (hi - 0.2).abs() < 1e-12,
            "{lo} {hi}"
        );

        // Per-problem slope differences 0.1, 0.2, 0.3, 0.4.
        #[allow(clippy::cast_precision_loss)]
        let a = fitted(&|p| 0.1 + 0.1 * (p as f64 + 1.0), 1.0);
        let b = fitted(&|_| 0.1, 0.0);
        let d = paired_by_problem("synthetic", &a, &b).expect("paired");
        assert!((d.estimate - 0.25).abs() < 1e-12, "{d:?}");
        let (lo, hi) = (d.ci_low.expect("lo"), d.ci_high.expect("hi"));
        assert!(
            0.1 - 1e-12 <= lo && hi <= 0.4 + 1e-12 && lo < hi,
            "{lo} {hi}"
        );
        assert!(d.excludes_zero);
    }

    #[test]
    fn token_match_is_inclusive_at_twenty_percent_of_the_baseline() {
        assert!(token_matched(Some(120.0), Some(100.0)));
        assert!(!token_matched(Some(121.0), Some(100.0)));
        assert!(token_matched(Some(80.0), Some(100.0)));
        assert!(!token_matched(Some(79.0), Some(100.0)));
        assert!(token_matched(Some(100.0), Some(100.0)));
        assert!(!token_matched(Some(0.0), Some(0.0)));
        assert!(!token_matched(Some(10.0), None));
        assert!(!token_matched(None, Some(10.0)));
    }

    #[test]
    fn stage_token_differences_pair_only_arms_that_both_record_stages() {
        let stages = |planning: f64| -> StageSeries {
            [
                (
                    "planning".to_owned(),
                    series(&[("p", &[planning]), ("q", &[planning + 1.0])]),
                ),
                (
                    "code_review".to_owned(),
                    series(&[("p", &[1.0]), ("q", &[1.0])]),
                ),
            ]
            .into_iter()
            .collect()
        };
        let (a, b) = (stages(10.0), stages(4.0));
        assert_eq!(stage_differences("k", Some(&a), None), None);
        assert_eq!(stage_differences("k", None, Some(&b)), None);
        let d = stage_differences("k", Some(&a), Some(&b)).expect("both record stages");
        let planning = d["planning"].as_ref().expect("planning");
        assert_eq!((planning.estimate, planning.problems), (6.0, 2));
        assert_eq!(d["code_review"].as_ref().expect("review").estimate, 0.0);
    }

    fn paired(estimate: f64, ci: Option<(f64, f64)>) -> PairedDelta {
        PairedDelta {
            estimate,
            ci_low: ci.map(|c| c.0),
            ci_high: ci.map(|c| c.1),
            problems: 3,
            excludes_zero: ci.is_some_and(|(lo, hi)| lo > 0.0 || hi < 0.0),
            per_problem_variance: None,
            seed_variance: None,
            between_problem_variance: None,
            mdd: None,
        }
    }

    #[test]
    fn per_million_tokens_divides_by_the_token_difference_in_millions() {
        let slope = paired(0.03, Some((0.01, 0.05)));
        let priced = per_million_tokens(
            Some(&slope),
            Some(&paired(300_000.0, Some((100_000.0, 500_000.0)))),
        );
        assert_eq!(priced.status, PerTokenStatus::Priced);
        assert!((priced.value.expect("value") - 0.1).abs() < 1e-12);
        let status = |s: Option<&PairedDelta>, t: Option<PairedDelta>| {
            per_million_tokens(s, t.as_ref()).status
        };
        assert_eq!(
            status(None, Some(paired(1.0, Some((0.5, 2.0))))),
            PerTokenStatus::NoData
        );
        assert_eq!(status(Some(&slope), None), PerTokenStatus::NoData);
        assert_eq!(
            status(Some(&slope), Some(paired(1.0, None))),
            PerTokenStatus::NoInterval
        );
        assert_eq!(
            status(Some(&slope), Some(paired(1.0, Some((-1.0, 3.0))))),
            PerTokenStatus::TokensIncludeZero
        );
        assert_eq!(
            status(Some(&slope), Some(paired(-5.0, Some((-8.0, -2.0))))),
            PerTokenStatus::FewerTokens
        );
        assert_eq!(per_million_tokens(None, None).value, None);
    }
}
