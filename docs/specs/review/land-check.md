# Landing check

The phases of a roadmap share a branch, on which reviewed and unreviewed commits follow each other. `rdm worktree land-check` says how far such a branch can [land](landing.md), so that the main branch gets no commit that nobody approved. It changes nothing.

A task has a branch of its own and lands whole. For a task there is no check.

```console
$ (cd code && rdm worktree add auth) > where.txt && cd "$(cat where.txt)"
```

## Which approvals count

rdm asks which [change reviews](change-reviews.md) approve a phase, as [the gate does](reviewed-gate.md#asking-for-the-approvals), whether the gate is on or not. It asks for the phases that are `reviewed` or `done`. The status of any other phase, and where it started, play no part.

An approval counts when

- its [chain of follow-ups](reviewed-gate.md#follow-up-chains) holds;
- it records a base; and
- git still has its commits, and the one where the phase started.

If the newest approval of a phase does not count, none of them does, because an older one could leave out commits of the phase.

## What an approval covers

It covers the commits from its base to its head. For a follow-up that is the base of the full review at the start of the chain. All approvals of a phase that count are taken together.

If the phase [records where it started](review-source.md#where-the-work-began), the commits before that are taken out, since they are the work of other phases. After a rebase rdm finds them again as described below. If it does not find one, that one may be part of the range, and the approval does not count.

If no start is recorded, the whole range counts. When it goes back to the default branch, `notes` says that it may include commits of other phases.

## After a rebase

A rebase gives each commit a new id. So a commit is compared by its id, and else by its patch, without the lines around it:

| What happened to an approved commit | Result |
|---|---|
| It was rebased without a conflict | It is still covered, and needs no new review |
| Its content was changed, by a conflict or an amend | The new commit stands for the approved one: author, author date and subject are the same. It lands when [a review of the roadmap](roadmap-reviews.md) vouches for it |
| It was dropped, split, squashed or given another subject | It is missing, and the phase does not land |

An empty commit has nothing to review and is not in the way, unless it is what a conflict left of an approved one. A merge has no single patch, and is compared by its id only.

## The landing point

The branch lands up to the last commit that belongs to the phase, or for a whole roadmap to one of its `reviewed` phases. A commit on the default branch already, under any id, does not count.

Nothing can land when

1. the phase is not `reviewed`, or no approval of it counts. For a roadmap: any of its `reviewed` phases, or there is none;
2. an approved commit of it is missing;
3. a commit up to the landing point is covered by no `reviewed` or `done` phase; or
4. one only stands for an approved commit, and no review vouches for it.

Commits after the landing point stay on the branch.

## The answer

| Field | Meaning |
|---|---|
| `commit` | The commit to land up to. `null` when none has to land, or something is in the way |
| `tip` | Whether no other commit that has to land follows |
| `phases` | What is `done` after it: the phases asked for, and any other `reviewed` phase that lands whole with them |
| `remaining` | How many commits stay |
| `blocked` | Whether something is in the way |
| `unapproved`, `missing`, `unreviewed`, `changed` | What is in the way, by the four points above |
| `review` | With `changed`: the `base` and `head` that a review of the roadmap has to cover |
| `notes` | What rdm could not tell |
| `branch`, `default_branch` | The two branches |

```console
$ echo "Two hours." > docs/lock.md && git add . && git commit -q -m "Say how long"
$ rdm plan create hours --title "Say how long" --implements phase/auth/design --body "In the docs." --no-edit
…
$ id=$(rdm review start --on change/HEAD --base main --implements plan/hours --no-edit --format json | jq -r .id)
$ rdm review submit $id --verdict approve --body "Clear." --no-edit
Submitted review '<id>' with verdict approve
$ rdm phase update design --roadmap auth --status reviewed --no-edit
…
$ echo "Draft." > docs/build.md && git add . && git commit -q -m "Begin to build"
$ rdm worktree land-check auth/design --format json | jq -c '[.commit, .tip, .phases, .remaining]'
["<sha>",false,["auth/design"],1]
$ rdm phase update build --roadmap auth --status reviewed --no-edit
…
$ rdm worktree land-check auth
roadmap/auth cannot land.

Phases that may not land:

auth/build: no approving change review implements a plan of it
…
# exit 1
```

## The ways out

| In the way | Way out |
|---|---|
| An unreviewed commit | The review of the phase it belongs to. Or land the phases before it alone |
| A missing commit | A new change review of the phase, as it is now |
| A changed commit | One review of the roadmap |
| A phase without an approval, though somebody did review its commits | A [plan](../plan-data/plan-file.md) for the phase, if it has none, and an approving change review of it with the base and head that were reviewed |

rdm does not prevent anyone from [landing by hand](landing.md#landing-by-hand) without the check. That is also what is left when a start was recorded too late, since it is written once.

## Limits

- Two commits with the same patch count as one. A change that was reverted and made again counts as the reviewed one, and so do the same lines added at another place of the file.
- White space does not count in a patch. If it is all that changed, the commit is taken for the approved one.
- What was folded into an approved commit is not told apart from the resolution of a conflict. The comparison that the review of the roadmap starts from shows it.

## Refusals

| Message | Cause | Exit |
|---|---|---|
| `<branch> cannot land. …` | Something is in the way. The answer is printed | 1 |
| `task/<task> has a branch of its own …` | The item is a task | 1 |
| `no rdm worktree found for …` | The item does not exist | 1 |
| `the source repository has no local branch '<branch>' to land on …` | There is no local branch with the name of the [default branch](../plan-data/configuration.md#keys) | 1 |
| `the phases of roadmap '<roadmap>' cannot all be read …` | The file of a phase is damaged | 1 |
| `` this build of rdm does not have the `gates` extension … `` | rdm was built without it | 1 |
