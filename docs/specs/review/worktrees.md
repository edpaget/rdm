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

- **The new branch starts** at the branch that is checked out where the command runs. If none is, it starts at the `HEAD` of the main checkout, even when the command runs in another worktree. `--base <ref>` names another start. `HEAD` as its `<ref>` is that of the main checkout too.
- **An existing worktree** of the item is not changed. The command prints its path and a warning, and exits with 0.
- **An existing local branch** of that name is checked out as it is, whatever `--base` says. One that only a remote has is not used, and a new branch is made.

With a remote branch as `<ref>`, such as `origin/main`, git by default makes that the upstream of the new branch. It matters when [the branch is deleted](#deleting-the-branch).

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

`rdm worktree list` shows the worktrees that rdm made in this repository. `Dirty` says whether `git status` shows a change in it, untracked files included.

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

`rdm worktree remove <item>` removes the worktree. A path works in place of the item. One in which `git status` shows a change is refused without `--force`.

What `git status` does not show is removed without a warning: ignored files, and untracked ones too if git is configured to hide them.

## Removing by a phase

`rdm worktree remove <roadmap>/<phase>` removes the worktree of that phase, if it has one of its own. Else it means the one that the phases of the roadmap share. That one is removed only when nothing needs it any more:

- **Its branch has landed.** Each of its commits is in the [default branch](../plan-data/configuration.md#keys), by its id.
- **No other phase is `in-progress` or `needs-review`.** Someone may be at work there before the first commit. Any other status does not matter: for a phase that starts later, `rdm worktree add` makes the worktree again.

Otherwise nothing is removed, with `--force` neither. `rdm worktree remove <roadmap>` removes it whatever its phases are at. The output names the branch, and so tells which of the two worktrees it was.

```console
$ git -C ../code__worktrees/roadmap-auth commit -q --allow-empty -m "Draft the design"
$ rdm worktree remove auth/design --delete-branch
error: the worktree of roadmap 'auth' is still needed: branch 'roadmap/auth' has commits that are not on 'main' — …
# exit 1
```

## Deleting the branch

The branch stays, with its commits. `--delete-branch` deletes it too, if git finds that its commits are kept elsewhere. git decides this as for `git branch -d`, and looks in one place:

| The branch | Is deleted if its commits are all in |
|---|---|
| Has an upstream | The upstream, as this repository knows it from the last fetch or push |
| Has none, or one that this repository no longer has, as after `git fetch --prune` | The `HEAD` of the main checkout |

So a branch with an upstream can be deleted before it has landed, when all its commits were pushed. It can also be kept after it has landed, when they were not, as after a rebase. `git push -u` gives a branch an upstream. A push without `-u` does not, unless git is configured to.

When the branch is kept, the worktree is removed all the same, and the command fails. The message names `HEAD` even if git looked in the upstream. `--force` skips the comparison. It has to be given the first time, because a second run finds no worktree. `git branch -D <branch>` deletes a branch that was kept.

```console
$ git init -q --bare ../remote.git && git remote add origin ../remote.git
$ git push -q -u origin roadmap/auth
$ git -C ../code__worktrees/roadmap-auth commit -q --allow-empty -m "Design"
$ git merge -q --ff-only roadmap/auth
$ rdm worktree remove auth --delete-branch
error: branch 'roadmap/auth' has commits not merged into HEAD — …
# exit 1
$ git branch -D roadmap/auth
Deleted branch roadmap/auth (was <sha>).
```

## Pruning

`rdm worktree prune` removes the worktrees of finished items in one pass:

- a task or phase that is `done`, but not one that is `wont-fix`;
- a roadmap that has phases, all of them `done` or `wont-fix`.

The worktree of an item that was archived or deleted stays, and `rdm worktree remove` takes it away.

`--dry-run` shows what would go. Those with uncommitted changes are skipped without `--force`. `--delete-branch` goes by [the same comparison](#deleting-the-branch), but a branch that is kept is shown in the table, and is no failure. What git refuses, such as a locked worktree, is shown as `failed`, and the command exits with 0 all the same.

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

`rdm worktree throwaway` makes a worktree of another kind, which belongs to no item and which `list` does not show, so that an agent can try something out at a given commit. [Reproductions](../lane/reproductions.md#the-worktree) says how it is used.

## Refusals

| Message | Cause | Exit |
|---|---|---|
| `not inside a git repository: <dir>` | The command runs outside a git repository | 1 |
| `current repository is the plan repo (<dir>) …` | `add` was run in the plan repo | 1 |
| `no rdm worktree found for 'roadmap '<roadmap>' not found …` | `add` with an item that does not exist. For a task or phase the message names that one | 1 |
| `no rdm worktree found for '<item>'` | `remove` with an item that has no worktree. For a phase, its roadmap has none either | 1 |
| `the worktree of roadmap '<roadmap>' is still needed: …` | `remove` with a phase, while the shared worktree [is needed](#removing-by-a-phase) | 1 |
| `the source repository has no local branch '<branch>' …` | `remove` with a phase, and there is no local branch with the name of the default branch, so rdm cannot tell whether the shared worktree has landed. Nothing is removed | 1 |
| `<path> is not an rdm-managed worktree` | `remove` with the path of a worktree that rdm did not make | 1 |
| `worktree has uncommitted changes: <dir> …` | `remove` without `--force` | 1 |
| `branch '<branch>' has commits not merged into HEAD …` | `remove --delete-branch` without `--force`, and git [kept the branch](#deleting-the-branch). The worktree is removed already | 1 |
| `git error: …` | git refused, as for a `--base` that does not exist, a directory in the way, or a branch that is checked out elsewhere. A locked worktree is refused with `--force` too. When it is the branch that could not be deleted, the worktree is removed already | 1 |
