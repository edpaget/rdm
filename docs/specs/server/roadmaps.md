# Roadmaps

The addresses of projects, roadmaps and phases. [Item fields](item-fields.md) says what an answer holds.

## Routes

| Method | Address | Level | Does |
|---|---|---|---|
| `GET` | `/` | read | The start page, with links to the projects |
| `GET` | `/projects` | read | Lists the projects |
| `POST` | `/projects` | write | Creates one |
| `GET` | `/projects/{project}/roadmaps` | read | Lists roadmaps |
| `POST` | `/projects/{project}/roadmaps` | write | Creates one |
| `GET` | `/projects/{project}/roadmaps/{roadmap}` | read | One roadmap with its phases |
| `PATCH` | `/projects/{project}/roadmaps/{roadmap}` | write | Changes it |
| `GET` | `/projects/{project}/roadmaps/{roadmap}/phases` | read | Lists its phases. A browser is sent to the roadmap |
| `POST` | `/projects/{project}/roadmaps/{roadmap}/phases` | write | Creates one |
| `GET` | `/projects/{project}/roadmaps/{roadmap}/phases/{phase}` | read | One phase |
| `PATCH` | `/projects/{project}/roadmaps/{roadmap}/phases/{phase}` | write | Changes it |

`{phase}` is the [stem or the number](../plan-data/phase-identity.md) of the phase. For the rest, such as a new title, archiving and deleting, there are [operations](operations.md).

## Projects

A new project takes `name` and `title`, both required. The answer has `Location` with its roadmaps.

## Roadmaps

| In the query of a list | Shows |
|---|---|
| `show_completed=true` | Roadmaps with the status `done` too, which are left out otherwise |
| `priority=<priority>` | Those with this priority |
| `tag=<tag>` | Those with [this tag](item-fields.md#tags) |
| `sort=priority` | The highest priority first. `alphabetical` is the default |

A new roadmap takes `slug` and `title`, and optionally `body`, `priority` and `tags`. A change takes `body`, `priority` and `tags`, or `clear_body`, `clear_priority` and `clear_tags` with `true`.

`status` is worked out from the phases: `not-started`, `in-progress` or `done`. The phases are in `_embedded.phases` of one roadmap, without their texts.

```console
$ curl -s -X POST http://127.0.0.1:8400/projects/demo/roadmaps/auth/phases -H 'Accept: application/json' -H 'Content-Type: application/json' -d '{"slug": "build", "title": "Build"}' | jq -r .ref
auth/build
$ curl -s http://127.0.0.1:8400/projects/demo/roadmaps/auth -H 'Accept: application/json' | jq -c '[.progress, ._embedded.phases[].stem]'
["0/2 done","design","build"]
```

## Phases

A list takes `status=<status>` and `tag=<tag>`, and has the texts of the phases.

A new phase takes `slug` and `title`, and optionally `number`, `body` and `tags`. Without `number` it comes last, and with one it goes there and the later ones move up. A change takes `status`, `body`, `tags`, `clear_body`, `clear_tags` and [`override_gate`](item-fields.md#who-makes-a-change).

One phase has `prev_phase` and `next_phase`, if there are any, and the links `prev` and `next`.

```console
$ curl -s -X PATCH http://127.0.0.1:8400/projects/demo/roadmaps/auth/phases/1 -H 'Accept: application/json' -H 'Content-Type: application/json' -d '{"status": "done"}' | jq -c '[.stem, .status]'
["design","done"]
```

## Refusals

| Status | Message | Cause |
|---|---|---|
| 404 | `project not found: <project> …`, `roadmap not found: <roadmap> …`, `phase not found: <phase>` | There is none |
| 409 | `'<slug>' already exists …` | The name is taken |
| 400 | `… expected one of …` | A status, a priority or `sort` has another value |
| 422 | ``… missing field `title` …`` | A required property is missing |

[Item fields](item-fields.md#refusals) has those of tags and texts.
