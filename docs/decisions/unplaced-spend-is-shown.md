# Spend that belongs nowhere is listed

| | |
|---|---|
| **Decided** | 2026-09-24 |
| **Original** | `git show a03a1ec6b9469e52fccfb698237fb0ce229051db:docs/run-accounting.md` |

## Decision

Some of what a session used cannot be given to a phase: work between phases, an agent that ended in an error, or a source without a time. The report shows these in parts of their own. It does not spread them over the phases, and does not leave them out. [Buckets](../specs/lane/roadmap-costs.md#buckets) lists them.

## Why

- **The parts add up.** What the phases used and what the other parts hold is the total. A reader can see that nothing is missing.
- **A guess would not look like one.** If the rest were spread, each phase would seem dearer than it was, by an amount that nobody can check.
- **It is of interest itself.** A large rest shows that the driver uses a lot, or that a run was cut off.

For the same reason a session that is gone is reported as missing, and does not count as nothing.

## Rejected

**Spreading the rest over the phases** by their size or their duration.

## What would reopen this

None was recorded.
