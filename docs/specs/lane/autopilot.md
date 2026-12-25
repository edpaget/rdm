# Autopilot

The skill `rdm-autopilot` drives one roadmap without asking a person, in Claude Code and in [pi](pi.md): it takes phase after phase from its plan to `reviewed`. The first phase that needs a person stops it. It is text that the agent of the session follows, and this page says what that text has it do. [On pi](#on-pi) says what is different there.

```mermaid
flowchart TD
  a["Rate the phases that have no difficulty"] --> n["Ask rdm for the next phase"]
  n -->|"a phase"| d["Dispatch it"]
  d -->|"reviewed"| w["Write the status and read it back"]
  w --> n
  d -->|"on pi, the tools failed"| s
  d -->|"anything else"| p["Park the phase as blocked"]
  p --> s["Close the run and print the summary"]
  n -->|"no phase, the limit is reached, or a parked phase"| s
```

## The loop

`/rdm-autopilot <roadmap>` starts it, or `/skill:rdm-autopilot <roadmap>` on pi. The roadmap has to be named, and the run [works on no other](../../decisions/a-run-drives-one-roadmap.md).

1. It records the run, so that [its cost](roadmap-costs.md) can be worked out later.
2. It has the phases without a rating [rated](batch-engines.md#estimating-a-roadmap). If that fails, it warns and goes on. The phase is then worked on with the default tier.
3. It asks rdm for [the next phase](#the-next-phase) and [dispatches](dispatch.md) it, until something [stops it](#when-it-stops).

A phase is dispatched with the `Skill` tool in the same session, and [not handed to an agent](../../decisions/the-driver-runs-in-the-main-session.md).

The work stays on the branch of the roadmap. Autopilot does not touch the default branch, and has no flag for it: [landing](../review/landing.md) is a step of its own.

## The next phase

`rdm next --roadmap <roadmap>` gives the first phase, by number, that is `not-started` or `in-progress`. A parked phase before it, which is one with the status `blocked`, stops the roadmap: `rdm next` then names it and gives no phase, [so that nothing is built on it](../../decisions/a-parked-phase-stops-every-run.md). Phases with another status are passed over.

```console
$ rdm phase update design --roadmap auth --status blocked --reason "[plan] Which crate owns the parser?" --no-edit
Updated 'design' → blocked
$ rdm next --roadmap auth
Stopped at a parked phase.

Parked: 1 design
Blocked reason: [plan] Which crate owns the parser?
$ rdm next --roadmap auth --format json
{
  "parked": [
    {
      "blocked_reason": "[plan] Which crate owns the parser?",
      "number": 1,
      "stem": "design"
    }
  ],
  "result": "stopped-at-parked-phase"
}
```

| `result` | Meaning | Other keys |
|---|---|---|
| `phase` | This phase is next | `roadmap`, `number`, `stem` and `status`. `difficulty` and `model`, its tier, if the phase has them |
| `stopped-at-parked-phase` | A parked phase stands before the next one, or is all that is left | `parked`, with the parked phases before the next one, or with all of them if there is no next one |
| `nothing` | No phase is `not-started`, `in-progress` or parked | |
| `blocked-on-dependencies` | A roadmap that this one depends on is not finished | `unmet`, with the slugs of those roadmaps |

Each is an answer, with exit status 0. An entry of `parked` has `number` and `stem`, and `blocked_reason` only if a reason was recorded. When a phase is parked and a dependency is not finished either, the parked phase is the answer.

The roadmap goes on when each phase in `parked` is set to one of these:

- `in-progress`: the phase itself is next. It keeps its reason and is not parked.
- `wont-fix`: the phase is closed, and the one behind it is next.

A phase can still be [dispatched](dispatch.md) by its name, because then a person chose it.

## Flags

| Flag | Meaning |
|---|---|
| `--max-phases <n>` | Dispatch at most this many phases |
| `--plan-only` | For the first open phase, write the plan and have it reviewed, and stop there. The phase keeps its status, unless it is parked |
| `--max-plan-revise <n>` | [How often a plan may be revised](escalation.md#bounds) |
| `--models <preset>` | [The models](model-settings.md#choosing-a-preset) for the whole run |
| `--rdm-bin <path>`, `--project <project>` | [The binary and the project](engines.md#the-binary-and-the-project) |

The run goes on for hours, and a request for a permission would hold it up. So Claude Code is started in a mode that does not ask, such as `--permission-mode auto`. pi [never asks](pi.md#what-pi-does-not-get).

## What follows from a phase's outcome

| Outcome of the dispatch | What autopilot does |
|---|---|
| `reviewed` | It writes that status again and reads it back, at most twice. Then it goes on. If the status is still another, it parks the phase |
| `reviewed`, with `--plan-only` | It notes the phase and asks for the next one. As the phase kept its status, it is the same one, and the run stops |
| `escalated` | It parks the phase as [`blocked`](escalation.md#the-reason) with the reason of the dispatch, and stops |
| `stopped`, on pi alone | It writes no status, and stops |
| Anything else | It parks the phase, and stops |

A phase is dispatched once. What has to be reworked is reworked inside the dispatch.

A parked phase [ends the run](../../decisions/a-parked-phase-ends-the-run.md).

## After an interruption

What was done is in the plan repo and in git. Starting `rdm-autopilot` or `rdm-dispatch-phase` again picks up there: the dispatch looks first [which plans and reviews the phase has](dispatch.md#the-sequence), and goes on with what is missing.

A workflow script that ended early can be started again with its old run named in `resumeFromRunId`. That is a feature of Claude Code's `Workflow` tool, with its limits:

- The old run has to be stopped, and belong to the same session.
- Agents that had finished are not started again, up to the first one whose task is another or that had not finished. From there on, all are.
- What a finished agent returned is taken as it is, even if it was empty.

On pi a script that ended early starts anew.

## On pi

- **When the tools fail, no phase is parked.** The dispatch ends as [`stopped`](dispatch.md#when-the-tools-fail), and the run stops with `tool-failure`. The phase keeps its status, and the same command goes on later.
- **pi summarizes a long session,** and the text of the skill is lost from it then. rdm's extension [names the skills to load again](pi.md#after-a-compaction), with their arguments. The driver reads from [the record of the run](../plan-data/run-file.md) how many phases were dispatched and how each ended. So `--max-phases` still holds, and no second run is opened.

## The summary

The run ends with this text, here for a run that did two phases and parked the third:

```markdown
autopilot summary for roadmap/auth
stop reason: escalated (docs)
phases completed (2): design, build
escalations awaiting review (1):
  - docs [code]: nobody could check whether the guide opens
review the queue: rdm review blocked --project demo
reviewed work is left on the roadmap/auth branch; main is never touched.
```

The plan and the reviews of each phase are named when it is done, and not in the summary. Neither are the tasks that a dispatch filed. `rdm task list` has them.

## When it stops

| Stop reason | Cause |
|---|---|
| `nothing` | `rdm next` has no phase left, and none is parked |
| `blocked-on-dependencies` | A roadmap that this one depends on is not finished. For that, each of its phases has to be `done` or `wont-fix`: `reviewed` is not enough, since that work has not landed |
| `budget` | 50 phases were dispatched, or as many as `--max-phases` says |
| `plan-only-exhausted` | With `--plan-only`, `rdm next` gave the same phase again |
| `escalated (<phase>)` | A phase was parked, by this run or an earlier one. For an earlier one, no phase behind it is dispatched, also with `--plan-only`, and the summary lists each phase in `parked` with its reason |
| `tool-failure (<phase>)` | On pi alone: the tools failed, and not the work |

With `tool-failure`, and with any other reason, such as `unparseable` for an answer of `rdm next` that makes no sense, the line reads `*** ABNORMAL TERMINATION (stop reason: <reason>)`. The roadmap was not worked through then. After `tool-failure` another line says what failed. An answer that makes no sense is listed as an escalation of the stage `fetch`. It belongs to no phase, so `rdm review blocked` does not have it.

Without a roadmap in its arguments, the skill says so and does nothing.
