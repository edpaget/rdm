//! The scorer and report of `rdm-measure replay-refuter-corpus`
//! ([`super::replay`]).
//!
//! **Decisions.** Arm `a` replays item `i` `R ≥ 3` times. Its decision
//! `r_ia` is the `refuted` value more than `R/2` of the replicates returned;
//! a failed replicate counts for neither side, and with no such majority the
//! arm has no decision. An item is *complete* when both arms decided. The
//! scored set `S` of a mode is its complete headline items (`addressed`,
//! judge-labelled `refuted` and `survived`), each weighted
//! `w = 1 / (πlabel · πreplay)`.
//!
//! **Rates** (weighted, per mode and arm): false-keep
//! `FK = Σ_nd w(1−r) / Σ_nd w` over the not-defect items, false-drop
//! `FD = Σ_d w·r / Σ_d w` over the defects, the `inScope: false` share of
//! `S` (a replicate majority returned `inScope: false`), and the flip rate,
//! the share of items with all `R` replicates valid that were not unanimous.
//! `ΔFK` and `ΔFD` are `B − A` over the same items; `b` (A refutes, B keeps)
//! and `c` (A keeps, B refutes) are raw counts, with the exact McNemar p
//! ([`super::paired::mcnemar_exact`]). Tokens per item are the mean over an
//! arm's successful replicates of all four classes; `Δtok` is their paired,
//! weighted mean difference, and the per-million figures are
//! `100 · Δ / (Δtok / 10^6)`, percentage points per million additional
//! tokens per item.
//!
//! **Intervals.** Per mode, the review ids of `S` are resampled with
//! replacement (`--bootstrap` resamples, [`SplitMix64`] seeded from
//! `sha256("rdm-refuter-replay\0{seed}\0{mode}")`), and every statistic is
//! computed on the same resamples, so differences and ratios are joint. A
//! resample whose statistic has a zero denominator is skipped and the valid
//! count is reported. The interval is the percentile pair of
//! [`super::paired::percentile_interval`].
//!
//! **Power.** For FK and FD, the minimum detectable difference at 80% power
//! ([`super::paired::mdd_paired`]) at Kish's effective size of the
//! denominator set and its weighted discordance, beside
//! `(z_{.975}+z_{.80})·SE_boot(Δ)`; for `Δtok`, the bootstrap-SE figure
//! only. Each observed `|Δ|` is reported as exceeding its MDD or inside it.
//!
//! **Strata.** The headline is also scored per corpus `project`, each
//! project's rows alone, beside all projects.
//!
//! The report is rendered from aggregates only: no finding, document,
//! rationale, item id or review id reaches it.

use std::collections::BTreeMap;

use sha2::{Digest, Sha256};

use super::paired::{
    Z80, Z975, cluster_resample, kish_n_eff, mcnemar_exact, mdd_paired, percentile_interval,
    std_dev,
};
use super::replay::{
    Arm, CLASSES, MODES, Plan, ReplayItem, ReplayOptions, SKIP_REASONS, World, decided,
    item_cap_line, record_tokens,
};
use crate::measure::jsjson::{JsValue, obj};
use crate::measure::jsnum::to_locale_en_us;
use crate::measure::scbench::stats::SplitMix64;

/// The labels file's `instrument`.
pub const LABELS_INSTRUMENT: &str = super::labels::INSTRUMENT;
/// The per-million unit the report states.
pub const PER_MILLION_UNIT: &str = "percentage points per 1M additional tokens per item";
/// The default bootstrap resamples.
pub const DEFAULT_BOOTSTRAP: usize = 2000;
/// The sentence the power section ends with.
pub const COULD_NOT_TELL: &str = "A difference inside the MDD whose interval includes 0 reads as could-not-tell, not as no difference.";
/// The note a per-million ratio carries when `Δtok` is not distinguishable
/// from 0.
pub const NOT_INFORMATIVE: &str =
    "token difference not distinguishable from 0; interval not informative";
/// Why plan-mode `inScope: false` is near zero by construction.
pub const PLAN_IN_SCOPE_NOTE: &str = "the canonical refuter prompt asks for `inScope` only in code mode with an approved plan (or a follow-up), so the plan-mode rate is near zero by construction";

// ---------------------------------------------------------------- labels

/// One labelled item.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LabelRec {
    /// Defect (`true`), not a defect (`false`), or unlabelled.
    pub verdict: Option<bool>,
    /// Its inclusion probability.
    pub inclusion_probability: f64,
}

/// A loaded labels file.
#[derive(Debug, Clone)]
pub struct Labels {
    /// The file's sha256.
    pub sha256: String,
    /// Its `header` value.
    pub header: JsValue,
    /// The `set: "label"` records by id.
    pub by_id: BTreeMap<String, LabelRec>,
}

/// Parses a labels file, keeping only `set: "label"` records.
///
/// # Errors
///
/// No labels header, or a header naming another corpus than `corpus_sha`.
pub fn load_labels(text: &str, corpus_sha: &str) -> Result<Labels, String> {
    let mut lines = text.lines().filter(|l| !l.trim().is_empty());
    let header = lines
        .next()
        .and_then(|l| JsValue::parse(l).ok())
        .and_then(|h| h.get("header").cloned())
        .filter(|h| h.get("instrument").and_then(JsValue::as_str) == Some(LABELS_INSTRUMENT))
        .ok_or("the labels file has no label-refuter-corpus header line")?;
    let theirs = header
        .get("corpus")
        .and_then(|c| c.get("sha256"))
        .and_then(JsValue::as_str)
        .unwrap_or("");
    if theirs != corpus_sha {
        return Err(format!(
            "the labels file was written for corpus sha256 {theirs}, but this corpus is {corpus_sha}"
        ));
    }
    let mut by_id = BTreeMap::new();
    for l in lines {
        let Ok(r) = JsValue::parse(l) else { continue };
        if r.get("set").and_then(JsValue::as_str) != Some("label") {
            continue;
        }
        let Some(id) = r.get("id").and_then(JsValue::as_str) else {
            continue;
        };
        let verdict = match r.get("verdict").and_then(JsValue::as_str) {
            Some("defect") => Some(true),
            Some("not-defect") => Some(false),
            _ => None,
        };
        by_id.insert(
            id.to_owned(),
            LabelRec {
                verdict,
                inclusion_probability: r
                    .get("inclusionProbability")
                    .and_then(JsValue::as_f64)
                    .unwrap_or(1.0),
            },
        );
    }
    Ok(Labels {
        sha256: super::corpus::sha256(text),
        header,
        by_id,
    })
}

// ---------------------------------------------------------------- the table

/// Mean tokens per successful replicate, by class.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct TokenMeans {
    /// Uncached input.
    pub input: f64,
    /// Output.
    pub output: f64,
    /// Cache reads.
    pub cache_read: f64,
    /// Cache writes.
    pub cache_write: f64,
}

impl TokenMeans {
    /// All four classes.
    pub fn total(&self) -> f64 {
        self.input + self.output + self.cache_read + self.cache_write
    }
}

/// One item's outcome under one arm.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ArmCell {
    /// The replicate-majority decision (`true`: refuted).
    pub decision: Option<bool>,
    /// Whether a replicate majority returned `inScope: false` (`None`
    /// without a decision).
    pub in_scope_false: Option<bool>,
    /// Whether all `R` replicates agreed (`None` unless all `R` are valid).
    pub unanimous: Option<bool>,
    /// Mean tokens over the successful replicates.
    pub tokens: Option<TokenMeans>,
}

/// One selected item's row.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    /// `code` or `plan`.
    pub mode: String,
    /// The bootstrap cluster.
    pub review_id: String,
    /// The item's corpus project.
    pub project: String,
    /// The item's class.
    pub class: &'static str,
    /// For `unlabelled`: `refuted` or `survived`.
    pub unlabelled_kind: Option<&'static str>,
    /// The truth (`true`: defect).
    pub truth: Option<bool>,
    /// `1 / (πlabel · πreplay)`.
    pub weight: f64,
    /// Below the finder-confidence floor.
    pub below_floor: bool,
    /// Arm A, then arm B.
    pub cells: [ArmCell; 2],
}

impl Row {
    fn headline(&self) -> bool {
        matches!(self.class, "addressed" | "refuted" | "survived") && self.truth.is_some()
    }

    fn complete(&self) -> bool {
        self.cells[0].decision.is_some() && self.cells[1].decision.is_some()
    }

    fn r(&self, a: usize) -> f64 {
        if self.cells[a].decision == Some(true) {
            1.0
        } else {
            0.0
        }
    }
}

/// One arm's call counts for a mode.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ArmCalls {
    /// Calls with a decision.
    pub done: usize,
    /// Calls without one.
    pub failed: usize,
    /// Tokens over every call.
    pub tokens: f64,
    /// Tokens over the failed calls.
    pub failed_tokens: f64,
}

/// The rows of every selected item, and the call counts per mode and arm.
#[derive(Debug, Clone, Default)]
pub struct DecisionTable {
    /// One row per dispatchable selected item.
    pub rows: Vec<Row>,
    /// Per mode: arm A's and arm B's calls.
    pub calls: BTreeMap<String, [ArmCalls; 2]>,
    /// Replicates per item and arm.
    pub replicates: usize,
}

fn rec_str<'a>(r: &'a JsValue, k: &str) -> Option<&'a str> {
    r.get(k).and_then(JsValue::as_str)
}

fn rec_arm_is(r: &JsValue, arm: &Arm) -> bool {
    let a = r.get("arm");
    let g = |k: &str| a.and_then(|a| a.get(k)).and_then(JsValue::as_str);
    g("model") == Some(arm.model.as_str()) && g("effort") == Some(arm.effort.as_str())
}

/// The decision table: for each `(item, prompt sha)`, each arm's
/// replicate-majority decision over the records that match the item, the
/// arm's profile, the prompt and schema shas and a replicate in `1..=R`
/// (the last decided record per replicate wins).
pub fn decision_table(
    items: &[(&ReplayItem, &str)],
    records: &[JsValue],
    arms: &[Arm; 2],
    replicates: usize,
    schema_sha: &str,
) -> DecisionTable {
    let mut by_id: BTreeMap<&str, Vec<&JsValue>> = BTreeMap::new();
    for r in records {
        if let Some(id) = rec_str(r, "id") {
            by_id.entry(id).or_default().push(r);
        }
    }
    let mut table = DecisionTable {
        replicates,
        ..DecisionTable::default()
    };
    for m in MODES {
        table.calls.insert(m.to_owned(), [ArmCalls::default(); 2]);
    }
    let half = replicates / 2;
    for (item, prompt_sha) in items {
        let mine = by_id.get(item.id.as_str()).cloned().unwrap_or_default();
        let mut cells = [ArmCell::default(); 2];
        for (a, arm) in arms.iter().enumerate() {
            let calls = table.calls.entry(item.mode.clone()).or_default();
            for r in mine.iter().filter(|r| rec_arm_is(r, arm)) {
                let t = record_tokens(r);
                calls[a].tokens += t;
                if decided(r) {
                    calls[a].done += 1;
                } else {
                    calls[a].failed += 1;
                    calls[a].failed_tokens += t;
                }
            }
            let mut per_rep: BTreeMap<usize, &JsValue> = BTreeMap::new();
            for r in mine.iter().filter(|r| {
                rec_arm_is(r, arm)
                    && decided(r)
                    && rec_str(r, "promptSha256") == Some(prompt_sha)
                    && rec_str(r, "schemaSha256") == Some(schema_sha)
            }) {
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let rep = r.get("replicate").and_then(JsValue::as_f64).unwrap_or(0.0) as usize;
                if (1..=replicates).contains(&rep) {
                    per_rep.insert(rep, r);
                }
            }
            let valid: Vec<&JsValue> = per_rep.values().copied().collect();
            let field = |r: &JsValue, k: &str| {
                r.get("decision")
                    .and_then(|d| d.get(k))
                    .and_then(JsValue::as_bool)
            };
            let refuted = valid
                .iter()
                .filter(|r| field(r, "refuted") == Some(true))
                .count();
            let kept = valid.len() - refuted;
            let decision = if refuted > half {
                Some(true)
            } else if kept > half {
                Some(false)
            } else {
                None
            };
            let out_of_scope = valid
                .iter()
                .filter(|r| field(r, "inScope") == Some(false))
                .count();
            let tokens = (!valid.is_empty()).then(|| {
                #[allow(clippy::cast_precision_loss)]
                let n = valid.len() as f64;
                let mean = |k: &str| {
                    valid
                        .iter()
                        .filter_map(|r| {
                            r.get("tokens")
                                .and_then(|t| t.get(k))
                                .and_then(JsValue::as_f64)
                        })
                        .sum::<f64>()
                        / n
                };
                TokenMeans {
                    input: mean("input"),
                    output: mean("output"),
                    cache_read: mean("cacheRead"),
                    cache_write: mean("cacheWrite"),
                }
            });
            cells[a] = ArmCell {
                decision,
                in_scope_false: decision.map(|_| out_of_scope > half),
                unanimous: (valid.len() == replicates).then_some(refuted == 0 || kept == 0),
                tokens,
            };
        }
        table.rows.push(Row {
            mode: item.mode.clone(),
            review_id: item.review_id.clone(),
            project: item.project.clone(),
            class: item.class,
            unlabelled_kind: item.unlabelled_kind,
            truth: item.truth,
            weight: item.weight(),
            below_floor: item.below_floor,
            cells,
        });
    }
    table
}

// ---------------------------------------------------------------- statistics

/// One statistic: its value, its 95% cluster-bootstrap interval and the
/// number of valid resamples.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Estimate {
    /// The point estimate (`None`: a zero denominator).
    pub value: Option<f64>,
    /// The percentile interval.
    pub ci95: Option<(f64, f64)>,
    /// Valid resamples.
    pub resamples: usize,
    /// The bootstrap standard error.
    pub se: Option<f64>,
}

/// Per-cluster weighted sums every statistic is a ratio of.
#[derive(Debug, Clone, Copy, Default)]
struct Sums {
    nd_w: f64,
    nd_keep: [f64; 2],
    d_w: f64,
    d_drop: [f64; 2],
    s_w: f64,
    isf: [f64; 2],
    fl_w: [f64; 2],
    fl: [f64; 2],
    tok: [f64; 2],
}

impl Sums {
    fn add(&mut self, o: &Self) {
        self.nd_w += o.nd_w;
        self.d_w += o.d_w;
        self.s_w += o.s_w;
        for a in 0..2 {
            self.nd_keep[a] += o.nd_keep[a];
            self.d_drop[a] += o.d_drop[a];
            self.isf[a] += o.isf[a];
            self.fl_w[a] += o.fl_w[a];
            self.fl[a] += o.fl[a];
            self.tok[a] += o.tok[a];
        }
    }

    fn of(row: &Row) -> Self {
        let w = row.weight;
        let mut s = Self {
            s_w: w,
            ..Self::default()
        };
        let defect = row.truth == Some(true);
        if defect {
            s.d_w = w;
        } else {
            s.nd_w = w;
        }
        for a in 0..2 {
            let r = row.r(a);
            if defect {
                s.d_drop[a] = w * r;
            } else {
                s.nd_keep[a] = w * (1.0 - r);
            }
            if row.cells[a].in_scope_false == Some(true) {
                s.isf[a] = w;
            }
            if let Some(u) = row.cells[a].unanimous {
                s.fl_w[a] = w;
                if !u {
                    s.fl[a] = w;
                }
            }
            s.tok[a] = w * row.cells[a].tokens.map_or(0.0, |t| t.total());
        }
        s
    }
}

fn ratio(n: f64, d: f64) -> Option<f64> {
    (d > 0.0).then(|| n / d)
}

/// `100 · Δ / (Δtok / 10^6)`: percentage points per million additional
/// tokens per item (`None` when `Δtok` is 0).
pub fn per_million_pp(delta: f64, delta_tokens: f64) -> Option<f64> {
    (delta_tokens != 0.0).then(|| 100.0 * delta / (delta_tokens / 1e6))
}

/// The statistic names, in output order.
pub const STATS: [&str; 15] = [
    "falseKeepA",
    "falseKeepB",
    "falseDropA",
    "falseDropB",
    "inScopeFalseA",
    "inScopeFalseB",
    "flipA",
    "flipB",
    "deltaFalseKeep",
    "deltaFalseDrop",
    "meanTokensA",
    "meanTokensB",
    "deltaTokens",
    "deltaFalseKeepPerMillion",
    "deltaFalseDropPerMillion",
];

fn stat(name: &str, s: &Sums) -> Option<f64> {
    let dtok = ratio(s.tok[1] - s.tok[0], s.s_w);
    let v = match name {
        "falseKeepA" => ratio(s.nd_keep[0], s.nd_w),
        "falseKeepB" => ratio(s.nd_keep[1], s.nd_w),
        "falseDropA" => ratio(s.d_drop[0], s.d_w),
        "falseDropB" => ratio(s.d_drop[1], s.d_w),
        "inScopeFalseA" => ratio(s.isf[0], s.s_w),
        "inScopeFalseB" => ratio(s.isf[1], s.s_w),
        "flipA" => ratio(s.fl[0], s.fl_w[0]),
        "flipB" => ratio(s.fl[1], s.fl_w[1]),
        "deltaFalseKeep" => ratio(s.nd_keep[1] - s.nd_keep[0], s.nd_w),
        "deltaFalseDrop" => ratio(s.d_drop[1] - s.d_drop[0], s.d_w),
        "meanTokensA" => ratio(s.tok[0], s.s_w),
        "meanTokensB" => ratio(s.tok[1], s.s_w),
        "deltaTokens" => dtok,
        "deltaFalseKeepPerMillion" => ratio(s.nd_keep[1] - s.nd_keep[0], s.nd_w)
            .zip(dtok)
            .and_then(|(d, t)| per_million_pp(d, t)),
        "deltaFalseDropPerMillion" => ratio(s.d_drop[1] - s.d_drop[0], s.d_w)
            .zip(dtok)
            .and_then(|(d, t)| per_million_pp(d, t)),
        _ => None,
    };
    v.filter(|x| x.is_finite())
}

/// The bootstrap RNG seed of `key` under `seed`: the first 8 bytes,
/// little-endian, of `sha256("rdm-refuter-replay\0{seed}\0{key}")`.
pub fn bootstrap_seed(seed: u64, key: &str) -> u64 {
    let digest = Sha256::digest(format!("rdm-refuter-replay\0{seed}\0{key}").as_bytes());
    let mut first = [0u8; 8];
    first.copy_from_slice(&digest[..8]);
    u64::from_le_bytes(first)
}

/// Every statistic of [`STATS`] over `rows`, with intervals from `bootstrap`
/// cluster resamples of their review ids under `bootstrap_seed(seed, key)`.
pub fn estimate_all(
    rows: &[&Row],
    bootstrap: usize,
    seed: u64,
    key: &str,
) -> BTreeMap<&'static str, Estimate> {
    let mut clusters: BTreeMap<&str, Sums> = BTreeMap::new();
    for r in rows {
        clusters
            .entry(r.review_id.as_str())
            .or_default()
            .add(&Sums::of(r));
    }
    let clusters: Vec<Sums> = clusters.into_values().collect();
    let mut total = Sums::default();
    for c in &clusters {
        total.add(c);
    }
    let mut draws: BTreeMap<&'static str, Vec<f64>> =
        STATS.iter().map(|s| (*s, Vec::new())).collect();
    if !clusters.is_empty() {
        let mut rng = SplitMix64::new(bootstrap_seed(seed, key));
        for _ in 0..bootstrap {
            let mut s = Sums::default();
            for i in cluster_resample(clusters.len(), &mut rng) {
                s.add(&clusters[i]);
            }
            for name in STATS {
                if let Some(v) = stat(name, &s)
                    && let Some(d) = draws.get_mut(name)
                {
                    d.push(v);
                }
            }
        }
    }
    STATS
        .iter()
        .map(|name| {
            let d = draws.get(name).map_or(&[][..], Vec::as_slice);
            (
                *name,
                Estimate {
                    value: stat(name, &total),
                    ci95: percentile_interval(d),
                    resamples: d.len(),
                    se: std_dev(d),
                },
            )
        })
        .collect()
}

/// Discordant pairs over a set of complete rows.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Discordant {
    /// A refutes, B keeps.
    pub b: u64,
    /// A keeps, B refutes.
    pub c: u64,
    /// The exact McNemar p.
    pub p: f64,
}

fn discordant(rows: &[&Row]) -> Discordant {
    let b = rows
        .iter()
        .filter(|r| r.cells[0].decision == Some(true) && r.cells[1].decision == Some(false))
        .count() as u64;
    let c = rows
        .iter()
        .filter(|r| r.cells[0].decision == Some(false) && r.cells[1].decision == Some(true))
        .count() as u64;
    Discordant {
        b,
        c,
        p: mcnemar_exact(b, c),
    }
}

/// The power figures of one rate.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Power {
    /// Raw items in the denominator.
    pub n: usize,
    /// Kish's effective size.
    pub n_eff: f64,
    /// The weighted discordance `Σw[r_A≠r_B]/Σw`.
    pub discordance: Option<f64>,
    /// The minimum detectable difference at 80% power.
    pub mdd: Option<f64>,
    /// `(z_{.975}+z_{.80})·SE_boot(Δ)`.
    pub mdd_bootstrap: Option<f64>,
    /// The observed `|Δ|`.
    pub observed: Option<f64>,
    /// Whether `|Δ|` exceeds [`Self::mdd`].
    pub exceeds_mdd: Option<bool>,
    /// Whether `|Δ|` exceeds [`Self::mdd_bootstrap`].
    pub exceeds_mdd_bootstrap: Option<bool>,
}

/// Whether the observed difference `delta` exceeds `mdd` in absolute value
/// (`None` when either is unknown).
pub fn exceeds(delta: Option<f64>, mdd: Option<f64>) -> Option<bool> {
    Some(delta?.abs() > mdd?)
}

/// `mdd` when it is estimable: a zero or non-finite MDD comes from a
/// degenerate input (one review cluster, or no discordance, collapses every
/// bootstrap resample onto the same Δ) and is `None`, never a threshold.
pub fn estimable_mdd(mdd: Option<f64>) -> Option<f64> {
    mdd.filter(|m| m.is_finite() && *m > 0.0)
}

impl Power {
    fn with_observed(mut self, delta: Option<f64>) -> Self {
        self.observed = delta.map(f64::abs);
        self.mdd = estimable_mdd(self.mdd);
        self.mdd_bootstrap = estimable_mdd(self.mdd_bootstrap);
        self.exceeds_mdd = exceeds(delta, self.mdd);
        self.exceeds_mdd_bootstrap = exceeds(delta, self.mdd_bootstrap);
        self
    }
}

/// The power of `Δtok`: no closed-form MDD (Connor's formula is for paired
/// binary outcomes), the bootstrap-SE MDD in tokens per item.
fn power_tokens(rows: &[&Row], delta: &Estimate) -> Power {
    let w: Vec<f64> = rows.iter().map(|r| r.weight).collect();
    Power {
        n: rows.len(),
        n_eff: kish_n_eff(&w),
        discordance: None,
        mdd: None,
        mdd_bootstrap: delta.se.map(|se| (Z975 + Z80) * se),
        ..Power::default()
    }
    .with_observed(delta.value)
}

fn power(rows: &[&Row], delta: &Estimate) -> Power {
    let w: Vec<f64> = rows.iter().map(|r| r.weight).collect();
    let n_eff = kish_n_eff(&w);
    let sw: f64 = w.iter().sum();
    let disc = ratio(
        rows.iter()
            .filter(|r| r.cells[0].decision != r.cells[1].decision)
            .map(|r| r.weight)
            .sum(),
        sw,
    );
    Power {
        n: rows.len(),
        n_eff,
        discordance: disc,
        mdd: disc.and_then(|p| mdd_paired(n_eff, p)),
        mdd_bootstrap: delta.se.map(|se| (Z975 + Z80) * se),
        ..Power::default()
    }
    .with_observed(delta.value)
}

/// A denominator: raw items and weighted population.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Denominator {
    /// Raw items.
    pub n: usize,
    /// `Σw`.
    pub weighted: f64,
}

fn denom<'a>(rows: impl Iterator<Item = &'a &'a Row>) -> Denominator {
    let mut d = Denominator::default();
    for r in rows {
        d.n += 1;
        d.weighted += r.weight;
    }
    d
}

/// The rates of one population (a mode's `S`, or its at-or-above-floor
/// part).
#[derive(Debug, Clone, Default)]
pub struct Population {
    /// Every statistic of [`STATS`].
    pub stats: BTreeMap<&'static str, Estimate>,
    /// Not-defect items (FK).
    pub not_defects: Denominator,
    /// Defects (FD).
    pub defects: Denominator,
    /// All of `S` (`inScope: false`, tokens).
    pub scored: Denominator,
    /// Items with all `R` replicates valid, per arm (flip rate).
    pub flip: [Denominator; 2],
    /// Discordant pairs: all, defects, not defects.
    pub discordant: [Discordant; 3],
    /// FK power.
    pub power_fk: Power,
    /// FD power.
    pub power_fd: Power,
    /// `Δtok` power.
    pub power_tokens: Power,
    /// Distinct reviews.
    pub reviews: usize,
}

fn population(rows: &[&Row], bootstrap: usize, seed: u64, key: &str) -> Population {
    let stats = estimate_all(rows, bootstrap, seed, key);
    let nd: Vec<&Row> = rows
        .iter()
        .copied()
        .filter(|r| r.truth == Some(false))
        .collect();
    let d: Vec<&Row> = rows
        .iter()
        .copied()
        .filter(|r| r.truth == Some(true))
        .collect();
    let flip = |a: usize| denom(rows.iter().filter(|r| r.cells[a].unanimous.is_some()));
    let get = |k: &str| stats.get(k).copied().unwrap_or_default();
    Population {
        not_defects: denom(nd.iter()),
        defects: denom(d.iter()),
        scored: denom(rows.iter()),
        flip: [flip(0), flip(1)],
        discordant: [discordant(rows), discordant(&d), discordant(&nd)],
        power_fk: power(&nd, &get("deltaFalseKeep")),
        power_fd: power(&d, &get("deltaFalseDrop")),
        power_tokens: power_tokens(rows, &get("deltaTokens")),
        reviews: rows
            .iter()
            .map(|r| r.review_id.as_str())
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        stats,
    }
}

/// A side stratum's figures.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Side {
    /// `wont-fix`, `refuted-unlabelled` or `survived-unlabelled`.
    pub name: &'static str,
    /// Complete items.
    pub n: usize,
    /// Per arm, the weighted share kept.
    pub keep: [Option<f64>; 2],
    /// The weighted share the arms disagree on.
    pub discordance: Option<f64>,
}

/// One mode's score.
#[derive(Debug, Clone, Default)]
pub struct ModeScore {
    /// Rows of the mode.
    pub items: usize,
    /// Complete rows (both arms decided), every class.
    pub complete: usize,
    /// Headline rows missing a decision in either arm.
    pub incomplete: usize,
    /// The headline population `S`.
    pub headline: Population,
    /// Its at-or-above-floor part.
    pub above_floor: Population,
    /// Mean tokens per item by class, per arm (over `S`, weighted).
    pub token_classes: [TokenMeans; 2],
    /// Calls per arm.
    pub calls: [ArmCalls; 2],
    /// Whether `Δtok`'s interval excludes 0.
    pub per_million_informative: bool,
    /// The side strata.
    pub side: Vec<Side>,
    /// The headline population per corpus project, over the same rows.
    pub by_project: BTreeMap<String, ProjectScore>,
}

/// One project's share of a mode's headline population.
#[derive(Debug, Clone, Default)]
pub struct ProjectScore {
    /// Its rates, power and tokens, as the headline's.
    pub population: Population,
    /// Mean tokens per item by class, per arm.
    pub token_classes: [TokenMeans; 2],
    /// Whether its `Δtok` interval excludes 0.
    pub per_million_informative: bool,
}

/// Mean tokens per item by class, per arm, weighted over `rows`.
fn token_classes(rows: &[&Row]) -> [TokenMeans; 2] {
    let sw: f64 = rows.iter().map(|r| r.weight).sum();
    let class_mean = |a: usize, f: &dyn Fn(&TokenMeans) -> f64| {
        ratio(
            rows.iter()
                .map(|r| r.weight * r.cells[a].tokens.as_ref().map_or(0.0, f))
                .sum(),
            sw,
        )
        .unwrap_or(0.0)
    };
    let classes = |a: usize| TokenMeans {
        input: class_mean(a, &|t| t.input),
        output: class_mean(a, &|t| t.output),
        cache_read: class_mean(a, &|t| t.cache_read),
        cache_write: class_mean(a, &|t| t.cache_write),
    };
    [classes(0), classes(1)]
}

/// Whether a population's `Δtok` interval excludes 0.
fn informative(p: &Population) -> bool {
    p.stats
        .get("deltaTokens")
        .and_then(|e| e.ci95)
        .is_some_and(|(lo, hi)| lo > 0.0 || hi < 0.0)
}

/// The whole score.
#[derive(Debug, Clone, Default)]
pub struct Score {
    /// Per mode.
    pub modes: BTreeMap<String, ModeScore>,
    /// Bootstrap resamples requested.
    pub bootstrap: usize,
}

fn side(rows: &[&Row], name: &'static str) -> Side {
    let sw: f64 = rows.iter().map(|r| r.weight).sum();
    let keep = |a: usize| ratio(rows.iter().map(|r| r.weight * (1.0 - r.r(a))).sum(), sw);
    Side {
        name,
        n: rows.len(),
        keep: [keep(0), keep(1)],
        discordance: ratio(
            rows.iter()
                .filter(|r| r.cells[0].decision != r.cells[1].decision)
                .map(|r| r.weight)
                .sum(),
            sw,
        ),
    }
}

/// Scores a decision table: pure, and the same for the same table, bootstrap
/// count and seed.
pub fn score(table: &DecisionTable, bootstrap: usize, seed: u64) -> Score {
    let mut out = Score {
        bootstrap,
        ..Score::default()
    };
    for m in MODES {
        let rows: Vec<&Row> = table.rows.iter().filter(|r| r.mode == m).collect();
        let complete: Vec<&Row> = rows.iter().copied().filter(|r| r.complete()).collect();
        let scored: Vec<&Row> = complete.iter().copied().filter(|r| r.headline()).collect();
        let above: Vec<&Row> = scored.iter().copied().filter(|r| !r.below_floor).collect();
        let headline = population(&scored, bootstrap, seed, m);
        let above_floor = population(&above, bootstrap, seed, &format!("{m}\0at-or-above-floor"));
        let mut per_project: BTreeMap<&str, Vec<&Row>> = BTreeMap::new();
        for r in &scored {
            per_project.entry(r.project.as_str()).or_default().push(r);
        }
        let by_project = per_project
            .into_iter()
            .map(|(p, rows)| {
                let population = population(&rows, bootstrap, seed, &format!("{m}\0project\0{p}"));
                (
                    p.to_owned(),
                    ProjectScore {
                        token_classes: token_classes(&rows),
                        per_million_informative: informative(&population),
                        population,
                    },
                )
            })
            .collect();
        let of_kind = |class: &str, kind: Option<&str>| -> Vec<&Row> {
            complete
                .iter()
                .copied()
                .filter(|r| r.class == class && r.unlabelled_kind == kind)
                .collect()
        };
        out.modes.insert(
            m.to_owned(),
            ModeScore {
                items: rows.len(),
                complete: complete.len(),
                incomplete: rows
                    .iter()
                    .filter(|r| r.headline() && !r.complete())
                    .count(),
                token_classes: token_classes(&scored),
                calls: table.calls.get(m).copied().unwrap_or_default(),
                per_million_informative: informative(&headline),
                by_project,
                side: vec![
                    side(&of_kind("wont-fix", None), "wont-fix"),
                    side(
                        &of_kind("unlabelled", Some("refuted")),
                        "refuted-unlabelled",
                    ),
                    side(
                        &of_kind("unlabelled", Some("survived")),
                        "survived-unlabelled",
                    ),
                ],
                headline,
                above_floor,
            },
        );
    }
    out
}

// ---------------------------------------------------------------- JSON

fn num(x: Option<f64>) -> JsValue {
    x.filter(|v| v.is_finite())
        .map_or(JsValue::Null, JsValue::Number)
}

fn estimate_value(e: &Estimate) -> JsValue {
    obj([
        ("value", num(e.value)),
        (
            "ci95",
            e.ci95.map_or(JsValue::Null, |(lo, hi)| {
                JsValue::Array(vec![num(Some(lo)), num(Some(hi))])
            }),
        ),
        ("resamples", e.resamples.into()),
        ("se", num(e.se)),
    ])
}

fn denom_value(d: &Denominator) -> JsValue {
    obj([("n", d.n.into()), ("weighted", num(Some(d.weighted)))])
}

fn power_value(p: &Power) -> JsValue {
    obj([
        ("n", p.n.into()),
        ("nEff", num(Some(p.n_eff))),
        ("discordance", num(p.discordance)),
        ("mdd", num(p.mdd)),
        ("mddBootstrap", num(p.mdd_bootstrap)),
        ("observed", num(p.observed)),
        ("exceedsMdd", p.exceeds_mdd.into()),
        ("exceedsMddBootstrap", p.exceeds_mdd_bootstrap.into()),
    ])
}

fn disc_value(d: &Discordant) -> JsValue {
    obj([
        ("b", JsValue::Number(d.b as f64)),
        ("c", JsValue::Number(d.c as f64)),
        ("p", num(Some(d.p))),
    ])
}

fn arm_pair(f: &dyn Fn(usize) -> JsValue) -> JsValue {
    obj([("A", f(0)), ("B", f(1))])
}

fn population_value(p: &Population, classes: Option<&[TokenMeans; 2]>) -> JsValue {
    let e = |k: &str| estimate_value(&p.stats.get(k).copied().unwrap_or_default());
    let mut tokens = obj([
        (
            "meanPerItem",
            obj([("A", e("meanTokensA")), ("B", e("meanTokensB"))]),
        ),
        ("deltaPerItem", e("deltaTokens")),
    ]);
    if let (Some(c), JsValue::Object(t)) = (classes, &mut tokens) {
        t.insert("meanPerItemByClass", arm_pair(&|a| tokens_value(&c[a])));
    }
    obj([
        (
            "denominators",
            obj([
                ("falseKeep", denom_value(&p.not_defects)),
                ("falseDrop", denom_value(&p.defects)),
                ("inScopeFalse", denom_value(&p.scored)),
                ("flip", arm_pair(&|a| denom_value(&p.flip[a]))),
            ]),
        ),
        ("reviews", p.reviews.into()),
        (
            "power",
            obj([
                ("falseKeep", power_value(&p.power_fk)),
                ("falseDrop", power_value(&p.power_fd)),
                ("tokens", power_value(&p.power_tokens)),
            ]),
        ),
        (
            "falseKeep",
            obj([("A", e("falseKeepA")), ("B", e("falseKeepB"))]),
        ),
        (
            "falseDrop",
            obj([("A", e("falseDropA")), ("B", e("falseDropB"))]),
        ),
        (
            "inScopeFalse",
            obj([("A", e("inScopeFalseA")), ("B", e("inScopeFalseB"))]),
        ),
        ("flip", obj([("A", e("flipA")), ("B", e("flipB"))])),
        (
            "discordant",
            obj([
                ("all", disc_value(&p.discordant[0])),
                ("defects", disc_value(&p.discordant[1])),
                ("notDefects", disc_value(&p.discordant[2])),
            ]),
        ),
        ("deltaFalseKeep", e("deltaFalseKeep")),
        ("deltaFalseDrop", e("deltaFalseDrop")),
        ("tokens", tokens),
        (
            "perMillionTokens",
            obj([
                ("unit", PER_MILLION_UNIT.into()),
                ("deltaFalseKeep", e("deltaFalseKeepPerMillion")),
                ("deltaFalseDrop", e("deltaFalseDropPerMillion")),
                ("informative", informative(p).into()),
            ]),
        ),
    ])
}

fn tokens_value(t: &TokenMeans) -> JsValue {
    obj([
        ("total", num(Some(t.total()))),
        ("input", num(Some(t.input))),
        ("output", num(Some(t.output))),
        ("cacheRead", num(Some(t.cache_read))),
        ("cacheWrite", num(Some(t.cache_write))),
    ])
}

impl Score {
    /// The `--format json` value of the score (aggregates only).
    pub fn to_value(&self) -> JsValue {
        obj([
            ("bootstrap", self.bootstrap.into()),
            (
                "modes",
                obj(self.modes.iter().map(|(m, s)| {
                    let e = |k: &str| {
                        estimate_value(&s.headline.stats.get(k).copied().unwrap_or_default())
                    };
                    (
                        m.clone(),
                        obj([
                            ("items", s.items.into()),
                            ("complete", s.complete.into()),
                            ("incomplete", s.incomplete.into()),
                            ("scored", s.headline.scored.n.into()),
                            ("headline", population_value(&s.headline, None)),
                            ("atOrAboveFloor", population_value(&s.above_floor, None)),
                            (
                                "byProject",
                                obj(s.by_project.iter().map(|(p, ps)| {
                                    (
                                        p.clone(),
                                        population_value(&ps.population, Some(&ps.token_classes)),
                                    )
                                })),
                            ),
                            (
                                "calls",
                                arm_pair(&|a| {
                                    obj([
                                        ("done", s.calls[a].done.into()),
                                        ("failed", s.calls[a].failed.into()),
                                        ("tokens", num(Some(s.calls[a].tokens))),
                                        ("failedTokens", num(Some(s.calls[a].failed_tokens))),
                                    ])
                                }),
                            ),
                            (
                                "tokens",
                                obj([
                                    (
                                        "meanPerItem",
                                        obj([("A", e("meanTokensA")), ("B", e("meanTokensB"))]),
                                    ),
                                    (
                                        "meanPerItemByClass",
                                        arm_pair(&|a| tokens_value(&s.token_classes[a])),
                                    ),
                                    ("deltaPerItem", e("deltaTokens")),
                                ]),
                            ),
                            (
                                "perMillionTokens",
                                obj([
                                    ("unit", PER_MILLION_UNIT.into()),
                                    ("deltaFalseKeep", e("deltaFalseKeepPerMillion")),
                                    ("deltaFalseDrop", e("deltaFalseDropPerMillion")),
                                    ("informative", s.per_million_informative.into()),
                                ]),
                            ),
                            (
                                "side",
                                JsValue::Array(
                                    s.side
                                        .iter()
                                        .map(|x| {
                                            obj([
                                                ("stratum", x.name.into()),
                                                ("n", x.n.into()),
                                                ("keep", arm_pair(&|a| num(x.keep[a]))),
                                                ("discordance", num(x.discordance)),
                                            ])
                                        })
                                        .collect(),
                                ),
                            ),
                        ]),
                    )
                })),
            ),
        ])
    }
}

// ---------------------------------------------------------------- meta

/// The report's header facts that do not come from the score: the corpus,
/// the labels, the arms, the flags, the selection and the replay dates.
pub fn meta(
    world: &World,
    o: &ReplayOptions,
    records: &[JsValue],
    plan: &Plan,
    bootstrap: usize,
) -> JsValue {
    let h = &world.corpus_header;
    let window = h.get("window");
    let mut projects: BTreeMap<String, BTreeMap<String, f64>> = BTreeMap::new();
    if let Some(groups) = h
        .get("counts")
        .and_then(|c| c.get("groups"))
        .and_then(JsValue::as_array)
    {
        for g in groups {
            let p = g
                .get("project")
                .and_then(JsValue::as_str)
                .unwrap_or("(none)");
            let m = g.get("mode").and_then(JsValue::as_str).unwrap_or("(none)");
            let n = g.get("items").and_then(JsValue::as_f64).unwrap_or(0.0);
            *projects
                .entry(p.to_owned())
                .or_default()
                .entry(m.to_owned())
                .or_insert(0.0) += n;
        }
    }
    let per_mode_items = |m: &str| {
        world
            .corpus
            .items
            .iter()
            .filter(|i| i.get("mode").and_then(JsValue::as_str) == Some(m))
            .count()
    };
    let labels = world.labels.as_ref().map_or(JsValue::Null, |l| {
        obj([
            ("sha256", l.sha256.clone().into()),
            (
                "judge",
                l.header.get("judge").cloned().unwrap_or(JsValue::Null),
            ),
            (
                "fractions",
                l.header
                    .get("sampling")
                    .and_then(|s| s.get("fractions"))
                    .cloned()
                    .unwrap_or(JsValue::Null),
            ),
        ])
    });
    // The sample's own calls at the two arms, not every record the file
    // holds (other profiles and out-of-sample items share it).
    let sample: std::collections::BTreeSet<&str> =
        world.prepared.iter().map(|p| p.item.id.as_str()).collect();
    let ats: Vec<&str> = records
        .iter()
        .filter(|r| rec_str(r, "id").is_some_and(|id| sample.contains(id)))
        .filter(|r| world.arms.iter().any(|a| rec_arm_is(r, a)))
        .filter_map(|r| r.get("at").and_then(JsValue::as_str))
        .collect();
    let selection = obj(MODES.iter().map(|m| {
        let selected = world
            .selection
            .selected
            .iter()
            .filter(|s| s.mode == *m)
            .count();
        let skips = obj(SKIP_REASONS.iter().map(|reason| {
            let n: usize = CLASSES
                .iter()
                .filter_map(|c| world.skips.get(&format!("{m}:{c}")))
                .filter_map(|s| s.get(reason))
                .sum();
            (*reason, n.into())
        }));
        let in_mode = |calls: &[super::replay::Call]| {
            calls
                .iter()
                .filter(|c| world.prepared[c.item].item.mode == *m)
                .count()
        };
        let pending = in_mode(&plan.pending);
        let planned = in_mode(&plan.planned);
        let sample = world.prepared.iter().filter(|p| p.item.mode == *m).count();
        (
            *m,
            obj([
                ("selected", selected.into()),
                ("sample", sample.into()),
                ("skips", skips),
                ("plannedCalls", planned.into()),
                ("doneCalls", (planned - pending).into()),
                ("pendingCalls", pending.into()),
            ]),
        )
    }));
    let item_cap = world.item_cap.map_or(JsValue::Null, |c| {
        obj([
            ("maxItems", c.max_items.into()),
            ("items", c.items.into()),
            ("reviews", c.reviews.into()),
            ("reviewsAvailable", c.reviews_available.into()),
        ])
    });
    #[allow(clippy::cast_precision_loss)]
    obj([
        (
            "corpus",
            obj([
                ("sha256", world.corpus.sha256.clone().into()),
                (
                    "window",
                    obj([
                        (
                            "from",
                            window
                                .and_then(|w| w.get("from"))
                                .cloned()
                                .unwrap_or(JsValue::Null),
                        ),
                        (
                            "to",
                            window
                                .and_then(|w| w.get("to"))
                                .cloned()
                                .unwrap_or(JsValue::Null),
                        ),
                    ]),
                ),
                (
                    "projects",
                    JsValue::Array(
                        projects
                            .iter()
                            .map(|(p, modes)| {
                                obj([
                                    ("project", p.clone().into()),
                                    (
                                        "code",
                                        JsValue::Number(modes.get("code").copied().unwrap_or(0.0)),
                                    ),
                                    (
                                        "plan",
                                        JsValue::Number(modes.get("plan").copied().unwrap_or(0.0)),
                                    ),
                                ])
                            })
                            .collect(),
                    ),
                ),
                (
                    "items",
                    obj([
                        ("code", per_mode_items("code").into()),
                        ("plan", per_mode_items("plan").into()),
                    ]),
                ),
            ]),
        ),
        ("labels", labels),
        (
            "arms",
            obj([("A", world.arms[0].value()), ("B", world.arms[1].value())]),
        ),
        ("replicates", o.replicates.into()),
        ("seed", JsValue::Number(o.seed as f64)),
        (
            "fractions",
            obj(world
                .fractions
                .iter()
                .map(|(k, v)| (k.clone(), JsValue::Number(*v)))),
        ),
        ("belowFloor", JsValue::Number(o.below_floor)),
        ("itemCap", item_cap),
        ("bootstrap", bootstrap.into()),
        (
            "replayDates",
            obj([
                ("from", ats.iter().min().map(|s| (*s).to_owned()).into()),
                ("to", ats.iter().max().map(|s| (*s).to_owned()).into()),
            ]),
        ),
        ("selection", selection),
    ])
}

/// The `--format json` report: `{header: meta, score}`.
pub fn report_value(meta: &JsValue, score: &Score) -> JsValue {
    obj([("header", meta.clone()), ("score", score.to_value())])
}

// ---------------------------------------------------------------- Markdown

fn at<'a>(v: &'a JsValue, path: &[&str]) -> Option<&'a JsValue> {
    let mut cur = v;
    for k in path {
        cur = cur.get(k)?;
    }
    Some(cur)
}

fn f(v: Option<&JsValue>) -> Option<f64> {
    v.and_then(JsValue::as_f64)
}

fn pct(x: Option<f64>) -> String {
    x.map_or_else(|| "n/a".to_owned(), |x| format!("{:.1}%", x * 100.0 + 0.0))
}

fn pts(x: Option<f64>) -> String {
    x.map_or_else(
        || "n/a".to_owned(),
        |x| format!("{:+.1} pts", x * 100.0 + 0.0),
    )
}

fn count(x: Option<f64>) -> String {
    x.map_or_else(|| "n/a".to_owned(), |x| to_locale_en_us(x.round()))
}

fn ci(e: Option<&JsValue>, fmt: &dyn Fn(Option<f64>) -> String) -> String {
    let lo = f(e
        .and_then(|e| e.get("ci95"))
        .and_then(JsValue::as_array)
        .and_then(|a| a.first()));
    let hi = f(e
        .and_then(|e| e.get("ci95"))
        .and_then(JsValue::as_array)
        .and_then(|a| a.get(1)));
    match (lo, hi) {
        (Some(lo), Some(hi)) => format!("[{}, {}]", fmt(Some(lo)), fmt(Some(hi))),
        _ => "n/a".to_owned(),
    }
}

fn est(e: Option<&JsValue>, fmt: &dyn Fn(Option<f64>) -> String) -> String {
    format!(
        "{} {} ({} resamples)",
        fmt(f(e.and_then(|e| e.get("value")))),
        ci(e, fmt),
        count(f(e.and_then(|e| e.get("resamples"))))
    )
}

fn den(d: Option<&JsValue>) -> String {
    format!(
        "n = {}, weighted {}",
        count(f(d.and_then(|d| d.get("n")))),
        f(d.and_then(|d| d.get("weighted")))
            .map_or_else(|| "n/a".to_owned(), |w| format!("{w:.1}"))
    )
}

fn arm_label(doc: &JsValue, a: &str) -> String {
    let g = |k: &str| {
        at(doc, &["header", "arms", a, k])
            .map(JsValue::js_string)
            .unwrap_or_default()
    };
    let preset = at(doc, &["header", "arms", a, "preset"])
        .and_then(JsValue::as_str)
        .map(|p| format!(" (preset `{p}`)"))
        .unwrap_or_default();
    format!("`{}` at effort `{}`{preset}", g("model"), g("effort"))
}

fn verdict(v: Option<&JsValue>) -> &'static str {
    match v.and_then(JsValue::as_bool) {
        Some(true) => "exceeds",
        Some(false) => "inside",
        None => "n/a",
    }
}

/// `<against the MDD> / <against the bootstrap-SE MDD>`.
fn verdicts(power: Option<&JsValue>) -> String {
    format!(
        "{} / {}",
        verdict(power.and_then(|p| p.get("exceedsMdd"))),
        verdict(power.and_then(|p| p.get("exceedsMddBootstrap")))
    )
}

/// `## By project`: per mode, the headline as `all projects`, then each
/// corpus project with a scored item, over the same columns.
fn render_by_project(doc: &JsValue, out: &mut String) {
    out.push_str("\n## By project\n\nThe headline population split by the corpus `project` of each item, beside all projects. A project's intervals and MDDs rest on its own items only.\n");
    let mdd = |p: Option<&JsValue>| {
        let m = f(p.and_then(|p| p.get("mdd")));
        if m.is_some() {
            pts(m).trim_start_matches('+').to_owned()
        } else {
            "not estimable".to_owned()
        }
    };
    for m in MODES {
        out.push_str(&format!(
            "\n### {m}\n\n| Project | n (FK; FD) | FK A / B | FD A / B | ΔFK | ΔFD | Mean tokens A / B | Δtok | FK MDD | FD MDD | ΔFK vs MDD | ΔFD vs MDD | Δtok vs bootstrap-SE MDD |\n|---|---|---|---|---|---|---|---|---|---|---|---|---|\n"
        ));
        let mut pops: Vec<(String, &JsValue)> = Vec::new();
        if let Some(h) = at(doc, &["score", "modes", m, "headline"]) {
            pops.push(("all projects".to_owned(), h));
        }
        if let Some(ps) = at(doc, &["score", "modes", m, "byProject"]).and_then(JsValue::as_object)
        {
            for (p, v) in ps.iter() {
                pops.push((format!("`{p}`"), v));
            }
        }
        for (name, p) in pops {
            let v = |path: &[&str]| at(p, path);
            let val = |path: &[&str], fmt: &dyn Fn(Option<f64>) -> String| {
                fmt(f(v(path).and_then(|e| e.get("value"))))
            };
            out.push_str(&format!(
                "| {name} | {}; {} | {} / {} | {} / {} | {} {} | {} {} | {} / {} | {} {} | {} | {} | {} | {} | {} |\n",
                count(f(v(&["denominators", "falseKeep", "n"]))),
                count(f(v(&["denominators", "falseDrop", "n"]))),
                val(&["falseKeep", "A"], &pct),
                val(&["falseKeep", "B"], &pct),
                val(&["falseDrop", "A"], &pct),
                val(&["falseDrop", "B"], &pct),
                val(&["deltaFalseKeep"], &pts),
                ci(v(&["deltaFalseKeep"]), &pts),
                val(&["deltaFalseDrop"], &pts),
                ci(v(&["deltaFalseDrop"]), &pts),
                val(&["tokens", "meanPerItem", "A"], &count),
                val(&["tokens", "meanPerItem", "B"], &count),
                val(&["tokens", "deltaPerItem"], &count),
                ci(v(&["tokens", "deltaPerItem"]), &count),
                mdd(v(&["power", "falseKeep"])),
                mdd(v(&["power", "falseDrop"])),
                verdicts(v(&["power", "falseKeep"])),
                verdicts(v(&["power", "falseDrop"])),
                verdict(v(&["power", "tokens", "exceedsMddBootstrap"])),
            ));
        }
    }
}

/// Renders the Markdown report from the `--format json` value. It reads
/// aggregates only, so no finding text or id can reach it.
#[allow(clippy::too_many_lines)]
pub fn render_report(doc: &JsValue) -> String {
    let s = |path: &[&str]| at(doc, path).map(JsValue::js_string).unwrap_or_default();
    let mut out = String::from("# Refuter profile replay\n\n## Header\n\n");
    let sha = s(&["header", "corpus", "sha256"]);
    out.push_str(&format!(
        "- Corpus: sha256 `{}`, mined {} to {}; items: code {}, plan {}.\n",
        sha.get(..12).unwrap_or(&sha),
        s(&["header", "corpus", "window", "from"]),
        s(&["header", "corpus", "window", "to"]),
        count(f(at(doc, &["header", "corpus", "items", "code"]))),
        count(f(at(doc, &["header", "corpus", "items", "plan"]))),
    ));
    if let Some(ps) = at(doc, &["header", "corpus", "projects"]).and_then(JsValue::as_array) {
        for p in ps {
            out.push_str(&format!(
                "  - Project `{}`: code {}, plan {}.\n",
                p.get("project").map(JsValue::js_string).unwrap_or_default(),
                count(f(p.get("code"))),
                count(f(p.get("plan"))),
            ));
        }
    }
    match at(doc, &["header", "labels"]).filter(|l| !matches!(l, JsValue::Null)) {
        Some(l) => {
            let lsha = l.get("sha256").map(JsValue::js_string).unwrap_or_default();
            let fr = l
                .get("fractions")
                .and_then(JsValue::as_object)
                .map(|o| {
                    o.iter()
                        .map(|(k, v)| format!("`{k}` {}", v.js_string()))
                        .collect::<Vec<_>>()
                        .join(", ")
                })
                .unwrap_or_default();
            out.push_str(&format!(
                "- Labels: sha256 `{}`, judge `{}` at effort `{}`; label fractions {fr}.\n",
                lsha.get(..12).unwrap_or(&lsha),
                l.get("judge")
                    .and_then(|j| j.get("model"))
                    .map(JsValue::js_string)
                    .unwrap_or_default(),
                l.get("judge")
                    .and_then(|j| j.get("effort"))
                    .map(JsValue::js_string)
                    .unwrap_or_default(),
            ));
        }
        None => out.push_str(
            "- Labels: none read; every refuted and undispositioned item is unlabelled.\n",
        ),
    }
    out.push_str(&format!(
        "- Arm A (baseline): {}. Arm B: {}.\n",
        arm_label(doc, "A"),
        arm_label(doc, "B")
    ));
    let fractions = at(doc, &["header", "fractions"])
        .and_then(JsValue::as_object)
        .map(|o| {
            o.iter()
                .map(|(k, v)| format!("`{k}` {}", v.js_string()))
                .collect::<Vec<_>>()
                .join(", ")
        })
        .unwrap_or_default();
    out.push_str(&format!(
        "- Replicates {}, seed {}, bootstrap resamples {}, below-floor multiplier {}.\n- Replay fractions: {fractions}.\n- Replay calls dated {} to {}.\n",
        s(&["header", "replicates"]),
        s(&["header", "seed"]),
        s(&["header", "bootstrap"]),
        s(&["header", "belowFloor"]),
        s(&["header", "replayDates", "from"]),
        s(&["header", "replayDates", "to"]),
    ));
    match at(doc, &["header", "itemCap"]).filter(|c| !matches!(c, JsValue::Null)) {
        Some(c) => {
            let g = |k: &str| f(c.get(k)).unwrap_or(0.0);
            out.push_str(&format!(
                "- {}\n",
                item_cap_line(
                    g("maxItems"),
                    g("items"),
                    g("reviews"),
                    g("reviewsAvailable")
                )
            ));
        }
        None => out.push_str("- Item cap: none; every selected item is in the sample.\n"),
    }
    let calls = |m: &str, k: &str| f(at(doc, &["header", "selection", m, k])).unwrap_or(0.0);
    out.push_str(&format!(
        "- Calls completed {} of {} planned ({}).\n\n",
        count(Some(MODES.iter().map(|m| calls(m, "doneCalls")).sum())),
        count(Some(MODES.iter().map(|m| calls(m, "plannedCalls")).sum())),
        MODES
            .iter()
            .map(|m| format!(
                "{m} {} of {}",
                count(Some(calls(m, "doneCalls"))),
                count(Some(calls(m, "plannedCalls")))
            ))
            .collect::<Vec<_>>()
            .join(", ")
    ));
    out.push_str("| Mode | Selected | Sample | Skipped (context / review commit / checkout) | Calls A done / failed | Calls B done / failed | Complete | Scored | Incomplete | Reviews |\n|---|---|---|---|---|---|---|---|---|---|\n");
    for m in MODES {
        let sel = |k: &[&str]| {
            let mut p = vec!["header", "selection", m];
            p.extend_from_slice(k);
            count(f(at(doc, &p)))
        };
        let sc = |k: &[&str]| {
            let mut p = vec!["score", "modes", m];
            p.extend_from_slice(k);
            count(f(at(doc, &p)))
        };
        out.push_str(&format!(
            "| {m} | {} | {} | {} / {} / {} | {} / {} | {} / {} | {} | {} | {} | {} |\n",
            sel(&["selected"]),
            sel(&["sample"]),
            sel(&["skips", "context-unrecoverable"]),
            sel(&["skips", "review-commit-unavailable"]),
            sel(&["skips", "checkout-unavailable"]),
            sc(&["calls", "A", "done"]),
            sc(&["calls", "A", "failed"]),
            sc(&["calls", "B", "done"]),
            sc(&["calls", "B", "failed"]),
            sc(&["complete"]),
            sc(&["scored"]),
            sc(&["incomplete"]),
            sc(&["headline", "reviews"]),
        ));
    }
    out.push_str("\nDenominators (raw n, weighted population):\n\n");
    for m in MODES {
        let d = |k: &[&str]| {
            let mut p = vec!["score", "modes", m, "headline", "denominators"];
            p.extend_from_slice(k);
            den(at(doc, &p))
        };
        out.push_str(&format!(
            "- {m}: false-keep {}; false-drop {}; `inScope: false` and tokens {}; flip A {}; flip B {}.\n",
            d(&["falseKeep"]),
            d(&["falseDrop"]),
            d(&["inScopeFalse"]),
            d(&["flip", "A"]),
            d(&["flip", "B"]),
        ));
    }
    // Power, before any rate.
    out.push_str("\n## Power\n\nMinimum detectable difference (B − A) at 80% power, two-sided α = 0.05, at the effective size and observed discordance of each rate's denominator.\n\n| Mode | Rate | n | n_eff | Discordance | MDD | Bootstrap-SE MDD |\n|---|---|---|---|---|---|---|\n");
    for m in MODES {
        for (rate, key) in [("false-keep", "falseKeep"), ("false-drop", "falseDrop")] {
            let p = at(doc, &["score", "modes", m, "headline", "power", key]);
            let mdd = f(p.and_then(|p| p.get("mdd")));
            out.push_str(&format!(
                "| {m} | {rate} | {} | {} | {} | {} | {} |\n",
                count(f(p.and_then(|p| p.get("n")))),
                f(p.and_then(|p| p.get("nEff")))
                    .map_or_else(|| "n/a".to_owned(), |x| format!("{x:.1}")),
                pct(f(p.and_then(|p| p.get("discordance")))),
                if mdd.is_some() {
                    pts(mdd).trim_start_matches('+').to_owned()
                } else if f(p.and_then(|p| p.get("discordance"))) == Some(0.0) {
                    "not estimable (no discordance observed)".to_owned()
                } else {
                    "not estimable".to_owned()
                },
                f(p.and_then(|p| p.get("mddBootstrap"))).map_or_else(
                    || "not estimable".to_owned(),
                    |x| pts(Some(x)).trim_start_matches('+').to_owned()
                ),
            ));
        }
        let p = at(doc, &["score", "modes", m, "headline", "power", "tokens"]);
        out.push_str(&format!(
            "| {m} | tokens per item | {} | {} | n/a | n/a (paired binary only) | {} |\n",
            count(f(p.and_then(|p| p.get("n")))),
            f(p.and_then(|p| p.get("nEff")))
                .map_or_else(|| "n/a".to_owned(), |x| format!("{x:.1}")),
            f(p.and_then(|p| p.get("mddBootstrap"))).map_or_else(
                || "not estimable".to_owned(),
                |x| format!("{} tokens", count(Some(x)))
            ),
        ));
    }
    out.push_str(&format!("\n{COULD_NOT_TELL}\n"));
    // Error rates.
    out.push_str("\n## Error rates\n\nEach with its 95% cluster-bootstrap interval over review ids.\n\n| Mode | Arm | False-keep | False-drop | `inScope: false` | Flip |\n|---|---|---|---|---|---|\n");
    for m in MODES {
        for a in ["A", "B"] {
            let e = |k: &str| est(at(doc, &["score", "modes", m, "headline", k, a]), &pct);
            out.push_str(&format!(
                "| {m} | {a} | {} | {} | {} | {} |\n",
                e("falseKeep"),
                e("falseDrop"),
                e("inScopeFalse"),
                e("flip"),
            ));
        }
    }
    out.push_str(&format!(
        "\nPlan-mode `inScope: false`: {PLAN_IN_SCOPE_NOTE}.\n"
    ));
    // Paired.
    out.push_str("\n## Paired (B − A)\n\n`b`: A refutes and B keeps; `c`: A keeps and B refutes (raw counts).\n\n| Mode | b / c (all) | b / c (defects) | b / c (not defects) | McNemar p (exact) | ΔFK | ΔFD | ΔFK vs MDD | ΔFD vs MDD |\n|---|---|---|---|---|---|---|---|---|\n");
    for m in MODES {
        let d = |k: &str, x: &str| {
            count(f(at(
                doc,
                &["score", "modes", m, "headline", "discordant", k, x],
            )))
        };
        out.push_str(&format!(
            "| {m} | {} / {} | {} / {} | {} / {} | {} | {} | {} | {} | {} |\n",
            d("all", "b"),
            d("all", "c"),
            d("defects", "b"),
            d("defects", "c"),
            d("notDefects", "b"),
            d("notDefects", "c"),
            f(at(
                doc,
                &["score", "modes", m, "headline", "discordant", "all", "p"]
            ))
            .map_or_else(|| "n/a".to_owned(), |p| format!("{p:.4}")),
            est(
                at(doc, &["score", "modes", m, "headline", "deltaFalseKeep"]),
                &pts
            ),
            est(
                at(doc, &["score", "modes", m, "headline", "deltaFalseDrop"]),
                &pts
            ),
            verdicts(at(
                doc,
                &["score", "modes", m, "headline", "power", "falseKeep"]
            )),
            verdicts(at(
                doc,
                &["score", "modes", m, "headline", "power", "falseDrop"]
            )),
        ));
    }
    out.push_str("\nEach verdict compares |Δ| with the MDD, then with the bootstrap-SE MDD: `exceeds` or `inside` (`n/a` when the MDD is not estimable).\n");
    // Tokens.
    out.push_str("\n## Tokens\n\nMean tokens per item over an arm's successful replicates (all four classes), weighted over the scored items.\n\n| Mode | Arm | Mean per item | Input | Output | Cache read | Cache write | Total tokens | Tokens on failed calls |\n|---|---|---|---|---|---|---|---|---|\n");
    for m in MODES {
        for a in ["A", "B"] {
            let c = |k: &str| {
                count(f(at(
                    doc,
                    &["score", "modes", m, "tokens", "meanPerItemByClass", a, k],
                )))
            };
            out.push_str(&format!(
                "| {m} | {a} | {} | {} | {} | {} | {} | {} | {} |\n",
                est(
                    at(doc, &["score", "modes", m, "tokens", "meanPerItem", a]),
                    &count
                ),
                c("input"),
                c("output"),
                c("cacheRead"),
                c("cacheWrite"),
                count(f(at(doc, &["score", "modes", m, "calls", a, "tokens"]))),
                count(f(at(
                    doc,
                    &["score", "modes", m, "calls", a, "failedTokens"]
                ))),
            ));
        }
    }
    out.push('\n');
    for m in MODES {
        let p = at(doc, &["score", "modes", m, "headline", "power", "tokens"]);
        out.push_str(&format!(
            "- {m}: paired Δtok per item (B − A) {}; bootstrap-SE MDD {}: {}.\n",
            est(
                at(doc, &["score", "modes", m, "tokens", "deltaPerItem"]),
                &count
            ),
            f(p.and_then(|p| p.get("mddBootstrap")))
                .map_or_else(|| "not estimable".to_owned(), |x| count(Some(x))),
            verdict(p.and_then(|p| p.get("exceedsMddBootstrap"))),
        ));
    }
    // Per million.
    out.push_str(&format!(
        "\n## Per million tokens\n\nThe change in each rate per million additional tokens per item, in {PER_MILLION_UNIT}.\n\n| Mode | ΔFK per 1M | ΔFD per 1M | Note |\n|---|---|---|---|\n"
    ));
    let ppm = |x: Option<f64>| x.map_or_else(|| "n/a".to_owned(), |x| format!("{x:+.1}"));
    for m in MODES {
        let informative = at(
            doc,
            &["score", "modes", m, "perMillionTokens", "informative"],
        )
        .and_then(JsValue::as_bool)
        .unwrap_or(false);
        out.push_str(&format!(
            "| {m} | {} | {} | {} |\n",
            est(
                at(
                    doc,
                    &["score", "modes", m, "perMillionTokens", "deltaFalseKeep"]
                ),
                &ppm
            ),
            est(
                at(
                    doc,
                    &["score", "modes", m, "perMillionTokens", "deltaFalseDrop"]
                ),
                &ppm
            ),
            if informative { "" } else { NOT_INFORMATIVE },
        ));
    }
    render_by_project(doc, &mut out);
    // Breakdowns.
    out.push_str("\n## Breakdowns\n\n### At or above the finder-confidence floor\n\nThe items whose refuter decision changes production survival.\n\n| Mode | Arm | False-keep | False-drop | Denominators (FK; FD) |\n|---|---|---|---|---|\n");
    for m in MODES {
        for a in ["A", "B"] {
            let e = |k: &str| {
                est(
                    at(doc, &["score", "modes", m, "atOrAboveFloor", k, a]),
                    &pct,
                )
            };
            out.push_str(&format!(
                "| {m} | {a} | {} | {} | {}; {} |\n",
                e("falseKeep"),
                e("falseDrop"),
                den(at(
                    doc,
                    &[
                        "score",
                        "modes",
                        m,
                        "atOrAboveFloor",
                        "denominators",
                        "falseKeep"
                    ]
                )),
                den(at(
                    doc,
                    &[
                        "score",
                        "modes",
                        m,
                        "atOrAboveFloor",
                        "denominators",
                        "falseDrop"
                    ]
                )),
            ));
        }
    }
    out.push('\n');
    for m in MODES {
        out.push_str(&format!(
            "- {m} at or above the floor: ΔFK {}; ΔFD {}.\n",
            est(
                at(
                    doc,
                    &["score", "modes", m, "atOrAboveFloor", "deltaFalseKeep"]
                ),
                &pts
            ),
            est(
                at(
                    doc,
                    &["score", "modes", m, "atOrAboveFloor", "deltaFalseDrop"]
                ),
                &pts
            ),
        ));
    }
    out.push_str("\n### Side strata\n\nNot in the headline: no truth is known for them.\n\n| Mode | Stratum | n | Keep rate A | Keep rate B | Discordance |\n|---|---|---|---|---|---|\n");
    for m in MODES {
        if let Some(sides) = at(doc, &["score", "modes", m, "side"]).and_then(JsValue::as_array) {
            for x in sides {
                out.push_str(&format!(
                    "| {m} | {} | {} | {} | {} | {} |\n",
                    x.get("stratum").map(JsValue::js_string).unwrap_or_default(),
                    count(f(x.get("n"))),
                    pct(f(x.get("keep").and_then(|k| k.get("A")))),
                    pct(f(x.get("keep").and_then(|k| k.get("B")))),
                    pct(f(x.get("discordance"))),
                ));
            }
        }
    }
    out.push_str("\n## Limits\n\n");
    for l in LIMITS {
        out.push_str(&format!("- {l}\n"));
    }
    out
}

/// The report's fixed Limits.
pub const LIMITS: [&str; 7] = [
    "The labels' judge has a measured sensitivity (its agreement with `addressed` findings) but no measured specificity, and it is an Anthropic model like the refuter, so it may share the refuter's blind spots.",
    "The replay runs under `--safe-mode` (no CLAUDE.md, skills, hooks or plugins), so its refuter's context differs from a production subagent's.",
    "Code items' documents are pinned at their review's `created_commit`, which a review records at persist time, possibly minutes after its refuters ran.",
    "The refuter can still run commands of its own that are not pinned.",
    "McNemar's test is unweighted and ignores clustering; the intervals are cluster-bootstrapped and weighted.",
    "The bootstrap resamples reviews and ignores the labels' stratified sampling design.",
    "Items without a decision in both arms are excluded from every rate.",
];

#[cfg(test)]
mod tests {
    use super::*;

    fn cell(decision: Option<bool>, tokens: f64) -> ArmCell {
        ArmCell {
            decision,
            in_scope_false: decision.map(|_| false),
            unanimous: decision.map(|_| true),
            tokens: Some(TokenMeans {
                input: tokens,
                ..TokenMeans::default()
            }),
        }
    }

    fn row(review: &str, truth: bool, weight: f64, a: bool, b: bool, ta: f64, tb: f64) -> Row {
        Row {
            mode: "code".to_owned(),
            review_id: review.to_owned(),
            project: "p1".to_owned(),
            class: if truth { "addressed" } else { "refuted" },
            unlabelled_kind: None,
            truth: Some(truth),
            weight,
            below_floor: false,
            cells: [cell(Some(a), ta), cell(Some(b), tb)],
        }
    }

    fn table(rows: Vec<Row>) -> DecisionTable {
        DecisionTable {
            rows,
            calls: BTreeMap::new(),
            replicates: 3,
        }
    }

    fn get(s: &Score, k: &str) -> Estimate {
        s.modes["code"].headline.stats[k]
    }

    fn close(x: Option<f64>, want: f64) -> bool {
        x.is_some_and(|x| (x - want).abs() < 1e-12)
    }

    fn inside(e: &Estimate) -> bool {
        match (e.value, e.ci95) {
            (Some(v), Some((lo, hi))) => lo <= v + 1e-12 && v <= hi + 1e-12,
            _ => false,
        }
    }

    #[test]
    fn scorer_on_a_fixed_decision_table_matches_hand_computed_values() {
        // 12 items in 4 reviews. (review, truth, weight, A refutes, B refutes,
        // tokens A, tokens B).
        let rows = vec![
            // r1: defects.
            row("r1", true, 1.0, true, false, 100.0, 150.0), // b
            row("r1", true, 2.0, false, true, 100.0, 200.0), // c
            row("r1", true, 1.0, false, false, 100.0, 100.0),
            // r2: defects.
            row("r2", true, 2.0, false, true, 200.0, 200.0), // c
            row("r2", true, 1.0, false, false, 50.0, 80.0),
            row("r2", true, 1.0, true, true, 100.0, 100.0),
            // r3: not defects.
            row("r3", false, 2.0, false, true, 100.0, 300.0), // c
            row("r3", false, 1.0, false, false, 100.0, 100.0),
            row("r3", false, 1.0, false, true, 0.0, 100.0), // c
            // r4: not defects.
            row("r4", false, 2.0, false, true, 100.0, 100.0), // c
            row("r4", false, 1.0, true, true, 100.0, 100.0),
            row("r4", false, 1.0, false, true, 100.0, 140.0), // c
        ];
        let s = score(&table(rows), 500, 0);
        let m = &s.modes["code"];
        let d = m.headline.discordant[0];
        assert_eq!((d.b, d.c), (1, 6));
        assert!((d.p - 0.125).abs() < 1e-15, "{}", d.p);
        // Defects: weights 1,2,1,2,1,1 = 8. A refutes r1#1 (1) and r2#3 (1) = 2.
        // B refutes r1#2 (2), r2#1 (2), r2#3 (1) = 5.
        assert!(close(get(&s, "falseDropA").value, 2.0 / 8.0));
        assert!(close(get(&s, "falseDropB").value, 5.0 / 8.0));
        assert!(close(get(&s, "deltaFalseDrop").value, 3.0 / 8.0));
        // Not defects: weights 2,1,1,2,1,1 = 8. A keeps all but r4#2 (1): 7.
        // B keeps only r3#2 (1).
        assert!(close(get(&s, "falseKeepA").value, 7.0 / 8.0));
        assert!(close(get(&s, "falseKeepB").value, 1.0 / 8.0));
        assert!(close(get(&s, "deltaFalseKeep").value, -6.0 / 8.0));
        // Δtok: Σw(tB − tA) / Σw over all 12 (Σw = 16).
        // r1: 1·50 + 2·100 + 0; r2: 0 + 1·30 + 0; r3: 2·200 + 0 + 1·100;
        // r4: 0 + 0 + 1·40. Total 820.
        assert!(close(get(&s, "deltaTokens").value, 820.0 / 16.0));
        for k in [
            "deltaFalseKeep",
            "deltaFalseDrop",
            "deltaTokens",
            "falseDropA",
            "falseDropB",
        ] {
            let e = get(&s, k);
            assert!(inside(&e), "{k}: {e:?}");
            // A resample that draws no item of a rate's denominator is
            // skipped for that rate only.
            assert!(e.resamples > 400 && e.resamples <= 500, "{k}: {e:?}");
        }
        assert_eq!(get(&s, "deltaTokens").resamples, 500, "S is never empty");
        assert_eq!(m.headline.scored.n, 12);
        assert!((m.headline.scored.weighted - 16.0).abs() < 1e-12);
        assert_eq!(m.headline.reviews, 4);
    }

    #[test]
    fn cluster_bootstrap_moves_a_review_s_items_together() {
        // Review X: 10 not-defects A keeps; review Y: 1 not-defect A refutes.
        let mut rows: Vec<Row> = (0..10)
            .map(|_| row("X", false, 1.0, false, false, 1.0, 1.0))
            .collect();
        rows.push(row("Y", false, 1.0, true, true, 1.0, 1.0));
        let t = table(rows);
        let s = score(&t, 400, 7);
        let fk = get(&s, "falseKeepA");
        assert!(close(fk.value, 10.0 / 11.0));
        let (lo, hi) = fk.ci95.unwrap_or((f64::NAN, f64::NAN));
        for v in [lo, hi] {
            assert!(
                [0.0, 10.0 / 11.0, 1.0]
                    .iter()
                    .any(|x| (v - x).abs() < 1e-12),
                "{v} is not a value cluster resampling can produce"
            );
        }
        let again = score(&t, 400, 7);
        assert_eq!(get(&again, "falseKeepA").ci95, fk.ci95, "seeded");
    }

    #[test]
    fn rate_change_per_million_tokens_is_the_ratio_with_a_joint_interval() {
        assert!(
            close(per_million_pp(0.10, 50_000.0), 200.0),
            "200 pts per 1M"
        );
        assert_eq!(per_million_pp(0.1, 0.0), None);
        // Ten defects in ten reviews: B refutes one, A none; B spends 50,000
        // more tokens on every item.
        let mut rows: Vec<Row> = (0..10)
            .map(|i| {
                row(
                    &format!("r{i}"),
                    true,
                    1.0,
                    false,
                    false,
                    100_000.0,
                    150_000.0,
                )
            })
            .collect();
        rows[0].cells[1].decision = Some(true);
        let s = score(&table(rows.clone()), 1000, 0);
        assert!(close(get(&s, "deltaFalseDrop").value, 0.10));
        assert!(close(get(&s, "deltaTokens").value, 50_000.0));
        let ppm = get(&s, "deltaFalseDropPerMillion");
        assert!(close(ppm.value, 200.0), "{ppm:?}");
        assert!(inside(&ppm), "{ppm:?}");
        assert!(s.modes["code"].per_million_informative);
        // Token differences of both signs: Δtok's interval holds 0.
        for (i, r) in rows.iter_mut().enumerate() {
            let t = if i % 2 == 0 { 300_000.0 } else { 10_000.0 };
            r.cells[1].tokens = Some(TokenMeans {
                input: t,
                ..TokenMeans::default()
            });
        }
        let s = score(&table(rows), 1000, 0);
        let dt = get(&s, "deltaTokens");
        assert!(
            dt.ci95.is_some_and(|(lo, hi)| lo <= 0.0 && hi >= 0.0),
            "{dt:?}"
        );
        assert!(!s.modes["code"].per_million_informative);
    }

    #[test]
    fn labelled_refuted_item_at_inclusion_half_weighs_two_in_false_drop() {
        let corpus_sha = "c".repeat(64);
        let labels_text = format!(
            "{}\n{}\n{}\n",
            serde_json::json!({"header": {"instrument": LABELS_INSTRUMENT, "corpus": {"sha256": corpus_sha}}}),
            serde_json::json!({"id": "ref-1", "set": "label", "verdict": "defect", "inclusionProbability": 0.5}),
            serde_json::json!({"id": "ref-2", "set": "label", "verdict": "defect", "inclusionProbability": 0.5}),
        );
        let labels = load_labels(&labels_text, &corpus_sha).unwrap_or_else(|e| panic!("{e}"));
        assert!(
            load_labels(&labels_text, "other").is_err(),
            "another corpus is refused"
        );
        let item = |id: &str, refuted: bool, disposition: &str| {
            JsValue::parse(
                &serde_json::json!({
                    "id": id, "mode": "code", "reviewId": format!("rv-{id}"),
                    "finding": {"confidence": 90},
                    "verdict": {"refuted": refuted},
                    "disposition": if refuted { serde_json::Value::Null } else { serde_json::json!({"status": disposition}) },
                })
                .to_string(),
            )
            .unwrap_or(JsValue::Null)
        };
        let items = vec![
            item("ref-1", true, ""),
            item("ref-2", true, ""),
            item("add-1", false, "addressed"),
            item("add-2", false, "addressed"),
        ];
        let fractions = super::super::replay::parse_fractions(&[]).unwrap_or_default();
        let sel =
            super::super::replay::select(&items, Some(&labels), &fractions, 1.0, 0, &mut |_| {
                Ok(false)
            })
            .unwrap_or_else(|e| panic!("{e}"));
        let weights: Vec<f64> = sel.selected.iter().map(ReplayItem::weight).collect();
        assert_eq!(weights, [2.0, 2.0, 1.0, 1.0]);
        // Arm A refutes ref-1 only; B refutes nothing. Three replicates each.
        let arms = [
            Arm {
                model: "claude-x".to_owned(),
                effort: "high".to_owned(),
                preset: None,
            },
            Arm {
                model: "claude-x".to_owned(),
                effort: "xhigh".to_owned(),
                preset: None,
            },
        ];
        let mut records = Vec::new();
        for s in &sel.selected {
            for (a, arm) in arms.iter().enumerate() {
                for rep in 1..=3 {
                    let refuted = a == 0 && s.id == "ref-1";
                    records.push(
                        JsValue::parse(
                            &serde_json::json!({
                                "id": s.id, "arm": {"model": arm.model, "effort": arm.effort},
                                "replicate": rep, "promptSha256": "p", "schemaSha256": "s",
                                "decision": {"refuted": refuted, "inScope": null, "confidence": 80},
                                "tokens": {"input": 1, "output": 1, "cacheRead": 0, "cacheWrite": 0},
                            })
                            .to_string(),
                        )
                        .unwrap_or(JsValue::Null),
                    );
                }
            }
        }
        let inputs: Vec<(&ReplayItem, &str)> = sel.selected.iter().map(|s| (s, "p")).collect();
        let t = decision_table(&inputs, &records, &arms, 3, "s");
        let s = score(&t, 200, 0);
        assert!(
            close(get(&s, "falseDropA").value, 2.0 / 6.0),
            "weighted, not 1/4"
        );
        assert!(close(get(&s, "falseDropB").value, 0.0));
    }

    #[test]
    fn exceeds_compares_the_absolute_difference_with_the_mdd() {
        assert_eq!(exceeds(Some(-0.2), Some(0.1)), Some(true));
        assert_eq!(exceeds(Some(0.05), Some(0.1)), Some(false));
        assert_eq!(exceeds(None, Some(0.1)), None);
        assert_eq!(exceeds(Some(0.2), None), None);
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
    fn a_single_cluster_population_has_no_mdd_verdict() {
        // One review: every bootstrap resample is the same, so SE is 0.
        let rows = vec![
            row("only", true, 1.0, false, true, 100.0, 300.0),
            row("only", false, 1.0, false, true, 100.0, 300.0),
            row("only", true, 1.0, false, false, 100.0, 300.0),
            row("only", false, 1.0, false, false, 100.0, 300.0),
        ];
        let s = score(&table(rows), 200, 0);
        let h = &s.modes["code"].headline;
        assert!(close(h.stats["deltaTokens"].value, 200.0));
        for p in [&h.power_tokens, &h.power_fk, &h.power_fd] {
            assert_eq!(p.mdd_bootstrap, None, "{p:?}");
            assert_eq!(p.exceeds_mdd_bootstrap, None, "{p:?}");
            assert_eq!(p.exceeds_mdd, None, "{p:?}");
        }
        let doc = report_value(&JsValue::Null, &s);
        let p = at(
            &doc,
            &["score", "modes", "code", "headline", "power", "tokens"],
        );
        assert_eq!(p.and_then(|p| p.get("mddBootstrap")), Some(&JsValue::Null));
        assert_eq!(verdict(p.and_then(|p| p.get("exceedsMddBootstrap"))), "n/a");
    }

    #[test]
    fn project_strata_score_each_project_s_rows_alone() {
        let in_project = |p: &str, r: Row| Row {
            project: p.to_owned(),
            ..r
        };
        let rows = vec![
            // p1: 2 defects (B refutes one), 1 not-defect (A keeps, B refutes);
            // Δtok 100 on each of 3 items.
            in_project("p1", row("a", true, 1.0, false, true, 100.0, 200.0)),
            in_project("p1", row("a", true, 1.0, false, false, 100.0, 200.0)),
            in_project("p1", row("b", false, 1.0, false, true, 100.0, 200.0)),
            // p2: 1 defect (A refutes), 2 not-defects (both kept by both);
            // Δtok -50 on each of 3 items.
            in_project("p2", row("c", true, 1.0, true, false, 100.0, 50.0)),
            in_project("p2", row("c", false, 1.0, false, false, 100.0, 50.0)),
            in_project("p2", row("d", false, 1.0, false, false, 100.0, 50.0)),
        ];
        let headline_only = score(&table(rows.clone()), 200, 0);
        let s = score(&table(rows), 200, 0);
        let m = &s.modes["code"];
        let p1 = &m.by_project["p1"].population;
        let p2 = &m.by_project["p2"].population;
        let v = |p: &Population, k: &str| p.stats[k].value;
        assert!(close(v(p1, "deltaFalseDrop"), 0.5));
        assert!(close(v(p1, "deltaFalseKeep"), -1.0));
        assert!(close(v(p1, "deltaTokens"), 100.0));
        assert!(close(v(p2, "deltaFalseDrop"), -1.0));
        assert!(close(v(p2, "deltaFalseKeep"), 0.0));
        assert!(close(v(p2, "deltaTokens"), -50.0));
        assert!(close(
            m.by_project["p1"].token_classes[1].input.into(),
            200.0
        ));
        assert_eq!(p1.defects.n + p2.defects.n, m.headline.defects.n);
        assert_eq!(
            p1.not_defects.n + p2.not_defects.n,
            m.headline.not_defects.n
        );
        assert_eq!(p1.scored.n + p2.scored.n, m.headline.scored.n);
        assert_eq!(m.by_project.len(), 2);
        // The headline is the same with or without the strata.
        for k in STATS {
            assert_eq!(
                m.headline.stats[k], headline_only.modes["code"].headline.stats[k],
                "{k}"
            );
        }
        assert!(close(v(&m.headline, "deltaTokens"), 25.0));
    }

    #[test]
    fn majority_failures_and_flips() {
        let item = ReplayItem {
            index: 0,
            id: "i".to_owned(),
            mode: "plan".to_owned(),
            review_id: "r".to_owned(),
            project: "demo".to_owned(),
            class: "addressed",
            unlabelled_kind: None,
            truth: Some(true),
            pi_label: 1.0,
            below_floor: false,
            pi_replay: 1.0,
        };
        let arms = [
            Arm {
                model: "m".to_owned(),
                effort: "high".to_owned(),
                preset: None,
            },
            Arm {
                model: "m".to_owned(),
                effort: "max".to_owned(),
                preset: None,
            },
        ];
        let rec = |effort: &str, rep: usize, refuted: Option<bool>, in_scope: Option<bool>| {
            JsValue::parse(
                &serde_json::json!({
                    "id": "i", "arm": {"model": "m", "effort": effort}, "replicate": rep,
                    "promptSha256": "p", "schemaSha256": "s",
                    "decision": refuted.map(|r| serde_json::json!({"refuted": r, "inScope": in_scope, "confidence": 1})),
                    "tokens": {"input": 10, "output": 0, "cacheRead": 0, "cacheWrite": 0},
                })
                .to_string(),
            )
            .unwrap_or(JsValue::Null)
        };
        let records = vec![
            rec("high", 1, Some(true), Some(false)),
            rec("high", 2, Some(false), Some(false)),
            rec("high", 3, Some(true), None),
            rec("max", 1, Some(true), None),
            rec("max", 2, None, None),
            rec("max", 3, Some(false), None),
        ];
        let t = decision_table(&[(&item, "p")], &records, &arms, 3, "s");
        let r = &t.rows[0];
        assert_eq!(r.cells[0].decision, Some(true), "2 of 3 refute");
        assert_eq!(r.cells[0].unanimous, Some(false), "a flip");
        assert_eq!(r.cells[0].in_scope_false, Some(true), "2 of 3 out of scope");
        assert_eq!(
            r.cells[1].decision, None,
            "1 to 1 with a failure is no majority"
        );
        assert_eq!(r.cells[1].unanimous, None, "not all replicates valid");
        assert_eq!(t.calls["plan"][1].failed, 1);
        assert!((t.calls["plan"][1].failed_tokens - 10.0).abs() < 1e-12);
        let s = score(&t, 10, 0);
        assert_eq!(s.modes["plan"].incomplete, 1);
        assert_eq!(s.modes["plan"].headline.scored.n, 0);
    }
}
