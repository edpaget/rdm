# Worktrees

`rdm worktree` gives a plan item a branch and a checkout of its own in the source repository, so that work on several items can go on side by side. rdm remembers which item a worktree is for, and so finds it again by the item.

Run these commands in the source repository, or in any worktree of it. The plan repo is not touched.

## One worktree per roadmap

| `<item>` | Directory | Branch |
|---|---|---|
| `<roadmap>` | `roadmap-<roadmap>` | `roadmap/<roadmap>` |
| `task/<slug>` | `task-<slug>` | `task/<slug>` |
| `<roadmap>/<phase>` | `phase-<roadmap>-<phase>` | `phase/<roadmap>/<phase>` |

The directory is in `<checkout>__worktrees/`, beside the main checkout. A slash in a name of the last column is a dash in the directory.

The phases of a roadmap build on each other, so they share the worktree of the roadmap, one after the other. That is the one [`rdm verify run`](verify-gate.md) and the [gate for `reviewed`](reviewed-gate.md#the-worktree) take for a phase. A worktree for a single phase can be made, but these do not look there.

## Adding

`rdm worktree add <item>` makes the branch and the worktree, and prints the path. The item has to exist.

- **The new branch starts** at the branch that is checked out where the command runs, or at `HEAD` if there is none. `--base <ref>` names another start.
- **An existing worktree** of the item is not changed. The command prints its path and a warning, and exits with 0.
- **An existing branch** of that name is checked out as it is.

```console
$ cd code
$ rdm worktree add auth
<dir>/code__worktrees/roadmap-auth
$ rdm worktree add auth
warning: (existing worktree — nothing to create)
<dir>/code__worktrees/roadmap-auth
```

With `--format json` it prints `path`, `branch`, `item` and `created`, among others.

## Listing

`rdm worktree list` shows the worktrees that rdm made in this repository. `Dirty` says whether one has uncommitted changes.

`rdm worktree current` says which item the current checkout is for. In a checkout that rdm did not make, it goes by the name of the branch. If that does not tell either, it says so, and exits with 0. With `--format json` it adds the status of the item, or how many phases of the roadmap are done.

```console
$ rdm worktree list
Item            Branch          Dirty  Path
auth            roadmap/auth    no     <dir>/code__worktrees/roadmap-auth
task/fix-login  task/fix-login  no     <dir>/code__worktrees/task-fix-login
$ rdm worktree current
Not in an rdm worktree.
```

## Removing

`rdm worktree remove <item>` removes the worktree. A path works in place of the item. One with uncommitted changes, untracked files included, is refused without `--force`.

The branch stays, with its commits. `--delete-branch` deletes it too if the `HEAD` of the main checkout has all of them. If not, the worktree is removed, the branch is kept, and the command fails. `--force` deletes the branch all the same.

## Pruning

`rdm worktree prune` removes the worktrees of finished items in one pass:

- a task or phase that is `done`, but not one that is `wont-fix`;
- a roadmap that has phases, all of them `done` or `wont-fix`.

The worktree of an item that was archived or deleted stays, and `rdm worktree remove` takes it away.

`--dry-run` shows what would go. Those with uncommitted changes are skipped without `--force`. `--delete-branch` works as above, but a branch that is kept is shown in the table, and is no failure.

```console
$ rdm task update fix-login --status done --no-edit
Updated task 'fix-login' → status: done, priority: medium
$ rdm worktree prune --dry-run
Item            Outcome       Path
task/fix-login  would remove  <dir>/code__worktrees/task-fix-login
1 would be removed, 0 skipped (dirty).
$ rdm worktree prune --delete-branch
Item            Outcome                                                                                       Path
task/fix-login  removed, branch kept (branch 'task/fix-login' not merged into HEAD — pass --force to delete)  <dir>/code__worktrees/task-fix-login
0 removed, 1 branch kept, 0 skipped (dirty), 0 failed.
```

`rdm worktree throwaway` makes a worktree of another kind, which belongs to no item and which `list` does not show, so that an agent can try something out at a given commit. [Workflow schemas](../../workflow-schemas.md#where-a-refuter-may-write-rdm-worktree-throwaway-not-isolation) says how it is used.

## Refusals

| Message | Cause | Exit |
|---|---|---|
| `not inside a git repository: <dir>` | The command runs outside a git repository | 1 |
| `current repository is the plan repo (<dir>) …` | `add` was run in the plan repo | 1 |
| `no rdm worktree found for 'roadmap '<roadmap>' not found …` | `add` with an item that does not exist. For a task or phase the message names that one | 1 |
| `no rdm worktree found for '<item>'` | `remove` with an item that has no worktree | 1 |
| `<path> is not an rdm-managed worktree` | `remove` with the path of a worktree that rdm did not make | 1 |
| `worktree has uncommitted changes: <dir> …` | `remove` without `--force` | 1 |
| `branch '<branch>' has commits not merged into HEAD …` | `remove --delete-branch` without `--force`. The worktree is removed already | 1 |
| `git error: …` | git refused, as for a `--base` that does not exist, or a directory in the way | 1 |
