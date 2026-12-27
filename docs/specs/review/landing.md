# Landing

Reviewed work reaches the main branch by a rebase and a fast-forward, so its history stays a straight line. rdm says whether it may, and records that it did. Merging is up to whoever lands the work, the _lander_: a person, or an agent with the skill `rdm-land`.

## Who does what

| Step | By |
|---|---|
| Say whether the branch can land, and what lands with it | [`rdm worktree land-check`](land-check.md) |
| Rebase the branch, and fast-forward the main branch | The lander, with `git` |
| Check the work as it will land | The lander, with the project's own checks |
| Review it once more after a rebase | A reviewer |
| Set the items to `done`, with [what landed](#the-record) | `rdm worktree land-record` |
| Commit the plan repo | `rdm commit` |
| Remove the worktree and the branch | `rdm worktree remove` |

No rdm command merges a branch into the main one.

Nothing lands by itself: [someone asks for it](../../decisions/landing-is-asked-for.md). The skills that implement and review leave the work on its branch.

## The sequence

It is the same for a roadmap and for a task. The main branch stays checked out in the main checkout, and the item's branch in its [worktree](worktrees.md). git does not check out a branch twice, so the lander works in both places, and switches the branch in neither.

```mermaid
sequenceDiagram
    actor lander as Lander
    participant item as Branch of the item
    participant main as Main branch
    participant plans as Plan repo
    lander->>item: 1. rdm worktree land-check
    Note over lander,item: Stop if something is in the way, but for a rebase
    lander->>main: 2. git pull --ff-only, if it has an upstream
    lander->>item: 3. git rebase main, if the check says so
    Note over lander,item: Conflict: git rebase --abort, and stop
    lander->>item: 4. Run the project's checks
    Note over lander,item: Stop if one fails, or none is known
    lander->>item: 5. rdm worktree land-check
    Note over lander,item: After a rebase: one review of the whole range
    lander->>main: 6. git merge --ff-only
    Note over lander,main: Refused: begin again with 1
    lander->>plans: 7. rdm worktree land-record, and rdm commit
    lander->>item: 8. Remove the worktree and the branch
```

1. **The first check** finds unreviewed work before anything is changed. Only one answer lets the landing go on: `rebased` with nothing `unapproved`, since step 5 asks for the review that this needs.
2. **If the main branch moved,** begin again with the check.
3. **The rebase** needs a worktree without uncommitted changes. They would not land. It also needs that no other phase of the roadmap is `in-progress` or `needs-review`, because somebody works on the commits that it rewrites. A branch that has the main branch in its history already is not rebased, and lands with the reviews it has.
4. **Which checks these are** is for the project to say, and its CI configuration is the first place to look. That they passed before the rebase says nothing about the work on a main branch that has moved. If the lander cannot find out which they are, the work does not land.
5. **The review after a rebase** is [one for the roadmap](roadmap-reviews.md), or for a task a new one of its plan. When it requests changes, the fix is a commit on top. Then steps 4 and 5 are done again.
6. **The fast-forward** goes to the `head` of the last check. [No merge commit takes its place](../../decisions/land-by-fast-forward.md) when git refuses.
7. **The record** needs the `base` of the last check.

## Which items become `done`

The ones that the last check lists in `items`: the task, or each `reviewed` phase of the roadmap. Each records [the same commit](../../decisions/landed-phases-share-the-landed-commit.md), the new tip of the main branch. A phase with another status keeps it, also when commits of it landed.

rdm takes nothing from commit messages.

## The record

`rdm worktree land-record <item> --base <base>` sets each of these items to `done`, all of them or none, and adds to their files:

```yaml
status: done
commit: 5ae1…
worktrees_landed: 0c7e…..5ae1…
worktrees_approved_by: 2026-03-20-1412-9a3f
worktrees_reviewed:
- 2026-03-18-0930-71c2 0b44…..e92d…
```

So a range that was rebased can be compared with the one that was reviewed, whose commits [rdm keeps](change-reviews.md#kept-commits). `rdm phase show` and `rdm task show` print the fields.

**What it checks.** It repeats the [landing check](land-check.md) from `<base>`, the commit that the main branch was at before the merge. It refuses if that does not pass, the branch is not on the main one, or `<base>` is not in the history of the branch. Where the check asks for a review after a rebase, only the base that was reviewed passes.

**What it cannot see.** Where it asks for none, a `<base>` that is too late passes, up to the tip of the branch. The record then leaves out what landed before it. rdm cannot tell it from the right one, because an approved range may begin before the main branch's tip. A `<base>` that is too early passes when each commit in between is approved for a phase that is `done`, or for an item that lands. So does one on another branch that was merged into this one. Take `base` from the last check, and not from a check made after the merge.

**If `<base>` is lost,** it is `git rev-parse main@{1}` in the main checkout, as long as nothing else moved the main branch.

**Afterwards.** A reopened item keeps the fields until it lands again. They say what landed as long as `commit` is the head of `worktrees_landed`.

`--status done --commit <sha>`, with `rdm phase update` or `rdm task update`, stays for work that landed in another way. It checks nothing, and adds no record.

## Landing by hand

```console
$ cd code__worktrees/task-fix-login
$ id=$(rdm review start --on change/HEAD --base main --no-edit --format json | jq -r .id)
$ rdm review submit $id --verdict approve --body "Clear." --no-edit
Submitted review '<id>' with verdict approve
$ rdm task update fix-login --status reviewed --no-edit
Updated task 'fix-login' → status: reviewed, priority: medium
$ git -C ../../code commit -q --allow-empty -m "Another change"
$ rdm worktree land-check task/fix-login --format json | jq -c '[.blocked, .rebase]'
[false,true]
$ git status --porcelain
$ git rebase -q main
$ grep "failures >=" src/login.rs
        self.failures >= 5
$ rdm worktree land-check task/fix-login --format json | jq -c '[.blocked, .rebased]'
[true,true]
$ id=$(rdm review start --on change/HEAD --base main --no-edit --format json | jq -r .id)
$ rdm review submit $id --verdict approve --body "The same, on the new main." --no-edit
Submitted review '<id>' with verdict approve
$ rdm worktree land-check task/fix-login
task/fix-login can land on main, with:

task/fix-login, approved by review <id>
$ cd ../../code
$ base=$(git rev-parse main)
$ git merge -q --ff-only task/fix-login
$ rdm worktree land-record task/fix-login --base $base
Recorded as landed on main, <sha>..<sha>:

task/fix-login
$ rdm commit -m "chore(plan): record the landing of fix-login"
Committed 3 file(s).
  commit: <sha>
  changeset: example
$ rdm worktree remove task/fix-login --delete-branch
Removed worktree for task/fix-login (branch task/fix-login)
$ git log --format=%s
Lock on the fifth failure
Another change
Add login
```

In place of `grep`, run the checks of the project.

Until `rdm commit`, the `done` is a [change of this session](../plan-data/commit-and-discard.md), which other clones do not have and `rdm discard --force` takes back.

## Removing the worktree

Name a phase, not the roadmap: `rdm worktree remove <roadmap>/<phase> --delete-branch`. rdm then [keeps a worktree that is still needed](worktrees.md#removing-by-a-phase), such as one where another phase is `in-progress`. That it is refused does not undo the landing.

## A branch that was pushed

If the branch has an upstream, as after `git push -u`, the last command can exit with 1 and [keep the branch](worktrees.md#deleting-the-branch). git then compares it with the upstream, which after a rebase does not have the new commits unless they were pushed again. The work has landed all the same, and the worktree is removed. `git branch -D <branch>` deletes the branch that is left.

If the branch is not needed on the remote either, run `git push origin --delete <branch>` before the last command. git then compares the branch with the main checkout, finds that it has landed, and deletes it.

## Stopping

A landing can stop at any step. Nothing is reset, forced or thrown away.

| Stop | What it leaves |
|---|---|
| The first check, or the condition for the rebase | Everything as it was |
| A conflict | After `git rebase --abort`, everything as it was |
| A failed check, or a review that requests changes | The main branch untouched, and the items `reviewed`. After a rebase the branch has its new commits, and the next landing begins with `rebased` |
| After the fast-forward, before the record | The main branch has the work, and the items are still `reviewed`. The record can be made later |
| The worktree is not removed | The landing is complete |

The lander says which step stopped it, with the commits, the files in conflict or the failing check. [Escalation](../lane/escalation.md) says how an agent does that.

Whether a conflict is resolved is for someone to decide. When they do, the landing goes on with the same steps, and the review of step 5 reads the resolution with the rest.
