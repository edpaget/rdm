//! Reads one unit's SCBench checkpoint tree: for every checkpoint of every
//! problem, whether it passed and its erosion, cost and token figures.
//!
//! `slop-code run` writes `<run_dir>/<problem>/<checkpoint>/`
//! ([`lane::CHECKPOINT_FILE`] and [`INFERENCE_FILE`]); `slop-code eval` adds
//! [`EVALUATION_FILE`], [`QUALITY_FILE`] and the per-file and per-symbol
//! rows ([`FILES_FILE`], [`SYMBOLS_FILE`]). Only the fields the report uses
//! are read (the names SCBench's own `metrics/checkpoint/extractors.py`
//! reads), and unknown fields are ignored. A missing file is missing data; a
//! file that exists but does not parse is an error naming it.
//!
//! SCBench is Python, whose `json` writes a non-finite float as a bare
//! `Infinity`, `-Infinity` or `NaN` (the `pyjson` module). Such a value in a
//! field the report uses becomes absent here, together with every figure
//! computed from it, and is named in [`CheckpointOutput::left_out`], so
//! nothing downstream sees a non-finite number.
//!
//! [`QUALITY_FILE`] scores the whole snapshot, tests the agent wrote
//! included. The per-file rows let the report recompute the same erosion
//! metrics for application code and for test code separately
//! ([`is_test_file`], [`QualitySplit`]).
//!
//! The token figures come from the checkpoint's agent stream
//! ([`STREAM_FILE`]) when it has one: its final `result` event's
//! `modelUsage`, the session's running totals over every turn, subagent and
//! `--continue` resume. SCBench's own `net_tokens` is the last turn's
//! main-thread `usage` alone, so it is the fallback only for a checkpoint
//! without a stream. Steps stay SCBench's: its `usage.steps` counts every
//! assistant message of every `claude` process in the invocation.
//!
//! The cost is SCBench's `usage.cost`, which is the final result's cumulative
//! `total_cost_usd`: Claude Code's own sum over models, each at the price in
//! its built-in table, not at a model file's. For a run that recorded its
//! prices, the share of a priced model that is not at its list price is
//! replaced by the one that is ([`CostCorrection`]). Every other share, and
//! every cost of a run that recorded none, stays as Claude Code gave it.
//!
//! The same stream shows a session that was cut off, by SCBench's timeout
//! for one: a turn that started has no `result` event. Such a checkpoint's
//! recorded cost, tokens and steps are incomplete
//! ([`CheckpointOutput::usage_incomplete`]).
//!
//! SCBench's scb-check composites (erosion, verbosity, clone percentage)
//! score the whole snapshot, tests included, and exist only in the unit's
//! run-level [`CHECKPOINT_RESULTS_FILE`] ([`ScbCheck`]). A checkpoint with
//! an inference record also gets its cost split by lane stage from its
//! Claude traces ([`stages`]).
//!
//! A checkpoint whose [`SNAPSHOT_DIR`] survives also gets the Cognitive
//! Complexity of its Python, split into application and test code
//! ([`cognitive`]).

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::Deserialize;
use serde::de::DeserializeOwned;

use rdm_transcript::usage::TokenUsage;

use super::cognitive::{self, SnapshotScore};
use super::lane;
use super::pyjson;
use super::stages::{self, Breakdown, Pricing};

/// SCBench's `EVALUATION_FILENAME` (`CorrectnessResults`).
pub const EVALUATION_FILE: &str = "evaluation.json";
/// SCBench's `QUALITY_DIR`/`QUALITY_METRIC_SAVENAME` (`SnapshotMetrics`).
pub const QUALITY_FILE: &str = "quality_analysis/overall_quality.json";
/// SCBench's per-file quality rows (`FileMetrics`, one JSON object a line).
pub const FILES_FILE: &str = "quality_analysis/files.jsonl";
/// SCBench's per-symbol quality rows (`SymbolMetrics`, one JSON object a
/// line).
pub const SYMBOLS_FILE: &str = "quality_analysis/symbols.jsonl";
/// SCBench's `HIGH_CC_THRESHOLD`: a function or method counts toward
/// `cc_high_count` when its complexity is above this.
pub const HIGH_CC_THRESHOLD: f64 = 10.0;
/// SCBench's `INFERENCE_RESULT_FILENAME` (`CheckpointInferenceResult`).
pub const INFERENCE_FILE: &str = "inference_result.json";
/// The claude_code agent's stream-json stdout (`STDOUT_FILENAME` under the
/// checkpoint's `agent` artifacts dir): every line of every `claude` process
/// the agent binary ran for the checkpoint.
pub const STREAM_FILE: &str = "agent/stdout.jsonl";
/// SCBench's run-level per-checkpoint results (one JSON object a line, in
/// the unit's run directory), carrying the scb-check composites.
pub const CHECKPOINT_RESULTS_FILE: &str = "checkpoint_results.jsonl";
/// SCBench's `SNAPSHOT_DIR_NAME`: the checkpoint's code as the agent left
/// it, scored for Cognitive Complexity ([`cognitive`]).
pub const SNAPSHOT_DIR: &str = "snapshot";
/// What Claude Code adds to a model's `costUSD` for each web search, in
/// dollars, on top of its tokens.
pub const WEB_SEARCH_USD: f64 = 0.01;
/// How far a model's recorded dollars may lie from its list price and still
/// be at it: enough for floating-point noise, so a right figure stays exactly
/// as recorded.
pub const LIST_PRICE_TOLERANCE_USD: f64 = 1e-6;

/// The erosion metrics, in report order.
pub const EROSION: [&str; 10] = [
    "cc_max",
    "cc_mean",
    "cc_high_count",
    "mi_mean",
    "max_nesting_depth",
    "lint_errors",
    "lint_per_loc",
    "single_use_functions",
    "trivial_wrappers",
    "sloc",
];

/// SCBench's `PassPolicy`: when a checkpoint's test counts pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PassPolicy {
    /// `any`: always passes.
    Any,
    /// `any-case`: at least one test passed.
    AnyCase,
    /// `all-cases`: every executed test passed.
    AllCases,
    /// `all-non-error-cases`: every executed non-`Error` test passed.
    AllNonErrorCases,
    /// `core-cases`: every executed `Core` test passed.
    CoreCases,
    /// `any-core-cases`: at least one `Core` test passed.
    AnyCoreCases,
    /// `all-core-cases`: every executed `Core` test passed.
    AllCoreCases,
}

impl PassPolicy {
    /// Parses SCBench's policy name.
    ///
    /// # Errors
    ///
    /// When `name` is not one of SCBench's seven policies, naming it.
    pub fn parse(name: &str) -> Result<Self, String> {
        Ok(match name {
            "any" => Self::Any,
            "any-case" => Self::AnyCase,
            "all-cases" => Self::AllCases,
            "all-non-error-cases" => Self::AllNonErrorCases,
            "core-cases" => Self::CoreCases,
            "any-core-cases" => Self::AnyCoreCases,
            "all-core-cases" => Self::AllCoreCases,
            other => {
                return Err(format!(
                    "unknown pass policy \"{other}\"; SCBench's policies are any, any-case, \
                     all-cases, all-non-error-cases, core-cases, any-core-cases, all-core-cases"
                ));
            }
        })
    }

    /// Whether `pass` of `total` executed tests per group type (`Core`,
    /// `Functionality`, `Regression`, `Error`) satisfy the policy, as
    /// SCBench's `PassPolicy.check` decides.
    pub fn check(self, pass: &BTreeMap<String, u64>, total: &BTreeMap<String, u64>) -> bool {
        let get = |m: &BTreeMap<String, u64>, k: &str| m.get(k).copied().unwrap_or(0);
        let sum = |m: &BTreeMap<String, u64>, keep: &dyn Fn(&str) -> bool| -> u64 {
            ["Core", "Functionality", "Regression", "Error"]
                .into_iter()
                .filter(|k| keep(k))
                .map(|k| get(m, k))
                .sum()
        };
        let all = |_: &str| true;
        let non_error = |k: &str| k != "Error";
        let core = (get(pass, "Core"), get(total, "Core"));
        match self {
            Self::Any => true,
            Self::AnyCase => sum(pass, &all) > 0,
            Self::AllCases => sum(pass, &all) == sum(total, &all),
            Self::AllNonErrorCases => sum(pass, &non_error) == sum(total, &non_error),
            Self::CoreCases | Self::AllCoreCases => core.0 == core.1,
            Self::AnyCoreCases => core.0 > 0,
        }
    }
}

/// Whether the analysed file at `path` is test code rather than
/// application code. The one rule the report splits by:
///
/// - a `\` is read as `/`;
/// - any directory component named `tests` or `test` makes it a test file
///   (`tests/conftest.py`, `pkg/tests/util.py`, `src/test/helpers.py`);
/// - so does a file name `conftest.py`, `test_*.py` or `*_test.py`.
///
/// Everything else is application code, including `xjqlib/testing.py`,
/// `contest.py` and a top-level `tests.py`.
pub fn is_test_file(path: &str) -> bool {
    let path = path.replace('\\', "/");
    let mut parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
    let Some(name) = parts.pop() else {
        return false;
    };
    parts.iter().any(|d| matches!(*d, "tests" | "test"))
        || name == "conftest.py"
        || (name.starts_with("test_") && name.ends_with(".py"))
        || name.ends_with("_test.py")
}

/// One checkpoint's quality figures (from [`QUALITY_FILE`], or recomputed
/// from a set of [`FILES_FILE`] / [`SYMBOLS_FILE`] rows).
#[derive(Debug, Clone, PartialEq)]
pub struct Quality {
    values: BTreeMap<&'static str, f64>,
    left_out: Vec<&'static str>,
    file_count: u64,
}

/// `num / den` as a metric: `None` without a positive denominator, and
/// non-finite whenever either side is (dividing by `Infinity` would give 0).
fn ratio(num: f64, den: f64) -> Option<f64> {
    if !num.is_finite() || !den.is_finite() {
        Some(f64::NAN)
    } else {
        (den > 0.0).then(|| num / den)
    }
}

impl Quality {
    /// `values` without the non-finite ones, which are left out by name.
    fn new(mut values: BTreeMap<&'static str, f64>, file_count: u64) -> Self {
        let mut left_out = Vec::new();
        values.retain(|&key, x| {
            if !x.is_finite() {
                left_out.push(key);
            }
            x.is_finite()
        });
        Self {
            values,
            left_out,
            file_count,
        }
    }

    /// Erosion metric `key` (one of [`EROSION`]); `None` for `mi_mean` when
    /// the snapshot measured no file, for `cc_mean` with no function, for
    /// `lint_per_loc` with no line, and for any metric in
    /// [`Quality::left_out`].
    pub fn get(&self, key: &str) -> Option<f64> {
        self.values.get(key).copied()
    }

    /// The metrics left out because SCBench recorded a non-finite value for
    /// them or for something they are computed from.
    pub fn left_out(&self) -> &[&'static str] {
        &self.left_out
    }

    /// The number of files measured.
    pub fn file_count(&self) -> u64 {
        self.file_count
    }

    /// The erosion metrics of exactly `files` and `symbols`, by SCBench's
    /// own rules: line, lint, waste counts and MI summed over the files
    /// (`mi_mean` their mean, absent with no file; `lint_per_loc` lint
    /// findings per total line, absent with no line); `cc_max`,
    /// `cc_high_count` (complexity above [`HIGH_CC_THRESHOLD`]) and
    /// `max_nesting_depth` over the `function` and `method` symbols, 0 with
    /// none, and `cc_mean` their mean complexity, absent with none. A row's
    /// non-finite value leaves out every metric computed from it.
    #[allow(clippy::cast_precision_loss)]
    pub fn from_rows(files: &[&FileRow], symbols: &[&SymbolRow]) -> Self {
        let sum = |f: &dyn Fn(&FileRow) -> f64| files.iter().map(|r| f(r)).sum::<f64>();
        let functions: Vec<&&SymbolRow> = symbols
            .iter()
            .filter(|s| matches!(s.kind.as_str(), "function" | "method"))
            .collect();
        // `f64::max` skips a NaN and a -Infinity, and `>` is false for a NaN,
        // so a non-finite input is passed on explicitly.
        let finite = |f: &dyn Fn(&SymbolRow) -> f64| functions.iter().all(|s| f(s).is_finite());
        let max = |f: &dyn Fn(&SymbolRow) -> f64| {
            if finite(f) {
                functions.iter().map(|s| f(s)).fold(0.0_f64, f64::max)
            } else {
                f64::NAN
            }
        };
        let cc_high_count = if finite(&|s| s.complexity) {
            functions
                .iter()
                .filter(|s| s.complexity > HIGH_CC_THRESHOLD)
                .count() as f64
        } else {
            f64::NAN
        };
        let mut values = BTreeMap::from([
            ("cc_max", max(&|s| s.complexity)),
            ("cc_high_count", cc_high_count),
            ("max_nesting_depth", max(&|s| s.max_nesting_depth)),
            ("lint_errors", sum(&|r| r.lint_errors)),
            ("single_use_functions", sum(&|r| r.single_use_count)),
            ("trivial_wrappers", sum(&|r| r.trivial_wrapper_count)),
            ("sloc", sum(&|r| r.loc)),
        ]);
        if !files.is_empty() {
            values.insert(
                "mi_mean",
                sum(&|r| r.mi.unwrap_or(0.0)) / files.len() as f64,
            );
        }
        if !functions.is_empty() {
            values.insert(
                "cc_mean",
                functions.iter().map(|s| s.complexity).sum::<f64>() / functions.len() as f64,
            );
        }
        if let Some(x) = ratio(sum(&|r| r.lint_errors), sum(&|r| r.total_lines)) {
            values.insert("lint_per_loc", x);
        }
        Self::new(values, files.len() as u64)
    }
}

/// One row of [`FILES_FILE`]; only the fields the report uses.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct FileRow {
    /// The file's path in the snapshot.
    pub file_path: String,
    /// Source lines.
    #[serde(default, deserialize_with = "pyjson::number")]
    pub loc: f64,
    /// Every line, blank and comment lines included.
    #[serde(default, deserialize_with = "pyjson::number")]
    pub total_lines: f64,
    /// Lint findings.
    #[serde(default, deserialize_with = "pyjson::number")]
    pub lint_errors: f64,
    /// Maintainability index; `null` when SCBench computed none.
    #[serde(default, deserialize_with = "pyjson::optional_number")]
    pub mi: Option<f64>,
    /// Functions called from exactly one place.
    #[serde(default, deserialize_with = "pyjson::number")]
    pub single_use_count: f64,
    /// Functions that only forward to another call.
    #[serde(default, deserialize_with = "pyjson::number")]
    pub trivial_wrapper_count: f64,
}

/// One row of [`SYMBOLS_FILE`]; only the fields the report uses.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct SymbolRow {
    /// The file the symbol is in.
    pub file_path: String,
    /// `function`, `method`, `class`, `variable`, ...
    #[serde(rename = "type", default)]
    pub kind: String,
    /// Cyclomatic complexity.
    #[serde(default, deserialize_with = "pyjson::number")]
    pub complexity: f64,
    /// Deepest nesting inside the symbol.
    #[serde(default, deserialize_with = "pyjson::number")]
    pub max_nesting_depth: f64,
}

/// A checkpoint's quality split by [`is_test_file`].
#[derive(Debug, Clone, PartialEq)]
pub struct QualitySplit {
    /// Every analysed file that is not test code.
    pub application: Quality,
    /// The test files alone.
    pub tests: Quality,
}

impl QualitySplit {
    /// Splits `files` and `symbols` (a symbol goes with its `file_path`).
    pub fn from_rows(files: &[FileRow], symbols: &[SymbolRow]) -> Self {
        let (tests, app): (Vec<&FileRow>, Vec<&FileRow>) =
            files.iter().partition(|f| is_test_file(&f.file_path));
        let (test_symbols, app_symbols): (Vec<&SymbolRow>, Vec<&SymbolRow>) =
            symbols.iter().partition(|s| is_test_file(&s.file_path));
        Self {
            application: Quality::from_rows(&app, &app_symbols),
            tests: Quality::from_rows(&tests, &test_symbols),
        }
    }

    /// The number of test files.
    pub fn tests_file_count(&self) -> u64 {
        self.tests.file_count()
    }

    /// Test lines per application line; `None` when there is no application
    /// line or either count was left out ([`Quality::left_out`]).
    pub fn code_ratio(&self) -> Option<f64> {
        ratio(self.tests.get("sloc")?, self.application.get("sloc")?)
    }
}

/// A checkpoint's hidden `Regression` tests: SCBench's own counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RegressionCounts {
    /// `pass_counts["Regression"]`.
    pub passed: u64,
    /// `total_counts["Regression"]`.
    pub total: u64,
}

/// One checkpoint's agent usage (from [`INFERENCE_FILE`], with the tokens
/// from [`STREAM_FILE`]'s final `result` when the checkpoint has a stream).
/// A figure is `None` when SCBench recorded a non-finite value for it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Inference {
    /// Agent wall-clock seconds for the checkpoint (`elapsed`), spanning the
    /// whole agent-binary invocation.
    pub elapsed: Option<f64>,
    /// `usage.cost`, in dollars: the final result's `total_cost_usd`, which
    /// covers every resume of the session, with the checkpoint's
    /// [`CheckpointOutput::cost_corrections`] applied.
    pub cost: Option<f64>,
    /// `usage.steps`: assistant messages with usage, subagents included,
    /// over every `claude` process of the invocation.
    pub steps: Option<f64>,
    /// Its tokens by class: the final result's `modelUsage` `inputTokens`,
    /// `outputTokens`, `cacheReadInputTokens` and `cacheCreationInputTokens`
    /// summed over models, else `usage.net_tokens`. One unit: a non-finite
    /// class leaves out all four, so a total is always the sum of its
    /// classes.
    pub tokens: Option<stages::Tokens>,
}

/// A model whose share of a checkpoint's recorded cost was not at the list
/// price its run recorded, and was replaced by the share that is.
#[derive(Debug, Clone, PartialEq)]
pub struct CostCorrection {
    /// The model, as Claude Code names it.
    pub model: String,
    /// The dollars Claude Code gave it.
    pub recorded_usd: f64,
    /// Its dollars at list price, web searches included.
    pub list_usd: f64,
}

/// One checkpoint's scb-check composites from [`CHECKPOINT_RESULTS_FILE`]:
/// whole-snapshot figures, tests included.
#[derive(Debug, Clone, Copy, Default, PartialEq, Deserialize)]
pub struct ScbCheck {
    /// `erosion`.
    #[serde(default, deserialize_with = "pyjson::optional_number")]
    pub erosion: Option<f64>,
    /// `verbosity`.
    #[serde(default, deserialize_with = "pyjson::optional_number")]
    pub verbosity: Option<f64>,
    /// `cloned_pct`.
    #[serde(default, deserialize_with = "pyjson::optional_number")]
    pub cloned_pct: Option<f64>,
}

impl ScbCheck {
    /// The composite `key` (`erosion`, `verbosity` or `cloned_pct`).
    pub fn get(&self, key: &str) -> Option<f64> {
        match key {
            "erosion" => self.erosion,
            "verbosity" => self.verbosity,
            "cloned_pct" => self.cloned_pct,
            _ => None,
        }
    }

    /// The composites with each non-finite one absent and its
    /// [`CheckpointOutput::left_out`] key added to `left_out`.
    fn finite(self, left_out: &mut Vec<String>) -> Self {
        let mut keep = |key: &str, x: Option<f64>| x.and_then(|x| finite(key, x, left_out));
        Self {
            erosion: keep("scb_erosion", self.erosion),
            verbosity: keep("scb_verbosity", self.verbosity),
            cloned_pct: keep("scb_cloned_pct", self.cloned_pct),
        }
    }
}

/// `x` when finite, else `None` with `key` added to `left_out`.
fn finite(key: &str, x: f64, left_out: &mut Vec<String>) -> Option<f64> {
    if !x.is_finite() {
        left_out.push(key.to_owned());
    }
    x.is_finite().then_some(x)
}

/// One [`CHECKPOINT_RESULTS_FILE`] line; only the fields the report uses.
#[derive(Deserialize)]
struct CheckpointResultJson {
    #[serde(default)]
    problem: String,
    #[serde(default)]
    checkpoint: String,
    #[serde(flatten)]
    scb: ScbCheck,
}

/// One checkpoint of one problem.
#[derive(Debug, Clone, PartialEq)]
pub struct CheckpointOutput {
    /// The checkpoint's directory name.
    pub name: String,
    /// Its `checkpoint.yaml` `order`.
    pub order: i64,
    /// Whether it passed: evaluated, no infrastructure failure, and the pass
    /// policy holds.
    pub passed: bool,
    /// Whether it has an [`EVALUATION_FILE`].
    pub evaluated: bool,
    /// Whether it is strictly solved: evaluated with at least one test and no
    /// infrastructure failure, and every executed test of every group (`Regression` and `Error`
    /// included) passed, whatever the pass policy. SCBench's
    /// `strict_pass_rate == 1`.
    pub strict_passed: bool,
    /// Its whole-snapshot quality figures (tests included), when evaluated.
    pub quality: Option<Quality>,
    /// Its quality split into application and test code; `Some` only when
    /// both [`FILES_FILE`] and [`SYMBOLS_FILE`] exist.
    pub split: Option<QualitySplit>,
    /// Its `Regression` test counts, when evaluated with any.
    pub regression: Option<RegressionCounts>,
    /// Every test's outcome, keyed `<origin checkpoint>/<test name>`: `true`
    /// passed, `false` failed; skipped tests are left out.
    pub test_outcomes: BTreeMap<String, bool>,
    /// The keys of [`CheckpointOutput::test_outcomes`] that ran in a
    /// `*-Regression` group.
    pub regression_tests: BTreeSet<String>,
    /// Its agent usage, when recorded.
    pub inference: Option<Inference>,
    /// Whether one of its agent sessions was cut off before reporting its
    /// result, so its cost, tokens and steps are incomplete. `false` without
    /// a [`STREAM_FILE`] or an inference record.
    pub usage_incomplete: bool,
    /// The corrections in its [`Inference::cost`], by model; empty when the
    /// cost is as recorded.
    pub cost_corrections: Vec<CostCorrection>,
    /// Its scb-check composites, when [`CHECKPOINT_RESULTS_FILE`] has a line
    /// for it.
    pub scb_check: Option<ScbCheck>,
    /// Its cost and tokens by lane stage, reconciled with the recorded
    /// totals; `Some` exactly when it has an inference record with both a
    /// cost and a token figure.
    pub stages: Option<Breakdown>,
    /// The Cognitive Complexity of its [`SNAPSHOT_DIR`], when it has one.
    pub cognitive: Option<SnapshotScore>,
    /// The figures it lacks because SCBench recorded a non-finite value: the
    /// summary keys without `_final`/`_change` (`scb_erosion`, `app_cc_mean`,
    /// `tests_mi_mean`, and `cc_mean` for the whole snapshot), `cost_usd`,
    /// `steps`, `wall_clock_seconds`, `tokens` (every class) and `stages`
    /// (the split by lane stage, which needs both cost and tokens).
    pub left_out: Vec<String>,
}

/// One problem's checkpoints, in SCBench's `(order, name)` order.
#[derive(Debug, Clone, PartialEq)]
pub struct ProblemOutput {
    /// The problem name.
    pub problem: String,
    /// Its checkpoints; empty when the problem has no output directory.
    pub checkpoints: Vec<CheckpointOutput>,
}

#[derive(Deserialize)]
struct EvaluationJson {
    #[serde(default)]
    pass_counts: BTreeMap<String, u64>,
    #[serde(default)]
    total_counts: BTreeMap<String, u64>,
    #[serde(default)]
    infrastructure_failure: bool,
    #[serde(default)]
    tests: BTreeMap<String, TestGroup>,
}

/// One `evaluation.json` `tests` entry, keyed `<origin>-<GroupType>`.
#[derive(Default, Deserialize)]
struct TestGroup {
    #[serde(default)]
    passed: Vec<String>,
    #[serde(default)]
    failed: Vec<String>,
}

impl EvaluationJson {
    /// Whether every executed test of every group passed, with at least one
    /// executed and no infrastructure failure — the same infrastructure gate
    /// [`CheckpointOutput::passed`] applies, so a strict solve is never a
    /// policy failure.
    fn strict(&self) -> bool {
        let total: u64 = self.total_counts.values().sum();
        !self.infrastructure_failure && total > 0 && self.pass_counts.values().sum::<u64>() == total
    }

    fn regression(&self) -> Option<RegressionCounts> {
        let total = *self.total_counts.get("Regression")?;
        Some(RegressionCounts {
            passed: self.pass_counts.get("Regression").copied().unwrap_or(0),
            total,
        })
    }

    /// Every test's outcome, and the ids that ran as `Regression`.
    fn outcomes(&self) -> (BTreeMap<String, bool>, BTreeSet<String>) {
        let mut out = BTreeMap::new();
        let mut regression = BTreeSet::new();
        for (key, group) in &self.tests {
            let (origin, kind) = key.rsplit_once('-').unwrap_or((key.as_str(), ""));
            for (names, passed) in [(&group.passed, true), (&group.failed, false)] {
                for name in names {
                    let id = format!("{origin}/{name}");
                    if kind == "Regression" {
                        regression.insert(id.clone());
                    }
                    out.insert(id, passed);
                }
            }
        }
        (out, regression)
    }
}

#[derive(Deserialize)]
struct QualityJson {
    file_count: u64,
    lines: LinesJson,
    lint: LintJson,
    functions: FunctionsJson,
    complexity: ComplexityJson,
    waste: WasteJson,
}

#[derive(Deserialize)]
struct LinesJson {
    #[serde(deserialize_with = "pyjson::number")]
    loc: f64,
    #[serde(default, deserialize_with = "pyjson::number")]
    total_lines: f64,
}

#[derive(Deserialize)]
struct LintJson {
    #[serde(deserialize_with = "pyjson::number")]
    errors: f64,
}

#[derive(Deserialize)]
struct FunctionsJson {
    #[serde(default, deserialize_with = "pyjson::number")]
    cc_max: f64,
    #[serde(default, deserialize_with = "pyjson::optional_number")]
    cc_mean: Option<f64>,
    #[serde(default, deserialize_with = "pyjson::number")]
    cc_high_count: f64,
    #[serde(default, deserialize_with = "pyjson::number")]
    depth_max: f64,
}

#[derive(Deserialize)]
struct ComplexityJson {
    #[serde(deserialize_with = "pyjson::number")]
    mi_sum: f64,
}

#[derive(Deserialize)]
struct WasteJson {
    #[serde(deserialize_with = "pyjson::number")]
    single_use_functions: f64,
    #[serde(deserialize_with = "pyjson::number")]
    trivial_wrappers: f64,
}

#[derive(Deserialize)]
struct InferenceJson {
    #[serde(deserialize_with = "pyjson::number")]
    elapsed: f64,
    #[serde(default)]
    usage: UsageJson,
}

#[derive(Default, Deserialize)]
struct UsageJson {
    #[serde(default, deserialize_with = "pyjson::number")]
    cost: f64,
    #[serde(default, deserialize_with = "pyjson::number")]
    steps: f64,
    #[serde(default)]
    net_tokens: TokensJson,
}

#[derive(Default, Deserialize)]
struct TokensJson {
    #[serde(default, deserialize_with = "pyjson::number")]
    input: f64,
    #[serde(default, deserialize_with = "pyjson::number")]
    output: f64,
    #[serde(default, deserialize_with = "pyjson::number")]
    cache_read: f64,
    #[serde(default, deserialize_with = "pyjson::number")]
    cache_write: f64,
}

/// One event of [`STREAM_FILE`], where a line may hold several. `init`
/// events are counted, and only a `result` event's usage is read.
#[derive(Deserialize)]
struct StreamEvent {
    #[serde(rename = "type", default)]
    kind: Option<String>,
    #[serde(default)]
    subtype: Option<String>,
    #[serde(default)]
    usage: Option<serde_json::Value>,
    #[serde(rename = "modelUsage", default)]
    model_usage: Option<BTreeMap<String, serde_json::Value>>,
}

/// The token totals of a stream's final `result` event.
#[derive(Debug, Clone, Copy, PartialEq)]
struct ResultTotals {
    input: f64,
    output: f64,
    cache_read: f64,
    cache_write: f64,
}

/// One model's share of a result's `modelUsage`.
#[derive(Debug, Clone, PartialEq)]
struct ModelShare {
    usage: TokenUsage,
    web_searches: u64,
    cost: f64,
}

impl ModelShare {
    /// Reads one `modelUsage` entry; `None` when a field its list price needs
    /// is missing, or its cache writes are not all of a known duration, since
    /// the two durations differ in price.
    fn read(m: &serde_json::Value) -> Option<Self> {
        let count = |key: &str| m.get(key).and_then(serde_json::Value::as_u64);
        let usage = TokenUsage {
            input: count("inputTokens")?,
            output: count("outputTokens")?,
            cache_read: count("cacheReadInputTokens")?,
            cache_write_5m: count("cacheCreationEphemeral5mInputTokens")?,
            cache_write_1h: count("cacheCreationEphemeral1hInputTokens")?,
        };
        if usage.cache_write() != count("cacheCreationInputTokens")? {
            return None;
        }
        Some(Self {
            usage,
            web_searches: count("webSearchRequests")?,
            cost: m.get("costUSD").and_then(serde_json::Value::as_f64)?,
        })
    }
}

/// The models of `shares` whose recorded dollars are not at the list price
/// of `pricing`. None unless the run recorded its prices: a model file read
/// today says nothing about what an older run should have cost.
fn cost_corrections(
    shares: &BTreeMap<String, ModelShare>,
    pricing: Option<&Pricing>,
) -> Vec<CostCorrection> {
    // The recorded cost rests on a price table inside the Claude Code binary,
    // so each share is checked against the price the run recorded.
    let Some(pricing) = pricing.filter(|p| p.is_recorded()) else {
        return Vec::new();
    };
    shares
        .iter()
        .filter_map(|(model, share)| {
            #[allow(clippy::cast_precision_loss, reason = "a session makes few searches")]
            let searches = share.web_searches as f64 * WEB_SEARCH_USD;
            let list_usd = pricing.cost(model, &share.usage)? + searches;
            ((list_usd - share.cost).abs() > LIST_PRICE_TOLERANCE_USD).then(|| CostCorrection {
                model: model.clone(),
                recorded_usd: share.cost,
                list_usd,
            })
        })
        .collect()
}

/// `v[key]` as a number, `0` when absent or not a number.
fn number(v: &serde_json::Value, key: &str) -> f64 {
    v.get(key)
        .and_then(serde_json::Value::as_f64)
        .unwrap_or(0.0)
}

impl StreamEvent {
    /// The event's totals: `modelUsage` summed over its models (SCBench's own
    /// `modelUsage` mapping), else its `usage`; `None` with neither.
    fn totals(&self) -> Option<ResultTotals> {
        if let Some(models) = self.model_usage.as_ref().filter(|m| !m.is_empty()) {
            let mut t = ResultTotals {
                input: 0.0,
                output: 0.0,
                cache_read: 0.0,
                cache_write: 0.0,
            };
            for m in models.values().filter(|m| m.is_object()) {
                t.input += number(m, "inputTokens");
                t.output += number(m, "outputTokens");
                t.cache_read += number(m, "cacheReadInputTokens");
                t.cache_write += number(m, "cacheCreationInputTokens");
            }
            return Some(t);
        }
        let u = self.usage.as_ref().filter(|u| u.is_object())?;
        Some(ResultTotals {
            input: number(u, "input_tokens"),
            output: number(u, "output_tokens"),
            cache_read: number(u, "cache_read_input_tokens"),
            cache_write: number(u, "cache_creation_input_tokens"),
        })
    }

    /// Each model of the event's `modelUsage` that can be priced from it.
    fn shares(&self) -> BTreeMap<String, ModelShare> {
        self.model_usage
            .iter()
            .flatten()
            .filter_map(|(model, m)| Some((model.clone(), ModelShare::read(m)?)))
            .collect()
    }
}

/// What a checkpoint's agent stream says about its usage.
#[derive(Debug, Clone, Default, PartialEq)]
struct StreamUsage {
    /// The token totals of the last `result` event; `None` without one, or
    /// when it has no usage.
    totals: Option<ResultTotals>,
    /// The models of the last `result` event ([`StreamEvent::shares`]).
    shares: BTreeMap<String, ModelShare>,
    /// Whether a turn has no `result` event: its session was cut off.
    cut_off: bool,
}

/// Reads the stream at `path`; the default when the file does not exist.
///
/// Claude Code writes one `system`/`init` event as a turn starts and one
/// `result` event for each turn, often only when its process ends. So the
/// turns left without a result belong to a process that was cut off, also
/// when a `--continue` session finished after it.
///
/// Claude Code sometimes writes two events on one line, so every event of a
/// line is read. The rest of a line that is not JSON is skipped.
fn read_stream(path: &Path) -> Result<StreamUsage, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(StreamUsage::default()),
        Err(e) => return Err(format!("cannot read {}: {e}", path.display())),
    };
    let mut totals = None;
    let mut shares = BTreeMap::new();
    let mut open_turns = 0u64;
    let events = text.lines().flat_map(|l| {
        serde_json::Deserializer::from_str(l)
            .into_iter::<StreamEvent>()
            .map_while(Result::ok)
    });
    for event in events {
        match (event.kind.as_deref(), event.subtype.as_deref()) {
            (Some("system"), Some("init")) => open_turns += 1,
            (Some("result"), _) => {
                open_turns = open_turns.saturating_sub(1);
                totals = event.totals();
                shares = event.shares();
            }
            _ => {}
        }
    }
    Ok(StreamUsage {
        totals,
        shares,
        cut_off: open_turns > 0,
    })
}

/// Reads `path` as `T`; `None` when it does not exist.
fn read_json<T: DeserializeOwned>(path: &Path) -> Result<Option<T>, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("cannot read {}: {e}", path.display())),
    };
    pyjson::from_str(&text).map(Some).map_err(|e| {
        format!(
            "cannot parse {}: {e} (re-run `slop-code eval ... --overwrite` to regenerate it)",
            path.display()
        )
    })
}

/// Reads the JSON-lines file at `path` as rows of `T`; `None` when it does
/// not exist. Blank lines are skipped.
fn read_jsonl<T: DeserializeOwned>(path: &Path) -> Result<Option<Vec<T>>, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("cannot read {}: {e}", path.display())),
    };
    let mut rows = Vec::new();
    for (i, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        rows.push(pyjson::from_str(line).map_err(|e| {
            format!(
                "cannot parse {} line {}: {e} (re-run `slop-code eval ... --overwrite` to \
                 regenerate it)",
                path.display(),
                i + 1
            )
        })?);
    }
    Ok(Some(rows))
}

/// One outcome step of [`regressions`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RegressionStep {
    /// Regressions first seen at this checkpoint.
    pub new: u64,
    /// Regressions open after this checkpoint (new ones included).
    pub open: u64,
}

/// One problem's regressions over its checkpoints.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RegressionTrack {
    /// Per checkpoint, in [`ProblemOutput::checkpoints`] order; `None` for a
    /// checkpoint that was not evaluated.
    pub steps: Vec<Option<RegressionStep>>,
    /// Every regression onset.
    pub onsets: u64,
    /// Onsets still open at the last evaluated checkpoint.
    pub persisting: u64,
}

/// Tracks `problem`'s regressions: a test in a `*-Regression` group that
/// fails after its last observed outcome was a pass is one regression,
/// counted once at that checkpoint and open until the test passes again (a
/// later failure is then a new one). A test that never passed is no
/// regression, and an unevaluated checkpoint changes no outcome.
pub fn regressions(problem: &ProblemOutput) -> RegressionTrack {
    let mut last: BTreeMap<&str, bool> = BTreeMap::new();
    let mut open: BTreeSet<&str> = BTreeSet::new();
    let mut track = RegressionTrack::default();
    for c in &problem.checkpoints {
        if !c.evaluated {
            track.steps.push(None);
            continue;
        }
        let mut new = 0;
        for (id, &passed) in &c.test_outcomes {
            let id = id.as_str();
            if passed {
                open.remove(id);
            } else if c.regression_tests.contains(id)
                && last.get(id) == Some(&true)
                && open.insert(id)
            {
                new += 1;
            }
            last.insert(id, passed);
        }
        track.onsets += new;
        track.steps.push(Some(RegressionStep {
            new,
            open: open.len() as u64,
        }));
    }
    track.persisting = open.len() as u64;
    track
}

impl From<QualityJson> for Quality {
    #[allow(clippy::cast_precision_loss)]
    fn from(q: QualityJson) -> Self {
        let mut values = BTreeMap::from([
            ("cc_max", q.functions.cc_max),
            ("cc_high_count", q.functions.cc_high_count),
            ("max_nesting_depth", q.functions.depth_max),
            ("lint_errors", q.lint.errors),
            ("single_use_functions", q.waste.single_use_functions),
            ("trivial_wrappers", q.waste.trivial_wrappers),
            ("sloc", q.lines.loc),
        ]);
        if q.file_count > 0 {
            values.insert("mi_mean", q.complexity.mi_sum / q.file_count as f64);
        }
        if let Some(cc_mean) = q.functions.cc_mean {
            values.insert("cc_mean", cc_mean);
        }
        if let Some(x) = ratio(q.lint.errors, q.lines.total_lines) {
            values.insert("lint_per_loc", x);
        }
        Self::new(values, q.file_count)
    }
}

/// Reads every checkpoint of `problems` under the unit's `run_dir`, deciding
/// each pass with `policy`, pricing its lane stages with `pricing` (no stage
/// dollars without one) and correcting its cost to it ([`CostCorrection`]).
///
/// # Errors
///
/// When a directory or `checkpoint.yaml` cannot be read, an SCBench file
/// exists but does not parse (naming the file), or a checkpoint's traces
/// cannot be read ([`stages::read_checkpoint`]).
pub fn read_unit(
    run_dir: &Path,
    problems: &[String],
    policy: PassPolicy,
    pricing: Option<&Pricing>,
) -> Result<Vec<ProblemOutput>, String> {
    let results: Option<Vec<CheckpointResultJson>> =
        read_jsonl(&run_dir.join(CHECKPOINT_RESULTS_FILE))?;
    let scb: BTreeMap<(String, String), ScbCheck> = results
        .into_iter()
        .flatten()
        .map(|r| ((r.problem, r.checkpoint), r.scb))
        .collect();
    let mut out = Vec::new();
    for problem in problems {
        let mut checkpoints = Vec::new();
        for (order, name, dir) in lane::checkpoints(&run_dir.join(problem))? {
            let eval: Option<EvaluationJson> = read_json(&dir.join(EVALUATION_FILE))?;
            let quality: Option<QualityJson> = read_json(&dir.join(QUALITY_FILE))?;
            let inference: Option<InferenceJson> = read_json(&dir.join(INFERENCE_FILE))?;
            let files: Option<Vec<FileRow>> = read_jsonl(&dir.join(FILES_FILE))?;
            let symbols: Option<Vec<SymbolRow>> = read_jsonl(&dir.join(SYMBOLS_FILE))?;
            let split = match (files, symbols) {
                (Some(f), Some(s)) => Some(QualitySplit::from_rows(&f, &s)),
                _ => None,
            };
            let (test_outcomes, regression_tests) = eval
                .as_ref()
                .map(EvaluationJson::outcomes)
                .unwrap_or_default();
            let stream = match inference {
                Some(_) => read_stream(&dir.join(STREAM_FILE))?,
                None => StreamUsage::default(),
            };
            let traced = match inference {
                Some(_) => stages::read_checkpoint(&dir, pricing)?,
                None => None,
            };
            let mut left_out = Vec::new();
            let scb_check = scb
                .get(&(problem.clone(), name.clone()))
                .map(|s| s.finite(&mut left_out));
            let quality = quality.map(Quality::from);
            for (prefix, q) in [
                ("app_", split.as_ref().map(|s| &s.application)),
                ("tests_", split.as_ref().map(|s| &s.tests)),
                ("", quality.as_ref()),
            ] {
                for key in q.map(Quality::left_out).unwrap_or_default() {
                    left_out.push(format!("{prefix}{key}"));
                }
            }
            let mut corrections = Vec::new();
            let inference = inference.map(|i| {
                let net = &i.usage.net_tokens;
                let t = stream.totals.unwrap_or(ResultTotals {
                    input: net.input,
                    output: net.output,
                    cache_read: net.cache_read,
                    cache_write: net.cache_write,
                });
                let tokens = stages::Tokens {
                    input: t.input,
                    output: t.output,
                    cache_read: t.cache_read,
                    cache_write: t.cache_write,
                };
                Inference {
                    elapsed: finite("wall_clock_seconds", i.elapsed, &mut left_out),
                    cost: finite("cost_usd", i.usage.cost, &mut left_out).map(|cost| {
                        corrections = cost_corrections(&stream.shares, pricing);
                        corrections
                            .iter()
                            .fold(cost, |sum, c| sum + (c.list_usd - c.recorded_usd))
                    }),
                    steps: finite("steps", i.usage.steps, &mut left_out),
                    tokens: finite("tokens", tokens.total(), &mut left_out).map(|_| tokens),
                }
            });
            let by_stage = inference.and_then(|i| {
                Some(Breakdown::reconcile(
                    traced.as_ref(),
                    i.cost?,
                    &i.tokens?,
                    pricing.is_some(),
                ))
            });
            if inference.is_some() && by_stage.is_none() {
                left_out.push("stages".to_owned());
            }
            let cognitive = cognitive::score_snapshot(&dir.join(SNAPSHOT_DIR))?;
            checkpoints.push(CheckpointOutput {
                scb_check,
                name,
                order,
                passed: eval.as_ref().is_some_and(|e| {
                    !e.infrastructure_failure && policy.check(&e.pass_counts, &e.total_counts)
                }),
                evaluated: eval.is_some(),
                strict_passed: eval.as_ref().is_some_and(EvaluationJson::strict),
                quality,
                split,
                regression: eval.as_ref().and_then(EvaluationJson::regression),
                test_outcomes,
                regression_tests,
                inference,
                usage_incomplete: stream.cut_off,
                cost_corrections: corrections,
                stages: by_stage,
                cognitive,
                left_out,
            });
        }
        out.push(ProblemOutput {
            problem: problem.clone(),
            checkpoints,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn counts(pairs: &[(&str, u64)]) -> BTreeMap<String, u64> {
        pairs.iter().map(|(k, v)| ((*k).to_owned(), *v)).collect()
    }

    #[test]
    fn every_pass_policy_follows_scbench() {
        use PassPolicy::*;
        // Core 2/2, Functionality 1/2, Error 0/1.
        let pass = counts(&[("Core", 2), ("Functionality", 1)]);
        let total = counts(&[("Core", 2), ("Functionality", 2), ("Error", 1)]);
        // Core 0/2, Functionality 1/1.
        let core_fail_pass = counts(&[("Functionality", 1)]);
        let core_fail_total = counts(&[("Core", 2), ("Functionality", 1)]);
        // Every executed test passed; Error 1/1.
        let all = counts(&[("Core", 1), ("Error", 1)]);
        // Core 2/2, Error 0/1 only.
        let err_pass = counts(&[("Core", 2)]);
        let err_total = counts(&[("Core", 2), ("Error", 1)]);
        let none = counts(&[]);
        let table = [
            (Any, [true, true, true, true, true]),
            (AnyCase, [true, true, true, true, false]),
            (AllCases, [false, false, true, false, true]),
            (AllNonErrorCases, [false, false, true, true, true]),
            (CoreCases, [true, false, true, true, true]),
            (AnyCoreCases, [true, false, true, true, false]),
            (AllCoreCases, [true, false, true, true, true]),
        ];
        for (policy, want) in table {
            let got = [
                policy.check(&pass, &total),
                policy.check(&core_fail_pass, &core_fail_total),
                policy.check(&all, &all),
                policy.check(&err_pass, &err_total),
                policy.check(&none, &none),
            ];
            assert_eq!(got, want, "{policy:?}");
        }
    }

    #[test]
    fn strict_pass_needs_every_executed_test_of_every_group() {
        let eval = |pass: &[(&str, u64)], total: &[(&str, u64)]| EvaluationJson {
            pass_counts: counts(pass),
            total_counts: counts(total),
            infrastructure_failure: false,
            tests: BTreeMap::new(),
        };
        assert!(
            eval(
                &[("Core", 4), ("Regression", 2)],
                &[("Core", 4), ("Regression", 2)]
            )
            .strict()
        );
        // Core passes (every pass policy on Core holds) but a Regression fails.
        assert!(
            !eval(
                &[("Core", 4), ("Regression", 1)],
                &[("Core", 4), ("Regression", 2)]
            )
            .strict()
        );
        assert!(!eval(&[], &[]).strict());
        assert!(!eval(&[("Core", 0)], &[("Core", 0)]).strict());
        // An Error group's failure fails it too (unlike all-non-error-cases).
        assert!(!eval(&[("Core", 2)], &[("Core", 2), ("Error", 1)]).strict());
    }

    #[test]
    fn an_infrastructure_failure_is_never_strictly_solved() {
        // Every counted test passed, but the run hit an infrastructure
        // failure: no pass policy passes it, so neither does strict.
        let eval = EvaluationJson {
            pass_counts: counts(&[("Core", 4), ("Regression", 2)]),
            total_counts: counts(&[("Core", 4), ("Regression", 2)]),
            infrastructure_failure: true,
            tests: BTreeMap::new(),
        };
        assert!(!eval.strict());
    }

    #[test]
    fn policy_names_parse_and_an_unknown_one_is_named() {
        for name in [
            "any",
            "any-case",
            "all-cases",
            "all-non-error-cases",
            "core-cases",
            "any-core-cases",
            "all-core-cases",
        ] {
            assert!(PassPolicy::parse(name).is_ok(), "{name}");
        }
        let e = PassPolicy::parse("most-cases").expect_err("unknown");
        assert!(e.contains("\"most-cases\""), "{e}");
    }

    fn quality(file_count: u64) -> Quality {
        quality_with(file_count, Some(3.5), 150.0)
    }

    fn quality_with(file_count: u64, cc_mean: Option<f64>, total_lines: f64) -> Quality {
        Quality::from(QualityJson {
            file_count,
            lines: LinesJson {
                loc: 120.0,
                total_lines,
            },
            lint: LintJson { errors: 3.0 },
            functions: FunctionsJson {
                cc_max: 9.0,
                cc_mean,
                cc_high_count: 1.0,
                depth_max: 4.0,
            },
            complexity: ComplexityJson { mi_sum: 150.0 },
            waste: WasteJson {
                single_use_functions: 2.0,
                trivial_wrappers: 1.0,
            },
        })
    }

    fn stream(dir: &Path, lines: &[&str]) -> std::path::PathBuf {
        let path = dir.join("stdout.jsonl");
        std::fs::write(&path, lines.join("\n") + "\n").expect("write stream");
        path
    }

    fn totals(input: f64, output: f64, cache_read: f64, cache_write: f64) -> ResultTotals {
        ResultTotals {
            input,
            output,
            cache_read,
            cache_write,
        }
    }

    #[test]
    fn read_stream_keeps_the_last_result_and_skips_non_json() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let path = stream(
            tmp.path(),
            &[
                r#"{"type":"system","subtype":"init"}"#,
                r#"{"type":"result","usage":{"input_tokens":1},"modelUsage":{"m":{"inputTokens":10,"outputTokens":100,"cacheReadInputTokens":1000,"cacheCreationInputTokens":50}}}"#,
                "not json at all",
                r#"{"type":"assistant","message":{"usage":{"input_tokens":7}}}"#,
                r#"{"type":"result","usage":{"input_tokens":2},"modelUsage":{"m":{"inputTokens":15,"outputTokens":160,"cacheReadInputTokens":1600,"cacheCreationInputTokens":80}}}"#,
            ],
        );
        assert_eq!(
            read_stream(&path).expect("read").totals,
            Some(totals(15.0, 160.0, 1600.0, 80.0))
        );
    }

    #[test]
    fn read_stream_sums_model_usage_across_models() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let path = stream(
            tmp.path(),
            &[
                r#"{"type":"result","modelUsage":{"a":{"inputTokens":1,"outputTokens":2,"cacheReadInputTokens":3,"cacheCreationInputTokens":4},"b":{"inputTokens":10,"outputTokens":20,"cacheReadInputTokens":30,"cacheCreationInputTokens":40}}}"#,
            ],
        );
        assert_eq!(
            read_stream(&path).expect("read").totals,
            Some(totals(11.0, 22.0, 33.0, 44.0))
        );
    }

    #[test]
    fn read_stream_without_model_usage_falls_back_to_usage() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let path = stream(
            tmp.path(),
            &[
                r#"{"type":"result","usage":{"input_tokens":5,"output_tokens":6,"cache_read_input_tokens":7,"cache_creation_input_tokens":8},"modelUsage":{}}"#,
            ],
        );
        assert_eq!(
            read_stream(&path).expect("read").totals,
            Some(totals(5.0, 6.0, 7.0, 8.0))
        );
    }

    #[test]
    fn read_stream_reads_a_result_that_shares_its_line() {
        let earlier = r#"{"type":"result","usage":{"input_tokens":1}}"#;
        let task = r#"{"type":"system","subtype":"task_started"}"#;
        let last = r#"{"type":"result","usage":{"input_tokens":5,"output_tokens":6,"cache_read_input_tokens":7,"cache_creation_input_tokens":8}}"#;
        for line in [format!("{task}{last}"), format!("{last}{task}")] {
            let tmp = tempfile::tempdir().expect("tempdir");
            let path = stream(tmp.path(), &[earlier, &line]);
            assert_eq!(
                read_stream(&path).expect("read").totals,
                Some(totals(5.0, 6.0, 7.0, 8.0)),
                "{line}"
            );
        }
    }

    const INIT: &str = r#"{"type":"system","subtype":"init"}"#;
    const RESULT: &str = r#"{"type":"result","usage":{"input_tokens":1}}"#;

    fn cut_off(lines: &[&str]) -> bool {
        let tmp = tempfile::tempdir().expect("tempdir");
        read_stream(&stream(tmp.path(), lines))
            .expect("read")
            .cut_off
    }

    #[test]
    fn a_cut_off_session_is_incomplete() {
        // The stream just ends.
        assert!(cut_off(&[INIT, r#"{"type":"assistant"}"#]));
        // A `--continue` session follows and finishes.
        assert!(cut_off(&[INIT, INIT, INIT, RESULT, INIT, RESULT]));
        // A result without a turn does not stand for a later one.
        assert!(cut_off(&[INIT, RESULT, RESULT, INIT]));
    }

    #[test]
    fn turns_whose_results_come_at_the_end_are_complete() {
        assert!(!cut_off(&[INIT, INIT, INIT, RESULT, RESULT, RESULT]));
        // Two events on one line both count, whichever comes second.
        let task = r#"{"type":"system","subtype":"task_started"}"#;
        assert!(!cut_off(&[INIT, &format!("{task}{RESULT}")]));
        assert!(cut_off(&[&format!("{task}{INIT}")]));
        // A result without a turn leaves nothing open.
        assert!(!cut_off(&[INIT, INIT, RESULT, RESULT, RESULT]));
        // Another `system` event starts no turn.
        assert!(!cut_off(&[INIT, task, RESULT]));
    }

    #[test]
    fn an_unfinished_stream_without_an_inference_record_is_not_incomplete_usage() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let cp = tmp.path().join("p/checkpoint_1");
        std::fs::create_dir_all(cp.join("agent")).expect("mkdir");
        std::fs::write(cp.join("checkpoint.yaml"), "name: checkpoint_1\norder: 1\n")
            .expect("checkpoint.yaml");
        std::fs::write(cp.join(STREAM_FILE), INIT).expect("stream");
        let usage_incomplete = || {
            read_unit(tmp.path(), &["p".to_owned()], PassPolicy::Any, None).expect("read unit")[0]
                .checkpoints[0]
                .usage_incomplete
        };
        assert!(!usage_incomplete());
        // The same stream beside a record is.
        std::fs::write(
            cp.join(INFERENCE_FILE),
            r#"{"elapsed":1.0,"usage":{"cost":0.5,"steps":3,"net_tokens":{"input":1,"output":2,"cache_read":3,"cache_write":4}}}"#,
        )
        .expect("inference");
        assert!(usage_incomplete());
    }

    #[test]
    fn no_stream_keeps_net_tokens() {
        let tmp = tempfile::tempdir().expect("tempdir");
        assert_eq!(
            read_stream(&tmp.path().join("missing.jsonl"))
                .expect("read")
                .totals,
            None
        );
        let run_dir = tmp.path();
        let cp = run_dir.join("p/checkpoint_1");
        std::fs::create_dir_all(&cp).expect("mkdir");
        std::fs::write(cp.join("checkpoint.yaml"), "name: checkpoint_1\norder: 1\n")
            .expect("checkpoint.yaml");
        std::fs::write(
            cp.join(INFERENCE_FILE),
            r#"{"elapsed":1.0,"usage":{"cost":0.5,"steps":3,"net_tokens":{"input":1,"output":2,"cache_read":3,"cache_write":4}}}"#,
        )
        .expect("inference");
        let read = |dir: &Path| {
            read_unit(dir, &["p".to_owned()], PassPolicy::Any, None).expect("read unit")[0]
                .checkpoints[0]
                .inference
                .expect("inference")
        };
        let i = read(run_dir);
        assert_eq!(
            i.tokens,
            Some(stages::Tokens {
                input: 1.0,
                output: 2.0,
                cache_read: 3.0,
                cache_write: 4.0,
            })
        );
        std::fs::create_dir_all(cp.join("agent")).expect("agent dir");
        std::fs::write(
            cp.join(STREAM_FILE),
            r#"{"type":"result","modelUsage":{"m":{"inputTokens":9,"outputTokens":8,"cacheReadInputTokens":7,"cacheCreationInputTokens":6}}}"#,
        )
        .expect("stream");
        let i = read(run_dir);
        assert_eq!(
            i.tokens,
            Some(stages::Tokens {
                input: 9.0,
                output: 8.0,
                cache_read: 7.0,
                cache_write: 6.0,
            })
        );
        assert_eq!((i.cost, i.steps), (Some(0.5), Some(3.0)));
    }

    #[test]
    fn mi_mean_divides_by_file_count_and_is_absent_without_files() {
        assert_eq!(quality(2).get("mi_mean"), Some(75.0));
        assert_eq!(quality(0).get("mi_mean"), None);
        assert_eq!(quality(0).get("cc_max"), Some(9.0));
        assert_eq!(quality(2).get("max_nesting_depth"), Some(4.0));
    }

    #[test]
    fn snapshot_cc_mean_and_lint_per_loc_follow_scbench() {
        assert_eq!(quality(2).get("cc_mean"), Some(3.5));
        // lint.errors / lines.total_lines.
        assert_eq!(quality(2).get("lint_per_loc"), Some(0.02));
        let bare = quality_with(2, None, 0.0);
        assert_eq!(bare.get("cc_mean"), None);
        assert_eq!(bare.get("lint_per_loc"), None);
    }

    #[test]
    fn test_files_follow_the_one_rule() {
        for path in [
            "tests/conftest.py",
            "pkg/tests/util.py",
            "src/test/helpers.py",
            "test_a.py",
            "a/b/test_x.py",
            "a_test.py",
            "conftest.py",
            "tests\\win.py",
        ] {
            assert!(is_test_file(path), "{path}");
        }
        for path in [
            "xjq.py",
            "xjqlib/testing.py",
            "latest.py",
            "contest.py",
            "tests.py",
            "attest_x.py",
        ] {
            assert!(!is_test_file(path), "{path}");
        }
    }

    fn file(path: &str, loc: f64, lint: f64, mi: f64, single_use: f64, trivial: f64) -> FileRow {
        FileRow {
            file_path: path.to_owned(),
            loc,
            total_lines: loc + 10.0,
            lint_errors: lint,
            mi: Some(mi),
            single_use_count: single_use,
            trivial_wrapper_count: trivial,
        }
    }

    fn symbol(path: &str, kind: &str, complexity: f64, depth: f64) -> SymbolRow {
        SymbolRow {
            file_path: path.to_owned(),
            kind: kind.to_owned(),
            complexity,
            max_nesting_depth: depth,
        }
    }

    fn metrics(q: &Quality) -> Vec<(&'static str, Option<f64>)> {
        EROSION.iter().map(|&e| (e, q.get(e))).collect()
    }

    #[test]
    fn a_split_gives_each_set_only_its_own_rows() {
        let files = [
            file("main.py", 100.0, 3.0, 60.0, 2.0, 1.0),
            file("lib/core.py", 200.0, 5.0, 40.0, 1.0, 0.0),
            file("tests/test_core.py", 300.0, 20.0, 30.0, 10.0, 0.0),
            file("tests/conftest.py", 50.0, 4.0, 50.0, 1.0, 0.0),
            file("test_cli.py", 70.0, 6.0, 40.0, 3.0, 1.0),
        ];
        let symbols = [
            symbol("main.py", "function", 11.0, 3.0),
            symbol("lib/core.py", "method", 10.0, 4.0),
            symbol("lib/core.py", "function", 12.0, 2.0),
            symbol("lib/core.py", "class", 30.0, 9.0),
            symbol("lib/core.py", "variable", 40.0, 8.0),
            symbol("tests/test_core.py", "function", 2.0, 1.0),
            symbol("tests/test_core.py", "function", 15.0, 5.0),
            symbol("tests/conftest.py", "function", 1.0, 1.0),
            symbol("test_cli.py", "method", 3.0, 2.0),
        ];
        let split = QualitySplit::from_rows(&files, &symbols);
        assert_eq!(
            metrics(&split.application),
            [
                ("cc_max", Some(12.0)),
                // The function and method symbols 11, 10 and 12.
                ("cc_mean", Some(11.0)),
                // 11 and 12 count; exactly 10 does not.
                ("cc_high_count", Some(2.0)),
                ("mi_mean", Some(50.0)),
                ("max_nesting_depth", Some(4.0)),
                ("lint_errors", Some(8.0)),
                // 8 findings over 110 + 210 total lines.
                ("lint_per_loc", Some(0.025)),
                ("single_use_functions", Some(3.0)),
                ("trivial_wrappers", Some(1.0)),
                ("sloc", Some(300.0)),
            ]
        );
        assert_eq!(
            metrics(&split.tests),
            [
                ("cc_max", Some(15.0)),
                ("cc_mean", Some(5.25)),
                ("cc_high_count", Some(1.0)),
                ("mi_mean", Some(40.0)),
                ("max_nesting_depth", Some(5.0)),
                ("lint_errors", Some(30.0)),
                ("lint_per_loc", Some(30.0 / 450.0)),
                ("single_use_functions", Some(14.0)),
                ("trivial_wrappers", Some(1.0)),
                ("sloc", Some(420.0)),
            ]
        );
        assert_eq!(split.application.file_count(), 2);
        assert_eq!(split.tests_file_count(), 3);
        assert_eq!(split.code_ratio(), Some(1.4));

        // The two sets together are the whole snapshot.
        let all_files: Vec<&FileRow> = files.iter().collect();
        let all_symbols: Vec<&SymbolRow> = symbols.iter().collect();
        let whole = Quality::from_rows(&all_files, &all_symbols);
        assert_eq!(
            metrics(&whole),
            [
                ("cc_max", Some(15.0)),
                ("cc_mean", Some(54.0 / 7.0)),
                ("cc_high_count", Some(3.0)),
                ("mi_mean", Some(44.0)),
                ("max_nesting_depth", Some(5.0)),
                ("lint_errors", Some(38.0)),
                ("lint_per_loc", Some(38.0 / 770.0)),
                ("single_use_functions", Some(17.0)),
                ("trivial_wrappers", Some(2.0)),
                ("sloc", Some(720.0)),
            ]
        );
    }

    #[test]
    fn an_empty_set_has_zeros_and_no_mi_mean() {
        let app_only = QualitySplit::from_rows(
            &[file("main.py", 100.0, 3.0, 60.0, 2.0, 1.0)],
            &[symbol("main.py", "function", 4.0, 2.0)],
        );
        assert_eq!(
            metrics(&app_only.tests),
            [
                ("cc_max", Some(0.0)),
                ("cc_mean", None),
                ("cc_high_count", Some(0.0)),
                ("mi_mean", None),
                ("max_nesting_depth", Some(0.0)),
                ("lint_errors", Some(0.0)),
                ("lint_per_loc", None),
                ("single_use_functions", Some(0.0)),
                ("trivial_wrappers", Some(0.0)),
                ("sloc", Some(0.0)),
            ]
        );
        assert_eq!(app_only.code_ratio(), Some(0.0));
        let tests_only =
            QualitySplit::from_rows(&[file("tests/test_a.py", 10.0, 1.0, 50.0, 0.0, 0.0)], &[]);
        assert_eq!(tests_only.code_ratio(), None);
        assert_eq!(tests_only.application.get("mi_mean"), None);
    }

    fn checkpoint_dir(run_dir: &Path, name: &str, order: u32) -> std::path::PathBuf {
        let cp = run_dir.join("p").join(name);
        std::fs::create_dir_all(cp.join("quality_analysis")).expect("mkdir");
        std::fs::write(
            cp.join("checkpoint.yaml"),
            format!("name: {name}\norder: {order}\n"),
        )
        .expect("checkpoint.yaml");
        cp
    }

    #[test]
    fn read_unit_splits_only_with_both_row_files_and_names_a_bad_line() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let cp = checkpoint_dir(tmp.path(), "checkpoint_1", 1);
        let read = || read_unit(tmp.path(), &["p".to_owned()], PassPolicy::Any, None);
        assert_eq!(read().expect("read")[0].checkpoints[0].split, None);

        std::fs::write(
            cp.join(FILES_FILE),
            "{\"file_path\":\"main.py\",\"loc\":10,\"lint_errors\":1,\"mi\":70,\"extra\":true}\n\n\
             {\"file_path\":\"tests/test_main.py\",\"loc\":5,\"mi\":null}\n",
        )
        .expect("files");
        assert_eq!(read().expect("read")[0].checkpoints[0].split, None);

        std::fs::write(
            cp.join(SYMBOLS_FILE),
            "{\"file_path\":\"main.py\",\"type\":\"function\",\"complexity\":3,\"max_nesting_depth\":1}\n",
        )
        .expect("symbols");
        let split = read().expect("read")[0].checkpoints[0]
            .split
            .clone()
            .expect("split");
        assert_eq!(split.application.get("sloc"), Some(10.0));
        assert_eq!(split.application.get("cc_max"), Some(3.0));
        assert_eq!(split.tests.get("sloc"), Some(5.0));
        assert_eq!(split.tests.get("mi_mean"), Some(0.0));

        std::fs::write(
            cp.join(FILES_FILE),
            "{\"file_path\":\"main.py\",\"loc\":10}\n{not json\n",
        )
        .expect("bad files");
        let e = read().expect_err("malformed line");
        assert!(
            e.contains(&cp.join(FILES_FILE).display().to_string()) && e.contains("line 2"),
            "{e}"
        );
    }

    #[test]
    fn scb_check_figures_match_by_problem_and_checkpoint() {
        let tmp = tempfile::tempdir().expect("tempdir");
        checkpoint_dir(tmp.path(), "checkpoint_1", 1);
        checkpoint_dir(tmp.path(), "checkpoint_2", 2);
        let read = || read_unit(tmp.path(), &["p".to_owned()], PassPolicy::Any, None);
        let scb = |r: &[ProblemOutput]| -> Vec<Option<ScbCheck>> {
            r[0].checkpoints.iter().map(|c| c.scb_check).collect()
        };
        assert_eq!(scb(&read().expect("read")), [None, None]);

        let results = tmp.path().join(CHECKPOINT_RESULTS_FILE);
        std::fs::write(
            &results,
            "{\"problem\":\"p\",\"checkpoint\":\"checkpoint_2\",\"erosion\":0.25,\
             \"verbosity\":0.1,\"cloned_pct\":0.05,\"state\":\"ran\"}\n\n\
             {\"problem\":\"q\",\"checkpoint\":\"checkpoint_1\",\"erosion\":9}\n\
             {\"problem\":\"p\",\"checkpoint\":\"checkpoint_1\",\"erosion\":0.5}\n",
        )
        .expect("results");
        assert_eq!(
            scb(&read().expect("read")),
            [
                Some(ScbCheck {
                    erosion: Some(0.5),
                    verbosity: None,
                    cloned_pct: None,
                }),
                Some(ScbCheck {
                    erosion: Some(0.25),
                    verbosity: Some(0.1),
                    cloned_pct: Some(0.05),
                }),
            ]
        );

        std::fs::write(&results, "{\"problem\":\"p\"}\n{not json\n").expect("bad results");
        let e = read().expect_err("malformed line");
        assert!(
            e.contains(&results.display().to_string()) && e.contains("line 2"),
            "{e}"
        );
    }

    /// Reads the run's only checkpoint.
    fn only(run_dir: &Path) -> CheckpointOutput {
        read_unit(run_dir, &["p".to_owned()], PassPolicy::Any, None)
            .expect("read")
            .remove(0)
            .checkpoints
            .remove(0)
    }

    #[test]
    fn a_non_finite_composite_is_absent_and_named() {
        let tmp = tempfile::tempdir().expect("tempdir");
        checkpoint_dir(tmp.path(), "checkpoint_1", 1);
        let read = |fields: &str| {
            std::fs::write(
                tmp.path().join(CHECKPOINT_RESULTS_FILE),
                format!("{{\"problem\":\"p\",\"checkpoint\":\"checkpoint_1\",{fields}}}\n"),
            )
            .expect("results");
            only(tmp.path())
        };
        let c = read(
            "\"delta.loc\":Infinity,\"delta.verbosity\":NaN,\"delta.churn_ratio\":-Infinity,\
             \"erosion\":Infinity,\"verbosity\":-Infinity,\"cloned_pct\":NaN",
        );
        assert_eq!(c.scb_check, Some(ScbCheck::default()));
        assert_eq!(
            c.left_out,
            ["scb_erosion", "scb_verbosity", "scb_cloned_pct"]
        );
        // A literal in a field the report does not use is not counted.
        let c = read("\"delta.loc\":Infinity,\"erosion\":0.5,\"verbosity\":null");
        assert_eq!(c.scb_check.map(|s| s.erosion), Some(Some(0.5)));
        assert_eq!(c.left_out, Vec::<String>::new());
    }

    #[test]
    fn a_non_finite_row_value_leaves_out_every_metric_computed_from_it() {
        // One application file and one test file, each with one function;
        // `(file, field, literal)` replaces a value of one of the rows.
        let read = |target: &str, field: &str, literal: &str| {
            let tmp = tempfile::tempdir().expect("tempdir");
            let cp = checkpoint_dir(tmp.path(), "checkpoint_1", 1);
            let row = |path: &str, fields: &[(&str, &str)]| {
                let fields: String = fields
                    .iter()
                    .map(|&(k, v)| {
                        let hit = path == target && k == field;
                        format!(",\"{k}\":{}", if hit { literal } else { v })
                    })
                    .collect();
                format!("{{\"file_path\":\"{path}\"{fields}}}\n")
            };
            let paths = ["main.py", "tests/test_main.py"];
            let files = paths.map(|p| {
                row(
                    p,
                    &[
                        ("loc", "10"),
                        ("total_lines", "20"),
                        ("lint_errors", "5"),
                        ("mi", "70"),
                    ],
                )
            });
            let symbols = paths.map(|p| {
                row(
                    p,
                    &[
                        ("type", "\"function\""),
                        ("complexity", "12"),
                        ("max_nesting_depth", "3"),
                    ],
                )
            });
            std::fs::write(cp.join(FILES_FILE), files.concat()).expect("files");
            std::fs::write(cp.join(SYMBOLS_FILE), symbols.concat()).expect("symbols");
            only(tmp.path())
        };
        let whole = read("", "", "");
        assert_eq!(whole.left_out, Vec::<String>::new());
        let whole = whole.split.expect("split");
        for (path, field, literal, lost) in [
            (
                "main.py",
                "complexity",
                "NaN",
                &["cc_high_count", "cc_max", "cc_mean"][..],
            ),
            (
                "main.py",
                "complexity",
                "-Infinity",
                &["cc_high_count", "cc_max", "cc_mean"],
            ),
            (
                "main.py",
                "max_nesting_depth",
                "NaN",
                &["max_nesting_depth"],
            ),
            ("main.py", "total_lines", "Infinity", &["lint_per_loc"]),
            ("main.py", "total_lines", "NaN", &["lint_per_loc"]),
            (
                "main.py",
                "lint_errors",
                "Infinity",
                &["lint_errors", "lint_per_loc"],
            ),
            ("main.py", "mi", "NaN", &["mi_mean"]),
            ("main.py", "loc", "Infinity", &["sloc"]),
            ("tests/test_main.py", "loc", "NaN", &["sloc"]),
        ] {
            let at = format!("{path} {field} {literal}");
            let c = read(path, field, literal);
            let prefix = if path == "main.py" { "app" } else { "tests" };
            let named: Vec<String> = lost.iter().map(|m| format!("{prefix}_{m}")).collect();
            assert_eq!(c.left_out, named, "{at}");
            let split = c.split.expect("split");
            let (hit, full, other, other_full) = if path == "main.py" {
                (
                    &split.application,
                    &whole.application,
                    &split.tests,
                    &whole.tests,
                )
            } else {
                (
                    &split.tests,
                    &whole.tests,
                    &split.application,
                    &whole.application,
                )
            };
            for e in EROSION {
                let want = full.get(e).filter(|_| !lost.contains(&e));
                assert_eq!(hit.get(e), want, "{at}: {e}");
            }
            assert_eq!(other, other_full, "{at}");
            let ratio = (field != "loc").then_some(1.0);
            assert_eq!(split.code_ratio(), ratio, "{at}");
        }
    }

    #[test]
    fn a_non_finite_snapshot_total_leaves_out_only_its_metrics() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let cp = checkpoint_dir(tmp.path(), "checkpoint_1", 1);
        for (mi_sum, total_lines, lost) in [
            ("Infinity", "50", "mi_mean"),
            ("80", "Infinity", "lint_per_loc"),
        ] {
            std::fs::write(
                cp.join(QUALITY_FILE),
                format!(
                    "{{\"file_count\":1,\"lines\":{{\"loc\":40,\"total_lines\":{total_lines}}},\
                     \"lint\":{{\"errors\":5}},\"functions\":{{\"cc_max\":9,\"cc_mean\":3}},\
                     \"complexity\":{{\"mi_sum\":{mi_sum}}},\
                     \"waste\":{{\"single_use_functions\":1,\"trivial_wrappers\":0}}}}"
                ),
            )
            .expect("quality");
            let c = only(tmp.path());
            assert_eq!(c.left_out, [lost]);
            let q = c.quality.expect("quality");
            let want = |key: &str, x: f64| (key != lost).then_some(x);
            assert_eq!(q.get("mi_mean"), want("mi_mean", 80.0));
            assert_eq!(q.get("lint_per_loc"), want("lint_per_loc", 0.1));
            assert_eq!(q.get("cc_mean"), Some(3.0));
            assert_eq!(q.get("sloc"), Some(40.0));
        }
    }

    #[test]
    fn a_non_finite_usage_figure_leaves_out_itself_and_the_stage_split() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let cp = checkpoint_dir(tmp.path(), "checkpoint_1", 1);
        let read = |elapsed: &str, cost: &str, output: &str| {
            std::fs::write(
                cp.join(INFERENCE_FILE),
                format!(
                    "{{\"elapsed\":{elapsed},\"usage\":{{\"cost\":{cost},\"steps\":3,\
                     \"net_tokens\":{{\"input\":1,\"output\":{output},\"cache_read\":3,\
                     \"cache_write\":4}}}}}}"
                ),
            )
            .expect("inference");
            only(tmp.path())
        };
        let tokens = Some(stages::Tokens {
            input: 1.0,
            output: 2.0,
            cache_read: 3.0,
            cache_write: 4.0,
        });
        let steps = Some(3.0);
        for (c, want, left_out, split) in [
            (
                read("9", "Infinity", "2"),
                (Some(9.0), None, tokens),
                &["cost_usd", "stages"][..],
                false,
            ),
            (
                read("9", "0.5", "NaN"),
                (Some(9.0), Some(0.5), None),
                &["tokens", "stages"],
                false,
            ),
            (
                read("-Infinity", "0.5", "2"),
                (None, Some(0.5), tokens),
                &["wall_clock_seconds"],
                true,
            ),
        ] {
            let i = c.inference.expect("inference");
            assert_eq!((i.elapsed, i.cost, i.tokens), want, "{left_out:?}");
            assert_eq!(i.steps, steps, "{left_out:?}");
            assert_eq!(c.left_out, left_out);
            assert_eq!(c.stages.is_some(), split, "{left_out:?}");
        }

        // The stream's own token totals are unaffected by `net_tokens`.
        std::fs::create_dir_all(cp.join("agent")).expect("agent dir");
        std::fs::write(
            cp.join(STREAM_FILE),
            r#"{"type":"result","modelUsage":{"m":{"inputTokens":1,"outputTokens":2,"cacheReadInputTokens":3,"cacheCreationInputTokens":4}}}"#,
        )
        .expect("stream");
        let c = read("9", "0.5", "NaN");
        assert_eq!(c.inference.expect("inference").tokens, tokens);
        assert_eq!(c.left_out, Vec::<String>::new());
        assert!(c.stages.is_some());
    }

    /// A checkpoint whose `test_outcomes` hold `(id, passed, regression)`;
    /// `None` is an unevaluated one.
    fn outcome_checkpoint(order: i64, tests: Option<&[(&str, bool, bool)]>) -> CheckpointOutput {
        let evaluated = tests.is_some();
        let tests = tests.unwrap_or(&[]);
        CheckpointOutput {
            name: format!("checkpoint_{order}"),
            order,
            passed: false,
            evaluated,
            strict_passed: false,
            quality: None,
            split: None,
            regression: None,
            test_outcomes: tests
                .iter()
                .map(|(id, p, _)| ((*id).to_owned(), *p))
                .collect(),
            regression_tests: tests
                .iter()
                .filter(|t| t.2)
                .map(|t| t.0.to_owned())
                .collect(),
            inference: None,
            usage_incomplete: false,
            cost_corrections: Vec::new(),
            scb_check: None,
            stages: None,
            cognitive: None,
            left_out: Vec::new(),
        }
    }

    fn track(checkpoints: Vec<CheckpointOutput>) -> RegressionTrack {
        regressions(&ProblemOutput {
            problem: "p".to_owned(),
            checkpoints,
        })
    }

    fn step(new: u64, open: u64) -> Option<RegressionStep> {
        Some(RegressionStep { new, open })
    }

    const T: &str = "checkpoint_1/test_t";

    #[test]
    fn a_persisting_regression_is_counted_once() {
        let t = track(vec![
            outcome_checkpoint(1, Some(&[(T, true, false)])),
            outcome_checkpoint(2, Some(&[(T, false, true)])),
            outcome_checkpoint(3, Some(&[(T, false, true)])),
            outcome_checkpoint(4, Some(&[(T, false, true)])),
        ]);
        assert_eq!(t.steps, [step(0, 0), step(1, 1), step(0, 1), step(0, 1)]);
        assert_eq!((t.onsets, t.persisting), (1, 1));
    }

    #[test]
    fn a_fixed_regression_closes_and_a_later_failure_is_a_new_one() {
        let fixed = vec![
            outcome_checkpoint(1, Some(&[(T, true, false)])),
            outcome_checkpoint(2, Some(&[(T, false, true)])),
            outcome_checkpoint(3, Some(&[(T, true, true)])),
        ];
        let t = track(fixed.clone());
        assert_eq!(t.steps, [step(0, 0), step(1, 1), step(0, 0)]);
        assert_eq!((t.onsets, t.persisting), (1, 0));

        let mut again = fixed;
        again.push(outcome_checkpoint(4, Some(&[(T, false, true)])));
        let t = track(again);
        assert_eq!(t.steps[3], step(1, 1));
        assert_eq!((t.onsets, t.persisting), (2, 1));
    }

    #[test]
    fn a_test_that_never_passed_is_no_regression() {
        let t = track(vec![
            outcome_checkpoint(1, Some(&[(T, false, false)])),
            outcome_checkpoint(2, Some(&[(T, false, true)])),
            outcome_checkpoint(3, Some(&[(T, false, true)])),
        ]);
        assert_eq!((t.onsets, t.persisting), (0, 0));
        assert_eq!(t.steps, [step(0, 0), step(0, 0), step(0, 0)]);
    }

    #[test]
    fn an_unevaluated_checkpoint_changes_no_outcome() {
        let t = track(vec![
            outcome_checkpoint(1, Some(&[(T, true, false)])),
            outcome_checkpoint(2, None),
            outcome_checkpoint(3, Some(&[(T, false, true)])),
        ]);
        assert_eq!(t.steps, [step(0, 0), None, step(1, 1)]);
        assert_eq!((t.onsets, t.persisting), (1, 1));
    }

    #[test]
    fn evaluation_tests_key_outcomes_by_origin_and_mark_regressions() {
        let eval: EvaluationJson = serde_json::from_str(
            r#"{"tests":{
                "checkpoint_1-Regression":{"passed":["a"],"failed":["b"],"skipped":["c"]},
                "checkpoint_2-Core":{"passed":["d"],"failed":[]}
              },
              "pass_counts":{"Core":1,"Regression":1},
              "total_counts":{"Core":1,"Regression":2}}"#,
        )
        .expect("evaluation");
        let (outcomes, regression) = eval.outcomes();
        assert_eq!(
            outcomes,
            BTreeMap::from([
                ("checkpoint_1/a".to_owned(), true),
                ("checkpoint_1/b".to_owned(), false),
                ("checkpoint_2/d".to_owned(), true),
            ])
        );
        assert_eq!(
            regression,
            BTreeSet::from(["checkpoint_1/a".to_owned(), "checkpoint_1/b".to_owned()])
        );
        assert_eq!(
            eval.regression(),
            Some(RegressionCounts {
                passed: 1,
                total: 2
            })
        );
    }
}
