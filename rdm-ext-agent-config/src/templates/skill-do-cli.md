---
name: rdm-do
description: Implement an rdm roadmap phase or work on an rdm task — plan, execute, then finalize through the canonical code review
{{claude}}allowed-tools:
  - Read
  - Bash
  - Glob
  - Grep
  - Skill
  - EnterPlanMode
  - ExitPlanMode
{{/}}---

{{pi}}`$ARGUMENTS` in this skill is the text typed after `/skill:rdm-do`, or the `args` given to `Skill`. It stands below the skill.

{{/}}Implement a roadmap phase or work on a task. This skill is a **shim**: it picks the target, then hands
the whole run to the **`rdm-dispatch-phase`** orchestrator, which is the single per-phase procedure for
both modes — plan → plan review → implement → verify → code review → triage → the gated terminal
write, with the plan and every review persisted in the plan repo as the record of why the run ended
where it did.

The only difference between the two modes is **who submits the approve review on the plan** — a
human or the plan-review workflow — and whether each triage decision pauses for confirmation. The
orchestrator waits for that approval record either way, so the commands and the resulting records are
identical.

## Run modes

`$ARGUMENTS` may include `--auto`:

- **interactive** (default) → the orchestrator is entered with `--interactive`: it prints the
  `rdm review start --on plan/<slug>` … `rdm review submit <id> --verdict approve` commands, waits for
  a human-submitted approve review on the plan, and presents each triage decision for confirmation
  before recording it.{{pi}} To wait, the orchestrator ends its reply. The run goes on when the user answers,
  or when this skill is started again for the same item.{{/}}
- **`--auto`** → the orchestrator is entered without `--interactive`: it invokes the plan-review
  workflow itself and applies its triage decisions without pausing.

{{claude}}For unattended runs (no human present to approve permission prompts), launch with
`--permission-mode auto` (or `bypassPermissions` in a sandbox) so the orchestrator's Bash commands and
Workflow calls don't block on a prompt.
{{/}}{{pi}}pi asks nothing before it runs a command, in either mode. So nothing blocks an unattended run, and
nothing stops a harmful command: the run has the full rights of the account that started it. Only a
container around pi limits them.
{{/}}
## Argument forms

- `<roadmap-slug> [phase-number]` → **phase flow**.
- `--task <slug>` → **task flow**.
- empty → **discovery**: list what is in flight and ask the user which to work on.
  ```bash
  rdm search "" --status in-progress --type phase {proj_flag}
  rdm task list {proj_flag}
  ```

`--plan-only`, `--max-plan-revise N`, `--models <preset>`, `--rdm-bin <path>`
and `--project <name>` are passed straight through — the orchestrator resolves the last two into its
own `rdmBin` and `<proj-flag>` placeholders.

`--models <preset>` — optional. The name of a model preset for this run. When given, every
`rdm model resolve` this skill runs carries `--preset <preset>`; when absent, no flag is added and
`RDM_MODEL_PRESET` / the `[models] preset` key still select (see `rdm model show{{pi}} --host pi{{/}}` for the selectable
names). The name is passed through verbatim and never interpreted here; an unknown name fails at the
first resolve with rdm's own error. Forwarded unchanged to `rdm-dispatch-phase`.

## What to do

{{pi}}**When this skill was loaded again after a compaction,** choose no target again. If rdm's extension names
`rdm-dispatch-phase` for the item that you are working on, load that skill with the arguments named there, and go on
with item 4 when it ends. Do not load a dispatch whose work has ended again: if it was the one of this start, go on
with item 4. One for another item, or of an earlier start, does not count. Without one, begin at item 1.

{{/}}1. **Parse `$ARGUMENTS`** and pick the flow (phase, task, or discovery — see above). In discovery, ask
   the user which item to work on before going any further.
2. **Show the target** so the user can see what is about to run:
   - phase: if no phase was given, `rdm phase list --roadmap <slug> {proj_flag}` and take the first
     `not-started` or `in-progress` phase; then `rdm phase show <phase> --roadmap <slug> {proj_flag}`.
   - task: `rdm task show <slug> {proj_flag}`.
3. **Enter the orchestrator in this same session** — with the `Skill` tool, never with `Agent`:

   ```
   Skill({ skill: 'rdm-dispatch-phase',
           args: '<roadmap-slug> <phase>' + (auto ? '' : ' --interactive') + passThrough })
   ```

   (task form: `args: '--task <slug>'` plus the same `--interactive` suffix and `passThrough`.)
   `passThrough` is every pass-through flag from "Argument forms" that `$ARGUMENTS` set — including
   `--models <preset>` — appended unchanged, and nothing for one that was not given. It MUST be `Skill`: an
   `Agent`-spawned subagent has no `Workflow` tool at all, so the orchestrator's two review-engine
   calls could not be made there.{{pi}} `Skill` returns the orchestrator in parts: call it again for each
   further part, as every part says, and act only when you have read them all.{{/}} The orchestrator owns everything from that point: the worktree,
   the in-progress stamp, the plan, the plan review and its approval wait, the implementer,
   verification, the persisted `change/<sha>` review, per-comment triage with reasoned replies, and
   the gated `--status reviewed` write.

   The orchestrator runs its code review by invoking the **`rdm-wf-review-refute-fix` Workflow**
   {{claude}}(`.claude/workflows/rdm-wf-review-refute-fix.js`, provisioned automatically by `rdm agent-config claude --skills`){{/}}{{pi}}with the `Workflow` tool of rdm's pi extension, which is installed with this skill{{/}}
   — the same canonical find → refute → filter pipeline `rdm-review` runs — so every finalize is
   actively reviewed in either mode.
4. **Return the orchestrator's OUTCOME verbatim** as your final message, including its `planId` and
   `reviewIds`. Do not paraphrase it, re-derive a status from it, or add a `Done:` line: the
   orchestrator already performed the gated status write; `writesCompletion: true` means `rdm-land`
   will mark the item `done` directly at land time.{{pi}} A reply in which the orchestrator only waits for the
   user is not its end, and has no OUTCOME. An outcome `stopped` means that the tools failed, not the
   work: say so, and that the same command goes on later.{{/}}

**No completion trailer is written in this flow.** The reviewed work is left on the
`roadmap/<slug>` branch for `rdm-land`, which marks the item `done` directly, with the landed
tip's commit, after fast-forwarding onto `main`.

**Single-item scope.** This entry point runs one item and returns its OUTCOME — it does not loop over a
roadmap. Use `rdm-autopilot` for that, or re-run this skill by hand to take another pass on a
`rework`/`escalated` outcome.

## Side-work

If a plan-review finding cannot be resolved by revising the plan — a genuine ambiguity, or an
architectural decision with no clear default — the orchestrator escalates it rather than dropping
it. If you are the one recording it, file it via the Side-work convention below with `--tags plan-review`:
`rdm task create <slug> --title "..." --tags plan-review`.

If you discover bugs or unrelated improvements while working, do not fix them inline — create a tagged
task instead so the work is findable later:

```bash
rdm task create <slug> --title "Description" --body "Details." --tags <tag1>,<tag2> --no-edit {proj_flag}
rdm commit -m "chore(plan): file side-work task <slug>"  # land the batch
```

Use lowercase kebab-case tags and prefer ones already present in the project (check with
`rdm search "" --tag <candidate> {proj_flag}`). When you are inside a roadmap's worktree and the task
body cites a file or behavior that only exists on that unlanded branch, tag it `depends-unlanded` and
say so in the body.
