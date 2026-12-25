# Documents

Every kind of document can be read at addresses of one form, also a plan, a review or a run, which have no page of their own.

## Routes

| Method | Address | Level | Does |
|---|---|---|---|
| `GET` | `/projects/{project}/docs` | read | Lists the kinds |
| `GET` | `/projects/{project}/docs/{kind}` | read | Lists the documents of a kind |
| `GET` | `/projects/{project}/docs/{kind}/{id}` | read | One document |

- `{id}` can have a `/`: a phase is `/projects/demo/docs/phase/auth/design`.
- `?at=<rev>` gives the document as it was at that revision of the plan repo.
- `?view=history` lists [the commits that changed it](document-history.md).

```console
$ curl -s http://127.0.0.1:8400/projects/demo/docs/task/fix-login -H 'Accept: application/json' | jq -c '[.path, .entries[2]]'
["projects/demo/tasks/fix-login.md",{"key":"status","text":"status: open","value":"open"}]
```

## Representations

| Format | A document is |
|---|---|
| `application/json` | What [`doc.get`](../extensions/kernel-operations.md#docget) returns. A list is an array of these |
| `application/hal+json` | The same with links. A list has the documents in `_embedded.docs` |
| `text/html` | A page with the title, a table of the fields, the text, the documents that link to it, and links to its history and its canonical page |

These are the links in HAL:

| Link | Leads to |
|---|---|
| `project` | The list of kinds |
| `collection` | The documents of the same kind |
| `canonical` | The [canonical page](#canonical-pages), if it is another one |
| `rdm:link` | Each document, or place in the source code, that the document links to |
| `rdm:backlink` | Each document that links to it |
| `rdm:history` | Its history, if the plan repo has one |
| `rdm:kind` | In the list of kinds, each of them |

## Canonical pages

Links lead to the canonical page of a document. For a roadmap, a phase and a task that is its [own page](roadmaps.md), and for a place in the source code its [annotations](annotations.md). An extension can [bring one](../extensions/routes.md#links-to-documents) for another kind. A document without one has its page here.

## Refusals

| Status | Message | Cause |
|---|---|---|
| 400 | `` `<kind>/<id>` is not a document reference … `` | An id of this kind has another form, such as `<roadmap>/<phase>` for a phase |
| 404 | ``no kind of document named `<kind>` …`` | There is no such kind. The message lists those there are |
| 404 | ``no <kind> `<id>` in project `<project>` `` | There is no such document, now or `at` the revision |
| 404 | `revision '<rev>' is not known to the store` | `at` names no revision, or the plan repo has no commits |

A project that does not exist has every kind, and no documents.
