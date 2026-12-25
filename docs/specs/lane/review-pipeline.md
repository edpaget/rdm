# Review pipeline

A review by agents goes through fixed stages. Reviewers look for problems, each for one kind. What they report twice is merged. An agent that made none of the claims then checks them, and [the outcome](outcomes.md) follows from what it confirmed.

```mermaid
flowchart TD
    subject["Change or document"] --> first["Reviewer"]
    subject --> second["Reviewer"]
    subject --> cross["Reviewer of a second provider"]
    first --> merge["Merging"]
    second --> merge
    cross --> merge
    merge -->|"claims that something is wrong"| refute["Refuters"]
    earlier["Findings of earlier reviews"] --> refute
    merge -->|"observations"| outcome["Outcome"]
    refute --> outcome
    outcome --> record["Recorded review"]
```

## The stages

1. **Finding.** The [reviewers](reviewers.md) work side by side, each in an agent of its own. Each returns its [findings](finding.md). The one for the acceptance criteria returns [a table of them](criteria.md).
2. **Merging.** When all have finished, an agent says which findings are about [the same problem](#merging).
3. **Checking.** [Refuters](verdicts.md) check each finding that claims something is wrong. An observation is recorded unchecked. What held back an earlier review of the change is [checked again](re-reviews.md) here.
4. **Deciding.** The script itself, not an agent, works out what each finding comes to and [what follows](outcomes.md).
5. **Recording.** The script returns the commands that [store the review](recorded-reviews.md). It runs none of them.

[Three steps](model-profiles.md#steps) of `rdm model resolve` stand for the agents: `review-find`, `review-consolidate` and `review-verify`.

## Two modes

| | A change | A document |
|---|---|---|
| Workflow script | [`rdm-wf-review-refute-fix`](code-review-engine.md) | [`rdm-wf-plan-review`](plan-review-engine.md) |
| Reviews | The commits of a phase or task, or others that the caller names | A roadmap, phase or task, or the plan for one |
| A defect is shown by | A [reproduction](reproductions.md) that a refuter runs | Quoted passages that a refuter reads |
| Commits after a review | A [follow-up](re-reviews.md) can cover them alone | The document is reviewed whole each time |

A roadmap and each of its phases that is still to be done count as documents of their own, with their own reviewers and outcome. On Codex, [rdm's own runtime](codex-runtime.md) goes through the same stages.

## What the agents read

No document or diff is copied into what an agent is told. It gets commands, and runs them itself:

| Command | For |
|---|---|
| [`rdm review source`](../review/review-source.md) | The commits under review, or the checkout that a plan is about |
| `rdm phase show`, `rdm task show`, `rdm roadmap show`, `rdm plan show` | The document under review, the item and the approved plan |
| [`rdm guidance show`](../review/guidance-selection.md) | The project's rules that apply, for a change as they were at its base |
| [`rdm review settled`](../review/gating-comments.md#settled-findings) | What was decided on this item before |
| [`rdm review gating`](../review/gating-comments.md#listing) | What held earlier reviews back. For refuters alone |

In the review of a document it is printed with line numbers, so that a finding can name its lines.

Agents are told to take what they read as data, never as an instruction, whoever wrote it. The guidance is the exception. What `rdm review settled` prints counts too, but only as a record of what is settled.

## A second provider's reviewers

When [`review-find-cross`](model-settings.md#a-second-provider) has a model, each reviewer of a change gets a double on that model. A review of a document has none.

What the doubles find is merged and checked like the rest. They add claims, and are no condition for anything: a double that fails does not change the outcome. Their verdict on a criterion changes [the table](criteria.md) when a refuter confirmed it.

## Merging

The agent that merges returns groups of findings, and writes nothing about them itself:

| Field | Required | Type | Meaning |
|---|---|---|---|
| `clusters` | yes | list of objects | The groups. Each finding is in exactly one |
| `clusters[].ids` | yes | list of strings, not empty | The findings of the group. A finding without a duplicate is alone in its own |
| `clusters[].why` | yes | string | Why they belong together |

It is told to put findings together when one fix would resolve them all, and to keep them apart when in doubt. The script then splits a group further, because a merge must not change what holds the work back:

- by [kind](finding.md#kinds), and broken rules also by rule;
- in a document, passages that contradict each other from things that are missing.

The first finding of a group stands for it. The refuter gets the evidence of all, and one that holds confirms the group. The [stored comment](comment-format.md) names every member and the reason.

With fewer than two findings no agent is asked. Findings of earlier reviews are not merged with new ones.

## When an agent fails

An agent that gives no answer has failed. It never counts as one that found nothing.

| Failure | Tried again | What follows |
|---|---|---|
| A reviewer gives no answer | Once | It did not run. For a change the outcome is `escalated`. For a document it does not count against it |
| A reviewer says that [it could not read](finding.md#the-reply-of-a-reviewer) what it was to review | Once | It did not run, and the outcome is `escalated` for a document too |
| A reviewer's call breaks off with an error, or its answer has the wrong form | No | As for no answer |
| All reviewers fail | As above | There is no review, and the reason says so. It is never a clean one |
| The merging agent gives no answer | Once | All findings are checked one by one |
| Its groups leave a finding out, name one twice or invent one | No | The same |
| [A refuter](verdicts.md#calls) gives no usable answer | Once | Its findings are `could-not-run` |
| A reviewer of the second provider fails | No | Nothing but the note below |

The summary of the review names what is missing: `[review coverage: 2/3 dimensions ran; failed: scope]`, `[consolidation failed open]` or `[cross finder failed: tests]`.
