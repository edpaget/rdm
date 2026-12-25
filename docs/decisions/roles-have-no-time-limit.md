# In pi, planners and implementers have no time limit

| | |
|---|---|
| **Decided** | 2026-12-24 |
| **Original** | `git show a03a1ec6b9469e52fccfb698237fb0ce229051db:docs/pi-support.md` |

## Decision

An agent of a workflow in pi is ended after 8 hours, or after the time that a setting names. A role, such as a planner or an implementer, is not ended by rdm unless its caller asks for that. [Time limits](../specs/lane/pi-agents.md#time-limits) has the details.

## Why

- **Implementing a phase can take hours,** and nobody can say beforehand how many. To end it is to lose the work that was not committed.
- **A role can be watched.** pi shows how long it has been at work and what it wrote last, and the user can cancel it.
- **An agent of a workflow has a shorter job.** One that is still at it after 8 hours hangs, and holds up the review. The limit is there for that case, and is no budget for work.

## Rejected

- **The same limit for both.**
- **No limit at all.** An unattended review could then hang for ever.

## What would reopen this

None was recorded.
