# Landing

Reviewed work reaches the main branch by a rebase and a fast-forward, so its history stays a straight line. rdm records that it landed. Merging is up to whoever lands the work, the _lander_: a person, or an agent with the skill `rdm-land`.

## Who does what

| Step | By |
|---|---|
| Say how far a roadmap's branch can land | `rdm worktree land-check` |
| Rebase the work, and fast-forward the main branch | The lander, with `git` |
| Check the rebased work | The lander, with the project's own checks |
| Record that the item is `done` | `rdm phase update` or `rdm task update`, with `--status done --commit <sha>` |
| Commit the plan repo | `rdm commit` |
| Remove the worktree and the branch | `rdm worktree remove` |

No rdm command merges a branch into the main one. rdm does not check either that an item was `reviewed` before it is set to `done`, or that `<sha>` is on the main branch. The preconditions below are for the lander to see to.

Nothing lands by itself: [someone asks for it](../../decisions/landing-is-asked-for.md). The skills that implement and review leave the work on its branch.

## Preconditions

- The item is [`reviewed`](reviewed-gate.md).
- For a roadmap or a phase, [the landing check](land-check.md) passes: approving reviews cover each commit that would land.
- The branch has no uncommitted changes where it is checked out, if it lands whole. They would not land.
- The checks pass after the rebase. That they passed before says nothing about the work on a main branch that has moved.

Which checks these are is for the project to say, and its CI configuration is the first place to look. If the lander cannot find out, the work does not land.

## The sequence

The main branch stays checked out in the main checkout, and the item's branch in its [worktree](worktrees.md). git does not check out a branch twice, so the lander works in both places, and switches the branch in neither.

[What lands](#what-lands) says where the rebase is made.

```mermaid
sequenceDiagram
    actor lander as Lander
    participant item as Work to land
    participant main as Main branch
    participant plans as Plan repo
    lander->>plans: Is the item reviewed?
    Note over lander,plans: Stop if it is not
    lander->>main: git pull --ff-only, if it has an upstream
    lander->>item: rdm worktree land-check, unless it is a task
    Note over lander,item: Stop if it refuses
    lander->>item: git rebase main
    Note over lander,item: Conflict: git rebase --abort, and stop
    lander->>item: Run the project's checks
    Note over lander,item: Stop if one fails, or none is known
    lander->>main: git merge --ff-only
    Note over lander,main: Stop if it is refused
    lander->>plans: Set the item to done, with the landed commit
    lander->>plans: Commit the plan repo
    lander->>item: Remove the worktree and the branch
```

[No merge commit takes the place](../../decisions/land-by-fast-forward.md) of a fast-forward that git refuses.

## What lands

A task has a branch of its own, which lands whole. The phases of a roadmap share a branch, so only [the part that was reviewed](../../decisions/landing-stops-at-reviewed-commits.md) lands. The check gives its last commit in `commit`, and says in `tip` whether other work follows:

| | Where the rebase and the checks run | The branch and its worktree |
|---|---|---|
| **The whole branch**: a task, or `tip` is `true` | In the item's worktree, which has to be clean | Can go afterwards |
| **A part of it**: `tip` is `false` | In a [throwaway worktree](../lane/reproductions.md#the-worktree) at `commit` | Stay as they are, with uncommitted changes too |
| **Nothing**: `tip` is `false`, and `commit` is `null` | Nowhere | Stay as they are |

The checks thus see exactly the commits that land. After a part has landed, the branch still has these commits under their old ids. The next landing knows them by their patch, and its rebase drops them.

When `tip` is `true` and `commit` is `null`, all commits are on the main branch already. The rebase and the fast-forward are made all the same, or git would keep the branch. They change the main branch only if the branch ends in an empty commit, which then lands too.

## Which items become `done`

- **A task**, when it has landed.
- **The phases that the check lists in `phases`**: the ones that were to land, and any other `reviewed` one that landed whole with them. Each records [the same commit](../../decisions/landed-phases-share-the-landed-commit.md), the new tip of the main branch. A `reviewed` phase further on stays `reviewed`.

The lander sets each item to `done` with a command of its own. rdm takes nothing from commit messages.

## Landing by hand

```console
$ cd code__worktrees/task-fix-login
$ rdm task update fix-login --status reviewed --no-edit
Updated task 'fix-login' → status: reviewed, priority: medium
$ git -C ../../code commit -q --allow-empty -m "Another change"
$ git -C ../../code merge --ff-only task/fix-login
…
fatal: Not possible to fast-forward, aborting.
# exit 128
$ git status --porcelain
$ git rebase -q main
$ grep "failures >=" src/login.rs
        self.failures >= 5
$ git -C ../../code merge -q --ff-only task/fix-login
$ cd ../../code
$ rdm task update fix-login --status done --commit $(git rev-parse main) --no-edit
Updated task 'fix-login' → status: done, priority: medium
$ rdm commit -m "chore(plan): mark fix-login done"
Committed 1 file(s).
  commit: <sha>
  changeset: example
$ rdm worktree remove task/fix-login --delete-branch
Removed worktree for task/fix-login (branch task/fix-login)
$ git log --format=%s
Lock on the fifth failure
Another change
Add login
```

In place of `grep`, run the checks of the project. For a phase, use `rdm phase update <phase> --roadmap <roadmap>` with the same flags.

A part of a roadmap's branch, here with one commit that follows:

```console
$ rdm worktree add auth
<dir>/code__worktrees/roadmap-auth
$ cd ../code__worktrees/roadmap-auth && echo "Two hours." > docs/lock.md && git add . && git commit -q -m "Say how long"
$ rdm plan create hours --title "Say how long" --implements phase/auth/design --body "In the docs." --no-edit
…
$ id=$(rdm review start --on change/HEAD --base main --implements plan/hours --no-edit --format json | jq -r .id)
$ rdm review submit $id --verdict approve --body "Clear." --no-edit
Submitted review '<id>' with verdict approve
$ rdm phase update design --roadmap auth --status reviewed --no-edit
…
$ echo "Draft." > docs/build.md && git add . && git commit -q -m "Begin to build"
$ cd ../../code
$ commit=$(rdm worktree land-check auth/design --format json | jq -r .commit)
$ land=$(rdm worktree throwaway land-design --head $commit)
$ git -C "$land" rebase -q main
$ git merge -q --ff-only $(git -C "$land" rev-parse HEAD)
$ rdm worktree throwaway-remove land-design
Removed throwaway worktree land-design
$ rdm phase update design --roadmap auth --status done --commit $(git rev-parse main) --no-edit
…
$ rdm worktree remove auth/design --delete-branch
error: the worktree of roadmap 'auth' is still needed: branch 'roadmap/auth' has commits that are not on 'main' — …
# exit 1
$ ls docs
guidance
lock.md
```

The last refusal is what [keeps the work that follows](worktrees.md#removing-by-a-phase). With the name of the roadmap, the command would not check whether other work is there.

Until `rdm commit`, the `done` is a [change of this session](../plan-data/commit-and-discard.md), which other clones do not have and `rdm discard --force` takes back.

## A branch that was pushed

If the branch has an upstream, as after `git push -u`, the last command can exit with 1 and [keep the branch](worktrees.md#deleting-the-branch). git then compares it with the upstream, which after a rebase does not have the new commits unless they were pushed again. The work has landed all the same, and the worktree is removed. `git branch -D <branch>` deletes the branch that is left.

If the branch is not needed on the remote either, run `git push origin --delete <branch>` before the last command. git then compares the branch with the main checkout, finds that it has landed, and deletes it.

## Aborting

When a step fails before the main branch has moved to the work, the lander stops:

- In a conflict, `git rebase --abort` puts the branch back as it was. A throwaway worktree is removed.
- The worktree of the item and the commits stay. Nothing is reset, forced or thrown away.
- The item stays `reviewed`, and the main branch has none of its commits.
- The lander says which step failed, with the files in conflict or the failing check. [Escalation](../lane/escalation.md) says how an agent does that.

Resolving a conflict is no part of landing. Somebody decides on it, and it is done once for all phases of the branch. [One review of the roadmap](roadmap-reviews.md) then covers what it changed.

If the rebase or a fix gave the work new commits, the approval names an older one. An item that is `reviewed` keeps its status, and the landing check knows a commit again whose content is the same. When `reviewed` is written again, [the gate](reviewed-gate.md#which-review-counts) asks for a review of the new `HEAD`. A [follow-up](follow-ups.md) is enough for a fix on top of the approved commits. If a rebase has replaced those, it has to be a full review.
