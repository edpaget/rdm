# Reproductions run in a worktree that rdm makes

| | |
|---|---|
| **Decided** | 2026-12-23 |
| **Original** | `git show a03a1ec6b9469e52fccfb698237fb0ce229051db:docs/workflow-schemas.md` |

## Decision

A refuter that runs a reproduction does so in a worktree made with `rdm worktree throwaway`, not in one that the coding agent isolates for it. [The worktree](../specs/lane/reproductions.md#the-worktree) says how it is made, reset and removed.

## Why

Claude Code can give an agent a worktree of its own, with `isolation: 'worktree'`. For this purpose it lacks what is needed:

| Need | `isolation: 'worktree'` | `rdm worktree throwaway` |
|---|---|---|
| The commit under review | It takes no commit | `--head <commit>` |
| Builds that are done once | A new worktree for each agent | One for the whole review |
| Removal | Only when nothing was changed in it | Whatever its state |
| The commands of the lane | Its checks have blocked harmless ones | Ordinary commands |
| Other hosts | Claude Code alone | The same command |

A caller names an id and never a path, and rdm touches only a worktree that it made for that id. So a mistaken call cannot reset or delete someone's work.

## Rejected

- **The isolation of the host,** for the reasons above.
- **An agent that makes and removes the worktree.** Whoever has a shell already can do it: the refuter or the caller.

## What would reopen this

An isolation that takes a commit and keeps its worktree between agents.
