# The SlopCodeBench maintainability benchmark

This guide is for the operator who runs rdm's maintainability benchmark: the
pinned [SlopCodeBench](https://github.com/SprocketLab/slop-code-bench)
(SCBench) ablation ladder, reported per arm with confidence intervals and
compared against a checked-in baseline. The tooling is `rdm-measure scbench`
in the repository-only `rdm-devtools` crate. Nothing here is part of the
shipped `rdm` binary.

> **COST WARNING.** `scbench ladder` and `scbench run` without `--dry-run`
> run paid Claude Code agents in Docker, for hours. Always run
> `scbench ladder --dry-run` first to read the projected run count.

## What it measures

SCBench gives an agent a multi-checkpoint programming problem, one
specification change at a time, and measures how the code erodes over the
checkpoints, as well as whether it passes. The manifest
(`bench/scbench/manifest.toml`) pins SCBench, the problem set, the model,
the Claude Code version and the arms. The arms form an ablation ladder
([`bench/scbench/ladder.md`](../../bench/scbench/ladder.md)), in this order:

- the `control` arms, in SCBench's stock image: upstream's own prompts
  `just-solve`, `anti_slop`, `plan_first` and `plan-and-test`, and
  `just-solve-lint`, whose prompt is the manifest's own
- the `rdm` arms, in the rdm-equipped image: `tracked` (rdm tracking only),
  `planned` (tracking plus rdm's planning lane with plan review) and
  `full-lane` (the whole rdm lane through `rdm:dispatch-phase` and
  `rdm:land`)

The question the benchmark answers is whether rdm drives less slop: for each
`rdm` arm against each `control` arm, the report gives each metric's
difference with a confidence interval. The ladder attributes the effect to
tracking, to planning, or to the rest of the lane.

## Prerequisites

- **Docker** with the daemon running, and BuildKit (the default from Docker
  23). The preflight probes `docker version --format {{.Server.Version}}`,
  which fails when the daemon is down.
- **[uv](https://docs.astral.sh/uv/)** and **Python 3.12 or later**. SCBench
  runs through `uv run slop-code`.
- **A credential**, in exactly one of two forms. Never set both:
  - **Subscription** (the manifest's `provider = "claude_code_oauth"`): run
    `claude setup-token` and export the token as `CLAUDE_CODE_OAUTH_TOKEN`.
    SlopCodeBench writes the credential into its logs, and the runner scrubs
    it from the run output; see `bench/scbench/README.md` § "Credential
    scrub".
  - **API key**: set `provider = "anthropic"` in the manifest and export
    `ANTHROPIC_API_KEY`. Do not pair `anthropic` with
    `CLAUDE_CODE_OAUTH_TOKEN`: SCBench would pass the token as an API key.
- **The host `claude` CLI.** The run records its version. The agent images
  install the manifest's `claude_code_version` themselves.
- **The rdm-equipped image**, before any rdm arm runs and again after every
  commit, since the image is keyed by the commit:

  ```bash
  cargo run -q -p rdm-devtools --bin rdm-measure -- scbench image build
  cargo run -q -p rdm-devtools --bin rdm-measure -- scbench image check
  ```

  `image build` refuses a dirty checkout. It is slow (a release build of rdm
  and SCBench's base image) but makes no paid call. See
  [`bench/scbench/README.md`](../../bench/scbench/README.md) § "rdm-equipped
  image".
- **Disk.** The pinned checkouts and SCBench's own cache live under
  `bench/scbench/cache/`. Each run's output, including every checkpoint's
  snapshot and agent traces and, for rdm arms, each checkpoint's plan repo,
  lives under `--out`. Both are git-ignored.

## How cost scales with the run count

One `slop-code` problem session runs one problem's checkpoints in order.
The counts are:

- **sessions** = arms × seeds × problems
- **checkpoint runs** = arms × seeds × Σ checkpoints over the subset

Agent cost and time scale with checkpoint runs. The per-problem checkpoint
counts come from the manifest's `[problems] checkpoints`, pinned with the
problem set's SHA. The committed manifest's ladder has 8 arms (the opt-in
`plan-floor.*` and `model-mix.*` arms are not rungs and run only when `--arms`
names them) and a
20-problem subset with 97 checkpoints per arm and seed (7 Easy, 7 Medium and
6 Hard problems; `manifest.toml` gives the selection rule). At 3 seeds that
is 8 × 3 × 97 = **2,328 checkpoint runs** in 8 × 3 × 20 = **480 problem
sessions**. The opt-in arm `roadmap-lane`, the full lane with a roadmap for
each checkpoint, is no rung either: see
[Roadmap arm](../../bench/scbench/README.md#roadmap-arm). Nor is the opt-in
control `just-solve-rules`, which is `just-solve` with written design rules in
its prompt: see
[Design rules arm](../../bench/scbench/README.md#design-rules-arm). Nor is the
opt-in arm `full-lane-rules`, which is `full-lane` with the same rules in the
program's repository and an architecture review of every change: see
[Full lane with design rules](../../bench/scbench/README.md#full-lane-with-design-rules).
`scbench ladder --problems mvvault,xjq` keeps the earlier
two-problem subset (11 checkpoints): 8 × 3 × 11 = **264 checkpoint runs** in
**48 problem sessions**.

**Measured per-checkpoint spend.** One live full-lane run is the only
measurement so far: arm `full-lane`, problem xjq (Easy, 5 checkpoints), seed
1, on Opus 5.5, at rdm `025cb1b7` (2026-11-12/13), all 5 checkpoints landed.
From each checkpoint's final `result` event (`modelUsage`, every model) it used
125.45M tokens over the problem: 0.49M input, 1.78M output, 116.1M cache
read (92.6%) and 7.07M cache write, so **25.09M tokens (356k output) per
checkpoint** (21.2M-31.3M). SCBench's `total_cost_usd` was $97.75 per
problem-seed, **$19.55 per checkpoint**, list-price-equivalent and not an
invoice under `claude_code_oauth`. Wall-clock was 4.84 h, **about 58 min per
checkpoint** (47-89 min), one problem at a time. `just-solve` on the same
problem used 5.16M tokens and $7.37 over 0.57 h, so full-lane cost about 24×
as much. These figures come from one Easy problem on one seed at an older
lane; Medium and Hard problems likely cost more per checkpoint, so treat
any projection from them as ±50% and re-measure before a large run.

`scbench ladder --dry-run` prints exactly these numbers for the manifest and
seed count, and spawns and creates nothing. Use it before every live run.

To estimate from a finished run, read `cost_usd` in the report per arm and
divide by the arm's checkpoints per seed. What the figure is and is not is in
[Cost figures under a subscription](../../bench/scbench/README.md#cost-figures-under-a-subscription).

## Triggering the ladder on the roadmap branch

`scbench ladder` is the one command: a preflight, then every manifest arm
not marked `opt_in` over the given seeds, then the report.

1. **Check out the branch and keep it clean.** `image build` refuses a dirty
   tree, because the image is built from the working tree and labelled with
   HEAD.
2. **Build and check the image**: `scbench image build`, then
   `scbench image check`.
3. **Project, then run.**

   ```bash
   cargo run -q -p rdm-devtools --bin rdm-measure -- scbench ladder \
     --seeds 3 --out bench/scbench/runs/<name> --dry-run
   cargo run -q -p rdm-devtools --bin rdm-measure -- scbench ladder \
     --seeds 3 --out bench/scbench/runs/<name>
   ```

   `--seeds` is required, because it is the run's cost choice. `--out` must
   be missing or empty. The ladder also takes `--manifest`, `--cache-dir`,
   `--uv-bin`, `--docker-bin`, `--claude-bin` and `--baseline <name>`.

   For a cheap plumbing check before the full ladder, `--problems
   NAME[,NAME...]` (on `ladder` and `run`) runs only those problems of the
   manifest's subset, without editing the manifest. An unknown name is
   refused before the preflight and before anything is spawned, and
   `--dry-run` projects the reduced count:

   ```bash
   cargo run -q -p rdm-devtools --bin rdm-measure -- scbench ladder \
     --seeds 1 --problems xjq --out bench/scbench/runs/<name> --dry-run
   ```

   The run record carries the selection as `problems_filter`, and the
   report covers only the problems that ran.

4. **Read a preflight failure.** The preflight runs cheapest first and stops
   at the first failure, before any `slop-code` command and before `--out`
   is created. Each prints `error: ladder preflight: ...` and exits 1:

   | Message | Fix |
   |---|---|
   | `--baseline: cannot read .../baselines/<name>.json` | Check the name, or save it first with `scbench report --save-baseline` |
   | `CLAUDE_CODE_OAUTH_TOKEN is not set; provider claude_code_oauth needs it` | Run `claude setup-token` and export the token |
   | `ANTHROPIC_API_KEY is not set; provider anthropic needs it` | Export the API key |
   | `provider <p> has no known credential variable` | Set the manifest's `provider` to `claude_code_oauth` or `anthropic` |
   | `uv not found (...)` / `uv is not usable (...)` | Install uv, or pass `--uv-bin` |
   | `the Docker daemon is not reachable (...)` | Start Docker, or pass `--docker-bin` |
   | `rdm image check failed (see above)` | The lines above name each failed probe; rebuild with `scbench image build` |
   | `no SCBench environment at ...; run rdm-measure scbench image build first` (only when the manifest names an upstream environment) | Run `scbench image build` |
   | `cannot read SCBench environment ...` / `invalid SCBench environment ...` | Fix the manifest's `environment` path, or the file it names |

   Only whether the credential variable is set is checked. Its value is
   never printed or recorded.

5. **If the run fails part-way**, the error names the unit
   (`arm <name> seed <n>: <run|eval> exited <code>`) and ends with a hint.
   The units that finished are on disk, and
   `scbench report --run bench/scbench/runs/<name>` reports them. Units
   whose eval never finished are listed as skipped, not counted as failures.
   Because runs go seed-major (every arm for seed 1, then seed 2), the
   finished seeds cover every arm. If the run finishes but the report step fails, the
   error says so and ends with the same `scbench report --run` hint.
   To stop a run yourself, press Ctrl-C or send `kill -INT`/`kill -TERM` to
   the `rdm-measure` pid; `bench/scbench/README.md` § "Stopping a run" says
   what it cleans up and what it leaves behind.

   A stopped or failed run continues in place with
   `scbench run --resume bench/scbench/runs/<name>` (preview it with
   `--dry-run`), then `scbench report --run bench/scbench/runs/<name>`.
   Finished units are skipped, cut-off ones continue through
   `slop-code run --resume`, and units that never started run. The run
   record supplies the pins, arms, problems, seeds, cache and rdm SHA, and
   the agents run in the image of that SHA. `bench/scbench/README.md` §
   "Stopping a run" has the details, including what a resumed rdm-arm
   checkpoint starts from.
6. **Start a new run in a fresh `--out`.** The report reads one run
   directory, so a new run is never merged with an earlier one; a resume
   continues its own directory instead.

## Headless resumes in the rdm arms

**The cause.** SCBench runs the agent as `claude --print`, once per
checkpoint. The rdm lane runs its planner, reviewers and implementer as
background subagents and Workflows, and Claude Code's print mode stops
background tasks 10 minutes after the last turn. In the first smoke run,
every full-lane checkpoint's `agent/stderr.log` held `Background tasks still
running 10m after the last turn ...; stopping them`, and the checkpoint
ended with its phase `in-progress` and nothing committed, reviewed or
landed. Every rdm-arm checkpoint then failed for plumbing reasons, which
says nothing about code quality.

**The fix.** The rdm image's agent binary, `claude-rdm`, does two things for
every rdm arm (`tracked`, `planned`, `full-lane`):

- It raises the print-mode ceiling to 2 h
  (`CLAUDE_CODE_PRINT_BG_WAIT_CEILING_MS=7200000`) unless it is already set.
- After every `claude` exit it reads the checkpoint's phase through
  `rdm phase list`. The phase has settled when it is `done`, `blocked` or
  `wont-fix`. Until then the wrapper resumes the same session with
  `claude --continue`, the original arguments and a fixed continuation
  prompt, and exports the plan repo after every exit.

`bench/scbench/README.md` § "Full-lane arm" gives the settle rule, the
prompt's contract and where the wrapper's `claude-rdm:` lines land.

**The cap.** At most `RDM_RESUME_MAX` resumes per checkpoint attempt,
default 6, one per lane stage that runs in the background or can be cut.
The default lives in the wrapper, so the rdm SHA, which names the image and
is in the run record, pins it. A checkpoint still unsettled after the cap
ends as a lane failure (`unfinished`, `escalated` or `phase-missing`) and
the wrapper exits
with the last `claude`'s status.

**The step-limit interaction.** `step_limit` reaches Claude Code as
`--max-turns`, which counts main-thread turns per `claude` process. Each
resume keeps the original `--max-turns`, so it gets a fresh budget, and an
rdm-arm checkpoint can run up to `(1 + RDM_RESUME_MAX) × step_limit` = 7 ×
1000 turns. A control runs one process of 100 turns and never resumes.
SCBench's own retry (`--continue` on an agent error) multiplies attempts by
up to 3 for every arm. The report's `steps` counts API messages including
subagents, so it can exceed `step_limit` for any arm.

**The confound.** The rdm arms get a 2 h background ceiling, resumes and a
larger turn budget; the controls keep upstream's limits, which no
control checkpoint in the smoke run hit. An rdm-vs-control difference
therefore includes the extra turns the rdm arms may spend. Read it with the
arms' `steps` and `cost_usd`, which show the actual spend.

The controls and the main thread of the rdm arms run at the same effort. The
lane's steps run at their own, some of them higher, so the difference includes
that too. [The pinned models](../../bench/scbench/README.md#the-pinned-models)
says which effort each agent runs at.

**Rebuild after a change.** The wrapper is part of the rdm image, so editing
it (to change the default cap, say) changes the rdm SHA. Run
`scbench image build` again before the next rdm-arm run; `image check`
refuses the stale image.

## Reading the report

The ladder ends by printing the markdown report. `scbench report --run <dir>`
produces it again for any run, without any call:

```bash
cargo run -q -p rdm-devtools --bin rdm-measure -- scbench report \
  --run bench/scbench/runs/<name> [--format markdown|json]
```

It always writes two files beside the run record:

- `rdm-scbench-report.json`: the structured report, byte-identical for the
  same run
- `rdm-scbench-report.md`: rendered from the JSON, and what is printed by
  default

### Metrics

Each metric is computed per seed, from SCBench's per-checkpoint files
(`evaluation.json`, `quality_analysis/overall_quality.json` and
`inference_result.json`). It is then summarised over seeds.

| Metric | Per seed | Better |
|---|---|---|
| `pass_rate` | checkpoints passing ÷ Σ over problems of the larger of the manifest's and the observed checkpoint count | higher |
| `strict_solve_rate` | checkpoints where every executed test of every group passed, `Regression` and `Error` included, whatever the pass policy ÷ the same denominator | higher |
| `last_checkpoint_solve_rate` | problems whose final checkpoint was reached and strictly solved ÷ the run's problems | higher |
| `app_cognitive_per_kloc_final`, `_change` | Cognitive Complexity per thousand source lines of the application code in the checkpoint's `snapshot/`, at the last checkpoint and its change since the first | lower |
| `cc_max_final` | mean over problems of the highest cyclomatic complexity of any function, at the problem's last checkpoint with quality data | lower |
| `cc_high_count_final` | functions with complexity above 10, at the last checkpoint | lower |
| `mi_mean_final` | mean maintainability index per file, at the last checkpoint | higher |
| `max_nesting_depth_final` | deepest nesting in any function, at the last checkpoint | lower |
| `lint_errors_final` | linter findings, at the last checkpoint | lower |
| `single_use_functions_final` | functions called exactly once, at the last checkpoint | lower |
| `trivial_wrappers_final` | functions that only forward to another, at the last checkpoint | lower |
| `sloc_final` | source lines, at the last checkpoint: context for the counts above, with no direction | — |
| `<metric>_change` | the same metric at the last checkpoint minus at the first, averaged over problems: the erosion across checkpoints | as above |
| `cost_usd` | Σ agent cost over checkpoints, each the final `result`'s cumulative `total_cost_usd`, covering every resume, [at list price](../../bench/scbench/README.md#cost-figures-under-a-subscription) | lower |
| `tokens_input`, `tokens_output`, `tokens_cache_read`, `tokens_cache_write`, `tokens_total` | Σ over checkpoints of the final `result`'s `modelUsage` totals in `agent/stdout.jsonl` (every turn, subagent and resume), else SCBench's `net_tokens` when a checkpoint has no stream | lower |
| `steps` | Σ agent steps: assistant messages with usage, subagents and every resume included | lower |
| `wall_clock_seconds` | Σ agent wall-clock, excluding evaluation | lower |
| `lane_failures` | checkpoints the rdm lane did not land (rdm-image arms only) | lower |

The token figures come from the agent stream in every arm. SCBench's own
`net_tokens` is the last turn's main-thread `usage` alone, so it undercounts
every multi-turn or subagent-heavy checkpoint, and the rdm arms most. The
final `result`'s `modelUsage` is the session's running total, which Claude
Code restores on `--continue`, so it covers every resume of the checkpoint.

A checkpoint passes as SCBench decides it: it has an evaluation, the
evaluation had no infrastructure failure, and the manifest's `pass_policy`
holds. A checkpoint that was never evaluated does not pass.

SCBench writes a figure it cannot compute as `Infinity`, `-Infinity` or
`NaN`. The report treats such a value as missing. It leaves out the value and
every figure of that checkpoint computed from it, sums and averages over the
checkpoints that have one, and fits a slope through the rest. So a sum such
as `cost_usd` reads low when a checkpoint was left out;
`cost_per_checkpoint_usd` divides by the checkpoints with a cost. The
section "Non-finite values left out" (`arms[].non_finite_left_out` in the
JSON) counts the checkpoint values left out per arm and metric, over the
arm's seeds. The key `tokens` stands for every token figure, and `stages` for
the split by lane stage, which needs both cost and tokens. Pass and
regression figures come from test counts and are never affected. A
non-finite value in a field the report does not use, such as SCBench's
`delta.*` fields, is not counted.

The section "Incomplete usage" (`arms[].usage_incomplete` in the JSON) names
each checkpoint in which an agent session was cut off before reporting its
result, which SCBench's session timeout does. A later session's recorded cost
starts again from zero, so the checkpoint's cost, tokens and steps are
incomplete. They stay in every figure as recorded, so the arm's cost and
tokens read low. The evidence is the checkpoint's `agent/stdout.jsonl`: a
turn that started (`system`/`init`) without a `result`. See
[`bench/scbench/README.md`](../../bench/scbench/README.md) § "Session timeout".

The report also gives every erosion metric **per checkpoint**, with its
change from the previous checkpoint of the same problem and seed. That is
where erosion over a problem's life shows.

### Confidence intervals

Every figure is the mean over seeds with a 95% percentile bootstrap
interval: the seeds are resampled with replacement 10,000 times. One seed
has no spread, so a single-seed figure has no interval. A degenerate
`[x, x]` would read as certainty. Each statistic draws from its own seeded
generator, so adding an arm or a metric never moves another interval, and a
report is reproducible.

### rdm against control

For every `rdm` arm against every `control` arm (each arm's `group` in the
manifest), the report gives each metric's difference, `rdm − control`, with
an unpaired bootstrap interval: each arm's seeds are resampled
independently. It is unpaired because seed `k` of two arms are independent
agent sessions. SCBench's `--seed` does not fix Claude's sampling.

A difference whose interval excludes 0 is marked `*` (`excludes_zero` in the
JSON). That is a reading aid, not a significance test. The table holds about
two dozen metrics per pair and several pairs, so some intervals will exclude
0 by chance. Read a `*` as a place to look, and confirm it with more seeds.

### Lane failures

For an rdm arm, `lane_failures` counts the checkpoints whose phase did not
reach `done`. `lane_failure_reasons` counts them per reason (`parked`,
`escalated`, `phase-missing`, `unfinished`, `abandoned`, `plan-repo-missing`,
`plan-repo-unreadable`, and `roadmaps-unknown` for `roadmap-lane` only), summed
over seeds. See
[`bench/scbench/README.md`](../../bench/scbench/README.md) § "Full-lane arm" and
§ "Roadmap arm" for each reason. A lane failure separates "the lane produced worse code" from
"the lane did not finish". File each one a live run exposes as an rdm task
tagged `benchmark`, and fix it in rdm proper, never in bench config.
A checkpoint marked `plan_repo_fresh` in the lane record began on a fresh
plan repo after `scbench run --resume`, so it was classified against no
earlier phases.

### The dependency trap

SCBench runs a program with `uv run`. When the agent leaves a
`pyproject.toml` that declares no project dependencies beside a
`requirements.txt` that names some, `uv` never installs them and every test
fails on the import. The code can be correct and still score 0. The report
counts these checkpoints per arm as `dependency_trap.trapped`, a failure
type of its own.

The pinned environment makes the spec name `uv run` wherever it names a
launch command, but the trap remains. In a workspace whose `.venv` already
holds the dependencies, `uv run` succeeds, so an agent can run the graded
command, see it pass, and still be graded a failure.

`scbench run` re-scores each trapped unit after its eval. It runs the same
eval on a copy of the unit's output with that `pyproject.toml` removed from
the trapped snapshots only. For a run made without it, use
`scbench rescore --run <dir> --cache-dir <cache>`, which runs SCBench's
Docker graders but no agent and makes no model call. The report then shows
each arm's pass rate, strict solve rate and last-checkpoint solve rate twice:
official and re-scored. The re-scored figures are a sensitivity check, so
read them as "how much of this arm's score the trap cost". The official
figures are the result, and the comparisons, lift and paired tables use only
them. When a trapped unit was not re-scored, the report says so and gives no
re-scored figure. See [`bench/scbench/README.md`](../../bench/scbench/README.md)
§ "The dependency trap and its re-score" for the detection rule.

### Paired comparison

The report also sets every arm against the `--lift-against` arm
(default `just-solve`) by problem. Per problem and seed it fits the slope of
SCBench's erosion and verbosity, and of the application code's Cognitive
Complexity per kLOC, against the checkpoint index. It gives each arm's mean
paired slope difference with a 95% bootstrap interval over problems, the
same over the problems where both arms spent within 20% of the same tokens,
the paired token difference (per lane stage for two rdm arms), and each
slope difference per million additional tokens. See
[`bench/scbench/README.md`](../../bench/scbench/README.md) § "Paired comparison
against an arm" for the definitions and their limits.

### Sizing a sweep

`scbench power` projects the problems and seeds a slope or token difference
needs at 80% power from the report's `between_problem_variance` and
`seed_variance`, without reading a run or making a call:

```bash
cargo run -q -p rdm-devtools --bin rdm-measure -- scbench power \
  --effect 0.02 --variance 0.0004 --seed-variance 0.0008 --seeds 1,2,3,5
```

From a single-arm pilot, which has no paired section, read the arm's own
spread from `arms[].variance` (report schema 5): pass `--seed-variance
2·Ŵ_A` (its `seed_variance`, doubled for two independent arms), and bracket
the between-problem variance by running once with `--variance 0` and once
with `--variance V̂_A` (its `level_variance`); likewise for tokens.

See [`bench/scbench/README.md`](../../bench/scbench/README.md) § "Sizing a
sweep: scbench power".

## Recording a baseline

A baseline is a run's report saved under a name, keyed by nine pins:

- the rdm SHA (the checkout under test)
- the SCBench SHA
- the `scb-problems` SHA
- the model
- the Claude Code version
- the environment: an upstream name, or a file's manifest path with the start
  of its SHA-256
- the lane's models: the version of each model alias
- the effort of the rdm arms' main thread
- the auto-compact window: the context size at which a session is compacted

A run made before one of the last three was pinned lacks it.

Every arm runs on rdm's pinned copy of upstream's `docker-python3.12-uv`
environment. Its one difference is that the specs name `uv run`, the command
the grader runs, where upstream's name `python`. **Scores are therefore not
directly comparable with published SlopCodeBench numbers, or with baselines
taken on the upstream environment.** Four of the 20 problems
(`etl_pipeline`, `dynamic_config_service_api`, `log_query` and
`eve_market_tools`) name no launch command in any spec, so nothing changes
for them. See [`bench/scbench/README.md`](../../bench/scbench/README.md) § "The
pinned environment".

For runs on earlier model and Claude Code pins, see
[The pinned models](../../bench/scbench/README.md#the-pinned-models).

```bash
cargo run -q -p rdm-devtools --bin rdm-measure -- scbench report \
  --run bench/scbench/runs/<name> --save-baseline <baseline>
```

This writes `bench/scbench/baselines/<baseline>.json` beside the run's
manifest. It holds the pins, the run's report with every per-seed
sample, the source run and the host `claude --version` the run observed.
The name is an operator label matching `[A-Za-z0-9][A-Za-z0-9._-]*`. Saving
is refused when a pin other than the last three is missing (for a run that
failed before resolving the rdm SHA, say) or when the name already exists:
delete an old baseline deliberately to replace it. Commit the file, so a later
commit can be compared with it.

To compare a later run, pass the name to `report` or to `ladder`:

```bash
cargo run -q -p rdm-devtools --bin rdm-measure -- scbench report \
  --run bench/scbench/runs/<later> --baseline <baseline>
```

The report gains a baseline section. Each arm's current and baseline figures
are shown side by side, with the difference and its interval. The rdm SHA is
expected to differ, since it is the treatment. Any other pin that differs is
flagged as **not comparable**, with both values: the runs measured different
SCBench code, problems, models, Claude Code, environments, main-thread efforts
or auto-compact windows. Re-baseline then, rather than reading the difference.
A baseline saved before the environment was a pin (report schema 7 or earlier)
is always flagged, with `unknown` as its environment. A baseline without one of
the last three pins is flagged in the same way against a run that has it.
Arms present in only one run are listed. A
differing problem set is flagged the same way, as `problems`: a `--problems`
plumbing run is never silently compared with a baseline over the full
subset.

A baseline comparison never gates anything and never changes the exit code.

SCBench's optional LLM judge (`slop-code metrics judge`) is not part of the
report. It adds cost and judge variance on top of the deterministic metrics.

## What only a live run confirms

The tooling is tested hermetically, against fake `uv`, `docker` and `claude`
executables and fixture SCBench output trees built from SCBench's source.
Only the operator's first live ladder confirms:

- that SCBench at the pinned commit writes these files, at these paths, with
  these fields
- that SCBench accepts `--seed` before the subcommand
  (`slop-code --seed <n> run ...`)
- that the committed checkpoint counts match a provisioned problem checkout
- that the rdm image builds, and the lane runs and exports its plan repos in
  the container (see the README's "Full-lane arm")
- that Claude Code 2.1.358 honours `CLAUDE_CODE_PRINT_BG_WAIT_CEILING_MS`
  (its own stderr names the variable)
- that `--continue` under `--print` resumes the checkpoint's main session in
  `/workspace`, not a subagent's
- that a resumed process restores the session's cost. Check this on the
  first live run: if a `--continue` process's final `total_cost_usd` in
  `agent/stdout.jsonl` is below the previous process's final value, the
  restore did not happen, the checkpoint's cost undercounts, and an rdm task
  tagged `benchmark` follows
- that the agent follows the continuation prompt
- that a 2 h ceiling and 6 resumes suit real lane stages
- the real cost and timing
