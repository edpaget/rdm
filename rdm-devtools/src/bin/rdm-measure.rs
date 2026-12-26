//! `rdm-measure` — repository-only measurement tools (see
//! `rdm_devtools::measure`).
//!
//! ```text
//! rdm-measure lane-tokens [--since ISO] [--workflow NAME]... [--format text|json]
//!                         [--out PATH] [--root DIR]
//! rdm-measure mine-refuter-corpus [--root DIR] [--project-slug P]... [--until ISO]
//!                                 [--severity S]... [--limit N] [--min-group-size N]
//!                                 [--exclude-corpus PATH] [--out PATH] [--format jsonl|json]
//! rdm-measure mine-refuter-corpus --corpus precision --root DIR --rdm-bin PATH
//!                                 [--project-slug P]... [--exclude-project-slug P]...
//!                                 [--fallback-project SLUG_PREFIX=PROJECT]...
//!                                 [--until ISO] [--out PATH]
//! rdm-measure archive-transcripts [--from DIR] --to DIR [--exclude-project-slug P]...
//!                                 [--all-sessions]
//! rdm-measure refuter-agreement [--corpus PATH] [--tiers T,...] [--replicates N]
//!                               [--filter-class C]... [--filter-severity S]... [--only ID,...]
//!                               [--limit N] [--label S] [--out PATH] [--format text|json]
//!                               [--dry-run] [--claude-bin PATH] [--concurrency N]
//!                               [--score-only PATH] [--audit DOC [--audit-section S]]
//!                               [--shape per-finding|batched|both] [--batch-power]
//!                               [--min-batch-group N] [--allow-underpowered]
//! rdm-measure label-refuter-corpus --corpus PATH [--out PATH]
//!     [--judge-model M] [--judge-effort E] [--fraction STRATUM=F]... [--calibration-size N]
//!     [--seed N] [--concurrency N] [--claude-bin PATH] [--work-dir DIR] [--dry-run]
//! rdm-measure label-refuter-corpus --report LABELS
//! rdm-measure replay-refuter-corpus --corpus PATH [--labels PATH] [--out PATH]
//!     --arm MODEL:EFFORT|preset:NAME --arm MODEL:EFFORT|preset:NAME [--replicates N]
//!     [--fraction CLASS=F]... [--below-floor F] [--seed N] [--max-items N]
//!     (--max-calls N | --dry-run | --report [--format markdown|json] [--bootstrap N])
//!     [--max-consecutive-failures N] [--concurrency N] [--claude-bin PATH]
//!     --rdm-bin PATH [--rdm-root DIR] [--work-dir DIR]
//! rdm-measure index-dispatch --archive DIR [--root DIR] [--project P]...
//!                            [--concurrency N] [--out PATH]
//! rdm-measure mine-estimate-corpus [--root DIR] [--project P]...
//!                                   [--dispatch-index PATH] [--with-tokens]
//!                                   [--exclude-window FROM..TO]... [--exclusions PATH]
//!                                   [--tier-era-start TIME] [--effort-era-start TIME]
//!                                   [--concurrency N] [--out PATH]
//! rdm-measure fit-estimator [--plan-repo NAME=DIR]... [--corpus PATH]... --projects PATH
//!                           (--scorer URL --scorer-model MODEL [--max-input-chars N]
//!                            [--memory-cmd CMD] --cache PATH | --scores PATH)
//!                           [--registry DIR] [--target planning|implementation]...
//!                           [--seed N] [--compare-recorded] --out PATH [--report PATH]
//!                           [--out-of-fold PATH]
//! rdm-measure estimate-eval select --corpus PATH... --projects PATH [--out PATH]
//! rdm-measure estimate-eval prompts --corpus PATH... --projects PATH [--registry DIR]
//!                                   --split dev|heldout
//!                                   [--target planning|implementation]...
//!                                   [--estimator-lib PATH] [--host-timeout-secs N] [--out PATH]
//! rdm-measure estimate-eval rate --prompts PATH --rater-cmd CMD --out PATH [--repeats N]
//!                                [--concurrency N] [--max-calls N]
//!                                [--max-consecutive-failures N] [--dry-run]
//! rdm-measure estimate-eval scores --corpus PATH... --projects PATH [--registry DIR]
//!                                  --split dev|heldout
//!                                  [--target planning|implementation]...
//!                                  (--scorer URL --scorer-model MODEL [--memory-cmd CMD]
//!                                   | --scorer-cmd CMD [--concurrency N])
//!                                  [--max-input-chars N] --cache PATH [--repeats N]
//!                                  [--longest N] [--max-calls N]
//!                                  [--max-consecutive-failures N] [--dry-run]
//! rdm-measure estimate-eval apply-formula --corpus PATH... --projects PATH
//!                                  [--registry DIR] --split dev|heldout
//!                                  --coefficients PATH --scores PATH --out PATH
//! rdm-measure estimate-eval score --corpus PATH... --projects PATH [--registry DIR]
//!                                 --ratings PATH [--baseline PATH]
//!                                 [--target planning|implementation]...
//!                                 [--dispatch-index PATH]... [--tails PATH]
//!                                 [--holdout --candidate NAME]
//!                                 [--format json|markdown]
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
//! `--repeats` times per prompt; with a `claude -p` command each is one paid
//! call. `--dry-run` says how many, and `--max-calls` limits them. The same
//! command resumes a run that was cut short, and makes no finished call again.
//!
//! COST WARNING: `estimate-eval scores` with `--scorer-cmd` does the same with
//! that command, once for each item, target and repeat. With `--scorer` it asks
//! a model on this machine and spends nothing.
//!
//! COST WARNING: `scbench run` without `--dry-run` runs paid Claude Code
//! agents in Docker (arms x seeds x problems x checkpoints). So does
//! `scbench ladder` without `--dry-run`, over every manifest arm; its
//! `--dry-run` prints the projected run count. See docs/guides/scbench-benchmark.md.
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
    apply as est_apply, corpus as est_corpus, dispatch_index as est_index, forms as est_forms,
    formula as est_formula, holdout as est_holdout, local_scorer as est_local,
    memory as est_memory, miner as est_miner, prompt as est_prompt, rate as est_rate,
    refit as est_refit, report as est_report, score as est_score, scorer as est_scorer,
    scores as est_scores, study as est_study, target::Target,
};
use rdm_devtools::measure::refuter_agreement::dispatch::Profile;
use rdm_devtools::measure::refuter_agreement::{
    self, RunnerOptions, Shape, labels, miner, precision, replay,
};
use rdm_devtools::measure::sidecar::{RunFilters, default_projects_root};
use rdm_devtools::measure::{
    DEFAULT_HOST_TIMEOUT, archive, checkout_root, history_index, lane_tokens, scbench, task_page,
};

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
    /// Mine historical refuter findings verbatim from agent transcripts as
    /// candidate corpus records (groundTruth: null; no JavaScript runtime).
    MineRefuterCorpus(MineArgs),
    /// Copy every session holding Workflow runs (or, with --all-sessions,
    /// every session) from a projects root into an archive root, keeping the
    /// project-slug layout so the archive is a valid --root. An archived file
    /// is never removed, and is replaced only by a source that extends it.
    /// On Unix, only the owner can read what it writes.
    ArchiveTranscripts(ArchiveArgs),
    /// Replay the adjudicated corpus through its recorded prompts on model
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
    /// recorded context, and score the paired decisions. COST
    /// WARNING: a run with --max-calls N dispatches up to N paid agents.
    ReplayRefuterCorpus(ReplayArgs),
    /// Join the run records of a plan repo to archived transcripts: one
    /// record per dispatch unit with its tokens by role, model and effort.
    /// Identifiers, counts and timestamps only, never transcript text.
    IndexDispatch(IndexDispatchArgs),
    /// Mine every finished phase and task of a plan repo (read through
    /// rdm-core) into the estimator-history corpus: pre-dispatch body,
    /// recorded difficulty and outcome. No model call.
    MineEstimateCorpus(MineEstimateArgs),
    /// Evaluate a candidate estimator prompt against the corpus:
    /// `prompts` (no spend), `rate` (COST: runs --rater-cmd per prompt),
    /// `score` (pure).
    EstimateEval(EstimateEvalArgs),
    /// Fit the estimator's formula on the history of plan repos: a model on
    /// this machine scores each item, and a regression finds how the scores
    /// add up to the rework there was. Writes the coefficients and a report.
    /// It exits 1 when no target has enough items, and 3 when failed calls
    /// stopped it; the same command goes on from there. Spends nothing. See
    /// docs/guides/refit-estimator.md.
    FitEstimator(FitEstimatorArgs),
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
    /// Where clones and source reports live (default: the replay file's
    /// path with `.jsonl` replaced by `.work`).
    #[arg(long, value_name = "DIR", value_parser = flag_value)]
    work_dir: Option<String>,
}

#[derive(clap::Args)]
struct IndexDispatchArgs {
    /// The transcript archive `archive-transcripts` fills (or any projects
    /// root).
    #[arg(long, value_name = "DIR", value_parser = flag_value)]
    archive: String,
    /// The plan repo (default: $RDM_ROOT).
    #[arg(long, value_name = "DIR", value_parser = flag_value)]
    root: Option<String>,
    /// A project whose runs to index; repeatable and comma-separated
    /// (default: $RDM_PROJECT, else `rdm`).
    #[arg(long, value_name = "P", value_parser = flag_value)]
    project: Vec<String>,
    /// How many sessions to read at once, each held in memory whole; it
    /// changes no result.
    #[arg(long, value_name = "N", value_parser = positive_int, default_value = "4")]
    concurrency: u64,
    /// Write the index JSONL here instead of stdout.
    #[arg(long, value_name = "PATH", value_parser = flag_value)]
    out: Option<String>,
}

#[derive(clap::Args)]
struct MineEstimateArgs {
    /// The plan repo (default: $RDM_ROOT).
    #[arg(long, value_name = "DIR", value_parser = flag_value)]
    root: Option<String>,
    /// A project to mine; repeatable and comma-separated (default:
    /// $RDM_PROJECT, else `rdm`).
    #[arg(long, value_name = "P", value_parser = flag_value)]
    project: Vec<String>,
    /// Take the token counts, profiles and implementation starts of the
    /// units it holds from this `index-dispatch` output.
    #[arg(long, value_name = "PATH", value_parser = flag_value)]
    dispatch_index: Option<String>,
    /// Join the units the index lacks to Claude Code transcripts for token
    /// counts.
    #[arg(long)]
    with_tokens: bool,
    /// Exclude items dispatched in FROM..TO (RFC 3339); repeatable.
    #[arg(long, value_name = "FROM..TO", value_parser = flag_value)]
    exclude_window: Vec<String>,
    /// A JSON list of what to exclude: {from, to, reason, citation} for the
    /// items dispatched in a window of time, {project, item, reason} for one
    /// item. The summary on stderr tells which entries matched nothing.
    #[arg(long, value_name = "PATH", value_parser = flag_value)]
    exclusions: Option<String>,
    /// When the `tier` era begins (RFC 3339; default: when rdm's own source
    /// gained phase difficulty). Give it for a plan repo whose users got that
    /// rdm later.
    #[arg(long, value_name = "TIME")]
    tier_era_start: Option<rdm_kernel::Timestamp>,
    /// When the `effort` era begins (RFC 3339; default: when rdm's own source
    /// resolved tiers to model and effort profiles). It must be after the
    /// start of the `tier` era.
    #[arg(long, value_name = "TIME")]
    effort_era_start: Option<rdm_kernel::Timestamp>,
    /// How many item histories to read at once; it changes no result.
    #[arg(long, value_name = "N", value_parser = positive_int, default_value = "6")]
    concurrency: u64,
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
enum JsonOrMarkdown {
    Json,
    Markdown,
}

#[derive(Subcommand)]
enum EstimateEvalCmd {
    /// Sort the corpora's projects into those that tune a prompt, those that
    /// are held out whole and those left out, by a rule on their counts.
    /// Its output is committed as heldout-projects.json. Spends nothing.
    Select(EstSelectArgs),
    /// Build the estimator prompts of one split with the estimator module's own
    /// functions (needs Node). Spends nothing.
    Prompts(EstPromptsArgs),
    /// Pipe each prompt into --rater-cmd, blind (empty cwd, no RDM_ROOT /
    /// RDM_PROJECT), --repeats times, and record what it answers. COST
    /// WARNING: with a `claude -p` rater command each is one paid call. The
    /// same command resumes a run; it exits 3 when failed calls stopped it.
    Rate(EstRateArgs),
    /// Let a scorer give each item of one split five scores from 1 to 5, and
    /// keep them in --cache. COST WARNING: with --scorer-cmd each is one call of
    /// that command, and with `claude -p` a paid one; --scorer spends nothing.
    /// The same command resumes a run; it exits 3 when failed calls stopped it.
    Scores(EstScoresArgs),
    /// Rate the items of one split with a fitted formula over scores that
    /// `estimate-eval scores` or `fit-estimator` made, for `estimate-eval
    /// score`. Prints the counts, the seconds an item and the peak memory. Asks
    /// nobody.
    ApplyFormula(EstApplyArgs),
    /// Score the ratings of the dev split for planning and implementation
    /// apart: the AUC against rework per project and era and combined, with
    /// intervals, and with --baseline the paired difference. No spend.
    /// With --holdout, score a registered candidate on the held-out set, which
    /// it may do once: the run is entered in the committed ledger, and a fixed
    /// rule says whether the candidate is adopted.
    Score(EstScoreArgs),
}

#[derive(clap::Args)]
struct EstCorporaArgs {
    // docs/estimator-history-eval.md#scoring-a-candidate: no default, or the
    // synthetic corpus could be scored by mistake.
    /// Corpus JSONL from `mine-estimate-corpus`; repeatable. An item may occur
    /// in them once.
    #[arg(long, value_name = "PATH", value_parser = flag_value, required = true)]
    corpus: Vec<String>,
    /// A local JSON object that maps each project's name to the label it has
    /// in every output. `rdm` needs none.
    #[arg(long, value_name = "PATH", value_parser = flag_value)]
    projects: String,
}

impl EstCorporaArgs {
    fn corpora(&self) -> Vec<PathBuf> {
        self.corpus.iter().map(PathBuf::from).collect()
    }
}

#[derive(clap::Args)]
struct EstSelectArgs {
    #[command(flatten)]
    corpora: EstCorporaArgs,
    /// Write the selection here instead of stdout.
    #[arg(long, value_name = "PATH", value_parser = flag_value)]
    out: Option<String>,
}

#[derive(clap::Args)]
struct EstStudyArgs {
    #[command(flatten)]
    corpora: EstCorporaArgs,
    /// The directory of the committed study files (default:
    /// <checkout>/tests/fixtures/estimate-history).
    #[arg(long, value_name = "DIR", value_parser = flag_value)]
    registry: Option<String>,
}

impl EstStudyArgs {
    fn registry(&self) -> PathBuf {
        self.registry
            .as_ref()
            .map_or_else(est_study::default_registry, PathBuf::from)
    }

    fn load(&self) -> Result<est_study::Study, String> {
        let projects = std::path::Path::new(&self.corpora.projects);
        est_study::Study::load(&self.corpora.corpora(), projects, &self.registry())
            .map_err(|e| e.to_string())
    }
}

#[derive(clap::Args)]
struct EstPromptsArgs {
    #[command(flatten)]
    study: EstStudyArgs,
    /// Which items to build prompts for.
    #[arg(long, value_enum)]
    split: est_study::Split,
    /// Only for this target; repeatable (default: both).
    #[arg(long, value_enum)]
    target: Vec<Target>,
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
    /// The ratings JSONL. Each finished call is appended at once, and a call
    /// rated there already is not made again.
    #[arg(long, value_name = "PATH", value_parser = flag_value)]
    out: String,
    /// How often each prompt is rated.
    #[arg(long, value_name = "N", value_parser = positive_int, default_value = "3")]
    repeats: u64,
    /// Parallel ratings.
    #[arg(long, value_name = "N", value_parser = positive_int, default_value = "4")]
    concurrency: u64,
    /// The most calls to make now (default: all that are pending).
    #[arg(long, value_name = "N", value_parser = positive_int)]
    max_calls: Option<u64>,
    /// Start no new call after so many failed ones in a row, and exit 3: a
    /// usage limit fails every call.
    #[arg(long, value_name = "N", value_parser = positive_int, default_value = "8")]
    max_consecutive_failures: u64,
    /// Make no call: print those planned, done and pending, and what the
    /// pending ones would take, going by the ones in --out.
    #[arg(long)]
    dry_run: bool,
}

#[derive(clap::Args)]
struct EstScoreArgs {
    #[command(flatten)]
    study: EstStudyArgs,
    /// Ratings JSONL from `estimate-eval rate`, of the dev split, or with
    /// --holdout of the held-out one.
    #[arg(long, value_name = "PATH", value_parser = flag_value)]
    ratings: String,
    /// The ratings of the estimator to compare with, of the same split. With
    /// --holdout they must be those of the baseline in the ledger.
    #[arg(long, value_name = "PATH", value_parser = flag_value)]
    baseline: Option<String>,
    /// Only this target; repeatable (default: every one the ratings are for).
    #[arg(long, value_enum)]
    target: Vec<Target>,
    /// Dispatch index from `index-dispatch`; repeatable. Size ratings are held
    /// against the contexts in it.
    #[arg(long, value_name = "PATH", value_parser = flag_value)]
    dispatch_index: Vec<String>,
    /// Write the misrated items to this JSON file. It names items and quotes
    /// titles, so keep it out of the repository. Not with --holdout.
    #[arg(long, value_name = "PATH", value_parser = flag_value)]
    tails: Option<String>,
    /// Score --candidate on the held-out set and append the run to the
    /// registry's holdout-ledger.jsonl. A candidate has one run per target.
    #[arg(long)]
    holdout: bool,
    /// Who is scored with --holdout: a name in the registry's
    /// holdout-candidates.json.
    #[arg(long, value_name = "NAME", value_parser = flag_value, requires = "holdout")]
    candidate: Option<String>,
    /// Output format.
    #[arg(long, value_enum, default_value = "json")]
    format: JsonOrMarkdown,
}

/// A model on this machine that gives scores.
#[derive(clap::Args)]
struct EstScorerArgs {
    /// The address of the Ollama server on this machine that has the scorer,
    /// such as http://127.0.0.1:11500. Any other address is refused.
    #[arg(long, value_name = "URL", value_parser = flag_value, requires = "scorer_model")]
    scorer: Option<String>,
    /// The scorer's model. One that runs remotely is refused.
    #[arg(long, value_name = "MODEL", value_parser = flag_value, requires = "scorer")]
    scorer_model: Option<String>,
    /// Show the scorer at most so many characters of a text, not counting the
    /// line that says how much is missing (default: 45000).
    #[arg(long, value_name = "N", value_parser = positive_int)]
    max_input_chars: Option<u64>,
    /// Measure the peak memory of the scorer with this shell command, which
    /// prints a number of bytes within 30 seconds (default: macOS's footprint,
    /// and nothing on another system).
    #[arg(long, value_name = "CMD", value_parser = flag_value, requires = "scorer")]
    memory_cmd: Option<String>,
}

impl EstScorerArgs {
    /// Checks the address and the model's name; `None` when neither is given.
    fn address(&self) -> Result<Option<est_local::ScorerAddress>, String> {
        match (&self.scorer, &self.scorer_model) {
            (Some(url), Some(model)) => est_local::ScorerAddress::new(url, model)
                .map(Some)
                .map_err(|e| e.to_string()),
            _ => Ok(None),
        }
    }

    fn max_input_chars(&self) -> Result<usize, String> {
        self.max_input_chars
            .map_or(Ok(est_scorer::MAX_INPUT_CHARS), count)
    }

    /// Asks the server about the model, without sending it any text.
    fn connect(&self, address: est_local::ScorerAddress) -> Result<est_scores::Scorer, String> {
        let port = address.port();
        let model = est_local::LocalModel::connect(address, est_local::TIMEOUT)
            .map_err(|e| e.to_string())?;
        let form = est_forms::form_of(model.capabilities()).ok_or_else(|| {
            format!(
                "{} neither writes text nor decides, so it cannot give scores",
                model.name()
            )
        })?;
        Ok(est_scores::Scorer::Local {
            scorer: Box::new(model.scorer(form, self.max_input_chars()?)),
            gauge: est_memory::Gauge::new(self.memory_cmd.clone(), port),
        })
    }
}

#[derive(clap::Args)]
#[command(group = clap::ArgGroup::new("who").required(true).args(["scorer", "scorer_cmd"]))]
struct EstScoresArgs {
    #[command(flatten)]
    study: EstStudyArgs,
    /// Which items to score.
    #[arg(long, value_enum)]
    split: est_study::Split,
    /// Only for this target; repeatable (default: both).
    #[arg(long, value_enum)]
    target: Vec<Target>,
    #[command(flatten)]
    scorer: EstScorerArgs,
    /// Ask this shell command instead of a model on this machine. The prompt
    /// arrives on its stdin, and it runs blind, as a --rater-cmd does.
    #[arg(long, value_name = "CMD", value_parser = flag_value)]
    scorer_cmd: Option<String>,
    /// The scores JSONL. Each answer is appended at once, and one that it holds
    /// is not asked for again.
    #[arg(long, value_name = "PATH", value_parser = flag_value)]
    cache: String,
    /// How often each item is scored.
    #[arg(long, value_name = "N", value_parser = positive_int, default_value = "1")]
    repeats: u64,
    /// Score only the N longest texts of each target.
    #[arg(long, value_name = "N", value_parser = positive_int)]
    longest: Option<u64>,
    /// Parallel calls of --scorer-cmd (default: 4). A model on this machine
    /// gets one at a time.
    #[arg(long, value_name = "N", value_parser = positive_int, requires = "scorer_cmd")]
    concurrency: Option<u64>,
    /// The most calls to make now (default: all that are pending).
    #[arg(long, value_name = "N", value_parser = positive_int)]
    max_calls: Option<u64>,
    /// Start no new call after so many failed ones in a row, and exit 3.
    #[arg(long, value_name = "N", value_parser = positive_int, default_value = "8")]
    max_consecutive_failures: u64,
    /// Send no text: print the calls planned, done and pending, and what the
    /// pending ones would take, going by the ones in --cache.
    #[arg(long)]
    dry_run: bool,
}

#[derive(clap::Args)]
struct EstApplyArgs {
    #[command(flatten)]
    study: EstStudyArgs,
    /// Which items to rate.
    #[arg(long, value_enum)]
    split: est_study::Split,
    /// The coefficients from `fit-estimator`. They name the scorer.
    #[arg(long, value_name = "PATH", value_parser = flag_value)]
    coefficients: String,
    /// The scores JSONL that has that scorer's answers.
    #[arg(long, value_name = "PATH", value_parser = flag_value)]
    scores: String,
    /// Write the ratings JSONL here. It names items.
    #[arg(long, value_name = "PATH", value_parser = flag_value)]
    out: String,
}

#[derive(clap::Args)]
#[command(group = clap::ArgGroup::new("history").required(true).multiple(true).args(["plan_repo", "corpus"]))]
#[command(group = clap::ArgGroup::new("answers").required(true).args(["scorer", "scores"]))]
struct FitEstimatorArgs {
    /// A plan repo to mine, and a name for it; repeatable. It is mined with
    /// the settings that `mine-estimate-corpus` has by default.
    #[arg(long, value_name = "NAME=DIR", value_parser = flag_value)]
    plan_repo: Vec<String>,
    /// Corpus JSONL from `mine-estimate-corpus`; repeatable.
    #[arg(long, value_name = "PATH", value_parser = flag_value)]
    corpus: Vec<String>,
    /// A local JSON object that maps each project's name to the label it has
    /// in every output, or <plan repo's name>/<project> where two plan repos
    /// have a project of the same name. A project without a label is not
    /// read. `rdm` needs none.
    #[arg(long, value_name = "PATH", value_parser = flag_value)]
    projects: String,
    /// The directory of the committed study files, whose heldout-projects.json
    /// says which projects are not fitted on (default:
    /// <checkout>/tests/fixtures/estimate-history).
    #[arg(long, value_name = "DIR", value_parser = flag_value)]
    registry: Option<String>,
    #[command(flatten)]
    scorer: EstScorerArgs,
    /// The scores JSONL. Each score is appended at once, and one that it holds
    /// is not asked for again.
    #[arg(long, value_name = "PATH", value_parser = flag_value, required_unless_present = "scores", conflicts_with = "scores")]
    cache: Option<String>,
    // docs/guides/refit-estimator.md#what-you-need: scores made elsewhere are
    // for corpora only, so that the text of a plan repo goes to nobody but the
    // scorer on this machine.
    /// Take the scores from this file, such as one from `estimate-eval scores`,
    /// and ask nobody.
    #[arg(long, value_name = "PATH", value_parser = flag_value, conflicts_with_all = ["plan_repo", "scorer_model", "max_input_chars", "compare_recorded"])]
    scores: Option<String>,
    /// Only this target; repeatable (default: both).
    #[arg(long, value_enum)]
    target: Vec<Target>,
    /// The seed that sorts the roadmaps into folds.
    #[arg(long, value_name = "N", default_value = "1")]
    seed: u64,
    /// Compare the formula with the difficulty that held-out items carried, for
    /// the projects that heldout-projects.json does not name. It decides
    /// nothing.
    #[arg(long)]
    compare_recorded: bool,
    /// Write the coefficients here.
    #[arg(long, value_name = "PATH", value_parser = flag_value)]
    out: String,
    /// Write the report, in Markdown, here instead of stdout.
    #[arg(long, value_name = "PATH", value_parser = flag_value)]
    report: Option<String>,
    /// Write each fitted item's level by a formula that was fitted without its
    /// roadmap, as ratings for `estimate-eval score`. It names items.
    #[arg(long, value_name = "PATH", value_parser = flag_value)]
    out_of_fold: Option<String>,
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
    /// Save the run as baseline NAME with its pins; refused when NAME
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
    /// slugs too), and sessions whose runs record a source checkout, or
    /// which without runs worked in a directory, that slugifies to it;
    /// repeatable and comma-separated.
    #[arg(long, value_name = "PREFIX", value_parser = flag_value, allow_hyphen_values = true)]
    exclude_project_slug: Vec<String>,
    /// Archive the sessions without Workflow runs as well.
    #[arg(long)]
    all_sessions: bool,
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
        all_sessions: a.all_sessions,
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
    let code = refuter_agreement::run(
        &options,
        &checkout_root(),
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
    let code = replay::run(&options, &mut std::io::stdout(), &mut std::io::stderr())?;
    Ok(ExitCode::from(code))
}

/// The plan repo at `root`, or `$RDM_ROOT`.
fn plan_repo(root: Option<&str>) -> Result<rdm_store_git::GitStore, String> {
    let root = match root {
        Some(r) => PathBuf::from(r),
        None => std::env::var_os("RDM_ROOT")
            .map(PathBuf::from)
            .ok_or("no plan repo: pass --root or set RDM_ROOT")?,
    };
    rdm_store_git::GitStore::new(&root)
        .map(|s| s.with_kinds(rdm_devtools::kinds()))
        .map_err(|e| format!("cannot open the plan repo {}: {e}", root.display()))
}

/// The projects `--project` names, or `$RDM_PROJECT`, or `rdm`.
fn projects_of(project: &[String]) -> Result<Vec<String>, String> {
    let projects = if project.is_empty() {
        vec![std::env::var("RDM_PROJECT").unwrap_or_else(|_| "rdm".to_owned())]
    } else {
        comma_split(project)
    };
    if projects.is_empty() {
        return Err("--project names no project".to_owned());
    }
    Ok(projects)
}

fn index_dispatch_cmd(a: &IndexDispatchArgs) -> Result<(), String> {
    let archive = PathBuf::from(&a.archive);
    // An archive that is not there would index as one that holds no session.
    if !archive.is_dir() {
        return Err(format!(
            "--archive {} is not a directory",
            archive.display()
        ));
    }
    let result = est_index::index(
        &plan_repo(a.root.as_deref())?,
        &rdm_transcript::FsTranscriptSource::new(archive),
        &est_index::IndexOptions {
            projects: projects_of(&a.project)?,
            concurrency: count(a.concurrency)?,
        },
    )?;
    emit(a.out.as_deref(), &est_corpus::to_jsonl(&result.records)?)?;
    err(&serde_json::to_string(&result.summary).map_err(|e| e.to_string())?);
    Ok(())
}

fn mine_estimate_cmd(a: &MineEstimateArgs) -> Result<(), String> {
    let projects = projects_of(&a.project)?;
    let eras = est_miner::EraBounds::new(a.tier_era_start, a.effort_era_start)
        .map_err(|e| format!("--tier-era-start / --effort-era-start: {e}"))?;
    let mut exclusions = match &a.exclusions {
        Some(p) => est_miner::load_exclusions(std::path::Path::new(p))?,
        None => Vec::new(),
    };
    for w in &a.exclude_window {
        exclusions.push(est_miner::Exclusion::Window(est_miner::parse_window_flag(
            w,
        )?));
    }
    let store = plan_repo(a.root.as_deref())?;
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
            projects,
            exclusions,
            eras,
            index: match &a.dispatch_index {
                Some(p) => est_index::load_index(std::path::Path::new(p))?,
                None => Vec::new(),
            },
            tokens: source
                .as_ref()
                .map(|s| s as &dyn rdm_transcript::transcript::TranscriptSource),
            concurrency: count(a.concurrency)?,
        },
    )?;
    emit(a.out.as_deref(), &est_corpus::to_jsonl(&result.items)?)?;
    err(&serde_json::to_string(&result.summary()).map_err(|e| e.to_string())?);
    Ok(())
}

fn estimate_select(a: &EstSelectArgs) -> Result<est_study::Selection, est_study::StudyError> {
    let labels = est_study::Labels::load(std::path::Path::new(&a.corpora.projects))?;
    est_study::select(&est_study::load_corpora(&a.corpora.corpora())?, &labels)
}

/// Scores and returns the report. A held-out run is in the ledger by then.
fn estimate_score(s: &EstScoreArgs) -> Result<String, String> {
    let study = s.study.load()?;
    let mut index = Vec::new();
    for path in &s.dispatch_index {
        index.extend(est_index::load_index(std::path::Path::new(path))?);
    }
    let index = (!s.dispatch_index.is_empty()).then_some(index.as_slice());
    let ratings = std::path::Path::new(&s.ratings);
    let baseline = s.baseline.as_ref().map(std::path::Path::new);
    let render = |report: &est_report::Report| match s.format {
        JsonOrMarkdown::Json => est_report::render_json(report),
        JsonOrMarkdown::Markdown => Ok(est_report::render_markdown(report)),
    };
    if s.holdout {
        let registry = s.study.registry();
        let request = est_holdout::Request {
            registry: &registry,
            candidate: s.candidate.as_deref(),
            ratings,
            baseline,
            targets: &s.target,
            index,
            tails: s.tails.is_some(),
        };
        let sealed = est_holdout::score(&study, &request).map_err(|e| e.to_string())?;
        let report = render(&(&sealed).into())?;
        // The date is only a note, so the local one will do.
        let entries = sealed.entries(jiff::ZonedDateTime::now().date());
        entries
            .and_then(|entries| est_holdout::append(&registry, &entries))
            .map_err(|e| e.to_string())?;
        return Ok(report);
    }
    let scored = est_score::score_dev(&study, ratings, baseline, &s.target, index)
        .map_err(|e| e.to_string())?;
    if let Some(path) = &s.tails {
        let tails: std::collections::BTreeMap<&str, &est_score::Tails> = scored
            .targets
            .iter()
            .map(|t| (t.target.name(), &t.tails))
            .collect();
        let json = serde_json::to_string_pretty(&tails).map_err(|e| e.to_string())?;
        fs::write(path, json + "\n").map_err(|e| format!("cannot write --tails {path:?}: {e}"))?;
    }
    render(&(&scored).into())
}

fn estimate_scores(s: &EstScoresArgs) -> Result<ExitCode, String> {
    let address = s.scorer.address()?;
    let study = s.study.load()?;
    let scorer = match (address, &s.scorer_cmd) {
        (Some(address), _) => s.scorer.connect(address)?,
        (None, Some(command)) => est_scores::Scorer::Command {
            command: command.clone(),
            max_input_chars: s.scorer.max_input_chars()?,
            timeout: est_rate::RATER_TIMEOUT,
        },
        (None, None) => return Err("--scorer is missing".to_owned()),
    };
    let id = scorer.id();
    let mut jobs = est_scores::jobs(
        &study,
        s.split,
        &Target::chosen(&s.target),
        scorer.form(),
        id.max_input_chars,
    )
    .map_err(|e| e.to_string())?;
    if let Some(n) = s.longest {
        jobs = est_scores::longest(jobs, count(n)?);
    }
    let options = est_scores::ScoreOptions {
        cache: PathBuf::from(&s.cache),
        repeats: count(s.repeats)?,
        concurrency: match s.scorer_cmd {
            Some(_) => count(s.concurrency.unwrap_or(4))?,
            None => 1,
        },
        max_calls: s.max_calls.map(count).transpose()?,
        max_consecutive_failures: count(s.max_consecutive_failures)?,
    };
    if s.dry_run {
        out(&est_scores::dry_run(&id, &jobs, &options)?);
        return Ok(ExitCode::SUCCESS);
    }
    let run = est_scores::score(&scorer, &jobs, &options, &mut std::io::stderr())?;
    let figures =
        est_scores::Figures::of(&run.cache, &id.definition_sha256, &jobs, options.repeats);
    out(&format!(
        "calls made: {}, of which {} failed; taken from the scores file: {}; peak memory: {}",
        run.calls,
        run.failed,
        run.cached,
        figures.peak()
    ));
    if let Some(why) = &run.stopped {
        err(why);
    }
    Ok(ExitCode::from(run.exit_code()))
}

fn estimate_apply(a: &EstApplyArgs) -> Result<(), String> {
    let study = a.study.load()?;
    let text = fs::read_to_string(&a.coefficients)
        .map_err(|e| format!("cannot read the coefficients {}: {e}", a.coefficients))?;
    let coefficients = est_formula::Coefficients::parse(&text)
        .map_err(|e| format!("cannot use the coefficients {}: {e}", a.coefficients))?;
    let applied = est_apply::apply(
        &study,
        a.split,
        &coefficients,
        &refuter_agreement::corpus::sha256(&text),
        &est_scores::Cache::load(std::path::Path::new(&a.scores))?,
    )?;
    emit(Some(&a.out), &est_corpus::to_jsonl(&applied.ratings)?)?;
    emit(None, &applied.summary())
}

fn estimate_eval_cmd(a: &EstimateEvalArgs) -> Result<ExitCode, String> {
    match &a.command {
        EstimateEvalCmd::Select(s) => {
            let selection = estimate_select(s).map_err(|e| e.to_string())?;
            let json = serde_json::to_string_pretty(&selection).map_err(|e| e.to_string())?;
            emit(s.out.as_deref(), &(json + "\n"))?;
        }
        EstimateEvalCmd::Prompts(p) => {
            let study = p.study.load()?;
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
            let prompts = est_prompt::build_prompts(
                &study,
                p.split,
                &Target::chosen(&p.target),
                &mut node,
                &refuter_agreement::corpus::sha256(&lib_text),
            )
            .map_err(|e| e.to_string())?;
            node.shutdown()?;
            emit(p.out.as_deref(), &est_corpus::to_jsonl(&prompts.records)?)?;
            err(&serde_json::to_string(&prompts.summary).map_err(|e| e.to_string())?);
        }
        EstimateEvalCmd::Rate(r) => {
            let prompts = est_prompt::load_prompts(std::path::Path::new(&r.prompts))?;
            let code = est_rate::rate(
                &est_rate::RateOptions {
                    rater_cmd: r.rater_cmd.clone(),
                    out: PathBuf::from(&r.out),
                    repeats: count(r.repeats)?,
                    concurrency: count(r.concurrency)?,
                    max_calls: r.max_calls.map(count).transpose()?,
                    max_consecutive_failures: count(r.max_consecutive_failures)?,
                    timeout: est_rate::RATER_TIMEOUT,
                    dry_run: r.dry_run,
                },
                &prompts,
                &mut std::io::stdout(),
                &mut std::io::stderr(),
            )?;
            return Ok(ExitCode::from(code));
        }
        EstimateEvalCmd::Scores(s) => return estimate_scores(s),
        EstimateEvalCmd::ApplyFormula(a) => estimate_apply(a)?,
        EstimateEvalCmd::Score(s) => emit(None, &estimate_score(s)?)?,
    }
    Ok(ExitCode::SUCCESS)
}

/// Mines and reads what `fit-estimator` was given.
fn fit_history(a: &FitEstimatorArgs) -> Result<est_refit::History, String> {
    let labels =
        est_study::Labels::load(std::path::Path::new(&a.projects)).map_err(|e| e.to_string())?;
    let mut names = std::collections::BTreeSet::new();
    let mut sources = Vec::new();
    for repo in &a.plan_repo {
        let (name, dir) = repo
            .split_once('=')
            .filter(|(name, dir)| !name.is_empty() && !dir.is_empty())
            .ok_or_else(|| format!("--plan-repo {repo:?} is not <name>=<dir>"))?;
        if !names.insert(name) {
            return Err(format!("two plan repos are called {name:?}"));
        }
        let store = plan_repo(Some(dir))?;
        sources.push(est_refit::Source::mined(&store, name, &labels)?);
    }
    if !a.corpus.is_empty() {
        let paths: Vec<PathBuf> = a.corpus.iter().map(PathBuf::from).collect();
        sources.push(est_refit::Source::corpora(&paths, &labels)?);
    }
    let registry = a
        .registry
        .as_ref()
        .map_or_else(est_study::default_registry, PathBuf::from);
    est_refit::History::new(sources, &registry)
}

fn fit_estimator_cmd(a: &FitEstimatorArgs) -> Result<ExitCode, String> {
    // Before any plan is read.
    let address = a.scorer.address()?;
    let history = fit_history(a)?;
    let connect = || match &address {
        Some(address) => a.scorer.connect(address.clone()),
        None => Err("--scorer is missing".to_owned()),
    };
    let answers = match (&a.scores, &a.cache) {
        (Some(scores), _) => {
            est_refit::Answers::File(est_scores::Cache::load(std::path::Path::new(scores))?)
        }
        (None, Some(cache)) => est_refit::Answers::Scorer {
            make: &connect,
            options: est_scores::ScoreOptions {
                cache: PathBuf::from(cache),
                repeats: 1,
                concurrency: 1,
                max_calls: None,
                max_consecutive_failures: 8,
            },
        },
        (None, None) => return Err("--cache is missing".to_owned()),
    };
    let options = est_refit::Options {
        targets: Target::chosen(&a.target),
        seed: a.seed,
        compare_recorded: a.compare_recorded,
    };
    let done = match est_refit::refit(&history, &answers, &options, &mut std::io::stderr())? {
        est_refit::Outcome::Stopped(why) => {
            err(&why);
            return Ok(ExitCode::from(refuter_agreement::dispatch::EXIT_STOPPED));
        }
        est_refit::Outcome::Done(done) => done,
    };
    emit(a.report.as_deref(), &done.report.render())?;
    let Some(coefficients) = &done.coefficients else {
        let mut why = "no target could be fitted; the report says why".to_owned();
        if std::path::Path::new(&a.out).exists() {
            why.push_str(&format!(
                ". {} is from an earlier fit, and was left as it was",
                a.out
            ));
        }
        return Err(why);
    };
    if let Some(path) = &a.out_of_fold {
        emit(Some(path), &est_corpus::to_jsonl(&done.out_of_fold)?)?;
    }
    let text = coefficients.render().map_err(|e| e.to_string())?;
    emit(Some(&a.out), &text)?;
    Ok(ExitCode::SUCCESS)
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
        Cmd::MineRefuterCorpus(a) => mine_cmd(a).map(|()| ExitCode::SUCCESS),
        Cmd::ArchiveTranscripts(a) => archive_cmd(a).map(|()| ExitCode::SUCCESS),
        Cmd::RefuterAgreement(a) => agreement_cmd(a),
        Cmd::LabelRefuterCorpus(a) => label_cmd(a),
        Cmd::ReplayRefuterCorpus(a) => replay_cmd(a),
        Cmd::IndexDispatch(a) => index_dispatch_cmd(a).map(|()| ExitCode::SUCCESS),
        Cmd::MineEstimateCorpus(a) => mine_estimate_cmd(a).map(|()| ExitCode::SUCCESS),
        Cmd::EstimateEval(a) => estimate_eval_cmd(a),
        Cmd::FitEstimator(a) => fit_estimator_cmd(a),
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
