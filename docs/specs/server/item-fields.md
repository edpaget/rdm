# Item fields

[Roadmaps, phases](roadmaps.md) and [tasks](tasks.md) are read and changed in the same way. This page has what holds for all three.

## Fields of an answer

An answer has the fields that `rdm roadmap show`, `rdm phase show` or `rdm task show` print with `--format json`, and these:

| Field | Value | Where |
|---|---|---|
| `last_changed`, `uncommitted` | [When the item last changed](#last-changes) | Items that are read, and the items of a list |
| `_embedded.links` | The documents that its text links to, each as [`rdm link resolve`](../plan-data/link-resolution.md#resolving) describes it | One item that is read |
| `_embedded.backlinks` | The places that link to it, as [`rdm backlinks`](../plan-data/backlinks.md) lists them | One item that is read |

```console
$ curl -s http://127.0.0.1:8400/projects/demo/tasks/fix-login -H 'Accept: application/json' | jq 'del(._embedded)'
{
  "body": "Lock the account after five wrong passwords.\n",
  "created": "<date>",
  "kind": "task",
  "last_changed": "<date>",
  "priority": "medium",
  "project": "demo",
  "ref": "task/fix-login",
  "review_ref": "task/fix-login",
  "slug": "fix-login",
  "status": "open",
  "title": "Fix login"
}
```

- **`?at=<rev>`** gives the text as it was at that revision of the plan repo, and `revision` repeats it. The other fields are those of now.
- **The answer to a change** has the item as it is now, without `_embedded` links and without `last_changed`. Read the item again for these.

## Last changes

| The item | `last_changed` | `uncommitted` |
|---|---|---|
| Is as it was committed | The date of [its last commit](../extensions/document-requests.md#last-changes) | Not there |
| Was changed since | The same | `true` |
| Was never committed | Not there | `true` |
| Is not known | Not there | Not there |

The last row is for a plan repo without git, for a server that was built without git, for the moments in which the server reads the history, which are after its start and after a [rewritten history](../extensions/document-requests.md#last-changes), and for a history that cannot be read. No request fails because of that.

- The date is a day in UTC, such as `2026-03-15`.
- A roadmap has the newest date of itself and its phases, and is `uncommitted` when one of them is. A filter by tag does not change that.
- `/ops` says in `warnings` when a history cannot be read: `roadmaps.last-changed-unavailable` or `tasks.last-changed-unavailable`.

## Tags

- **Filtering:** `?tag=<tag>` limits a list of roadmaps, phases or tasks to those with the [tag](../plan-data/tags.md), and the phases in the answer for one roadmap. It takes one tag.
- **Changing:** `tags`, a list, replaces the tags. `[]` removes them all, and so does `"clear_tags": true` for a roadmap or a phase. For a task, `clear_tags` does nothing.

```console
$ curl -s -X PATCH http://127.0.0.1:8400/projects/demo/tasks/fix-login -H 'Accept: application/json' -H 'Content-Type: application/json' -d '{"tags": ["auth"]}' | jq -c .tags
["auth"]
$ curl -s 'http://127.0.0.1:8400/projects/demo/tasks?tag=auth' -H 'Accept: application/json' | jq -r '._embedded.tasks[].slug'
fix-login
```

## Changing the text

`body` replaces the text of an item. `"clear_body": true` empties it. An empty `body` is refused where there is a text, so that a mistake does not delete it.

## Who makes a change

The actor of a request is the user that the [access settings](access-settings.md) name. Without these, it is what the client writes in the header `X-Rdm-Actor`, without the spaces around it. That is only the client's word.

The actor is recorded in two places:

- `override_gate`, in the `PATCH` of a phase or task, sets the status `reviewed` although [the gate](../review/gate-settings.md#the-override) would refuse it. Its text is the reason. Reason, actor and date are kept, and are in the answer as `gate_override`.
- [`review.start`](operations.md) takes the actor as the author of a review when none is given.

`review.list` with `mine` lists the reviews whose author is the actor, and is refused with 400 if there is none.

Every change belongs to [the changeset of the server](staging.md#what-happens-to-a-change), whoever made it.

## Which source repository is read

Some answers need the project's source repository, such as [annotations](annotations.md), the [tour](tour.md) and reviews of a change. The server reads [`source.repo`](../review/source-repository.md#where-rdm-looks) of the project, if it is a local directory. It never uses the directory it was started in, and knows no worktrees. [Source revisions](source-revisions.md) says which commits it reads for a client.

## Refusals

| Status | Message | Cause |
|---|---|---|
| 400 | ``… duplicate field `tag` `` | `?tag=` is given twice |
| 400 | `cannot set both 'tags' and 'clear_tags'`, and the like for `body` and `priority` | Both are given |
| 400 | `` `gate.override` needs an actor … `` | `override_gate` without an actor |
| 400 | `` `gate.override` can only be used with status reviewed … `` | `override_gate` with another status, or without one |
| 400 | `` `override_gate` requires a non-empty reason … `` | Its text is blank |
| 409 | `` `override_gate` has nothing to bypass … `` | The gate is not turned on |
| 409 | `refusing to overwrite non-empty body with an empty value …` | `body` is `""` |
| 404 | `revision '<rev>' is not known to the store`, `the store has no history available …` | `at` names no revision. Or the plan repo has no git, or the server was built without git |

[The gate for `reviewed`](errors.md#the-gate-for-reviewed) has a refusal of its own.
