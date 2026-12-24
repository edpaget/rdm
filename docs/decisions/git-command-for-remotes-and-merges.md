# Remotes, merges and worktrees run the installed `git`

| | |
|---|---|
| **Decided** | 2026-07-16 |
| **Original** | `git show f2730d6435d294fed3e3b687a0811d55898ee49c:docs/gix-migration-spike.md` |

## Decision

rdm reads and writes git objects through the `gix` library. It runs the installed `git` program to clone, fetch, push, merge, and add or remove a worktree. [The Store Trait](../architecture.md#the-store-trait) says what that asks of a user.

## Why

A survey of `gix` 0.85 asked whether rdm could drop the `git` program. It could not. `gix` had no implementation of:

- push;
- the steps of a merge around the merging of file contents;
- the `MERGE_HEAD` state that lets a person finish or abort a merge with git itself;
- creating and removing worktrees.

Clone, fetch and the three-way merge of one file's contents were ready.

rdm now uses `gix` 0.91. The survey has not been repeated for it.

## Rejected

- **Moving everything to `gix`.** Four of the needed operations did not exist.
- **Moving only clone and fetch.** `git` would still have to be installed for the rest, so nobody gains anything. Contributors would have to remember a finer split than today's, which is local objects on one side and remotes, merges and worktrees on the other.

## What would reopen this

Any one of these:

- The `crate-status.md` file of the gitoxide project marks both push and merge workflow orchestration as done. Worktree support is needed too before worktrees can stop using `git`, but it can come later.
- A maintained crate at version 1.0 or above offers push and merge on top of `gix`.
- Users report the need for an installed `git` as a problem.
