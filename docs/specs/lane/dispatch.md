# Dispatching a phase

The skill `rdm-dispatch-phase` takes one phase or task from its plan to `reviewed`. It has the plan written, reviewed and carried out, has the change verified and reviewed, and deals with each comment. It is text that the agent of the session follows, here called the driver, and this page says what that text has it do.

## The sequence

```mermaid
sequenceDiagram
  participant d as Driver
  participant p as Planner
  participant r as Plan review
  participant i as Implementer
  participant v as rdm verify
  participant c as Code review
  d->>p: Item, Intent, checkout
  p->>d: Plan, stored in the plan repo
  loop until the plan is approved
    d->>r: Plan
    r->>d: Outcome and comments
    d->>p: Comments that ask for a change
  end
  d->>i: Plan, item, open comments
  i->>d: Commits
  loop until the review approves
    d->>v: Checkout
    v->>d: Passed or failed
    d->>c: Commits, earlier reviews
    c->>d: Outcome and comments
    Note over d: Triage: a reply to every comment
    d->>i: What has to be fixed
    i->>d: Commits
  end
  Note over d: Status reviewed
```

It is called with `<roadmap> <phase>` or `--task <task>`. The skill `rdm-do` calls it for a person, and [autopilot](autopilot.md) for each phase of a roadmap.

Before the first step the driver reads which plans and reviews of the item there are. If a run was interrupted, it goes on from there: with an approved plan it writes no second one, and first works through the reviews that still ask for changes. On pi it [takes up more](#when-the-tools-fail) of what a stopped run left. There it also goes on [after a compaction](pi.md#after-a-compaction), in the same run record unless that had ended to wait for a person.

Then it does this:

1. It makes the [worktree](../review/worktrees.md) if there is none, sets the item to `in-progress`, and notes the path, branch and commit. If one of them is another later, other than by the item's own commits, the item is parked.
2. It has the plan written and [reviewed](plan-review-engine.md), and waits until its status is `approved`.
3. It records [the commit where the work begins](../review/review-source.md#where-the-work-began), once for each item.
4. It has the plan carried out and [verifies](#verification) the result.
5. It has the commits [reviewed](code-review-engine.md), and [deals with the comments](triage.md). After more commits it verifies again and has [what is needed](re-reviews.md#which-review-is-needed) reviewed again.
6. It closes the comments that the approved plan review had left open, and sets the item to [`reviewed`](../review/reviewed-gate.md). If rdm refuses that, the item is parked: the skill does not use `--override-gate`.

Who approves a plan does not matter. The driver reads the status of the plan alone, and that changes with a person's review as with an agent's.

### Flags

| Flag | Meaning |
|---|---|
| `--interactive` | [Wait for a person](#with-a-person). `rdm-do` sets it unless it gets `--auto` |
| `--plan-only` | Stop when the plan is approved |
| `--max-plan-revise <n>` | [How often a plan may be revised](escalation.md#bounds) |
| `--models <preset>` | [The models](model-settings.md#choosing-a-preset) for this dispatch |
| `--run <run>` | The run to record it in, given by autopilot. Without it a run of its own is recorded |
| `--rdm-bin <path>`, `--project <project>` | [The binary and the project](engines.md#the-binary-and-the-project) |

### With a person

With `--interactive` the review of the plan by agents is left out. The driver prints the commands with which a person reviews it, and waits. It also asks before it records what it decided about a comment.

On [pi](pi.md), waiting ends the reply, and the run record with it. When the person has answered, the driver goes on in a new one.

## Who does what

| Who | Work |
|---|---|
| Planner, an agent | Writes the plan, or a new one in place of it |
| Plan reviser, an agent | Changes the plan as a review asks, with the skill `rdm-revise` |
| Implementer, an agent | Carries the plan out, and commits |
| Rework implementer, an agent | Fixes what the verification or the review found |
| The driver itself | Starts both reviews, verifies, decides on comments, writes every status |

Each of the four agents runs on [the profile](model-profiles.md#steps) of its step. The driver does none of their work: a planner that reviews its own plan checks nothing. And it [leaves none of its own to an agent](../../decisions/the-driver-runs-in-the-main-session.md).

## What each agent is told

| Agent | Gets |
|---|---|
| Planner | The text of the item, the Intent of its roadmap, the checkout. For a new plan, the findings too |
| Plan reviser | The reviews to work through |
| Implementer | The approved plan, the text of the item, the checkout, and the comments that the approving review left open. It says of each what it did about it |
| Rework implementer | The comment, the file and the finding, or the command that failed and the end of its output |

Each also gets the command that prints [the project's rules](../review/guidance-selection.md) for its stage, and runs it itself. The rules are those of the commit where the item's work began, by which it is reviewed too.

## Verification

The driver runs `rdm verify run --item <item>`, which runs [the command of the project](../review/verify-gate.md) in the worktree. Only what passes is reviewed.

| Result | What follows |
|---|---|
| It passes | The review |
| It fails | The rework implementer gets the output, and the command runs again. If the same checks fail as [once before in this run](escalation.md#bounds), the item is parked |
| No command is set, exit 2 | The command under `## Verification command` in the plan is run instead. The planner takes it from `.github/workflows/`, else from `docs/principles.md`, else from `CLAUDE.md` or `AGENTS.md`. If the plan has none, the item is parked |
| rdm has no worktree to run it in: exit 3, with `resolved: true` and `exit: null` | The item is parked |

A command found by the planner [is not written to the settings](../../decisions/guessed-verify-commands-are-not-configured.md).

## What it returns

| Key | Meaning |
|---|---|
| `roadmap` and `phase`, or `task` | The item |
| `outcome` | `reviewed` or `escalated`, and on pi also [`stopped`](#when-the-tools-fail). Rework is done inside, and never returned |
| `status` | The status that goes with it |
| `writesCompletion` | `true` for `reviewed`. It says that the item becomes `done` when it lands |
| `summary` | One line |
| `reason` | Why the item was parked, or for `stopped` what failed |
| `findings` | What was found and is left, or what stands in the way |
| `planId`, `reviewIds` | The plan and the reviews |

With `--plan-only`, `outcome` is `reviewed` when the plan was approved, and `writesCompletion` is `false`. No status is written then. An item whose plan needs a person is parked all the same.

## When the tools fail

On pi, [a tool failure](pi-agents.md#when-a-call-fails), such as a usage limit or a lost connection, [parks nothing](../../decisions/a-tool-failure-parks-nothing.md). The driver makes the call once more if the cause may have passed. It does not after a usage limit, a missing login, a time limit, a model or effort that pi does not have, or a cancellation. If the call cannot be repeated, or fails so again, the dispatch ends with the outcome `stopped`: no review is stored for it, and the item keeps its status.

The same command goes on later. Besides the approved plan and the open reviews, it takes up

- **a plan that is not approved yet,** at its review or its revision;
- **files that a stopped implementer left uncommitted.** Another implementer gets them, keeps what serves the plan and finishes the rest;
- **commits that were never verified.** They are verified before they are reviewed.

A draft review, left by a save that was cut off, holds nothing back. The driver leaves it there and names it, because a person may have written it.

The agent that leads the dispatch can itself [give up on a call](pi-agents.md#when-the-agent-behind-pi-gives-up) that pi still runs. The driver then makes the same call once more, and gets its result. If the agent gives up again, the dispatch ends as `stopped`.

An agent that worked to its end and gave nothing usable is no tool failure. It is started once more, and then the item is parked.

## When it parks

To park an item is to set it to `blocked` with [a reason](escalation.md#the-reason), and to end with the outcome `escalated`. Its commits stay on the branch. [Escalation](escalation.md#what-escalates) lists the causes.
