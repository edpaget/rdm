# Task file

`projects/<project>/tasks/<task>.md` holds a task: a piece of work that belongs to no roadmap. `rdm task create <task>` writes it. Its body is free text.

## Example

```markdown projects/demo/tasks/slow-search.md
---
project: demo
title: Search takes ten seconds
status: wont-fix
priority: high
created: 2026-03-14
tags:
- search
completed: 2026-03-20
close_reason: replaced by the new index
---

Seen with more than 10,000 orders.
```

```console
$ rdm task show slow-search
# Search takes ten seconds
Slug: slow-search
Status: wont-fix
Priority: high
Created: 2026-03-14
Completed: 2026-03-20
Close reason: replaced by the new index
Tags: search
Seen with more than 10,000 orders.
```

## Fields

| Field | Required | Values | Meaning |
|---|---|---|---|
| `project` | Yes | Text | The slug of the project |
| `title` | Yes | Text | The title people read |
| `status` | Yes | `open`, `in-progress`, `needs-review`, `reviewed`, `done`, `blocked`, `wont-fix` | See [statuses](statuses.md). A new task is `open` |
| `priority` | Yes | `low`, `medium`, `high`, `critical` | How important it is. A new task is `medium` unless `--priority` says otherwise |
| `created` | Yes | A date | When it was created |
| `tags` | No | A list of text | Its [tags](tags.md) |
| `fingerprints` | No | A list of text | The deviations it stands for. See [Fingerprints](#fingerprints) |
| `completed` | No | A date | When it became `done` or `wont-fix` |
| `commit` | No | A git commit | The source commit that completed it, from `--commit` |
| `review_sha` | No | A git commit | The source commit to review, recorded with `needs-review` |
| `review_branch` | No | A branch | The branch of that commit |
| `started_head` | No | A full git commit | Where the work on it began. `--start-commit` sets it once |
| `close_reason` | No | Text | Why it is or was blocked or closed, from `--reason` |
| `gate_override` | No | A mapping | A recorded bypass of the `reviewed` gate, [as in a phase](phase-file.md#gate-override) |
| `worktrees_landed` | No | `<commit>..<commit>` | What landed with its branch: the main branch before, and after. This field and the next two are [the record of the landing](../review/landing.md#the-record), written by `rdm worktree land-record`. They describe the last one, and hold while `commit` is the second commit here |
| `worktrees_approved_by` | No | A review | The review that approved what landed |
| `worktrees_reviewed` | No | A list of `<review> <commit>..<commit>` | Each approving review of the task, and the commits it read |

## Fingerprints

A task can stand for places in the source that deviate from a standard. `fingerprints` names each of them, so that a deviation found again is recognized, by [a review of a change](../lane/old-violations.md) or by [a sweep](../lane/sweep.md). To rdm a fingerprint is opaque text: two are the same only when every character is, letter case and spaces included. Shown as text or markdown, a control character in it, and one that changes the direction of text, is written as an escape such as `\u{1b}`; the file and the JSON output keep it as it is.

### The fingerprint of a deviation

It is `<rule-anchor>:<path>:<symbol>`: the anchor of the rule, the file's path from the root of the source repository, and the place in the file.

- **`<symbol>` is the name of the innermost named item that encloses the quoted code,** as the source writes it. It is qualified by the types, traits and functions around it, joined as the language joins them.
- **Enclosing modules are left out,** because the path already says which file it is.
- **In a trait implementation the type qualifies the name,** and not the trait.
- **In a markdown file it is the nearest heading above.**
- **It is empty when nothing named encloses the code.** The fingerprint then stands for the whole file.

A line number or a description is never part of a fingerprint, so it survives edits.

| The quoted code is in | Fingerprint |
|---|---|
| The method `commit` of `Store` | `RULE-1:src/store.rs:Store::commit` |
| The method `fmt` in `impl Display for Store` | `RULE-1:src/store.rs:Store::fmt` |
| The function `visit` inside the function `walk` | `RULE-1:src/tree.rs:walk::visit` |
| The text under the heading `Set up` | `RULE-2:docs/guide.md:Set up` |
| No named item | `RULE-1:src/lib.rs:` |

### Known fingerprints

A fingerprint is known when a task of the project that is not `done` carries it.

| Status of the task | What it says of its deviations |
|---|---|
| `wont-fix` | They are dismissed, and stay known for good |
| `done` | They were fixed. One that is found again has come back, and is not known |
| Any other | They are filed, and wait for their task |

`rdm task list --status all --format json` gives the `status` of each task, and its `fingerprints` if it has any.

### Filing a deviation once

`rdm task create --fingerprint <key>` creates a task only when none of the given fingerprints is known. The flag can be repeated, and a fingerprint given twice counts once. The task that is created carries all of them.

```console
$ rdm task create store-io --title "Store errors are lost" --fingerprint "RULE-1:src/store.rs:Store::commit" --no-edit
Created task 'store-io' in project 'demo'.
…
$ rdm task create store-errors --fingerprint "RULE-1:src/store.rs:Store::commit" --fingerprint "RULE-1:src/store.rs:Store::fmt" --no-edit
No task created in project 'demo'. These tasks carry a given fingerprint:

store-io (open): RULE-1:src/store.rs:Store::commit

Known: RULE-1:src/store.rs:Store::commit
Unknown: RULE-1:src/store.rs:Store::fmt
```

- **When one is known, nothing is written,** and the exit status is 0. Each task that makes one known is reported with those it carries. The unknown ones are named, and added to no task.
- **When only `done` tasks carry one, a task is created,** and the `done` ones are named as earlier tasks.
- **Fingerprints are looked up before the slug is checked,** so the same command run again succeeds again.
- **Every task of the project is read.** One that cannot be read fails the command, since it could be the one that carries the fingerprint.

With `--format json`, `outcome` says what happened:

| `outcome` | Other keys |
|---|---|
| `created` | Those of the new task, as `rdm task show` gives them, and `earlier`: the `done` tasks |
| `exists` | `project`, `tasks`, `known` and `unknown` |

An entry of `earlier` or `tasks` has `slug`, `ref`, `title`, `status` and `fingerprints`, which holds only the given ones. Without `--fingerprint` the output is the task alone.

### When a task with fingerprints changes

- **`rdm task update` keeps the list,** whatever else it changes.
- **`rdm task merge` moves the list of an open source to the survivor,** whose status then decides. The survivor's own come first, and none is repeated. A source counts as open when it is neither `done` nor `wont-fix`.
- **A source that was already `wont-fix` keeps its list,** so what was dismissed stays dismissed when the survivor is `done`.
- **A source that was `done` loses its list,** since the merge makes it `wont-fix`. What it fixed stays unknown.
- **`rdm promote` lets the deviations be proposed again.** With `--roadmap-slug` it removes the task and its fingerprints, and with `--into` it makes the task `done`.

## Refusals

| Message | Cause | Exit status |
|---|---|---|
| `a fingerprint is empty — give the text that identifies the deviation, or leave out --fingerprint` | A `--fingerprint` is empty or only spaces. Nothing is written | 1 |
| `'<task>' already exists — choose a different name` | The slug is taken, for example by the `done` task, and no given fingerprint is known | 1 |
