# Gate settings

[The gate for `reviewed`](reviewed-gate.md) is off by default. A plan repo turns it on for all its projects or for one. A person can pass over the missing records of an item with a reason, which rdm keeps.

## Turning it on

`rdm config set gates.reviewed true` turns it on for the plan repo, and with `--project <project>` for one project, whose value comes first. It cannot be set for a user. `RDM_REVIEWED_GATE` and `RDM_GATES_REVIEWED` override both for one process, and [configuration](../plan-data/configuration.md#which-value-wins) has the full order.

Items that are `reviewed` already keep that status.

## The override

`--override-gate <reason>` with `--status reviewed` passes over the plan and the review, and so over an outdated review or a broken chain too. It does not pass over the worktree: uncommitted changes are refused all the same.

rdm records the reason, the date and the actor in the [`gate_override`](../plan-data/task-file.md#fields) of the item. The actor is found as [the author of a review](review-lifecycle.md#the-author) is, without `--author`.

```console
$ rdm config set gates.reviewed true
Set gates.reviewed = true in repo config
$ cd code
$ rdm task update fix-login --status reviewed --no-edit
error: refusing to mark task/fix-login reviewed: no approving change review implements plan/lock — …
# exit 1
$ rdm task update fix-login --status reviewed --override-gate "The hotfix is out already" --no-edit
Updated task 'fix-login' → status: reviewed, priority: medium
$ rdm task show fix-login --no-body
# Fix login
Slug: fix-login
Status: reviewed
Priority: medium
Created: <date>
Gate override: The hotfix is out already (by alex, <date>)
Plans: lock (approved)
```

The record goes when the item leaves `reviewed`, and when `reviewed` is written again with all records in place. So it cannot excuse a later write.

The override [is meant for people](../../decisions/the-override-is-for-people.md). rdm does not check who uses it.

## What rdm requires then

A plan repo with the gate on needs an rdm that can enforce it. When any project has `gates.reviewed` on, the plan repo [requires the extension](../plan-data/repo-requirements.md#required-extensions) `gates` in any version, also without an entry in `rdm.toml`. An rdm that was built without it then refuses nearly every command there, and does not write `reviewed` unchecked. `RDM_REVIEWED_GATE=false` lifts this for one process, together with the gate.

## Writes by extensions

A phase or task can also be moved to `reviewed` by an [extension](../extensions/document-requests.md#documents) that writes the document itself. rdm then checks the plan and the review, and refuses the whole write if one is missing. The message then comes after others that say which operation and which extension refused. It does not look at the worktree, nor compare its `HEAD`. When the call has an override, the extension has to record it in the `gate_override` of the item.

## What is not checked

- **`HEAD` and uncommitted changes,** when there is [no worktree to compare with](reviewed-gate.md#the-worktree). A change made over [HTTP](../server/errors.md#the-gate-for-reviewed) is such a case, and so is any change by an rdm that was built without git.
- **An edit of the file by hand.** The gate acts when rdm writes the status.
- **A plan repo whose `rdm.toml` cannot be read.** rdm warns, and goes on as if no key was set.
- **A phase or task that an extension creates as `reviewed`.** The gate looks at changes of a status.
- **How a review came about.** Whoever can write to the plan repo can write an approval.

## Refusals

Some messages call `--override-gate` by the names it has for other callers, `override_gate` and `gate.override`.

| Message | Cause | Exit |
|---|---|---|
| `` `override_gate` requires a non-empty reason …`` | `--override-gate " "` | 1 |
| `` `gate.override` can only be used with status reviewed …`` | `--override-gate` with another status, or with none | 1 |
| `` `override_gate` has nothing to bypass …`` | `--override-gate` while the gate is off for the project | 1 |
| `` `gate.override` needs an actor …`` | None of `RDM_REVIEW_AUTHOR`, `USER` and `USERNAME` is set | 1 |
| ``the `gate.override` context entry must be a string`` | `rdm op call task.update --input '{"project":"demo","slug":"fix-login","status":"reviewed"}' --context gate.override=5`, which gives a number | 1 |
| ``the reviewed gate's override for <item> is not recorded in gate_override …`` | An extension [wrote the status itself](#writes-by-extensions), with an override in the call and none in the item. A plan and a review do not help | 1 |
| `invalid value '<value>' for 'RDM_REVIEWED_GATE' …` | The variable is neither `true` nor `false`, and so may be empty. A change of a phase or task is then refused, whatever it changes. The same for `RDM_GATES_REVIEWED` | 1 |
| `'gates.reviewed' can only be set in repo config …` | `rdm config set gates.reviewed true --global` | 1 |
