# Autopilot

The skill `rdm-autopilot` drives one roadmap in Claude Code without asking a person: it takes phase after phase from its plan to `reviewed`. The first phase that needs a person stops it. It is text that the agent of the session follows, and this page says what that text has it do.

```mermaid
flowchart TD
  a["Rate the phases that have no difficulty"] --> n["Ask rdm for the next phase"]
  n -->|"a phase"| d["Dispatch it"]
  d -->|"reviewed"| w["Write the status and read it back"]
  w --> n
  d -->|"anything else"| p["Park the phase as blocked"]
  p --> s["Close the run and print the summary"]
  n -->|"no phase, or the limit is reached"| s
```

## The loop

`/rdm-autopilot <roadmap>` starts it. The roadmap has to be named: which one to work on is for a person to decide.

1. It records the run, so that [its cost](roadmap-costs.md) can be worked out later.
2. It has the phases without a rating [rated](batch-engines.md#estimating-a-roadmap). If that fails, it warns and goes on. The phase is then worked on with the default tier.
3. It asks `rdm next` for a phase and [dispatches](dispatch.md) it, until something [stops it](#when-it-stops).

A phase is dispatched with the `Skill` tool in the same session. An agent started with the `Agent` tool of Claude Code has no `Workflow` tool, and could not start the reviews.

`rdm next` gives the first phase, by number, that is `not-started` or `in-progress`. It passes over the others, and with them a phase that an earlier run left `blocked`. Neither rdm nor the summary says that one was passed over.

```console
$ rdm next --roadmap auth --format json
{
  "number": 1,
  "result": "phase",
  "roadmap": "auth",
  "status": "not-started",
  "stem": "design"
}
```

The work stays on the branch of the roadmap. Autopilot does not touch the default branch, and has no flag for it: [landing](../review/landing.md) is a step of its own.

## Flags

| Flag | Meaning |
|---|---|
| `--max-phases <n>` | Dispatch at most this many phases |
| `--plan-only` | For the first open phase, write the plan and have it reviewed, and stop there. The phase keeps its status, unless it is parked |
| `--max-plan-revise <n>` | [How often a plan may be revised](escalation.md#bounds) |
| `--models <preset>` | [The models](model-settings.md#choosing-a-preset) for the whole run |
| `--rdm-bin <path>`, `--project <project>` | [The binary and the project](engines.md#the-binary-and-the-project) |

The run goes on for hours, and a request for a permission would hold it up. So it is started in a mode of Claude Code that does not ask, such as `--permission-mode auto`.

## What follows from a phase's outcome

| Outcome of the dispatch | What autopilot does |
|---|---|
| `reviewed` | It writes that status again and reads it back, at most twice. Then it goes on. If the status is still another, it parks the phase |
| `reviewed`, with `--plan-only` | It notes the phase and asks for the next one. As the phase kept its status, it is the same one, and the run stops |
| `escalated` | It parks the phase as [`blocked`](escalation.md#the-reason) with the reason of the dispatch, and stops |
| Anything else | It parks the phase, and stops |

A phase is dispatched once. What has to be reworked is reworked inside the dispatch.

A parked phase stops the run because the phases of a roadmap share a branch. The next one would be built on work that is known to be in doubt.

## After an interruption

What was done is in the plan repo and in git. Starting `rdm-autopilot` or `rdm-dispatch-phase` again picks up there: the dispatch looks first [which plans and reviews the phase has](dispatch.md#the-sequence), and goes on with what is missing.

A workflow script that ended early can be started again with its old run named in `resumeFromRunId`. That is a feature of Claude Code's `Workflow` tool, with its limits:

- The old run has to be stopped, and belong to the same session.
- Agents that had finished are not started again, up to the first one whose task is another or that had not finished. From there on, all are.
- What a finished agent returned is taken as it is, even if it was empty.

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
| `nothing` | `rdm next` has no phase left |
| `blocked-on-dependencies` | A roadmap that this one depends on is not finished. For that, each of its phases has to be `done` or `wont-fix`: `reviewed` is not enough, since that work has not landed |
| `budget` | 50 phases were dispatched, or as many as `--max-phases` says |
| `plan-only-exhausted` | With `--plan-only`, `rdm next` gave the same phase again |
| `escalated (<phase>)` | A phase was parked |

With any other reason, such as `unparseable` for an answer of `rdm next` that makes no sense, the line reads `*** ABNORMAL TERMINATION (stop reason: <reason>)`. The roadmap was not worked through then. Such an answer is listed as an escalation of the stage `fetch`. It belongs to no phase, so `rdm review blocked` does not have it.

Without a roadmap in its arguments, the skill says so and does nothing.
