# Follow-ups

A follow-up is a [change review](change-reviews.md) of what was committed since an earlier one. It is for the usual end of a review: some comments were answered with new commits, and only these are still to be read. It names the review it follows, so that [the gate for `reviewed`](reviewed-gate.md#follow-up-chains) can count the two together.

## Starting one

`rdm review start --on change/<revision> --follows <review>` starts it. The review that is followed can be in any state and have any verdict, and can be a follow-up itself.

```console
$ cd code__worktrees/task-fix-login
$ first=$(rdm review start --on change/HEAD --no-edit --format json | jq -r .id)
$ rdm review comment $first --gating --body "Test the limit." --no-edit
Added comment 1 to review '<id>'
$ rdm review submit $first --verdict request-changes --no-edit
Submitted review '<id>' with verdict request-changes
$ echo "// tested" >> src/login.rs && git commit -q -a -m "Test the limit"
$ next=$(rdm review start --on change/HEAD --follows $first --rechecked rdm:review/$first#c1 --no-edit --format json | jq -r .id)
```

`--rechecked` names the [gating comments](gating-comments.md#checking-again) that were checked again.

## What is inherited

- **The base** is the `head` of the followed review, and cannot be given.
- **The plan**, or [the roadmap](change-reviews.md#a-roadmap-instead), is the one that the followed review names. `--implements` may name that one and no other. If the followed review has none, neither has the follow-up.

The followed `head` has to be an ancestor of the new one. After a rebase or an amended commit it is none, and a full review is needed.

A comment can quote what [the change touches](code-anchors.md#what-can-be-quoted), and that is now the new commits.

## What is reported

```console
$ rdm review show $next
# Review <id>
Target: change/<sha>
State: draft
Author: alex
Created: <date>
Created commit: <sha>
Base: <sha>
Follows: <id>
Rechecked: rdm:review/<id>#c1
Branch: task/fix-login
Implements: rdm:plan/lock
$ [ "$(rdm review show $next --format json | jq -r .follows)" = "$first" ]
$ [ "$(rdm review show $next --format json | jq -r .target.base)" = "$(rdm review show $first --format json | jq -r .target.head)" ]
```

`rdm guidance` with `--at-review` gives a follow-up [the rules of the earlier review](guidance-selection.md#which-revision-is-read).

## Refusals

| Message | Cause | Exit |
|---|---|---|
| `review not found: <review>` | There is no review to follow | 1 |
| `review <id> reviews '<target>', not a change …` | It is the review of a document | 1 |
| `a follow-up of review <id> at <sha> would cover no commits …` | Nothing was committed since | 1 |
| `review <id> was recorded at HEAD <sha>, which is not an ancestor of <sha> …` | The followed commit was rebased, amended or reset away, or the repository does not have it | 1 |
| `` `implements` <plan or roadmap> differs from what review <id> implements … `` | `--implements` names another one | 1 |
| `` `follows` records which earlier *change* review … `` | `--follows` for another target than a change | 1 |

`--follows` with `--base` exits with 2.
