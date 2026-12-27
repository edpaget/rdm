# Change reviews

A change review is a review of commits in the project's source repository. It is kept in the plan repo and has the same [lifecycle](review-lifecycle.md) as any other. Its comments [point into the code](code-anchors.md), and it records which plan the code implements.

```console
$ cd code__worktrees/task-fix-login
$ id=$(rdm review start --on change/HEAD --no-edit --format json | jq -r .id)
$ rdm review show $id
# Review <id>
Target: change/<sha>
State: draft
Author: alex
Created: <date>
Created commit: <sha>
Base: <sha>
Branch: task/fix-login
Implements: rdm:plan/lock
```

## The target

`rdm review start --on change/<revision>` takes `HEAD`, a commit, or another revision that has no `/` in it. rdm looks it up in [the source repository](source-repository.md) and stores the full commit, the `head`. So the review stays with that commit when the branch moves on. For a branch with a `/` in its name, give its commit.

The commit may also be one that no branch or tag leads to, as after a rebase. That holds at the command line only: a client of the server [cannot start such a review](../server/source-revisions.md#reviews-of-such-a-commit).

A change is no document, and `rdm:change/<sha>` is no link. [`rdm:src@<sha>`](../plan-data/links.md) links to the commit.

The branch that is checked out is stored too, and used to say [whether the code has changed since](drift.md#which-revision-it-is-compared-with).

## The base

What is reviewed is everything from the `base` to the `head`. The `base` is:

1. `--base <rev>`, when given;
2. in a [follow-up](follow-ups.md), the `head` of the review it follows;
3. else the merge base of the `head` and the [default branch](../plan-data/configuration.md#keys) of the project: the commit where the `head` left that branch, or the last one merged from it since.

A `head` that is already in the default branch would give an empty range, and is refused without `--base`. With `--base` an empty range is allowed, for work that has no commit.

The base does not tell reviews apart: `rdm review list --on change/<sha>` finds each review of that `head`. It takes the full commit.

## The plan it implements

`--implements plan/<plan>` names the plan, whatever its status. Without it, rdm takes the plan of the item whose worktree the command runs in. That item has to have exactly one `approved` plan. The worktree of a roadmap stands for no single item, so there the flag is needed.

The plan is what ties the review to a phase or task. [The gate for `reviewed`](reviewed-gate.md) asks for it.

### A roadmap instead

`--implements roadmap/<roadmap>` names a roadmap. This is for one review of commits that several of its phases share and that were approved before, as after a rebase with conflicts. Such a review belongs to no phase:

- The gate for `reviewed` never counts it.
- `rdm backlinks roadmap/<roadmap>` lists it, and `rdm plan show` does not.
- rdm never assumes it, also not in the worktree of a roadmap.

```console
$ id=$(rdm review start --on change/HEAD --base main --implements roadmap/auth --no-edit --format json | jq -r .id)
$ rdm review show $id --format json | jq -r .implements
rdm:roadmap/auth
$ rdm review start --on change/HEAD --implements task/fix-login --no-edit
error: 'task/fix-login' is not an implementation plan or a roadmap — …
# exit 1
```

## Recorded guidance

`--guidance <json>` records which [guidance](guidance-selection.md) a review of any target is judged by. It takes what `rdm guidance list --format json` printed, and keeps the revision and the paths. `rdm review show` prints them.

```console
$ rules=$(rdm guidance list --stage review --base main --head HEAD --format json)
$ id=$(rdm review start --on change/HEAD --guidance "$rules" --no-edit --format json | jq -r .id)
$ rdm review show $id --format json | jq -c .guidance.documents
["docs/guidance/testing.md","docs/guidance/trust.md"]
```

What is recorded about the target, the base, the plan or roadmap, and the guidance is written once, and no command changes it.

## Kept commits

When a change review is submitted, with any verdict, rdm makes the source repository keep its commits. The ref `refs/rdm/reviews/<id>` leads to the `head`, and so to the `base`, unless `--base` named a commit outside the history of the `head`. The commits can then be read when the branch is gone and git has cleaned up:

```console
$ rdm review submit $id --verdict approve --body "Clear." --no-edit
Submitted review '<id>' with verdict approve
$ git show -s --format=%s refs/rdm/reviews/$id
Lock on the fifth failure
```

- **The worktrees of a repository share these refs.** A clone does not fetch them. No push sends them, except `git push --mirror` or one that names them.
- **rdm never removes them,** also not when the review is deleted. `git update-ref -d <ref>` does.
- **Submitting never fails because of them.** If the commits cannot be kept, the review is submitted all the same, and rdm warns:

| Warning | Cause |
|---|---|
| ``extension `worktrees` on `post-write` failed: the commits of review <id> are not kept: …`` | rdm finds no source repository, that one does not have the commit, or git cannot write the ref. The message has the command that makes the ref by hand |

A build without the extension `worktrees` keeps nothing, and does not warn.

## Where it shows

| Command | Shows |
|---|---|
| `rdm plan show <plan>` | The change reviews of the plan, apart from the reviews of the plan itself. `change_reviews` in JSON |
| `rdm backlinks <phase or task>` | The change reviews of its plans, with `implements via <plan>` |
| `rdm backlinks rdm:src@<sha>` | The reviews that have the commit as their `head` or `base`, or as an applied commit |

```console
$ rdm backlinks task/fix-login
Kind    Document                     Where
plan    plan/lock                    implements
review  review/<id>  implements via rdm:plan/lock
review  review/<id>  implements via rdm:plan/lock
```

## Refusals

| Message | Cause | Exit |
|---|---|---|
| `invalid review target 'change/<text>' …` | The revision has a `/` in it | 1 |
| `'<rev>' does not name a commit in the source repository …` | It does not have the revision | 1 |
| `` `base` '<rev>' does not name a commit in the source repository `` | The same for `--base` | 1 |
| `an empty reviewed range is never a reviewable change …` | The `head` is in the default branch, and there is no `--base` | 1 |
| `no merge base between <sha> and '<branch>' …` | There is no `--base`, and the source repository has no commit that both share, or no local branch of that name | 1 |
| `plan '<plan>' not found …`, `roadmap '<roadmap>' not found …` | `--implements` names one that does not exist | 1 |
| `'<text>' is not an implementation plan or a roadmap …` | `--implements` names something else | 1 |
| `no approved plan for <item> …` | The item of the worktree has none | 1 |
| `<item> has <n> approved plans …` | It has more than one. The message lists them | 1 |
| `this worktree covers the whole roadmap '<roadmap>' …` | The command runs in the worktree of a roadmap, without `--implements` | 1 |
| `not inside a recognized phase or task worktree …` | It runs elsewhere, without `--implements` | 1 |
| ``guidance is not what `rdm guidance list --format json` prints …`` | `--guidance` has other JSON, or none | 1 |
| `` guidance names the revision `<text>` … `` | Its revision is no full commit | 1 |
| `` `base` only applies to a change review … `` | `--base` for another target. The same for `--implements` | 1 |

[Source repository](source-repository.md#refusals) has the refusals when there is none to read.
