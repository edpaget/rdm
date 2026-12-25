# Kernel operations

The kernel offers five operations that work with documents of every kind, also of those that a later version adds. They only read. All take `project`.

They have no commands of their own. Extensions call them with [`host/call`](document-requests.md#calling-an-operation), people with `rdm op call`, and clients of a server under [`/ops`](../server/operations.md).

## `doc.list`

Lists documents. `kinds`, `tags` and `where` narrow it down: a document has one of the kinds, all of the tags, and in each `field` of `where` the text that it `equals`.

```console
$ rdm op call doc.list --input '{"project": "demo", "where": [{"field": "status", "equals": "open"}]}'
[
  {
    "body": "Lock the account after five wrong passwords.\n",
    "entries": [
      {
        "key": "project",
        "text": "project: demo",
        "value": "demo"
      },
…
    "id": "fix-login",
    "kind": "task",
    "path": "projects/demo/tasks/fix-login.md",
    "tags": []
  }
]
```

`entries` are the lines of the frontmatter. `text` is what the file has, and `value` the value, or `null` if it is more than one, such as a list. [Contributed fields](contributed-fields.md#reading) are added as `contributed`.

## `doc.get`

Takes `kind` and `id`, and gives one such object, or `null`. With `at` it is the document at that git revision.

## `doc.history`

Takes `kind` and `id`, and lists the commits that changed the document, newest first.

| Member | Value |
|---|---|
| `kind`, `id` | As given |
| `path` | Where the document is now, or `null` if it was deleted |
| `uncommitted` | Whether it is now different from what is committed |
| `revisions` | The commits |
| `next` | What to give as `before` to get older ones, or `null` |

Each of `revisions` has:

| Member | Value |
|---|---|
| `sha`, `committed_at`, `summary` | The commit |
| `path` | Where the document was after it, or `null` if the commit deleted it |
| `moved_from` | Where it was before, if the commit moved it, for example to the archive |
| `diff` | What changed since the entry below it. The oldest one has the whole document as added |
| `problem` | Why `doc.get` cannot read this revision, if it cannot |

- An answer has at most 20 commits, and fewer if their diffs are larger than 1 MiB together, but at least one.
- The result is `null` if there is no such document and never was one. A document that was never committed has no `revisions`.
- A file that somebody renamed by hand begins a new history.
- Where two branches were merged, their commits follow each other in one list. The diff between two of them can then show changes of both.

## `edge.list`

Lists [edges](values.md#an-edge). `source_kind`, `target_kind`, `rel` and `field` narrow it down, and so do `from` and `to`, which are names of documents. In the answer `target` is the link as a text, and `locator` has no `segments`.

```console
$ rdm task create slow-login --title "Slow login" --body "See [the lock](rdm:task/fix-login)." --no-edit
…
$ rdm op call edge.list --input '{"project": "demo", "to": "task/fix-login"}'
[
  {
    "locator": {
      "end": 34,
      "in": "body",
      "start": 4
    },
    "rel": "links-to",
    "source": "task/slow-login",
    "target": "rdm:task/fix-login"
  }
]
```

## `doc.tags`

Counts [tags](../plan-data/tags.md): a list of `tag`, `count`, and `kinds`, an object with the number for each kind. `kinds` in the input limits it to some.

## Refusals

| Message | Class | Cause |
|---|---|---|
| `<kind>/<id> is not a document reference …` | `invalid-input` | No such kind, or an id of another form |
| `revision <rev> is not known to the store` | `not-found` | `at` names nothing |
| `<commit> is no commit of the history of <document> …` | `invalid-input` | `before` takes only what `next` had |
| `the store has no history available …` | `not-found` | `doc.history` or `at`, in a plan repo without git or with an rdm that was built without git. Also `doc.history`, in a plan repo without a commit |

`doc.list`, `edge.list` and `doc.tags` give an empty list for an unknown project, and for an unknown kind in `kinds`, `source_kind` or `target_kind`. A wrong name in `from` or `to` is refused.
