# Codex runtime

Phase three adds an explicit Node API and command runner for real review targets
and roadmap estimates. The runtime imports the canonical review and estimate
modules; it does not invoke Claude's workflow engine. Installed Codex skills
remain the four manual skills. Phase four reconciles this explicit runtime and
packages its dependencies; automated skill integration is later work.

## Operations and ownership

| Operation | Target | Writes |
| --- | --- | --- |
| `plan-review` | Absolute implementation-plan file | Local evidence only; no plan-review tags or status transitions |
| `code-review` | Clean source checkout, full base/head commit IDs, acceptance criteria | Local evidence only; no review gate advancement |
| `estimate` | Existing roadmap in the explicit project | Preview by default; `apply: true` updates unset difficulty (core derives its tier) and commits only this run's plan changeset |

The caller owns sequencing, authorization and deciding what to do with findings.
A completed review run means execution and coverage completed, not that findings
are absent or the item is approved. Code results include the canonical classified
outcome, and an `escalated` one has a `reason`. Inspect the findings and the `acTable`, which has a verdict and a command for each
acceptance criterion, before any independent
status decision. The runtime neither lands source nor marks items done.

Judgment roles are finder, consolidator, refuter and estimator. Every call starts
a fresh, ephemeral Codex CLI process, read-only in the source checkout unless it
is a refuter that runs reproductions (see "Running reproductions"); finders, the
consolidator and refuters have separate contexts. Mechanical reads and writes use direct RDM argv, never an LLM.
This role is shell/file review, without claims of equivalent Claude permissions,
external connectors, or an autonomous implementation agent.

Role restrictions are fixed by the transport, not configurable model bindings:
user config is ignored, approvals are disabled, web search is disabled, and
apps, plugins, remote plugins, browser/computer use, hooks, multi-agent features,
workspace dependencies and image generation are disabled. Managed/project MCP
configuration remains the trusted host's responsibility. These flags do not
establish universal connector isolation or a filesystem-read allowlist; inspect
that host configuration before running judgment against untrusted material.

## Explicit run specification

The runtime is tested with the repository's pinned Node.js 24, Git, the selected RDM executable,
and a Codex CLI on `PATH` with working authentication for judgment calls.
Repository development uses the Node version pinned in `.mise.toml`.
Ordinary RDM CLI commands still require only the installed binary.
Install the four manual skills and the explicit runtime into a source repository:

```sh
rdm agent-config codex --skills --project my-project --out /absolute/path/to/source
node /absolute/path/to/source/.agents/rdm-runtime/rdm-codex.mjs /absolute/path/to/run-spec.json
```

`--user` emits the runtime under `~/.agents/rdm-runtime`, alongside the user
skills, independently of `CODEX_HOME`. Refresh rewrites generated paths and
preserves unrelated files; inspect existing files before emission. The runtime
is self-contained and does not load this checkout's `.claude` tree. It installs
no automated skill entrypoints and does not invoke the Claude Workflow tool.
The same runtime remains directly callable from this checkout:

```sh
node scripts/rdm-codex.mjs /absolute/path/to/run-spec.json
```

The runner prints a JSON result on success and exits nonzero on runtime failure.
This example reviews an implementation plan. The model and effort each judgment
runs at come from core (see "Model policy" below), not from this file.

```json
{
  "operation": "plan-review",
  "sourceDir": "/absolute/path/to/source-worktree",
  "planRoot": "/absolute/path/to/separate-plan-repo",
  "rdmBin": "/absolute/path/to/source-worktree/scripts/rdm-dev.sh",
  "project": "rdm",
  "session": "codex-your-conversation-id",
  "runDir": "/absolute/private/evidence/new-run-001",
  "planFile": "/absolute/path/to/implementation-plan.md",
  "concurrency": 3,
  "agentTimeoutMs": 180000,
  "rdmTimeoutMs": 120000
}
```

Source and plan paths must resolve to separate existing git checkout roots.
The source must have a branch and both repositories must have a HEAD commit.
The executable must be absolute and executable. When developing rdm, select
that source checkout's rebuild-before-use `scripts/rdm-dev.sh`.
`runDir` must not exist, and its existing parent must be canonical with no
symlink components. Use an evidence location outside the source checkout so
review evidence does not dirty the reviewed tree. Evidence permissions are
private (directory 0700, files 0600).

The supplied session identifies the caller. Each run mints a distinct
`codex-<UUID>` session, recorded as `manifest.identity.session`; the caller
session is retained as `parentSession`. Runtime writes and commits use only
that owned session, keeping preexisting caller-session changes separate.
Direct commands receive the selected RDM identity, with inherited `RDM_*` and
Git override variables removed. No `--all`, root, changeset or session override
is accepted by the direct-command API.

Concurrency is 1–8 (default 3). `agentTimeoutMs` is bounded to one hour and defaults
to three minutes, or to 30 minutes for a call that runs reproductions, which may have
to build the project first; direct
RDM timeout is 1–600000 milliseconds (default 120000). Long rebuilds may require
raising the latter explicitly. The JavaScript API also accepts an AbortSignal
as `signal`; it cannot be represented in a JSON file.

### Model policy

The runtime resolves `review-find`, `review-verify`, `review-consolidate`, or
estimation's `plan` step through `rdm model resolve <step> --host codex --format json` and runs
each judgment at exactly the returned `{model, effort}` — `-m <model>` and
`model_reasoning_effort="<effort>"`. Core owns the whole policy: tier policy,
the plan floor, the review floor, and the per-host profile table
([`model-profiles.md`](model-profiles.md)). To change what Codex runs, configure
`[models.profiles.codex.<tier>]` (model and/or effort) or `[models.steps]` in
`rdm.toml`; `rdm model show --host codex` prints the effective table. There is
no fixed default effort in the runtime.

An optional `tier` supplies a core hint (`small`, `medium`, `large`,
`frontier`). For a phase code review, the item's model tier is used when
present.

`host` is optional. `host.tiers` and `host.steps` — the runtime's former
model bindings — are **refused** with an error naming the `[models]` keys to
use instead, so an old spec cannot silently override core policy. When
`host.capabilities` is present it remains a guard: the resolved model must be
listed there with the resolved effort, or the run stops:

```json
{"host":{"capabilities":{"gpt-6-astra":["medium","high","xhigh"],"gpt-6-sol":["medium","high"]}}}
```

Claude aliases are rejected, as is any effort outside `low`, `medium`, `high`
and `xhigh`. Unsupported combinations and account errors stop the run; there is
no silent model substitution.

### Review targets

For `plan-review`, set `planFile` to the exact nonempty implementation-plan
file. The canonical implementation-plan driver reviews a content snapshot,
and the runtime rejects a changed file before accepting the result. It does
not perform a high-level roadmap review or persist document review actions.
Parent-intent coverage follows the canonical driver's reported coverage.
The result carries the driver's `outcome` and `reason`. The review of a file is not
persisted, so every run is a first round unless the spec passes `priorReviews`, the
parsed array `rdm review list --on plan/<slug> --format json` prints for the plan the
file was written from. With it, an architecture rule broken in two rounds, or one the
planner disputed, ends the review `escalated`. A value that is not an array is refused.
Set `roadmap` to supply parent intent and `reviewers` to select review dimensions.
An optional phase `item` validates the registered checkout and pins source
context using `base`/`head` (defaulting to current HEAD). A persisted plan is
not yet supported as this operation's target; phase seven owns that integration.
Source revision fields without an `item` are rejected rather than silently
ignored: a source pin must name the phase it belongs to.

For `code-review`, replace `planFile` with full hexadecimal `base` and `head`
commit IDs, plus either explicit `target` text containing acceptance criteria
or an item reference:

```json
{"item":{"type":"phase","roadmap":"codex-agent-support","phase":"phase-3-host-agnostic-runtime-adapter"}}
```

Optional `planSlug` supplies the approved implementation plan used for scope
grading. The runtime reads it through the selected CLI/project, checks approval,
passes its read command to reviewers, and rejects plan drift during the review.

The head must equal checkout HEAD, base must be its ancestor, the range must
have a nonempty diff, and the worktree must be clean including untracked files.
Item reviews use the same guarded phase snapshot for model selection, review
input and final validation, rejecting changes during model resolution. They
read the actual phase body and validate its registered roadmap
worktree and branch. The caller selects dimensions with `reviewers`; omitting
the selection runs every canonical reviewer. The runtime executes canonical
finder/refuter orchestration and rechecks checkout and item snapshots.
An empty selection is rejected. Intentionally omitting the AC reviewer is
distinct from selecting it and failing to obtain its evidence. Failed selected
coverage and missing selected AC evidence are incomplete runs, never clean
approvals. A claim that could hold the work back and that nobody could check ends the run
normally with the outcome `escalated`, unless something else makes it `rework`, and
`reason` names the claim and what stood in the way. So does a reviewer, in either
review, that could not read what it was to review: it is asked once more, and then the
outcome is `escalated` in any case, and `reason` has its error. A normal
nonzero shell lookup is retained in raw evidence but may be followed by a valid
completed judgment; interrupted commands, failed tools, and failed Codex turns
still stop execution.

The runtime also reads the project's rules at `base`, with `rdm guidance list`: those of
the stage `review` for a code review, where a broken rule holds the work back only when
its document is of kind `architecture`, and those of the stage `plan` for a plan review,
where only such a rule can escalate. When the list cannot be read, no rule has a kind; the journal records
that as `review-rules-unavailable`.

Every code review here is a full one. The runtime takes no `prior` review, so it neither reviews only the
new commits nor checks the findings of an earlier review again. It counts no fix rounds either, so no
review here is late: every confirmed finding holds the work back, whether it is serious or small.

### Running reproductions

A code review confirms a defect only by running its reproduction, and with it the
change's own code, on this machine. The runtime cannot tell who wrote a change, so it
runs nothing unless the run specification says so:

```json
{"operation": "code-review", "executeReproductions": true}
```

Set `executeReproductions: true` **only when every commit of the range was written by
the project's own writers**: people who can push to its source repository, or agents
working for them. Never set it for an outside contributor's change, such as a pull
request under review. Any value that is not a boolean is refused before the run is
created.

| Setting | What happens |
|---|---|
| `true` | the refuters of the claimed defects run in one throwaway worktree of `head`, which the runtime removes afterwards |
| `false`, or absent | every call is read-only and no worktree is made. Each claimed defect is `could-not-run`, so a review with one ends `escalated` where nothing else makes it `rework`, and `reason` names this setting |

Without the setting a person judges the reproductions the result lists. Broken rules
and structural problems are checked in both cases, by reading. Who opts in on each
host is listed in [`workflow-schemas.md`](workflow-schemas.md) § "Who may let a review
run the change's code".

`reviewCode` applies the same rule to its spec, also when it is handed
`deps.worktree`. With the setting it uses that lifecycle, else
`createReviewWorktree(ctx, {head})`: the runtime itself creates the worktree, resets it
before each refuter and removes it, also when the run is cancelled, with `rdm worktree
throwaway` and `throwaway-remove`. The sequence and what each failure leads to are in
`workflow-schemas.md` § "`deps.worktree`: one throwaway worktree per review".

A refuter called with the option `worktree` runs with that directory as its
working directory and `--sandbox workspace-write`, without network access. Every
other call stays `--sandbox read-only` in the source checkout, and only a refuter
may have the option. The directory must exist, be given as an absolute path, and
be neither the source checkout nor the plan repo, nor inside or around either;
otherwise the call is refused before a process starts. The `agent-started`
journal record holds the working directory and the sandbox.

The sandbox denies a refuter writes to the source checkout and to the repository's
git directory, so it can make no commit, branch or stash. It leaves `/tmp` and
`TMPDIR` writable: a checkout or plan repo kept there is not protected. A project
whose build writes elsewhere, such as to a package cache in the home directory, cannot
be built there; its reproductions are `could-not-run`.

What the sandbox does not cover: the change's code runs with the user's rights to read
files. A finder that read hostile text elsewhere, such as in a dependency, could be led
to write a harmful command; the refuter reads each command before it runs it and
refuses what reaches outside the worktree.

### Estimates

For `estimate`, replace the review fields with `roadmap` and optionally
`apply: true`. Preview returns proposals without modifying plan documents.
Apply validates the complete judgment batch before any writes, rechecks each
phase, then supplies its opaque `estimate_snapshot` token to the core conditional
update. Core checks that snapshot and requires difficulty/model to remain unset
within the mutation read/write cycle, so a concurrent committed edit between
adapter read and update cannot be overwritten. It preserves tags and existing
body, and writes only still-unset difficulty; it does not append Estimate body
notes. It reads back persisted values/core tier and
commits only the runtime-owned session. Before reporting success, it verifies
the committed estimates and that the owned session journal has settled; a
successful commit process that skipped a vanished path is insufficient.
Already estimated phases are skipped.
An interrupted update, commit, failed readback or later drift stops execution
and requires inspection before another apply run.

## Evidence and recovery

Each fresh run contains `manifest.json`, an append-only fsynced `journal.jsonl`,
per-call private Codex event/stderr evidence, and a final `result.json` when
finalization succeeds. The manifest records source root, branch, HEAD, plan
HEAD, binary, project, caller/owned sessions, lifecycle and uncertainty. It also
records the runner PID, parent PID, hostname, executable/argv and approximate
process start time for interrupted-run inspection.
Journal records associate agent calls with thread IDs and usage, model
resolution, target snapshots, and direct command argv/output. Source HEAD
and plan commits are separate evidence. Keep artifacts private: prompts and
outputs can contain source or plan text despite diagnostic redaction.

A crash can leave `status: running` and a write intent without acknowledgement.
Treat that as uncertain even if `uncertainWrites` is still false. Explicit
failed writes and postwrite readback failures set uncertainty. The runtime
never reopens a run directory, replays mutations, or claims successful
completion after an uncertain write.

Before inspecting mutations or starting another run, stop the old runner.
Read `manifest.runner`, confirm you are on its recorded hostname, and inspect
the recorded PID (replace `12345` below with that value):

```sh
ps -p 12345 -o pid=,ppid=,lstart=,command=
```

Compare executable/command, parent and process start time with the manifest.
The recorded start time is approximate; PID reuse means a matching number
alone is insufficient. If the process is still the recorded runner, send
`kill -TERM 12345`, then repeat `ps` until that runner has exited. Do not signal
an unrelated process whose PID was reused. If identity is ambiguous, inspect
further rather than retrying the operation concurrently.

During active Codex or direct RDM calls, the runtime handles SIGTERM/SIGINT by cancelling
and terminating the child process group. A hard crash or SIGKILL may bypass
that cleanup. The runner PID and model thread IDs do not prove absence of
stray child processes: inspect process command lines and groups for the
recorded checkout before restarting, and resolve surviving related work
explicitly. A direct RDM subprocess may also finish a mutation after runner
termination, so wait for related work to stop before readback.

Inspect `manifest.json` and every `write-intent` / `write-acknowledged` /
`write-uncertain` event. Using the **owned session from that manifest**, set:

```sh
export RDM_BIN=/absolute/path/to/recorded/source/scripts/rdm-dev.sh
export RDM_ROOT=/absolute/path/to/recorded/plan-repo
export RDM_PROJECT=recorded-project
export RDM_SESSION=codex-owned-session-from-manifest
"$RDM_BIN" session id --format json
"$RDM_BIN" session journal --format json
"$RDM_BIN" status
"$RDM_BIN" phase show phase-stem --roadmap roadmap-slug --project "$RDM_PROJECT" --format json
git -C "$RDM_ROOT" log -5 --oneline
```

Compare actual phase body/difficulty/tags, session-owned paths and recent plan
commits with the recorded intended writes and before/after plan HEADs. Resolve
any remaining staged changes deliberately under that exact session; do not
commit all changes or adopt unrelated sessions. A commit may have succeeded
before its acknowledgement was lost, so inspect history before deciding a
commit is needed. Restart with a new `runDir` only after reconciling prior
side effects. Read-only review failures can be rerun against freshly verified
targets with a new evidence directory.

## API and boundaries

`runRuntime(spec)` in `scripts/lib/codex-runtime.mjs` is the command runner's
API. `createRun(spec)` exposes `identity`, `session`, `runDir`,
`rdm(args, {json, mutating})`, `record(type, data)`, `finish(result)`, and
`fail(error)`. Callers supply exact argv including `--format json` when needed.
`rdm` returns a Promise; await it. `json` parses stdout; `mutating` records
durable intent before execution. Direct subprocesses support cancellation and
timeouts, await process-group shutdown, and reject further commands or final
success after cancellation.
`cleanup(args)` runs one more command even in a cancelled run, for removing what
the run left outside the plan repo, such as a review's worktree. The same timeout
bounds it. It is journalled as `cleanup-started` and then `cleanup-completed` or
`cleanup-failed`, and it is no plan write, so a failure leaves no uncertainty.
Adapters that detect uncertainty after a successful process must throw an
error with `uncertainWrites: true`, which `fail` persists. Existing run
evidence cannot be reused and terminal contexts reject more commands.

Unsupported: autonomous dispatch/autopilot, source edits or landing,
automated review gate/status writes, plan-target auto-act/tag persistence,
backlog/document drivers, interrupted-write replay, and production skill
entrypoints beyond the manual lane. These are explicit capability boundaries,
not claims of complete workflow parity.

Canonical production sources remain under `scripts/` and
`.claude/workflows/lib/`. `node scripts/gen-codex-runtime.mjs` refreshes the
generated runtime templates embedded by rdm-core, relocating only shared-module
imports. `sh scripts/gen-codex-skills.sh` also refreshes these templates before
emitting the local skill/runtime tree. Never edit generated runtime copies.

Credential-free Rust tests own fixtures, scripted judgments and assertions:

```sh
cargo nextest run -p rdm-ext-agent-config -E 'test(codex)'
cargo nextest run -p rdm-cli --test codex_runtime --test codex_estimate --test codex_estimate_interruption --test codex_distribution
```

The distribution tests execute emitted production modules in foreign source
and plan repositories using Cargo's binary. Byte checks protect generation
ownership; they are separate from those behavioral tests. Missing Node fails
with setup guidance. These tests exercise contracts and isolated fixtures. Live authenticated
runs have separate evidence; passing fixtures alone does not establish a
successful account/model invocation or completed independent review.
[Workflow JavaScript is tested under Node](decisions/workflow-javascript-is-tested-under-node.md)
says why Rust owns these tests.
