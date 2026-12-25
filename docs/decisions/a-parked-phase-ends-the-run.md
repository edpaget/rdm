# A parked phase ends the run

| | |
|---|---|
| **Decided** | 2026-09-23 |
| **Original** | `git show a03a1ec6b9469e52fccfb698237fb0ce229051db:docs/autonomous-loop.md` |

## Decision

When a phase has to wait for a person, `rdm-autopilot` parks it and stops. It starts no later phase of the roadmap. [When it stops](../specs/lane/autopilot.md#when-it-stops) lists this with the other causes.

## Why

The phases of a roadmap share one branch. The commits of a parked phase stay on it, so the next phase would be written and reviewed on top of work that is known to be in doubt. If the person then decides on another way, both have to be done again.

## Rejected

**Passing over the parked phase and going on.** This was the rule before, so that a run could gather several questions for one sitting. Then a phase was parked with real defects, and the next one was built on them.

## What would reopen this

Phases on branches of their own, so that one does not stand on another.
