# An unattended run parks what it cannot decide

| | |
|---|---|
| **Decided** | 2026-06-22 |
| **Original** | `git show a03a1ec6b9469e52fccfb698237fb0ce229051db:docs/escalation-protocol.md` |

## Decision

When a run without a person meets something that only a person can decide, it sets the item to `blocked`, records the reason there, and ends its work on it. It does not ask and wait. [Escalation](../specs/lane/escalation.md) says what counts, and how to go on afterwards.

## Why

- **Nobody is there to answer.** A question in the session would hold up the run until someone happens to look.
- **The reason belongs with the item.** There it outlives the session, and `rdm review blocked` lists the reasons of all phases, so that one sitting can answer several.
- **It stays after the work goes on,** until someone clears it. Why an item had stalled is of use to the next reader.

What a review finds and an agent can fix is never put to a person. Otherwise the few questions that matter are lost among the others.

## Rejected

**Asking in the middle of an unattended run.** Only a dispatch that was started for a person waits for one, [at the plan and the comments](../specs/lane/dispatch.md#with-a-person).

## What would reopen this

None was recorded.
