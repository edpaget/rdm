# Escalation

Agents that work without a person must still know when to ask one. This page says what they settle themselves, what they leave to a person, and where that person finds the question.

## What never escalates

A finding that can be fixed does not go to a person: a bug, a missing test, a broken rule, a gap in the documentation. It is fixed, filed as a task or closed with a reason, as [triage](triage.md) says.

On pi, neither does [a failure of the tools](dispatch.md#when-the-tools-fail). The run stops, and the item keeps its status.

## What escalates

| Stage | Cause |
|---|---|
| `plan` | The plan contradicts the Intent of the roadmap |
| | It breaks a rule of the kind `architecture` that the last review found broken too, or whose finding was closed `wont-fix` with a reason |
| | The plan was [revised as often as allowed](#bounds), and still needs changes |
| | The approval of the plan was not recorded |
| | A comment on the plan can only be answered by a person |
| `code` | A fix changed nothing: a finding fails as it did before, or the verification fails with checks that already failed in this run |
| | A serious finding is confirmed after four fix rounds |
| | There is [no command to verify with](dispatch.md#verification), or no worktree to run it in |
| | The checkout is no longer the one the work began in |
| | rdm refuses [the status `reviewed`](../review/reviewed-gate.md), or it cannot be read back |
| `replan` | A finding asks for a new plan that would contradict the Intent or change a criterion, or that has the same problem |
| `plan` or `code` | Nobody could check a claim that would hold the work back |
| | A reviewer did not run or could not read what it was to review, the review failed, or it could not be stored |
| | An [agent definition](agent-definitions.md#when-one-is-missing) is missing. On pi, an agent gave nothing usable twice, or a script could not go on twice |

These are the causes in [a dispatch](dispatch.md). A roadmap, phase or task that is reviewed by itself is escalated as [its outcome](outcomes.md#what-follows) says, for one when it is not `reviewed` in its third round.

An escalation does not say that the work is wrong. After four fix rounds, for example, a person chooses between a new plan and another round.

## Bounds

| What | How often |
|---|---|
| Revising a plan | Twice, so that three versions are reviewed. `--max-plan-revise <n>` sets another number for a run, and 0 allows no revision. A plan that takes the place of another starts anew |
| Fixing what a review found | As long as each round brings something new. After two fix rounds small findings are [let through](outcomes.md#late-reviews), and after four a serious one goes to a person |
| Fixing what the verification found | As long as other checks fail than before |
| Starting an agent again that is only to polish the change | Once in a dispatch |
| Writing a status, by autopilot | Twice |

The fix rounds are counted [from the stored reviews](outcomes.md#late-reviews). So a new run or a new plan does not start the count again. The rounds of the verification are kept in mind by the driver alone, and a new run starts them anew.

## The reason

To escalate, a driver sets the item to `blocked` with a reason that begins with the stage:

```console
$ rdm phase update design --roadmap auth --status blocked --reason "[plan] Which crate owns the parser?" --no-edit
Updated 'design' → blocked
$ rdm phase show design --roadmap auth --no-body
# Phase 1: Design

Stem: design
Status: blocked
Blocked reason: [plan] Which crate owns the parser?

Next: rdm phase show build --project demo --roadmap auth
```

rdm takes any text, and a `blocked` without a reason too. The tags are an agreement between the skills:

| Tag | Raised |
|---|---|
| `[plan]` | While a plan is written, reviewed or approved |
| `[code]` | From the implementation on |
| `[replan]` | When a finding on the code called for a new plan |
| `[fetch]` | In the summary of [autopilot](autopilot.md#when-it-stops) alone |

## Resuming

A person decides, and writes the answer where the next run finds it: in the item, in the plan, or as a reply to the comment that asks. Then the dispatch is started again, or autopilot. Autopilot [stops at a `blocked` phase](autopilot.md#the-next-phase), so the phase is set to `in-progress` first, or to `wont-fix` if it is not to be done:

```console
$ rdm phase update design --roadmap auth --status in-progress --no-edit
Updated 'design' → in-progress
$ rdm phase show design --roadmap auth --no-body
# Phase 1: Design

Stem: design
Status: in-progress
Blocked reason: [plan] Which crate owns the parser?

Next: rdm phase show build --project demo --roadmap auth
```

The reason stays through every change of status, until `--clear-reason` takes it off or another one replaces it.

## The queue

`rdm review blocked` lists the phases that wait for a person:

```console
$ rdm phase update design --roadmap auth --status blocked --no-edit
Updated 'design' → blocked
$ rdm review blocked
Phase        Title   Reason
auth/design  Design  [plan] Which crate owns the parser?
$ rdm review blocked --format json
[
  {
    "identifier": "auth/design",
    "project": "demo",
    "reason": "[plan] Which crate owns the parser?",
    "title": "Design"
  }
]
```

It does not list tasks. `rdm task list --status blocked` does, without the reason, which `rdm task show` prints.
