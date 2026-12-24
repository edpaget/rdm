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
| `completed` | No | A date | When it became `done` or `wont-fix` |
| `commit` | No | A git commit | The source commit that completed it, from `--commit` |
| `review_sha` | No | A git commit | The source commit to review, recorded with `needs-review` |
| `review_branch` | No | A branch | The branch of that commit |
| `started_head` | No | A full git commit | Where the work on it began. `--start-commit` sets it once |
| `close_reason` | No | Text | Why it is or was blocked or closed, from `--reason` |
| `gate_override` | No | A mapping | A recorded bypass of the `reviewed` gate, [as in a phase](phase-file.md#gate-override) |
