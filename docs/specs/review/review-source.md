# Review source

Before the code of a phase or task is reviewed, someone has to know which commits are its own. `rdm review source --on <item>` finds the worktree of the item, and prints its branch, the range of its commits and their diff. The same rules bind a [status change that names its source](#binding-a-status-change).

```console
$ rdm review source --on task/fix-login
Item: task/fix-login
Repository: <dir>
Path: <dir>
Branch: task/fix-login
Base: <sha>
Head: <sha>
Base note: no started_head recorded for this item; base defaulted to the merge-base with 'main'
src/login.rs
diff --git a/src/login.rs b/src/login.rs
…
```

The worktree is that of the task, or of the phase's roadmap. It has to be there: [`rdm worktree add`](worktrees.md#adding) makes it. The command gives the same answer in any directory from which [the source repository](source-repository.md#where-rdm-looks) is found. Uncommitted changes are not part of it.

`--source <directory>` names the worktree. For a task it can be another worktree that rdm made, such as that of a roadmap, and then needs `--base` too.

## Where the work began

The phases of a roadmap share one branch, so a phase begins where the one before it ended. `--start-commit <sha>` of `rdm phase update` and `rdm task update` records that commit as `started_head`, with a status or without. No change of status records it by itself. It is written once, and a second one is refused.

Run it in the source repository. The worktree of the item has to have the commit.

```console
$ cd code
$ rdm task update fix-login --start-commit $(git rev-parse main) --no-edit
Updated task 'fix-login' → status: open, priority: medium
$ rdm review source --on task/fix-login --format json | jq -c '[.changedFiles, .baseNote]'
[["src/login.rs"],null]
```

## Choosing the base

The range is from the base to the `HEAD` of the worktree. The base is the first of these:

1. `--base <rev>`;
2. the recorded `started_head`, if it is still in the history of `HEAD`;
3. the merge base of `HEAD` and the [default branch](../plan-data/configuration.md#keys) of the project: the commit where `HEAD` left that branch, or the last one merged from it since.

After a rebase, `started_head` is no longer in the history, and what came in from the default branch would be shown as work of the item. So the third is used. It may take in commits of earlier phases. `baseNote` says that the third was used, and why.

## Pinning

A review takes time, and the branch may move meanwhile. `--expected-head <sha>` and `--expected-branch <branch>` refuse the command when the worktree is no longer there. The commit is given in full.

## Without code

An item can be done without a commit. Its range is empty, and that is refused unless `--no-code` says that it is meant. The report then says `noCode`. With `--no-code`, a `HEAD` other than the expected one is no refusal, and is reported as `headMovedFrom`.

## Binding a status change

`rdm phase update` and `rdm task update` take the same flags with `--status`: `--source`, `--base`, `--expected-head`, `--expected-branch` and `--no-code`. The status is written if the range can be found as above, and else refused. So `needs-review` records the branch and commit of that worktree, and `reviewed` is [checked against it](reviewed-gate.md#the-worktree), wherever the command runs. Here a moved `HEAD` is refused with `--no-code` too.

```console
$ cd .. && rdm task update fix-login --status needs-review --source code__worktrees/task-fix-login --base main --no-edit
Updated task 'fix-login' → status: needs-review, priority: medium
$ grep review_branch plans/projects/demo/tasks/fix-login.md
review_branch: task/fix-login
```

rdm looks at the worktree and then writes to the plan repo. A commit made between the two is not noticed.

## What it reports

| Key in JSON | Holds |
|---|---|
| `item` | The item |
| `repository`, `path`, `branch` | Where git keeps the repository, the worktree, and its branch |
| `base`, `head` | The range, as full commits |
| `changedFiles`, `diffText` | The files that differ, and the diff |
| `noCode` | Whether `--no-code` was given |
| `baseNote` | Why the base is the merge base with the default branch |
| `headMovedFrom` | The expected commit, when it was another |

The last two are there when they say something.

## Refusals

Those of `rdm review source` begin with `git error: review source: `, if nothing else is shown:

| Message | Cause | Exit |
|---|---|---|
| `requires a phase or task` | `--on` names a roadmap or a plan | 1 |
| `error: review source requires an item` | It names a change | 1 |
| `no matching registered checkout in project source repository …` | The item has no worktree, or `--source` is none that rdm made | 1 |
| `phase requires its shared roadmap checkout` | `--source` for a phase is not the worktree of its roadmap | 1 |
| `explicit task checkout requires --base` | `--source` for a task, without `--base` | 1 |
| `HEAD moved; restart review at the new commit` | `HEAD` is not the expected commit | 1 |
| `branch changed; restart review` | The branch is not the expected one | 1 |
| `empty committed range …` | There is no commit in the range, and no `--no-code` | 1 |
| `registered branch differs from observed branch` | Another branch is checked out in the worktree | 1 |
| `error: the registered checkout <dir> is in detached-HEAD state …` | No branch is | 1 |
| `error: git error: fatal: Needed a single revision` | `--base` names no commit, or it is not given and there is no local branch with the name of the default branch | 1 |

`rdm phase update` and `rdm task update` refuse more:

| Message | Cause | Exit |
|---|---|---|
| `source binding requires an explicit --status` | One of the flags without `--status` | 1 |
| `invalid --start-commit '<text>' …` | It is no full commit | 1 |
| `--start-commit '<sha>' does not resolve to a commit in '<dir>'` | The worktree does not have it | 1 |
| `cannot validate --start-commit '<sha>' …` | The item has no worktree | 1 |
| `not inside a git repository: <dir>` | `--start-commit` outside a repository | 1 |
| `started_head is already recorded as '<sha>' …` | It is written once | 1 |
