# Gating comments

A gating comment holds a change back until a later review has checked it again. The mark tells what a request for changes was about from the remarks beside it. Two commands collect, over all change reviews of a phase or task, what held it back and what was decided.

## Marking

`rdm review comment <review> --gating` marks a comment of a [change review](change-reviews.md) when it is written. No command adds or takes off the mark later, and resolving the comment does not either. `rdm review show` prints `[gating]` beside it.

```console
$ cd code__worktrees/task-fix-login
$ id=$(rdm review start --on change/HEAD --no-edit --format json | jq -r .id)
$ rdm review comment $id --gating --body "Test the limit." --no-edit
Added comment 1 to review '<id>'
$ rdm review comment $id --body "Name the limit." --no-edit
Added comment 2 to review '<id>'
$ rdm review submit $id --verdict request-changes --no-edit
Submitted review '<id>' with verdict request-changes
$ rdm review update $id --comment 1 --status addressed --reply "Tested."
Updated review '<id>' → state: submitted
$ rdm review update $id --comment 2 --status wont-fix --reply "It is used once."
Updated review '<id>' → state: submitted
```

## Checking again

A [follow-up](follow-ups.md) names the comments it checked again when it is started: `--rechecked rdm:review/<review>#c<n>`, repeated or with commas. They can be comments of any earlier review. [The gate for `reviewed`](reviewed-gate.md#follow-up-chains) wants every gating comment behind an approval named in the last review of the chain.

rdm takes the reviewer's word for the check. A comment that is not gating can be named too, to no effect.

## Listing

`rdm review gating --on <item>` lists the gating comments of a phase or task, resolved or not:

```console
$ rdm review gating --on task/fix-login
## rdm:review/<id>#c1
Reviewed: change/<sha>
Status: addressed
Test the limit.
Reply: Tested.
```

It reads every change review of every plan of the item, from the oldest to the newest, dismissed ones included. Superseded plans count too. A draft is left out, because its comments hold nothing back before it is submitted.

`--no-body` leaves out the comment and the reply. With `--format json` it is a list of `comment`, `change`, `status`, `body` and `reply`.

## Settled findings

`rdm review settled --on <item>` lists what was decided not to do, so that a later review does not ask again: the comments of the same reviews with the status `wont-fix` and a reply.

```console
$ rdm review settled --on task/fix-login
## rdm:review/<id>#c2
Reviewed: change/<sha>
Name the limit.
Reply: It is used once.
```

A `wont-fix` comment without a reply is not listed, because nothing says why. In JSON there is no `status`. Neither command reads the source repository.

An item that does not exist gives the same answer as one with nothing to list: `No gating comments.` or `No settled findings.`, and an empty list in JSON.

## Refusals

| Message | Cause | Exit |
|---|---|---|
| `` `gating` marks a comment that holds a change back … `` | `--gating` in a review that is not of a change | 1 |
| `` `rechecked` names the comments of earlier reviews … `` | `--rechecked` without `--follows` | 1 |
| `'<text>' is no link to a review comment …` | `--rechecked` has another form | 1 |
| `review not found: <review>`, `comment <n> not found in review '<review>'` | It names nothing | 1 |
| `on '<item>' names no phase or task …` | `--on` names something else | 1 |
