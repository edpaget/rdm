# In pi a parked phase stops the next run too

| | |
|---|---|
| **Decided** | 2026-12-25 |
| **Original** | `git show f251f00afeada82f3da1683c37c92674840345f0:docs/autonomous-loop.md` |

## Decision

In pi, `rdm-autopilot` starts no phase while `rdm next` names a parked one before it, also when an earlier run parked it. In Claude Code the next run goes on with the phases behind it. [The next phase](../specs/lane/autopilot.md#the-next-phase) says what rdm names.

rdm itself only names the parked phases. What follows from that is left to the caller.

## Why

A later phase would be built on work that is known to be unfinished. That is why [a parked phase ends the run](a-parked-phase-ends-the-run.md), and it is as true for the next run.

## Rejected

**Passing over the parked phase in the next run,** as Claude Code does.

## What would reopen this

None was recorded.
