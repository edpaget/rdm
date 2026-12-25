# In pi a tool failure parks nothing

| | |
|---|---|
| **Decided** | 2026-12-25 |
| **Original** | `git show f251f00afeada82f3da1683c37c92674840345f0:docs/pi-support.md` |

## Decision

When the tools fail in pi, for example at a usage limit or because the connection was lost, the whole call of `Workflow` or `Agent` fails and says so. The skills then stop. They store no review for it, and the phase or task keeps its status. [When a call fails](../specs/lane/pi-agents.md#when-a-call-fails) says what counts as such a failure, and [When the tools fail](../specs/lane/dispatch.md#when-the-tools-fail) what the skills do.

## Why

- **Nothing is wrong with the work.** To park the item, with a review that asks for changes, gives a person something to undo before the work can go on.
- **The kind of a failure follows from where it arose,** and not from its wording. An error that nobody knew before is then not taken for a problem of the work either.

## Rejected

**Leaving the failed agent to the script.** It carries on without the agent, and the review ends as `escalated`. That reads like a judgment of the work, and the item is parked for it.

## What would reopen this

None was recorded.
