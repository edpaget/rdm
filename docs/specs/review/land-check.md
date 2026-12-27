# Landing check

`rdm worktree land-check` says whether the branch of a roadmap or a task can [land](landing.md), so that the main branch gets no commit that nobody approved. A branch lands [whole or not at all](../../decisions/whole-branches-land.md). The check changes nothing.

```console
$ (cd code && rdm worktree add auth) > where.txt && cd "$(cat where.txt)"
```

## What lands

The phases of a roadmap share its branch. With it land all its phases that are `reviewed`. `rdm worktree land-check <roadmap>/<phase>` checks the same branch, and that this phase is one of them. With the branch of a task lands the task, if it is `reviewed`.

An item without code lands along too. It needs an approval like any other.

## Which approvals count

rdm asks which [change reviews](change-reviews.md) approve an item, as [the gate does](reviewed-gate.md#asking-for-the-approvals), whether the gate is on or not. An approval counts when

- its [chain of follow-ups](reviewed-gate.md#follow-up-chains) holds;
- it records a base; and
- git has its base and its head.

It covers the commits from its base to its head, by their ids. For a follow-up the base is that of the full review at the start of the chain. Where a phase started plays no part: whoever approved a range has read all of it, also a commit that was made for another phase.

## When the branch may land

Each item that lands has an approval that records a base and whose chain holds. Besides, one of these is true:

1. **The reviews of the items cover the branch.** The newest approval of each item that lands counts, and its head is on the branch. Each commit that the main branch does not have is covered by an approval of a phase that is `reviewed` or `done`, or of the task.
2. **The branch [counts as rebased](#when-a-branch-counts-as-rebased), and one [review of the roadmap](roadmap-reviews.md) covers it.** An approving review that names the roadmap has the tip of the main branch as its base, and the tip of the branch as its head.

Only the first holds as long as the approved commits are on the branch. A commit that no approval covers is then named and stops the landing, whatever the status of its phase, and also when a review of the roadmap covers it.

After a rebase the ids are new, and [rdm does not follow the commits](../../decisions/one-review-after-a-rebase.md) to their new ones. An amend does the same to the commit it changes. For a task there is no second way: a new review of its plan meets the first.

### When a branch counts as rebased

When the newest approved head of an item that lands is not on it any more. It is the same for a phase that is `done` and not on the main branch, if all of these hold:

- The newest approved head of the phase is not on the branch, and the `commit` that the phase records, if any, is not on the main branch.
- The newest approved head of each item that lands is in the history of that head. So these items were approved when the branch still had it.
- The branch has commits to land, and no approval of an item covers any of them.

A `done` phase that landed after an earlier rebase does not meet them, and is in nobody's way.

## The answer

| Field | Meaning |
|---|---|
| `branch`, `default_branch` | The two branches |
| `base`, `head` | Their tips: that of the main branch, and that of `branch` |
| `rebase` | Whether `branch` has to be rebased first, because `base` is not in its history |
| `blocked` | Whether something is in the way |
| `items` | What lands. Each has its `item`, its approving `reviews` with their `base` and `head`, oldest first, and in `approved_by` the review that approves the branch as it is |
| `rebased` | Whether the branch [counts as rebased](#when-a-branch-counts-as-rebased) |
| `unreviewed` | The commits that nothing covers |
| `unapproved` | The items that may not land, with the reason |
| `notes` | Why an approval does not count |

`rebase` alone does not block. What was approved can land, and becomes `rebased` by the rebase.

```console
$ echo "Two hours." > docs/lock.md && git add . && git commit -q -m "Say how long"
$ rdm plan create hours --title "Say how long" --implements phase/auth/design --body "In the docs." --no-edit
…
$ id=$(rdm review start --on change/HEAD --base main --implements plan/hours --no-edit --format json | jq -r .id)
$ rdm review submit $id --verdict approve --body "Clear." --no-edit
Submitted review '<id>' with verdict approve
$ rdm phase update design --roadmap auth --status reviewed --no-edit
…
$ rdm worktree land-check auth
roadmap/auth can land on main, with:

auth/design, approved by review <id>
$ echo "Draft." > docs/build.md && git add . && git commit -q -m "Begin to build"
$ rdm worktree land-check auth/design
roadmap/auth cannot land.

Commits that no approving review covers:

<sha> Begin to build

Finish the review of the item that each belongs to, and land again.
# exit 1
```

## The ways out

| In the way | Way out |
|---|---|
| `unreviewed`, and not `rebased` | The review of the item that the commit belongs to, also of a phase that is `done` already. Until then nothing of the branch lands |
| `rebased` | One review of the roadmap, or for a task a new review of its plan |
| `unapproved`, because the item is not `reviewed` | Its code review |
| `unapproved`, because no approval counts | If somebody did review it: a [plan](../plan-data/plan-file.md) for the item, if it has none, and an approving change review with the base and head that were reviewed |
| The same, for a phase that has nothing to land | Set it to `done` by hand |

rdm does not prevent anyone from [landing by hand](landing.md#landing-by-hand) without the check.

## Limits

- After a rebase rdm cannot tell whose a commit is. The commits of an unfinished phase then land with the others once a review of the roadmap approves the range, and [the reviewer is asked](roadmap-reviews.md#what-is-asked) about them.
- Two states of a `done` phase cannot be told from others. If it landed after a rebase and records no `commit`, and all items that land were approved before that, its commits seem to be still on the way. A review of the roadmap then counts, although the branch holds only new work. If it was rebased and has not landed, but an item was approved on the branch after that, or an approval covers part of the branch, its commits are `unreviewed`, and a review of the roadmap does not count.
- An approval is taken at its word. rdm does not check that its base was the right one.

## Refusals

| Message | Cause | Exit |
|---|---|---|
| `<branch> cannot land. …` | Something is in the way. The answer is printed | 1 |
| `` nothing is `reviewed` in '<item>' … `` | The task, or each phase of the roadmap, has another status | 1 |
| `the source repository has no local branch '<branch>' to land …` | The item has no branch, as after it landed | 1 |
| `the source repository has no local branch '<branch>' to land on …` | There is no local branch with the name of the [default branch](../plan-data/configuration.md#keys) | 1 |
| `no rdm worktree found for …` | The item does not exist | 1 |
| `the phases of roadmap '<roadmap>' cannot all be read …` | The file of a phase is damaged | 1 |
| `` this build of rdm does not have the `gates` extension … `` | rdm was built without it | 1 |
