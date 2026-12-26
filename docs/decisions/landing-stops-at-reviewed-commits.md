# Landing stops at the reviewed commits

| | |
|---|---|
| **Decided** | 2026-12-26 |

## Decision

A branch of a roadmap lands only as far as the approving change reviews of its `reviewed` and `done` phases cover its commits. Any other commit up to there stops the landing, whatever phase it came from. What follows stays on the branch. [The landing check](../specs/review/land-check.md) gives the rule.

## Why

The phases of a roadmap share a branch. While one phase is `reviewed`, the next may be in work, or an earlier one parked half done.

- **What was approved is recorded.** A change review keeps the commits it was made of, so rdm can tell reviewed work from other work without asking anyone.
- **Work goes on during a landing.** The phase in work keeps its branch, its worktree and its uncommitted changes.

The price is that a phase without such a review does not land with the skill, also when somebody did read its commits.

## Rejected

- **Landing the tip of the branch.** It brings unreviewed commits to the main branch along with the reviewed ones.
- **Working out which unfinished phase a commit belongs to**, and stopping only for some statuses. Where a phase began is not always recorded, so the answer would be a guess, and it does not matter: a commit that nobody approved does not land, whosever it is.

## What would reopen this

A branch for each phase, which would hold no other work.
