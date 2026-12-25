# Operations

An operation is one thing that an extension does: it takes JSON and returns JSON. Every operation can be called by its name, by `rdm op call` and by other extensions. Most are also [a command](generated-commands.md).

```console
$ rdm op call acme.words --input '{"project": "demo", "task": "fix-login"}'
{
  "words": 7
}
$ rdm acme words fix-login
words: 7
```

## Declaring one

An operation is an entry of `operations` in the [manifest](manifest.md#an-operation). This adds a second one to `acme`:

```python
manifest["operations"].append({
    "name": "acme.close",
    "summary": "Mark a task as done",
    "input": {
        "type": "object",
        "required": ["project", "task"],
        "properties": {"project": {"type": "string"}, "task": {"type": "string"}},
    },
    "output": {"type": "object"},
    "mutates": True,
    "hints": {"positional": ["task"], "project": "project"},
})

def close(input):
    ask("host/call", {"op": "task.update", "input": {
        "project": input["project"], "slug": input["task"], "status": "done"}})
    return {"closed": input["task"]}

operations["acme.close"] = close
```

```console
$ rdm acme close fix-login
closed: fix-login
$ rdm task list --status all
Slug       Title      Status  Priority
fix-login  Fix login  done    medium
```

## Names

A name is a group and a verb with a dot between them, such as `acme.words`. Both are lowercase letters and digits, start with a letter, and can have parts joined by single hyphens.

The group does not have to be the name of the extension. An operation belongs to the extension that [declares it first](registration.md#names).

## Input and output

- **Input and output are JSON values** that fit the [schemas](schemas.md) of the operation. rdm checks the input before it asks the extension, and the output before anybody gets it. So the extension never sees input that does not fit.
- **`project` is a property like others.** rdm does not add one to the input of `rdm op call`.
- **`mutates` says whether the operation may write.** An operation that does not declare it and writes [fails](changesets.md#what-undoes-it-all).

## Warnings

An operation that succeeds can report problems that it worked around. It puts them beside its result, as [`warnings`](messages.md#opcall) in the answer.

```python
def close_quietly(input):
    result = close(input)
    # `answer` is what the last loop of the example is about to send.
    answer["warnings"] = [{"code": "acme.no-review", "message": "the task was never reviewed"}]
    return result

operations["acme.close"] = close_quietly
```

```text exchange
← {"jsonrpc": "2.0", "id": 2, "result": {"closed": "fix-login"},
   "warnings": [{"code": "acme.no-review", "message": "the task was never reviewed"}]}
```

```console
$ rdm acme close fix-login
warning: the task was never reviewed
closed: fix-login
```

A command prints them to stderr. With `--format json` the output is wrapped instead, but only when there are warnings:

```console
$ rdm acme close fix-login --format json
{
  "output": {
    "closed": "fix-login"
  },
  "warnings": [
    {
      "code": "acme.no-review",
      "message": "the task was never reviewed"
    }
  ]
}
```

- **The caller at the top gets all warnings,** also those of operations that were called on the way. An extension that calls an operation is not told of its warnings.
- **The warnings of an operation that fails are dropped,** even when its caller goes on.
- **While an [event](events.md) is handled or a [part of a page](pages.md) is filled,** warnings are dropped too.

## `rdm op`

| Command | Does |
|---|---|
| `rdm op list` | Lists each operation with its extension, whether it `mutates`, and its summary. Why an extension was refused goes to stderr |
| `rdm op list --format json` | The same with schemas and hints, as `operations`, and the refused extensions as `refused` |
| `rdm op call <operation> --input <json>` | Calls one operation and prints its output as JSON, whatever `--format` says. Without `--input` the input is `{}` |
| `rdm op call … --context <key>=<value>` | Adds an entry to the [call context](call-context.md) |

`rdm op` is not listed by `rdm --help`.

## Refusals

| Message | Cause | Exit |
|---|---|---|
| `no registered extension offers operation …` | No registered extension has it. `rdm op list` says whether one was refused | 1 |
| `invalid input for operation …` | The input does not fit the schema. Each problem is named with its place | 1 |
| `operation <operation> returned output its schema does not allow …` | The extension returned something that does not fit. Nothing is written | 1 |
| `--input is not valid JSON …` | | 1 |

```console
$ rdm op call acme.words
error: invalid input for operation `acme.words` — /project: required property is missing; /task: required property is missing; nothing ran
# exit 1
```

[Errors](errors.md) has those that an operation raises itself, and all others.
