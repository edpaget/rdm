# Triage reads the reviews of its own item

| | |
|---|---|
| **Decided** | 2026-09-20 |
| **Original** | `git show a03a1ec6b9469e52fccfb698237fb0ce229051db:docs/autonomous-loop.md` |

## Decision

A dispatch works through the reviews of the item it drives: those of the item's document, of its plans, and of the commits that implement them. It does not use `rdm review requests`, which lists the pending reviews of the whole project. [Which comments](../specs/lane/triage.md#which-comments) says how the set is found.

## Why

With the project's list, a run would meet the comments of other items:

- it would have them fixed in the worktree of its own item, and record a commit of the wrong branch as the fix;
- two runs at the same time would work on the same comments;
- an open review of another item would keep this one from being finished.

## Rejected

**The project's list.** It is meant for a person, or for an agent that works off reviews and drives no item.

## What would reopen this

None was recorded.
