# Escalation protocol

This is the **single shared definition** of when an autonomous run interrupts a
human and how it records what it could not decide. It is referenced by the
`rdm-dispatch-phase` skill (the plan gate and the code-review stage) and by the
autonomous roadmap loop ([`rdm-autopilot`](./autonomous-loop.md)), so every
consumer applies one rule.

Autonomy is only useful if the human is interrupted for the *right* things.
`rdm-review` already absorbs routine code findings, so those must never reach
the user. What is left — genuine decisions and hard blockers — is what escalates.

**Isolation note.** Every escalation stage (`plan`, `code` and `replan`) is raised and
recorded *inside* the per-phase `Agent` subagent that `rdm-autopilot` dispatches
for each phase — not in the loop's own context. The subagent parks the phase
`blocked` with a stage-tagged reason and returns only its structured outcome, so
the loop never needs to hold the plan or review detail to apply this protocol: it
reads parked escalations back through `rdm phase show` / `rdm review blocked`.

## Taxonomy: routine vs escalation

**Routine findings — never escalate.** Anything `rdm-review` can resolve on its
own: a bug, a missing test, a doc gap, a style fix. These are fixed inline
(small) or filed as a task (large) by the review skill and never surface to the
user.

**Escalations — surface or park.** None of which a dispatched run
can decide for itself:

| Kind | Example |
|------|---------|
| **Ambiguous / untestable AC** | An acceptance criterion that can be read two ways, or that names no observable outcome. |
| **Architectural / design decision with no clear default** | Two defensible designs with materially different consequences and nothing in the phase that picks one. |
| **Contradicted Intent** | A plan review confirmed that the plan pursues a recorded non-goal, or excludes something the roadmap's Intent asks for. |
| **Disputed architecture rule** | A plan breaks the same architecture rule in two review rounds, or its planner closed the finding `wont-fix` with a reason. |
| **Unchecked claim** | Nobody could check a review finding that would have held the work back. |
| **A fix that changed nothing** | A finding of an earlier code review was meant to be fixed and fails as before, or verification fails with a set of checks this run has already seen (see *Bounds*). |
| **Serious findings in late rounds** | After four fix rounds a code review still confirms a serious finding: a failed criterion, lost or corrupted data, a security hole, a regression or a broken architecture rule (see *Bounds*). A person chooses between a new plan and another round. |
| **A plan that needs a person** | A finding shows that the approved plan itself is wrong, and the new plan would contradict the Intent, would change an acceptance criterion, or was reviewed and has the same defect. |
| **Exhausted budget** | The plan-revise budget ran out without converging (see *Bounds*). |
| **Hard blocker** | A missing dependency, an external credential, or a requirement that conflicts with another phase — work cannot proceed at all. |

Every escalation is tagged with the **stage** that raised it:

- **`plan`** — raised by the plan gate, before any code is written.
- **`code`** — raised during or after `rdm-review`, once code exists.
- **`replan`** — raised while a code finding was being turned into a new plan.

## Bounds

Two different things end a run: a round that makes no progress, and a count.

### Code rework is bounded by progress, and by consequence

**By progress.** A further round needs something new:

- **After a code review.** The next review checks every finding that held the work back again. One that
  fails as a record of it says escalates (stage `code`), because the last fix changed nothing. One that
  fails in another way, or a new confirmed finding, is another round.
- **After verification.** A failing command goes back to an implementer. A set of failing checks that this
  run has already seen escalates (stage `code`).
- **After a new plan.** When no implementation of the approved plan could avoid a finding, the plan is
  replaced and implemented on the same branch. A finding of that kind that comes back unchanged, or that
  the review of the new plan confirms, escalates (stage `replan`).

An implementer that commits nothing leaves HEAD where it was. The full review that follows finds the same
failures unchanged, and escalates.

**By consequence.** Every fix can bring one more small defect, so progress alone does not end the rounds.
The engine therefore counts the item's **fix rounds** from its recorded change reviews: each move of HEAD
after a code review of the item, whatever that review said. Two reviews of one head are one round, and a
new plan does not start the count again.

| Fix rounds before the review | A small confirmed finding | A serious one |
|---|---|---|
| 0 or 1 | another round | another round |
| 2 or 3 | let through: recorded, and filed as a task | another round |
| 4 or more | let through | a person decides (stage `code`) |

A finding is serious when the refuter that confirmed it names what makes it so: it fails an acceptance
criterion, loses or corrupts data, opens a security hole, or breaks something that worked before. A broken
rule of kind `architecture` always is, and so is a finding whose refuter gave no readable answer. It is a
statement of consequence, not of the size of the fix.

The count never ends a run over small findings, and an escalation by it does not say that the work is
wrong. It puts one choice to a person: a new plan, or another round. A dispatch on its own makes at most
four fix rounds, and after such an escalation each further round is a person's decision again.

### Plan-revise budget = 2, per dispatch

The plan gate allows at most **two** `revise` rounds. The attempt sequence is:

```
original plan → review → revise 1 → review → revise 2 → review → escalate
```

A budget of N means N revisions **after** the original attempt, i.e. N + 1 plan
attempts in total. The loop breaks early the moment a review comes back with no
`confirmed` finding, and when a review escalates. If the plan still does not satisfy the AC after the last
revision, escalate (stage `plan`) rather than revising again. A plan that replaces another starts at 0.

**0 is legal and meaningful**: no revision at all, terminate on the first plan review that requests changes.
It is never confused with "unset". `--max-plan-revise N` sets the budget for one run, on
`rdm-dispatch-phase` and on `rdm-autopilot`, which passes it on.

### Autopilot's step budget = 50, per run

`DEFAULT_GLOBAL_BUDGET = 50`, stated in `.claude/skills/rdm-autopilot/SKILL.md`: the maximum number of phase
dispatches of one autopilot run. It and `--max-phases` stop a run and say nothing about the work. Autopilot
dispatches a phase once: rework happens inside the dispatch, which ends `reviewed` or `escalated`.

## Decision rule: auto-handle vs park vs raise

For each finding or blocker, apply the first matching rule:

1. **Auto-handle** — it is a routine finding. Let `rdm-review` fix it inline or
   file it as a task. Do not interrupt the user. (This is the common case.)
2. **Park as `blocked`** — it is an escalation, but the run is unattended (no
   human is waiting). Record it (below) so the user can answer it later. This is
   the mechanism, and it is the same at both levels: `rdm-dispatch-phase` always
   parks the item it is driving this way and returns — that is unchanged. What
   changed is what happens *above* it: `rdm-autopilot`'s roadmap loop used to
   treat a park as "move on, other phases can still make progress" and dispatch
   the next phase anyway; it now stops the whole run the moment any phase is
   parked, rather than continuing past it (see
   [`docs/autonomous-loop.md`](./autonomous-loop.md) § "Budgets and stop
   conditions" for why — on the shared per-roadmap worktree model, a later
   phase would otherwise be implemented and reviewed on top of code already
   known to be defective).
3. **Raise to the user now** — it is an escalation **and** a human is interactively
   present **and** it blocks all further progress. Stop and ask.

On autopilot the default is still **park**, not an interactive mid-run
question — a park never stops to ask the user anything while the run is
in flight. But a park now also **ends the run** (stop reason `escalated`)
instead of letting the loop continue on to the next phase; see
[`docs/autonomous-loop.md`](./autonomous-loop.md) § "Budgets and stop
conditions". Raising mid-run is reserved for the interactive case where
stopping is cheap and progress is otherwise blocked.

## Recording and resuming an escalation

A parked escalation is a phase in the `blocked` status with a recorded reason:

```bash
rdm phase update <phase> --status blocked \
  --reason "[plan] AC 2 is ambiguous: which crate owns parsing — core or cli?" \
  --no-edit --roadmap <slug> --project <project>
```

Prefix the reason with the stage tag (`[plan]`, `[code]` or `[replan]`) so the queue shows
where it was raised. The reason is stored in the phase's frontmatter
(`blocked_reason`), is visible in `rdm phase show` (human and `--format json`),
and is **preserved across a later resume** — moving the phase back to
`in-progress` does not erase why it stalled. Clear it explicitly with
`--clear-reason` once the decision has been applied.

## Listing the queue (batch review)

One command surfaces every parked escalation so the user can answer them
together instead of being interrupted mid-run:

```bash
rdm review blocked --project <project>            # human-readable
rdm review blocked --project <project> --format json
```

Each entry carries the phase identifier (`roadmap/stem`), title, and recorded
reason. JSON emits an array of `{identifier, project, title, reason}`.
