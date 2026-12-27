# Review lifecycle

A review records what a reader found in a roadmap, phase, task or plan, or in [commits](change-reviews.md). It is written as a draft, submitted with a verdict, and closed when its comments are dealt with. How it is stored is in [review file](../plan-data/review-file.md).

```mermaid
stateDiagram-v2
    [*] --> draft: rdm review start
    draft --> submitted: rdm review submit
    submitted --> addressed: no comment open
    submitted --> dismissed: closed as it is
    draft --> dismissed: given up
    draft --> [*]: rdm review delete
    addressed --> [*]
    dismissed --> [*]
```

## Starting

`rdm review start --on <target>` makes a draft and prints its id. The target is `roadmap/<roadmap>`, `phase/<roadmap>/<phase>`, `task/<task>`, `plan/<plan>` or [`change/<revision>`](change-reviews.md#the-target), and has to exist. `--no-edit` keeps an editor from opening, here and in every command that takes a text.

```console
$ id=$(rdm review start --on task/fix-login --no-edit --format json | jq -r .id)
$ rdm review show $id
# Review <id>
Target: task/fix-login
State: draft
Author: alex
Created: <date>
Created commit: <sha>
$ rdm review submit $id --verdict approve --no-edit
error: review '<id>' has no comments and no summary — add at least one before submitting
# exit 1
```

## The author

The first of these that is set is the author: `--author`, `RDM_REVIEW_AUTHOR`, `USER`, `USERNAME`. rdm does not check the name.

## Commenting

`rdm review comment <review> --body <text>` adds a comment to a draft. It is about the whole target, or about a place in [a document](document-anchors.md) or in [code](code-anchors.md). Comments are numbered from 1. The web pages can also edit and remove a comment of a draft.

```console
$ rdm review comment $id --quote "some wrong passwords" --body "How many?" --no-edit
Added comment 1 to review '<id>'
$ rdm review comment $id --body "Say who can unlock the account." --no-edit
Added comment 2 to review '<id>'
```

## Submitting

`rdm review submit <review> --verdict <verdict>` ends the draft. `--body` is its summary. A review needs a comment or a summary.

| Verdict | Says |
|---|---|
| `approve` | The target is good as it is |
| `request-changes` | It has to change first |
| `comment` | Neither |

The verdict on a plan sets [the status of the plan](../plan-data/statuses.md#plans). A submitted review takes no more comments, and its verdict and texts stay as they are. The commits of a change review are [kept](change-reviews.md#kept-commits) from then on.

```console
$ rdm review submit $id --verdict request-changes --body "Two gaps." --no-edit
Submitted review '<id>' with verdict request-changes
$ rdm review requests
Id                    Target          State      Verdict          Author  Comments
<id>  task/fix-login  submitted  request-changes  alex    2/2 open
```

## Resolving comments

`rdm review update <review> --comment <n>` changes one comment of a submitted review. Each flag can be given alone:

| Flag | Sets |
|---|---|
| `--status <status>` | `addressed`, `wont-fix`, or `open` again |
| `--applied-commit <rev>` | The commit that did what the comment asked. It has to exist, and [is stored in full](comment-targets.md#the-applied-commit) |
| `--reply <text>` | The answer |

rdm does not ask for a reply, and does not compare the commit with the comment.

```console
$ rdm task update fix-login --body "Lock the account after five wrong passwords." --no-edit
Updated task 'fix-login' → status: open, priority: medium
$ rdm commit -m "Say how many"
…
$ rdm review update $id --comment 1 --status addressed --applied-commit HEAD --reply "Five."
Updated review '<id>' → state: submitted
```

## Closing

`rdm review update <review> --state <state>` closes a review:

- `addressed` says that its comments were dealt with. None may be `open`.
- `dismissed` says that it no longer counts. Comments may be open, and a draft can be dismissed too.

With `--comment`, both changes are made or neither.

```console
$ rdm review update $id --comment 1 --reply "Five in a row." --state addressed
error: review '<id>' has 1 open comment(s) — resolve them (addressed or wont-fix) before marking the review addressed
# exit 1
$ rdm review update $id --comment 2 --status wont-fix --reply "Another task." --state addressed
Updated review '<id>' → state: addressed
```

## After closing

A closed review stays closed: it moves to no other state, and the status of its comments is fixed. The reply and the applied commit of a comment can still be corrected.

```console
$ rdm review update $id --comment 1 --reply "Five in a row."
Updated review '<id>' → state: addressed
$ rdm review update $id --comment 1 --status open
error: review '<id>' is addressed — a comment's resolution status is fixed once a review closes; correct applied_commit or reply directly if the record itself was wrong
# exit 1
$ rdm review requests
No reviews found.
```

## Deleting

`rdm review delete <review>` deletes a draft. `--force` deletes a review in any state.

```console
$ id=$(rdm review start --on task/fix-login --no-edit --format json | jq -r .id)
$ rdm review submit $id --verdict comment --body "Reads well." --no-edit
Submitted review '<id>' with verdict comment
$ rdm review update $id --state dismissed
Updated review '<id>' → state: dismissed
$ rdm review delete $id
error: review '<id>' is not a draft — comment structure, submission, and un-forced deletion all require the draft state
# exit 1
$ rdm review delete $id --force
Deleted review '<id>'.
```

## Finding reviews

| Command | Prints |
|---|---|
| `rdm review show <review>` | One review with its comments, and [whether each place is still there](drift.md) |
| `rdm review list` | Every review of the project, newest first. `--on`, `--state`, `--verdict`, `--author` and `--mine` narrow it down. `--open-comments` keeps those with an `open` comment, in whatever state they are |
| `rdm review requests` | The submitted reviews with the verdict `request-changes`, which wait for an answer |

```console
$ id=$(rdm review start --on task/fix-login --no-edit --format json | jq -r .id)
$ rdm review submit $id --verdict approve --body "Ready." --no-edit
Submitted review '<id>' with verdict approve
$ rdm review update $id --state addressed
Updated review '<id>' → state: addressed
$ rdm review list --on task/fix-login
Id                    Target          State      Verdict          Author  Comments
<id>  task/fix-login  addressed  approve          alex    0/0 open
<id>  task/fix-login  addressed  request-changes  alex    0/2 open
```

An empty list is no error, also when `--on` names an item that does not exist. `rdm search <text> --type review` finds the text of summaries and comments.

## Refusals

| Message | Cause | Exit |
|---|---|---|
| `review target not found: <target>` | There is no such roadmap, task or plan | 1 |
| `document not found: <target>` | There is no such phase | 1 |
| `invalid review target '<text>' …` | `--on` is no reference | 1 |
| `no review author …` | None of the four sources of the [author](#the-author) is set | 1 |
| `review not found: <review>` | There is no such review | 1 |
| `--body: required property is missing`, `comment body must not be empty` | A comment has no text | 1 |
| `review '<id>' has no comments and no summary …` | An empty review is submitted | 1 |
| `review '<id>' is not a draft …` | A submitted review is commented or submitted, or deleted without `--force` | 1 |
| `review '<id>' has not been submitted …` | A comment of a draft is resolved | 1 |
| `comment <n> not found in review '<id>'` | There is no such comment | 1 |
| `nothing to update …`, `pass at least one of …` | `rdm review update` is not told what to change | 1 |
| ``… does not resolve to a commit …`` | `--applied-commit` names none | 1 |
| `review '<id>' has <n> open comment(s) …` | It is set to `addressed` with comments still open | 1 |
| `review '<id>' cannot move from <state> to <state>` | A draft is set to `addressed`, or the review is closed | 1 |
| `review '<id>' is <state> …` | The status of a comment is changed after closing | 1 |

A missing or unknown verdict, state or status, and `--status` without `--comment`, exit with 2.
