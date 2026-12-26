# Roadmap reviews

When a rebase meets a conflict, its resolution can change commits of several phases that were each approved before. One [change review](change-reviews.md) of the whole branch is then enough for all of them. It names the roadmap, not a plan.

## When one is needed

[The landing check](land-check.md) asks for one when a commit up to the landing point only stands for an approved one: a conflict or an amend changed its content. After a rebase that changed no content, none is needed.

Landing itself resolves no conflict. [It aborts](landing.md#aborting), and the resolution is a step of its own. Each approved commit stays one commit there, with its author, date and subject. If nothing is left of one, it stays as an empty commit.

## What is reviewed

The answer of the check says it:

- `review` has the `base` and `head`. The range ends at the last commit of a `reviewed` or `done` phase, so unreviewed commits that follow are not in it.
- `changed` has each pair of an approved commit and the one that stands for it, in the whole range. So one review does for all phases.

The reviewer compares each pair, and judges whether the resolution kept what was approved, and whether it works with what is new on the main branch. Whoever resolved the conflict does not review it.

```console
$ (cd code && rdm worktree add auth) > where.txt && cd "$(cat where.txt)"
$ sed -i.bak 's/> 5/>= 6/' src/login.rs && rm src/login.rs.bak && git commit -q -a -m "Allow six"
$ rdm plan create six --title "Allow six" --implements phase/auth/design --body "Compare with six." --no-edit
…
$ id=$(rdm review start --on change/HEAD --base main --implements plan/six --no-edit --format json | jq -r .id)
$ rdm review submit $id --verdict approve --body "Clear." --no-edit
Submitted review '<id>' with verdict approve
$ rdm phase update design --roadmap auth --status reviewed --no-edit
…
$ git -C ../../code merge -q --ff-only task/fix-login
$ git rebase -q main
…
# exit 1
$ git checkout -q --theirs src/login.rs && echo "// six" >> src/login.rs && git add src/login.rs
$ git -c core.editor=true rebase --continue
…
$ rdm worktree land-check auth --format json > check.json; jq -c '[.blocked, .changed[].subject]' check.json
[true,"Allow six"]
$ range() { jq -r .review.$1 check.json; }
$ id=$(rdm review start --on change/$(range head) --base $(range base) --implements roadmap/auth --no-edit --format json | jq -r .id)
$ rdm review submit $id --verdict approve --body "Six is kept." --no-edit
Submitted review '<id>' with verdict approve
$ rdm worktree land-check auth --format json | jq -c '[.blocked, .phases]'
[false,["auth/design"]]
```

## What it vouches for

It counts under the same conditions as [an approval of a phase](land-check.md#which-approvals-count): it approves, was not dismissed, and git still has its commits. It vouches for the commits in its range that stand for an approved one, and for no others. So no unreviewed work gets in with it, whatever the reviewer overlooked:

- A commit that was never approved stands for nothing, and is still in the way.
- An approved commit that is gone is still missing.

After another clean rebase the review still counts, since the patches are the same. After another conflict a new one is needed, which compares with what was approved for the phase, not with what the last review saw.

It is the review of no phase. [The gate for `reviewed`](reviewed-gate.md) does not count it, and it changes no status.

## When it requests changes

The fix goes into the commit that it corrects, as with `git commit --fixup` and `git rebase --autosquash`, which keep author, date and subject. A full review follows, because the ids are new.

A fix in a commit of its own stands for no approved one. It lands only when a review of a phase covers it.

## Failures

| What the check says | Cause |
|---|---|
| It still lists `changed` | No review of the roadmap vouches for one of them: it requests changes, was dismissed, names another roadmap, or was made before the last conflict |
| `the roadmap: review <id> does not count: …` in `notes` | The chain of the review is broken, it has no base, or git no longer has its commits |

[Change reviews](change-reviews.md#refusals) has the refusals when it is started.
