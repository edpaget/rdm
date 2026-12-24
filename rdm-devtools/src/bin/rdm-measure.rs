//! `rdm-measure` — repository-only measurement tools (see
//! `rdm_devtools::measure`).
//!
//! ```text
//! rdm-measure lane-tokens [--since ISO] [--workflow NAME]... [--format text|json]
//!                         [--out PATH] [--root DIR]
//! rdm-measure refuter-severity [--root DIR] [--until ISO] [--format text|json]
//!                              [--check DOC | --audit DOC]
//!                              [--review-lib PATH] [--host-timeout-secs N]
//! rdm-measure mine-refuter-corpus [--root DIR] [--project-slug P]... [--until ISO]
//!                                 [--severity S]... [--limit N] [--min-group-size N]
//!                                 [--exclude-corpus PATH] [--out PATH] [--format jsonl|json]
//! rdm-measure mine-refuter-corpus --corpus precision --root DIR --rdm-bin PATH
//!                                 [--project-slug P]... [--exclude-project-slug P]...
//!                                 [--fallback-project SLUG_PREFIX=PROJECT]...
//!                                 [--until ISO] [--out PATH]
//! rdm-measure archive-transcripts [--from DIR] --to DIR [--exclude-project-slug P]...
//! rdm-measure refuter-agreement [--corpus PATH] [--tiers T,...] [--replicates N]
//!                               [--filter-class C]... [--filter-severity S]... [--only ID,...]
//!                               [--limit N] [--label S] [--out PATH] [--format text|json]
//!                               [--dry-run] [--claude-bin PATH] [--concurrency N]
//!                               [--score-only PATH] [--audit DOC [--audit-section S]]
//!                               [--shape per-finding|batched|both] [--batch-power]
//!                               [--min-batch-group N] [--allow-underpowered]
//!                               [--review-lib PATH] [--host-timeout-secs N]
//! rdm-measure label-refuter-corpus --corpus PATH [--out PATH]
//!     [--judge-model M] [--judge-effort E] [--fraction STRATUM=F]... [--calibration-size N]
//!     [--seed N] [--concurrency N] [--claude-bin PATH] [--work-dir DIR] [--dry-run]
//! rdm-measure label-refuter-corpus --report LABELS
//! rdm-measure replay-refuter-corpus --corpus PATH [--labels PATH] [--out PATH]
//!     --arm MODEL:EFFORT|preset:NAME --arm MODEL:EFFORT|preset:NAME [--replicates N]
//!     [--fraction CLASS=F]... [--below-floor F] [--seed N] [--max-items N]
//!     (--max-calls N | --dry-run | --report [--format markdown|json] [--bootstrap N])
//!     [--max-consecutive-failures N] [--concurrency N] [--claude-bin PATH]
//!     --rdm-bin PATH [--rdm-root DIR] [--review-lib PATH] [--work-dir DIR]
//! rdm-measure mine-estimate-corpus [--root DIR] [--project P] [--with-tokens]
//!                                   [--exclude-window FROM..TO]... [--exclusions PATH]
//!                                   [--out PATH]
//! rdm-measure estimate-eval prompts [--corpus PATH] [--split heldout|dev|all]
//!                                   [--estimator-lib PATH] [--out PATH]
//! rdm-measure estimate-eval rate --prompts PATH --rater-cmd CMD [--out PATH]
//!                                [--concurrency N]
//! rdm-measure estimate-eval score [--corpus PATH] --ratings PATH
//!                                 [--format json|markdown] [--tail N]
//! rdm-measure scbench run --out DIR [--manifest PATH] [--cache-dir DIR]
//!                         [--arms NAME,...] [--problems NAME,...] [--seeds N]
//!                         [--workers N] [--uv-bin PATH] [--docker-bin PATH] [--claude-bin PATH]
//!                         [--stop-grace-secs N] [--dry-run]
//! rdm-measure scbench run --resume DIR [--workers N] [--uv-bin PATH] [--docker-bin PATH]
//!                         [--claude-bin PATH] [--stop-grace-secs N] [--dry-run]
//! rdm-measure scbench ladder --out DIR --seeds N [--manifest PATH] [--cache-dir DIR]
//!                            [--problems NAME,...] [--workers N]
//!                            [--uv-bin PATH] [--docker-bin PATH] [--claude-bin PATH]
//!                            [--stop-grace-secs N] [--baseline NAME] [--dry-run]
//! rdm-measure scbench report --run DIR [--baseline NAME] [--save-baseline NAME]
//!                            [--lift-against ARM] [--format markdown|json]
//! rdm-measure scbench rescore --run DIR [--cache-dir DIR] [--uv-bin PATH]
//!                             [--docker-bin PATH] [--stop-grace-secs N] [--dry-run]
//! rdm-measure scbench power [--effect X --variance V [--seed-variance W]]
//!                           [--token-difference T --token-variance V
//!                            [--token-seed-variance W]]
//!                           [--seeds N,...] [--format markdown|json]
//! rdm-measure scbench image build [--manifest PATH] [--cache-dir DIR]
//!                                 [--docker-bin PATH] [--uv-bin PATH]
//! rdm-measure scbench image check [--manifest PATH] [--cache-dir DIR]
//!                                 [--docker-bin PATH]
//! rdm-measure task-page --rdm-bin PATH [--tasks N] [--backlinks N] [--requests N]
//! rdm-measure history-index [--commits N] [--documents N] [--updates N]
//! ```
//!
//! COST WARNING: `refuter-agreement` with `--tiers` and without `--dry-run`
//! dispatches paid agents (items x tiers x replicates) through `claude -p`.
//!
//! COST WARNING: `label-refuter-corpus` without `--dry-run` or `--report`
//! dispatches one paid judge agent per judged corpus item through
//! `claude -p`; run `--dry-run` first to see the call count, and narrow it
//! with `--fraction` and `--calibration-size`.
//!
//! COST WARNING: `replay-refuter-corpus` with `--max-calls N` dispatches up
//! to N paid refuter agents through `claude -p` (the full plan is items x 2
//! arms x replicates); a run needs `--max-calls`, so a bare command never
//! starts the whole corpus. Run `--dry-run` first: it prints the planned,
//! done and pending calls and projects the pending tokens from the replay
//! file's measured calls. `--report` dispatches nothing. `--max-items N`
//! caps the sample, for a run, a dry run and a report alike, at whole
//! reviews in replay order once it holds at least N items.
//!
//! COST WARNING: `estimate-eval rate` runs the `--rater-cmd` it is given
//! once per prompt; with a `claude -p` command that is one paid call each.
//!
//! COST WARNING: `scbench run` without `--dry-run` runs paid Claude Code
//! agents in Docker (arms x seeds x problems x checkpoints). So does
//! `scbench ladder` without `--dry-run`, over every manifest arm; its
//! `--dry-run` prints the projected run count. See docs/scbench-benchmark.md.
//!
//! Stop a `scbench run` or `ladder` with Ctrl-C or `kill -INT`/`-TERM` on
//! its pid: it forwards the signal to `slop-code`, removes the containers it
//! started and exits 1 naming the unit (bench/scbench/README.md).
//! `scbench run --resume DIR` continues it in place from its run record;
//! like a run, it is paid unless `--dry-run`, which lists each unit's action
//! and the checkpoints left.
//!
//! `scbench image build` makes no paid call but is slow: it runs a release
//! build of rdm and builds SCBench's base and agent images.
//!
//! `scbench rescore` makes no model call: it re-runs SCBench's Docker
//! graders over a copy of each unit whose checkpoints hit the dependency trap
//! (bench/scbench/README.md); `--dry-run` prints what it would re-score.
//!
//! Run through Cargo from the checkout:
//! `cargo run -q -p rdm-devtools --bin rdm-measure -- <subcommand> ...`.
//! Argument errors exit 1 and `--help` exits 0. Nothing reads the real
//! `~/.claude/projects` unless `--root` (or `archive-transcripts`' `--from`)
//! is omitted.

use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use clap::{Parser, Subcommand, ValueEnum};
use rdm_devtools::measure::args::{
    self, comma_split, flag_value, int_at_least_two, parse_or_exit, positive_int,
};
use rdm_devtools::measure::estimate_history::{
    self, corpus as est_corpus, miner as est_miner, prompt as est_prompt, rate as est_rate,
    report as est_report, score as est_score,
};
use rdm_devtools::measure::refuter_agreement::dispatch::Profile;
use rdm_devtools::measure::refuter_agreement::{
    self, RunnerOptions, Shape, labels, miner, precision, replay,
};
use rdm_devtools::measure::refuter_severity::{
    self, INSTRUMENT, InstrumentReport, MeasureOptions, doc, render,
};
use rdm_devtools::measure::review_rules::{
    DEFAULT_HOST_TIMEOUT, NodeReviewRules, checkout_root, default_review_lib,
};
use rdm_devtools::measure::sidecar::{RunFilters, default_projects_root};
use rdm_devtools::measure::{archive, history_index, jsdate, lane_tokens, scbench, task_page};

#[derive(Parser)]
#[command(
    name = "rdm-measure",
    about = "Token, refuter and SCBench measurement tools (repository-only; not part of the rdm release)",
    args_override_self = true
)]
struct Cli {
    #[command(subcommand)]
    command: Cmd,
}

#[derive(Clone, Copy, ValueEnum, PartialEq, Eq)]
enum TextOrJson {
    Text,
    Json,
}

#[derive(Subcommand)]
enum Cmd {
    /// Token usage across Workflow runs by token class, grouped by agent class,
    /// label, model and workflow, with the never-reconciled sidecar discrepancy.
    LaneTokens(LaneTokensArgs),
    /// Refuter spend by graded finding severity, the review fan-out
    /// distributions and the determining-finding rank (needs Node, except
    /// --audit).
    RefuterSeverity(RefuterSeverityArgs),
    /// Mine historical refuter findings verbatim from agent transcripts as
    /// candidate corpus records (groundTruth: null; no JavaScript runtime).
    MineRefuterCorpus(MineArgs),
    /// Copy every session holding Workflow runs from a projects root into an
    /// add-only archive root (never rewriting or removing an archived file),
    /// keeping the project-slug layout so the archive is a valid --root.
    ArchiveTranscripts(ArchiveArgs),
    /// Replay the adjudicated corpus through the real refutePrompt on model
    /// tiers and score FN/FP separately. COST WARNING: a run with --tiers and
    /// without --dry-run dispatches paid agents.
    RefuterAgreement(AgreementArgs),
    /// Label the refuter-precision corpus with a stronger judge (one blind
    /// binary verdict per refuted or undispositioned survived finding),
    /// calibrated on the `addressed` findings; or print a labels file's
    /// report. COST WARNING: a run without --dry-run or --report dispatches
    /// one paid agent per judged item.
    LabelRefuterCorpus(LabelArgs),
    /// Replay the refuter-precision corpus through the refuter at two
    /// {model, effort} profiles with replicates, pinned to each item's
    /// recorded context, and score the paired decisions (needs Node). COST
    /// WARNING: a run with --max-calls N dispatches up to N paid agents.
    ReplayRefuterCorpus(ReplayArgs),
    /// Mine every finished phase and task of a plan repo (read through
    /// rdm-core) into the estimator-history corpus: pre-dispatch body,
    /// recorded difficulty and outcome. No model call.
    MineEstimateCorpus(MineEstimateArgs),
    /// Evaluate a candidate estimator prompt against the corpus:
    /// `prompts` (no spend), `rate` (COST: runs --rater-cmd per prompt),
    /// `score` (pure).
    EstimateEval(EstimateEvalArgs),
    /// Drive SlopCodeBench from the pinned manifest in bench/scbench/.
    /// COST WARNING: `scbench run` without --dry-run runs paid Claude Code
    /// agents in Docker (arms x seeds x problems x checkpoints).
    Scbench(ScbenchArgs),
    /// How long `rdm serve` takes to answer a task's page, first and
    /// afterwards, over a temporary plan repo. No model call; nothing of
    /// yours is read or written.
    TaskPage(TaskPageArgs),
    /// How long the index of last commits takes to read a plan repo's history
    /// the first time and after each new commit, over a made-up history in a
    /// temporary git repo. No model call; nothing of yours is read or
    /// written.
    HistoryIndex(HistoryIndexArgs),
}

#[derive(clap::Args)]
struct TaskPageArgs {
    /// The `rdm` binary to serve with; a release build for figures worth
    /// keeping.
    #[arg(long, value_name = "PATH", value_parser = flag_value)]
    rdm_bin: String,
    /// How many tasks the project has.
    #[arg(long, value_name = "N", value_parser = positive_int, default_value = "5000")]
    tasks: u64,
    /// How many of them link to the task whose page is requested.
    #[arg(long, value_name = "N", value_parser = positive_int, default_value = "20")]
    backlinks: u64,
    /// How many requests to make for the page as HTML, and again as HAL.
    #[arg(long, value_name = "N", value_parser = int_at_least_two, default_value = "50")]
    requests: u64,
}

#[derive(clap::Args)]
struct HistoryIndexArgs {
    /// How many commits the history has before the first walk.
    #[arg(long, value_name = "N", value_parser = positive_int, default_value = "30000")]
    commits: u64,
    /// How many documents the history makes and edits; fewer than its
    /// commits.
    #[arg(long, value_name = "N", value_parser = positive_int, default_value = "2000")]
    documents: u64,
    /// How many commits are made after the first walk, with a timed read
    /// after each.
    #[arg(long, value_name = "N", value_parser = positive_int, default_value = "20")]
    updates: u64,
}

#[derive(clap::Args)]
struct LabelArgs {
    /// The schema-2 refuter-precision corpus (mine-refuter-corpus --corpus
    /// precision).
    #[arg(long, value_name = "PATH", value_parser = flag_value, required_unless_present = "report")]
    corpus: Option<String>,
    /// The labels file (default: the corpus path with `.jsonl` replaced by
    /// `.labels.jsonl`). Local only; never commit it.
    #[arg(long, value_name = "PATH", value_parser = flag_value)]
    out: Option<String>,
    /// The judge's model (a tier alias or a claude-* id).
    #[arg(long, value_name = "M", value_parser = flag_value, default_value = labels::DEFAULT_JUDGE_MODEL)]
    judge_model: String,
    /// The judge's effort (low|medium|high|xhigh|max).
    #[arg(long, value_name = "E", value_parser = flag_value, default_value = labels::DEFAULT_JUDGE_EFFORT)]
    judge_effort: String,
    /// A label stratum's sampling fraction (code:refuted, code:survived,
    /// plan:refuted, plan:survived; F in [0, 1]; default 1); repeatable.
    #[arg(long, value_name = "STRATUM=F", value_parser = flag_value)]
    fraction: Vec<String>,
    /// Items sampled per calibration stratum (default: every item).
    #[arg(long, value_name = "N", value_parser = positive_int)]
    calibration_size: Option<u64>,
    /// The seed of every sampling and answer-order draw.
    #[arg(long, value_name = "N", value_parser = args::safe_non_negative_int, default_value = "0")]
    seed: u64,
    /// Judge N items at a time (output order is unaffected).
    #[arg(long, value_name = "N", value_parser = positive_int, default_value = "4")]
    concurrency: u64,
    /// The `claude` executable to dispatch through.
    #[arg(long, value_name = "PATH", value_parser = flag_value, default_value = "claude")]
    claude_bin: String,
    /// Where pinned checkouts are extracted (default: the system temp dir).
    #[arg(long, value_name = "DIR", value_parser = flag_value)]
    work_dir: Option<String>,
    /// Print the selection and the call count; extract and dispatch nothing.
    #[arg(long)]
    dry_run: bool,
    /// Print the Markdown report of this labels file; dispatch nothing.
    #[arg(long, value_name = "LABELS", value_parser = flag_value, conflicts_with_all = ["corpus", "dry_run"])]
    report: Option<String>,
}

#[derive(clap::Args)]
struct ReplayArgs {
    /// The schema-2 refuter-precision corpus.
    #[arg(long, value_name = "PATH", value_parser = flag_value)]
    corpus: String,
    /// The labels file (default: the corpus path with `.jsonl` replaced by
    /// `.labels.jsonl`, when it exists).
    #[arg(long, value_name = "PATH", value_parser = flag_value)]
    labels: Option<String>,
    /// The replay file, appended to and resumed (default: the corpus path
    /// with `.jsonl` replaced by `.replay.jsonl`). Local only; never commit
    /// it.
    #[arg(long, value_name = "PATH", value_parser = flag_value)]
    out: Option<String>,
    /// An arm: MODEL:EFFORT (a tier alias or claude-* id, and
    /// low|medium|high|xhigh|max), or preset:NAME resolved through
    /// `rdm model resolve review-verify` (preset:none for no preset). Give
    /// exactly two; the first is the baseline A.
    #[arg(long = "arm", value_name = "MODEL:EFFORT|preset:NAME", value_parser = flag_value)]
    arm: Vec<String>,
    /// Replicates per item and arm (at least 3).
    #[arg(long, value_name = "N", value_parser = args::safe_non_negative_int, default_value = "3")]
    replicates: u64,
    /// A class's replay fraction, MODE:CLASS=F with MODE code|plan and CLASS
    /// addressed|refuted|survived|wont-fix|unlabelled (default 1); repeatable.
    #[arg(long, value_name = "CLASS=F", value_parser = flag_value)]
    fraction: Vec<String>,
    /// Multiplies the fraction of an item below the finder-confidence floor.
    #[arg(long, value_name = "F", default_value = "1")]
    below_floor: f64,
    /// The seed of every selection, order and bootstrap draw.
    #[arg(long, value_name = "N", value_parser = args::safe_non_negative_int, default_value = "0")]
    seed: u64,
    /// Cap the sample at whole reviews, in replay order, once it holds at
    /// least N items (the same for a run, --dry-run and --report).
    #[arg(long, value_name = "N", value_parser = positive_int)]
    max_items: Option<u64>,
    /// The most paid calls this invocation may dispatch (required for a run).
    #[arg(long, value_name = "N", value_parser = positive_int, conflicts_with_all = ["dry_run", "report"])]
    max_calls: Option<u64>,
    /// Print the planned, done and pending calls; dispatch nothing.
    #[arg(long, conflicts_with = "report")]
    dry_run: bool,
    /// Print the report of the replay file; dispatch nothing.
    #[arg(long)]
    report: bool,
    /// The report format.
    #[arg(long, value_enum, default_value = "markdown")]
    format: MarkdownOrJson,
    /// Cluster-bootstrap resamples for the report.
    #[arg(long, value_name = "N", value_parser = positive_int, default_value = "2000")]
    bootstrap: u64,
    /// Stop starting calls after this many failed calls in a row (exit 3).
    #[arg(long, value_name = "N", value_parser = positive_int, default_value = "8")]
    max_consecutive_failures: u64,
    /// Calls in flight at once.
    #[arg(long, value_name = "N", value_parser = positive_int, default_value = "4")]
    concurrency: u64,
    /// The `claude` executable to dispatch through.
    #[arg(long, value_name = "PATH", value_parser = flag_value, default_value = "claude")]
    claude_bin: String,
    /// The rdm build every pinned `show` and `review show` runs through.
    #[arg(long, value_name = "PATH", value_parser = flag_value)]
    rdm_bin: String,
    /// The plan repo (default: $RDM_ROOT).
    #[arg(long, value_name = "DIR", value_parser = flag_value)]
    rdm_root: Option<String>,
    /// Canonical review.mjs the prompt, schema and floor come from.
    #[arg(long, value_name = "PATH", value_parser = flag_value)]
    review_lib: Option<String>,
    /// Review host deadline in seconds.
    #[arg(long, value_name = "N", value_parser = positive_int)]
    host_timeout_secs: Option<u64>,
    /// Where clones and source reports live (default: the replay file's
    /// path with `.jsonl` replaced by `.work`).
    #[arg(long, value_name = "DIR", value_parser = flag_value)]
    work_dir: Option<String>,
}

#[derive(clap::Args)]
struct MineEstimateArgs {
    /// The plan repo (default: $RDM_ROOT).
    #[arg(long, value_name = "DIR", value_parser = flag_value)]
    root: Option<String>,
    /// The project to mine (default: $RDM_PROJECT, else `rdm`).
    #[arg(long, value_name = "P", value_parser = flag_value)]
    project: Option<String>,
    /// Join run records to Claude Code transcripts for token counts.
    #[arg(long)]
    with_tokens: bool,
    /// Exclude items dispatched in FROM..TO (RFC 3339); repeatable.
    #[arg(long, value_name = "FROM..TO", value_parser = flag_value)]
    exclude_window: Vec<String>,
    /// A JSON list of {from, to, reason, citation} windows to exclude
    /// (the checked-in one is tests/fixtures/estimate-history/exclusions.json).
    #[arg(long, value_name = "PATH", value_parser = flag_value)]
    exclusions: Option<String>,
    /// Write the corpus JSONL here instead of stdout.
    #[arg(long, value_name = "PATH", value_parser = flag_value)]
    out: Option<String>,
}

#[derive(clap::Args)]
struct EstimateEvalArgs {
    #[command(subcommand)]
    command: EstimateEvalCmd,
}

#[derive(Clone, Copy, ValueEnum, PartialEq, Eq)]
enum SplitArg {
    Heldout,
    Dev,
    All,
}

#[derive(Clone, Copy, ValueEnum, PartialEq, Eq)]
enum JsonOrMarkdown {
    Json,
    Markdown,
}

#[derive(Subcommand)]
enum EstimateEvalCmd {
    /// Build each corpus item's estimator prompt with the estimator module's
    /// own buildEstimatorPrompt (needs Node). Spends nothing.
    Prompts(EstPromptsArgs),
    /// Pipe each prompt into --rater-cmd, blind (empty cwd, no RDM_ROOT /
    /// RDM_PROJECT), and record the difficulty it answers. COST WARNING: a
    /// `claude -p` rater command is one paid call per prompt.
    Rate(EstRateArgs),
    /// Score ratings against the corpus per era: Spearman rho against the
    /// burden (and tokens), the historical reference, and the misrated tails.
    Score(EstScoreArgs),
}

#[derive(clap::Args)]
struct EstPromptsArgs {
    /// Corpus JSONL (default: the checked-in frozen corpus).
    #[arg(long, value_name = "PATH", value_parser = flag_value)]
    corpus: Option<String>,
    /// Which split to emit.
    #[arg(long, value_enum, default_value = "heldout")]
    split: SplitArg,
    /// The estimator module (default: <checkout>/.claude/workflows/lib/estimate.mjs).
    #[arg(long, value_name = "PATH", value_parser = flag_value)]
    estimator_lib: Option<String>,
    /// Write the prompts JSONL here instead of stdout.
    #[arg(long, value_name = "PATH", value_parser = flag_value)]
    out: Option<String>,
    /// Overall deadline for the Node host.
    #[arg(long, value_name = "N", value_parser = positive_int)]
    host_timeout_secs: Option<u64>,
}

#[derive(clap::Args)]
struct EstRateArgs {
    /// Prompts JSONL from `estimate-eval prompts`.
    #[arg(long, value_name = "PATH", value_parser = flag_value)]
    prompts: String,
    /// The rater shell command; each prompt arrives on its stdin. Required,
    /// with no default, so nothing is ever rated by accident.
    #[arg(long, value_name = "CMD", value_parser = flag_value)]
    rater_cmd: String,
    /// Write the ratings JSONL here instead of stdout.
    #[arg(long, value_name = "PATH", value_parser = flag_value)]
    out: Option<String>,
    /// Parallel ratings.
    #[arg(long, value_name = "N", value_parser = positive_int, default_value = "4")]
    concurrency: u64,
}

#[derive(clap::Args)]
struct EstScoreArgs {
    /// Corpus JSONL (default: the checked-in frozen corpus).
    #[arg(long, value_name = "PATH", value_parser = flag_value)]
    corpus: Option<String>,
    /// Ratings JSONL from `estimate-eval rate`.
    #[arg(long, value_name = "PATH", value_parser = flag_value)]
    ratings: String,
    /// Output format.
    #[arg(long, value_enum, default_value = "json")]
    format: JsonOrMarkdown,
    /// Cap on each misrated tail.
    #[arg(long, value_name = "N", value_parser = positive_int, default_value = "10")]
    tail: u64,
}

#[derive(clap::Args)]
struct ScbenchArgs {
    #[command(subcommand)]
    command: ScbenchCmd,
}

#[derive(Subcommand)]
enum ScbenchCmd {
    /// Run the selected manifest arms (default every arm) once per seed (one
    /// `slop-code run` and one `slop-code eval` each). COST WARNING: without
    /// --dry-run this runs paid Claude Code agents in Docker (arms x seeds x
    /// problems x checkpoints). --resume DIR continues a stopped run in place
    /// from its run record, paying only for what is left.
    Run(ScbenchRunArgs),
    /// The one trigger: a preflight (credential, uv, the Docker daemon, the
    /// rdm image check) that fails before any spend, then `run` over every
    /// manifest arm with --seeds, then `report`. COST WARNING: without
    /// --dry-run this runs paid Claude Code agents in Docker (arms x seeds x
    /// problems x checkpoints); --dry-run prints the projection and spawns
    /// nothing.
    Ladder(ScbenchLadderArgs),
    /// Report a run per arm (pass rate, erosion, cost, tokens, wall-clock,
    /// lane failures) with seed-bootstrap confidence intervals and every rdm
    /// arm against every control arm; save or compare a baseline. Writes
    /// <run>/rdm-scbench-report.{json,md}; never gates. No paid call.
    Report(ScbenchReportArgs),
    /// Re-score an existing run's dependency-trapped checkpoints: copy each
    /// affected unit's output to <arm>/seed-<n>/rescored/, remove the
    /// trapping pyproject.toml from the trapped snapshots only, and run the
    /// unit's own `slop-code eval` there. Never touches the official output
    /// or score. Runs SCBench's Docker graders; no model call.
    Rescore(ScbenchRescoreArgs),
    /// Build or smoke-check the rdm-equipped agent image that arms with
    /// `image = "rdm"` run in. No paid call.
    Image(ScbenchImageArgs),
    /// The dry-run projection: how many problems and seeds a paired slope
    /// or token difference needs at 80% power (two-sided α = 0.05, normal
    /// approximation). Reads no run, makes no call.
    Power(ScbenchPowerArgs),
}

#[derive(clap::Args)]
#[command(group(
    clap::ArgGroup::new("target")
        .required(true)
        .multiple(true)
        .args(["effect", "token_difference"])
))]
struct ScbenchPowerArgs {
    /// The per-checkpoint slope difference to detect.
    #[arg(
        long,
        value_name = "X",
        requires = "variance",
        allow_negative_numbers = true
    )]
    effect: Option<f64>,
    /// The between-problem variance of the true slope difference (the
    /// report's paired `between_problem_variance`).
    #[arg(
        long,
        value_name = "V",
        requires = "effect",
        allow_negative_numbers = true
    )]
    variance: Option<f64>,
    /// The seed variance of a one-seed paired slope difference (the report's
    /// paired `seed_variance`; default 0, so seeds buy nothing).
    #[arg(
        long,
        value_name = "W",
        requires = "effect",
        allow_negative_numbers = true
    )]
    seed_variance: Option<f64>,
    /// The per-problem token difference to detect.
    #[arg(
        long,
        value_name = "T",
        requires = "token_variance",
        allow_negative_numbers = true
    )]
    token_difference: Option<f64>,
    /// The between-problem variance of the true token difference.
    #[arg(
        long,
        value_name = "V",
        requires = "token_difference",
        allow_negative_numbers = true
    )]
    token_variance: Option<f64>,
    /// The seed variance of a one-seed paired token difference (default 0).
    #[arg(
        long,
        value_name = "W",
        requires = "token_difference",
        allow_negative_numbers = true
    )]
    token_seed_variance: Option<f64>,
    /// The seed counts per arm to project.
    #[arg(
        long,
        value_name = "N,...",
        value_delimiter = ',',
        default_value = "1,2,3,5"
    )]
    seeds: Vec<u64>,
    /// What to print.
    #[arg(long, value_enum, default_value = "markdown")]
    format: MarkdownOrJson,
}

#[derive(clap::Args)]
struct ScbenchLadderArgs {
    /// The pinned manifest (default: the checkout's bench/scbench/manifest.toml).
    #[arg(long, value_name = "PATH", value_parser = flag_value)]
    manifest: Option<String>,
    /// Where the pinned checkouts are kept (default: the checkout's
    /// bench/scbench/cache).
    #[arg(long, value_name = "DIR", value_parser = flag_value)]
    cache_dir: Option<String>,
    /// The run's output directory; must be missing or empty.
    #[arg(long, value_name = "DIR", value_parser = flag_value)]
    out: String,
    /// How many seeds every arm runs with (seeds 1..=N). Required: it is the
    /// run's cost choice.
    #[arg(long, value_name = "N", value_parser = positive_int)]
    seeds: u64,
    /// The problems to run, a subset of the manifest's `[problems] subset`;
    /// repeatable and comma-separated (default: every subset problem). An
    /// unknown name is refused before anything runs.
    #[arg(long, value_name = "NAME", value_parser = flag_value)]
    problems: Vec<String>,
    /// How many of one unit's problems SCBench runs at once (`slop-code run
    /// --num-workers`); units (arm x seed) still run one after another.
    #[arg(long, value_name = "N", value_parser = positive_int, default_value = "1")]
    workers: u64,
    /// The `uv` executable.
    #[arg(long, value_name = "PATH", value_parser = flag_value, default_value = "uv")]
    uv_bin: String,
    /// The `docker` executable.
    #[arg(long, value_name = "PATH", value_parser = flag_value, default_value = "docker")]
    docker_bin: String,
    /// The host `claude` executable (version probe only).
    #[arg(long, value_name = "PATH", value_parser = flag_value, default_value = "claude")]
    claude_bin: String,
    /// How long a stopped run waits for slop-code to exit after forwarding
    /// SIGINT/SIGTERM/SIGHUP to it, before killing its process group (0 kills
    /// it at once).
    #[arg(long, value_name = "N", default_value = "10")]
    stop_grace_secs: u64,
    /// Render the report beside this saved baseline.
    #[arg(long, value_name = "NAME", value_parser = flag_value)]
    baseline: Option<String>,
    /// Print the projection, the preflight and the plan as JSON; spawn
    /// nothing and create nothing.
    #[arg(long)]
    dry_run: bool,
}

#[derive(Clone, Copy, ValueEnum, PartialEq, Eq)]
enum MarkdownOrJson {
    Markdown,
    Json,
}

#[derive(clap::Args)]
struct ScbenchReportArgs {
    /// The run directory (`scbench run --out`), holding rdm-scbench-run.json.
    #[arg(long, value_name = "DIR", value_parser = flag_value)]
    run: String,
    /// Render the run beside this saved baseline (bench/scbench/baselines/NAME.json
    /// beside the run's manifest) and flag any differing non-rdm pin.
    #[arg(long, value_name = "NAME", value_parser = flag_value)]
    baseline: Option<String>,
    /// Save the run as baseline NAME with its six pins; refused when NAME
    /// already exists.
    #[arg(long, value_name = "NAME", value_parser = flag_value)]
    save_baseline: Option<String>,
    /// Price every arm's quality lift against arm ARM of this same run
    /// (default just-solve, skipped when the run has none). Unlike
    /// --baseline, which compares with a saved run file, this names an arm.
    #[arg(long, value_name = "ARM", value_parser = flag_value)]
    lift_against: Option<String>,
    /// What to print (both are always written).
    #[arg(long, value_enum, default_value = "markdown")]
    format: MarkdownOrJson,
}

#[derive(clap::Args)]
struct ScbenchRescoreArgs {
    /// The run directory (`scbench run --out`), holding rdm-scbench-run.json.
    #[arg(long, value_name = "DIR", value_parser = flag_value)]
    run: String,
    /// Where the run's pinned checkouts are kept (default: the checkout's
    /// bench/scbench/cache).
    #[arg(long, value_name = "DIR", value_parser = flag_value)]
    cache_dir: Option<String>,
    /// The `uv` executable.
    #[arg(long, value_name = "PATH", value_parser = flag_value, default_value = "uv")]
    uv_bin: String,
    /// The `docker` executable (removes a stopped eval's containers).
    #[arg(long, value_name = "PATH", value_parser = flag_value, default_value = "docker")]
    docker_bin: String,
    /// How long a stopped eval waits for slop-code to exit after forwarding
    /// SIGINT/SIGTERM/SIGHUP to it, before killing its process group.
    #[arg(long, value_name = "N", default_value = "10")]
    stop_grace_secs: u64,
    /// Print the units and their eval commands as JSON; spawn nothing and
    /// create nothing.
    #[arg(long)]
    dry_run: bool,
}

#[derive(clap::Args)]
struct ScbenchImageArgs {
    #[command(subcommand)]
    command: ScbenchImageCmd,
}

#[derive(Subcommand)]
enum ScbenchImageCmd {
    /// Build the payload image from the checkout under test (refused when it
    /// is dirty), then SCBench's agent image from it. Slow: a release build of
    /// rdm plus SCBench's base image.
    Build(ScbenchImageBuildArgs),
    /// Check the agent image: its recorded rdm SHA is the checkout's HEAD,
    /// `rdm --version` runs, and Claude Code lists the rdm plugin's skills.
    Check(ScbenchImageCommonArgs),
}

#[derive(clap::Args)]
struct ScbenchImageCommonArgs {
    /// The pinned manifest (default: the checkout's bench/scbench/manifest.toml).
    #[arg(long, value_name = "PATH", value_parser = flag_value)]
    manifest: Option<String>,
    /// Where the pinned SCBench checkout and generated image files are kept
    /// (default: the checkout's bench/scbench/cache).
    #[arg(long, value_name = "DIR", value_parser = flag_value)]
    cache_dir: Option<String>,
    /// The `docker` executable.
    #[arg(long, value_name = "PATH", value_parser = flag_value, default_value = "docker")]
    docker_bin: String,
}

#[derive(clap::Args)]
struct ScbenchImageBuildArgs {
    #[command(flatten)]
    common: ScbenchImageCommonArgs,
    /// The `uv` executable.
    #[arg(long, value_name = "PATH", value_parser = flag_value, default_value = "uv")]
    uv_bin: String,
}

#[derive(clap::Args)]
struct ScbenchRunArgs {
    /// Continue the stopped run in DIR (an earlier run's --out) in place:
    /// finished units are skipped, cut-off ones continue through
    /// `slop-code run --resume`, never-started ones run. The run record
    /// supplies the manifest, cache, arms, problems, seeds and rdm SHA, so
    /// --out, --manifest, --cache-dir, --arms, --problems and --seeds are
    /// refused with it.
    #[arg(long, value_name = "DIR", value_parser = flag_value)]
    resume: Option<String>,
    /// The pinned manifest (default: the checkout's bench/scbench/manifest.toml).
    #[arg(long, value_name = "PATH", value_parser = flag_value, conflicts_with = "resume")]
    manifest: Option<String>,
    /// Where the pinned checkouts are kept (default: the checkout's
    /// bench/scbench/cache).
    #[arg(long, value_name = "DIR", value_parser = flag_value, conflicts_with = "resume")]
    cache_dir: Option<String>,
    /// The run's output directory; must be missing or empty.
    #[arg(
        long,
        value_name = "DIR",
        value_parser = flag_value,
        required_unless_present = "resume",
        conflicts_with = "resume"
    )]
    out: Option<String>,
    /// The manifest arms to run; repeatable and comma-separated (default:
    /// every arm not marked `opt_in`). They always run in manifest order.
    #[arg(long, value_name = "NAME", value_parser = flag_value, conflicts_with = "resume")]
    arms: Vec<String>,
    /// The problems to run, a subset of the manifest's `[problems] subset`;
    /// repeatable and comma-separated (default: every subset problem). An
    /// unknown name is refused before anything runs.
    #[arg(long, value_name = "NAME", value_parser = flag_value, conflicts_with = "resume")]
    problems: Vec<String>,
    /// How many seeds each arm runs with (seeds 1..=N).
    #[arg(
        long,
        value_name = "N",
        value_parser = positive_int,
        default_value = "1",
        conflicts_with = "resume"
    )]
    seeds: u64,
    /// How many of one unit's problems SCBench runs at once (`slop-code run
    /// --num-workers`); units (arm x seed) still run one after another.
    /// Default 1; with --resume, the run's own.
    #[arg(long, value_name = "N", value_parser = positive_int)]
    workers: Option<u64>,
    /// The `uv` executable.
    #[arg(long, value_name = "PATH", value_parser = flag_value, default_value = "uv")]
    uv_bin: String,
    /// The `docker` executable.
    #[arg(long, value_name = "PATH", value_parser = flag_value, default_value = "docker")]
    docker_bin: String,
    /// The host `claude` executable (version probe only).
    #[arg(long, value_name = "PATH", value_parser = flag_value, default_value = "claude")]
    claude_bin: String,
    /// How long a stopped run waits for slop-code to exit after forwarding
    /// SIGINT/SIGTERM/SIGHUP to it, before killing its process group (0 kills
    /// it at once).
    #[arg(long, value_name = "N", default_value = "10")]
    stop_grace_secs: u64,
    /// Print the plan as JSON; spawn nothing and create nothing.
    #[arg(long)]
    dry_run: bool,
}

#[derive(Clone, Copy, ValueEnum, PartialEq, Eq)]
enum JsonlOrJson {
    Jsonl,
    Json,
}

#[derive(Clone, Copy, ValueEnum, PartialEq, Eq)]
enum MineCorpus {
    /// Candidate findings for the refuter-agreement instrument.
    Agreement,
    /// Every project's code- and plan-mode refute records joined to their
    /// reviews, excerpts or documents, and dispositions.
    Precision,
}

#[derive(clap::Args)]
struct ArchiveArgs {
    /// The projects root to archive (default: ~/.claude/projects).
    #[arg(long, value_name = "DIR", value_parser = flag_value)]
    from: Option<String>,
    /// The archive root (created if absent; must not overlap --from).
    #[arg(long, value_name = "DIR", value_parser = flag_value)]
    to: String,
    /// Skip project slugs starting with this prefix (their --worktrees-
    /// slugs too), and sessions whose runs record a source checkout that
    /// slugifies to it; repeatable and comma-separated.
    #[arg(long, value_name = "PREFIX", value_parser = flag_value, allow_hyphen_values = true)]
    exclude_project_slug: Vec<String>,
}

#[derive(clap::Args)]
struct MineArgs {
    /// Which corpus to mine.
    #[arg(long, value_enum, default_value = "agreement")]
    corpus: MineCorpus,
    /// The `rdm` executable reviews and documents are read through
    /// (precision only; required there).
    #[arg(long, value_name = "PATH", value_parser = flag_value)]
    rdm_bin: Option<String>,
    /// Skip project slugs starting with this prefix, and runs whose
    /// recorded source checkout slugifies to it (precision only);
    /// repeatable and comma-separated.
    #[arg(long, value_name = "PREFIX", value_parser = flag_value, allow_hyphen_values = true)]
    exclude_project_slug: Vec<String>,
    /// The rdm project for runs that record none, matched by the longest
    /// prefix of the session slug, then of the slugified source (precision
    /// only); repeatable.
    #[arg(long, value_name = "SLUG_PREFIX=PROJECT", value_parser = flag_value, allow_hyphen_values = true)]
    fallback_project: Vec<String>,
    /// Session-sidecar root (default: ~/.claude/projects).
    #[arg(long, value_name = "DIR", value_parser = flag_value)]
    root: Option<String>,
    /// Project-slug prefix filter; repeatable and comma-separated (default:
    /// this repo's slugs, including --worktrees- variants; with --corpus
    /// precision, every slug). Slugs start with
    /// `-`, so a hyphen-leading value is accepted (but never a `--flag`).
    #[arg(long, value_name = "PREFIX", value_parser = flag_value, allow_hyphen_values = true)]
    project_slug: Vec<String>,
    /// Ignore runs starting after this instant.
    #[arg(long, value_name = "ISO", value_parser = flag_value)]
    until: Option<String>,
    /// Finding-severity filter; repeatable and comma-separated.
    #[arg(long, value_name = "SEVERITY", value_parser = flag_value)]
    severity: Vec<String>,
    /// Stop after N recovered records.
    #[arg(long, value_name = "N", value_parser = positive_int)]
    limit: Option<u64>,
    /// Emit only candidates whose unit-scoped batch group has >= N members.
    #[arg(long, value_name = "N", value_parser = int_at_least_two)]
    min_group_size: Option<u64>,
    /// Skip candidates whose id is already in this corpus JSONL.
    #[arg(long, value_name = "PATH", value_parser = flag_value)]
    exclude_corpus: Option<String>,
    /// Write the output here instead of stdout.
    #[arg(long, value_name = "PATH", value_parser = flag_value)]
    out: Option<String>,
    /// Output format (agreement only; default `jsonl`).
    #[arg(long, value_enum)]
    format: Option<JsonlOrJson>,
}

#[derive(Clone, Copy, ValueEnum, PartialEq, Eq)]
enum ShapeArg {
    PerFinding,
    Batched,
    Both,
}

#[derive(Clone, Copy, ValueEnum, PartialEq, Eq)]
#[value(rename_all = "verbatim")]
enum AuditSection {
    #[value(name = "refuterModelTiering")]
    RefuterModelTiering,
    #[value(name = "refuterBatching")]
    RefuterBatching,
}

#[derive(clap::Args)]
struct AgreementArgs {
    /// Corpus JSONL, relative to the checkout.
    #[arg(long, value_name = "PATH", value_parser = flag_value, default_value = refuter_agreement::DEFAULT_CORPUS)]
    corpus: String,
    /// Model tiers (aliases opus|sonnet|haiku or claude-* ids); repeatable and
    /// comma-separated; the first is the baseline.
    #[arg(long, value_name = "TIERS", value_parser = flag_value)]
    tiers: Vec<String>,
    /// Replicates per (item, tier).
    #[arg(long, value_name = "N", value_parser = positive_int, default_value = "2")]
    replicates: u64,
    /// groundTruth.class filter; repeatable and comma-separated.
    #[arg(long, value_name = "CLASS", value_parser = flag_value)]
    filter_class: Vec<String>,
    /// finding.severity filter; repeatable and comma-separated.
    #[arg(long, value_name = "SEVERITY", value_parser = flag_value)]
    filter_severity: Vec<String>,
    /// Run exactly these corpus ids (an unknown id fails).
    #[arg(long, value_name = "IDS", value_parser = flag_value)]
    only: Vec<String>,
    /// Cap the corpus after filtering.
    #[arg(long, value_name = "N", value_parser = positive_int)]
    limit: Option<u64>,
    /// Run label (default: the corpus sha, never the clock).
    #[arg(long, value_name = "LABEL", value_parser = flag_value)]
    label: Option<String>,
    /// Write the results JSON here (relative to the checkout).
    #[arg(long, value_name = "PATH", value_parser = flag_value)]
    out: Option<String>,
    /// Report format.
    #[arg(long, value_enum, default_value = "text")]
    format: TextOrJson,
    /// Print the trial plan; dispatch nothing.
    #[arg(long)]
    dry_run: bool,
    /// The `claude` executable to dispatch through.
    #[arg(long, value_name = "PATH", value_parser = flag_value, default_value = "claude")]
    claude_bin: String,
    /// Dispatch N trials at a time (output order is unaffected).
    #[arg(long, value_name = "N", value_parser = positive_int, default_value = "1")]
    concurrency: u64,
    /// Score a saved results JSON; dispatch nothing.
    #[arg(long, value_name = "PATH", value_parser = flag_value)]
    score_only: Option<String>,
    /// Corpus-free arithmetic audit of a docs/token-baseline.json section.
    #[arg(long, value_name = "DOC", value_parser = flag_value)]
    audit: Option<String>,
    /// Which section --audit checks.
    #[arg(long, value_enum, default_value = "refuterModelTiering")]
    audit_section: AuditSection,
    /// Refutation shape to drive.
    #[arg(long, value_enum, default_value = "per-finding")]
    shape: ShapeArg,
    /// Report the unit-scoped batch-size distribution and a POWER verdict;
    /// dispatches nothing.
    #[arg(long)]
    batch_power: bool,
    /// Minimum unit-scoped group size for the anchoring measurement.
    #[arg(long, value_name = "N", value_parser = int_at_least_two, default_value = "3")]
    min_batch_group: u64,
    /// Build a batched arm below the pre-registered floor anyway (stamped NO
    /// MEASUREMENT; never carries a decision).
    #[arg(long)]
    allow_underpowered: bool,
    /// The canonical review source (default: the checkout's review.mjs).
    #[arg(long, value_name = "PATH", value_parser = flag_value)]
    review_lib: Option<String>,
    /// Overall deadline for the Node review host.
    #[arg(long, value_name = "N", value_parser = positive_int)]
    host_timeout_secs: Option<u64>,
}

#[derive(clap::Args)]
struct LaneTokensArgs {
    /// Only include runs starting on/after this date.
    #[arg(long, value_name = "ISO", value_parser = flag_value)]
    since: Option<String>,
    /// Only include runs with this workflowName. Repeatable; repeats are OR'd
    /// (any match), unlike rdm's AND-ed --tag.
    #[arg(long, value_name = "NAME", value_parser = flag_value)]
    workflow: Vec<String>,
    /// Output format.
    #[arg(long, value_enum, default_value = "text")]
    format: TextOrJson,
    /// Write the output here instead of stdout (the parent directory must exist).
    #[arg(long, value_name = "PATH", value_parser = flag_value)]
    out: Option<String>,
    /// Session-sidecar root (default: ~/.claude/projects).
    #[arg(long, value_name = "DIR", value_parser = flag_value)]
    root: Option<String>,
}

#[derive(clap::Args)]
struct RefuterSeverityArgs {
    /// Session-sidecar root (default: ~/.claude/projects).
    #[arg(long, value_name = "DIR", value_parser = flag_value)]
    root: Option<String>,
    /// Ignore runs starting after this instant.
    #[arg(long, value_name = "ISO", value_parser = flag_value)]
    until: Option<String>,
    /// Output format.
    #[arg(long, value_enum, default_value = "text")]
    format: TextOrJson,
    /// Recompute over the corpus and assert DOC's nonGatingRefutationSkip,
    /// refuterFanout and determiningFindingRank figures match exactly (applies
    /// the doc's measurementWindow.until unless --until overrides it).
    #[arg(long, value_name = "DOC", value_parser = flag_value)]
    check: Option<String>,
    /// Corpus-free arithmetic audit of DOC's own figures (no JavaScript runtime).
    #[arg(long, value_name = "DOC", value_parser = flag_value)]
    audit: Option<String>,
    /// The canonical review source (default: the checkout's
    /// .claude/workflows/lib/review.mjs).
    #[arg(long, value_name = "PATH", value_parser = flag_value)]
    review_lib: Option<String>,
    /// Overall deadline for the Node review host.
    #[arg(long, value_name = "N", value_parser = positive_int)]
    host_timeout_secs: Option<u64>,
}

/// Writes to stdout ignoring a closed pipe.
fn out(text: &str) {
    let _ = writeln!(std::io::stdout().lock(), "{text}");
}

fn err(text: &str) {
    let _ = writeln!(std::io::stderr().lock(), "{text}");
}

fn root_of(root: Option<&str>) -> (PathBuf, String) {
    match root {
        Some(r) => (PathBuf::from(r), r.to_owned()),
        None => {
            let d = default_projects_root();
            let shown = d.display().to_string();
            (d, shown)
        }
    }
}

fn lane_tokens(a: &LaneTokensArgs) -> Result<(), String> {
    let (root, shown) = root_of(a.root.as_deref());
    let filters = RunFilters {
        since: a.since.clone(),
        workflow_names: a.workflow.clone(),
    };
    let report = lane_tokens::build_report(&root, &shown, &filters)?;
    let body = match a.format {
        TextOrJson::Json => lane_tokens::format_json(&report)?,
        TextOrJson::Text => lane_tokens::format_text(&report),
    };
    match &a.out {
        Some(path) => {
            let dir = args::dirname(path);
            if !std::path::Path::new(&dir).exists() {
                return Err(format!("--out parent directory does not exist: \"{dir}\""));
            }
            fs::write(path, format!("{body}\n"))
                .map_err(|e| format!("cannot write --out \"{path}\": {e}"))
        }
        None => {
            out(&body);
            Ok(())
        }
    }
}

fn start_rules(a: &RefuterSeverityArgs) -> Result<NodeReviewRules, String> {
    let lib = a
        .review_lib
        .as_ref()
        .map_or_else(default_review_lib, PathBuf::from);
    let timeout = a
        .host_timeout_secs
        .map_or(DEFAULT_HOST_TIMEOUT, Duration::from_secs);
    NodeReviewRules::start(&lib, timeout)
}

fn refuter_severity_cmd(a: &RefuterSeverityArgs) -> Result<ExitCode, String> {
    let repo = checkout_root();
    // Validate the window before anything starts a JavaScript runtime.
    if let Some(until) = a.until.as_deref().filter(|u| !u.is_empty())
        && jsdate::parse(until).is_none()
    {
        return Err(format!(
            "--until value is not a parseable date: \"{until}\""
        ));
    }
    if let Some(doc_arg) = &a.audit {
        let doc = doc::read_doc(doc_arg, &repo)?;
        let problems = doc::audit_all(&doc, &refuter_severity::rank::CAP_VERDICT_RULE);
        if problems.is_empty() {
            out(&format!(
                "measure-refuter-severity --audit OK: {doc_arg}'s figures are internally consistent"
            ));
            return Ok(ExitCode::SUCCESS);
        }
        err(&format!(
            "measure-refuter-severity --audit FAILED against {doc_arg}:"
        ));
        for p in problems {
            err(&format!("  {p}"));
        }
        return Ok(ExitCode::from(1));
    }
    let (root, shown) = root_of(a.root.as_deref());
    if let Some(doc_arg) = &a.check {
        let doc = doc::read_doc(doc_arg, &repo)?;
        let until = a.until.clone().or_else(|| {
            doc.section
                .get("measurementWindow")
                .and_then(|w| w.get("until"))
                .and_then(serde_json::Value::as_str)
                .filter(|u| !u.is_empty())
                .map(str::to_owned)
        });
        let mut rules = start_rules(a)?;
        let report = refuter_severity::measure(
            &MeasureOptions {
                root,
                root_display: shown,
                until,
            },
            &mut rules,
        )?;
        let _ = rules.shutdown();
        let value = serde_json::to_value(&report).map_err(|e| e.to_string())?;
        let missing = doc::check_all(&value, &doc);
        if missing.is_empty() {
            out(&format!(
                "measure-refuter-severity --check OK: {doc_arg} matches the measured corpus"
            ));
            return Ok(ExitCode::SUCCESS);
        }
        err(&format!(
            "measure-refuter-severity --check FAILED against {doc_arg}:"
        ));
        for m in missing {
            err(&format!("  {m}"));
        }
        err(
            "\nRe-run `cargo run -q -p rdm-devtools --bin rdm-measure -- refuter-severity --format json` and update the doc.",
        );
        return Ok(ExitCode::from(1));
    }
    let mut rules = start_rules(a)?;
    let report = refuter_severity::measure(
        &MeasureOptions {
            root,
            root_display: shown,
            until: a.until.clone(),
        },
        &mut rules,
    )?;
    let _ = rules.shutdown();
    match a.format {
        TextOrJson::Json => {
            let body = serde_json::to_string_pretty(&InstrumentReport {
                instrument: INSTRUMENT,
                report: &report,
            })
            .map_err(|e| e.to_string())?;
            out(&body);
        }
        TextOrJson::Text => out(&render::render_text(&report)),
    }
    Ok(ExitCode::SUCCESS)
}

#[allow(clippy::cast_possible_truncation)]
fn mine_cmd(a: &MineArgs) -> Result<(), String> {
    if a.corpus == MineCorpus::Precision {
        return mine_precision_cmd(a);
    }
    for (set, flag) in [
        (a.rdm_bin.is_some(), "--rdm-bin"),
        (!a.exclude_project_slug.is_empty(), "--exclude-project-slug"),
        (!a.fallback_project.is_empty(), "--fallback-project"),
    ] {
        if set {
            return Err(format!("{flag} applies only to --corpus precision"));
        }
    }
    let (root, shown) = root_of(a.root.as_deref());
    let exclude_ids = match &a.exclude_corpus {
        Some(p) => {
            miner::read_corpus_ids(&std::path::absolute(p).unwrap_or_else(|_| PathBuf::from(p)))?
        }
        None => Vec::new(),
    };
    let result = miner::mine(&miner::MineOptions {
        root,
        root_display: shown,
        project_slug_prefixes: comma_split(&a.project_slug),
        until: a.until.clone(),
        severities: comma_split(&a.severity),
        limit: a.limit.map(|n| n as usize),
        min_group_size: a.min_group_size.map(|n| n as usize),
        exclude_ids,
    })?;
    let body = match a.format.unwrap_or(JsonlOrJson::Jsonl) {
        JsonlOrJson::Json => serde_json::to_string_pretty(&miner::InstrumentMine {
            instrument: miner::INSTRUMENT,
            result: &result,
        })
        .map_err(|e| e.to_string())?,
        JsonlOrJson::Jsonl => miner::jsonl(&result.items),
    };
    match &a.out {
        Some(path) => {
            fs::write(path, &body).map_err(|e| format!("cannot write --out \"{path}\": {e}"))?
        }
        None => {
            let _ = std::io::stdout().lock().write_all(body.as_bytes());
        }
    }
    err(&miner::summary_line(&result));
    Ok(())
}

fn mine_precision_cmd(a: &MineArgs) -> Result<(), String> {
    for (set, flag) in [
        (!a.severity.is_empty(), "--severity"),
        (a.min_group_size.is_some(), "--min-group-size"),
        (a.exclude_corpus.is_some(), "--exclude-corpus"),
        (a.limit.is_some(), "--limit"),
        (a.format.is_some(), "--format"),
    ] {
        if set {
            return Err(format!("{flag} does not apply to --corpus precision"));
        }
    }
    let rdm_bin = a
        .rdm_bin
        .as_deref()
        .ok_or("--corpus precision requires --rdm-bin")?;
    let root = a
        .root
        .as_deref()
        .ok_or("--corpus precision requires --root")?;
    let result = precision::mine(&precision::PrecisionOptions {
        root: PathBuf::from(root),
        include: comma_split(&a.project_slug),
        exclude: comma_split(&a.exclude_project_slug),
        fallback_projects: precision::parse_fallback_projects(&a.fallback_project)?,
        until: a.until.clone(),
        rdm_bin: PathBuf::from(rdm_bin),
    })?;
    let body = precision::render(&result);
    match &a.out {
        Some(path) => {
            fs::write(path, &body).map_err(|e| format!("cannot write --out \"{path}\": {e}"))?
        }
        None => {
            let _ = std::io::stdout().lock().write_all(body.as_bytes());
        }
    }
    err(&precision::summary_line(&result));
    Ok(())
}

fn archive_cmd(a: &ArchiveArgs) -> Result<(), String> {
    let summary = archive::archive(&archive::ArchiveOptions {
        from: a
            .from
            .as_deref()
            .map_or_else(default_projects_root, PathBuf::from),
        to: PathBuf::from(&a.to),
        exclude: comma_split(&a.exclude_project_slug),
    })?;
    err(&archive::summary_line(&summary));
    Ok(())
}

#[allow(clippy::cast_possible_truncation)]
fn agreement_cmd(a: &AgreementArgs) -> Result<ExitCode, String> {
    let options = RunnerOptions {
        corpus: a.corpus.clone(),
        tiers: comma_split(&a.tiers),
        replicates: a.replicates as usize,
        filter_class: comma_split(&a.filter_class),
        filter_severity: comma_split(&a.filter_severity),
        only: comma_split(&a.only),
        limit: a.limit.map(|n| n as usize),
        label: a.label.clone(),
        out: a.out.clone(),
        json: a.format == TextOrJson::Json,
        dry_run: a.dry_run,
        claude_bin: PathBuf::from(&a.claude_bin),
        concurrency: a.concurrency as usize,
        score_only: a.score_only.clone(),
        audit: a.audit.clone(),
        audit_section: match a.audit_section {
            AuditSection::RefuterModelTiering => "refuterModelTiering",
            AuditSection::RefuterBatching => "refuterBatching",
        }
        .to_owned(),
        shape: match a.shape {
            ShapeArg::PerFinding => Shape::PerFinding,
            ShapeArg::Batched => Shape::Batched,
            ShapeArg::Both => Shape::Both,
        },
        batch_power: a.batch_power,
        min_batch_group: a.min_batch_group as usize,
        allow_underpowered: a.allow_underpowered,
    };
    let lib = a
        .review_lib
        .as_ref()
        .map_or_else(default_review_lib, PathBuf::from);
    let timeout = a
        .host_timeout_secs
        .map_or(DEFAULT_HOST_TIMEOUT, Duration::from_secs);
    let mut start =
        || -> Result<Box<dyn rdm_devtools::measure::review_rules::ReviewRules>, String> {
            Ok(Box::new(NodeReviewRules::start(&lib, timeout)?))
        };
    let code = refuter_agreement::run(
        &options,
        &checkout_root(),
        &mut start,
        &mut std::io::stdout(),
        &mut std::io::stderr(),
    )?;
    Ok(ExitCode::from(code))
}

/// Writes `body` to `--out`, or stdout.
fn emit(out_path: Option<&str>, body: &str) -> Result<(), String> {
    match out_path {
        Some(path) => {
            fs::write(path, body).map_err(|e| format!("cannot write --out \"{path}\": {e}"))
        }
        None => {
            let _ = std::io::stdout().lock().write_all(body.as_bytes());
            Ok(())
        }
    }
}

fn corpus_path(arg: Option<&str>) -> PathBuf {
    arg.map_or_else(
        || checkout_root().join(estimate_history::DEFAULT_CORPUS),
        PathBuf::from,
    )
}

fn count(n: u64) -> Result<usize, String> {
    usize::try_from(n).map_err(|_| format!("{n} is too many"))
}

fn history_index_cmd(a: &HistoryIndexArgs) -> Result<(), String> {
    let report = history_index::measure(&history_index::Options {
        commits: count(a.commits)?,
        documents: count(a.documents)?,
        updates: count(a.updates)?,
    })?;
    print!("{}", report.render());
    Ok(())
}

fn task_page_cmd(a: &TaskPageArgs) -> Result<(), String> {
    let rdm_bin = PathBuf::from(&a.rdm_bin);
    let rdm_bin = rdm_bin
        .canonicalize()
        .map_err(|e| format!("cannot find {}: {e}", rdm_bin.display()))?;
    let report = task_page::measure(&task_page::Options {
        rdm_bin,
        tasks: count(a.tasks)?,
        backlinks: count(a.backlinks)?,
        requests: count(a.requests)?,
    })?;
    print!("{}", report.render());
    Ok(())
}

#[allow(clippy::cast_possible_truncation)]
fn label_cmd(a: &LabelArgs) -> Result<ExitCode, String> {
    if let Some(labels_path) = &a.report {
        let code = labels::report(std::path::Path::new(labels_path), &mut std::io::stdout())?;
        return Ok(ExitCode::from(code));
    }
    let corpus = a
        .corpus
        .as_ref()
        .ok_or("--corpus is required (or pass --report LABELS)")?;
    let options = labels::LabelOptions {
        corpus: PathBuf::from(corpus),
        out: a.out.as_ref().map(PathBuf::from),
        judge: Profile {
            model: a.judge_model.clone(),
            effort: Some(a.judge_effort.clone()),
        },
        fractions: labels::parse_fractions(&a.fraction)?,
        calibration_size: a.calibration_size.map(|n| n as usize),
        seed: a.seed,
        concurrency: a.concurrency as usize,
        claude_bin: PathBuf::from(&a.claude_bin),
        work_dir: a.work_dir.as_ref().map(PathBuf::from),
        dry_run: a.dry_run,
    };
    let code = labels::run(&options, &mut std::io::stdout(), &mut std::io::stderr())?;
    Ok(ExitCode::from(code))
}

#[allow(clippy::cast_possible_truncation)]
fn replay_cmd(a: &ReplayArgs) -> Result<ExitCode, String> {
    let action = if a.report {
        Some(replay::Action::Report {
            json: a.format == MarkdownOrJson::Json,
            bootstrap: a.bootstrap as usize,
        })
    } else if a.dry_run {
        Some(replay::Action::DryRun)
    } else {
        a.max_calls.map(|n| replay::Action::Run {
            max_calls: n as usize,
        })
    };
    let options = replay::ReplayOptions {
        corpus: PathBuf::from(&a.corpus),
        labels: a.labels.as_ref().map(PathBuf::from),
        out: a.out.as_ref().map(PathBuf::from),
        arms: a.arm.clone(),
        replicates: a.replicates as usize,
        fractions: a.fraction.clone(),
        below_floor: a.below_floor,
        seed: a.seed,
        max_items: a.max_items.map(|n| n as usize),
        action,
        max_consecutive_failures: a.max_consecutive_failures as usize,
        concurrency: a.concurrency as usize,
        claude_bin: PathBuf::from(&a.claude_bin),
        rdm_bin: PathBuf::from(&a.rdm_bin),
        rdm_root: a.rdm_root.as_ref().map(PathBuf::from),
        work_dir: a.work_dir.as_ref().map(PathBuf::from),
    };
    replay::validate(&options)?;
    let lib = a
        .review_lib
        .as_ref()
        .map_or_else(default_review_lib, PathBuf::from);
    let timeout = a
        .host_timeout_secs
        .map_or(DEFAULT_HOST_TIMEOUT, Duration::from_secs);
    let mut rules = NodeReviewRules::start(&lib, timeout)?;
    let code = replay::run(
        &options,
        &mut rules,
        &mut std::io::stdout(),
        &mut std::io::stderr(),
    );
    // The host is only used before the first dispatch; its deadline may have
    // passed during a long run.
    let _ = rules.shutdown();
    Ok(ExitCode::from(code?))
}

fn mine_estimate_cmd(a: &MineEstimateArgs) -> Result<(), String> {
    let root = match &a.root {
        Some(r) => PathBuf::from(r),
        None => std::env::var_os("RDM_ROOT")
            .map(PathBuf::from)
            .ok_or("no plan repo: pass --root or set RDM_ROOT")?,
    };
    let project = a
        .project
        .clone()
        .or_else(|| std::env::var("RDM_PROJECT").ok())
        .unwrap_or_else(|| "rdm".to_owned());
    let mut exclusions = match &a.exclusions {
        Some(p) => est_miner::load_exclusions(std::path::Path::new(p))?,
        None => Vec::new(),
    };
    for w in &a.exclude_window {
        exclusions.push(est_miner::parse_window_flag(w)?);
    }
    let store = rdm_store_git::GitStore::new(&root)
        .map(|s| s.with_kinds(rdm_devtools::kinds()))
        .map_err(|e| format!("cannot open the plan repo {}: {e}", root.display()))?;
    let source = if a.with_tokens {
        Some(
            rdm_transcript::FsTranscriptSource::from_env()
                .map_err(|e| format!("cannot find Claude Code's data directory: {e}"))?,
        )
    } else {
        None
    };
    let result = est_miner::mine(
        &store,
        &est_miner::MineOptions {
            project,
            exclusions,
            tokens: source
                .as_ref()
                .map(|s| s as &dyn rdm_transcript::transcript::TranscriptSource),
        },
    )?;
    emit(a.out.as_deref(), &est_corpus::to_jsonl(&result.items)?)?;
    err(&serde_json::to_string(&result.summary()).map_err(|e| e.to_string())?);
    Ok(())
}

fn estimate_eval_cmd(a: &EstimateEvalArgs) -> Result<(), String> {
    match &a.command {
        EstimateEvalCmd::Prompts(p) => {
            let corpus = est_corpus::load_corpus(&corpus_path(p.corpus.as_deref()))?;
            let lib = p
                .estimator_lib
                .as_ref()
                .map_or_else(est_prompt::default_estimator_lib, PathBuf::from);
            let lib_text = fs::read_to_string(&lib)
                .map_err(|e| format!("cannot read the estimator {}: {e}", lib.display()))?;
            let timeout = p
                .host_timeout_secs
                .map_or(DEFAULT_HOST_TIMEOUT, Duration::from_secs);
            let mut node = est_prompt::NodeEstimatorPrompt::start(&lib, timeout)?;
            let split = match p.split {
                SplitArg::Heldout => est_prompt::Split::Heldout,
                SplitArg::Dev => est_prompt::Split::Dev,
                SplitArg::All => est_prompt::Split::All,
            };
            let prompts = est_prompt::build_prompts(
                &corpus,
                split,
                &mut node,
                &refuter_agreement::corpus::sha256(&lib_text),
            )?;
            node.shutdown()?;
            emit(p.out.as_deref(), &est_corpus::to_jsonl(&prompts)?)
        }
        EstimateEvalCmd::Rate(r) => {
            let prompts = est_prompt::load_prompts(std::path::Path::new(&r.prompts))?;
            #[allow(clippy::cast_possible_truncation)]
            let ratings = est_rate::rate(
                &est_rate::RateOptions {
                    rater_cmd: r.rater_cmd.clone(),
                    concurrency: r.concurrency as usize,
                    timeout: est_rate::RATER_TIMEOUT,
                },
                &prompts,
            )?;
            let ungraded = ratings.iter().filter(|x| x.difficulty.is_none()).count();
            emit(r.out.as_deref(), &est_corpus::to_jsonl(&ratings)?)?;
            err(&format!(
                "rated {} prompts ({ungraded} ungraded)",
                ratings.len()
            ));
            Ok(())
        }
        EstimateEvalCmd::Score(s) => {
            let corpus = est_corpus::load_corpus(&corpus_path(s.corpus.as_deref()))?;
            let ratings = est_rate::load_ratings(std::path::Path::new(&s.ratings))?;
            #[allow(clippy::cast_possible_truncation)]
            let report = est_score::score(&corpus, &ratings, s.tail as usize);
            let body = match s.format {
                JsonOrMarkdown::Json => est_report::render_json(&report)?,
                JsonOrMarkdown::Markdown => est_report::render_markdown(&report),
            };
            emit(None, &body)
        }
    }
}

fn scbench_image_cmd(a: &ScbenchImageArgs) -> Result<ExitCode, String> {
    let bench = checkout_root().join("bench/scbench");
    let (common, uv) = match &a.command {
        ScbenchImageCmd::Build(b) => (&b.common, b.uv_bin.clone()),
        ScbenchImageCmd::Check(c) => (c, "uv".to_owned()),
    };
    let options = scbench::image::ImageOptions {
        manifest: common
            .manifest
            .as_ref()
            .map_or_else(|| bench.join("manifest.toml"), PathBuf::from),
        cache_dir: common
            .cache_dir
            .as_ref()
            .map_or_else(|| bench.join("cache"), PathBuf::from),
        docker: common.docker_bin.clone(),
        uv,
    };
    let code = match &a.command {
        ScbenchImageCmd::Build(_) => scbench::image::build(&options, &mut std::io::stderr())?,
        ScbenchImageCmd::Check(_) => scbench::image::check(&options, &mut std::io::stderr())?,
    };
    Ok(ExitCode::from(code))
}

fn scbench_ladder_cmd(a: &ScbenchLadderArgs) -> Result<ExitCode, String> {
    let bench = checkout_root().join("bench/scbench");
    let options = scbench::ladder::LadderOptions {
        manifest: a
            .manifest
            .as_ref()
            .map_or_else(|| bench.join("manifest.toml"), PathBuf::from),
        cache_dir: a
            .cache_dir
            .as_ref()
            .map_or_else(|| bench.join("cache"), PathBuf::from),
        out: PathBuf::from(&a.out),
        tools: scbench::plan::Tools {
            uv: a.uv_bin.clone(),
            docker: a.docker_bin.clone(),
            claude: a.claude_bin.clone(),
        },
        seeds: a.seeds,
        workers: a.workers,
        problems: (!a.problems.is_empty()).then(|| comma_split(&a.problems)),
        baseline: a.baseline.clone(),
        dry_run: a.dry_run,
        stop_grace: Duration::from_secs(a.stop_grace_secs),
    };
    let code = scbench::ladder::run(&options, &mut std::io::stdout(), &mut std::io::stderr())?;
    Ok(ExitCode::from(code))
}

fn scbench_report_cmd(a: &ScbenchReportArgs) -> Result<ExitCode, String> {
    let options = scbench::report::ReportOptions {
        run: PathBuf::from(&a.run),
        baseline: a.baseline.clone(),
        save_baseline: a.save_baseline.clone(),
        lift_against: a.lift_against.clone(),
        format: match a.format {
            MarkdownOrJson::Markdown => scbench::report::Format::Markdown,
            MarkdownOrJson::Json => scbench::report::Format::Json,
        },
    };
    let code = scbench::report::run(&options, &mut std::io::stdout(), &mut std::io::stderr())?;
    Ok(ExitCode::from(code))
}

fn scbench_rescore_cmd(a: &ScbenchRescoreArgs) -> Result<ExitCode, String> {
    let bench = checkout_root().join("bench/scbench");
    let options = scbench::rescore::RescoreOptions {
        run: PathBuf::from(&a.run),
        cache_dir: a
            .cache_dir
            .as_ref()
            .map_or_else(|| bench.join("cache"), PathBuf::from),
        uv: a.uv_bin.clone(),
        docker: a.docker_bin.clone(),
        dry_run: a.dry_run,
        stop_grace: Duration::from_secs(a.stop_grace_secs),
    };
    let code = scbench::rescore::run(&options, &mut std::io::stdout(), &mut std::io::stderr())?;
    Ok(ExitCode::from(code))
}

fn scbench_power_cmd(a: &ScbenchPowerArgs) -> Result<ExitCode, String> {
    let target = |effect: Option<f64>, variance: Option<f64>, seed_variance: Option<f64>| {
        Some(scbench::power::Target {
            effect: effect?,
            variance: variance?,
            seed_variance: seed_variance.unwrap_or(0.0),
        })
    };
    let options = scbench::power::ProjectionOptions {
        slope: target(a.effect, a.variance, a.seed_variance),
        tokens: target(a.token_difference, a.token_variance, a.token_seed_variance),
        seeds: a.seeds.clone(),
        format: match a.format {
            MarkdownOrJson::Markdown => scbench::power::Format::Markdown,
            MarkdownOrJson::Json => scbench::power::Format::Json,
        },
    };
    let code = scbench::power::run(&options, &mut std::io::stdout())?;
    Ok(ExitCode::from(code))
}

fn scbench_cmd(a: &ScbenchArgs) -> Result<ExitCode, String> {
    let r = match &a.command {
        ScbenchCmd::Run(r) => r,
        ScbenchCmd::Report(r) => return scbench_report_cmd(r),
        ScbenchCmd::Rescore(r) => return scbench_rescore_cmd(r),
        ScbenchCmd::Ladder(l) => return scbench_ladder_cmd(l),
        ScbenchCmd::Image(i) => return scbench_image_cmd(i),
        ScbenchCmd::Power(p) => return scbench_power_cmd(p),
    };
    let tools = scbench::plan::Tools {
        uv: r.uv_bin.clone(),
        docker: r.docker_bin.clone(),
        claude: r.claude_bin.clone(),
    };
    if let Some(resume) = &r.resume {
        let options = scbench::resume::ResumeOptions {
            out: PathBuf::from(resume),
            tools,
            workers: r.workers,
            dry_run: r.dry_run,
            stop_grace: Duration::from_secs(r.stop_grace_secs),
        };
        let code = scbench::resume::run(&options, &mut std::io::stdout(), &mut std::io::stderr())?;
        return Ok(ExitCode::from(code));
    }
    let bench = checkout_root().join("bench/scbench");
    let options = scbench::RunOptions {
        manifest: r
            .manifest
            .as_ref()
            .map_or_else(|| bench.join("manifest.toml"), PathBuf::from),
        cache_dir: r
            .cache_dir
            .as_ref()
            .map_or_else(|| bench.join("cache"), PathBuf::from),
        out: PathBuf::from(r.out.as_deref().unwrap_or_default()),
        tools,
        arms: (!r.arms.is_empty()).then(|| comma_split(&r.arms)),
        problems: (!r.problems.is_empty()).then(|| comma_split(&r.problems)),
        seeds: r.seeds,
        workers: r.workers.unwrap_or(1),
        dry_run: r.dry_run,
        stop_grace: Duration::from_secs(r.stop_grace_secs),
    };
    let code = scbench::run(&options, &mut std::io::stdout(), &mut std::io::stderr())?;
    Ok(ExitCode::from(code))
}

fn main() -> ExitCode {
    let cli = match parse_or_exit::<Cli>() {
        Ok(cli) => cli,
        Err(code) => return code,
    };
    let result = match &cli.command {
        Cmd::LaneTokens(a) => lane_tokens(a).map(|()| ExitCode::SUCCESS),
        Cmd::RefuterSeverity(a) => refuter_severity_cmd(a),
        Cmd::MineRefuterCorpus(a) => mine_cmd(a).map(|()| ExitCode::SUCCESS),
        Cmd::ArchiveTranscripts(a) => archive_cmd(a).map(|()| ExitCode::SUCCESS),
        Cmd::RefuterAgreement(a) => agreement_cmd(a),
        Cmd::LabelRefuterCorpus(a) => label_cmd(a),
        Cmd::ReplayRefuterCorpus(a) => replay_cmd(a),
        Cmd::MineEstimateCorpus(a) => mine_estimate_cmd(a).map(|()| ExitCode::SUCCESS),
        Cmd::EstimateEval(a) => estimate_eval_cmd(a).map(|()| ExitCode::SUCCESS),
        Cmd::Scbench(a) => scbench_cmd(a),
        Cmd::TaskPage(a) => task_page_cmd(a).map(|()| ExitCode::SUCCESS),
        Cmd::HistoryIndex(a) => history_index_cmd(a).map(|()| ExitCode::SUCCESS),
    };
    match result {
        Ok(code) => code,
        Err(e) => {
            err(&format!("error: {e}"));
            ExitCode::from(1)
        }
    }
}
