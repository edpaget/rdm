//! Pure paired-comparison statistics for the refuter profile replay
//! ([`super::replay`], [`super::replay_score`]): the exact McNemar test, the
//! paired minimum detectable difference, Kish's effective sample size, the
//! percentile interval and the cluster resample.
//!
//! Nothing here reads a file or a clock; the resampler takes its generator
//! from the caller, so every interval is reproducible from a seed.

use crate::measure::scbench::stats::SplitMix64;

/// The two-sided 95% normal quantile, `z_{0.975}`.
pub const Z975: f64 = 1.959_963_984_540_054;
/// The 80%-power normal quantile, `z_{0.80}`.
pub const Z80: f64 = 0.841_621_233_572_914_3;

/// The exact two-sided McNemar p-value for `b` and `c` discordant pairs:
/// `min(1, 2·Σ_{k=0}^{min(b,c)} C(b+c,k)·2^−(b+c))`, and 1 when `b + c = 0`.
/// Each binomial term is formed in log space, so several thousand pairs stay
/// exact to `f64`.
pub fn mcnemar_exact(b: u64, c: u64) -> f64 {
    let n = b + c;
    if n == 0 {
        return 1.0;
    }
    #[allow(clippy::cast_precision_loss)]
    let nf = n as f64;
    let ln_half_n = -nf * std::f64::consts::LN_2;
    let mut ln_choose = 0.0_f64;
    let mut terms = Vec::new();
    for k in 0..=b.min(c) {
        if k > 0 {
            #[allow(clippy::cast_precision_loss)]
            let (num, den) = ((n - k + 1) as f64, k as f64);
            ln_choose += num.ln() - den.ln();
        }
        terms.push(ln_choose + ln_half_n);
    }
    let max = terms.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let sum: f64 = terms.iter().map(|t| (t - max).exp()).sum();
    (2.0 * (max + sum.ln()).exp()).min(1.0)
}

/// The paired sample size Connor (1987) requires to detect a difference
/// `delta` at 80% power, two-sided α = 0.05, given discordance `p_d`:
/// `(z_{.975}·√p_d + z_{.80}·√(p_d−δ²))² / δ²`.
pub fn n_required(delta: f64, p_d: f64) -> f64 {
    let a = Z975 * p_d.sqrt() + Z80 * (p_d - delta * delta).max(0.0).sqrt();
    a * a / (delta * delta)
}

/// The minimum detectable paired difference for `n` items at discordance
/// `p_d`: the `δ` in `(0, √p_d)` with `n_required(δ, p_d) = n`, by
/// bisection. `None` when nothing is estimable: no discordance was observed
/// (`p_d = 0`), or `n` is too small for even the largest possible
/// difference (`n < z_{.975}²`).
pub fn mdd_paired(n: f64, p_d: f64) -> Option<f64> {
    if p_d.is_nan() || p_d <= 0.0 || n.is_nan() || n <= 0.0 {
        return None;
    }
    let top = p_d.sqrt();
    if n < n_required(top, p_d) {
        return None;
    }
    let (mut lo, mut hi) = (0.0_f64, top);
    for _ in 0..200 {
        let mid = 0.5 * (lo + hi);
        if mid <= 0.0 {
            break;
        }
        // `n_required` falls as δ grows: too many needed means δ is too small.
        if n_required(mid, p_d) > n {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    Some(0.5 * (lo + hi))
}

/// The minimum detectable difference of a comparison whose difference has the
/// standard error `se`: `(z_{.975} + z_{.80})·se`, at 80% power and two-sided
/// α = 0.05.
pub fn mdd_of_se(se: f64) -> f64 {
    (Z975 + Z80) * se
}

/// `mdd` when it is estimable: a zero or non-finite MDD comes from a
/// degenerate input (a single cluster, or no discordance, collapses every
/// bootstrap resample onto the same Δ) and is `None`, never a threshold.
pub fn estimable_mdd(mdd: Option<f64>) -> Option<f64> {
    mdd.filter(|m| m.is_finite() && *m > 0.0)
}

/// Kish's effective sample size `(Σw)² / Σw²` (0 for no weights).
pub fn kish_n_eff(weights: &[f64]) -> f64 {
    let s: f64 = weights.iter().sum();
    let s2: f64 = weights.iter().map(|w| w * w).sum();
    if s2 > 0.0 { s * s / s2 } else { 0.0 }
}

/// The 95% percentile interval of bootstrap draws: with the valid draws
/// sorted as `v[0..m)`, `(v[⌊0.025(m−1)⌋], v[⌈0.975(m−1)⌉])`. `None` when
/// there are no draws.
pub fn percentile_interval(draws: &[f64]) -> Option<(f64, f64)> {
    if draws.is_empty() {
        return None;
    }
    let mut v = draws.to_vec();
    v.sort_by(f64::total_cmp);
    #[allow(clippy::cast_precision_loss)]
    let last = (v.len() - 1) as f64;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let (lo, hi) = (
        (0.025 * last).floor() as usize,
        (0.975 * last).ceil() as usize,
    );
    Some((v[lo], v[hi.min(v.len() - 1)]))
}

/// The sample standard deviation of `xs` (`None` below two values).
pub fn std_dev(xs: &[f64]) -> Option<f64> {
    if xs.len() < 2 {
        return None;
    }
    #[allow(clippy::cast_precision_loss)]
    let n = xs.len() as f64;
    let mean = xs.iter().sum::<f64>() / n;
    let ss: f64 = xs.iter().map(|x| (x - mean) * (x - mean)).sum();
    Some((ss / (n - 1.0)).sqrt())
}

/// One cluster resample: `clusters` indices in `[0, clusters)`, drawn with
/// replacement from `rng`.
pub fn cluster_resample(clusters: usize, rng: &mut SplitMix64) -> Vec<usize> {
    (0..clusters)
        .map(|_| {
            // A cluster count is far below 2^32.
            #[allow(clippy::cast_possible_truncation)]
            let i = (rng.next_u64() % clusters as u64) as usize;
            i
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The reference: binomial terms by the multiplicative recurrence in
    /// linear space, `P(0) = 2^−n`, `P(k) = P(k−1)·(n−k+1)/k`.
    fn reference(b: u64, c: u64) -> f64 {
        let n = b + c;
        #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
        let mut p = 2f64.powi(-(n as i32));
        let mut sum = p;
        for k in 1..=b.min(c) {
            #[allow(clippy::cast_precision_loss)]
            {
                p *= (n - k + 1) as f64 / k as f64;
            }
            sum += p;
        }
        (2.0 * sum).min(1.0)
    }

    #[test]
    fn mcnemar_exact_matches_binomial_reference() {
        assert!((mcnemar_exact(1, 6) - 0.125).abs() < 1e-15);
        assert!((mcnemar_exact(6, 1) - 0.125).abs() < 1e-15, "symmetric");
        assert!((mcnemar_exact(0, 10) - 0.001_953_125).abs() < 1e-15);
        assert_eq!(mcnemar_exact(5, 5), 1.0);
        assert_eq!(mcnemar_exact(0, 0), 1.0);
        let p = mcnemar_exact(40, 60);
        assert!((p - reference(40, 60)).abs() < 1e-12, "{p}");
        let big = mcnemar_exact(1500, 1700);
        assert!(big > 0.0 && big < 1.0 && big.is_finite(), "{big}");
    }

    #[test]
    fn mdd_at_80_power_matches_the_paired_formula() {
        let mdd = mdd_paired(311.59, 0.10).unwrap_or(f64::NAN);
        assert!((mdd - 0.05).abs() < 1e-3, "{mdd}");
        for (n, p) in [(100.0, 0.1), (259.0, 0.05), (5000.0, 0.3)] {
            let d = mdd_paired(n, p).unwrap_or(f64::NAN);
            assert!((n_required(d, p) - n).abs() < 1e-6, "{n} {p} {d}");
        }
        assert_eq!(mdd_paired(100.0, 0.0), None, "no discordance");
        assert_eq!(mdd_paired(2.0, 0.1), None, "too few items");
    }

    #[test]
    fn a_zero_or_non_finite_mdd_is_not_estimable() {
        assert_eq!(estimable_mdd(Some(0.0)), None);
        assert_eq!(estimable_mdd(Some(-0.0)), None);
        assert_eq!(estimable_mdd(Some(f64::NAN)), None);
        assert_eq!(estimable_mdd(Some(f64::INFINITY)), None);
        assert_eq!(estimable_mdd(None), None);
        assert_eq!(estimable_mdd(Some(0.1)), Some(0.1));
    }

    #[test]
    fn kish_and_percentile_and_sd() {
        assert_eq!(kish_n_eff(&[1.0, 1.0, 1.0]), 3.0);
        assert!((kish_n_eff(&[2.0, 2.0, 1.0, 1.0]) - 3.6).abs() < 1e-12);
        assert_eq!(kish_n_eff(&[]), 0.0);
        let draws: Vec<f64> = (0..101).map(f64::from).collect();
        assert_eq!(percentile_interval(&draws), Some((2.0, 98.0)));
        assert_eq!(percentile_interval(&[]), None);
        assert_eq!(percentile_interval(&[0.5]), Some((0.5, 0.5)));
        assert_eq!(std_dev(&[1.0]), None);
        assert!((std_dev(&[1.0, 3.0]).unwrap_or(0.0) - 2f64.sqrt()).abs() < 1e-12);
    }

    #[test]
    fn cluster_resample_is_seeded_and_in_range() {
        let a = cluster_resample(7, &mut SplitMix64::new(3));
        let b = cluster_resample(7, &mut SplitMix64::new(3));
        assert_eq!(a, b);
        assert_eq!(a.len(), 7);
        assert!(a.iter().all(|&i| i < 7));
    }
}
