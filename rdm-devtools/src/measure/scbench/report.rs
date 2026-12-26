//! `rdm-measure scbench report`: aggregates one run's SCBench outputs per arm,
//! with a seed-bootstrap confidence interval on every figure, sets each rdm
//! arm against each control arm, and optionally saves or compares against a
//! baseline ([`super::baseline`]).
//!
//! The report reads the run record (`<run>/rdm-scbench-run.json`) through its
//! own lenient view, so a phase 1-4 record (no `schema`, one entry per arm)
//! is still read, then each included unit's checkpoint tree
//! ([`super::outputs`]). It writes `<run>/rdm-scbench-report.json` (the
//! [`Report`]) and `<run>/rdm-scbench-report.md` (rendered from it), and
//! prints the chosen format. It never gates: the exit code is 0 whenever a
//! report was produced.
//!
//! Code quality is reported three ways: application code alone (`app_*`,
//! the headline), the agent-written tests alone (`tests_*`), both recomputed
//! from SCBench's per-file rows split by [`outputs::is_test_file`]; and
//! SCBench's own whole-snapshot figures (`<metric>_final`/`_change`, scope
//! `snapshot`), which include the tests and keep their schema-1 keys so an
//! old report stays comparable. The hidden `Regression` tests are reported
//! beside them ([`outputs::regressions`]).
//!
//! Schema 3 adds what each arm's quality costs: every arm's lift over a
//! baseline arm (`--lift-against`, default [`DEFAULT_LIFT_AGAINST`]) on each
//! of [`LIFT_MEASURES`], its extra cost per checkpoint, and the price of a
//! unit of lift where the lift's interval excludes 0 ([`CostPerLift`]); and,
//! for the rdm arms, each checkpoint's cost split by lane stage
//! ([`super::stages`]).
//!
//! Schema 4 sets every arm against the same baseline arm as paired,
//! budget-matched per-checkpoint slopes ([`PairedComparison`],
//! [`super::slopes`]): per problem and seed, the OLS slope of SCBench's
//! erosion and verbosity and of the application code's Cognitive
//! Complexity per kLOC ([`super::cognitive`]) against the checkpoint index,
//! paired by problem with a bootstrap over problems; the same difference
//! over only the problems where both arms' token spend is within 20%; the
//! paired token difference, per lane stage where both arms record stages;
//! and each slope difference per million additional tokens. Each arm's
//! summary also gains its strict and last-checkpoint solve rates and the
//! Cognitive Complexity density of its application code.
//!
//! Schema 5 gives every arm, alone, the spread of the same per-problem,
//! per-seed slopes and of its tokens ([`ArmReport::variance`],
//! [`slopes::arm_variance`]), so a one-arm pilot can size a paired sweep.
//!
//! Schema 6 reports the dependency trap ([`super::rescore`]) per arm
//! ([`ArmReport::dependency_trap`]): which checkpoints hit it, whether their
//! re-score ran, and the headline solve figures ([`SENSITIVITY_METRICS`])
//! recomputed with the re-scored evaluations substituted for the trapped
//! checkpoints. Those are a sensitivity figure beside the official ones,
//! which they never replace; without a finished re-score of every trapped
//! unit there is no sensitivity figure, only the status saying so.
//!
//! Schema 7 counts, per arm, the values left out because SCBench recorded
//! `Infinity`, `-Infinity` or `NaN` for them
//! ([`ArmReport::non_finite_left_out`]). Such a value is missing data in
//! every figure: a sum or mean takes the checkpoints that have the value, a
//! slope the remaining ones at their own index.
//!
//! Schema 9 names, per arm, the checkpoints whose agent session was cut off
//! before reporting its result ([`ArmReport::usage_incomplete`]). Their
//! recorded cost, tokens and steps are incomplete, and stay in every figure.
//!
//! Schema 10 prices each request at its own model's list price as the run
//! recorded it, so a lane that mixes models is priced whole. It names the
//! models of each lane stage ([`ArmReport::stage_models`]) and the models
//! whose recorded cost was not at list price and was corrected
//! ([`ArmReport::cost_corrections`]), and adds the pinned lane models to the
//! pins ([`Pins::lane_models`]). A run recorded without prices is priced from
//! its model file, and keeps every recorded cost.
//!
//! Schema 11 adds the effort of the rdm arms' main thread
//! ([`Pins::session_effort`]) and the auto-compact window
//! ([`Pins::auto_compact_window`]) to the pins.
//!
//! Schema 12 counts the phases of each checkpoint, and how many of them were
//! landed and parked, for an arm that gives each checkpoint a roadmap of its
//! own ([`CheckpointReport::phases`]).

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::baseline::{self, BaselineComparison};
use super::exec::write_file;
use super::lane::{Outcome, PhaseCounts, Reason};
use super::manifest::{self, ArmGroup, ArmImage};
use super::models::RunModels;
use super::outputs::{self, EROSION, PassPolicy, ProblemOutput};
use super::plan::RECORD_FILE;
use super::rescore::{self, Trapped};
use super::slopes::{
    self, ArmVariance, PairedDelta, PerMillionTokens, PerTokenStatus, ProblemSeries, StageSeries,
};
use super::stages::{Breakdown, Pricing, Stage, StageUsage, Tokens};
use super::stats;

/// The report JSON's file name, beside the run record.
pub const REPORT_JSON: &str = "rdm-scbench-report.json";
/// The rendered markdown report's file name, beside the run record.
pub const REPORT_MD: &str = "rdm-scbench-report.md";
/// The report JSON's schema version.
pub const REPORT_SCHEMA: u32 = 12;
/// The arm lift is priced against when `--lift-against` is not given.
pub const DEFAULT_LIFT_AGAINST: &str = "just-solve";
/// The summary metrics lift is priced on, in report order.
pub const LIFT_MEASURES: [&str; 8] = [
    PASS_RATE,
    "app_cc_mean_final",
    "app_cc_high_count_final",
    "app_max_nesting_depth_final",
    "app_lint_per_loc_final",
    "scb_erosion_final",
    "scb_cloned_pct_final",
    "scb_verbosity_final",
];

/// What `scbench report` prints to stdout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// The rendered markdown (`rdm-scbench-report.md`).
    Markdown,
    /// The report JSON (`rdm-scbench-report.json`).
    Json,
}

/// Options for [`run`].
#[derive(Debug, Clone)]
pub struct ReportOptions {
    /// The run directory (`--out` of `scbench run`).
    pub run: PathBuf,
    /// A baseline to render the run beside (`--baseline`).
    pub baseline: Option<String>,
    /// Save the run as this baseline (`--save-baseline`).
    pub save_baseline: Option<String>,
    /// The arm to price lift against (`--lift-against`); `None` is
    /// [`DEFAULT_LIFT_AGAINST`], which a run may lack.
    pub lift_against: Option<String>,
    /// What to print.
    pub format: Format,
}

/// The pins a run and a baseline are keyed by.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pins {
    /// The rdm checkout under test (the treatment).
    pub rdm_sha: Option<String>,
    /// The SCBench commit.
    pub scbench_sha: Option<String>,
    /// The `scb-problems` commit.
    pub problems_sha: Option<String>,
    /// The SCBench model name.
    pub model: Option<String>,
    /// The Claude Code version both agent images install.
    pub claude_code_version: Option<String>,
    /// The SCBench environment: the name of a config in the SCBench checkout
    /// (whose content `scbench_sha` pins), or `<manifest value>@<first 12
    /// hex digits of its SHA-256>` for a file the run copied, so a file
    /// edited in place is a different pin. `None` in a baseline saved before
    /// report schema 8.
    #[serde(default)]
    pub environment: Option<String>,
    /// The version of each model alias the lane may name
    /// (`opus=<id>, sonnet=<id>`). `None`, and left out, for a run that did
    /// not pin them, as every run before report schema 10.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lane_models: Option<String>,
    /// The effort of the rdm arms' main thread (`[rdm] session_effort`).
    /// `None`, and left out, for a run that ran every agent at `[agent]
    /// thinking`, as every run before report schema 11.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_effort: Option<String>,
    /// The context size in tokens at which a session is compacted. `None`,
    /// and left out, for a run that left it to Claude Code, as every run
    /// before report schema 11.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_compact_window: Option<String>,
}

const LANE_MODELS: &str = "lane_models";
const SESSION_EFFORT: &str = "session_effort";
const AUTO_COMPACT_WINDOW: &str = "auto_compact_window";

/// The pins a run may lack and still be saved as a baseline, by name.
pub(super) const OPTIONAL_PINS: [&str; 3] = [LANE_MODELS, SESSION_EFFORT, AUTO_COMPACT_WINDOW];

impl Pins {
    /// Every pin by name, in report order.
    pub fn named(&self) -> [(&'static str, Option<&str>); 9] {
        [
            ("rdm_sha", self.rdm_sha.as_deref()),
            ("scbench_sha", self.scbench_sha.as_deref()),
            ("problems_sha", self.problems_sha.as_deref()),
            ("model", self.model.as_deref()),
            ("claude_code_version", self.claude_code_version.as_deref()),
            ("environment", self.environment.as_deref()),
            (LANE_MODELS, self.lane_models.as_deref()),
            (SESSION_EFFORT, self.session_effort.as_deref()),
            (AUTO_COMPACT_WINDOW, self.auto_compact_window.as_deref()),
        ]
    }
}

/// How every interval was drawn.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Bootstrap {
    /// The resample unit (`seed`).
    pub unit: String,
    /// The interval method (`percentile`).
    pub method: String,
    /// Resamples per statistic.
    pub resamples: usize,
    /// The confidence level.
    pub level: f64,
    /// The generator (`splitmix64`).
    pub rng: String,
    /// How each statistic's generator is seeded from its key.
    pub seed_key: String,
}

/// One summary metric and which direction is better.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MetricInfo {
    /// The metric key.
    pub key: String,
    /// `higher`, `lower`, or `null` for a context-only metric (`sloc`,
    /// the `tests_*` measures).
    pub better: Option<String>,
    /// What code a quality metric measures: `application`, `tests` or
    /// `snapshot` (SCBench's whole snapshot, tests included); `null` for
    /// pass, regression and usage metrics, and in a schema-1 report.
    #[serde(default)]
    pub scope: Option<String>,
}

impl MetricInfo {
    /// The metric's row label: its key, marked when it is a whole-snapshot
    /// figure.
    pub fn label(&self) -> String {
        match self.scope.as_deref() {
            Some(SNAPSHOT) => format!("{} (SCBench snapshot, includes tests)", self.key),
            _ => self.key.clone(),
        }
    }
}

/// One per-seed value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sample {
    /// The seed (`null` for a phase 1-4 record, which has none).
    pub seed: Option<u64>,
    /// The value.
    pub value: f64,
}

/// A metric over an arm's seeds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Stat {
    /// The plain sample mean.
    pub mean: f64,
    /// The interval's lower bound; `null` when `n < 2`.
    pub ci_low: Option<f64>,
    /// The interval's upper bound; `null` when `n < 2`.
    pub ci_high: Option<f64>,
    /// The number of seeds with a value.
    pub n: usize,
    /// Each seed's value, in seed order.
    pub samples: Vec<Sample>,
}

impl Stat {
    /// The values of [`Stat::samples`].
    pub fn values(&self) -> Vec<f64> {
        self.samples.iter().map(|s| s.value).collect()
    }
}

/// A difference of two groups' means, `a - b`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Delta {
    /// `mean(a) - mean(b)`.
    pub estimate: f64,
    /// The unpaired bootstrap interval's lower bound; `null` when either
    /// group has fewer than two seeds.
    pub ci_low: Option<f64>,
    /// The interval's upper bound.
    pub ci_high: Option<f64>,
    /// Group `a`'s seeds.
    pub n_a: usize,
    /// Group `b`'s seeds.
    pub n_b: usize,
    /// Whether the interval excludes 0 (a reading aid, not a
    /// multiple-comparison-corrected test).
    pub excludes_zero: bool,
}

/// One checkpoint of one problem, over an arm's seeds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CheckpointReport {
    /// The problem.
    pub problem: String,
    /// The checkpoint's directory name.
    pub checkpoint: String,
    /// Its `order`.
    pub order: i64,
    /// 1 when the checkpoint passed on a seed, 0 when not.
    pub passed: Option<Stat>,
    /// Each erosion metric at this checkpoint.
    pub metrics: BTreeMap<String, Option<Stat>>,
    /// Each erosion metric minus its value at the previous checkpoint of the
    /// same problem and seed.
    pub delta: BTreeMap<String, Option<Stat>>,
    /// Each erosion metric over the application code alone.
    #[serde(default)]
    pub application: BTreeMap<String, Option<Stat>>,
    /// Each application-code erosion metric minus its previous value.
    #[serde(default)]
    pub application_delta: BTreeMap<String, Option<Stat>>,
    /// Each erosion metric over the test files alone, plus `file_count` and
    /// `code_ratio` (test lines per application line).
    #[serde(default)]
    pub tests: BTreeMap<String, Option<Stat>>,
    /// Hidden `Regression` tests passed.
    #[serde(default)]
    pub regression_passed: Option<Stat>,
    /// Hidden `Regression` tests run.
    #[serde(default)]
    pub regression_total: Option<Stat>,
    /// Regressions first seen at this checkpoint.
    #[serde(default)]
    pub regressions_new: Option<Stat>,
    /// Regressions open after this checkpoint.
    #[serde(default)]
    pub regressions_open: Option<Stat>,
    /// Its cost and tokens per lane stage ([`Stage`] key); rdm arms only,
    /// empty otherwise.
    #[serde(default)]
    pub stages: BTreeMap<String, StageCheckpoint>,
    /// Its phases, for an arm with a roadmap per checkpoint; `null` for any
    /// other arm, and when no seed has them ([`super::lane::CheckpointRecord`]).
    #[serde(default)]
    pub phases: Option<PhaseStats>,
}

/// The phases of one checkpoint ([`super::lane::PhaseCounts`]) over an arm's
/// seeds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PhaseStats {
    /// All of them.
    pub total: Stat,
    /// Those landed on `main`.
    pub landed: Stat,
    /// Those parked.
    pub parked: Stat,
}

/// One lane stage at one checkpoint, over an arm's seeds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StageCheckpoint {
    /// Its dollars, less those of a model without a price; `null` when the
    /// run has no price at all.
    pub cost_usd: Option<Stat>,
    /// Its tokens, every class summed.
    pub tokens: Option<Stat>,
}

/// One lane stage over an arm's seeds: per seed, the stage's sum over the
/// checkpoints with a breakdown ([`outputs::CheckpointOutput::stages`])
/// divided by their number.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StageFigures {
    /// Dollars per checkpoint, less those of a model without a price; `null`
    /// when the run has no price at all.
    pub cost_usd_per_checkpoint: Option<Stat>,
    /// Tokens per checkpoint, every class summed.
    pub tokens_per_checkpoint: Option<Stat>,
}

/// One model's usage in one lane stage over an arm's seeds, averaged over
/// the same checkpoints as [`StageFigures`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StageModel {
    /// The stage ([`Stage`] key). `unattributed` holds only the traced
    /// requests no stage could be given.
    pub stage: String,
    /// The model that ran the requests.
    pub model: String,
    /// Tokens per checkpoint, every class summed.
    pub tokens_per_checkpoint: Option<Stat>,
    /// Dollars per checkpoint; `null` when the model has no price.
    pub cost_usd_per_checkpoint: Option<Stat>,
}

/// One model whose recorded cost was not at list price, summed over an arm's
/// corrected checkpoints ([`outputs::CostCorrection`]).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CorrectedModel {
    /// The model.
    pub model: String,
    /// How many checkpoints were corrected.
    pub checkpoints: u64,
    /// The dollars Claude Code recorded for it.
    pub recorded_usd: f64,
    /// Its dollars at list price, which the arm's figures use.
    pub list_usd: f64,
}

/// Why a lift is or is not priced.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PriceStatus {
    /// Either side lacks the measure or the cost.
    NoData,
    /// Fewer than two seeds on either side: no interval, so lift cannot be
    /// told from noise.
    NoInterval,
    /// The lift's interval contains 0.
    IncludesZero,
    /// The lift's interval lies below 0: the arm is worse.
    Worse,
    /// The lift excludes 0 and the arm costs no more than the baseline.
    NoExtraCost,
    /// Priced: extra cost per checkpoint over lift.
    Priced,
}

/// The price of one arm's lift on one measure.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LiftPrice {
    /// Whether and why not it is priced.
    pub status: PriceStatus,
    /// USD per checkpoint per unit of the measure, when `priced`; it has no
    /// interval.
    pub usd_per_unit: Option<f64>,
}

/// One arm's lift on one measure.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LiftMeasure {
    /// The measure's better direction.
    pub better: Option<String>,
    /// The measure's scope ([`MetricInfo::scope`]).
    pub scope: Option<String>,
    /// `arm − baseline`, oriented so a positive lift is better; `null` when
    /// either side has no value.
    pub lift: Option<Delta>,
    /// Its price.
    pub price: LiftPrice,
}

/// One arm against the lift baseline.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LiftArm {
    /// The arm.
    pub arm: String,
    /// Its group.
    pub group: ArmGroup,
    /// `cost_per_checkpoint_usd` of the arm minus the baseline's, unoriented.
    pub extra_cost_per_checkpoint: Option<Delta>,
    /// Each of [`CostPerLift::measures`].
    pub measures: BTreeMap<String, LiftMeasure>,
}

/// Every arm's quality lift over one baseline arm, and its price.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CostPerLift {
    /// The baseline arm.
    pub against: String,
    /// The measures, in order ([`LIFT_MEASURES`]).
    pub measures: Vec<String>,
    /// Every other arm, in arm order.
    pub arms: Vec<LiftArm>,
}

/// One arm set against the paired-comparison baseline arm. Every
/// difference is the arm minus the baseline, unoriented: for the slope
/// metrics, which are all better lower, a positive difference means the arm
/// degrades faster per checkpoint.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PairedArm {
    /// The arm.
    pub arm: String,
    /// Its group.
    pub group: ArmGroup,
    /// Each of [`PairedComparison::metrics`]: the paired per-checkpoint
    /// slope difference; `null` when no problem pairs.
    pub slopes: BTreeMap<String, Option<PairedDelta>>,
    /// The same, over only the problems whose mean token spend is within
    /// [`slopes::TOKEN_MATCH_TOLERANCE`] of the baseline's.
    pub slopes_token_matched: BTreeMap<String, Option<PairedDelta>>,
    /// The number of token-matched problems.
    pub matched_problems: usize,
    /// The paired per-problem token difference (every class summed over a
    /// problem's checkpoints).
    pub tokens: Option<PairedDelta>,
    /// The paired token difference per lane stage ([`Stage`] key); `null`
    /// unless both arms record stages (two rdm arms).
    pub stage_tokens: Option<BTreeMap<String, Option<PairedDelta>>>,
    /// Each slope difference per million additional tokens.
    pub slope_per_million_tokens: BTreeMap<String, PerMillionTokens>,
}

/// Every arm set against one baseline arm as paired per-checkpoint slopes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PairedComparison {
    /// The baseline arm (`--lift-against`).
    pub against: String,
    /// The token-match tolerance ([`slopes::TOKEN_MATCH_TOLERANCE`]).
    pub token_match_tolerance: f64,
    /// The slope metrics, in order ([`PAIRED_METRICS`]).
    pub metrics: Vec<String>,
    /// How its intervals were drawn: over problems, not seeds.
    pub bootstrap: Bootstrap,
    /// Every other arm, in arm order.
    pub arms: Vec<PairedArm>,
}

/// One arm's figures.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArmReport {
    /// The arm name.
    pub name: String,
    /// `rdm` or `control`.
    pub group: ArmGroup,
    /// The agent image (`stock` or `rdm`), when recorded.
    pub image: Option<ArmImage>,
    /// The seeds included, in order.
    pub seeds: Vec<Option<u64>>,
    /// Every summary metric ([`Report::metrics`]); `null` when no seed has a
    /// value.
    pub summary: BTreeMap<String, Option<Stat>>,
    /// Lane failures per reason, summed over seeds; `null` for an arm with no
    /// lane record.
    pub lane_failure_reasons: Option<BTreeMap<String, u64>>,
    /// Every checkpoint, problem by problem, in `(order, name)` order.
    pub checkpoints: Vec<CheckpointReport>,
    /// Cost and tokens per checkpoint by lane stage ([`Stage`] key); `null`
    /// for a control arm and for an arm with no checkpoint breakdown.
    #[serde(default)]
    pub stage_costs: Option<BTreeMap<String, StageFigures>>,
    /// The arm's own spread, unpaired, of each of [`PAIRED_METRICS`]'
    /// per-checkpoint slope and of its tokens per problem (key `tokens`),
    /// over problems and seeds ([`slopes::arm_variance`]); a key is absent
    /// when the arm has no value for it. `null` in a report saved before
    /// schema 5.
    #[serde(default)]
    pub variance: Option<BTreeMap<String, ArmVariance>>,
    /// The checkpoints that hit the dependency trap and the sensitivity
    /// figures their re-score gives; `null` in a report saved before
    /// schema 6.
    #[serde(default)]
    pub dependency_trap: Option<DependencyTrap>,
    /// Per metric, how many checkpoint values were left out of every figure
    /// over the arm's seeds because SCBench recorded a non-finite one, keyed
    /// as [`outputs::CheckpointOutput::left_out`]; `stages` counts the
    /// checkpoints whose split by lane stage was, in an rdm arm only. Empty
    /// when none was, `null` in a report saved before schema 7.
    #[serde(default)]
    pub non_finite_left_out: Option<BTreeMap<String, u64>>,
    /// The checkpoints with an agent session that was cut off before
    /// reporting its result
    /// ([`outputs::CheckpointOutput::usage_incomplete`]): their cost, tokens
    /// and steps are incomplete, and are in the arm's figures as recorded.
    /// Empty when there is none, `null` in a report saved before schema 9.
    #[serde(default)]
    pub usage_incomplete: Option<Vec<IncompleteUsage>>,
    /// Which models ran in each lane stage, in stage and model order; `null`
    /// exactly when [`ArmReport::stage_costs`] is, and in a report saved
    /// before schema 10.
    #[serde(default)]
    pub stage_models: Option<Vec<StageModel>>,
    /// The models whose recorded cost the arm's figures replace with their
    /// list price. Empty when there is none, `null` in a report saved before
    /// schema 10.
    #[serde(default)]
    pub cost_corrections: Option<Vec<CorrectedModel>>,
}

/// One checkpoint whose recorded usage is incomplete.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IncompleteUsage {
    /// The unit's seed (`null` for a phase 1 to 4 run).
    pub seed: Option<u64>,
    /// The problem name.
    pub problem: String,
    /// The checkpoint's directory name.
    pub checkpoint: String,
}

/// Whether an arm's trapped checkpoints were re-scored.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RescoreStatus {
    /// No checkpoint of the arm hit the trap.
    NotNeeded,
    /// Every unit with a trapped checkpoint has a finished re-score.
    Complete,
    /// At least one unit with a trapped checkpoint has no finished re-score.
    NotRun,
}

impl RescoreStatus {
    /// The status as the JSON spells it.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NotNeeded => "not_needed",
            Self::Complete => "complete",
            Self::NotRun => "not_run",
        }
    }
}

/// One unit's trapped checkpoints and its solve counts, official and
/// re-scored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrapUnit {
    /// The seed.
    pub seed: Option<u64>,
    /// The trapped checkpoints, `<problem>/<checkpoint>`.
    pub trapped: Vec<String>,
    /// Whether its re-score finished.
    pub rescored: bool,
    /// The checkpoints the rates divide by (each problem's expected count,
    /// or its observed count when greater).
    pub checkpoints: u64,
    /// Checkpoints passed under the pass policy, officially.
    pub passed: u64,
    /// Checkpoints strictly solved, officially.
    pub strict_solved: u64,
    /// Checkpoints passed with the re-scored evaluations; `null` without a
    /// finished re-score.
    pub rescored_passed: Option<u64>,
    /// Checkpoints strictly solved with the re-scored evaluations; `null`
    /// without a finished re-score.
    pub rescored_strict_solved: Option<u64>,
}

/// An arm's dependency trap ([`super::rescore`]): a failure type of its own,
/// beside the lane's failure reasons, and the sensitivity of the headline
/// figures to it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DependencyTrap {
    /// Trapped checkpoints, summed over seeds.
    pub trapped: u64,
    /// Whether they were re-scored.
    pub rescore: RescoreStatus,
    /// Every unit with a trapped checkpoint, in seed order.
    pub units: Vec<TrapUnit>,
    /// Each of [`SENSITIVITY_METRICS`] recomputed with the re-scored
    /// evaluations substituted for the trapped checkpoints: a sensitivity
    /// figure, never the official one ([`ArmReport::summary`] holds that).
    /// Equal to the official figure when the status is `not_needed`; `null`
    /// when it is `not_run`.
    pub sensitivity: Option<BTreeMap<String, Option<Stat>>>,
}

/// One rdm arm against one control arm.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Comparison {
    /// The rdm arm.
    pub rdm: String,
    /// The control arm.
    pub control: String,
    /// Every summary metric's `rdm - control`; `null` when either side has
    /// no value.
    pub metrics: BTreeMap<String, Option<Delta>>,
}

/// A unit the report left out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Skipped {
    /// The arm.
    pub arm: String,
    /// The seed.
    pub seed: Option<u64>,
    /// Why it was left out.
    pub reason: String,
}

/// The whole report (`rdm-scbench-report.json`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Report {
    /// [`REPORT_SCHEMA`].
    pub schema: u32,
    /// The run directory.
    pub run: PathBuf,
    /// The run's pins.
    pub pins: Pins,
    /// The problems the run ran (its record's `manifest.problems.subset`,
    /// narrowed by `--problems`); empty in a report saved before it was
    /// recorded.
    #[serde(default)]
    pub problems: Vec<String>,
    /// The run's `--problems` selection; `None` when it ran every subset
    /// problem.
    #[serde(default)]
    pub problems_filter: Option<Vec<String>>,
    /// The pass policy every checkpoint was judged by.
    pub pass_policy: String,
    /// The bootstrap parameters.
    pub bootstrap: Bootstrap,
    /// The summary metrics, in order.
    pub metrics: Vec<MetricInfo>,
    /// Each arm, in manifest order.
    pub arms: Vec<ArmReport>,
    /// Every rdm arm against every control arm, in arm order.
    pub comparisons: Vec<Comparison>,
    /// Every arm's lift over the lift baseline arm and its price; `null`
    /// when the run has no [`DEFAULT_LIFT_AGAINST`] arm and none was named.
    #[serde(default)]
    pub cost_per_lift: Option<CostPerLift>,
    /// Every arm set against the same baseline arm as paired per-checkpoint
    /// slopes; `null` exactly when `cost_per_lift` is.
    #[serde(default)]
    pub paired: Option<PairedComparison>,
    /// Units left out of every figure.
    pub skipped_runs: Vec<Skipped>,
    /// The comparison with `--baseline`, when given.
    pub baseline: Option<BaselineComparison>,
}

// --- The run record, read leniently --------------------------------------

impl RecordView {
    /// The pass policy every checkpoint is judged by.
    pub(super) fn pass_policy(&self) -> Option<&str> {
        self.manifest.agent.pass_policy.as_deref()
    }

    /// The SCBench provider the agents ran under.
    pub(super) fn provider(&self) -> Option<&str> {
        self.manifest.agent.provider.as_deref()
    }

    /// The problems the run ran.
    pub(super) fn problems(&self) -> &[String] {
        &self.manifest.problems.subset
    }

    /// Whether the report includes unit `a`: in a schema-2 record, a unit
    /// whose eval finished; in an older one, a unit whose run directory
    /// exists.
    fn included(&self, a: &ArmView) -> bool {
        if self.schema.is_some_and(|s| s >= 2) {
            a.finished.is_some()
        } else {
            a.run_dir.is_dir()
        }
    }

    /// The units the report includes, in record order.
    pub(super) fn finished_units(&self) -> impl Iterator<Item = &ArmView> {
        self.arms.iter().filter(|a| self.included(a))
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(super) struct RecordView {
    schema: Option<u32>,
    manifest: ManifestView,
    pub(super) manifest_path: Option<PathBuf>,
    rdm: ShaView,
    pub(super) observed: ObservedView,
    problems_filter: Option<Vec<String>>,
    model_file: Option<CopiedFileView>,
    environment_file: Option<CopiedFileView>,
    models: Option<RunModels>,
    arms: Vec<ArmView>,
}

impl RecordView {
    /// [`Pins::lane_models`]; `None` when the run pinned none.
    fn lane_models_pin(&self) -> Option<String> {
        let lane = &self.models.as_ref()?.lane;
        let pins: Vec<String> = lane
            .iter()
            .map(|(alias, id)| format!("{}={id}", alias.as_str()))
            .collect();
        (!pins.is_empty()).then(|| pins.join(", "))
    }

    /// The prices the run is reported at: its own when it recorded them, so
    /// that no later edit of a model file changes its report; else the one in
    /// its model file, `None` when that is not recorded or is gone.
    fn pricing(&self) -> Result<Option<Pricing>, String> {
        if let Some(models) = &self.models {
            return Ok(Some(Pricing::recorded(models.prices.clone())));
        }
        match self.model_file.as_ref().and_then(|f| f.source.as_ref()) {
            Some(source) => Pricing::from_file(source),
            None => Ok(None),
        }
    }

    /// [`Pins::environment`]: the manifest's value, with the start of the
    /// copied file's SHA-256 when the run copied one.
    fn environment_pin(&self) -> Option<String> {
        let value = self.manifest.agent.environment.clone()?;
        let sha256 = self
            .environment_file
            .as_ref()
            .and_then(|f| f.sha256.as_deref());
        Some(match sha256 {
            Some(hex) => format!("{value}@{}", hex.get(..12).unwrap_or(hex)),
            None => value,
        })
    }
}

/// A file the record says the run copied (`exec::CopiedFileRecord`).
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct CopiedFileView {
    source: Option<PathBuf>,
    sha256: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct ManifestView {
    scbench: ShaView,
    problems: ProblemsView,
    agent: AgentView,
    rdm: Option<RdmView>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct RdmView {
    session_effort: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct ShaView {
    sha: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct ProblemsView {
    sha: Option<String>,
    subset: Vec<String>,
    checkpoints: Option<BTreeMap<String, u64>>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct AgentView {
    provider: Option<String>,
    model: Option<String>,
    claude_code_version: Option<String>,
    pass_policy: Option<String>,
    environment: Option<String>,
    auto_compact_window: Option<u64>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(super) struct ObservedView {
    pub(super) claude: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(super) struct ArmView {
    pub(super) name: String,
    group: Option<ArmGroup>,
    image: Option<ArmImage>,
    pub(super) seed: Option<u64>,
    pub(super) run_dir: PathBuf,
    lane: Option<LaneView>,
    finished: Option<String>,
    interrupted: Option<InterruptionView>,
}

/// Why an interrupted unit stopped (`exec::Interruption`).
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct InterruptionView {
    signal: Option<String>,
    step: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct LaneView {
    problems: Vec<LaneProblemView>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct LaneProblemView {
    problem: String,
    checkpoints: Vec<LaneCheckpointView>,
}

#[derive(Debug, Clone, Deserialize)]
struct LaneCheckpointView {
    #[serde(default)]
    checkpoint: String,
    #[serde(default)]
    phases: Option<PhaseCounts>,
    outcome: Outcome,
    #[serde(default)]
    reason: Option<Reason>,
}

impl LaneView {
    fn failures(&self) -> impl Iterator<Item = &LaneCheckpointView> {
        self.problems
            .iter()
            .flat_map(|p| &p.checkpoints)
            .filter(|c| c.outcome == Outcome::LaneFailure)
    }

    /// The phase counts of `problem`'s `checkpoint`, when it has them.
    fn phases(&self, problem: &str, checkpoint: &str) -> Option<PhaseCounts> {
        self.problems
            .iter()
            .filter(|p| p.problem == problem)
            .flat_map(|p| &p.checkpoints)
            .find(|c| c.checkpoint == checkpoint)?
            .phases
    }
}

// --- Metrics ---------------------------------------------------------------

const PASS_RATE: &str = "pass_rate";
const STRICT_SOLVE_RATE: &str = "strict_solve_rate";
const LAST_CHECKPOINT_SOLVE_RATE: &str = "last_checkpoint_solve_rate";
/// The headline figures the dependency trap's re-score recomputes
/// ([`DependencyTrap::sensitivity`]), in report order.
pub const SENSITIVITY_METRICS: [&str; 3] =
    [PASS_RATE, STRICT_SOLVE_RATE, LAST_CHECKPOINT_SOLVE_RATE];
/// Cognitive Complexity per thousand source lines ([`super::cognitive`]).
const COGNITIVE: &str = "cognitive_per_kloc";
/// The paired comparison's slope metrics, in report order.
pub const PAIRED_METRICS: [&str; 3] = ["scb_erosion", "scb_verbosity", "app_cognitive_per_kloc"];
const REGRESSION_PASS_RATE: &str = "regression_pass_rate";
const REGRESSIONS: &str = "regressions";
const REGRESSIONS_PERSISTING: &str = "regressions_persisting";
const LANE_FAILURES: &str = "lane_failures";
const APPLICATION: &str = "application";
const TESTS: &str = "tests";
const SNAPSHOT: &str = "snapshot";
/// The test-set measures beside the erosion metrics.
const TESTS_EXTRA: [&str; 2] = ["file_count", "code_ratio"];
/// SCBench's scb-check composites ([`outputs::ScbCheck`]), reported as
/// `scb_<name>_{final,change}`.
const SCB_CHECK: [&str; 3] = ["erosion", "verbosity", "cloned_pct"];
const COST_PER_CHECKPOINT: &str = "cost_per_checkpoint_usd";
const USAGE: [&str; 10] = [
    "cost_usd",
    COST_PER_CHECKPOINT,
    "tokens_input",
    "tokens_output",
    "tokens_cache_read",
    "tokens_cache_write",
    "tokens_total",
    "steps",
    "wall_clock_seconds",
    LANE_FAILURES,
];

fn erosion_better(e: &str) -> Option<&'static str> {
    match e {
        "sloc" => None,
        "mi_mean" => Some("higher"),
        _ => Some("lower"),
    }
}

/// Every summary metric and its better direction, in report order.
fn metric_infos() -> Vec<MetricInfo> {
    let info = |key: String, better: Option<&str>, scope: Option<&str>| MetricInfo {
        key,
        better: better.map(str::to_owned),
        scope: scope.map(str::to_owned),
    };
    let mut out = vec![
        info(PASS_RATE.to_owned(), Some("higher"), None),
        info(STRICT_SOLVE_RATE.to_owned(), Some("higher"), None),
        info(LAST_CHECKPOINT_SOLVE_RATE.to_owned(), Some("higher"), None),
        info(REGRESSION_PASS_RATE.to_owned(), Some("higher"), None),
        info(REGRESSIONS.to_owned(), Some("lower"), None),
        info(REGRESSIONS_PERSISTING.to_owned(), Some("lower"), None),
    ];
    for suffix in ["final", "change"] {
        for e in EROSION {
            out.push(info(
                format!("app_{e}_{suffix}"),
                erosion_better(e),
                Some(APPLICATION),
            ));
        }
    }
    for suffix in ["final", "change"] {
        out.push(info(
            format!("app_{COGNITIVE}_{suffix}"),
            Some("lower"),
            Some(APPLICATION),
        ));
    }
    for m in EROSION.iter().chain(&TESTS_EXTRA) {
        out.push(info(format!("tests_{m}_final"), None, Some(TESTS)));
    }
    for suffix in ["final", "change"] {
        for e in EROSION {
            out.push(info(
                format!("{e}_{suffix}"),
                erosion_better(e),
                Some(SNAPSHOT),
            ));
        }
    }
    for suffix in ["final", "change"] {
        for s in SCB_CHECK {
            out.push(info(
                format!("scb_{s}_{suffix}"),
                Some("lower"),
                Some(SNAPSHOT),
            ));
        }
    }
    for key in USAGE {
        out.push(info(key.to_owned(), Some("lower"), None));
    }
    out
}

/// The test-set measure `m` (an erosion metric or one of [`TESTS_EXTRA`])
/// of `split`.
#[allow(clippy::cast_precision_loss)]
fn tests_value(split: &outputs::QualitySplit, m: &str) -> Option<f64> {
    match m {
        "file_count" => Some(split.tests_file_count() as f64),
        "code_ratio" => split.code_ratio(),
        e => split.tests.get(e),
    }
}

/// Per problem, the last and the last-minus-first of the values `pick`
/// gives its checkpoints, skipping those without one.
fn finals_and_changes(
    unit: &Unit,
    pick: &dyn Fn(&outputs::CheckpointOutput) -> Option<f64>,
) -> (Vec<f64>, Vec<f64>) {
    let (mut finals, mut changes) = (Vec::new(), Vec::new());
    for p in &unit.problems {
        let values: Vec<f64> = p.checkpoints.iter().filter_map(pick).collect();
        if let (Some(first), Some(last)) = (values.first(), values.last()) {
            finals.push(*last);
            changes.push(last - first);
        }
    }
    (finals, changes)
}

/// One unit: one arm at one seed, read from its checkpoint tree.
struct Unit {
    seed: Option<u64>,
    problems: Vec<ProblemOutput>,
    lane: Option<LaneView>,
    /// Its checkpoints that hit the dependency trap.
    trapped: Vec<Trapped>,
    /// Its re-scored copy's checkpoints, when the re-score finished.
    rescored: Option<Vec<ProblemOutput>>,
}

impl Unit {
    /// The breakdowns of its checkpoints that have one: what every
    /// per-checkpoint stage figure is averaged over.
    fn breakdowns(&self) -> Vec<&Breakdown> {
        self.problems
            .iter()
            .flat_map(|p| &p.checkpoints)
            .filter_map(|c| c.stages.as_ref())
            .collect()
    }

    /// Its problems with each trapped checkpoint replaced by the re-scored
    /// one; `None` without a finished re-score.
    fn substituted(&self) -> Option<Vec<ProblemOutput>> {
        let rescored = self.rescored.as_ref()?;
        let mut problems = self.problems.clone();
        for t in &self.trapped {
            let new = rescored
                .iter()
                .filter(|p| p.problem == t.problem)
                .flat_map(|p| &p.checkpoints)
                .find(|c| c.name == t.checkpoint);
            let slot = problems
                .iter_mut()
                .filter(|p| p.problem == t.problem)
                .flat_map(|p| &mut p.checkpoints)
                .find(|c| c.name == t.checkpoint);
            if let (Some(new), Some(slot)) = (new, slot) {
                *slot = new.clone();
            }
        }
        Some(problems)
    }
}

/// A unit's checkpoint solve counts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct SolveCounts {
    /// Passed under the pass policy.
    passed: u64,
    /// Strictly solved.
    strict: u64,
    /// The checkpoints the rates divide by: per problem, its expected count
    /// or its observed count when greater.
    denominator: u64,
    /// Problems whose last checkpoint was reached and strictly solved.
    last_solved: u64,
    /// The problems counted.
    problems: u64,
}

/// The solve counts of `problems`, each expected to have the checkpoint
/// count `expected` gives it (its observed count when absent).
fn solve_counts(
    problems: &[ProblemOutput],
    expected: Option<&BTreeMap<String, u64>>,
) -> SolveCounts {
    let mut n = SolveCounts {
        problems: problems.len() as u64,
        ..SolveCounts::default()
    };
    for p in problems {
        let observed = p.checkpoints.len() as u64;
        let want = expected
            .and_then(|m| m.get(&p.problem))
            .copied()
            .unwrap_or(observed);
        n.denominator += want.max(observed);
        n.passed += p.checkpoints.iter().filter(|c| c.passed).count() as u64;
        n.strict += p.checkpoints.iter().filter(|c| c.strict_passed).count() as u64;
        // The last checkpoint counts only when the problem reached it.
        if observed > 0 && observed >= want && p.checkpoints.last().is_some_and(|c| c.strict_passed)
        {
            n.last_solved += 1;
        }
    }
    n
}

/// The [`SENSITIVITY_METRICS`] of `n`: each rate with a denominator.
#[allow(clippy::cast_precision_loss)]
fn solve_rates(n: SolveCounts) -> BTreeMap<String, f64> {
    let mut v = BTreeMap::new();
    if n.denominator > 0 {
        v.insert(PASS_RATE.to_owned(), n.passed as f64 / n.denominator as f64);
        v.insert(
            STRICT_SOLVE_RATE.to_owned(),
            n.strict as f64 / n.denominator as f64,
        );
    }
    if n.problems > 0 {
        v.insert(
            LAST_CHECKPOINT_SOLVE_RATE.to_owned(),
            n.last_solved as f64 / n.problems as f64,
        );
    }
    v
}

struct ArmUnits {
    name: String,
    group: ArmGroup,
    image: Option<ArmImage>,
    units: Vec<Unit>,
}

/// The unit's value of every summary metric it has.
fn unit_values(unit: &Unit, expected: Option<&BTreeMap<String, u64>>) -> BTreeMap<String, f64> {
    let mut v = solve_rates(solve_counts(&unit.problems, expected));
    let checkpoints = || unit.problems.iter().flat_map(|p| &p.checkpoints);
    let (mut regression_passed, mut regression_total) = (0u64, 0u64);
    for r in checkpoints().filter_map(|c| c.regression) {
        regression_passed += r.passed;
        regression_total += r.total;
    }
    if regression_total > 0 {
        #[allow(clippy::cast_precision_loss)]
        v.insert(
            REGRESSION_PASS_RATE.to_owned(),
            regression_passed as f64 / regression_total as f64,
        );
    }
    if checkpoints().any(|c| c.evaluated) {
        let tracks: Vec<_> = unit.problems.iter().map(outputs::regressions).collect();
        #[allow(clippy::cast_precision_loss)]
        {
            v.insert(
                REGRESSIONS.to_owned(),
                tracks.iter().map(|t| t.onsets).sum::<u64>() as f64,
            );
            v.insert(
                REGRESSIONS_PERSISTING.to_owned(),
                tracks.iter().map(|t| t.persisting).sum::<u64>() as f64,
            );
        }
    }
    let mut put = |key: String, xs: &[f64]| {
        if let Some(m) = stats::mean(xs) {
            v.insert(key, m);
        }
    };
    for e in EROSION {
        let (finals, changes) = finals_and_changes(unit, &|c| c.split.as_ref()?.application.get(e));
        put(format!("app_{e}_final"), &finals);
        put(format!("app_{e}_change"), &changes);
    }
    let (finals, changes) = finals_and_changes(unit, &|c| c.cognitive?.application.per_kloc());
    put(format!("app_{COGNITIVE}_final"), &finals);
    put(format!("app_{COGNITIVE}_change"), &changes);
    for m in EROSION.iter().chain(&TESTS_EXTRA) {
        let (finals, _) = finals_and_changes(unit, &|c| tests_value(c.split.as_ref()?, m));
        put(format!("tests_{m}_final"), &finals);
    }
    for e in EROSION {
        let (finals, changes) = finals_and_changes(unit, &|c| c.quality.as_ref()?.get(e));
        put(format!("{e}_final"), &finals);
        put(format!("{e}_change"), &changes);
    }
    for s in SCB_CHECK {
        let (finals, changes) = finals_and_changes(unit, &|c| c.scb_check?.get(s));
        put(format!("scb_{s}_final"), &finals);
        put(format!("scb_{s}_change"), &changes);
    }
    // Each usage figure over the checkpoints that have it; no key when none
    // does.
    let usage = |f: &dyn Fn(&outputs::Inference) -> Option<f64>| -> Vec<f64> {
        checkpoints()
            .filter_map(|c| f(c.inference.as_ref()?))
            .collect()
    };
    let costs = usage(&|i| i.cost);
    put(COST_PER_CHECKPOINT.to_owned(), &costs);
    for (key, xs) in [
        ("cost_usd", costs),
        ("steps", usage(&|i| i.steps)),
        ("wall_clock_seconds", usage(&|i| i.elapsed)),
    ] {
        if !xs.is_empty() {
            v.insert(key.to_owned(), xs.iter().sum());
        }
    }
    let tokens: Vec<_> = checkpoints().filter_map(|c| c.inference?.tokens).collect();
    if !tokens.is_empty() {
        let sum = |f: &dyn Fn(&Tokens) -> f64| tokens.iter().map(f).sum::<f64>();
        let classes = [
            ("tokens_input", sum(&|t| t.input)),
            ("tokens_output", sum(&|t| t.output)),
            ("tokens_cache_read", sum(&|t| t.cache_read)),
            ("tokens_cache_write", sum(&|t| t.cache_write)),
        ];
        v.insert(
            "tokens_total".to_owned(),
            classes.iter().map(|(_, t)| t).sum(),
        );
        for (k, t) in classes {
            v.insert(k.to_owned(), t);
        }
    }
    if let Some(lane) = &unit.lane {
        #[allow(clippy::cast_precision_loss)]
        v.insert(LANE_FAILURES.to_owned(), lane.failures().count() as f64);
    }
    v
}

/// `arm`'s [`ArmReport::non_finite_left_out`]. The re-scored copies are not
/// counted: only their solve outcomes feed a figure.
fn non_finite_left_out(arm: &ArmUnits) -> BTreeMap<String, u64> {
    let mut out = BTreeMap::new();
    for key in arm
        .units
        .iter()
        .flat_map(|u| &u.problems)
        .flat_map(|p| &p.checkpoints)
        .flat_map(|c| &c.left_out)
        // A control arm has no figure by lane stage to leave anything out of.
        .filter(|key| arm.group == ArmGroup::Rdm || key.as_str() != "stages")
    {
        *out.entry(key.clone()).or_insert(0) += 1;
    }
    out
}

/// `arm`'s [`ArmReport::usage_incomplete`], unit by unit.
fn usage_incomplete(arm: &ArmUnits) -> Vec<IncompleteUsage> {
    let mut out = Vec::new();
    for unit in &arm.units {
        for problem in &unit.problems {
            for checkpoint in problem.checkpoints.iter().filter(|c| c.usage_incomplete) {
                out.push(IncompleteUsage {
                    seed: unit.seed,
                    problem: problem.problem.clone(),
                    checkpoint: checkpoint.name.clone(),
                });
            }
        }
    }
    out
}

/// `arm`'s dependency trap: its trapped checkpoints, unit by unit, and
/// [`SENSITIVITY_METRICS`] recomputed with each unit's re-scored
/// evaluations substituted for its trapped checkpoints (a unit with none
/// keeps its official figures).
fn dependency_trap(arm: &ArmUnits, expected: Option<&BTreeMap<String, u64>>) -> DependencyTrap {
    let trapped_units: Vec<&Unit> = arm.units.iter().filter(|u| !u.trapped.is_empty()).collect();
    let rescore = if trapped_units.is_empty() {
        RescoreStatus::NotNeeded
    } else if trapped_units.iter().all(|u| u.rescored.is_some()) {
        RescoreStatus::Complete
    } else {
        RescoreStatus::NotRun
    };
    let units = trapped_units
        .iter()
        .map(|u| {
            let official = solve_counts(&u.problems, expected);
            let rescored = u.substituted().map(|p| solve_counts(&p, expected));
            TrapUnit {
                seed: u.seed,
                trapped: u.trapped.iter().map(Trapped::label).collect(),
                rescored: rescored.is_some(),
                checkpoints: official.denominator,
                passed: official.passed,
                strict_solved: official.strict,
                rescored_passed: rescored.map(|r| r.passed),
                rescored_strict_solved: rescored.map(|r| r.strict),
            }
        })
        .collect();
    let sensitivity = (rescore != RescoreStatus::NotRun).then(|| {
        let values: Vec<(Option<u64>, BTreeMap<String, f64>)> = arm
            .units
            .iter()
            .map(|u| {
                let problems = u.substituted().unwrap_or_else(|| u.problems.clone());
                (u.seed, solve_rates(solve_counts(&problems, expected)))
            })
            .collect();
        SENSITIVITY_METRICS
            .iter()
            .map(|&key| {
                let samples = values
                    .iter()
                    .filter_map(|(seed, v)| {
                        Some(Sample {
                            seed: *seed,
                            value: *v.get(key)?,
                        })
                    })
                    .collect();
                (
                    key.to_owned(),
                    stat(&format!("arm/{}/rescored/{key}", arm.name), samples),
                )
            })
            .collect()
    });
    DependencyTrap {
        trapped: arm.units.iter().map(|u| u.trapped.len() as u64).sum(),
        rescore,
        units,
        sensitivity,
    }
}

fn stat(key: &str, samples: Vec<Sample>) -> Option<Stat> {
    let xs: Vec<f64> = samples.iter().map(|s| s.value).collect();
    let mean = stats::mean(&xs)?;
    let ci = stats::mean_ci(key, &xs);
    Some(Stat {
        mean,
        ci_low: ci.map(|c| c.0),
        ci_high: ci.map(|c| c.1),
        n: xs.len(),
        samples,
    })
}

/// `a - b` over two stats' samples, with the unpaired bootstrap interval
/// drawn from `key`'s stream; `None` when either side is missing.
pub(super) fn delta(key: &str, a: Option<&Stat>, b: Option<&Stat>) -> Option<Delta> {
    let (a, b) = (a?, b?);
    let ci = stats::delta_ci(key, &a.values(), &b.values());
    Some(Delta {
        estimate: a.mean - b.mean,
        ci_low: ci.map(|c| c.0),
        ci_high: ci.map(|c| c.1),
        n_a: a.n,
        n_b: b.n,
        excludes_zero: ci.is_some_and(|(lo, hi)| lo > 0.0 || hi < 0.0),
    })
}

/// One unit's values at one checkpoint: whether it passed, and every other
/// figure keyed `<field>.<metric>` for a [`CheckpointReport`] map field
/// (`metrics.cc_max`, `tests.file_count`) or `<field>` for a scalar one
/// (`regression_total`).
type CheckpointValues = (f64, BTreeMap<String, f64>);

/// One checkpoint's values on each seed that has it.
type SeedValues = Vec<(Option<u64>, CheckpointValues)>;

/// The [`CheckpointReport`] map fields over the erosion metrics.
const EROSION_FIELDS: [&str; 4] = ["metrics", "delta", "application", "application_delta"];
/// The [`CheckpointReport`] scalar fields.
const SCALAR_FIELDS: [&str; 4] = [
    "regression_passed",
    "regression_total",
    "regressions_new",
    "regressions_open",
];

/// One checkpoint's erosion metrics.
type Erosion = BTreeMap<&'static str, f64>;

/// The [`CheckpointValues`] key of stage `s`'s `what` (`cost_usd` or
/// `tokens`).
fn stage_value_key(s: Stage, what: &str) -> String {
    format!("stage.{}.{what}", s.as_str())
}

/// Every erosion metric `q` has.
fn erosion_of(q: Option<&outputs::Quality>) -> Erosion {
    EROSION
        .iter()
        .filter_map(|&e| Some((e, q?.get(e)?)))
        .collect()
}

#[allow(clippy::cast_precision_loss)]
fn checkpoint_values(problem: &ProblemOutput) -> Vec<(String, i64, CheckpointValues)> {
    let track = outputs::regressions(problem);
    // The previous checkpoint's (snapshot, application) erosion.
    let mut prev: Option<[Erosion; 2]> = None;
    let mut prev_cognitive: Option<f64> = None;
    let mut out = Vec::new();
    for (i, c) in problem.checkpoints.iter().enumerate() {
        let snapshot = erosion_of(c.quality.as_ref());
        let application = erosion_of(c.split.as_ref().map(|s| &s.application));
        let mut v = BTreeMap::new();
        for (field, delta_field, now, before) in [
            ("metrics", "delta", &snapshot, prev.as_ref().map(|p| &p[0])),
            (
                "application",
                "application_delta",
                &application,
                prev.as_ref().map(|p| &p[1]),
            ),
        ] {
            for (&e, &x) in now {
                v.insert(format!("{field}.{e}"), x);
                if let Some(p) = before.and_then(|b| b.get(e)) {
                    v.insert(format!("{delta_field}.{e}"), x - p);
                }
            }
        }
        if let Some(split) = &c.split {
            for m in EROSION.iter().chain(&TESTS_EXTRA) {
                if let Some(x) = tests_value(split, m) {
                    v.insert(format!("tests.{m}"), x);
                }
            }
        }
        let cognitive = c.cognitive.and_then(|s| s.application.per_kloc());
        if let Some(x) = cognitive {
            v.insert(format!("application.{COGNITIVE}"), x);
            if let Some(p) = prev_cognitive {
                v.insert(format!("application_delta.{COGNITIVE}"), x - p);
            }
        }
        if let Some(x) = c.cognitive.and_then(|s| s.tests.per_kloc()) {
            v.insert(format!("tests.{COGNITIVE}"), x);
        }
        prev_cognitive = cognitive;
        if let Some(r) = c.regression {
            v.insert("regression_passed".to_owned(), r.passed as f64);
            v.insert("regression_total".to_owned(), r.total as f64);
        }
        if let Some(Some(step)) = track.steps.get(i) {
            v.insert("regressions_new".to_owned(), step.new as f64);
            v.insert("regressions_open".to_owned(), step.open as f64);
        }
        if let Some(b) = &c.stages {
            for s in Stage::ALL {
                let u = b.get(s);
                if let Some(cost) = u.cost_usd {
                    v.insert(stage_value_key(s, "cost_usd"), cost);
                }
                v.insert(stage_value_key(s, "tokens"), u.tokens.total());
            }
        }
        out.push((
            c.name.clone(),
            c.order,
            (if c.passed { 1.0 } else { 0.0 }, v),
        ));
        prev = Some([snapshot, application]);
    }
    out
}

/// The [`CheckpointValues`] keys of a checkpoint's phase counts: all, landed
/// and parked.
const PHASE_COUNTS: [&str; 3] = ["phases.total", "phases.landed", "phases.parked"];

#[allow(
    clippy::cast_precision_loss,
    reason = "a checkpoint has a handful of phases"
)]
fn phase_values(n: PhaseCounts) -> impl Iterator<Item = (String, f64)> {
    PHASE_COUNTS
        .into_iter()
        .zip([n.total, n.landed, n.parked])
        .map(|(key, count)| (key.to_owned(), count as f64))
}

fn arm_checkpoints(arm: &ArmUnits, subset: &[String]) -> Vec<CheckpointReport> {
    let mut out = Vec::new();
    for problem in subset {
        // (order, name) -> per-seed values
        let mut rows: BTreeMap<(i64, String), SeedValues> = BTreeMap::new();
        for unit in &arm.units {
            let Some(p) = unit.problems.iter().find(|p| &p.problem == problem) else {
                continue;
            };
            for (name, order, mut values) in checkpoint_values(p) {
                if let Some(n) = unit.lane.as_ref().and_then(|l| l.phases(problem, &name)) {
                    values.1.extend(phase_values(n));
                }
                rows.entry((order, name))
                    .or_default()
                    .push((unit.seed, values));
            }
        }
        for ((order, name), seeds) in rows {
            let key = |metric: &str| format!("checkpoint/{}/{problem}/{name}/{metric}", arm.name);
            let passed = stat(
                &key("passed"),
                seeds
                    .iter()
                    .map(|(seed, v)| Sample {
                        seed: *seed,
                        value: v.0,
                    })
                    .collect(),
            );
            // The stat of value `value_key`, its interval drawn from
            // `stat_key`'s stream.
            let of = |value_key: &str, stat_key: &str| -> Option<Stat> {
                let samples = seeds
                    .iter()
                    .filter_map(|(seed, v)| {
                        Some(Sample {
                            seed: *seed,
                            value: *v.1.get(value_key)?,
                        })
                    })
                    .collect();
                stat(&key(stat_key), samples)
            };
            let mut maps: BTreeMap<&str, BTreeMap<String, Option<Stat>>> = BTreeMap::new();
            for field in EROSION_FIELDS {
                for e in EROSION {
                    let value_key = format!("{field}.{e}");
                    // The schema-1 fields keep their interval streams.
                    let stat_key = match field {
                        "metrics" => e.to_owned(),
                        _ => value_key.clone(),
                    };
                    maps.entry(field)
                        .or_default()
                        .insert(e.to_owned(), of(&value_key, &stat_key));
                }
            }
            for m in EROSION.iter().chain(&TESTS_EXTRA) {
                let value_key = format!("tests.{m}");
                maps.entry(TESTS)
                    .or_default()
                    .insert((*m).to_owned(), of(&value_key, &value_key));
            }
            for field in ["application", "application_delta", TESTS] {
                let value_key = format!("{field}.{COGNITIVE}");
                maps.entry(field)
                    .or_default()
                    .insert(COGNITIVE.to_owned(), of(&value_key, &value_key));
            }
            let [
                regression_passed,
                regression_total,
                regressions_new,
                regressions_open,
            ] = SCALAR_FIELDS.map(|f| of(f, f));
            let stages = if arm.group == ArmGroup::Rdm {
                Stage::ALL
                    .iter()
                    .map(|&s| {
                        let [cost, tokens] = ["cost_usd", "tokens"].map(|what| {
                            let k = stage_value_key(s, what);
                            of(&k, &k)
                        });
                        (
                            s.as_str().to_owned(),
                            StageCheckpoint {
                                cost_usd: cost,
                                tokens,
                            },
                        )
                    })
                    .collect()
            } else {
                BTreeMap::new()
            };
            let phases = PHASE_COUNTS.map(|k| of(k, k));
            let phases = match phases {
                [Some(total), Some(landed), Some(parked)] => Some(PhaseStats {
                    total,
                    landed,
                    parked,
                }),
                _ => None,
            };
            let mut take = |field: &str| maps.remove(field).unwrap_or_default();
            out.push(CheckpointReport {
                problem: problem.clone(),
                checkpoint: name,
                order,
                passed,
                metrics: take("metrics"),
                delta: take("delta"),
                application: take("application"),
                application_delta: take("application_delta"),
                tests: take(TESTS),
                regression_passed,
                regression_total,
                regressions_new,
                regressions_open,
                stages,
                phases,
            });
        }
    }
    out
}

/// One stage's (dollars, tokens) per checkpoint; dollars are `None` when the
/// run has no price at all.
type StageValue = (Option<f64>, f64);

/// Per stage, one unit's [`StageValue`] over its checkpoints with a
/// breakdown; `None` when it has none.
#[allow(clippy::cast_precision_loss)]
fn unit_stage_values(unit: &Unit) -> Option<BTreeMap<Stage, StageValue>> {
    let breakdowns = unit.breakdowns();
    if breakdowns.is_empty() {
        return None;
    }
    let n = breakdowns.len() as f64;
    Some(
        Stage::ALL
            .iter()
            .map(|&s| {
                let cost: Option<f64> = breakdowns.iter().map(|b| b.get(s).cost_usd).sum();
                let tokens: f64 = breakdowns.iter().map(|b| b.get(s).tokens.total()).sum();
                (s, (cost.map(|c| c / n), tokens / n))
            })
            .collect(),
    )
}

/// An rdm arm's [`ArmReport::stage_costs`]; `None` when no unit has a
/// checkpoint with a breakdown.
fn arm_stage_costs(arm: &ArmUnits) -> Option<BTreeMap<String, StageFigures>> {
    let units: Vec<_> = arm
        .units
        .iter()
        .filter_map(|u| Some((u.seed, unit_stage_values(u)?)))
        .collect();
    if units.is_empty() {
        return None;
    }
    Some(
        Stage::ALL
            .iter()
            .map(|&s| {
                let samples = |pick: &dyn Fn(&StageValue) -> Option<f64>| -> Vec<Sample> {
                    units
                        .iter()
                        .filter_map(|(seed, v)| {
                            Some(Sample {
                                seed: *seed,
                                value: pick(v.get(&s)?)?,
                            })
                        })
                        .collect()
                };
                let key = |what: &str| format!("stage/{}/{}/{what}", arm.name, s.as_str());
                (
                    s.as_str().to_owned(),
                    StageFigures {
                        cost_usd_per_checkpoint: stat(&key("cost_usd"), samples(&|v| v.0)),
                        tokens_per_checkpoint: stat(&key("tokens"), samples(&|v| Some(v.1))),
                    },
                )
            })
            .collect(),
    )
}

/// An rdm arm's [`ArmReport::stage_models`]; `None` when no unit has a
/// checkpoint with a breakdown. A unit in which a model did not run counts 0
/// for it.
#[allow(
    clippy::cast_precision_loss,
    reason = "a unit has far fewer than 2^53 checkpoints"
)]
fn arm_stage_models(arm: &ArmUnits) -> Option<Vec<StageModel>> {
    let units: Vec<_> = arm
        .units
        .iter()
        .map(|u| (u.seed, u.breakdowns()))
        .filter(|(_, breakdowns)| !breakdowns.is_empty())
        .collect();
    if units.is_empty() {
        return None;
    }
    // Whether each model has a price, which is the same everywhere in a run.
    let mut rows: BTreeMap<&(Stage, String), bool> = BTreeMap::new();
    for (key, usage) in units.iter().flat_map(|(_, b)| b).flat_map(|b| b.models()) {
        *rows.entry(key).or_default() |= usage.cost_usd.is_some();
    }
    Some(
        rows.into_iter()
            .map(|(key, priced)| {
                let (stage, model) = (key.0.as_str(), &key.1);
                let per_checkpoint = |what: &str, pick: &dyn Fn(&StageUsage) -> f64| {
                    let samples = units
                        .iter()
                        .map(|(seed, breakdowns)| Sample {
                            seed: *seed,
                            value: breakdowns
                                .iter()
                                .filter_map(|b| b.models().get(key))
                                .map(pick)
                                .sum::<f64>()
                                / breakdowns.len() as f64,
                        })
                        .collect();
                    stat(
                        &format!("stage-model/{}/{stage}/{model}/{what}", arm.name),
                        samples,
                    )
                };
                StageModel {
                    stage: stage.to_owned(),
                    model: model.clone(),
                    tokens_per_checkpoint: per_checkpoint("tokens", &|u| u.tokens.total()),
                    cost_usd_per_checkpoint: if priced {
                        per_checkpoint("cost_usd", &|u| u.cost_usd.unwrap_or(0.0))
                    } else {
                        None
                    },
                }
            })
            .collect(),
    )
}

/// `arm`'s [`ArmReport::cost_corrections`], by model.
fn cost_corrections(arm: &ArmUnits) -> Vec<CorrectedModel> {
    let mut out: BTreeMap<&str, CorrectedModel> = BTreeMap::new();
    for c in arm
        .units
        .iter()
        .flat_map(|u| &u.problems)
        .flat_map(|p| &p.checkpoints)
        .flat_map(|c| &c.cost_corrections)
    {
        let e = out.entry(&c.model).or_insert_with(|| CorrectedModel {
            model: c.model.clone(),
            checkpoints: 0,
            recorded_usd: 0.0,
            list_usd: 0.0,
        });
        e.checkpoints += 1;
        e.recorded_usd += c.recorded_usd;
        e.list_usd += c.list_usd;
    }
    out.into_values().collect()
}

/// `d` turned so a positive estimate is better: negated when `better` is
/// `lower`.
fn oriented(d: Delta, better: Option<&str>) -> Delta {
    if better != Some("lower") {
        return d;
    }
    // `+ 0.0` keeps a negated 0 from printing as -0.
    let neg = |x: f64| -x + 0.0;
    Delta {
        estimate: neg(d.estimate),
        ci_low: d.ci_high.map(neg),
        ci_high: d.ci_low.map(neg),
        ..d
    }
}

/// The price of `lift` bought at `extra` cost per checkpoint.
fn price(lift: Option<&Delta>, extra: Option<&Delta>) -> LiftPrice {
    let withheld = |status| LiftPrice {
        status,
        usd_per_unit: None,
    };
    let (Some(lift), Some(extra)) = (lift, extra) else {
        return withheld(PriceStatus::NoData);
    };
    let (Some(_), Some(hi)) = (lift.ci_low, lift.ci_high) else {
        return withheld(PriceStatus::NoInterval);
    };
    if !lift.excludes_zero {
        withheld(PriceStatus::IncludesZero)
    } else if hi < 0.0 {
        withheld(PriceStatus::Worse)
    } else if extra.estimate <= 0.0 {
        withheld(PriceStatus::NoExtraCost)
    } else {
        LiftPrice {
            status: PriceStatus::Priced,
            usd_per_unit: Some(extra.estimate / lift.estimate),
        }
    }
}

/// Every arm but `against` set against it on [`LIFT_MEASURES`].
fn cost_per_lift(reports: &[ArmReport], infos: &[MetricInfo], against: &str) -> CostPerLift {
    let base = reports.iter().find(|a| a.name == against);
    let base_stat = |key: &str| base.and_then(|b| summary_of(b, key));
    let arms = reports
        .iter()
        .filter(|a| a.name != against)
        .map(|a| {
            let extra = delta(
                &format!("lift/{}/{against}/{COST_PER_CHECKPOINT}", a.name),
                summary_of(a, COST_PER_CHECKPOINT),
                base_stat(COST_PER_CHECKPOINT),
            );
            let measures = LIFT_MEASURES
                .iter()
                .map(|&m| {
                    let info = infos.iter().find(|i| i.key == m);
                    let better = info.and_then(|i| i.better.clone());
                    let lift = delta(
                        &format!("lift/{}/{against}/{m}", a.name),
                        summary_of(a, m),
                        base_stat(m),
                    )
                    .map(|d| oriented(d, better.as_deref()));
                    let price = price(lift.as_ref(), extra.as_ref());
                    (
                        m.to_owned(),
                        LiftMeasure {
                            better,
                            scope: info.and_then(|i| i.scope.clone()),
                            lift,
                            price,
                        },
                    )
                })
                .collect();
            LiftArm {
                arm: a.name.clone(),
                group: a.group,
                extra_cost_per_checkpoint: extra,
                measures,
            }
        })
        .collect();
    CostPerLift {
        against: against.to_owned(),
        measures: LIFT_MEASURES.iter().map(|&m| m.to_owned()).collect(),
        arms,
    }
}

// --- Paired comparison -----------------------------------------------------

/// One unit's inputs to the paired comparison for one problem.
struct ProblemValues {
    /// Each of [`PAIRED_METRICS`]' slope against the checkpoint index.
    slopes: BTreeMap<&'static str, f64>,
    /// Tokens over the checkpoints with a token figure, every class summed;
    /// `None` with none.
    tokens: Option<f64>,
    /// Tokens per lane stage over the checkpoints with a breakdown (those
    /// that have a cost too); rdm arms with one only.
    stage_tokens: Option<BTreeMap<Stage, f64>>,
}

/// Checkpoint `c`'s value of paired metric `metric`.
fn paired_value(metric: &str, c: &outputs::CheckpointOutput) -> Option<f64> {
    match metric {
        "scb_erosion" => c.scb_check?.erosion,
        "scb_verbosity" => c.scb_check?.verbosity,
        _ => c.cognitive?.application.per_kloc(),
    }
}

/// Per problem, one unit's [`ProblemValues`]. A checkpoint's index is its
/// position in the problem's `(order, name)` list; one without a value is
/// skipped and the others keep their index.
fn problem_values(unit: &Unit, rdm: bool) -> BTreeMap<String, ProblemValues> {
    unit.problems
        .iter()
        .map(|p| {
            let slopes = PAIRED_METRICS
                .iter()
                .filter_map(|&m| {
                    #[allow(clippy::cast_precision_loss)]
                    let points: Vec<(f64, f64)> = p
                        .checkpoints
                        .iter()
                        .enumerate()
                        .filter_map(|(k, c)| Some((k as f64, paired_value(m, c)?)))
                        .collect();
                    Some((m, slopes::ols_slope(&points)?))
                })
                .collect();
            let totals: Vec<f64> = p
                .checkpoints
                .iter()
                .filter_map(|c| Some(c.inference?.tokens?.total()))
                .collect();
            let tokens = (!totals.is_empty()).then(|| totals.iter().sum());
            let breakdowns: Vec<_> = p
                .checkpoints
                .iter()
                .filter_map(|c| c.stages.as_ref())
                .collect();
            let stage_tokens = (rdm && !breakdowns.is_empty()).then(|| {
                Stage::ALL
                    .iter()
                    .map(|&s| (s, breakdowns.iter().map(|b| b.get(s).tokens.total()).sum()))
                    .collect()
            });
            (
                p.problem.clone(),
                ProblemValues {
                    slopes,
                    tokens,
                    stage_tokens,
                },
            )
        })
        .collect()
}

/// One arm's per-problem, per-seed series.
struct ArmSeries {
    /// Per paired metric.
    metrics: BTreeMap<&'static str, ProblemSeries>,
    tokens: ProblemSeries,
    /// `None` unless the arm records stages.
    stages: Option<StageSeries>,
}

fn arm_series(arm: &ArmUnits) -> ArmSeries {
    let mut metrics: BTreeMap<&'static str, ProblemSeries> = PAIRED_METRICS
        .iter()
        .map(|&m| (m, ProblemSeries::new()))
        .collect();
    let mut tokens = ProblemSeries::new();
    let mut stages: Option<StageSeries> = None;
    for unit in &arm.units {
        for (problem, v) in problem_values(unit, arm.group == ArmGroup::Rdm) {
            for (m, b) in v.slopes {
                metrics
                    .entry(m)
                    .or_default()
                    .entry(problem.clone())
                    .or_default()
                    .push(b);
            }
            if let Some(t) = v.tokens {
                tokens.entry(problem.clone()).or_default().push(t);
            }
            for (s, t) in v.stage_tokens.into_iter().flatten() {
                stages
                    .get_or_insert_with(StageSeries::new)
                    .entry(s.as_str().to_owned())
                    .or_default()
                    .entry(problem.clone())
                    .or_default()
                    .push(t);
            }
        }
    }
    ArmSeries {
        metrics,
        tokens,
        stages,
    }
}

/// The key [`ArmReport::variance`] gives an arm's tokens under.
pub const TOKENS_VARIANCE_KEY: &str = "tokens";

/// `arm`'s [`ArmReport::variance`]: each of [`PAIRED_METRICS`]' slope series
/// and its token series, alone.
fn arm_variances(arm: &ArmUnits) -> BTreeMap<String, ArmVariance> {
    let series = arm_series(arm);
    series
        .metrics
        .iter()
        .map(|(m, s)| ((*m).to_owned(), s))
        .chain(std::iter::once((
            TOKENS_VARIANCE_KEY.to_owned(),
            &series.tokens,
        )))
        .filter_map(|(k, s)| Some((k, slopes::arm_variance(s)?)))
        .collect()
}

/// `arm` set against the baseline arm `against`'s series `base`.
fn paired_arm(arm: &ArmUnits, s: &ArmSeries, base: &ArmSeries, against: &str) -> PairedArm {
    let empty = ProblemSeries::new();
    let series =
        |x: &'_ ArmSeries, m: &str| -> ProblemSeries { x.metrics.get(m).unwrap_or(&empty).clone() };
    let key = |what: &str, m: &str| format!("{what}/{}/{against}/{m}", arm.name);
    let mean_tokens = |x: &ArmSeries, p: &str| x.tokens.get(p).and_then(|xs| stats::mean(xs));
    let matched: BTreeSet<&String> = s
        .tokens
        .keys()
        .filter(|p| slopes::token_matched(mean_tokens(s, p), mean_tokens(base, p)))
        .collect();
    let keep = |x: ProblemSeries| -> ProblemSeries {
        x.into_iter().filter(|(p, _)| matched.contains(p)).collect()
    };
    let mut all = BTreeMap::new();
    let mut token_matched = BTreeMap::new();
    for m in PAIRED_METRICS {
        let (a, b) = (series(s, m), series(base, m));
        token_matched.insert(
            m.to_owned(),
            slopes::paired_by_problem(
                &key("paired-matched", m),
                &keep(a.clone()),
                &keep(b.clone()),
            ),
        );
        all.insert(
            m.to_owned(),
            slopes::paired_by_problem(&key("paired", m), &a, &b),
        );
    }
    let tokens = slopes::paired_by_problem(
        &format!("paired-tokens/{}/{against}", arm.name),
        &s.tokens,
        &base.tokens,
    );
    let slope_per_million_tokens = PAIRED_METRICS
        .iter()
        .map(|&m| {
            (
                m.to_owned(),
                slopes::per_million_tokens(all.get(m).and_then(Option::as_ref), tokens.as_ref()),
            )
        })
        .collect();
    PairedArm {
        arm: arm.name.clone(),
        group: arm.group,
        slopes: all,
        slopes_token_matched: token_matched,
        matched_problems: matched.len(),
        stage_tokens: slopes::stage_differences(
            &format!("paired-stage/{}/{against}", arm.name),
            s.stages.as_ref(),
            base.stages.as_ref(),
        ),
        tokens,
        slope_per_million_tokens,
    }
}

/// Every arm but `against` set against it as paired slopes.
fn paired_comparison(arms: &[ArmUnits], against: &str) -> PairedComparison {
    let series: Vec<(&ArmUnits, ArmSeries)> = arms.iter().map(|a| (a, arm_series(a))).collect();
    let empty = ArmSeries {
        metrics: BTreeMap::new(),
        tokens: ProblemSeries::new(),
        stages: None,
    };
    let base = series
        .iter()
        .find(|(a, _)| a.name == against)
        .map_or(&empty, |(_, s)| s);
    PairedComparison {
        against: against.to_owned(),
        token_match_tolerance: slopes::TOKEN_MATCH_TOLERANCE,
        metrics: PAIRED_METRICS.iter().map(|&m| m.to_owned()).collect(),
        bootstrap: Bootstrap {
            unit: "problem".to_owned(),
            method: "percentile (order statistics floor(0.025(B-1)), ceil(0.975(B-1)))".to_owned(),
            resamples: stats::RESAMPLES,
            level: stats::LEVEL,
            rng: "splitmix64".to_owned(),
            seed_key: SEED_KEY.to_owned(),
        },
        arms: series
            .iter()
            .filter(|(a, _)| a.name != against)
            .map(|(a, s)| paired_arm(a, s, base, against))
            .collect(),
    }
}

/// How each statistic's generator is seeded from its key.
const SEED_KEY: &str = "sha256(\"rdm-scbench-bootstrap\\0\" + key)[0..8] LE";

/// Reads the run record at `<run>/rdm-scbench-run.json`.
///
/// # Errors
///
/// When it cannot be read or parsed, naming it.
pub(super) fn read_record(run: &Path) -> Result<RecordView, String> {
    let path = run.join(RECORD_FILE);
    let text = std::fs::read_to_string(&path)
        .map_err(|e| format!("--run: cannot read the run record {}: {e}", path.display()))?;
    serde_json::from_str(&text)
        .map_err(|e| format!("--run: cannot parse the run record {}: {e}", path.display()))
}

/// Builds the report of the run at `run` from its record, pricing lift
/// against arm `lift_against` (`None`: [`DEFAULT_LIFT_AGAINST`] when the run
/// has it).
///
/// # Errors
///
/// When the record names no or an unknown pass policy, its model file exists
/// but does not parse, a unit's SCBench output cannot be read
/// ([`outputs::read_unit`]), or `lift_against` names no reported arm.
pub(super) fn build(
    run: &Path,
    record: &RecordView,
    lift_against: Option<&str>,
) -> Result<Report, String> {
    let m = &record.manifest;
    let policy_name = m.agent.pass_policy.clone().ok_or_else(|| {
        format!(
            "the run record {} has no manifest.agent.pass_policy",
            run.join(RECORD_FILE).display()
        )
    })?;
    let policy =
        PassPolicy::parse(&policy_name).map_err(|e| format!("manifest.agent.pass_policy: {e}"))?;
    let schema2 = record.schema.is_some_and(|s| s >= 2);
    let expected = m.problems.checkpoints.as_ref();
    let pricing = record.pricing()?;
    let mut arms: Vec<ArmUnits> = Vec::new();
    let mut skipped = Vec::new();
    for a in &record.arms {
        if !record.included(a) {
            skipped.push(Skipped {
                arm: a.name.clone(),
                seed: a.seed,
                reason: if let (true, Some(i)) = (schema2, &a.interrupted) {
                    format!(
                        "not finished: interrupted by {} during {}",
                        i.signal.as_deref().unwrap_or("a signal"),
                        i.step.as_deref().unwrap_or("an unknown step")
                    )
                } else if schema2 {
                    "not finished".to_owned()
                } else {
                    format!("no run directory {}", a.run_dir.display())
                },
            });
            continue;
        }
        let problems =
            outputs::read_unit(&a.run_dir, &m.problems.subset, policy, pricing.as_ref())?;
        let trapped = rescore::find_traps(&a.run_dir, &m.problems.subset)?;
        let dir = rescore::rescored_dir(&a.run_dir);
        let rescored = if !trapped.is_empty() && rescore::read_marker(&dir)?.is_some() {
            Some(outputs::read_unit(&dir, &m.problems.subset, policy, None)?)
        } else {
            None
        };
        let idx = arms
            .iter()
            .position(|x| x.name == a.name)
            .unwrap_or_else(|| {
                // A phase 1-4 record has no `group`; one with no `image`
                // ran the stock image.
                arms.push(ArmUnits {
                    name: a.name.clone(),
                    group: manifest::group_for(a.group, a.image.unwrap_or_default()),
                    image: a.image,
                    units: Vec::new(),
                });
                arms.len() - 1
            });
        arms[idx].units.push(Unit {
            seed: a.seed,
            problems,
            lane: a.lane.clone(),
            trapped,
            rescored,
        });
    }
    for arm in &mut arms {
        arm.units.sort_by_key(|u| u.seed);
    }

    let infos = metric_infos();
    let mut reports = Vec::new();
    for arm in &arms {
        let values: Vec<(Option<u64>, BTreeMap<String, f64>)> = arm
            .units
            .iter()
            .map(|u| (u.seed, unit_values(u, expected)))
            .collect();
        let summary = infos
            .iter()
            .map(|info| {
                let samples = values
                    .iter()
                    .filter_map(|(seed, v)| {
                        Some(Sample {
                            seed: *seed,
                            value: *v.get(&info.key)?,
                        })
                    })
                    .collect();
                (
                    info.key.clone(),
                    stat(&format!("arm/{}/{}", arm.name, info.key), samples),
                )
            })
            .collect();
        let lanes: Vec<&LaneView> = arm.units.iter().filter_map(|u| u.lane.as_ref()).collect();
        let lane_failure_reasons = (!lanes.is_empty()).then(|| {
            let mut reasons = BTreeMap::new();
            for c in lanes.iter().flat_map(|l| l.failures()) {
                let reason = c.reason.map_or("unknown", Reason::as_str);
                *reasons.entry(reason.to_owned()).or_insert(0) += 1;
            }
            reasons
        });
        reports.push(ArmReport {
            name: arm.name.clone(),
            group: arm.group,
            image: arm.image,
            seeds: arm.units.iter().map(|u| u.seed).collect(),
            summary,
            lane_failure_reasons,
            checkpoints: arm_checkpoints(arm, &m.problems.subset),
            stage_costs: if arm.group == ArmGroup::Rdm {
                arm_stage_costs(arm)
            } else {
                None
            },
            variance: Some(arm_variances(arm)),
            dependency_trap: Some(dependency_trap(arm, expected)),
            non_finite_left_out: Some(non_finite_left_out(arm)),
            usage_incomplete: Some(usage_incomplete(arm)),
            stage_models: if arm.group == ArmGroup::Rdm {
                arm_stage_models(arm)
            } else {
                None
            },
            cost_corrections: Some(cost_corrections(arm)),
        });
    }

    // The baseline arm both the lift and the paired comparison are against.
    let against = match lift_against {
        Some(against) if reports.iter().any(|a| a.name == against) => Some(against),
        Some(against) => {
            let names: Vec<&str> = reports.iter().map(|a| a.name.as_str()).collect();
            return Err(format!(
                "--lift-against: no finished arm {against} in this run (arms: {})",
                if names.is_empty() {
                    "none".to_owned()
                } else {
                    names.join(", ")
                }
            ));
        }
        None => reports
            .iter()
            .any(|a| a.name == DEFAULT_LIFT_AGAINST)
            .then_some(DEFAULT_LIFT_AGAINST),
    };
    let cost_per_lift = against.map(|b| cost_per_lift(&reports, &infos, b));
    let paired = against.map(|b| paired_comparison(&arms, b));

    let mut comparisons = Vec::new();
    for r in reports.iter().filter(|a| a.group == ArmGroup::Rdm) {
        for c in reports.iter().filter(|a| a.group == ArmGroup::Control) {
            let metrics = infos
                .iter()
                .map(|info| {
                    let key = format!("delta/{}/{}/{}", r.name, c.name, info.key);
                    let d = delta(
                        &key,
                        r.summary.get(&info.key).and_then(Option::as_ref),
                        c.summary.get(&info.key).and_then(Option::as_ref),
                    );
                    (info.key.clone(), d)
                })
                .collect();
            comparisons.push(Comparison {
                rdm: r.name.clone(),
                control: c.name.clone(),
                metrics,
            });
        }
    }

    Ok(Report {
        schema: REPORT_SCHEMA,
        run: run.to_path_buf(),
        pins: Pins {
            rdm_sha: record.rdm.sha.clone(),
            scbench_sha: m.scbench.sha.clone(),
            problems_sha: m.problems.sha.clone(),
            model: m.agent.model.clone(),
            claude_code_version: m.agent.claude_code_version.clone(),
            environment: record.environment_pin(),
            lane_models: record.lane_models_pin(),
            session_effort: m.rdm.as_ref().and_then(|r| r.session_effort.clone()),
            auto_compact_window: m.agent.auto_compact_window.map(|w| w.to_string()),
        },
        problems: m.problems.subset.clone(),
        problems_filter: record.problems_filter.clone(),
        pass_policy: policy_name,
        bootstrap: Bootstrap {
            unit: "seed".to_owned(),
            method: "percentile".to_owned(),
            resamples: stats::RESAMPLES,
            level: stats::LEVEL,
            rng: "splitmix64".to_owned(),
            seed_key: SEED_KEY.to_owned(),
        },
        metrics: infos,
        arms: reports,
        comparisons,
        cost_per_lift,
        paired,
        skipped_runs: skipped,
        baseline: None,
    })
}

// --- Markdown --------------------------------------------------------------

/// `x` with at most three decimals, trailing zeros dropped.
fn num(x: f64) -> String {
    let s = format!("{x:.3}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" {
        "0".to_owned()
    } else {
        s.to_owned()
    }
}

fn signed(x: f64) -> String {
    let s = num(x);
    if x > 0.0 && s != "0" {
        format!("+{s}")
    } else {
        s
    }
}

/// `mean [lo, hi]`, or `mean` without an interval, or `—`.
pub(super) fn cell(s: Option<&Stat>) -> String {
    match s {
        None => "—".to_owned(),
        Some(s) => match (s.ci_low, s.ci_high) {
            (Some(lo), Some(hi)) => format!("{} [{}, {}]", num(s.mean), num(lo), num(hi)),
            _ => num(s.mean),
        },
    }
}

/// `Δ [lo, hi]`, starred when the interval excludes 0, or `—`.
pub(super) fn delta_cell(d: Option<&Delta>) -> String {
    match d {
        None => "—".to_owned(),
        Some(d) => {
            let ci = match (d.ci_low, d.ci_high) {
                (Some(lo), Some(hi)) => format!(" [{}, {}]", signed(lo), signed(hi)),
                _ => String::new(),
            };
            let star = if d.excludes_zero { " *" } else { "" };
            format!("{}{ci}{star}", signed(d.estimate))
        }
    }
}

fn summary_of<'a>(arm: &'a ArmReport, key: &str) -> Option<&'a Stat> {
    arm.summary.get(key).and_then(Option::as_ref)
}

pub(super) fn table(out: &mut String, header: &[String], rows: &[Vec<String>]) {
    let line = |cells: &[String]| format!("| {} |\n", cells.join(" | "));
    out.push_str(&line(header));
    out.push_str(&line(&vec!["---".to_owned(); header.len()]));
    for row in rows {
        out.push_str(&line(row));
    }
    out.push('\n');
}

fn strings(xs: &[&str]) -> Vec<String> {
    xs.iter().map(|&x| x.to_owned()).collect()
}

/// A withheld or given price, in words.
fn price_cell(p: &LiftPrice, against: &str) -> String {
    match (p.status, p.usd_per_unit) {
        (PriceStatus::Priced, Some(usd)) => format!("${} per unit", num(usd)),
        (PriceStatus::Priced | PriceStatus::NoData, _) => "no data, not priced".to_owned(),
        (PriceStatus::NoInterval, _) => "fewer than 2 seeds, not priced".to_owned(),
        (PriceStatus::IncludesZero, _) => "interval includes 0, not priced".to_owned(),
        (PriceStatus::Worse, _) => format!("worse than {against}, not priced"),
        (PriceStatus::NoExtraCost, _) => "lift at no extra cost".to_owned(),
    }
}

/// The `## Cost per lift` section: one table per measure.
fn render_cost_per_lift(out: &mut String, report: &Report) {
    let Some(c) = &report.cost_per_lift else {
        out.push_str("## Cost per lift\n\n");
        out.push_str(&format!(
            "This run has no `{DEFAULT_LIFT_AGAINST}` arm to price lift against; pass \
             `--lift-against ARM` to name another.\n\n"
        ));
        return;
    };
    out.push_str(&format!("## Cost per lift against {}\n\n", c.against));
    if c.arms.is_empty() {
        out.push_str("No other arm in this run.\n\n");
        return;
    }
    for m in &c.measures {
        let label = report
            .metrics
            .iter()
            .find(|i| &i.key == m)
            .map_or_else(|| m.clone(), MetricInfo::label);
        out.push_str(&format!("### {label}\n\n"));
        let rows: Vec<Vec<String>> = c
            .arms
            .iter()
            .map(|a| {
                let lm = a.measures.get(m);
                let lift = lm.and_then(|l| l.lift.as_ref());
                vec![
                    a.arm.clone(),
                    lift.map_or_else(|| "—".to_owned(), |d| format!("{}/{}", d.n_a, d.n_b)),
                    delta_cell(lift),
                    delta_cell(a.extra_cost_per_checkpoint.as_ref()),
                    lm.map_or_else(
                        || "no data, not priced".to_owned(),
                        |l| price_cell(&l.price, &c.against),
                    ),
                ]
            })
            .collect();
        table(
            out,
            &strings(&[
                "arm",
                "n (arm/baseline)",
                "lift [CI]",
                "extra cost / checkpoint (USD) [CI]",
                "cost per unit of lift",
            ]),
            &rows,
        );
    }
    out.push_str(&format!(
        "Lift is the arm minus {} on each measure's final per-problem value, turned so \
         positive is better; pass rate is in units of 1.0 (100 points). Cost per unit is USD \
         per checkpoint per unit of lift, priced only where the lift's interval excludes 0; \
         the ratio itself has no interval.\n\n",
        c.against
    ));
}

/// `x` as [`num`] gives it, but below 1 to four significant digits (at
/// most twelve decimals): slope and variance figures are often far below
/// 0.001.
fn fine_num(x: f64) -> String {
    if x == 0.0 || !x.is_finite() || x.abs() >= 1.0 {
        return num(x);
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let decimals = (3.0 - x.abs().log10().floor()).clamp(3.0, 12.0) as usize;
    let s = format!("{x:.decimals$}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" {
        "0".to_owned()
    } else {
        s.to_owned()
    }
}

/// [`fine_num`] with a `+` on a positive figure.
fn fine(x: f64) -> String {
    let s = fine_num(x);
    if x > 0.0 && s != "0" {
        format!("+{s}")
    } else {
        s
    }
}

/// [`fine_num`] of `x`, or `—`.
fn fine_unsigned(x: Option<f64>) -> String {
    x.map_or_else(|| "—".to_owned(), fine_num)
}

/// `Δ [lo, hi]` of a paired difference, starred when the interval excludes
/// 0, or `—`.
fn paired_cell(d: Option<&PairedDelta>) -> String {
    let Some(d) = d else {
        return "—".to_owned();
    };
    let ci = match (d.ci_low, d.ci_high) {
        (Some(lo), Some(hi)) => format!(" [{}, {}]", fine(lo), fine(hi)),
        _ => String::new(),
    };
    let star = if d.excludes_zero { " *" } else { "" };
    format!("{}{ci}{star}", fine(d.estimate))
}

/// A withheld or given slope per million tokens, in words.
fn per_million_cell(p: &PerMillionTokens) -> String {
    match (p.status, p.value) {
        (PerTokenStatus::Priced, Some(v)) => format!("{} per million tokens", fine(v)),
        (PerTokenStatus::Priced | PerTokenStatus::NoData, _) => "no data".to_owned(),
        (PerTokenStatus::NoInterval, _) => "fewer than 2 problems with tokens".to_owned(),
        (PerTokenStatus::TokensIncludeZero, _) => "token interval includes 0".to_owned(),
        (PerTokenStatus::FewerTokens, _) => "spends fewer tokens".to_owned(),
    }
}

/// A lane stage's step of the lane (plan, implement, review, rework).
fn lane_step(stage: &str) -> &'static str {
    match stage {
        "planning" | "plan_review" => "plan",
        "implementation" | "verification" => "implement",
        "code_review" => "review",
        "triage" => "rework",
        _ => "—",
    }
}

/// The `## Paired comparison` section: solve rates and tokens per arm,
/// then each arm's paired slope and token differences.
fn render_paired(out: &mut String, report: &Report) {
    let Some(c) = &report.paired else {
        out.push_str("## Paired comparison\n\n");
        out.push_str(&format!(
            "This run has no `{DEFAULT_LIFT_AGAINST}` arm to pair against; pass \
             `--lift-against ARM` to name another.\n\n"
        ));
        return;
    };
    out.push_str(&format!("## Paired comparison against {}\n\n", c.against));
    out.push_str("### Solve rates and tokens\n\n");
    let rows: Vec<Vec<String>> = report
        .arms
        .iter()
        .map(|a| {
            vec![
                a.name.clone(),
                a.seeds.len().to_string(),
                cell(summary_of(a, STRICT_SOLVE_RATE)),
                cell(summary_of(a, LAST_CHECKPOINT_SOLVE_RATE)),
                cell(summary_of(a, "tokens_total")),
            ]
        })
        .collect();
    table(
        out,
        &strings(&[
            "arm",
            "seeds",
            "strict solve rate [CI]",
            "last-checkpoint solve rate [CI]",
            "tokens [CI]",
        ]),
        &rows,
    );
    out.push_str(
        "A checkpoint is strictly solved when every executed test of every group passed, \
         `Regression` and `Error` included, whatever the pass policy; an unreached \
         checkpoint counts unsolved. The last-checkpoint rate is the share of problems whose \
         final checkpoint was reached and strictly solved. Intervals here are over seeds.\n\n",
    );
    if c.arms.is_empty() {
        out.push_str("No other arm in this run.\n\n");
        return;
    }
    out.push_str("### Per-checkpoint slopes\n\n");
    let mut rows = Vec::new();
    for a in &c.arms {
        for m in &c.metrics {
            let all = a.slopes.get(m).and_then(Option::as_ref);
            let matched = a.slopes_token_matched.get(m).and_then(Option::as_ref);
            rows.push(vec![
                a.arm.clone(),
                m.clone(),
                all.map_or_else(|| "0".to_owned(), |d| d.problems.to_string()),
                paired_cell(all),
                paired_cell(matched),
                format!(
                    "{}/{}",
                    matched.map_or(0, |d| d.problems),
                    all.map_or(0, |d| d.problems)
                ),
                fine_unsigned(all.and_then(|d| d.per_problem_variance)),
                fine_unsigned(all.and_then(|d| d.mdd)),
                a.slope_per_million_tokens
                    .get(m)
                    .map_or_else(|| "no data".to_owned(), per_million_cell),
            ]);
        }
    }
    table(
        out,
        &strings(&[
            "arm",
            "metric",
            "problems",
            "slope difference [CI]",
            "token-matched (±20%) difference [CI]",
            "matched / paired problems",
            "per-problem variance",
            "MDD",
            "per million additional tokens",
        ]),
        &rows,
    );
    out.push_str(&format!(
        "A slope is the least-squares change per checkpoint of a metric over one problem and \
         seed (SCBench's erosion and verbosity score the whole snapshot, tests included; \
         Cognitive Complexity per kLOC scores application code). Each difference is the arm \
         minus {}, so a positive one means the arm degrades faster. It is paired by problem: \
         per problem, the arm's mean slope over its seeds minus the baseline's, then the mean \
         over problems, with a 95% bootstrap interval over problems. Token-matched keeps only \
         the problems where the arm's mean token spend is within {}% of the baseline's. MDD is \
         the difference this many problems detect at 80% power; `scbench power` sizes a \
         sweep from the JSON's `between_problem_variance` and `seed_variance`. `*`: the \
         interval excludes 0.\n\n",
        c.against,
        num(c.token_match_tolerance * 100.0)
    ));
    out.push_str("### Tokens\n\n");
    let rows: Vec<Vec<String>> = c
        .arms
        .iter()
        .map(|a| {
            vec![
                a.arm.clone(),
                a.tokens
                    .as_ref()
                    .map_or_else(|| "0".to_owned(), |d| d.problems.to_string()),
                paired_cell(a.tokens.as_ref()),
            ]
        })
        .collect();
    table(
        out,
        &strings(&["arm", "problems", "paired token difference [CI]"]),
        &rows,
    );
    out.push_str(
        "A problem's tokens are every class (input, output, cache read, cache write) summed \
         over its checkpoints with an inference record; cache reads usually dominate.\n\n",
    );
    for a in &c.arms {
        let Some(stages) = &a.stage_tokens else {
            continue;
        };
        out.push_str(&format!("#### {} by lane stage\n\n", a.arm));
        let rows: Vec<Vec<String>> = Stage::ALL
            .iter()
            .map(|s| {
                let d = stages.get(s.as_str()).and_then(Option::as_ref);
                vec![
                    s.as_str().to_owned(),
                    lane_step(s.as_str()).to_owned(),
                    d.map_or_else(|| "0".to_owned(), |d| d.problems.to_string()),
                    paired_cell(d),
                ]
            })
            .collect();
        table(
            out,
            &strings(&[
                "stage",
                "lane step",
                "problems",
                "paired token difference [CI]",
            ]),
            &rows,
        );
    }
    if c.arms.iter().any(|a| a.stage_tokens.is_none()) {
        out.push_str(&format!(
            "Per-stage tokens pair two arms that both record lane stages (rdm arms); {} or the \
             arm records none, so an arm without a stage table has none.\n\n",
            c.against
        ));
    }
}

/// `mean / variance` of one problem's values, or `—`.
fn mean_variance_cell(v: Option<&ArmVariance>, problem: &str) -> String {
    v.and_then(|v| v.per_problem.iter().find(|p| p.problem == problem))
        .map_or_else(
            || "—".to_owned(),
            |p| format!("{} / {}", fine_num(p.mean), fine_unsigned(p.variance)),
        )
}

/// The `## Per-arm variance` section: per arm, each slope's and its tokens'
/// spread over problems and seeds, then per problem. Absent from a report
/// saved before schema 5.
fn render_arm_variance(out: &mut String, report: &Report) {
    let arms: Vec<(&ArmReport, &BTreeMap<String, ArmVariance>)> = report
        .arms
        .iter()
        .filter_map(|a| Some((a, a.variance.as_ref()?)))
        .collect();
    if arms.is_empty() {
        return;
    }
    out.push_str(
        "## Per-arm variance

",
    );
    out.push_str(
        "Each arm alone, unpaired. Per problem and seed, the same per-checkpoint slopes as the \
         paired comparison, and the problem's tokens. S²_A is the variance of the per-problem \
         means, Ŵ_A the pooled seed variance within a problem, and V̂_A = max(0, S²_A − \
         Ŵ_A/m̄) the variance of the problems' true levels (S²_A when Ŵ_A is unknown).\n\n",
    );
    let keys: Vec<&str> = PAIRED_METRICS
        .iter()
        .copied()
        .chain(std::iter::once(TOKENS_VARIANCE_KEY))
        .collect();
    for (a, variance) in arms {
        out.push_str(&format!("### {}\n\n", a.name));
        let rows: Vec<Vec<String>> = keys
            .iter()
            .filter_map(|k| {
                let v = variance.get(*k)?;
                Some(vec![
                    (*k).to_owned(),
                    v.problems.to_string(),
                    fine_num(v.mean_seeds),
                    fine_num(v.mean),
                    fine_unsigned(v.between_problem_variance),
                    fine_unsigned(v.seed_variance),
                    fine_unsigned(v.level_variance),
                ])
            })
            .collect();
        if rows.is_empty() {
            out.push_str("No slope or token values.\n\n");
            continue;
        }
        table(
            out,
            &strings(&[
                "metric",
                "problems",
                "mean seeds",
                "mean",
                "S²_A",
                "Ŵ_A",
                "V̂_A",
            ]),
            &rows,
        );
        out.push_str(
            "To project a future paired comparison of two arms like this one, the seed \
             variance of a one-seed paired difference is about 2·Ŵ_A (two independent arms \
             with this seed variance), and the between-problem variance of the difference lies \
             somewhere in [0, V̂_A]: V̂_A is the pessimistic proxy, 0 the optimistic bound \
             (`scbench power --seed-variance` and `--variance`).\n\n",
        );
        let problems: BTreeSet<&str> = variance
            .values()
            .flat_map(|v| v.per_problem.iter().map(|p| p.problem.as_str()))
            .collect();
        let erosion = variance.get("scb_erosion");
        let verbosity = variance.get("scb_verbosity");
        let tokens = variance.get(TOKENS_VARIANCE_KEY);
        let rows: Vec<Vec<String>> = problems
            .iter()
            .map(|p| {
                let seeds = variance
                    .values()
                    .filter_map(|v| v.per_problem.iter().find(|x| x.problem == *p))
                    .map(|x| x.values.len())
                    .max()
                    .unwrap_or(0);
                vec![
                    (*p).to_owned(),
                    seeds.to_string(),
                    mean_variance_cell(erosion, p),
                    mean_variance_cell(verbosity, p),
                    mean_variance_cell(tokens, p),
                ]
            })
            .collect();
        table(
            out,
            &strings(&[
                "problem",
                "seeds",
                "erosion slope mean / variance",
                "verbosity slope mean / variance",
                "tokens mean / variance",
            ]),
            &rows,
        );
    }
}

/// The `## Corrected cost` section: per arm, the models whose recorded cost
/// was not at list price. Left out when there is none.
fn render_cost_corrections(out: &mut String, report: &Report) {
    let rows: Vec<Vec<String>> = report
        .arms
        .iter()
        .flat_map(|a| {
            a.cost_corrections.iter().flatten().map(|c| {
                vec![
                    a.name.clone(),
                    c.model.clone(),
                    c.checkpoints.to_string(),
                    num(c.recorded_usd),
                    num(c.list_usd),
                ]
            })
        })
        .collect();
    if rows.is_empty() {
        return;
    }
    out.push_str("## Corrected cost\n\n");
    table(
        out,
        &strings(&[
            "arm",
            "model",
            "checkpoints",
            "recorded (USD)",
            "at list price (USD)",
        ]),
        &rows,
    );
    out.push_str(
        "Claude Code did not count these models at the list price the run recorded. Every cost \
         in this report uses the list price for them. The sums are over all seeds. If the list \
         price is the wrong one, see `bench/scbench/README.md` § \"Cost figures under a \
         subscription\".\n\n",
    );
}

/// The `## Phases per checkpoint` section: for each arm with phase counts, how
/// many phases each of its checkpoints had and how many were landed and
/// parked. Left out when no arm has any.
fn render_phases(out: &mut String, report: &Report) {
    let rows: Vec<Vec<String>> = report
        .arms
        .iter()
        .filter(|a| a.checkpoints.iter().any(|c| c.phases.is_some()))
        .flat_map(|a| {
            a.checkpoints.iter().map(|c| {
                let n = c.phases.as_ref();
                vec![
                    a.name.clone(),
                    c.problem.clone(),
                    c.checkpoint.clone(),
                    cell(n.map(|n| &n.total)),
                    cell(n.map(|n| &n.landed)),
                    cell(n.map(|n| &n.parked)),
                ]
            })
        })
        .collect();
    if rows.is_empty() {
        return;
    }
    out.push_str("## Phases per checkpoint\n\n");
    table(
        out,
        &strings(&["arm", "problem", "checkpoint", "phases", "landed", "parked"]),
        &rows,
    );
}

/// The `## Cost by lane stage` section: per rdm arm, a table of the stages
/// and one of the models that ran in each.
fn render_stage_costs(out: &mut String, report: &Report) {
    let arms: Vec<(&ArmReport, &BTreeMap<String, StageFigures>)> = report
        .arms
        .iter()
        .filter_map(|a| Some((a, a.stage_costs.as_ref()?)))
        .collect();
    if arms.is_empty() {
        return;
    }
    out.push_str("## Cost by lane stage\n\n");
    let priced = arms
        .iter()
        .flat_map(|(_, s)| s.values())
        .any(|f| f.cost_usd_per_checkpoint.is_some());
    if !priced {
        out.push_str(
            "No model file is recorded for this run (or it is missing), so stage dollars are \
             not computed; tokens are still split.\n\n",
        );
    }
    for (a, stages) in arms {
        out.push_str(&format!("### {}\n\n", a.name));
        let recorded = summary_of(a, COST_PER_CHECKPOINT).map(|s| s.mean);
        let rows: Vec<Vec<String>> = Stage::ALL
            .iter()
            .map(|s| {
                let f = stages.get(s.as_str());
                let cost = f.and_then(|f| f.cost_usd_per_checkpoint.as_ref());
                let share = match (cost, recorded) {
                    (Some(c), Some(r)) if r != 0.0 => format!("{}%", num(c.mean / r * 100.0)),
                    _ => "—".to_owned(),
                };
                vec![
                    s.as_str().to_owned(),
                    cell(cost),
                    cell(f.and_then(|f| f.tokens_per_checkpoint.as_ref())),
                    share,
                ]
            })
            .collect();
        table(
            out,
            &strings(&[
                "stage",
                "cost / checkpoint (USD) [CI]",
                "tokens / checkpoint [CI]",
                "share of recorded cost",
            ]),
            &rows,
        );
        let rows: Vec<Vec<String>> = a
            .stage_models
            .iter()
            .flatten()
            .map(|m| {
                vec![
                    m.stage.clone(),
                    m.model.clone(),
                    cell(m.tokens_per_checkpoint.as_ref()),
                    m.cost_usd_per_checkpoint
                        .as_ref()
                        .map_or_else(|| "unpriced".to_owned(), |s| cell(Some(s))),
                ]
            })
            .collect();
        if !rows.is_empty() {
            table(
                out,
                &strings(&[
                    "stage",
                    "model",
                    "tokens / checkpoint [CI]",
                    "cost / checkpoint (USD) [CI]",
                ]),
                &rows,
            );
        }
    }
    out.push_str(
        "Stages come from the checkpoints' Claude traces (see `bench/scbench/README.md`); \
         `unattributed` is the recorded total less every named stage. The cost of a model that \
         reads `unpriced` is in `unattributed`, not in its stage.\n\n",
    );
}

/// The `## Dependency trap` section: per arm, its trapped checkpoints, its
/// re-score status and the official headline figures beside the re-scored
/// sensitivity ones; then each trapped unit's counts.
fn render_dependency_trap(out: &mut String, report: &Report) {
    out.push_str("## Dependency trap (sensitivity, not the official score)\n\n");
    let traps: Vec<(&ArmReport, &DependencyTrap)> = report
        .arms
        .iter()
        .filter_map(|a| Some((a, a.dependency_trap.as_ref()?)))
        .collect();
    if traps.is_empty() {
        out.push_str("Not reported for this run.\n\n");
        return;
    }
    if traps.iter().all(|(_, t)| t.trapped == 0) {
        out.push_str("No checkpoint hit the dependency trap; nothing to re-score.\n\n");
        return;
    }
    out.push_str(
        "A checkpoint hits the dependency trap when its snapshot has a `pyproject.toml` \
         declaring no project dependencies beside a `requirements.txt` naming at least one: \
         SCBench launches the program with `uv run`, which then builds the environment from \
         `pyproject.toml` and never installs `requirements.txt`. The re-score runs the same \
         `slop-code eval` on a copy with that `pyproject.toml` removed from the trapped \
         snapshots only. Re-scored figures are a sensitivity check; the official figures are \
         SCBench's scores as run and remain the result.\n\n",
    );
    let mut header = strings(&["arm", "trapped checkpoints", "re-score"]);
    let labels = [
        (PASS_RATE, "pass rate"),
        (STRICT_SOLVE_RATE, "strict solve rate"),
        (LAST_CHECKPOINT_SOLVE_RATE, "last-checkpoint solve rate"),
    ];
    for (_, label) in labels {
        header.push(format!("{label} (official)"));
        header.push(format!("{label} (re-scored)"));
    }
    let rows: Vec<Vec<String>> = traps
        .iter()
        .map(|(a, t)| {
            let status = match t.rescore {
                RescoreStatus::NotNeeded => "not needed",
                RescoreStatus::Complete => "done",
                RescoreStatus::NotRun => "not run",
            };
            let mut row = vec![a.name.clone(), t.trapped.to_string(), status.to_owned()];
            for (key, _) in labels {
                row.push(cell(summary_of(a, key)));
                row.push(match &t.sensitivity {
                    Some(s) => cell(s.get(key).and_then(Option::as_ref)),
                    None => "not run".to_owned(),
                });
            }
            row
        })
        .collect();
    table(out, &header, &rows);
    for (a, t) in &traps {
        for u in &t.units {
            let seed = u.seed.map_or_else(|| "-".to_owned(), |n| n.to_string());
            let rescored = match (u.rescored_passed, u.rescored_strict_solved) {
                (Some(p), Some(s)) => format!(
                    "re-scored passed {p}/{n}, strict solved {s}/{n}",
                    n = u.checkpoints
                ),
                _ => "re-score not run".to_owned(),
            };
            out.push_str(&format!(
                "- {} seed {seed}: {} trapped ({}); official passed {}/{n}, strict solved {}/{n}; \
                 {rescored}\n",
                a.name,
                u.trapped.len(),
                u.trapped.join(", "),
                u.passed,
                u.strict_solved,
                n = u.checkpoints
            ));
        }
    }
    if traps
        .iter()
        .any(|(_, t)| t.rescore == RescoreStatus::NotRun)
    {
        out.push_str(&format!(
            "\nThe re-score was not run for some trapped checkpoints: `rdm-measure scbench \
             rescore --run {}` runs it (no model calls).\n",
            report.run.display()
        ));
    }
    out.push('\n');
}

/// The `## Non-finite values left out` section: per arm and metric, how
/// many checkpoint values no figure includes.
fn render_left_out(out: &mut String, report: &Report) {
    out.push_str("## Non-finite values left out\n\n");
    let rows: Vec<Vec<String>> = report
        .arms
        .iter()
        .flat_map(|a| {
            a.non_finite_left_out
                .iter()
                .flatten()
                .map(|(metric, n)| vec![a.name.clone(), metric.clone(), n.to_string()])
        })
        .collect();
    if rows.is_empty() {
        out.push_str("SCBench recorded no non-finite value in a field this report uses.\n\n");
        return;
    }
    table(
        out,
        &strings(&["arm", "metric", "checkpoint values left out"]),
        &rows,
    );
    out.push_str(
        "SCBench recorded `Infinity`, `-Infinity` or `NaN` for these values, or for something \
         they are computed from. They are in no rate, mean, slope or interval of this report. \
         `stages` counts the checkpoints left out of the figures by lane stage because their \
         recorded cost or tokens are non-finite.\n\n",
    );
}

/// The `## Incomplete usage` section: every checkpoint whose agent session
/// was cut off before reporting its result.
fn render_incomplete_usage(out: &mut String, report: &Report) {
    out.push_str("## Incomplete usage\n\n");
    let rows: Vec<Vec<String>> = report
        .arms
        .iter()
        .flat_map(|a| {
            a.usage_incomplete.iter().flatten().map(|c| {
                vec![
                    a.name.clone(),
                    c.seed.map_or_else(|| "-".to_owned(), |n| n.to_string()),
                    format!("{}/{}", c.problem, c.checkpoint),
                ]
            })
        })
        .collect();
    if rows.is_empty() {
        out.push_str("No agent session was cut off before reporting its result.\n\n");
        return;
    }
    table(out, &strings(&["arm", "seed", "checkpoint"]), &rows);
    out.push_str(
        "In each of these checkpoints an agent session was cut off before reporting its result, \
         as SlopCodeBench's session timeout does. The recorded cost, tokens and steps of the \
         checkpoint are incomplete, and the figures of this report include them as recorded.\n\n",
    );
}

/// Renders `report` as markdown.
pub fn render_markdown(report: &Report) -> String {
    let mut out = String::new();
    out.push_str("# SlopCodeBench report\n\n");
    out.push_str(&format!("Run: `{}`\n\n", report.run.display()));
    for (name, value) in report.pins.named() {
        out.push_str(&format!("- {name}: `{}`\n", value.unwrap_or("unknown")));
    }
    if !report.problems.is_empty() {
        out.push_str(&format!(
            "- problems: `{}`{}\n",
            report.problems.join(", "),
            if report.problems_filter.is_some() {
                " (--problems)"
            } else {
                ""
            }
        ));
    }
    out.push_str(&format!("- pass_policy: `{}`\n\n", report.pass_policy));

    out.push_str("## Summary\n\n");
    let rows: Vec<Vec<String>> = report
        .arms
        .iter()
        .map(|a| {
            let mut row = vec![
                a.name.clone(),
                a.group.as_str().to_owned(),
                a.seeds.len().to_string(),
            ];
            for key in [
                PASS_RATE,
                REGRESSION_PASS_RATE,
                "cost_usd",
                COST_PER_CHECKPOINT,
                "tokens_total",
                "wall_clock_seconds",
                LANE_FAILURES,
            ] {
                row.push(cell(summary_of(a, key)));
            }
            row.push(
                a.dependency_trap
                    .as_ref()
                    .map_or_else(|| "—".to_owned(), |t| t.trapped.to_string()),
            );
            row
        })
        .collect();
    table(
        &mut out,
        &strings(&[
            "arm",
            "group",
            "n",
            "pass rate",
            "regression pass rate",
            "cost (USD)",
            "cost / checkpoint (USD)",
            "tokens",
            "wall-clock (s)",
            "lane failures",
            "dependency traps",
        ]),
        &rows,
    );
    render_dependency_trap(&mut out, report);
    render_left_out(&mut out, report);
    render_incomplete_usage(&mut out, report);

    let has_split = report.arms.iter().any(|a| {
        EROSION
            .iter()
            .any(|e| summary_of(a, &format!("app_{e}_final")).is_some())
    });
    let arm_table = |out: &mut String, columns: &[(String, String)]| {
        let mut header = strings(&["arm"]);
        header.extend(columns.iter().map(|(label, _)| label.clone()));
        let rows: Vec<Vec<String>> = report
            .arms
            .iter()
            .map(|a| {
                std::iter::once(a.name.clone())
                    .chain(columns.iter().map(|(_, k)| cell(summary_of(a, k))))
                    .collect()
            })
            .collect();
        table(out, &header, &rows);
    };
    let erosion_columns = |prefix: &str| -> Vec<(String, String)> {
        ["final", "change"]
            .into_iter()
            .flat_map(|suffix| {
                EROSION
                    .iter()
                    .map(move |e| (format!("{e}_{suffix}"), format!("{prefix}{e}_{suffix}")))
            })
            .collect()
    };
    let no_split = "No per-file quality data (quality_analysis/files.jsonl, symbols.jsonl) \
                    in this run.\n\n";

    out.push_str("## Application code\n\n");
    let has_cognitive = report
        .arms
        .iter()
        .any(|a| summary_of(a, &format!("app_{COGNITIVE}_final")).is_some());
    if has_split || has_cognitive {
        let mut columns = erosion_columns("app_");
        for suffix in ["final", "change"] {
            columns.push((
                format!("{COGNITIVE}_{suffix}"),
                format!("app_{COGNITIVE}_{suffix}"),
            ));
        }
        arm_table(&mut out, &columns);
    } else {
        out.push_str(no_split);
    }

    out.push_str("## Tests\n\n");
    if has_split {
        let columns: Vec<(String, String)> = [
            ("test lines", "sloc"),
            ("test files", "file_count"),
            ("test-to-code ratio", "code_ratio"),
            ("lint_errors", "lint_errors"),
            ("cc_max", "cc_max"),
            ("cc_high_count", "cc_high_count"),
            ("max_nesting_depth", "max_nesting_depth"),
            ("mi_mean", "mi_mean"),
        ]
        .into_iter()
        .map(|(label, m)| (label.to_owned(), format!("tests_{m}_final")))
        .collect();
        arm_table(&mut out, &columns);
    } else {
        out.push_str(no_split);
    }

    out.push_str("## Regression tests\n\n");
    arm_table(
        &mut out,
        &[
            ("regression pass rate", REGRESSION_PASS_RATE),
            ("regressions", REGRESSIONS),
            ("persisting regressions", REGRESSIONS_PERSISTING),
        ]
        .map(|(label, k)| (label.to_owned(), k.to_owned())),
    );
    out.push_str(
        "A hidden regression test that fails after passing counts once, when it first \
         fails; it persists while it keeps failing and counts again only if it fails after \
         passing again.\n\n",
    );

    out.push_str("## SCBench snapshot (includes tests)\n\n");
    arm_table(&mut out, &erosion_columns(""));

    let mut problems: Vec<&str> = Vec::new();
    for c in report.arms.iter().flat_map(|a| &a.checkpoints) {
        if !problems.contains(&c.problem.as_str()) {
            problems.push(&c.problem);
        }
    }
    for problem in problems {
        out.push_str(&format!("## {problem} per checkpoint\n\n"));
        let mut header = strings(&[
            "arm",
            "checkpoint",
            "pass",
            "regression passed/total",
            "new regressions",
        ]);
        header.extend(EROSION.iter().map(|e| format!("app {e} (Δ)")));
        header.push("app cognitive / kLOC (Δ)".to_owned());
        header.push("test sloc".to_owned());
        let mut rows = Vec::new();
        for a in &report.arms {
            for c in a.checkpoints.iter().filter(|c| c.problem == problem) {
                let regression = match (&c.regression_passed, &c.regression_total) {
                    (Some(p), Some(t)) => format!("{}/{}", num(p.mean), num(t.mean)),
                    _ => "—".to_owned(),
                };
                let mut row = vec![
                    a.name.clone(),
                    c.checkpoint.clone(),
                    cell(c.passed.as_ref()),
                    regression,
                    cell(c.regressions_new.as_ref()),
                ];
                for e in EROSION.iter().chain(&[COGNITIVE]) {
                    let m = c.application.get(*e).and_then(Option::as_ref);
                    let d = c.application_delta.get(*e).and_then(Option::as_ref);
                    row.push(match d {
                        Some(d) => format!("{} (Δ {})", cell(m), signed(d.mean)),
                        None => cell(m),
                    });
                }
                row.push(cell(c.tests.get("sloc").and_then(Option::as_ref)));
                rows.push(row);
            }
        }
        table(&mut out, &header, &rows);
    }

    render_phases(&mut out, report);

    if !report.comparisons.is_empty() {
        out.push_str("## rdm vs control\n\n");
        let mut header = strings(&["metric"]);
        header.extend(
            report
                .comparisons
                .iter()
                .map(|c| format!("{} − {}", c.rdm, c.control)),
        );
        let rows: Vec<Vec<String>> = report
            .metrics
            .iter()
            .map(|m| {
                std::iter::once(m.label())
                    .chain(
                        report
                            .comparisons
                            .iter()
                            .map(|c| delta_cell(c.metrics.get(&m.key).and_then(Option::as_ref))),
                    )
                    .collect()
            })
            .collect();
        table(&mut out, &header, &rows);
        out.push_str(
            "`*`: the interval excludes 0 (not a multiple-comparison-corrected test).\n\n",
        );
    }

    render_cost_per_lift(&mut out, report);
    render_paired(&mut out, report);
    render_arm_variance(&mut out, report);
    render_stage_costs(&mut out, report);
    render_cost_corrections(&mut out, report);

    if let Some(b) = &report.baseline {
        baseline::render_markdown(&mut out, b, &report.metrics);
    }

    if !report.skipped_runs.is_empty() {
        out.push_str("## Skipped runs\n\n");
        for s in &report.skipped_runs {
            let seed = s.seed.map_or_else(|| "-".to_owned(), |n| n.to_string());
            out.push_str(&format!("- {} seed {seed}: {}\n", s.arm, s.reason));
        }
        out.push('\n');
    }

    let b = &report.bootstrap;
    out.push_str(&format!(
        "Intervals: {}% {} bootstrap over {}s, {} resamples, {} seeded per statistic by {}.\n",
        num(b.level * 100.0),
        b.method,
        b.unit,
        b.resamples,
        b.rng,
        b.seed_key
    ));
    out
}

/// Runs `scbench report`, returning the process exit code (0 whenever a
/// report was produced, whatever a baseline comparison flags).
///
/// # Errors
///
/// When a baseline name is invalid, the run record or an SCBench output
/// cannot be read, a baseline cannot be loaded, a save is refused (an
/// existing name or a missing pin), or a file cannot be written.
pub fn run(
    opts: &ReportOptions,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> Result<u8, String> {
    for (flag, name) in [
        ("--baseline", &opts.baseline),
        ("--save-baseline", &opts.save_baseline),
    ] {
        if let Some(name) = name {
            baseline::check_name(flag, name)?;
        }
    }
    let run = std::path::absolute(&opts.run).unwrap_or(opts.run.clone());
    let record = read_record(&run)?;
    let mut report = build(&run, &record, opts.lift_against.as_deref())?;
    let dir = || baseline::dir(record.manifest_path.as_deref());
    if let Some(name) = &opts.baseline {
        let saved = baseline::load(&dir()?, name)?;
        report.baseline = Some(baseline::compare(&report, &saved));
    }
    let save = match &opts.save_baseline {
        Some(name) => Some(baseline::prepare(
            &dir()?,
            name,
            &report,
            record.observed.claude.clone(),
        )?),
        None => None,
    };

    let json = serde_json::to_string_pretty(&report).map_err(|e| e.to_string())? + "\n";
    let md = render_markdown(&report);
    write_file(&run.join(REPORT_JSON), json.as_bytes())?;
    write_file(&run.join(REPORT_MD), md.as_bytes())?;
    if let Some((path, saved)) = save {
        let body = serde_json::to_string_pretty(&saved).map_err(|e| e.to_string())? + "\n";
        write_file(&path, body.as_bytes())?;
        let _ = writeln!(
            stderr,
            "scbench report: saved baseline {} to {}",
            saved.name,
            path.display()
        );
    }
    let _ = match opts.format {
        Format::Markdown => stdout.write_all(md.as_bytes()),
        Format::Json => stdout.write_all(json.as_bytes()),
    };
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_paired_figures_keep_four_significant_digits() {
        assert_eq!(fine(0.03), "+0.03");
        assert_eq!(fine(0.000_123_4), "+0.0001234");
        assert_eq!(fine(-0.000_5), "-0.0005");
        assert_eq!(fine(200_000.0), "+200000");
        assert_eq!(fine(0.0), "0");
        assert_eq!(fine_unsigned(Some(0.25)), "0.25");
        assert_eq!(fine_unsigned(None), "—");
    }

    #[test]
    fn numbers_render_compactly() {
        assert_eq!(num(2.0), "2");
        assert_eq!(num(0.125), "0.125");
        assert_eq!(num(1.0 / 3.0), "0.333");
        assert_eq!(num(-0.0001), "0");
        assert_eq!(signed(1.5), "+1.5");
        assert_eq!(signed(-2.0), "-2");
    }

    #[test]
    fn every_summary_metric_has_a_direction_except_context_metrics() {
        let infos = metric_infos();
        assert_eq!(infos[0].key, "pass_rate");
        let get = |k: &str| {
            let i = infos
                .iter()
                .find(|i| i.key == k)
                .unwrap_or_else(|| panic!("{k}"));
            (i.better.clone(), i.scope.clone())
        };
        let some = |s: &str| Some(s.to_owned());
        assert_eq!(get("mi_mean_change"), (some("higher"), some("snapshot")));
        assert_eq!(get("sloc_final"), (None, some("snapshot")));
        assert_eq!(
            get("app_mi_mean_change"),
            (some("higher"), some("application"))
        );
        assert_eq!(
            get("app_lint_errors_final"),
            (some("lower"), some("application"))
        );
        assert_eq!(get("app_sloc_final"), (None, some("application")));
        for i in infos.iter().filter(|i| i.key.starts_with("tests_")) {
            assert_eq!(
                (i.better.clone(), i.scope.clone()),
                (None, some("tests")),
                "{}",
                i.key
            );
        }
        assert_eq!(get("regression_pass_rate"), (some("higher"), None));
        assert_eq!(get("regressions"), (some("lower"), None));
        assert_eq!(get("regressions_persisting"), (some("lower"), None));
        assert_eq!(get("lane_failures"), (some("lower"), None));
        assert_eq!(
            get("app_cc_mean_final"),
            (some("lower"), some("application"))
        );
        assert_eq!(
            get("app_lint_per_loc_final"),
            (some("lower"), some("application"))
        );
        assert_eq!(get("scb_erosion_final"), (some("lower"), some("snapshot")));
        assert_eq!(
            get("scb_cloned_pct_change"),
            (some("lower"), some("snapshot"))
        );
        assert_eq!(get("cost_per_checkpoint_usd"), (some("lower"), None));
        for m in LIFT_MEASURES {
            assert!(get(m).0.is_some(), "{m}");
        }
        assert_eq!(get("strict_solve_rate"), (some("higher"), None));
        assert_eq!(get("last_checkpoint_solve_rate"), (some("higher"), None));
        assert_eq!(
            get("app_cognitive_per_kloc_final"),
            (some("lower"), some("application"))
        );
        assert_eq!(
            get("app_cognitive_per_kloc_change"),
            (some("lower"), some("application"))
        );
        // pass rate, strict and last-checkpoint solve rates, regressions, app
        // final+change, app cognitive final+change, tests, snapshot, scb-check
        // final+change, usage.
        assert_eq!(infos.len(), 1 + 2 + 3 + 20 + 2 + 12 + 20 + 6 + 10);
    }

    /// A checkpoint whose stages are all unattributed: `cost` dollars
    /// (`None`: unpriced) and `tokens` input tokens; no breakdown at all
    /// when `tokens` is `None` (no inference record).
    fn staged(name: &str, cost: Option<f64>, tokens: Option<f64>) -> outputs::CheckpointOutput {
        use super::super::stages::{Breakdown, Tokens};
        outputs::CheckpointOutput {
            name: name.to_owned(),
            order: 1,
            passed: true,
            evaluated: true,
            strict_passed: true,
            quality: None,
            split: None,
            regression: None,
            test_outcomes: BTreeMap::new(),
            regression_tests: std::collections::BTreeSet::new(),
            inference: None,
            usage_incomplete: false,
            cost_corrections: Vec::new(),
            scb_check: None,
            stages: tokens.map(|input| {
                let recorded = Tokens {
                    input,
                    ..Tokens::default()
                };
                Breakdown::reconcile(None, cost.unwrap_or(0.0), &recorded, cost.is_some())
            }),
            cognitive: None,
            left_out: Vec::new(),
        }
    }

    /// A checkpoint that is strictly solved or not.
    fn solved(name: &str, strict: bool) -> outputs::CheckpointOutput {
        outputs::CheckpointOutput {
            strict_passed: strict,
            ..staged(name, None, None)
        }
    }

    #[test]
    fn last_checkpoint_solve_counts_an_unreached_final_checkpoint_as_unsolved() {
        let problem = |name: &str, checkpoints| ProblemOutput {
            problem: name.to_owned(),
            checkpoints,
        };
        let unit = Unit {
            seed: Some(1),
            problems: vec![
                // Reached its third and last checkpoint and solved it.
                problem(
                    "done",
                    vec![solved("c1", false), solved("c2", true), solved("c3", true)],
                ),
                // Solved every checkpoint it reached, but stopped at two of three.
                problem("stopped", vec![solved("c1", true), solved("c2", true)]),
                // Reached its last checkpoint and failed it.
                problem(
                    "failed",
                    vec![solved("c1", true), solved("c2", true), solved("c3", false)],
                ),
                // No output at all.
                problem("missing", Vec::new()),
            ],
            lane: None,
            trapped: Vec::new(),
            rescored: None,
        };
        let expected: BTreeMap<String, u64> = ["done", "stopped", "failed", "missing"]
            .into_iter()
            .map(|p| (p.to_owned(), 3))
            .collect();
        let v = unit_values(&unit, Some(&expected));
        assert_eq!(v[LAST_CHECKPOINT_SOLVE_RATE], 0.25);
        // Six strictly solved of twelve expected checkpoints.
        assert_eq!(v[STRICT_SOLVE_RATE], 0.5);
        // Without the manifest's counts, the stopped problem's last observed
        // checkpoint is its last.
        assert_eq!(unit_values(&unit, None)[LAST_CHECKPOINT_SOLVE_RATE], 0.5);
    }

    #[test]
    fn a_usage_figure_no_checkpoint_has_is_absent_not_zero() {
        let unit = |inferences: &[outputs::Inference]| Unit {
            seed: Some(1),
            problems: vec![ProblemOutput {
                problem: "p".to_owned(),
                checkpoints: inferences
                    .iter()
                    .map(|&i| outputs::CheckpointOutput {
                        inference: Some(i),
                        ..staged("c", None, None)
                    })
                    .collect(),
            }],
            lane: None,
            trapped: Vec::new(),
            rescored: None,
        };
        let none = outputs::Inference {
            elapsed: None,
            cost: None,
            steps: None,
            tokens: None,
        };
        let usage = |u: &Unit| -> BTreeMap<String, f64> {
            unit_values(u, None)
                .into_iter()
                .filter(|(k, _)| USAGE.contains(&k.as_str()))
                .collect()
        };
        let empty = unit(&[none, none]);
        assert_eq!(usage(&empty), BTreeMap::new());
        assert_eq!(problem_values(&empty, false)["p"].tokens, None);

        // Each figure is over the checkpoints that have it.
        let some = unit(&[
            outputs::Inference {
                cost: Some(2.0),
                ..none
            },
            outputs::Inference {
                steps: Some(4.0),
                ..none
            },
        ]);
        assert_eq!(
            usage(&some),
            BTreeMap::from([
                ("cost_usd".to_owned(), 2.0),
                (COST_PER_CHECKPOINT.to_owned(), 2.0),
                ("steps".to_owned(), 4.0),
            ])
        );
    }

    #[test]
    fn only_an_rdm_arm_counts_a_left_out_stage_split() {
        let arm = |group| ArmUnits {
            name: "a".to_owned(),
            group,
            image: None,
            units: vec![Unit {
                seed: Some(1),
                problems: vec![ProblemOutput {
                    problem: "p".to_owned(),
                    checkpoints: vec![outputs::CheckpointOutput {
                        left_out: vec!["cost_usd".to_owned(), "stages".to_owned()],
                        ..staged("c", None, None)
                    }],
                }],
                lane: None,
                trapped: Vec::new(),
                rescored: None,
            }],
        };
        let cost = ("cost_usd".to_owned(), 1);
        assert_eq!(
            non_finite_left_out(&arm(ArmGroup::Control)),
            BTreeMap::from([cost.clone()])
        );
        assert_eq!(
            non_finite_left_out(&arm(ArmGroup::Rdm)),
            BTreeMap::from([cost, ("stages".to_owned(), 1)])
        );
    }

    #[test]
    fn unit_stage_values_average_over_checkpoints_with_a_breakdown() {
        let unit = |checkpoints| Unit {
            seed: Some(1),
            problems: vec![ProblemOutput {
                problem: "p".to_owned(),
                checkpoints,
            }],
            lane: None,
            trapped: Vec::new(),
            rescored: None,
        };
        // Two priced checkpoints and one without an inference record: the
        // mean is over the two.
        let priced = unit_stage_values(&unit(vec![
            staged("c1", Some(3.0), Some(100.0)),
            staged("c2", Some(1.0), Some(300.0)),
            staged("c3", None, None),
        ]))
        .expect("breakdowns");
        assert_eq!(priced[&Stage::Unattributed], (Some(2.0), 200.0));
        assert_eq!(priced[&Stage::Planning], (Some(0.0), 0.0));

        // One unpriced checkpoint makes every stage's dollars `None` (the
        // `Option` sum), while its tokens still count toward the mean.
        let mixed = unit_stage_values(&unit(vec![
            staged("c1", Some(3.0), Some(100.0)),
            staged("c2", None, Some(300.0)),
        ]))
        .expect("breakdowns");
        assert_eq!(mixed[&Stage::Unattributed], (None, 200.0));
        assert_eq!(mixed[&Stage::Planning], (None, 0.0));

        assert_eq!(
            unit_stage_values(&unit(vec![staged("c3", None, None)])),
            None
        );
    }

    fn lift(estimate: f64, ci: Option<(f64, f64)>) -> Delta {
        Delta {
            estimate,
            ci_low: ci.map(|c| c.0),
            ci_high: ci.map(|c| c.1),
            n_a: 3,
            n_b: 3,
            excludes_zero: ci.is_some_and(|(lo, hi)| lo > 0.0 || hi < 0.0),
        }
    }

    #[test]
    fn a_lower_is_better_delta_is_turned_so_positive_is_better() {
        let d = oriented(lift(-2.0, Some((-3.0, -1.0))), Some("lower"));
        assert_eq!(
            (d.estimate, d.ci_low, d.ci_high),
            (2.0, Some(1.0), Some(3.0))
        );
        assert!(d.excludes_zero);
        let zero = oriented(lift(0.0, Some((0.0, 0.0))), Some("lower"));
        assert_eq!(serde_json::to_string(&zero.estimate).expect("json"), "0.0");
        let higher = oriented(lift(-2.0, Some((-3.0, -1.0))), Some("higher"));
        assert_eq!(higher.estimate, -2.0);
    }

    #[test]
    fn a_price_is_given_only_for_a_lift_that_excludes_zero_at_extra_cost() {
        let cost = lift(0.5, Some((0.25, 0.75)));
        let status = |l: Option<Delta>, c: Option<&Delta>| price(l.as_ref(), c).status;
        assert_eq!(status(None, Some(&cost)), PriceStatus::NoData);
        assert_eq!(status(Some(lift(1.0, None)), None), PriceStatus::NoData);
        assert_eq!(
            status(Some(lift(1.0, None)), Some(&cost)),
            PriceStatus::NoInterval
        );
        assert_eq!(
            status(Some(lift(0.1, Some((-0.5, 0.7)))), Some(&cost)),
            PriceStatus::IncludesZero
        );
        assert_eq!(
            status(Some(lift(-1.0, Some((-2.0, -0.5)))), Some(&cost)),
            PriceStatus::Worse
        );
        assert_eq!(
            status(Some(lift(1.0, Some((0.5, 1.5)))), Some(&lift(-0.5, None))),
            PriceStatus::NoExtraCost
        );
        assert_eq!(
            price(Some(&lift(2.0, Some((1.0, 3.0)))), Some(&cost)),
            LiftPrice {
                status: PriceStatus::Priced,
                usd_per_unit: Some(0.25),
            }
        );
    }

    #[test]
    fn snapshot_rows_are_labelled_as_including_tests() {
        let infos = metric_infos();
        let label = |k: &str| {
            infos
                .iter()
                .find(|i| i.key == k)
                .unwrap_or_else(|| panic!("{k}"))
                .label()
        };
        assert_eq!(
            label("cc_max_final"),
            "cc_max_final (SCBench snapshot, includes tests)"
        );
        assert_eq!(label("app_cc_max_final"), "app_cc_max_final");
        assert_eq!(label("pass_rate"), "pass_rate");
    }
}
