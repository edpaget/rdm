# Statuses

A status says how far a piece of work is. The order below is the usual one. rdm does not enforce it: a phase or task can go from any status to any other. The one status that a project can have refused is `reviewed`, by [requiring a review for it](../review/reviewed-gate.md).

## Phases

The usual path of a phase:

```mermaid
stateDiagram-v2
    state "not-started" as notStarted
    state "in-progress" as inProgress
    state "needs-review" as needsReview
    state "wont-fix" as wontFix
    [*] --> notStarted
    notStarted --> inProgress: work begins
    inProgress --> needsReview: ready
    needsReview --> reviewed: approved
    needsReview --> inProgress: changes wanted
    reviewed --> done: merged
    inProgress --> blocked: waiting
    blocked --> inProgress: resolved
    notStarted --> wontFix: dropped
    inProgress --> wontFix: dropped
    done --> [*]
    wontFix --> [*]
```

`rdm phase update <phase> --roadmap <roadmap> --status <status>` sets it. A roadmap counts phases that are `done` or `wont-fix` as finished.

## Tasks

A task has the same path, and begins as `open`:

```mermaid
stateDiagram-v2
    state "in-progress" as inProgress
    state "needs-review" as needsReview
    state "wont-fix" as wontFix
    [*] --> open
    open --> inProgress: work begins
    inProgress --> needsReview: ready
    needsReview --> reviewed: approved
    needsReview --> inProgress: changes wanted
    reviewed --> done: merged
    inProgress --> blocked: waiting
    blocked --> inProgress: resolved
    open --> wontFix: dropped
    inProgress --> wontFix: dropped
    done --> [*]
    wontFix --> [*]
```

`rdm task update <task> --status <status>` sets it.

## Side effects

A change of status also changes other fields of the file:

| New status | Sets | Removes |
|---|---|---|
| `done`, `wont-fix` | `completed` to today, and `commit` when `--commit` is given | `commit`, when it is not given |
| `needs-review` | `review_sha` and `review_branch`, [when the command runs in a git repository](../review/pending-reviews.md#what-needs-review-records) | `completed`, `commit` |
| `reviewed` | `gate_override`, when `--override-gate` is given | `completed`, `commit` |
| Any other | | `completed`, `commit` |

- Every status but `needs-review` removes `review_sha` and `review_branch`.
- Every status but `reviewed` removes `gate_override`.
- Setting `done` on what is `done`, or `wont-fix` on what is `wont-fix`, keeps the date, and the commit unless a new one is given.
- `--commit` without `--status done` or `--status wont-fix` is refused for a phase, and does nothing for a task. Its value is not checked.
- `--reason` sets the `blocked_reason` of a phase or the `close_reason` of a task, with any status or none. It stays through later changes, until `--clear-reason`.

```console
$ rdm task update fix-login --status done --commit 1f0c9a4 --no-edit
Updated task 'fix-login' → status: done, priority: medium
$ grep -E 'status|completed|commit' plans/projects/demo/tasks/fix-login.md
status: done
completed: <date>
commit: 1f0c9a4
$ rdm task update fix-login --status open --no-edit
Updated task 'fix-login' → status: open, priority: medium
$ grep -E 'status|completed|commit' plans/projects/demo/tasks/fix-login.md
status: open
```

## Plans

The status of a plan follows from other documents. No command sets it.

| Status | When |
|---|---|
| `draft` | The plan is new |
| `approved` | A review of it was submitted with `approve` |
| `changes-requested` | A review of it was submitted with `request-changes` |
| `superseded` | A later plan was created with `--supersedes` naming it |

The last verdict counts. `comment` changes nothing, and neither does an edit of the plan or the dismissal of a review. A `superseded` plan stays so, whatever later reviews say, also when the plan that replaced it is deleted.

## Reviews and runs

A review is a `draft` until `rdm review submit` gives it a verdict. A `submitted` one ends as `addressed`, when no comment is open, or as `dismissed`. A draft can be dismissed too. Neither of the two last states can be left. The same holds for a [run](run-file.md#completeness) that was closed.

## Refusals

| Message | Cause | Exit |
|---|---|---|
| `invalid value '<status>' for '--status <STATUS>' …` | There is no such status | 2 |
| `commit can only be used with status done or wont-fix` | `--commit` is given for a phase with another status, or with none | 1 |
| `refusing to mark <item> reviewed: …` | The project requires a review, and something is missing | 1 |
| `… can only be used with status reviewed …` | `--override-gate` is given with another status, or with none | 1 |
| `… has nothing to bypass …` | `--override-gate` is given, and the project requires no review | 1 |
| `review '<id>' cannot move from <state> to <state>` | The review has ended | 1 |
