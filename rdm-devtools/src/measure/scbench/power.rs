//! `rdm-measure scbench power`: the dry-run projection that sizes a sweep.
//! It reads no run and makes no call.
//!
//! A paired comparison ([`super::slopes`]) has per-problem differences
//! `D_p` with variance `V + W/m`: `V` the between-problem variance of the
//! true difference, `W` the seed variance of a one-seed paired difference,
//! and `m` the seeds each arm runs per problem. At two-sided α = 0.05 and
//! 80% power, by the normal approximation, an effect `δ` needs
//!
//! ```text
//! n(m) = max(2, ⌈(z.975 + z.80)² · (V + W/m) / δ²⌉)
//! ```
//!
//! problems ([`problems_needed`]), and `n` problems detect
//! `mdd(n, m) = (z.975 + z.80) · √((V + W/m) / n)` ([`mdd`]). The normal
//! approximation slightly undercounts at small `n`: a t quantile would add
//! about one or two problems near `n ≈ 20`.
//!
//! The same formula sizes a slope difference (`--effect`, `--variance`,
//! `--seed-variance`) and a token difference (`--token-difference`,
//! `--token-variance`, `--token-seed-variance`). The report's paired
//! comparison gives `between_problem_variance` (`V̂`) and `seed_variance`
//! (`Ŵ`) to feed it.

use std::io::Write;

use serde::Serialize;

use crate::measure::refuter_agreement::paired::{Z80, Z975};

/// The significance level the projection is for (two-sided).
pub const ALPHA: f64 = 0.05;
/// The power the projection is for.
pub const POWER: f64 = 0.80;
/// The seed counts projected when `--seeds` is not given.
pub const DEFAULT_SEEDS: [u64; 4] = [1, 2, 3, 5];

/// What `scbench power` prints.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// A markdown table per target.
    Markdown,
    /// The [`Projection`] as JSON.
    Json,
}

/// One effect to size, with its variance components.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Target {
    /// The difference to detect (`δ`).
    pub effect: f64,
    /// The between-problem variance `V`.
    pub variance: f64,
    /// The one-seed paired seed variance `W` (0 when not given).
    pub seed_variance: f64,
}

/// Options for [`run`].
#[derive(Debug, Clone)]
pub struct ProjectionOptions {
    /// A slope difference to size.
    pub slope: Option<Target>,
    /// A token difference to size.
    pub tokens: Option<Target>,
    /// The seed counts to project.
    pub seeds: Vec<u64>,
    /// What to print.
    pub format: Format,
}

/// One seed count's requirement.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SeedRow {
    /// Seeds per arm and problem (`m`).
    pub seeds: u64,
    /// Problems needed.
    pub problems: u64,
    /// Units each arm runs: `problems · seeds`.
    pub units_per_arm: u64,
}

/// One target's projection.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TargetProjection {
    /// The difference to detect.
    pub effect: f64,
    /// `V`.
    pub between_problem_variance: f64,
    /// `W`.
    pub seed_variance: f64,
    /// Per seed count, in the order given.
    pub by_seeds: Vec<SeedRow>,
}

/// The whole projection.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Projection {
    /// [`ALPHA`].
    pub alpha: f64,
    /// [`POWER`].
    pub power: f64,
    /// The approximation used.
    pub method: String,
    /// The slope difference's projection, when asked for.
    pub slope: Option<TargetProjection>,
    /// The token difference's projection, when asked for.
    pub tokens: Option<TargetProjection>,
}

fn z_sum_squared() -> f64 {
    (Z975 + Z80) * (Z975 + Z80)
}

/// Problems needed to detect `effect` at 80% power, two-sided α = 0.05,
/// with `seeds` per arm: `max(2, ⌈(z.975+z.80)²·(V + W/m)/δ²⌉)`.
///
/// # Errors
///
/// When the effect is not positive, a variance is negative or both are 0,
/// or `seeds` is 0.
pub fn problems_needed(
    effect: f64,
    between_variance: f64,
    seed_variance: f64,
    seeds: u64,
) -> Result<u64, String> {
    if !(effect.is_finite() && effect > 0.0) {
        return Err(format!("the effect must be positive, not {effect}"));
    }
    for (what, v) in [
        ("between-problem", between_variance),
        ("seed", seed_variance),
    ] {
        if !(v.is_finite() && v >= 0.0) {
            return Err(format!("the {what} variance must be 0 or more, not {v}"));
        }
    }
    if between_variance == 0.0 && seed_variance == 0.0 {
        return Err("the variances cannot both be 0".to_owned());
    }
    if seeds == 0 {
        return Err("seeds must be at least 1".to_owned());
    }
    #[allow(clippy::cast_precision_loss)]
    let var = between_variance + seed_variance / seeds as f64;
    let n = (z_sum_squared() * var / (effect * effect)).ceil();
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    Ok((n as u64).max(2))
}

/// The minimum difference `problems` detect at 80% power, two-sided
/// α = 0.05, with `seeds` per arm: `(z.975+z.80)·√((V + W/m)/n)`.
pub fn mdd(problems: f64, between_variance: f64, seed_variance: f64, seeds: u64) -> f64 {
    #[allow(clippy::cast_precision_loss)]
    let var = between_variance + seed_variance / seeds as f64;
    (Z975 + Z80) * (var / problems).sqrt()
}

/// `t` projected over `seeds`, its errors naming the flags in `flags`
/// (effect, variance, seed variance).
fn project_target(t: &Target, seeds: &[u64], flags: [&str; 3]) -> Result<TargetProjection, String> {
    if !(t.effect.is_finite() && t.effect > 0.0) {
        return Err(format!("{}: must be positive, not {}", flags[0], t.effect));
    }
    for (flag, v) in [(flags[1], t.variance), (flags[2], t.seed_variance)] {
        if !(v.is_finite() && v >= 0.0) {
            return Err(format!("{flag}: must be 0 or more, not {v}"));
        }
    }
    if t.variance == 0.0 && t.seed_variance == 0.0 {
        return Err(format!(
            "{} and {}: cannot both be 0 (no variance needs no sample)",
            flags[1], flags[2]
        ));
    }
    let by_seeds = seeds
        .iter()
        .map(|&m| {
            let problems = problems_needed(t.effect, t.variance, t.seed_variance, m)?;
            Ok(SeedRow {
                seeds: m,
                problems,
                units_per_arm: problems * m,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok(TargetProjection {
        effect: t.effect,
        between_problem_variance: t.variance,
        seed_variance: t.seed_variance,
        by_seeds,
    })
}

/// The projection of every target in `opts`.
///
/// # Errors
///
/// When no target is given, `--seeds` is empty or holds 0, or a target is
/// invalid ([`problems_needed`]); each error names the flag.
pub fn project(opts: &ProjectionOptions) -> Result<Projection, String> {
    if opts.slope.is_none() && opts.tokens.is_none() {
        return Err(
            "give --effect and --variance, or --token-difference and --token-variance".to_owned(),
        );
    }
    if opts.seeds.is_empty() || opts.seeds.contains(&0) {
        return Err("--seeds: every seed count must be at least 1".to_owned());
    }
    Ok(Projection {
        alpha: ALPHA,
        power: POWER,
        method: "normal approximation, paired by problem".to_owned(),
        slope: opts
            .slope
            .as_ref()
            .map(|t| {
                project_target(
                    t,
                    &opts.seeds,
                    ["--effect", "--variance", "--seed-variance"],
                )
            })
            .transpose()?,
        tokens: opts
            .tokens
            .as_ref()
            .map(|t| {
                project_target(
                    t,
                    &opts.seeds,
                    [
                        "--token-difference",
                        "--token-variance",
                        "--token-seed-variance",
                    ],
                )
            })
            .transpose()?,
    })
}

/// `x` with at most six significant decimals, trailing zeros dropped.
fn num(x: f64) -> String {
    let s = format!("{x:.6}");
    s.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// Renders `p` as markdown.
pub fn render_markdown(p: &Projection) -> String {
    let mut out = String::from("# SlopCodeBench sweep projection\n\n");
    for (title, t) in [
        ("Slope difference", &p.slope),
        ("Token difference", &p.tokens),
    ] {
        let Some(t) = t else { continue };
        out.push_str(&format!(
            "## {title} {}\n\nBetween-problem variance {}, seed variance {}.\n\n",
            num(t.effect),
            num(t.between_problem_variance),
            num(t.seed_variance)
        ));
        out.push_str("| seeds per arm | problems | units per arm |\n| --- | --- | --- |\n");
        for r in &t.by_seeds {
            out.push_str(&format!(
                "| {} | {} | {} |\n",
                r.seeds, r.problems, r.units_per_arm
            ));
        }
        out.push('\n');
    }
    out.push_str(&format!(
        "Two-sided α = {}, {}% power, {}; at small problem counts a t quantile would add \
         about one or two problems.\n",
        num(p.alpha),
        num(p.power * 100.0),
        p.method
    ));
    out
}

/// Runs `scbench power`, printing the projection; returns the exit code.
///
/// # Errors
///
/// As [`project`].
pub fn run(opts: &ProjectionOptions, stdout: &mut dyn Write) -> Result<u8, String> {
    let p = project(opts)?;
    let text = match opts.format {
        Format::Markdown => render_markdown(&p),
        Format::Json => serde_json::to_string_pretty(&p).map_err(|e| e.to_string())? + "\n",
    };
    let _ = stdout.write_all(text.as_bytes());
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn problems_needed_matches_the_hand_computed_slope_case() {
        // (z.975 + z.80)² = 7.848879734349088.
        assert!((z_sum_squared() - 7.848_879_734_349_088).abs() < 1e-12);
        let n = |m| problems_needed(0.1, 0.02, 0.04, m).expect("valid");
        assert_eq!([n(1), n(2), n(4)], [48, 32, 24]);
        for m in [1, 2, 5] {
            assert_eq!(problems_needed(0.1, 0.04, 0.0, m), Ok(32), "seeds {m}");
        }
        // A huge effect still needs two problems.
        assert_eq!(problems_needed(100.0, 0.02, 0.04, 1), Ok(2));
    }

    #[test]
    fn problems_needed_matches_the_hand_computed_token_case() {
        let n = |m| problems_needed(1e5, 4e10, 8e10, m).expect("valid");
        assert_eq!([n(1), n(2)], [95, 63]);
    }

    #[test]
    fn mdd_inverts_problems_needed() {
        assert!((mdd(31.395_518_937_396_35, 0.04, 0.0, 1) - 0.1).abs() < 1e-12);
        let d = mdd(48.0, 0.02, 0.04, 1);
        // Just above the MDD of 48 problems, 48 suffice.
        assert!(
            d < 0.1 && problems_needed(d * 1.000_001, 0.02, 0.04, 1) == Ok(48),
            "{d}"
        );
    }

    #[test]
    fn invalid_targets_are_refused() {
        assert!(problems_needed(0.0, 0.1, 0.1, 1).is_err());
        assert!(problems_needed(-0.1, 0.1, 0.1, 1).is_err());
        assert!(problems_needed(0.1, -0.1, 0.1, 1).is_err());
        assert!(problems_needed(0.1, 0.1, -0.1, 1).is_err());
        assert!(problems_needed(0.1, 0.0, 0.0, 1).is_err());
        assert!(problems_needed(0.1, 0.1, 0.0, 0).is_err());

        let target = |effect, variance, seed_variance| Target {
            effect,
            variance,
            seed_variance,
        };
        let opts = |slope, tokens, seeds: &[u64]| ProjectionOptions {
            slope,
            tokens,
            seeds: seeds.to_vec(),
            format: Format::Json,
        };
        let err = |o: ProjectionOptions| project(&o).expect_err("refused");
        assert!(err(opts(None, None, &[1])).contains("--effect"));
        assert!(err(opts(Some(target(0.0, 1.0, 0.0)), None, &[1])).starts_with("--effect:"));
        assert!(err(opts(Some(target(0.1, -1.0, 0.0)), None, &[1])).starts_with("--variance:"));
        assert!(
            err(opts(None, Some(target(1.0, 1.0, -2.0)), &[1]))
                .starts_with("--token-seed-variance:")
        );
        assert!(
            err(opts(None, Some(target(1.0, 0.0, 0.0)), &[1])).starts_with("--token-variance and")
        );
        assert!(err(opts(Some(target(0.1, 1.0, 0.0)), None, &[2, 0])).starts_with("--seeds:"));
        assert!(err(opts(Some(target(0.1, 1.0, 0.0)), None, &[])).starts_with("--seeds:"));
        let ok = project(&opts(Some(target(0.1, 0.02, 0.04)), None, &[1, 2])).expect("valid");
        let rows = &ok.slope.expect("slope").by_seeds;
        assert_eq!(
            rows.iter()
                .map(|r| (r.seeds, r.problems, r.units_per_arm))
                .collect::<Vec<_>>(),
            [(1, 48, 48), (2, 32, 64)]
        );
        assert_eq!(ok.tokens, None);
    }
}
