# Tasks

The addresses of tasks. [Item fields](item-fields.md) says what an answer holds.

## Routes

| Method | Address | Level | Does |
|---|---|---|---|
| `GET` | `/projects/{project}/tasks` | read | Lists tasks |
| `POST` | `/projects/{project}/tasks` | write | Creates one |
| `GET` | `/projects/{project}/tasks/{task}` | read | One task |
| `PATCH` | `/projects/{project}/tasks/{task}` | write | Changes it |
| `POST` | `/projects/{project}/tasks/{task}/promote` | write | Makes a roadmap of it |

A new task takes `slug` and `title`, and optionally `priority`, `tags` and `body`.

```console
$ curl -s -i -X POST http://127.0.0.1:8400/projects/demo/tasks -H 'Accept: application/json' -H 'Content-Type: application/json' -d '{"slug": "slow-login", "title": "Slow login"}' | grep -iE '^(HTTP|location)'
HTTP/1.1 201 Created
location: /projects/demo/tasks/slow-login
```

## Filters

| In the query | Shows |
|---|---|
| Nothing | Tasks that are neither `done` nor `wont-fix` |
| `status=<status>` | Those with this status. `all` shows every task |
| `show_completed=true` | Every task. It has no effect beside `status` |
| `priority=<priority>` | Those with this priority |
| `tag=<tag>` | Those with [this tag](item-fields.md#tags) |

With several filters, a task has to fit all.

## Changing a task

A `PATCH` takes `status`, `priority`, `tags`, `body`, `clear_body` and [`override_gate`](item-fields.md#who-makes-a-change). What it does not name stays as it is. To change the title, call the operation [`task.update`](operations.md). [Statuses](../plan-data/statuses.md#tasks) has the values, and what a change of the status does besides.

```console
$ curl -s -X PATCH http://127.0.0.1:8400/projects/demo/tasks/fix-login -H 'Accept: application/json' -H 'Content-Type: application/json' -d '{"status": "in-progress", "priority": "high"}' | jq -c '[.status, .priority]'
["in-progress","high"]
```

## Promoting

`POST …/promote` takes `roadmap_slug`, and does what `rdm promote --roadmap-slug` does: a new roadmap has the task as its phase, and the task is gone. The answer has the roadmap, and `Location` leads to it. To add a task to a roadmap that there is already, call the operation [`roadmap.promote`](operations.md) with `project`, `task_slug` and `into`, the roadmap. The task then stays, is `done`, and names the new phase.

## Refusals

| Status | Message | Cause |
|---|---|---|
| 404 | `project not found: <project> …`, `task not found: <task>` | There is none |
| 409 | `'<slug>' already exists …` | The name of the new task or roadmap is taken |
| 400 | `… expected one of …` | A status or priority has another value |
| 422 | ``… missing field `title` …`` | A required property is missing |

[Item fields](item-fields.md#refusals) has those of tags, texts and `override_gate`.
