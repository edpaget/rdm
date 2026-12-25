# Document requests

With these requests an extension reads and writes the documents of the plan repo, and calls the operations of others. It can send them while it answers `op/call` or `event`. [Nested requests](protocol.md#nested-requests) says how.

This operation lists the tasks that nobody has given a priority of `high`:

```python
manifest["operations"].append({
    "name": "acme.later",
    "summary": "List open tasks that can wait",
    "input": {
        "type": "object",
        "required": ["project"],
        "properties": {"project": {"type": "string"}},
    },
    "output": {"type": "array", "items": {"type": "string"}},
    "hints": {"project": "project"},
})

def later(input):
    found = ask("host/list", {"query": {
        "project": input["project"], "kinds": ["task"], "fields": [{"field": "status", "equals": "open"}]}})
    return [task["doc"] for task in found if "\npriority: high\n" not in task["text"]]

operations["acme.later"] = later
```

```console
$ rdm acme later
task/fix-login
```

## Documents

`doc` is the [name of a document](values.md#a-document-and-its-name), such as `task/fix-login`. A document is its whole text, with the frontmatter.

| Method | `params` | `result` |
|---|---|---|
| `host/list` | `query`: an object with `project`, and optionally `kinds`, `tags` and `fields` | A list of `doc`, `path`, `tags` and `text` |
| `host/get` | `project`, `doc`, optionally `at`: a git revision | The document, or `null` if it does not exist |
| `host/put` | `project`, `doc`, `content` | `null` |
| `host/delete` | `project`, `doc` | `null` |
| `host/relocate` | `project`, `doc`, `to_layout` | `null` |
| `host/kinds` | `{}` | The [kinds of documents](values.md#the-kinds) |
| `host/contributed` | `kind`, `content`: a document that you have read | Its [contributed fields](contributed-fields.md#reading) |

- **`host/list` finds what fits all conditions:** one of `kinds`, every one of `tags`, and every entry of `fields`, each with a `field` and the text that it `equals`. The value is compared as YAML reads it, so `status: "open"` equals `open`. A field that is missing, empty or a list equals nothing. An unknown project or kind has no documents.
- **[`doc.list`](kernel-operations.md#doclist) finds the same documents,** and gives the value of each entry of the frontmatter. Call it if you need the values, and use `host/list` if the text is enough.
- **Archived documents are left out** of this list, and of edges and tags. `host/get` finds them.
- **A document that rdm cannot read** makes the whole list fail, with the code `kernel`.
- **To find out whether a project exists,** [call](#calling-an-operation) `project.show` with its `name`. It fails with the class `not-found` if there is none.
- **`host/put` makes the document, or replaces it.** Read it first and change only what you mean to, so that the rest keeps its text. Only the frontmatter lines and [contributed fields](contributed-fields.md) are checked, but not whether the project exists or a status makes sense. For a task, a phase or a roadmap call the operation, such as `task.update`: it knows [what is allowed](../plan-data/frontmatter.md), such as which [statuses](../plan-data/statuses.md#tasks) there are.
- **`host/relocate` moves a document** to another [place of its kind](values.md#the-kinds), as `archive` does with a roadmap.

There is a second set for files of the plan repo that are no documents: see [Paths of the plan repo](repository-requests.md#paths-of-the-plan-repo).

## Edges and tags

| Method | `params` | `result` |
|---|---|---|
| `host/edges` | `project`, optionally `from` and `to`: names of documents, and `filter` | A list of [edges](values.md#an-edge) |
| `host/tag-counts` | `project`, optionally `kinds` | A list of `tag`, `count`, and `by_kind`: pairs of a kind and its number |

`filter` can have `source_kinds`, `target_kinds`, `rels` and `fields`, each a list. An edge has to fit all that are given, and one value of each. An empty list limits nothing, here and in `kinds`.

## Last changes

`host/last-changes` says which commit changed documents last. It takes `project` and `docs`, a list of names, so that one request is enough for a whole list.

| `state` | Meaning |
|---|---|
| `known` | `docs` has the answers, in the order asked |
| `reading` | rdm is reading the history: when it is asked first, and again after a commit was amended or the branch was reset. Ask again later |
| `not-indexed` | Nobody keeps the history. That is so for every command, and for a server that was built without git or whose plan repo is no git repository |

An answer has `uncommitted`: whether the document is now different from what is committed. It has `commit`, with `sha`, `committed_at` and `summary`, if there is one.

- If the history cannot be read, the request fails once with that error, and the next one starts again.
- The last change is the commit that `git log` lists first for the file. A merge counts only if it differs from each of its parents.
- A document that was moved to the archive has one history over both places. The move is a change.
- For a deleted document it is the commit that deleted it. A file that was renamed by hand begins anew.

## Calling an operation

`host/call` runs an operation of another extension, or one of the [kernel](kernel-operations.md). It takes `op` and `input`, and its result is the output of the operation. `acme.close` in [Operations](operations.md#declaring-one) is an example.

- What it writes [belongs to the same change](changesets.md#nested-calls).
- Its warnings go to the user, and are not in the answer.
- An extension cannot be called while it waits for an answer, whether it called itself or was called by the one that it is waiting for. Put what two operations share in a function.

## Fragments of a page

`host/fragments` is for an extension that shows a page with [slots](pages.md#slots) that others fill. It takes `query`:

| In `query` | Value |
|---|---|
| `slot` | The name of the slot. The only one that has to be there |
| `project` | The project of the page |
| `doc` | The document that the page shows |
| `at` | The revision that it shows |
| `docs` | For `search.result`, the documents found |

The `result` is a list with an entry for each extension that has something to show. It has the name as `extension`, and one of these:

| Member | Value |
|---|---|
| `html` | The markup |
| `docs` | For `search.result`, an object with the markup for each document |
| `failed` | `kind` and `message`. The kind is `deadline`, `busy`, `crashed`, `unavailable`, `failed`, or `time-spent` if it was not asked for lack of [time](deadlines.md#parts-of-a-page) |

The caller itself, and extensions that wait for it, are left out. The list is empty for a command, while an event is handled, and inside another slot.

## Calls that are refused

The [codes](errors.md#codes-of-the-host) are without `host.`:

| Code | Cause |
|---|---|
| `invalid-doc-ref` | There is no such kind, or the name does not fit it |
| `document-not-found` | The document to delete or move does not exist |
| `unknown-layout` | The kind has no such place |
| `reentrant` | The called operation belongs to an extension that waits for an answer |
| `top-level-only` | The operation is one of the [host's own](host-operations.md), such as `repo.commit` |
| `call-not-served` | On a server: the operation acts on the server's computer, needs a [higher level](call-context.md#entries) than the request has, or a [part of a page](deadlines.md#parts-of-a-page) has no time left |
| `write-in-event` | A write, or a call of an operation that writes, while an event is handled |
| `write-in-fragment` | The same while a slot is filled |

None of these spoils the operation. An extension can handle them and go on.

A name without `/`, and a document without its frontmatter lines, have no code: the [number](errors.md#codes-of-the-host) is `-32602`. Check a name that a user gave before you send it.

A write without `mutates` is not refused at once: [the whole operation fails](changesets.md#what-undoes-it-all). If the request to the server has no right to write either, the answer is 403.
