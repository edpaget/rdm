# Events

An extension can be asked about every document that rdm writes, and told what was written. So it can enforce a rule, such as that a task may not be closed without an estimate, or pass on a change to somewhere else.

It [subscribes](manifest.md#a-subscription) in its manifest, for each event with the kinds of document that it wants to hear about.

## The four events

| Event | When | Can refuse |
|---|---|---|
| `pre-write` | Before one document is written | Yes |
| `validate` | Once, when the operation has ended, for all documents that it changed, before they are written to disk | Yes |
| `post-write` | Once, after they are written to disk | No |
| `post-commit` | After `repo.commit` has made a commit, for the documents in it. That is the operation behind `rdm commit`. The commits of a server with [`--autocommit`](../server/staging.md#--autocommit) do not send it | No |

Use `validate` for a rule. `pre-write` sees one document in the middle of an operation, while others may still be missing.

## What is sent

```python
manifest["subscriptions"] = [{"event": "validate", "kinds": ["task"], "detail": "full"}]

def event(params):
    for change in params["event"]["changes"]:
        delta = change["delta"]
        if "status" in delta["changed_fields"] and "status: done" in delta.get("new", ""):
            return {"refuse": [{"doc": "task/" + change["id"], "message": "close it with acme"}]}
    return "accept"

methods["event"] = event
```

`params` has `event` and [`deadline_ms`](deadlines.md). The event holds:

| Member | Value |
|---|---|
| `event` | The name of the event |
| `operation` | The outermost operation. For a change through an address of the server it is that of the [route](routes.md), such as `web.task-update`, and not the `task.update` that it calls. So look at the changes, not at this name. Not there for `post-commit` |
| `context` | The [call context](call-context.md) |
| `changes` | The changed documents of the subscribed kinds, sorted by path. There is at least one |
| `commit` | The id of the commit. Only there for `post-commit` |

A change has `kind`, `id`, `project`, `layout` and `path`. Except for `post-commit`, it has a `delta` too:

| Member | Value |
|---|---|
| `action` | `created`, `modified` or `deleted` |
| `changed_fields` | The keys of the frontmatter that were added, changed or removed |
| `body_changed` | Whether the body is another one |
| `old`, `new` | The whole text before and after. Only there with `"detail": "full"`, and only the one that exists |

While it handles an event, an extension can read documents and call operations that only read. It cannot write.

## The answer

It is the text `"accept"`, or an object with one or more reasons: `{"refuse": [{"message": "…"}]}`. A reason can name the document in `doc`.

```console
$ rdm task update fix-login --status done --no-edit
error: operation `task.update` was refused on `validate`; every write was discarded
  - extension `acme` on `validate` refused it: task/fix-login: close it with acme
# exit 1
```

- **Every subscriber is asked,** in the order of [registration](registration.md#order), and the message has the reasons of all. Nothing is written if one refuses.
- **After a refusal at `pre-write`** the operation cannot write any more, and fails at the end even if it goes on.
- **A refusal at `post-write` or `post-commit`** changes nothing. It is printed as a warning, and by a server only in its own output.

## Who is not asked

- **An extension is not sent `pre-write` for writes of its own operation,** nor for those of operations that it called. `validate` and `post-write` come after its operation has ended, and are sent to it too.
- **Some changes raise no event,** among them edits by hand, a merge, and changes to `project.md` and `rdm.toml`. [What no extension sees](required-extensions.md#what-no-extension-sees) lists them.
- **An extension that rdm had to leave out** is not asked. A command that writes then warns, and goes on. To have it refused instead, let the plan repo [require](required-extensions.md) the extension.

A subscriber that runs an `rdm` command which writes is asked about that change as well, in a new process. Take care that this ends.

## When a subscriber fails

An error, a wrong answer, a crash or [ten seconds](deadlines.md#the-limits) without an answer all count as a refusal at `pre-write` and `validate`. So a broken check stops writes, and does not let them through. At `post-write` and `post-commit` each is a warning.

| In the message | Cause |
|---|---|
| `refused it: …` | It answered with reasons |
| `refused it, giving no reason` | The list of reasons was empty |
| `failed: …` | It answered with an error, or with something that is no answer |
| `crashed: …` | It ended before it answered |
| `answered after … past its … deadline` | It took too long. It is stopped |
| `is unavailable …` | It crashed earlier in the same command |

The error has the code `host.refused` and the class `refused`.
