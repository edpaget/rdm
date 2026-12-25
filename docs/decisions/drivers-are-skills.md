# What drives a roadmap or an item is a skill

| | |
|---|---|
| **Decided** | 2026-07-31 for a roadmap, 2026-09-20 for one item |
| **Original** | `git show a03a1ec6b9469e52fccfb698237fb0ce229051db:docs/workflow-vs-prose-boundary.md` |

## Decision

The loop over the phases of a roadmap, and the steps of one phase or task, are written as skills: text that the agent of the main session follows. Neither is a workflow script. [`LANE-3`](../standards/workflows.md#lane-3--headless-fan-out-is-a-workflow-the-rest-is-a-skill) has the rule for new ones. [Autopilot](../specs/lane/autopilot.md) and [dispatching a phase](../specs/lane/dispatch.md) say what the two do.

## Why

- **They are mostly policy:** when to stop, when to try again, what to tell the user. That changes often. In a script each change took a run of a generator and new tests.
- **They run little at once.** A script is good at starting many agents side by side. A roadmap has a handful of phases, done one after the other, so starting a script again where it stopped is worth little too.
- **An item's reviews belong in the plan repo.** The script for one item returned its verdict and kept no record of the review.

No claim about cost or speed was part of the decision, and nothing was measured.

**What was given up.** The scripts had tests with pretended agents. The text of a skill has none. It is improved from what goes wrong in use.

## Rejected

- **Workflow scripts for both.** They existed, and were removed.
- **A program outside the coding agent that starts it for each step.** It was put off, not ruled out. Such calls are billed as use of the API and are not part of a Claude subscription.

## What would reopen this

A way to run such a program within a subscription, or an account for which that does not matter.
