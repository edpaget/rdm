# Phases that land together record the same commit

| | |
|---|---|
| **Decided** | 2026-09-23 |
| **Original** | `git show f2730d6435d294fed3e3b687a0811d55898ee49c:docs/landing.md` |

## Decision

When a branch of a roadmap lands, whole or in part, each phase that becomes `done` records the new tip of the main branch as its `commit`, and not a commit of its own. [Which items become `done`](../specs/review/landing.md#which-items-become-done) says which phases these are.

## Why

The phases of a roadmap share a branch, and which commit was the last of one phase cannot always be told:

- The commit that its approval names can be too early, if the phase was finished by a later one.
- Where a phase began is not recorded for each.

The landed tip is less exact, but it is always a commit that exists, that landed, and that contains the phase.

A task has a branch of its own, so for it the tip is also its last commit.

## Rejected

**Recording the last commit of each phase.** It could name a wrong commit, or one that did not land.

## What would reopen this

None was recorded.
