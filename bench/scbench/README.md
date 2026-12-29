# SCBench control-arm runner

`rdm-measure scbench run` drives [SlopCodeBench](https://github.com/SprocketLab/slop-code-bench)
(SCBench) from the pinned manifest in this directory. Each selected manifest
arm gets one `slop-code run` and one `slop-code eval` per seed. The arms are the ablation
ladder described in [`ladder.md`](ladder.md). Four arms are upstream's own
control prompts: `just-solve`, `anti_slop`, `plan_first` and `plan-and-test`.
The `tracked` and `planned` arms add rdm tracking, then rdm's planning lane.
The `full-lane` arm (see "Full-lane arm") runs the full rdm lane.

**Benchmark guide.** [`docs/guides/scbench-benchmark.md`](../../docs/guides/scbench-benchmark.md)
is the operator's guide: prerequisites, how cost scales, triggering
`scbench ladder` on the roadmap branch, reading the report and recording a
baseline. This README is the reference for the runner itself.

> **COST WARNING.** `scbench run` without `--dry-run` runs paid Claude Code
> agents in Docker. Each arm runs every problem in the subset, and every
> checkpoint of each problem, once per seed. Cost scales with
> arms × seeds × problems × checkpoints, and a run takes hours. Use
> `--dry-run` first: it prints the projected run count.

## What is pinned

`manifest.toml` holds every value a result depends on:

- the SCBench commit and the `scb-problems` commit
- the provider, the session's model (Claude Opus 5.6) and the version of each
  model alias the rdm lane names (Claude Opus 5.6, Claude Sonnet 5.6 and
  Claude Fable 5.2)
- the effort of the control arms, the effort of the rdm arms' main thread, and
  the context size at which a session is compacted
- the Claude Code version installed in the agent image (2.1.358)
- the pass policy, the environment and the cost limits
- the problem subset, each problem's checkpoint count
  (`[problems] checkpoints`, from its `config.yaml` at the pin), and the arms

The runner builds the `slop-code` run config and agent config from the
manifest alone. No SCBench default decides anything, so the manifest always
describes the configuration that would run.

### The pinned models

Each file in `models/` describes one model, and is the only place of its id
(`internal_name`) and its list prices. The manifest names files, never an id
or a price.

- **The session's model** is `[agent] model`, defined by `[agent] model_file`
  (`models/opus-5.6.yaml`). It runs the main thread of every arm. The pinned
  SCBench has no Opus 5.6 entry and loads models only from its own
  `configs/models/`, so the runner copies this file there. It is the only
  addition rdm makes to the SCBench checkout.
- **The lane's models.** The rdm lane starts its agents on an alias: `opus`,
  `sonnet` or `fable`. `[agent.lane_models]` names the model file each alias
  stands for. In every rdm arm the runner sets
  `ANTHROPIC_DEFAULT_<ALIAS>_MODEL` to that file's id, which Claude Code uses
  before anything else, so an alias is one version for the whole run. SCBench
  never loads these files, so they are not copied.
- **The effort.** Which effort an agent runs at depends on where it runs:

  | Agent | Effort | Set by |
  |---|---|---|
  | Every agent of a control arm | `medium` | `[agent] thinking` |
  | The main thread of an rdm arm | `medium` | `[rdm] session_effort` |
  | A step of the lane | the effort the lane resolves for the step | its agent definition, or the workflow that starts it |
  | An agent that an rdm arm's main thread starts with no effort of its own | on the session's model the main thread's, on another model that model's default | Claude Code |

  For a control arm SCBench sets `CLAUDE_CODE_EFFORT_LEVEL`, because the
  session's model file says `thinking_style: effort`. That variable outranks
  every other setting, so it would also override the lane's steps. For an rdm
  arm the runner therefore gives SCBench the preset `none`, which leaves the
  variable unset, and passes `--effort` to Claude Code. SCBench's own output
  says `thinking: none` for such an arm. That does not mean that it ran without
  thinking.
- **The auto-compact window.** `[agent] auto_compact_window` is the context
  size in tokens at which Claude Code compacts a session. The runner sets
  `CLAUDE_CODE_AUTO_COMPACT_WINDOW` to it in every arm, and it applies to
  subagents too. `400000` is Claude Code's own default for the pinned models.
  It is pinned because that default is being rolled out, so two runs could
  differ. A value under 100000 is refused, because Claude Code would use 100000
  instead.

**What the efforts mean for a comparison.** The controls and the main thread
of an rdm arm work at the same effort. The lane's steps work at their own,
some of them higher. That is part of the lane, so it is part of what an rdm
arm is compared for.

`haiku` is not accepted as an alias: its price depends on the length of each
prompt, which a model file's flat prices cannot express.

The runner reads every model file before it spawns anything, and refuses one
that is missing or does not parse. It writes the ids and prices it read into
the run record (`models`), and `--dry-run` prints them. To move an alias to
another version, add its model file and change the path in the manifest. The
`claude_code_version` must know the model: Claude Code gives one it does not
know the price of its default model.

**Runs on other pins.** A run whose record has no `session_effort` ran every
agent at `[agent] thinking`, the lane's steps included, and left the
auto-compact window to Claude Code. Those runs have `thinking` at `xhigh` in
their record, and are not comparable with later ones.

Runs on these pins are not comparable with runs on
Opus 5.5, Sonnet 5.5 and Claude Code 2.1.322: the models and the program that
drives them both differ. `models/opus-5.5.yaml` stays for those runs, and is
not edited. A run that recorded no prices is reported with the prices in that
file, and `--resume` accepts the file only while its SHA-256 is the recorded
one.

### The pinned environment

Every arm runs in `environments/docker-python3.12-uv-run.yaml`. It is a copy
of upstream's `docker-python3.12-uv` config at the pinned SCBench commit, with
one setting changed: `agent_command` is `uv run`, where upstream has `python`.

Upstream shows the agent one launch command and grades with another. A
checkpoint's spec said `python xjq.py ...`, while the grader ran
`uv run xjq.py`. Now the spec names the command the grader runs. The grader's
side is unchanged, and so are the image names, because `name` is still
`python3.12`.

What it does not do:

- **It does not remove the dependency trap, or make it visible to the agent.**
  See "The dependency trap and its re-score".
- **It does not reach every problem.** The command appears only where a spec
  uses upstream's `entry_command` placeholder. No checkpoint of
  `etl_pipeline`, `dynamic_config_service_api`, `log_query` or
  `eve_market_tools` does, so those agents still see no launch command. In
  most other problems only some checkpoints show it.

**Comparability.** The agent reads a different spec, so scores are not
directly comparable with published SlopCodeBench numbers, or with runs and
baselines on the upstream environment. The environment is one of the report's
pins, so a comparison against such a baseline is flagged.

In the manifest, an `environment` ending in `.yaml` is a file, relative to the
manifest unless absolute; anything else names a config in the SCBench
checkout. The runner copies a file to `<out>/environment.yaml` and passes that
path to `slop-code`. `scbench run --dry-run` shows both paths under
`plan.environment_file`, and each unit's `run_config.environment`. A file that
is missing or does not parse is refused before anything is spawned.

To see a problem's specs as an agent does, render them from the cached SCBench
checkout. This starts no container and makes no model call:

```bash
cd bench/scbench/cache/slop-code-bench
SCBENCH_PROBLEMS_PATH="$PWD/../scb-problems" SCBENCH_HOME="$PWD/../scbench-home" \
  uv run slop-code utils render-prompts -p configs/prompts/just-solve.jinja \
  -e <rdm checkout>/bench/scbench/environments/docker-python3.12-uv-run.yaml \
  -o <dir> --problem xjq
grep -n 'xjq.py \[' <dir>/part_1.md   # uv run xjq.py [OPTIONS] QUERY [INFILE]
```

When the manifest's SCBench commit changes, copy the environment again from
the new commit and make the same one change.

## Prerequisites

- Docker, with the daemon running. The runner probes
  `docker version --format {{.Server.Version}}`, which fails when the daemon
  is down.
- [`uv`](https://docs.astral.sh/uv/) and Python 3.12 or later.
- A credential:
  - **Subscription** (the manifest's `provider = "claude_code_oauth"`): run
    `claude setup-token` and export the token as `CLAUDE_CODE_OAUTH_TOKEN`.
    Or keep it in 1Password and run every subcommand through
    `bench/scbench/run.sh <subcommand> ...`, which reads it with `op read`
    from `op://rdm-dev/claude-token/credential` (override with
    `SCBENCH_CLAUDE_TOKEN_REF`) into the runner's environment only, then
    `exec`s the built `rdm-measure`. The token still reaches disk in
    SlopCodeBench's logs; see "Credential scrub" below.
  - **API key**: set `provider = "anthropic"` in the manifest and export
    `ANTHROPIC_API_KEY`. Do not pair `anthropic` with
    `CLAUDE_CODE_OAUTH_TOKEN`; SCBench would pass the token as an API key.
- The host `claude` CLI. The runner records its version. The agent image
  installs the manifest's `claude_code_version` itself.

### Credential scrub

SlopCodeBench logs the whole `docker exec` line, credential included, into
each problem's `infer.log`, and the pinned checkout is not patched. So after
every `slop-code` call the runner makes (`run`, `eval`, and `build-agent`
under `scbench image build`), whatever its exit status, it reads the
provider's credential (`CLAUDE_CODE_OAUTH_TOKEN` or `ANTHROPIC_API_KEY`) from
its own environment and rewrites every regular file under that call's
directory: `<out>/<arm>/seed-<n>/` for a run or eval, `<cache>/scbench-home`
and `<cache>/rdm-image/<sha>/` for an image build. Each occurrence becomes
`***redacted***`. Gzip files are decoded, scrubbed and re-encoded; tar
archives (the exported plan repos) are masked at the value's length, so they
still extract. Symlinks are not followed, and an unset or empty credential
changes nothing.

Not covered: a value inside a zlib-compressed git object within a
plan-repo tar. A `cannot scrub the credential from <path>` line on stderr means that
file could not be read or rewritten and may still hold the credential:
delete it by hand.

## Running

The one trigger is `scbench ladder`: a preflight that fails before any
spend (the credential variable, `uv`, the Docker daemon and, when an arm
runs in the rdm image, `scbench image check`), then `scbench run` over every
manifest arm not marked `opt_in` with the given seeds, then `scbench report`:

```bash
# The projected run count, the preflight it would run, and the plan.
cargo run -q -p rdm-devtools --bin rdm-measure -- scbench ladder \
  --seeds 3 --out bench/scbench/runs/<name> --dry-run

# The paid run.
cargo run -q -p rdm-devtools --bin rdm-measure -- scbench ladder \
  --seeds 3 --out bench/scbench/runs/<name> [--baseline <name>]
```

`--seeds` is required. A preflight failure prints
`error: ladder preflight: ...` before any `slop-code` command and before
`--out` is created. The guide lists each failure and its fix.

`scbench run` runs selected arms directly. From the rdm checkout:

```bash
# Print the plan: provisioning, probes, model copy, and each arm's configs
# and commands. Spawns nothing and creates nothing.
cargo run -q -p rdm-devtools --bin rdm-measure -- scbench run \
  --out bench/scbench/runs/<name> --dry-run

# The paid run: every arm not marked opt_in, one seed.
cargo run -q -p rdm-devtools --bin rdm-measure -- scbench run \
  --out bench/scbench/runs/<name>

# Two arms, three seeds each.
cargo run -q -p rdm-devtools --bin rdm-measure -- scbench run \
  --arms just-solve,full-lane --seeds 3 --out bench/scbench/runs/<name>

# The cheap plumbing check: one arm, one problem, one seed.
cargo run -q -p rdm-devtools --bin rdm-measure -- scbench run \
  --arms just-solve --problems xjq --out bench/scbench/runs/<name>
```

`--out` is required and must be missing or empty. The runner refuses a used
directory, so a finished run is never overwritten.

Other flags:

- `--arms NAME[,NAME...]` (repeatable) runs only those manifest arms, always
  in manifest order whatever order they are listed in; an unknown name is
  refused before anything runs. The default is every arm not marked
  `opt_in` (see "Variants and sweeps"); an opt-in arm runs only when
  `--arms` names it, and `scbench ladder`, which takes no `--arms`, never
  runs one.
- `--problems NAME[,NAME...]` (repeatable; `scbench ladder` takes it too)
  runs only those problems of the manifest's `[problems] subset`, in
  manifest order. An unknown or empty selection is refused before anything
  is read, spawned or created, naming the subset's problems. The run behaves
  as if the manifest's subset (and its `checkpoints`) held only those
  problems: each unit's `run.yaml`, the `--dry-run` projection, the rdm
  arms' plan-repo copies, the run record's `manifest` and the report all see
  only them. The default is every subset problem.
- `--seeds N` runs each selected arm with seeds 1 to N (default 1). The seed
  reaches SCBench as its global `--seed` option:
  `slop-code --seed <n> run ...` and `slop-code --seed <n> eval ...`.
- `--workers N` (`scbench ladder` takes it too; default 1) runs up to N of
  one unit's problems at once: the runner passes `--num-workers N` to each
  unit's `slop-code run` when N is 2 or more, and nothing at 1. Units (arm ×
  seed) still run one after another, so seed-major order and the stop path
  are unchanged; a stop signals SCBench's whole process group, workers
  included. `0` is refused. The run record and the `--dry-run` projection
  carry `workers`. N concurrent agent containers need the host's CPU and
  memory.
- `--manifest PATH` (default `bench/scbench/manifest.toml`)
- `--cache-dir DIR` (default `bench/scbench/cache`)
- `--uv-bin`, `--docker-bin`, `--claude-bin` to choose the executables

The runner:

1. resolves the rdm SHA from the checkout holding the manifest
2. probes the `uv`, Docker and `claude` versions
3. clones or fetches both pinned repositories under `--cache-dir` and checks
   out each pin
4. copies the model file into the SCBench checkout
5. for seed 1, runs each arm in manifest order, then does the same for seed
   2, and so on; an interrupted run's finished seeds therefore cover every arm

`--dry-run` also prints `seeds`, `selected_arms` and `projection`: the arms,
seeds, per-problem checkpoint counts, `sessions` (arms × seeds × problems,
one `slop-code` problem run each) and `checkpoint_runs`
(arms × seeds × checkpoints).

It stops at the first failing step with a non-zero exit. A unit failure is
reported as `error: arm <name> seed <n>: <run|eval> exited <code>`. Units that
already finished stay on disk.

### Stopping a run

**How to stop.** Press Ctrl-C in the run's terminal, or send `kill -INT` or
`kill -TERM` to the `rdm-measure` pid (under `run.sh` that is `run.sh`'s own
pid, since it `exec`s the runner). The same applies to `scbench ladder`. Do
not use `kill -9`, and do not signal `slop-code` itself: only the runner
knows what to clean up.

**What happens.** Each `slop-code` command runs in its own process group,
with `TMPDIR` set to a fresh scratch directory. On SIGINT, SIGTERM or SIGHUP
the runner:

1. forwards the same signal to `slop-code`'s whole process group (SCBench's
   worker processes included);
2. waits up to 10 s (`--stop-grace-secs N`; `0` kills at once), then kills the
   group;
3. removes the Docker containers that mount this run's scratch directory,
   and only those: every container SCBench starts bind-mounts directories
   under it, so another run's containers, even from the same images, are
   left alone;
4. scrubs the unit's `seed-<n>` directory of the credential, as after every
   `slop-code` call;
5. exits 1 with
   `error: arm <name> seed <n>: interrupted by <SIG> during <run|lane|eval> (problems ...)`,
   saying whether `slop-code` exited on the signal or was killed after the
   grace, and how many containers were removed.

A signal between steps (probes, provisioning, the lane's copy of the plan
repos) starts nothing more and is reported the same way.

**What is left behind.** The partial `<out>/<arm>/seed-<n>/`, scrubbed; an
`interrupted` entry on that unit in `rdm-scbench-run.json` (signal, step,
time, whether it was killed, the removed container ids); and in
`scbench report --run <out>` a skipped-run line
`not finished: interrupted by <SIG> during <step>`. Finished units report as
usual. A new run cannot reuse that `--out`; continue the stopped run there
with `--resume` instead (below).

**What is not covered.** `kill -9` of the runner (nothing can clean up); a
stop during `ladder`'s `image check` container; and a container whose mounts
do not lie under the scratch directory. When the runner cannot list, inspect
or remove containers, or none mounted the scratch directory, it says so on
stderr: check `docker ps` for SlopCodeBench containers.

#### Resuming a stopped run

A run stopped by a signal, a usage limit or a lost login continues in its
own directory, paying only for what is left:

```bash
# Preview: each unit's action and, per cut-off unit, the checkpoints left.
bench/scbench/run.sh run --resume bench/scbench/runs/<name> --dry-run
# Continue it.
bench/scbench/run.sh run --resume bench/scbench/runs/<name>
```

(`rdm-measure scbench run --resume <out>` is the same command without
`run.sh`'s credential handling.) The dry run spawns nothing and writes
nothing. Each unit (arm x seed) gets one action:

| Action | When | What runs |
|---|---|---|
| `skip` | it finished (run, eval, any dependency-trap re-score) | nothing |
| `rescore` | it finished, but its re-score is still pending | the re-score only |
| `continue` | its `slop-code run` finished, but not its lane, eval or re-score | the lane, eval and re-score |
| `resume` | its run was cut off (SCBench's `output/config.yaml` exists) | `slop-code run --resume <out>/<arm>/seed-<n>/output`, then the lane, eval and re-score |
| `start` | it never started | the unit, as a fresh run would run it |

`slop-code run --resume` keeps every checkpoint that finished (a snapshot
and an inference result without an error) and re-runs the first one that
did not and everything after it. The dry run's checkpoint counts follow the
same rule, but SlopCodeBench's own detection decides in the end (it also
re-runs a checkpoint whose prompt changed).

**What comes from the record.** The run record supplies everything that
decides what the run measures: the manifest pins, arms, problems, seeds, the
cache directory and the rdm SHA. So `--out`, `--manifest`, `--cache-dir`,
`--arms`, `--problems` and `--seeds` are refused with `--resume`, before
anything is spawned. A run made before the record carried `cache_dir` has
it recovered from the installed model file's path. `--workers` may change,
since concurrency does not change a problem's treatment; the resume records
the value it used and leaves the run's own `workers` as it was.
`--uv-bin`, `--docker-bin`, `--claude-bin` and `--stop-grace-secs` are
accepted as for a run.

**The environment.** A resume keeps the run's own environment, whatever the
checkout's manifest names now. A run made on an environment file reads its
`<out>/environment.yaml`, even if the source file is gone. A run made on an
upstream name stays on that name. Switching it would change the prompts, so
SlopCodeBench would re-run, and pay again for, every finished checkpoint whose
spec shows the command, and one run would mix two treatments. To move to the
pinned environment, start a fresh run.

**The models.** The pinned lane models and the prices come from the record
too, so a model file edited since the run started changes neither. A run
recorded without `models` stays without pins, as it started.

**The efforts and the auto-compact window.** These come from the record as
well, in each unit's recorded configs. A run recorded without them keeps every
agent at `[agent] thinking` and sets no window, as it started.

**The image.** Units that run an agent run in the image named from the
record's rdm SHA (`slop-code:claude_code-<version>-rdm.<sha>-<env>`), never
the checkout's HEAD, so every seed of one run measures the same lane. A
missing image is refused before any spend, and the error gives the command
that builds it. For a run made at an older SHA, build from a checkout at
that SHA:

```bash
git worktree add <dir> <sha>
rdm-measure scbench image build --manifest <dir>/bench/scbench/manifest.toml --cache-dir <cache>
```

**What the record says.** Each resume appends a `resumes` entry: when it
started and finished, its `workers`, its probe versions, and which units it
`skipped`, `rescored`, `continued`, `resumed` (with each problem's
`finished` checkpoints, how many are `left` and where it resumes from) and
`started_fresh`. A unit picked up again moves its `interrupted` entry to
`previous_interruptions`. A resume that is itself stopped leaves its entry's
`finished` null and the unit `interrupted` as before, and `--resume` again
continues it. `scbench report` reports a resumed unit like any finished
unit.

**What a resumed checkpoint starts from.** SlopCodeBench resumes a problem
in a new container, with the last finished checkpoint's snapshot (its code
and `.git`) restored into the workspace and a fresh Claude home. For an rdm
arm the plan repo is not in that snapshot: it lived in the stopped
container, outside the graded directory, so the wrapper starts a fresh one,
with no `solution` roadmap and none of the earlier phases. The resumed
checkpoint has the code but not the plan history, so it is not quite the
treatment an uninterrupted checkpoint gets. The run record lists each such
checkpoint under the unit's `plan_repo_restarts`, and its lane record marks
it `plan_repo_fresh` (classified against no earlier phases). Decide whether
a resumed rdm-arm unit is acceptable evidence for the comparison at hand.

**Caveats.** SlopCodeBench deletes the cut-off checkpoint's directory before
it re-runs it, so the stopped attempt's spend is not in the report. A
checkpoint that ended with an error before the stop (for example at a usage
limit) is re-run, not kept.

### Session timeout

Every arm's `agent.yaml` sets `timeout: 86400`, so SlopCodeBench lets one
agent session run for 24 hours. The longest checkpoint recorded so far took
under 4 hours.

**Why it is set.** Without it SlopCodeBench waits 2 hours. It then kills only
its own `docker exec` client, leaves the agent running in the container, and
retries with `claude --continue`. Two sessions then edit one workspace, the
retry spends extra tokens, and the checkpoint's recorded cost starts again
from zero. Slower arms are hit more often, which would bias a comparison.

**What the report says.** `scbench report` names each checkpoint in which a
session was cut off before reporting its result, under "Incomplete usage"
(`usage_incomplete` per arm in the JSON). The checkpoint's cost, tokens and
steps are incomplete, and every figure still includes them as recorded. A
timeout is the usual cause; a `claude` process that died is named too.

**Runs made without it.**

- `--resume` of a run recorded without the timeout keeps the 2-hour limit, so
  one run never mixes two timeouts. Its cut-off checkpoints are named in the
  report.
- A baseline does not record the timeout. Comparing a run with a baseline
  saved before it was set gives no warning; only the rdm SHA shows the
  difference. For a session under 2 hours the timeout has no effect.

### Run, then evaluate

Each arm runs `slop-code run --no-evaluate`, then `slop-code eval <run_dir>`
as a separate step. SCBench's `eval` exits 1 with "No problems to evaluate"
when everything is already evaluated, so splitting the two gives exactly one
of each per arm. It also means a failed evaluation can be re-run without
paying for inference again. From the cached SCBench checkout:

```bash
cd bench/scbench/cache/slop-code-bench
SCBENCH_PROBLEMS_PATH="$PWD/../scb-problems" SCBENCH_HOME="$PWD/../scbench-home" \
  uv run slop-code --seed <n> eval <out>/<arm>/seed-<n>/output --overwrite
```

### The dependency trap and its re-score

SCBench launches a Python program as `uv run <entry>.py`. When the
checkpoint's snapshot holds a `pyproject.toml`, `uv` builds the environment
from it and ignores `requirements.txt`. So a `pyproject.toml` that only
configures tools (say `[tool.pytest.ini_options]`) leaves every requirement
uninstalled, and every test fails on the import. The task prompt asks for
dependencies in `requirements.txt`, and nothing the agent reads says that `uv`
ignores that file, so an agent can fall into this with correct code. A
full-lane calibration on xjq scored 0 of 5 checkpoints this way; the same eval
with that one file removed solved 2 of 5.

Naming the graded command in the spec (see "The pinned environment") does not
make the trap visible from the agent's workspace. Checked in
`slop-code:python3.12` with a program importing a dependency that only
`requirements.txt` lists: `uv run app.py` succeeds where the workspace's
`.venv` already holds the dependency, and fails with `ModuleNotFoundError` in
a fresh workspace like the grader's. So an agent can run the exact graded
command, see it pass, and still be graded a failure. The trap check and the
re-score therefore stay necessary.

`uv run` also leaves an untracked `uv.lock` in the workspace. A full-lane
checkout, which must be clean for `rdm:land`, has to commit or ignore it
before landing.

A checkpoint **hits the dependency trap** when its `snapshot/` has both:

- a `pyproject.toml` that declares no project dependencies: no `[project]`
  table, or a `[project]` whose `dependencies` is missing or empty (the file
  is parsed as TOML; one that does not parse is not counted as a trap), and
- a `requirements.txt` naming at least one requirement: a line that, without
  its `#` comment, is neither empty nor an option such as `-r` or
  `--index-url`.

The rule reads only those two files.

After a unit's eval, `scbench run` checks its checkpoints. When any hits the
trap it re-scores the unit:

1. it copies `seed-<n>/output/` to `seed-<n>/rescored/`, leaving out every
   earlier `evaluation*` entry and `quality_analysis/` at the top and in each
   checkpoint directory, so the eval does not skip the copy as already
   evaluated;
2. it deletes `pyproject.toml` from the trapped checkpoints' snapshots, and
   only those;
3. it runs the unit's own eval command, with the same cwd and environment,
   against the copy:
   `uv run slop-code --seed <n> eval <out>/<arm>/seed-<n>/rescored --pass-policy <policy> --no-live-progress`;
4. once that eval exits 0, it writes `rescored/rdm-rescore.json` naming the
   trapped checkpoints, the eval argv and the time.

The original `output/` is never written to, so the official score never
changes. A re-score that fails for any reason other than a signal is reported
on stderr, and the run carries on: the report then says the re-score was not
run. A signal during the re-score stops the run as it would during any
other step. `--dry-run` shows each unit's `rescore` step (`dir`, `eval`,
`when`) in the plan.

To re-score an existing run without running any agent, for example one made
before this step existed:

```bash
export DOCKER_HOST="$(docker context inspect --format '{{.Endpoints.docker.Host}}')"
cargo run -q -p rdm-devtools --bin rdm-measure -- scbench rescore \
  --run bench/scbench/runs/<name> --cache-dir bench/scbench/cache [--dry-run]
```

`scbench rescore` re-scores every finished unit that has a trapped
checkpoint, as above, replacing an earlier `rescored/` copy. It makes no
model call, but it runs SCBench's Docker graders. `--dry-run` prints each
unit's trapped checkpoints and eval command as JSON and creates nothing.
`--cache-dir` must be the cache the run used. It stops on Ctrl-C as
`scbench run` does.

## Where output lands

```
bench/scbench/
  cache/                      # git-ignored
    slop-code-bench/          # the SCBench checkout, at the pin
    scb-problems/             # the problem checkout (SCBENCH_PROBLEMS_PATH)
    scbench-home/             # SCBench's own cache (SCBENCH_HOME)
  runs/<name>/                # --out; git-ignored under bench/scbench/runs
    rdm-scbench-run.json      # the run record
    environment.yaml          # the run's copy of the manifest's environment file
    <arm>/
      agent.yaml              # the generated agent config, shared by the seeds
      docker.j2               # rdm arms only: the rendered agent template
      prompt.jinja            # prompt_from = "manifest" arms: the rendered prompt
      seed-<n>/               # one per seed
        run.yaml              # the generated run config (save_dir is seed-<n>)
        output/               # SCBench's own run directory, layout untouched
        rescored/             # only for a dependency-trapped unit: the re-scored copy
        plan-repos/<problem>/<checkpoint>/  # rdm arms only: each checkpoint's plan repo
```

The run record `rdm-scbench-run.json` sits beside the arm directories, never
inside SCBench's `output/` trees. It holds:

- `schema: 5`, `seeds` (`[1, ..., n]`) and `selected_arms`
- `problems_filter`: the problems `--problems` selected, in manifest order,
  or `null` without it; the record's `manifest.problems` is then narrowed to
  them, as its arms are to `--arms`
- every manifest pin, and the manifest path
- the rdm SHA
- the observed `uv`, Docker and `claude` versions
- the model file's source, installed path and SHA-256
- `models`: the id each lane alias was pinned to (`lane`) and every pinned
  model's names and prices (`prices`), as read when the run started; `null`
  in a record before schema 5, whose aliases were not pinned
- `environment_file`: the same three for the environment file, or `null` when
  the manifest names one of the SCBench checkout's environments
  (`manifest.agent.environment` holds the manifest's value either way)
- one entry per unit (arm and seed) in run order, with its `seed`, `group`,
  `verify` (the verify command the arm ran under, `[rdm] verify`; `null` for
  a stock-image arm whose prompt does not name it), generated configs and run directory, and `finished`: the time its eval
  exited 0, `null` until then
- for an rdm arm, each checkpoint's copied plan repo and lane
  classification (`lane`, see "Full-lane arm")
- every command spawned, with its working directory, `SCBENCH_*`
  environment, exit code and timestamps

It is rewritten after every command, so a failed run still records the
command that failed.

## Reporting a run

```bash
cargo run -q -p rdm-devtools --bin rdm-measure -- scbench report \
  --run bench/scbench/runs/<name> [--format markdown|json] \
  [--save-baseline <name>] [--baseline <name>] [--lift-against <arm>]
```

`scbench report` makes no call. It reads the run record and each finished
unit's SCBench checkpoint tree (`evaluation.json`,
`quality_analysis/overall_quality.json`, `quality_analysis/files.jsonl`,
`quality_analysis/symbols.jsonl` and `inference_result.json` per
checkpoint, plus the token totals of the final `result` event in
`agent/stdout.jsonl` when the checkpoint has one, and the Python files under
the checkpoint's `snapshot/` when SCBench kept it), then writes `rdm-scbench-report.json` and
`rdm-scbench-report.md` beside the run record and prints the chosen format
(default markdown). Per arm it gives the checkpoint pass rate (under the
manifest's `pass_policy`), the hidden regression tests' outcome, the
erosion metrics at the last checkpoint and their change since the first
(for application code, for the tests, and as SCBench scored the whole
snapshot), the application erosion per checkpoint with its change from the
previous one, cost, tokens, agent wall-clock and the lane-failure count.
Each figure carries a 95% bootstrap interval over seeds.
A value SCBench recorded as `Infinity`, `-Infinity` or `NaN` is left out of
every figure and counted per arm and metric (`non_finite_left_out`, report
schema 7; see [`docs/guides/scbench-benchmark.md`](../../docs/guides/scbench-benchmark.md)
§ "Metrics").
A checkpoint whose agent session was cut off is named per arm
(`usage_incomplete`, report schema 9; see "Session timeout" above): its cost,
tokens and steps are incomplete.
A model whose recorded cost was not at list price is corrected and named per
arm (`cost_corrections`, report schema 10; see "Cost figures under a
subscription").
It also gives every `rdm` arm's difference from every `control` arm, with an
interval. A unit whose eval never finished is listed under `skipped_runs`
rather than counted. A phase 1 to 4 run record (one seed, no `schema`) is
still read.

The report covers the problems the run ran, as its record's
`manifest.problems` names them, and carries them as `problems` with the
run's `problems_filter`. A run made with `--problems xjq` reports xjq alone:
no other problem counts toward the pass-rate denominator, the lane failures
or the per-checkpoint rows. The markdown header lists the problems, marked
`(--problems)` when filtered.

`--save-baseline <name>` also writes `baselines/<name>.json` beside the
run's manifest, keyed by nine pins: the rdm, SCBench and `scb-problems` SHAs,
the model, the Claude Code version, the environment, the lane's models, the
effort of the rdm arms' main thread and the auto-compact window. It is refused
when a pin other than the last three is missing or the name already exists. `--baseline <name>` renders the run
beside that baseline and flags any non-rdm pin that differs, and a differing
problem set (a `--problems` run against a full one, say) as `problems`.
Neither changes the exit code.

The `environment` pin (report schema 8) is the manifest's value. For a file,
the first 12 hex digits of its SHA-256 follow
(`environments/docker-python3.12-uv-run.yaml@<sha256>`), so two runs on
different versions of one file are flagged. An upstream name stands alone,
since the SCBench SHA pins that file. A baseline saved before schema 8 has no
environment pin and is flagged as `unknown`: the file does not say which
environment it ran on.

The `lane_models` pin (report schema 10) is the id of each lane alias
(`opus=claude-opus-5-6, sonnet=...`), so a baseline on one Sonnet version is
flagged against a run on another. A run that pinned no alias has none. Two
such runs compare as before, and one of them against a run with pins is
flagged as `unknown`.

The `session_effort` and `auto_compact_window` pins (report schema 11) are the
manifest's values, and work the same way for a run that recorded none.
`[agent] thinking`, the controls' effort, is not a pin, so a difference in it
is not flagged.

For an arm with a roadmap per checkpoint, each checkpoint also has `phases`
(report schema 12): how many phases it had, and how many of them were landed
and parked, over the seeds. The markdown shows them as "Phases per checkpoint".
`phases` is `null` for every other arm, and for a checkpoint whose phases are
not known on any seed. See "Roadmap arm".

### The dependency trap in the report

The report (schema 6) gives every arm a `dependency_trap` entry, a failure
type of its own next to `lane_failure_reasons`:

- `trapped`: the checkpoints that hit the trap, summed over seeds;
- `rescore`: `not_needed` (none hit it), `complete` (every unit with a
  trapped checkpoint has a finished re-score, its `rdm-rescore.json`), or
  `not_run`;
- `units`: per unit with a trapped checkpoint, the checkpoints
  (`<problem>/<checkpoint>`) and its passed and strictly solved counts,
  official and re-scored, out of the same denominator the rates use;
- `sensitivity`: `pass_rate`, `strict_solve_rate` and
  `last_checkpoint_solve_rate` recomputed with the re-scored evaluations
  substituted for the trapped checkpoints only. A checkpoint that was not
  trapped keeps its official result, even though the copy re-evaluated it.
  These equal the official figures under `not_needed`, and are `null` under
  `not_run`.

The official figures in `summary` are never changed. The markdown adds a
"dependency traps" column to the summary table and a "Dependency trap
(sensitivity, not the official score)" section that puts each official
figure beside its re-scored one, lists each trapped unit's counts, and,
under `not_run`, names the `scbench rescore` command to run.

### Application code, tests and regressions

SCBench scores every Python file in a checkpoint's snapshot, including the
tests the agent wrote. The rdm arms write tests and the control arms mostly
do not, so whole-snapshot quality compares different bodies of code: simple
test functions pull mean complexity down, and test asserts add lint. The
report (schema 2) therefore splits each checkpoint's analysed files into two
sets, by one rule (`outputs::is_test_file`):

- a `\` in the path is read as `/`;
- a file is **test code** when any directory component is `tests` or `test`
  (`tests/conftest.py`, `pkg/tests/util.py`, `src/test/helpers.py`), or its
  name is `conftest.py`, `test_*.py` or `*_test.py`;
- every other analysed file is **application code**, including
  `xjqlib/testing.py`, `contest.py` and a top-level `tests.py`.

Each set's erosion metrics are recomputed from SCBench's per-file
(`files.jsonl`) and per-symbol (`symbols.jsonl`) rows, a symbol going with
its file, using SCBench's own rules: `sloc`, `lint_errors`,
`single_use_functions` and `trivial_wrappers` are summed over the files and
`mi_mean` is their mean MI; `lint_per_loc` is the lint findings over the
files' total lines (blank and comment lines included); `cc_max`, `cc_mean`,
`cc_high_count` (complexity above 10) and `max_nesting_depth` are taken over
the `function` and `method` symbols. Over both sets together this reproduces
SCBench's `overall_quality.json`.

- **Application code** (`app_<metric>_final`, `app_<metric>_change`, and
  `application` per checkpoint) is the headline quality comparison between
  arms (`## Application code`).
- **Tests** (`tests_<metric>_final`, `tests_file_count_final`,
  `tests_code_ratio_final`, and `tests` per checkpoint) are context only and
  never mixed into the code-quality figures (`## Tests`): test lines, test
  files, test lines per application line, and the same lint, complexity,
  nesting and MI measures over the test set alone.
- **Regression tests** (`## Regression tests`): `regression_pass_rate` is
  the hidden `Regression` tests passed over those run, summed over the
  evaluated checkpoints (SCBench's own `pass_counts` / `total_counts`), and
  per checkpoint `regression_passed` / `regression_total`. A regression is a
  test in a `Regression` group that fails after it last passed. It counts
  once, at the checkpoint where it first fails (`regressions_new`), stays
  open while it keeps failing (`regressions_open`) and counts again only if
  it fails after passing again. `regressions` totals the onsets and
  `regressions_persisting` those still open at the last evaluated
  checkpoint. A test that never passed is not a regression.
- **SCBench snapshot** (`<metric>_final`, `<metric>_change`, and `metrics` /
  `delta` per checkpoint): SCBench's whole-snapshot figures, tests included,
  under their schema-1 keys so an old report still compares with a new one.
  Their metric `scope` is `snapshot`, and their rows read
  "(SCBench snapshot, includes tests)" (`## SCBench snapshot (includes
  tests)`).

SCBench's other measures cannot be split, since its output gives them only
over the whole snapshot: `erosion`, `verbosity`, `cloned_pct`, the `graph_*`
dependency metrics and the complexity distribution measures
(`cc_concentration`, `cc_top20`, `cc_normalized`). The report (schema 3)
reads the first three from the unit's run-level `checkpoint_results.jsonl`
as `scb_erosion_*`, `scb_verbosity_*` and `scb_cloned_pct_*` (`_final` and
`_change`, lower is better), with `scope: "snapshot"` and the row label
"(SCBench snapshot, includes tests)". A unit without that file, or a line
without a field, has no value for it.

A checkpoint without both `files.jsonl` and `symbols.jsonl` (older SCBench
output) has no split: its application and tests figures are `null` (`—`),
and when no arm has any, the Application code and Tests sections say so in
one line. A baseline saved by a schema-1 report has no application, tests or
regression values: those rows show no baseline, the comparison's
`baseline_has_split` is `false`, and the markdown notes that the baseline
predates the split; compare the snapshot rows instead. This is not a pin
difference and does not make the run not comparable.

### Cost per lift and cost by lane stage

The report (schema 3) also says what each arm's quality costs.

**Cost per lift** (`cost_per_lift`, `## Cost per lift against <arm>`)
sets every other arm of the same run against one baseline arm:
`--lift-against <arm>`, default `just-solve`. It is not `--baseline`, which
compares with a saved run file. An explicitly named arm the run does not
report is an error naming the run's arms; when the default is missing,
`cost_per_lift` is `null` and the markdown says to pass `--lift-against`.

The measures are the hidden-test `pass_rate`, `app_cc_mean_final`,
`app_cc_high_count_final`, `app_max_nesting_depth_final` and
`app_lint_per_loc_final` (application code), and `scb_erosion_final`,
`scb_cloned_pct_final` and `scb_verbosity_final` (whole snapshot, tests
included: SCBench gives no application-only figure for them). There is one
table per measure, and a row reads:

- **lift [CI]**: the arm's mean over seeds minus the baseline's, turned so
  positive is better (negated for a lower-is-better measure), with the
  unpaired seed-bootstrap interval and the seed counts `n (arm/baseline)`.
  Pass rate is in units of 1.0, so +0.1 is 10 points.
- **extra cost / checkpoint [CI]**: `cost_per_checkpoint_usd` (an arm's
  recorded cost over the checkpoints it ran, so arms that reached different
  numbers of checkpoints compare per checkpoint) of the arm minus the
  baseline's.
- **cost per unit of lift**: extra cost per checkpoint over lift, in USD per
  checkpoint per unit of the measure. The ratio has no interval; read it
  beside the two intervals it divides.

The price is withheld, with the reason in words, when either side has no
value (`no_data`), either side has fewer than 2 seeds (`no_interval`), the
lift's interval includes 0 (`includes_zero`: noise is never shown as a
price) or lies below 0 (`worse`), and it reads "lift at no extra cost"
(`no_extra_cost`) when the lift excludes 0 and the arm costs no more.

Extra cost is per checkpoint while lift is on each problem's final state, so
a price says "this much more per checkpoint bought this much better final
code", not a marginal price per checkpoint. Its limits:

- **Small seed counts.** With 3 seeds an arm has only 10 distinct resample
  means, so intervals are coarse and too narrow; a priced lift at 3 seeds is
  a lead, not a finding.
- **Per-problem variance.** Each figure is a mean over problems, which pools
  easy and hard problems; one problem can drive a delta. Check the
  per-checkpoint tables before trusting a price.
- **List-price cost.** The cost is at list prices, not what a subscription
  bills (see "Cost figures under a subscription").

**Cost by lane stage** (`arms[].stage_costs`, `checkpoints[].stages`,
`## Cost by lane stage`) splits each rdm arm's checkpoints into `planning`,
`plan_review`, `implementation`, `verification`, `code_review`, `triage`,
`other` and `unattributed`, with each stage's cost and tokens per
checkpoint and its share of the arm's recorded cost. Control arms have none.
The split comes from the Claude Code trace files SCBench copies to
`<checkpoint>/agent/workspace/projects/` (`agent/stdout.jsonl` cannot be
used: it repeats one event per content block with a stale output count and
never shows workflow agents). The trace tree is read by `rdm-core`'s
transcript reader (`rdm_transcript::transcript`), so which files make up a
session, how a request's tokens split into classes and how requests are
deduplicated are the same rules `rdm cost` uses. The rule on top of it,
defined once in `rdm-devtools/src/measure/scbench/stages.rs`:

- Every request counts once (deduplicated by `requestId`, its last line's
  usage winning, and the first source in core's canonical order owning a
  request seen in several files).
- A main-thread message counts toward the most recently opened stage, a
  dispatching turn toward the stage it opens. An `rdm-effort-*` `Agent`
  opens `planning` when its prompt contains `plan create`, `triage` after a
  code-review workflow of the same phase, else `implementation`; the
  `rdm-wf-plan-review` and `rdm-wf-review-refute-fix` workflows open
  `plan_review` and `code_review`; a `Bash` call running `verify run` opens
  `verification`; the `land` skill opens `other`; the `roadmap` skill opens
  `planning`, and the first `dispatch-phase` skill after it `other`. So
  verification counts only when the lane runs `rdm verify run`: a fallback
  verification counts toward the stage that was open, and the main thread's
  triage of review comments before the first fix dispatch counts as
  `code_review`.
- A phase ends when the main thread marks it `done`, with a `Bash` call that
  contains `phase update` and `--status done`. `rdm:land` does that once the
  phase is on `main`. So in a session that drives several phases, as in
  `roadmap-lane`, each phase has its own `implementation` and `triage`. No
  other call ends a phase: a landing can abort, `dispatch-phase` can be loaded
  again in the middle of a phase, and a reviewed phase can be planned anew.
- A subagent takes the stage of the main-thread `Agent` call core anchors
  it to (another subagent type from the main thread is `other`; one spawned
  inside a subagent is anchored through its `parentAgentId` chain and so
  inherits its top-level ancestor's stage); a workflow agent takes its run's
  workflow. One that cannot be traced to a call or a run (no readable meta
  file, no run sidecar) is `unattributed`.

Dollars are each request's tokens at its own model's price, with a 1-hour
cache write at 2x input. The prices are the ones in the run record (`models`),
so a model file edited later changes no report of the run. An older record
holds none: its only price is the one now in the file `model_file.source`
names, and without that file all stage dollars are `null` and only tokens
split.

`arms[].stage_models` (report schema 10) and a second table per arm show which
models ran in each stage, with each one's tokens and cost per checkpoint. A
model without a price has its tokens there and no cost: `null` in the JSON,
`unpriced` in the markdown, never 0. Its dollars are missing from its stage
and are part of `unattributed`.

`unattributed` is the checkpoint's recorded cost and tokens minus every
other stage, so a checkpoint's stages always sum to its recorded totals. A
checkpoint whose recorded cost or tokens are non-finite has no totals to
split: it is left out of every stage figure, its finite half included, and
counted as `stages` in the arm's `non_finite_left_out`. The shares of recorded
cost then need not add up to 100%, since the arm's cost per checkpoint can
cover a checkpoint the split does not. `unattributed` holds
Claude Code's own haiku side calls (always: they are in the recorded totals
but never traced), models without a price, and any usage
whose trace file the export did not copy into the checkpoint (only new
trace files are exported); a checkpoint without a trace directory (a failed
export) is wholly `unattributed`. A negative
`unattributed` means the traces hold usage the final result does not (for
example a trace carried over from an earlier checkpoint's session); treat
that checkpoint's split as suspect.

### Paired comparison against an arm

The report (schema 4) also sets every arm against the `--lift-against` arm
(default `just-solve`, the same arm cost per lift uses; `null` exactly when
`cost_per_lift` is) as paired per-checkpoint slopes (`paired`,
`## Paired comparison against <arm>`). It asks how fast code degrades
across checkpoints, not where it ends. The estimators live in
`rdm-devtools/src/measure/scbench/slopes.rs`.

- **Checkpoint index.** `k` is a checkpoint's 0-based position in its
  problem's checkpoint list, sorted by `(order, name)`. A checkpoint without
  a value is skipped; the others keep their true `k`.
- **Slope.** Per problem and seed, the least-squares slope of the metric
  against `k` over the checkpoints with a value; none below two points. The
  metrics (`paired.metrics`) are `scb_erosion` and `scb_verbosity`
  (SCBench's scb-check composites, whole snapshot, tests included) and
  `app_cognitive_per_kloc` (application code only, see below). All three
  are better lower.
- **Pairing.** Per problem `p`, `D_p` is the arm's mean slope over its seeds
  minus the baseline's (each needs one seed with a slope). The estimate is
  the mean of `D_p` over the paired problems (`problems`), so every problem
  weighs the same. The pair is the problem, not the seed: seed `k` of two
  arms are independent sessions. A positive difference means the arm
  degrades faster.
- **Interval.** A 95% cluster bootstrap over problems: 10,000 resamples of
  the problems with replacement, each the mean of the drawn `D_p`, and the
  `floor(0.025(B−1))`/`ceil(0.975(B−1))` order statistics of those means
  (`paired.bootstrap`; the seed-bootstrap intervals elsewhere use NumPy's
  linear percentile). Each statistic's generator is seeded from its key
  (`paired/<arm>/<against>/<metric>`, `paired-matched/…`,
  `paired-tokens/<arm>/<against>`, `paired-stage/<arm>/<against>/<stage>`).
  No interval below two problems.
- **Variance components.** `per_problem_variance` is `S²`, the sample
  variance of `D_p`. `seed_variance` is `Ŵ = Ŵ_A + Ŵ_B`, each arm's pooled
  within-problem variance of its per-seed slopes over the paired problems
  with two or more seeds: the variance of a one-seed paired difference.
  It is `null` when either arm has no such problem. `between_problem_variance`
  is `V̂ = max(0, S² − Ŵ_A/m̄_A − Ŵ_B/m̄_B)` (`m̄_X` the arm's mean seeds per
  paired problem), or `S²` when `Ŵ` is unknown. `mdd` is the difference this
  many problems detect at 80% power: `(z.975 + z.80)·√(S²/n)`.
- **Token-matched.** `T_X(p)` is arm X's mean per-seed token spend on `p`.
  Problem `p` is matched when `T_B(p) > 0` and `|T_A(p) − T_B(p)| ≤ 0.20 ·
  T_B(p)` (inclusive, relative to the baseline arm). `slopes_token_matched`
  is the same estimator over the matched problems only, with
  `matched_problems` beside `problems`, so a costlier arm cannot win on
  budget alone.
- **Tokens.** A problem's spend on one seed is every token class (input,
  output, cache read, cache write) summed over its checkpoints with a token
  figure, the same sum as `tokens_total`. `tokens` is the paired
  difference of those spends, with the same bootstrap. `stage_tokens` pairs
  each lane stage's tokens the same way, only when both arms record stages
  (two rdm arms); otherwise it is `null` and the markdown says why. The
  stages map onto the lane's steps as plan = `planning` + `plan_review`,
  implement = `implementation` + `verification`, review = `code_review`,
  rework = `triage`.
- **Per million additional tokens.** `slope_per_million_tokens` is each
  slope difference over the token difference in millions. As with cost per
  lift it has no interval, and it is withheld with a status when either side
  is missing (`no_data`), the token difference has fewer than two problems
  (`no_interval`), its interval contains 0 (`tokens_include_zero`) or lies
  below 0 (`fewer_tokens`); otherwise `priced`.

Each arm's summary also carries two solve rates, both with seed intervals
(`### Solve rates and tokens`, beside `tokens_total`):

- `strict_solve_rate`: checkpoints strictly solved over the pass-rate
  denominator. Strictly solved means at least one test ran and every
  executed test of every group passed, `Regression` and `Error` included,
  whatever the pass policy (SCBench's `strict_pass_rate == 1`). An
  unreached checkpoint counts unsolved.
- `last_checkpoint_solve_rate`: the share of the run's problems whose final
  checkpoint was reached (as many checkpoints as the manifest expects) and
  strictly solved. A problem that stopped early or has no output counts
  unsolved. It reads as an extensibility signal: whether the code still
  takes the last change.

Limits: an arm that stops early fits its slope over fewer points; erosion
and verbosity include the tests the agent wrote; `tokens_total` is
dominated by cache reads, so a token difference is mostly a context-size
difference; and with few problems the problem bootstrap is coarse.

**Per-arm variance.** The paired section needs a second arm, so a run of
one arm alone has none. Schema 5 therefore also gives every arm its own,
unpaired spread (`arms[].variance`, `## Per-arm variance`), keyed
`scb_erosion`, `scb_verbosity`, `app_cognitive_per_kloc` (the same
per-problem, per-seed slopes as above) and `tokens` (the problem's tokens on
one seed, as above); a key is absent when the arm has no value for it.
Over the problems with a value, each gives `problems`, `mean_seeds` (`m̄`),
`mean` (the mean over problems of the per-problem mean),
`between_problem_variance` (`S²_A`, the sample variance of the per-problem
means; `null` below two problems), `seed_variance` (`Ŵ_A`, the pooled
within-problem variance; `null` when no problem has two seeds),
`level_variance` (`V̂_A = max(0, S²_A − Ŵ_A/m̄)`, or `S²_A` when `Ŵ_A` is
unknown), and `per_problem` (each problem's per-seed `values` in seed order,
their `mean` and `variance`, `null` below two seeds). The markdown gives the
per-arm row per key and a per-problem table of erosion slope, verbosity
slope and tokens (mean / variance). A report saved at schema 4 has no
`variance` and still loads.

### Cognitive Complexity

SCBench computes no Cognitive Complexity, and its per-symbol figures cannot
be recombined into one. The report scores the code SCBench keeps under each
checkpoint's `snapshot/` itself (`rdm-devtools/src/measure/scbench/cognitive.rs`,
parsing each `*.py` with tree-sitter's Python grammar), so it also applies
to any earlier run that kept its snapshots. Hidden directories,
`__pycache__`, `venv` and `site-packages` are skipped, and files split into
application and test code by the rule above. A file that is not UTF-8 or
does not parse scores nothing and is counted as unparsed.

The rules (Campbell 2018, SonarSource S3776), read for Python:

| Construct | Increment |
| --- | --- |
| `if`, `for` / `async for`, `while`, `except`, `match`, a conditional expression (`a if c else b`) | +1, plus the current nesting |
| `elif`, and an `if`'s `else` | +1 |
| a run of one boolean operator | +1 per run: `a and b and c` is 1, `a and b or c` is 2 |
| a loop's or a `try`'s `else`, `finally`, `try`, `with`, `class`, comprehension clauses, recursion | none |

Nesting rises inside the bodies of those structures and inside a function
or lambda nested in another function; a top-level function or a method
starts at 0, and module-level code counts. Source lines are the lines that
hold any token but a comment, so blank and comment-only lines are left out
and docstring lines kept. Density is Cognitive Complexity per thousand
source lines: `application.cognitive_per_kloc` (with
`application_delta`) and `tests.cognitive_per_kloc` per checkpoint, and
`app_cognitive_per_kloc_final` / `_change` per arm (lower is better).

### Sizing a sweep: scbench power

`scbench power` is the dry-run projection: it reads no run and makes no
call. With between-problem variance `V` of the true per-problem difference
and seed variance `W` of a one-seed paired difference, a problem's paired
difference has variance `V + W/m` at `m` seeds per arm, so an effect `δ`
needs

```text
n(m) = max(2, ⌈(z.975 + z.80)² · (V + W/m) / δ²⌉),   (z.975 + z.80)² ≈ 7.849
```

problems at 80% power, two-sided α = 0.05. This is the normal
approximation; at small `n` a t quantile would add about one or two
problems near `n ≈ 20`. Feed it the report's `between_problem_variance` and
`seed_variance`:

```bash
cargo run -q -p rdm-devtools --bin rdm-measure -- scbench power \
  --effect 0.02 --variance 0.0004 --seed-variance 0.0008 \
  [--token-difference 200000 --token-variance 4e10 --token-seed-variance 8e10] \
  [--seeds 1,2,3,5] [--format markdown|json]
```

Each row gives, per seed count, the problems needed and the units per arm
(`problems · seeds`). Without `--seed-variance` seeds buy nothing.

**From a single-arm pilot.** A run of one arm has no paired
`between_problem_variance` or `seed_variance`; read its `arms[].variance`
instead (§ "Paired comparison against an arm", per-arm variance). Two
independent arms each with seed variance `Ŵ_A` give a one-seed paired
difference of variance about `2·Ŵ_A`, so pass `--seed-variance 2·Ŵ_A`. The
between-problem variance of the difference is unknown but lies in
`[0, V̂_A]`, so run the projection twice to bracket it: `--variance 0` (the
optimistic bound) and `--variance V̂_A` (the pessimistic proxy). The same
holds for tokens with `--token-seed-variance` and `--token-variance`.

## rdm-equipped image

An arm runs in the rdm-equipped agent image when it sets `image = "rdm"`:

```toml
[[arm]]
name = "just-solve-rdm"
group = "control"
prompt = "configs/prompts/just-solve.jinja"
image = "rdm"
```

This arm is a control even though it runs in the rdm image, because its
prompt never uses rdm; without `group` it would default to `rdm`.

Arms without `image` run in SCBench's stock `claude_code` image. An rdm arm
needs the manifest's `[rdm]` table, which names the plan repo's path in the
container (`plan_root`) and its default project.

Build the image and check it before the first run with an rdm arm, and again
after every commit. The wrapper `agent/claude-rdm.sh` is part of the image,
so any change to it changes the rdm SHA: run `scbench image build` again
before the next rdm-arm run, because `image check` refuses the stale image:

```bash
cargo run -q -p rdm-devtools --bin rdm-measure -- scbench image build
cargo run -q -p rdm-devtools --bin rdm-measure -- scbench image check
```

Neither makes a paid call, but `build` is slow: it runs a release build of
rdm and builds SCBench's base image. Both take `--manifest`, `--cache-dir` and
`--docker-bin`; `build` also takes `--uv-bin`.

`image build`:

1. refuses a dirty checkout, because the build context is the working tree
   and the image would otherwise claim a HEAD it was not built from
2. provisions the pinned SCBench checkout, and refuses a `plan_root` inside
   the environment's graded directory
3. builds `agent/Dockerfile` with the checkout as context: a
   `rust:1.100-bookworm` stage builds `rdm` for the Docker daemon's own
   platform, and the result is the payload image
   `rdm-scbench-payload:<HEAD>`, labelled `org.rdm.scbench.rdm-sha=<HEAD>`.
   It holds `/opt/rdm/bin/rdm`, the `claude-rdm` wrapper, a copy of the
   checkout's `plugins/rdm` and `/opt/rdm/RDM_SHA`
4. writes the rendered `agent/docker.j2` and the rdm agent config under
   `cache/rdm-image/<HEAD>/`
5. runs `slop-code docker build-agent ... --force-build`, which builds exactly
   the agent image a run uses

BuildKit is required, for the cache mounts and `Dockerfile.dockerignore`. It
is the default from Docker 23.

`image check` runs three probes in the agent image. The SHA recorded in
`/opt/rdm/RDM_SHA` must equal the checkout's HEAD. `rdm --version` must run.
And `claude --plugin-dir /opt/rdm/plugin plugin details rdm` must list every
skill in the checkout's `plugins/rdm/skills`. It prints each failure and exits
1 when any probe failed.

Some choices follow from how the pinned SCBench works:

- **Why `--plugin-dir` instead of `claude plugin install`.** SCBench mounts a
  fresh host directory over `~/.claude` at run time, which hides anything
  `plugin install` put there. The image carries the checkout's `plugins/rdm`
  byte for byte, and the rdm agent config passes
  `--plugin-dir /opt/rdm/plugin`. That loads the same skills a marketplace
  install provides.
- **Why `version` carries `-rdm.<sha>`.** SCBench names its agent image
  `slop-code:claude_code-<version>-<environment>` and reuses an image of that
  name without rebuilding it. The rdm agent config's `version` is
  `<claude_code_version>-rdm.<HEAD>`, so an rdm image never shares a name with
  the stock image, and each commit gets its own. The template installs the
  manifest's `claude_code_version` directly, so both images run the same
  Claude Code.
- **Where the plan repo lives.** At `plan_root` (`/rdm-plan`), created empty in
  the image. SCBench grades only the environment's `docker.workdir`
  (`/workspace`), so plan-repo files never count toward the metrics; the
  runner refuses a `plan_root` inside it and records the graded directory in
  each rdm arm's run record. The agent binary, `claude-rdm`, runs `rdm init`
  there when no plan repo exists yet, then `claude`, resuming it until the
  checkpoint settles (see "Full-lane arm" § "Headless resumes"). The wrapper
  never writes stdout itself: stdout carries only `claude`'s stream, and the
  wrapper's and rdm's own output go to stderr. Each problem runs in its
  own container, so each problem starts with a fresh plan repo that its later
  checkpoints reuse.

`image check` passing in the hermetic tests shows only that rdm builds the
planned commands. The first real `image build` and `image check` are what
confirm the Dockerfile builds, the payload copies in, and `claude` lists the
plugin inside the container.

## Ablation ladder

Each arm carries a `group`, `rdm` or `control`, which says whether it is an
rdm treatment. The report compares runs by `group`. An arm without `group`
takes it from `image`: `rdm` for the rdm image, `control` for the stock one.
`group = "rdm"` on a stock-image arm is refused. The committed manifest sets
`group` on every arm. The dry-run plan and the run record carry each arm's
resolved `group`. The `just-solve-lint` control is `just-solve` with the
rdm arms' verify command named as the check to run before finishing.
[`ladder.md`](ladder.md) lists every rung, the shipped
entrypoints it uses, what each comparison attributes, and the rungs that were
dropped and why.

## Variants and sweeps

A variant is an `[[arm]]` with `base = "<arm>"`. It measures one setting of
the rdm lane without a hand-written prompt or arm. It copies its base's
`prompt`, `prompt_from`, `image`, `group`, limits, `config`, `dispatch` and
`models`, and overrides only what it declares:

- **`config`**: rdm config keys the wrapper applies to the container's plan
  repo with `rdm config set` on its first call, after `rdm init`, so rdm
  validates each value and the plan repo's first commit holds them. The
  accepted key is `dispatch.verify` (a non-empty single line, written
  `config.dispatch.verify = "..."`), which replaces `[rdm] verify` for the
  arm: both the plan repo's gate and the prompt's `@RDM_VERIFY@`. The model
  preset is not a `config set` key, so it is a dispatch flag. A variant's
  `config` merges into its base's. It needs the rdm image, because only the
  rdm wrapper applies it. The
  `[models]` policy reaches the plan repo through `models` below.
- **`dispatch`**: the shipped `rdm:dispatch-phase` flags, `max_plan_revise`
  (where `0` is a value) and `models`
  (`[A-Za-z0-9_-]+`; rdm itself rejects an unknown preset, and it may name
  a preset the arm's own `models` table defines). They are
  rendered into the prompt's `@RDM_DISPATCH_FLAGS@` placeholder in a fixed
  order (` --max-plan-revise 1 --models fable`), or as nothing when none is set. A variant's `dispatch`
  merges into its base's. It needs `prompt_from = "manifest"`, and the run
  refuses an arm whose prompt has no `@RDM_DISPATCH_FLAGS@`, before
  anything is spawned. `full-lane.jinja`, `full-lane-rules.jinja`,
  `roadmap-lane.jinja` and `planned.jinja` carry the placeholder; `tracked.jinja`, `just-solve-lint.jinja` and
  `just-solve-rules.jinja` invoke no dispatch and do not.
- **`models`**: a table written into the arm plan repo's `rdm.toml` as its
  `[models]` section (the model policy: `plan_floor`, `escalation`,
  `steps`, `profiles`, `presets`, `preset`, `cross_find`, `providers` and
  the rest; see [the model settings](../../docs/specs/lane/model-settings.md)),
  so one arm expresses a multi-setting model policy no `rdm config set` key
  can. A variant's `models` deep-merges into its base's: sub-tables merge
  key by key, any other value replaces the base's. It is validated when the
  manifest loads, before anything runs, through rdm-core's own config
  types: anything rdm's config parser rejects (`review_floor =
  "extra-large"`, an effort a host does not accept) is refused; so is any
  key rdm does not read, anywhere in the table (`models.plan_flor`, named
  by its full path), and a `preset` that is neither built in nor defined
  in the table's `presets`, so a typo never lets an arm run the default
  policy silently. The runner passes the table to the container as a
  `[models]` TOML document in `RDM_SCBENCH_MODELS`; the wrapper appends it
  to `rdm.toml` right after `rdm init`, before any `rdm config set`, so the
  plan repo's first commit holds it. `rdm config set` re-serializes the
  file afterwards, so the committed table equals the arm's in content,
  not byte for byte. It needs the rdm image. The dry-run plan's and run
  record's `overrides` carry it as `models`.
- **Limits**: `step_limit`, `cost_limit` and `net_cost_limit`.

Any `[[arm]]`, plain, variant or sweep, may also set **`opt_in = true`**.
An opt-in arm runs only when `--arms` names it: `scbench run` without
`--arms` and every `scbench ladder` leave it out, so an experiment's arms
can live in the manifest without joining the ladder or its cost. `opt_in`
belongs to the entry that declares it: a variant does not inherit it from
its base, and a sweep's `opt_in` applies to every arm it generates. A
manifest whose every arm is opt-in refuses a run without `--arms`, listing
its arms. The dry-run plan and the run record carry `opt_in` per arm.

A plain arm in the rdm image may set **`roadmap_per = "checkpoint"`**. It
tells the wrapper and the lane record that the arm's prompt gives each
checkpoint a roadmap of its own (see "Roadmap arm"). The default, `"problem"`,
is one roadmap with a phase for each checkpoint. The manifest in the dry-run
plan and the run record holds the setting only when it is `checkpoint`. A
variant inherits it.

A plain arm may set `config`, `dispatch` and `models` too. A variant may
not set `prompt`, `prompt_from`, `image`, `group` or `roadmap_per`, and its `base` must be
a plain arm (one without `base`), declared anywhere in the manifest. A base that is
itself a variant is refused, so a variant chain or a cycle cannot be
written. Any other key in `config` or `dispatch` is refused, naming the
accepted ones.

A **sweep** declares one variant per value of one setting:

```toml
[[arm]]
base = "full-lane"
sweep = { setting = "dispatch.max_plan_revise", values = [0, 2, 5] }
```

The accepted settings are `config.dispatch.verify`,
`dispatch.max_plan_revise`, `dispatch.models`,
`step_limit`, `cost_limit` and `net_cost_limit`, plus any key inside the
`models` table, written `models.<key>` or `models.<key>.<key>`:

```toml
[[arm]]
base = "full-lane"
models = { escalation = { cap = "high" } }
sweep = { setting = "models.plan_floor", values = ["small", "large"] }
```

generates `full-lane.plan_floor-small` and `full-lane.plan_floor-large`,
each with `escalation.cap = "high"` and its own `plan_floor`. A `models`
path takes bare key segments only, so a quoted key (a `providers`
`"openai/"` entry) cannot be swept: declare named variants instead. Each
value goes through the same checks as a hand-written override, so a
misspelled swept key is refused naming its full path. A sweep has exactly one setting (no
cross products) and at least one value. It may also fix other overrides,
but not the setting it sweeps. Each generated arm is named
`<prefix>.<leaf>-<value>`. The prefix is the sweep entry's `name`, or its
`base` when it has none. The leaf is the setting's last segment. The value
is an integer in decimal, a float as Rust prints it (`2.5`, `0`) or a
string verbatim. Generated arms stand where their sweep stands, in value
order.

Arm names match `[A-Za-z0-9_.-]+` and do not start with `.`; the name is
only a directory under `--out` and a report key. A sweep value that cannot
form such a name (a `dispatch.verify` command with spaces, say) is refused:
declare named variants instead. A duplicated name is refused, and when a
sweep generated it the error names the sweep. Two sweeps of `full-lane`
over `dispatch.max_plan_revise` that both list `0` collide on
`full-lane.max_plan_revise-0` unless one has a `name` prefix.

**Worked example.** Appended to the manifest, the sweep above generates
three arms after `full-lane`: `full-lane.max_plan_revise-0`,
`full-lane.max_plan_revise-2` and `full-lane.max_plan_revise-5`. Each
inherits `full-lane`'s prompt, image, group and limits. `--arms` selects a
generated arm by name, like any other:

```bash
cargo run -q -p rdm-devtools --bin rdm-measure -- scbench run --dry-run \
  --arms full-lane.max_plan_revise-0
```

The dry-run plan's `manifest.arm` holds the expanded arms with their
`base`, `config` and `dispatch`. Each `plan.arms` entry carries `base:
"full-lane"` and the fully resolved `overrides` (`dispatch: {
"max_plan_revise": 0 }`, the config keys and the arm's own limits), and its
prompt the flag `--max-plan-revise 0`. The agent config's `env` carries the
arm's effective verify as `RDM_SCBENCH_VERIFY`; any other config key would
travel as a `key=value` line of `RDM_SCBENCH_CONFIG`, which the wrapper turns
into `rdm config set` before the plan repo's first commit. After the run,
`rdm-scbench-run.json` holds the same `base` and `overrides` per unit. Each
checkpoint of the unit's `lane` also gains `rdm_config`: every
project-scopable rdm key that checkpoint's exported plan repo resolved to,
with its source. The runner computes it through rdm-core's own resolver under
the agent's environment, so here it holds `dispatch.verify` as
`{ "value": "...", "source": "repo config" }`. It is `null` when the
checkpoint has no export. The config is recorded per checkpoint because the
agent can change it mid-run.

The wrapper applies `RDM_SCBENCH_CONFIG` and `RDM_SCBENCH_MODELS` itself, so rebuild the rdm image
(`scbench image build`) before the first variant run. `manifest.toml` also
holds a commented-out sweep to copy. [`ladder.md`](ladder.md) § "Dropped
rungs" records why "code review off" has no variant.

**The committed variants** are all opt-in, so the ladder still runs exactly
its 8 rungs:

- The plan-floor arms (`plan-floor.low-escalating`, `plan-floor.shipped`,
  `plan-floor.low-flat`) vary the tier that plans.
- The model-mix arms vary the model that plans, builds or reviews:

  | Arm | Plans and revises | Builds and reworks | Reviews |
  |---|---|---|---|
  | `model-mix.baseline` | opus | opus | opus |
  | `model-mix.sonnet-builds` | opus | sonnet | opus |
  | `model-mix.fable-plans` | fable | opus | opus |
  | `model-mix.fable-plans-sonnet-builds` | fable | sonnet | opus |
  | `model-mix.sonnet-reviews` | opus | opus | sonnet |

The committed arms `roadmap-lane`, `just-solve-rules` and `full-lane-rules` are
opt-in too. They are plain arms, because each has a prompt of its own (see
"Roadmap arm", "Design rules arm" and "Full lane with design rules").

The main thread runs on the session's model in every arm, so an arm that
builds on Sonnet still has Opus usage in its implementation stage. Tiers are
the shipped ones, and a step keeps its model at every tier and in every rework
round. Each agent runs at the effort its step asks for (see "The pinned
models").

`dynamic_buffer` takes far longer than the other problems. A first screen
leaves it out:

```bash
cargo run -q -p rdm-devtools --bin rdm-measure -- scbench run --dry-run \
  --arms model-mix.baseline,model-mix.sonnet-builds \
  --problems file_backup,code_search,xjq,mvvault --out bench/scbench/runs/<name>
```

## Full-lane arm

The `full-lane` arm is the full rdm development lane:

```toml
[[arm]]
name = "full-lane"
group = "rdm"
prompt = "prompts/full-lane.jinja"   # relative to this manifest
prompt_from = "manifest"
image = "rdm"
step_limit = 1000
cost_limit = 0
net_cost_limit = 0
```

**Checkpoints become phases.** Each problem gets one roadmap, `solution`, in
its own plan repo. Each checkpoint becomes one phase of it, and the
checkpoint's spec is the phase body, followed by two generic acceptance
criteria. SCBench passes the template only `spec` and `is_continuation`, and
no problem or checkpoint name. So the first checkpoint
(`is_continuation` false) creates the roadmap and phase 1. Each continuation
reads `rdm phase list` and appends the next number.

**Two entrypoints.** The agent drives each phase with the shipped plugin's
`rdm:dispatch-phase solution <N> --project bench`, unattended: plan, plan
review, implement, verify, code review and triage. When that ends
`reviewed`, the agent runs `rdm:land solution/<stem>`. `rdm:autopilot` is not
used, because the shipped plugin's autopilot has no `--land` flag. The prompt
tells the agent never to write code itself, and to stop when either
entrypoint does not succeed.

**The graded checkout.** The agent's working directory (`/workspace`) is the
program's primary git checkout. `rdm:land` fast-forwards its `main`, and
SCBench grades that directory, so each checkpoint ends with the landed
result. There is no bench-side copy or merge. rdm puts the item worktrees at
`/workspace__worktrees/`, which the image creates beside the graded
directory. The graded tree also gains `.git/`, `.gitignore` and `CLAUDE.md`.
None of these is Python, so the erosion metrics never read them.

**Plan repo trust.** The image creates `plan_root` as root, and SCBench runs
the container as the host uid, so the build runs `rdm-plan-root-setup`
(`agent/plan-root-setup.sh`), which also writes
`git config --system --add safe.directory <plan_root>`. git then trusts the
plan repo for whatever uid the container runs as, and the agent never needs a
`safe.directory` of its own. `/workspace__worktrees` needs no entry, because
its worktrees are created by the running uid. The Docker test
`rdm-devtools/tests/scbench_image_git.rs` proves this, and skips when Docker,
`slop-code:python3.12` or an `rdm-scbench-payload` image is absent.

**Checks.** The bench sets the verify gate, not the agent. The manifest's
`[rdm] verify` reaches the wrapper as `RDM_SCBENCH_VERIFY`, and on its first
call in a container the wrapper runs
`rdm config set dispatch.verify "$RDM_SCBENCH_VERIFY"` right after
`rdm init`, then commits the plan repo, so a later checkpoint, a resume or an
agent's `rdm commit` never drops or overwrites it. The agent writes the same
command (the prompt's `@RDM_VERIFY@`) under `## Checks` in `CLAUDE.md`,
because `rdm:land` aborts when none of its discovery sources names a check.
The committed command is
`(/workspace/.venv/bin/python -m pytest -q || [ $? -eq 5 ]) && uvx ruff@0.14.1 check --no-cache`:
the agent's own tests through the primary checkout's venv by absolute path,
because a worktree has no `.venv`; pytest's exit 5 (no tests collected)
passes; and ruff with its **default** rules, fetched by `uvx`. It never uses
SCBench's own lint rule list (`RUFF_CODES`), so the grader's rules stay hidden
from every arm. The agent never sees SCBench's hidden tests either. The
`just-solve-lint` control names the same command as its pre-finish check.
See [`ladder.md`](ladder.md) § "The verify gate".

**Limits.** An arm's `step_limit`, `cost_limit` and `net_cost_limit` override
`[agent]`'s for that arm only, and an arm that omits one inherits it. The
lane's main session needs far more than the controls' 100 turns. `0` makes
cost unlimited, and 1000 steps is a finite backstop against a runaway loop.
Size these from the first live run.

**Plan-repo copy.** The plan repo lives at `plan_root`, outside the graded
directory, and the container is removed after each problem. So after every
`claude` call, the wrapper tars the plan repo (working tree and `.git`) to
`$HOME/.claude/projects/-workspace/rdm-plan/<n>.tar`, with `<n>` counting up
from `000001`. SCBench copies every new file under the Claude trace directory
`projects/-workspace/` into the checkpoint's
`output/<problem>/<checkpoint>/agent/workspace/`. This relies on the pinned
SCBench's trace export (`traces.copy_new_trace_files`); it is not a
documented SCBench interface. After the arm's `slop-code run` and before its
`eval`, the runner extracts each checkpoint's latest tar with `tar -xf` to
`<out>/<arm>/plan-repos/<problem>/<checkpoint>/`. That is next to SCBench's
`output/`, never inside it. A problem's last checkpoint copy is its final
plan repo.

**Headless resumes.** SCBench runs `claude --print` once per checkpoint, and
the lane backgrounds subagents and Workflows. Claude Code's print mode stops
background tasks 10 minutes after the last turn, which ended every full-lane
checkpoint of the first smoke run with nothing committed, reviewed or
landed. The wrapper handles this for every rdm arm (`tracked`, `planned`,
`full-lane`); the controls keep upstream's configuration.

- **The ceiling.** The wrapper exports
  `CLAUDE_CODE_PRINT_BG_WAIT_CEILING_MS=7200000` (2 h) unless it is already
  set. It is finite, not `0` ("wait indefinitely"), so a background shell
  that never exits cannot hold a checkpoint forever.
- **The settle rule.** After every `claude` exit the wrapper reads
  `rdm phase list --roadmap solution --format json`, through rdm and never
  the files. The checkpoint's phase is the highest-numbered phase of
  `$RDM_ROADMAP` (`solution`, from the agent config's `env`), numbered above
  the highest phase before the checkpoint started. That baseline is kept
  under the container's `$TMPDIR` and reused by SCBench's own `--continue`
  retry. The checkpoint has settled when its phase is `done`, `blocked` or
  `wont-fix`. A full-lane phase left `reviewed` has not settled.
- **The resume.** While the checkpoint has not settled, the wrapper resumes
  the same session: `claude --continue` with every original argument before
  `--` (model, output format, `--max-turns`, permission mode, `--plugin-dir`,
  `--effort`) and a fixed continuation prompt after it. That prompt says the previous
  process's background work was stopped, that this is the same checkpoint
  (so no second phase is created), to check the phase's state and redo any
  step whose result never arrived in the foreground, and never to end a turn
  while a background task is still running. The wrapper exits with the last
  `claude`'s status.
- **The cap.** At most `RDM_RESUME_MAX` resumes per checkpoint attempt,
  default 6: one per lane stage that runs in the background or can be cut
  (planner, plan review, implementer, verify, code review, land). `0`
  disables resuming. The default lives in the wrapper, so the rdm SHA pins
  it. Changing it means editing the wrapper and rebuilding the image.
- **The export.** Every `claude` exit, each resume included, writes a new
  plan-repo tar, so a checkpoint's latest export is its final state.
- **Where the resume lines land.** The wrapper's `claude-rdm: phase <N> is
  <status>; resuming (<k>/<max>)` and `claude-rdm: checkpoint not settled
  after <max> resume(s)` lines go to stderr, which SCBench writes to
  `<checkpoint>/agent/stderr.log`.
- **Usage.** Every resume continues one session, so its final `result`
  carries the session's cumulative `total_cost_usd` and `modelUsage`.
  SCBench keeps the last result's cost and counts every process's assistant
  messages as steps, so the report's `cost_usd` and `steps` cover every
  resume. The report reads tokens from the final result's `modelUsage` in
  `<checkpoint>/agent/stdout.jsonl` (see "Reporting a run").
- **Limits.** `step_limit` reaches Claude Code as `--max-turns`, per `claude`
  process. Each resume keeps it, so an rdm-arm checkpoint can run up to
  `(1 + RDM_RESUME_MAX) × step_limit` main-thread turns (7 × 1000), while a
  control runs one process of 100. SCBench's own retry multiplies both by up
  to 3. The guide documents this as a confound against the controls; the
  report's `steps` and `cost_usd` show the actual spend.

**Classification.** The runner reads each copy through rdm-core, as
`rdm phase list` does. A checkpoint's phase is the one that is new since the
previous checkpoint. The runner writes each checkpoint into the run record's
`lane`, and prints `<landed>/<total> checkpoints landed`:

| Observed | `outcome` | `reason` | `detail` |
|---|---|---|---|
| the phase is `done` | `landed` | | |
| no new phase | `lane-failure` | `phase-missing` | |
| `blocked` | `lane-failure` | `parked` | the phase's blocked reason |
| `reviewed` | `lane-failure` | `escalated` | `rdm:land` escalated or did not run |
| `not-started` / `in-progress` / `needs-review` | `lane-failure` | `unfinished` | the status |
| `wont-fix` | `lane-failure` | `abandoned` | |
| no export in the checkpoint | `lane-failure` | `plan-repo-missing` | |
| the plan repo cannot be read | `lane-failure` | `plan-repo-unreadable` | rdm-core's error |

This separates "the lane produced worse code" from "the lane did not
finish". The operator files each lane failure a live run exposes as an rdm
task tagged `benchmark`. The fix goes into rdm proper, never into bench
config.

The hermetic tests cover the rendered prompt, the arm's invocation, the copy
and the classification, all against fakes and fixture plan repos. Only a live
run confirms the rest:

- that Claude Code loads the plugin's skills under `--print` in the container
- that the trace export copies the tars
- that `rdm worktree add` and `rdm:land` work at `/workspace`
- that 1000 steps is enough
- that Claude Code 2.1.358 honours `CLAUDE_CODE_PRINT_BG_WAIT_CEILING_MS`,
  that `--continue` resumes the checkpoint's main session in `/workspace`,
  that the resumed process restores the session's cost, that the agent
  follows the continuation prompt, and that 2 h and 6 resumes suit real lane
  stages
- that each agent runs at the effort given in "The pinned models" inside the
  container, as it does in a local session. Claude Code writes the effort of
  every reply into the transcripts
- that a long session is compacted near the pinned auto-compact window
- whether Claude Code denies a tool call the lane needs. It denies some even
  under bypass permissions when nobody can be asked, and lists them as
  `permission_denials` in the final `result`

## Roadmap arm

`roadmap-lane` is the full lane with a roadmap for each checkpoint. It is
opt-in, and differs from `full-lane` only in how a checkpoint is planned and
when it is landed. The image, the models, the efforts, the verify command, the
dispatch flags and the limits are the same.

**Planning.** The agent gives the checkpoint's specification to the shipped
plugin's `rdm:roadmap`, which makes one new roadmap with a few phases, each
with criteria of its own. The prompt leaves the division to the skill, with one
exception: the last phase checks the whole program against this specification
and the earlier ones, by adding end-to-end tests and correcting what they show.
The specification goes into the roadmap's body, so later checkpoints can read
it. Nobody can be interviewed, so the Intent is `(not captured)`. What
`full-lane` asks for in its Intent, maintainable Python with tests that the
verify command runs, therefore stands in the Context of the roadmap and of each
phase.

**Landing.** The agent drives the phases in order with `rdm:dispatch-phase`,
and lands each one with `rdm:land` before it starts the next. All phases share
the branch `roadmap/<slug>`, so landing only at the end would carry a parked
phase's commits along. When a phase is parked, the session ends. The phases
landed before it stay on `main`, and its own commits stay on the branch.

**The settle rule.** The agent config sets `RDM_SCBENCH_ROADMAP_PER=checkpoint`
instead of `RDM_ROADMAP`. Before a checkpoint's first `claude` call, the
wrapper notes the slugs of all roadmaps in the baseline file. The checkpoint's
phases are those of every roadmap that is not in it, so an earlier parked or
unfinished phase plays no part.

| The checkpoint's phases | Settled |
|---|---|
| one is `blocked` | yes |
| at least one, and all are `done` or `wont-fix` | yes |
| any other case, no roadmap or phase included | no, so the session is resumed |

When the roadmaps cannot be listed before the first call, the wrapper exits
with an error and does not run `claude`.

**The cap.** `RDM_RESUME_MAX` (default 6) bounds the resumes since the last
newly `done` phase, not those of the whole checkpoint. A checkpoint with n
phases therefore gets at most n × 6 resumes, and one that makes no progress
stops after 6. Each `claude` process has the arm's 1000 turns, so the
checkpoint can run up to (1 + n × 6) × 1000. SCBench's session timeout applies
on top (see "Session timeout"). The rest of "Headless resumes" above holds for
this arm too, except that the wrapper's lines count phases:
`claude-rdm: <done>/<total> phases landed; resuming (<k>/<max>)`.

**Classification.** The outcomes and reasons are those of "Full-lane arm". One
phase decides, and the lane record names it as `<roadmap>/<stem>`: the first
`blocked` one, else the first `reviewed`, else the first that is still open,
else the first `wont-fix`. When all are `done`, the checkpoint is `landed`. So
a checkpoint that landed two phases and parked the third is a lane failure
(`parked`). Its `phases` entry, `{ "total": 3, "landed": 2, "parked": 1 }`,
shows what it delivered.

The lane record takes the checkpoint's roadmaps from the wrapper too. Beside
every plan-repo tar, the wrapper writes the baseline as `<n>.baseline`, one slug
per line, and the runner reads the one beside the tar it extracts. So a
checkpoint whose export is missing or unreadable changes nothing for the next
one. When that file itself is missing or cannot be read, the checkpoint's own
roadmaps cannot be told from earlier ones. The outcome is then `lane-failure`
with the reason `roadmaps-unknown`, which does not say how the checkpoint ended,
and there is no `phases` entry. Only this arm's exports have the file.

**After `scbench run --resume`,** a restarted problem has a fresh plan repo.
The earlier roadmaps are gone, and their specifications with them. The last
phase of a later checkpoint can then check only against its own specification
and the tests already under `tests/`.

Only a live run shows whether the skill divides a specification well without a
person, whether the agent lands each phase before it starts the next, and
whether 6 resumes for each landed phase are enough.

## Design rules arm

`just-solve-rules` is the control `just-solve` with written design rules in its
prompt, at every checkpoint. It is opt-in, runs in the stock image, uses no rdm,
and has `just-solve`'s model, effort and limits. It shows what the rules do by
themselves, so that their effect is not taken for rdm's.

The rules are in [`design-rules.md`](design-rules.md), a
[guidance document](../../docs/specs/review/guidance-documents.md) and their
only copy. A manifest prompt marks their place with `@RDM_DESIGN_RULES@`, and
the runner puts the document there without its frontmatter, which is addressed
to rdm. A second placeholder, `@RDM_DESIGN_RULES_FILE@`, stands for the whole
document with its frontmatter, for a prompt that has the session write it as a
file. `full-lane-rules` uses that one, so both arms get the one document. A run
whose prompt has either placeholder is refused before anything is spawned when
the document is missing or has no frontmatter.

`<out>/<arm>/prompt.jinja` holds the rules a run used, also when the checkout
had uncommitted changes. It is written before the first unit, and a resume does
not write it again.

The rules name no benchmark problem, no hidden test, and no metric or threshold
of the checker. An arm that is told what the checker counts shows how well it
obeys the checker, and not what design rules do. Whoever edits the document has
to keep it so.

Only a live run shows whether an agent follows the rules.

## Full lane with design rules

`full-lane-rules` is `full-lane` with two differences:

- At the first checkpoint the session writes [`design-rules.md`](design-rules.md)
  to `docs/guidance/design-rules.md` in the program's repository. It is
  committed before the first phase exists, so the lane's planner, implementer
  and reviewers all read it through `rdm guidance`.
- The session is told, at every checkpoint, to include the `architecture`
  reviewer in each code review, with whichever others it chooses.

It is opt-in, and has `full-lane`'s image, model, effort, limits and dispatch
flags. It is a plain arm with a prompt of its own, because a variant keeps its
base's prompt.

The two are changed together on purpose. The first question is whether rules
that are enforced make a difference at all, so a gain cannot be credited to one
of the two. What the rules do without rdm is `just-solve-rules`' to show.

**A broken rule holds work back.** The document is of kind `architecture`, so a
code review that confirms a broken rule sends the change back. A plan that
breaks the same rule again after a revision
[parks the phase](../../docs/specs/lane/outcomes.md), and that ends the
checkpoint.

**Reviews the instruction does not reach.** It covers every review for which
the lane takes a list of reviewers. Two have a fixed one: the follow-up review
of only the commits made after an earlier review, and the review `rdm:land`
asks for after a rebase that rewrote commits.

**`CLAUDE.md` is no longer guidance.** `rdm guidance` prints `CLAUDE.md` only in
a project without guidance documents, so in this arm it prints the design rules
instead. Nothing is lost. `CLAUDE.md` holds only the verify command, and the
lane gets that elsewhere: its verify step from `dispatch.verify`, the planner
and `rdm:land` from the file itself, and the implementer and the reviewers from
the plan.

Only a live run shows whether the agent copies the document exactly and names
the `architecture` reviewer each time. The first checkpoint's `snapshot/` holds
the file as the agent wrote it, to compare with the document.

## Cost figures under a subscription

Every cost is at list prices. Under `claude_code_oauth` it is not an invoice.

**What is recorded.** The cost of a checkpoint is the final `result`'s
`total_cost_usd`, which SCBench passes through unchanged. It is Claude Code's
own sum over the models of the session (`modelUsage.<model>.costUSD`), each at
the price in a table built into Claude Code. The model file's price is not
part of it. So the recorded cost of a session that mixes models is right as
long as Claude Code knows each model's price. It gives a model it does not
know the price of its default model.

**What is reported.** The report does not rely on that table for a model the
run recorded a price for. When such a model's `costUSD` differs from its list
price, the report uses the list price for it, in every cost figure and for
control arms too, and names it under "Corrected cost" (`cost_corrections` per
arm) with the dollars recorded and at list price. The list price is the
model's tokens at its recorded price plus 0.01 dollars for each web search.
These costs stay as recorded:

- a model without a price;
- a result that lacks a field the list price needs, such as the duration of
  its cache writes;
- every cost of a run whose record holds no prices.

The cost of a checkpoint whose session was cut off is incomplete, corrected or
not (see "Session timeout").

**When the list price is the wrong one.** Claude Code prices these models on
its own, so a wrong price in a model file shows as a correction. Compare the
file with Anthropic's price page. If the file is wrong, correct it: that
counts from the next run on, because a run keeps the prices it recorded. For a
run already made, the dollars recorded under "Corrected cost" are the right
ones, and the costs and lane stages in its report are not. To report that run
at the right price, copy its `rdm-scbench-run.json` into an empty directory,
correct the price under `models.prices` in the copy, and run `scbench report`
on that directory. The record names the run's output by absolute path, so the
run itself is only read.
