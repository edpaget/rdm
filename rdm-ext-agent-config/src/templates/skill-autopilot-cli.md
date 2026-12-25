---
name: rdm-autopilot
description: Drive one named rdm roadmap from not-started to reviewed autonomously — pick the next actionable phase, estimate it, dispatch it on its model tier, interpret the outcome, and advance, parking the phase and stopping the run on the first blocker instead of interrupting
{{claude}}allowed-tools:
  - Bash
  - Workflow
  - Skill
{{/}}---

{{pi}}`$ARGUMENTS` in this skill is the text typed after `/skill:rdm-autopilot`, or the `args` given to `Skill`. It stands below the skill.

{{/}}Drive **one** rdm roadmap from `not-started` to `reviewed` with no per-phase human approval. This skill drives the loop **itself**, in prose. The one Workflow-tool call it makes is `rdm-wf-estimate` (the difficulty pre-pass, a real parallel fan-out); each per-phase unit is the `rdm-dispatch-phase` orchestrator, entered with the `Skill` tool into this same session (see step 4). Every other step — fetching `rdm next`, persisting an advance or a park, reading a write back to confirm it landed — is a plain {{claude}}Bash{{/}}{{pi}}`bash`{{/}} command this skill runs directly in its own context, because it is already a live agent with {{claude}}Bash access{{/}}{{pi}}`bash`{{/}} and the repo in context.

{{claude}}**Why `Skill` and not `Agent` for the per-phase unit:** an `Agent`-spawned subagent has no `Workflow` tool at all, so the orchestrator's code-review call could not be made there. `Skill` loads the procedure into this turn and keeps the tool; `Agent` would silently strand the call. See [`docs/workflow-vs-prose-boundary.md`](docs/workflow-vs-prose-boundary.md) for why the drive loop and the per-phase driver are both prose while `rdm-wf-estimate` and the review engine stay Workflow scripts (a fixed mechanism over a real fan-out).

{{/}}{{pi}}**Run this in the session the user started.** It works with the tools `bash`, `Workflow` and `Skill`. The last two come from rdm's pi extension, which is installed with this skill. An agent that you start with `Agent` has neither `Workflow` nor `Agent`, so it could run neither this loop nor `rdm-dispatch-phase`: never hand either of them to one. If this session has no `Workflow` tool, the extension is not loaded: say so and stop.

{{/}}A phase that cannot be advanced is parked `blocked`, not raised as a mid-run question — parking is still non-interactive, so the run never stops to ask the user anything. But a park now **ends the run immediately**: the loop never dispatches a later phase on top of one already known to be defective on the shared `roadmap/<slug>` worktree.{{claude}} This was observed on 2026-09-22 — a phase escalated with real defects, and autopilot parked it and dispatched the next phase on top of it anyway. See [`docs/autonomous-loop.md`](docs/autonomous-loop.md) § "Budgets and stop conditions" for the full rationale.{{/}}{{pi}} The next run does not step over it either (step 4, item 3).{{/}}

## Contract

**Input** (`$ARGUMENTS`): a **required roadmap slug**, optionally followed by `--rdm-bin <path>`, `--project <name>`, `--max-phases N`, `--plan-only`, `--max-plan-revise N`, and/or `--models <preset>`. The slug names the single roadmap this run drives. If no slug is given, stop before invoking anything and say so — do not attempt a partial estimate or drive-loop start. `--rdm-bin` is **optional** and has no pre-flight stop of its own; when it is not supplied, use `$RDM_BIN` if it is set, otherwise a plain `rdm` on `PATH`.{{claude}} `docs/workflow-schemas.md` § "Environment args: `rdmBin` and `project`" is the canonical resolution order — do not restate it here.{{/}}

Every {{claude}}Bash{{/}}{{pi}}`bash`{{/}} command and Workflow payload below is written against two placeholders resolved once in step 1: `<rdmBin>` — the executable resolved by that order — and `<proj-flag>` — ` --project <project>` for the project resolved there (never an empty `--project` value).

**The four guardrails, together, in one place:**

1. **Single roadmap.** The loop never roams to another roadmap — choosing which roadmap to advance stays a human decision. Every `rdm next` / `rdm phase update` / `rdm phase show` command below is scoped with the **same fixed** `--roadmap <slug>` throughout this run; nothing ever substitutes a different one.
2. **`main` is never touched.** Autopilot leaves every reviewed phase on the `roadmap/<slug>` branch; landing to `main` is the separate **`rdm-land`** skill. There is no `--land` flag here, and no {{claude}}Bash{{/}}{{pi}}`bash`{{/}} command in this loop ever runs `git checkout`/`merge`/`rebase` against `main`.
3. **No `Done:` trailer.** This skill never emits a `Done:` line: its advance step only persists the status the OUTCOME carries, directly via `rdm phase update --status <status> --no-edit` (a status-only write — it never stages or writes a commit message). **`rdm-land` reads the same `writesCompletion: true` signal** and, after landing, marks the item `done` itself with the landed tip's commit — no trailer is written by anyone in this flow.
4. {{claude}}**`--permission-mode auto` for unattended runs.** Launch with `--permission-mode auto` (or `bypassPermissions` in a sandbox) so this skill's own Bash commands, the `rdm-wf-estimate` Workflow call, and the `rdm-dispatch-phase` orchestrator's own calls don't block on a permission prompt.{{/}}{{pi}}**Nothing destructive.** pi asks nothing before it runs a command, so nothing blocks an unattended run, and nothing stops a harmful command. Never run `git stash -u`, `git reset --hard`, `git clean -fdx` or `rdm discard --force`: they destroy uncommitted work, or take it out of the tree, and that work may be another session's. Only a container around pi limits what a command can reach.{{/}}

This skill is **non-interactive**.

## What to do

### 1. Parse `$ARGUMENTS`

- `roadmap` — the required slug (first positional argument). Missing → stop immediately, before step 2, and say so.
- `rdmBin` — the **optional** executable path following `--rdm-bin`. There is **no** pre-flight stop for it: when it is not supplied, use `$RDM_BIN` if set, else a plain `rdm` on `PATH`. The literal sentinel `rdm` requests `PATH` resolution deliberately. Never probe the filesystem to pick a binary. This resolves the `<rdmBin>` placeholder used everywhere below.
- `project` — the name following `--project` when given, otherwise the name in `{proj_flag}`. Only when no project name applies does the `<proj-flag>` placeholder render as nothing (never an empty `--project` value), leaving rdm's own `RDM_PROJECT`/`default_project` chain to resolve it. Forward this same `project` to `rdm-wf-estimate` and `rdm-dispatch-phase`, so the loop and every unit act on one project.
- `maxPhases` — the positive integer following `--max-phases`, when present (omit otherwise — unbounded by phase count).
- `planOnly` — `true` when `--plan-only` is present (omit otherwise).
- `maxPlanRevise` — the non-negative integer following `--max-plan-revise`, when present (omit otherwise — `rdm-dispatch-phase` applies its own default of 2). `0` is legal and distinct from unset: it means "terminate on the first blocking plan review, no revise round at all".
- `models` — `--models <preset>`, optional. The name of a model preset for this run. When given, every `rdm model resolve` this skill runs carries `--preset <preset>`; when absent, no flag is added and `RDM_MODEL_PRESET` / the `[models] preset` key still select (see `rdm model show{{pi}} --host pi{{/}}` for the selectable names). The name is passed through verbatim and never interpreted here; an unknown name fails at the first resolve with rdm's own error. Forwarded unchanged to `rdm-dispatch-phase`.
- `globalBudget` — **not** a user-facing flag. It stays an internal constant, `DEFAULT_GLOBAL_BUDGET = 50`, hardcoded in this loop (see step 4).

### 2. Hoist the phase list

{{pi}}When this skill was loaded again after a compaction, skip this step and step 3, and go on as "After a compaction" in step 4 says.

{{/}}- **Open the run record first**, before anything else this run does (so before step 3's estimate pre-pass):

  ```bash
  <rdmBin> run record --driver autopilot --roadmap <slug>{{pi}} --args "<arguments>"{{/}}<proj-flag>
  ```

  Read the id it prints and keep that literal id in your working context as `runId` for the whole run; substitute the literal id wherever `<runId>` appears in later commands (shell variables do not survive between {{claude}}Bash{{/}}{{pi}}`bash`{{/}} calls). It is staged and is committed by the close commit in step 5. {{claude}}The session uuid comes from `CLAUDE_CODE_SESSION_ID` by itself, so pass no `--session-uuid`.{{/}}{{pi}}`<arguments>` is `$ARGUMENTS`, as the user gave it: the run goes on from it after a compaction.

  The command warns that no session uuid was recorded. That is expected: the uuid names a transcript of Claude Code, which a pi session does not have. Do not follow the advice in the warning. Pass no `--session-uuid`, and do not set `CLAUDE_CODE_SESSION_ID`, because that variable also decides which changeset your commands stage into.{{/}}

  **Run accounting is best-effort.** Every `rdm run …` call and every `chore(plan): close run <id>` commit is observation only. If one exits nonzero, log a one-line warning naming the command and its stderr and carry on exactly as if it had succeeded. Never park, stop, retry or change an outcome because of one. If `run record` itself failed, there is no id: skip every later `rdm run` call and the close commit for this run, and say so once in the warning.
- Run `<rdmBin> phase list --roadmap <slug><proj-flag> --format json` and take the parsed array verbatim as `phaseList`. It feeds the `rdm-wf-estimate` Workflow's unestimated-phase filter directly (mirroring `rdm-estimate`'s own contract) — do not filter or summarize it yourself.

### 3. Run the estimate pre-pass — one Workflow call, always

{{claude}}Invoke the **`rdm-wf-estimate` Workflow** (`.claude/workflows/rdm-wf-estimate.js`) via the Workflow tool with `{ roadmap, phaseList, rdmBin, project }` as a JSON object{{/}}{{pi}}Call `Workflow({ name: 'rdm-wf-estimate', args })`, passing `args`, `{ roadmap, phaseList, rdmBin, project }`, as a JSON object, never a stringified value{{/}} (omit `phase` — autopilot always estimates the whole roadmap, never a single phase number; omit `project` when no project name applies). `rdmBin` and `project` are the same resolved values from step 1, so the pre-pass runs against this loop's binary and project instead of an ambient default. Run this call **unconditionally**, even if `phaseList` shows zero unestimated phases — it is a cheap no-op fan-out in that case, the same always-invoke-and-let-it-no-op design the `rdm-estimate` skill itself uses; do not skip it as an optimization.{{pi}} The call waits for the result. The tool also writes the result to a JSON file and names it, and it shows a long result only there. Take `writebackCommands` from that file with a program that reads JSON, such as `node` or `jq`, instead of copying it by hand.{{/}}

Do not reimplement any part of the estimate pass in prose here — the filtering and the per-phase rating fan-out stay entirely inside the workflow. The workflow persists nothing: run each returned `writebackCommands` entry in {{claude}}Bash{{/}}{{pi}}`bash`{{/}}, in order, **exactly as returned** (each is one `phase update --difficulty` command).

If the `rdm-wf-estimate` invocation or a writeback errors, log a warning and continue straight into the drive loop **non-fatally** — an unrated phase simply falls back to whatever tier `rdm next` reports (empty/medium) when it's dispatched. Do not let a failed pre-pass abort the run.

### 4. Enter the drive loop

Maintain, in this skill's own working context (nothing here is persisted by rdm): `runId` (from step 2, when captured), `dispatchCount = 0`, `completed = []` (ordered), `escalations = []` (ordered), and — **only when `planOnly` is set** — a `planOnlySeen` set of stems already plan-vetted this run. There is no "seen" tracking in normal mode; normal-mode progress is driven purely by the persisted phase status that an advance/park write changes, which `rdm next` reads to step forward.

Loop:

1. **Budget check.** If `dispatchCount >= 50` (the internal `DEFAULT_GLOBAL_BUDGET`) or (`maxPhases` is set and `dispatchCount >= maxPhases`), stop with `stopReason: budget` and go to step 5. **This one counter is shared** between the global cap and `--max-phases`, and it increments on every dispatch. Both stop the *run* and say nothing about the work: a dispatch is never repeated for the same phase, because rework happens inside it.
2. **Fetch the next phase.** Run `<rdmBin> next --roadmap <slug><proj-flag> --format json` directly {{claude}}via Bash{{/}}{{pi}}with `bash`{{/}} and read its JSON output yourself — there is no fetch subagent.
3. **Classify the result** (mirrors `interpretNext`):
{{pi}}   - **The parked phases first.** When the answer has `parked`, stop without a dispatch, whatever its `result` is, and also under `--plan-only`: nothing is built on top of a parked phase. `parked` lists the blocked phases that stand before the next one. Append `{ stem, reason }` to `escalations` for each entry, in order, with its `blocked_reason` as the reason, or "no reason recorded" when it has none. Write no status, because they are parked already. Set `stopReason: escalated` and name the first of them on the stop-reason line, `escalated (<stem>)`. The cases below are for an answer without `parked`.
{{/}}   - `result: "phase"` with a non-empty `stem` → work it (go to 4).
   - `result: "phase"` **missing** `stem` → this is malformed. Stop with `stopReason: unparseable` — **never** treat a malformed or unrecognized payload as `"nothing"` (that reason is reserved for a genuine, well-formed "no actionable phase" answer). Record a summary-only escalation `{ stem: "(fetch:next)", reason: "[fetch] unparseable rdm-next payload: <bounded description of the raw output>" }` — since no phase stem is known at this point, this entry is never parked via `rdm phase update` and will **not** appear in `rdm review blocked`; it only ever appears in this run's printed summary.
   - `result: "blocked-on-dependencies"` → stop with `stopReason: blocked-on-dependencies` (well-formed, known-good).
   - `result: "nothing"` → stop with `stopReason: nothing` (well-formed, known-good).
   - Go to step 5 for any stop.
4. **Work the phase**, stem `S`, tier `T` (`next.model`, defaulting to `medium` when unset):
   - Under `--plan-only`, if `S` is already in `planOnlySeen`, stop with `stopReason: plan-only-exhausted` and go to step 5 — a plan-only pass never advances or persists a terminal status, so `rdm next` will keep returning the same stem forever; this in-memory check is what detects the repeat (there is no rdm-side marker to lean on).
   - Otherwise, **enter the `rdm-dispatch-phase` orchestrator in this same session** with the `Skill` tool:

     ```
     Skill({ skill: 'rdm-dispatch-phase',
             args: '<slug> S' + flags })
     ```

     where `flags` forwards, as ARGUMENTS text and only when this run's `$ARGUMENTS` set them:
     `--plan-only`, `--max-plan-revise N`, `--models <preset>`
     (unchanged, so every phase of the run is on the same preset),
     `--rdm-bin <rdmBin>`, `--project <project>`, and, whenever `runId` was captured, **always** `--run <runId>`. **Never** enter it with `Agent` — see the reachability note above. There
     is no `phaseMeta`/`alreadyInProgress`/`dispatch.verify` hoist to assemble: the orchestrator
     runs in this same session with {{claude}}Bash{{/}}{{pi}}`bash`{{/}}, so it reads what it needs itself. The orchestrator stamps
     the phase `in-progress` (skipped under `--plan-only`), pins the checkout identity, plans, waits
     for the plan approval, implements, verifies, code-reviews, triages every comment on the
     persisted review, and performs the gated terminal status write, then returns the OUTCOME below.
{{pi}}
     **Before each of these calls**, write this line into your reply, with the values filled in ("without a record" for a run that has none). After a
     compaction it is what brings you back:

     > autopilot run `<runId>`, phase S. After a compaction, before anything else: load the skill `rdm-autopilot` again with the arguments "`<arguments>`", open no new run, and go on with this one.

     `--interactive` is never among the flags: agents review the plan, and nobody is asked. `Skill` returns the
     orchestrator in parts. Call it again for each further part, as every part says, and act only when you have
     read them all. Load it anew, all parts, for **every** phase, also when an earlier copy is still in the
     context. The orchestrator calls its OUTCOME your final message. Here it ends the phase and not your reply:
     go on with this loop right away.
{{/}}   - Read the returned OUTCOME object's `outcome`, `status`, and `reason` fields.
   - **Interpret the outcome** (mirrors `interpretOutcome`):
     - `outcome: "reviewed"`, **not** plan-only → **advance**: {{claude}}run `<rdmBin> phase update S --status <OUTCOME.status || reviewed> --no-edit --roadmap <slug><proj-flag>`, then{{/}}{{pi}}run `<rdmBin> phase update S --status <status> --no-edit --roadmap <slug><proj-flag>`, where `<status>` is the `status` of the OUTCOME, or `reviewed` when it has none, then{{/}} read it back with `<rdmBin> phase show S --roadmap <slug><proj-flag> --format json` and confirm `status` matches. Retry the write+read-back up to **2** times total (`DEFAULT_MAX_ADVANCE_ATTEMPTS`). On success: append `S` to `completed`, log `"phase S reviewed — advancing"`, continue the loop from step 1. On repeated failure: park `S` (below) with reason `"[code] advance to reviewed failed repeatedly"` — never report a false completion.
     - `outcome: "reviewed"`, plan-only → **noop-vetted**: add `S` to `planOnlySeen`, append `S` to `completed` (a plan-only pass records a vetted phase as completed, same bucket), log `"plan-only vetted S"`, continue the loop from step 1.
     - `outcome: "escalated"` → **park** with `OUTCOME.reason` if present, else `"[plan] dispatch escalated at the plan gate"`.
{{pi}}     - `outcome: "stopped"` → **stop**: the tools failed, not the work. Write no status, so the phase keeps the one it has, and add nothing to `escalations`. Set `stopReason: tool-failure` and go to step 5.
{{/}}     - Anything else (a corrupted or unrecognized OUTCOME value; a dispatch reworks by itself and never returns `rework`) → **park** with reason `"[code] unrecognized dispatch outcome: <value>"` — never silently advance or silently stop.
   - **Park**: the reason can quote check output, findings or a refusal, and a shell runs the backticks and `$(...)` in such text when it stands inside double quotes. So **never** write it into the command: fill a variable from a quoted heredoc and pass the variable, both in one {{claude}}Bash{{/}}{{pi}}`bash`{{/}} call (`%?` drops the last newline; when the reason itself has a line `RDM_TEXT`, choose another delimiter):

     ```bash
     IFS= read -r -d '' reason <<'RDM_TEXT' || true
     <reason>
     RDM_TEXT
     <rdmBin> phase update S --status blocked --reason "${reason%?}" --no-edit --roadmap <slug><proj-flag>
     ```

     Write the heredoc's lines without this list's indentation. Then read it back with `<rdmBin> phase show S --roadmap <slug><proj-flag> --format json` and confirm `status: blocked`. Retry up to **2** times total (`DEFAULT_MAX_PARK_ATTEMPTS`). Whether or not the read-back ever confirms, append `{ stem: S, reason }` to `escalations`, set `stopReason: escalated`, and go to step 5 (stop) — do **not** continue the loop, regardless of whether the read-back confirmed. An unconfirmed park write must never abort the run before it can print its summary; log a loud warning in that case instead (the plan-repo status may not reflect the park, but the escalation is still recorded here). The parked phase's own commits stay right where they are, on the shared `roadmap/<slug>` branch; because this run stops here, nothing is dispatched on top of them in *this* run. {{claude}}A human who resolves the park and re-invokes autopilot (or `rdm-dispatch-phase` directly) resumes from `rdm next` exactly as before.{{/}}{{pi}}The next run stops at it too (item 3), until a person has dealt with it: they have the phase finished with `rdm-do <slug> S --auto`, or set it back to `in-progress` and start autopilot again.{{/}}
5. **Stop.** Exit the loop and proceed to "Print the summary" below.
{{pi}}
#### After a compaction

pi summarizes a long session, and the text of this skill does not survive that. The run goes on all the same, because its progress is in rdm. This holds only in the session that opened the run: a session in which the user starts autopilot anew opens a run of its own.

1. **Open no second run.** Keep the `runId`. If the summary lost it too, it is the newest run with `status: open` and the driver `autopilot` in `<rdmBin> run list --roadmap <slug><proj-flag> --format json`.
2. Read `<rdmBin> run show <runId><proj-flag> --format json`. Its `args` are the arguments of the run. When the text of this skill is no longer in the context, load it again with `Skill` and those arguments. So the limit and the preset stay as they were.
3. **Take the counts from its `units`.** Their number is `dispatchCount`. Those that ended `reviewed` are `completed`. Under `--plan-only`, those that ended `plan-only-vetted` are both `completed` and `planOnlySeen`. Without a run record, count from the context.
4. **If the last unit has no end**, that phase is unfinished: enter `rdm-dispatch-phase` for it again. Its step 2 finds the work on record. `dispatchCount` has it already, so do not count it twice. rdm refuses the `unit-start` of that pass, because the unit is still open. That is expected: do not end the unit, as the message advises, and open no other run. The `unit-end` of that pass ends it.
5. **If the last unit ended `escalated`**, the run stops here, without the budget check. Read its phase, `S`, with `<rdmBin> phase show S --roadmap <slug><proj-flag> --format json`. When its `status` is `blocked`, the park is written: append `{ stem: S, reason }` to `escalations`, with its `blocked_reason` as the reason, or "no reason recorded" when it has none, set `stopReason: escalated`, and go to step 5, "Print the summary". With any other status the park is still missing, and a `blocked_reason` there is from an earlier one: do the **Park** of the loop, which stops the run too. Its reason is the one the summary of the session kept, or else `"[code] dispatch escalated, reason lost in a compaction"`.
6. **If the last unit ended `stopped`**, the run stops here too, without the budget check: set `stopReason: tool-failure`, and go to step 5, "Print the summary". The `<reason>` there is the one the summary of the session kept, or else "reason lost in a compaction".
7. Otherwise go on with item 1 of the loop.
{{/}}
### 5. Print the summary

Every stop path lands here, so first close the run record and commit it:

```bash
<rdmBin> run close <runId> --stop-reason "<stop reason>"<proj-flag>
<rdmBin> commit -m "chore(plan): close run <runId>"
```

`<stop reason>` is the `stopReason` value exactly as the summary's stop-reason line renders it, with `escalated (<stem>)` for an escalation stop{{pi}} and `tool-failure (<stem>)` when the tools failed{{/}}. This is the run's last plan-repo write. The commit also picks up the staged unit-end the final dispatch wrote, plus the park or advance status this loop staged. It stays best-effort (step 2): a failed close or commit is a warning, and the summary below is still printed.

Compose this yourself, in this exact structure (mirrors `buildSummary`), and print it verbatim as your final message — do not paraphrase or truncate it:

```
autopilot summary for roadmap/<slug>
<one of the two lines below>
phases completed (<n>): <stem, stem, ... or "none">
escalations awaiting review (<n>): <"none", or the block below>
  - <stem> [<stage>]: <reason>
  ...
review the queue: <rdmBin> review blocked<proj-flag>
[note: ... only if a [fetch]-tagged escalation is present, see below]
reviewed work is left on the roadmap/<slug> branch; main is never touched.
```

- The stop-reason line is either `stop reason: <reason>` (a known-good reason) or, for anything else, the loud `*** ABNORMAL TERMINATION (stop reason: <reason>) — the roadmap was NOT driven to exhaustion; do not read this as a completed run.` The **known-good allowlist** is exactly: `nothing`, `blocked-on-dependencies`, `budget`, `plan-only-exhausted`, `escalated`. Anything else — including a hypothetical future reason, or literally `unparseable` — gets the abnormal banner, never the plain line. Treat this as an allowlist, not a denylist keyed on one literal, so an unrecognized future reason is fail-safe flagged rather than silently trusted. `escalated` is the one known-good reason whose line embeds an identifier: when `stopReason` is `escalated`, render it as `stop reason: escalated (<stem>)`, naming the phase that caused the stop.{{pi}} `tool-failure` is not on the allowlist, because the roadmap is unfinished: it gets the loud line, with `tool-failure (<stem>)` as its reason. Directly below that line, add one more: `the tools failed, not the work: <reason>. <stem> keeps its status; start again with the same command.`{{/}}
- `phases completed` lists stems in the order they completed (advance or noop-vetted), comma-joined, or `none`. Log each unit's `planId` and `reviewIds` alongside its stem as you go — they are pass-through fields the orchestrator returns, and they are the entry points into the persisted trail for whoever reads this summary. They add no branch: no decision in this loop reads them.
- `escalations awaiting review` renders each entry as `<stem> [<stage>]: <reason>`, where `<stage>` is parsed from the reason's leading `[tag]` (`plan`, `code`, `replan` or `fetch`; defaulting to `code` if unparseable), followed by the `rdm review blocked` pointer line.
- If **any** escalation is tagged `[fetch]`, add the loud note: `note: [fetch]-tagged entries above are summary-only — no phase is known to park against, so they will NOT appear in the` `rdm review blocked` `queue; act on them directly from this summary.` (Only a fetch-stage escalation, from step 4.3 above, is ever fetch-tagged — `[plan]`/`[code]`/`[replan]` escalations always have a real stem and are genuinely queued.)
- The closing line is always present, regardless of outcome.

## Run modes

- `--max-phases N` — bounded run: dispatch at most `N` phases this pass, then stop and summarize. Use it to take a roadmap a few phases at a time.{{pi}} With `--max-phases 1` in a new session each time, no session gets long.{{/}}
- `--plan-only` — dry-run the planning half: each dispatch stops after its plan gate, so you get cheap plan vetting without writing any code.
- `--models <preset>` — run the whole roadmap on one model preset: forwarded unchanged to every `rdm-dispatch-phase` unit, which adds `--preset <preset>` to each of its model resolutions. Absent, nothing is added and `RDM_MODEL_PRESET` / the `[models] preset` key still select.
- `--max-plan-revise N` — override the orchestrator's **in-run** plan-revise budget, which defaults to **2** (N revise rounds after the original plan, i.e. N + 1 attempts). `0` is legal and means "terminate on the first blocking plan review". Code rework has no flag: the orchestrator goes on while each round makes progress, for at most four fix rounds without a person's decision. The plan-revise budget is distinct from this skill's global step budget (step 4.1, default 50){{claude}}; see [`docs/escalation-protocol.md`](docs/escalation-protocol.md) § Budgets.{{/}}{{pi}}.{{/}}

## Recovering a crashed dispatch

{{claude}}This skill's drive loop is itself prose, driven by plain Bash, and so is the per-phase unit it enters with `Skill` — neither has a `Workflow` run of its own to resume. A unit that stalls is recovered by re-entering it: the orchestrator's own resume step reads `rdm plan list --implements <item>` and `rdm review requests` first and picks up at the pending work, so an approved plan and an open review are never discarded or duplicated.

Three `Workflow` runs remain in this lane: step 3's `rdm-wf-estimate` pre-pass, and the plan review and code review the orchestrator invokes. If any crashes mid-flight, relaunch that same script with an added `resumeFromRunId: '<prior runId>'` argument instead of invoking it fresh; any `agent()` call whose `(prompt, opts)` are byte-unchanged replays its cached result. Four caveats apply every time:

- **Stop the prior run first** — a still-running run cannot be resumed.
- **Same-session only** — this only resumes within the current Claude Code session; a later session cannot resume a `runId` from an earlier one.
- **A cached result can be empty** — if the crashed agent produced nothing before dying, the resume replays that emptiness; check the run's `journal.jsonl` before assuming there is something to recover.
- **Conservative prefix** — resume replays only the longest unchanged prefix of the call sequence; the first edited-or-new call, and every call after it, run live. Do not plan around a specific savings figure.

See [`docs/autonomous-loop.md`](docs/autonomous-loop.md) § "Recovering a crashed run" for the full contract.

{{/}}{{pi}}Ask again with the same command. After a stop with `tool-failure`, only its cause has to be removed first. `rdm next` gives the unfinished phase, which is still `in-progress`, and the orchestrator reads the plan and the reviews on record first and picks up at the pending work, so an approved plan and an open review are never discarded or duplicated. A new session opens a run record of its own. The old one stays open, which says that its session ended before it could close it.

{{/}}## Relation to the other lanes

- **`rdm-land`** owns landing reviewed work to `main`; this skill never touches `main` (guardrail 2
  above). Run it after a run reaches `reviewed` if you want the work on `main`.
- This skill is the **active driver**: every dispatched phase actively runs review (the orchestrator's
  code review is the canonical pipeline, invoked through the `rdm-wf-review-refute-fix` Workflow) and
  triages every comment on the persisted review before advancing, so nothing is left parked in
  `needs-review` and nothing is left unresolved.
- No `Done:` line is ever written here (guardrail 3 above); `rdm-land` marks the item `done` itself, at
  land time, with the landed tip's commit.
{{claude}}
See [`docs/autonomous-loop.md`](docs/autonomous-loop.md), [`docs/workflow-schemas.md`](docs/workflow-schemas.md), and [`docs/workflow-vs-prose-boundary.md`](docs/workflow-vs-prose-boundary.md) for the full contract and the reasoning behind this migration.
{{/}}