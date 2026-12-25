# The override never covers uncommitted work

| | |
|---|---|
| **Decided** | 2026-09-13 |
| **Original** | `git show f2730d6435d294fed3e3b687a0811d55898ee49c:docs/core-enforced-gates.md` |

## Decision

`--override-gate` passes over a missing plan or review. It does not pass over uncommitted changes in the item's worktree. [The worktree](../specs/review/reviewed-gate.md#the-worktree) says when rdm looks there.

## Why

A missing record is a question of judgment, and a person can answer for it. Uncommitted changes are a fact: what was reviewed is not what is committed, and what is not committed does not land. No reason makes that untrue.

It had happened that a finding was fixed, and the item called `reviewed`, while the fix lay uncommitted in the worktree.

## Rejected

- **An override of everything.**
- **Committing what is there.** One commit with everything in it would also take in changes that belong to someone else, and would not say which finding it answers.

## What would reopen this

None was recorded.
