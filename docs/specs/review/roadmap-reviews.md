# Roadmap reviews

A rebase gives the commits of a branch new ids, and the approvals of its phases name the old ones. One [change review](change-reviews.md) of the whole branch is then [enough for all phases](../../decisions/one-review-after-a-rebase.md). It names the roadmap, not a plan.

## When one is needed

When the [landing check](land-check.md) says `rebased`: after any rebase, with or without a conflict, and after an amend that nobody approved. A branch that needed no rebase lands with the reviews of its phases.

A task has no such review. A new review of its plan does the same.

## What is asked

The range is `base..head` of the check, that is all that would land. The reviewer is asked two things:

1. Does it accomplish what the `items` of the check claim, on the main branch as it is now? The claims are the phases and their plans.
2. Does it hold work that none of them claims, such as that of an unfinished phase?

What was approved before is the reference. `reviews` in the check has the ranges, whose commits [git still has](change-reviews.md#kept-commits), and `git range-diff` shows what the rebase changed. Whoever resolved a conflict does not review it.

```console
$ (cd code && rdm worktree add auth) > where.txt && cd "$(cat where.txt)"
$ echo "Two hours." > docs/lock.md && git add . && git commit -q -m "Say how long"
$ rdm plan create hours --title "Say how long" --implements phase/auth/design --body "In the docs." --no-edit
…
$ id=$(rdm review start --on change/HEAD --base main --implements plan/hours --no-edit --format json | jq -r .id)
$ rdm review submit $id --verdict approve --body "Clear." --no-edit
Submitted review '<id>' with verdict approve
$ rdm phase update design --roadmap auth --status reviewed --no-edit
…
$ git -C ../../code merge -q --ff-only task/fix-login
$ git rebase -q main
$ rdm worktree land-check auth --format json > ../check.json; jq -c '[.blocked, .rebased]' ../check.json
[true,true]
$ old=$(jq -r '.items[0].reviews[0] | "\(.base)..\(.head)"' ../check.json)
$ git range-diff $old main..HEAD
1:  <sha> = 1:  <sha> Say how long
$ id=$(rdm review start --on change/HEAD --base main --implements roadmap/auth --no-edit --format json | jq -r .id)
$ rdm review submit $id --verdict approve --body "It says how long, and nothing else." --no-edit
Submitted review '<id>' with verdict approve
$ rdm worktree land-check auth
roadmap/auth can land on main, with:

auth/design, approved by review <id>
```

## What it approves

Exactly the range that it was made of, on the main branch as it was then. When the main branch or the branch moves, it approves nothing any more, and the branch needs a new one. With several for the same range, the one that was submitted last is named in `approved_by`.

It is the review of no phase:

- [The gate for `reviewed`](reviewed-gate.md) does not count it, and it changes no status.
- A phase that is not `reviewed` does not become `done` by it, also when its commits land.
- It counts only for a branch whose approved commits are [gone](land-check.md#when-a-branch-counts-as-rebased). While they are there, rdm can tell an unreviewed commit from them, and [stops at it](land-check.md#when-the-branch-may-land).

## When it requests changes

The fix is a commit on top. A [follow-up](follow-ups.md) of the review then covers the whole range again, as long as the main branch has not moved. For that, a comment that holds the landing back is marked as [gating](gating-comments.md).

## Failures

`rdm worktree land-check` goes on to say `rebased` when no review counts. Its `notes` say why:

| Note | Cause |
|---|---|
| `the roadmap: review <id> does not count: it covers another range …` | The main branch or the branch has moved since, or the review was given another base |
| `the roadmap: review <id> does not count: a review of the roadmap is for approved commits that a rebase replaced …` | The branch does not [count as rebased](land-check.md#when-a-branch-counts-as-rebased), as when the approved commits are still on it |
| `the roadmap: review <id> does not count: …`, with another reason | The chain of the review is broken, it has no base, or git no longer has its commits |

A review that requests changes, was dismissed or names another roadmap is not in `notes`. [Change reviews](change-reviews.md#refusals) has the refusals when one is started.
