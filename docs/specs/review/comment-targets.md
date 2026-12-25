# Comment targets

Every comment links to the most exact thing it is known to be about: a passage, a file, a commit or a document. The link is made when the review is read, and [`rdm link resolve`](../plan-data/link-resolution.md) takes it. A comment that names no place links to the commit or the document that was reviewed, and rdm does not guess a file from the change.

## The target

`rdm review show`, `list` and `requests` with `--format json` give each comment a `target`:

| Key | Holds |
|---|---|
| `link` | The [link](../plan-data/links.md) |
| `level` | How exact it is: `range`, `file`, `commit` or `plan-item` |
| `reason` | [Why it is not more exact](#why-it-is-coarser). Not there for a passage |
| `reason_note` | More on the reason `ineligible` |
| `unverified` | `true` when the source repository could not be asked whether the file exists |

In the review of a change with the head `<sha>`:

| The comment | `level` | `link` |
|---|---|---|
| Quotes a passage | `range` | `rdm:src/<path>@<sha>#L<first>-L<last>` |
| Has the `intended_path` of a file at the `head` | `file` | `rdm:src/<path>@<sha>` |
| Has a `document` | `plan-item` | `rdm:task/<task>`, or another document |
| Has none of these, or a path that is no file at the `head` | `commit` | `rdm:src@<sha>` |

A comment on a roadmap, phase, task or plan has the level `plan-item`. It links to that document, or to the phase of its `doc`.

```console
$ cd code__worktrees/task-fix-login
$ id=$(rdm review start --on change/HEAD --no-edit --format json | jq -r .id)
$ rdm review comment $id --path src/login.rs --quote ">= 5" --body "Test this." --no-edit
Added comment 1 to review '<id>'
$ rdm review comment $id --intended-path src/login.rs --body "Say what it does." --no-edit
…
$ rdm review comment $id --anchor-state path-missing --intended-path src/unlock.rs --body "Where is the lock taken off?" --no-edit
…
$ rdm review show $id --format json | jq -c '.comments[].target | [.level, .link, .reason]'
["range","rdm:src/src/login.rs@<sha>#L5",null]
["file","rdm:src/src/login.rs@<sha>","whole-document"]
["commit","rdm:src@<sha>","path-missing"]
$ rdm review show $id --format json | jq .anchors_degraded
1
```

[`rdm backlinks`](../plan-data/backlinks.md) finds a comment by the same link.

## Why it is coarser

| `reason` | Meaning |
|---|---|
| `whole-document` | The reviewer meant the whole |
| Another [`anchor_state`](../plan-data/review-comments.md#why-an-anchor-is-missing) | A place was meant, and lost |
| `not-recorded` | The comment does not say |
| `ineligible` | The path of its anchor is no file at the `head` |

The web pages put it in words, such as `Whole document`, or `Anchor lost: ` with the reason.

## The degraded-anchor count

`anchors_degraded` in the JSON of a review counts the comments that lost their place: those without an anchor whose `anchor_state` is recorded and is not `whole-document`. The text has it as `Anchors degraded:`, when it is not 0.

## Commit links

The commits a review names are links in JSON too, beside their ids:

| Key | Links to |
|---|---|
| `head_link`, `base_link` | The `head` and the `base` of a change |
| `applied_commit_link` | The applied commit of a comment, when it is in the source repository. An old review can hold a name such as `HEAD` instead of an id, which gets no link |

[`rdm link check`](../plan-data/link-resolution.md#checking) reports the ones that the source repository does not have.

## The applied commit

`rdm review update <review> --comment <n> --applied-commit <rev>` stores the full id, with the repository it was found in as `applied_commit_repo`. A revision is looked up in the repository of the target: the source repository for a change, and the plan repo for a document. The id of a commit is then looked up in the other one too, since a finding about code can be answered by a change of the plan, and the other way round. A name such as `HEAD` is not, because it means another commit there.

```console
$ rdm review submit $id --verdict request-changes --no-edit
Submitted review '<id>' with verdict request-changes
$ rdm review update $id --comment 1 --status addressed --applied-commit $(git -C $RDM_ROOT rev-parse HEAD) --reply "The plan says so now."
Updated review '<id>' → state: submitted
$ rdm review show $id --format json | jq -c '.comments[0] | [.applied_commit_repo, .applied_commit_link]'
["plan",null]
```

## Refusals

| Message | Cause | Exit |
|---|---|---|
| `` `applied_commit` '<rev>' does not resolve to a commit in … `` | Neither repository has it, or it is a name that the first one does not have | 1 |
