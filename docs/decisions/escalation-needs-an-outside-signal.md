# A step escalates on failed rounds alone

| | |
|---|---|
| **Decided** | 2026-12-09 |
| **Original** | `git show a03a1ec6b9469e52fccfb698237fb0ce229051db:docs/model-profiles.md` |

## Decision

A step that is repeated gets a stronger profile when a round was sent back: by a finding that holds the work back, or by checks that failed. What an agent says about its own work or its own ability does not count. [The count](../specs/lane/escalating-steps.md#the-count) says how it is passed on.

## Why

- **The signal comes from someone else:** a reviewer whose claim was checked, or a command that failed. An agent's opinion of itself is what those checks are there to replace.
- **The profile can be worked out again.** It follows from a number, so that the record of a run shows why a round ran on the model it did.

A round without such a signal, such as one for small remarks, keeps the profile of the one before.

## Rejected

**Letting the agent ask for a stronger model.**

## What would reopen this

None was recorded.
