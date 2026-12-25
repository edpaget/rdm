# Messages

These are the five requests that rdm sends to an extension. A program has to answer `initialize`, and the others if its manifest declares something that needs them.

| Method | When | It may ask rdm |
|---|---|---|
| `initialize` | Once, when the program has started | No |
| `op/call` | To run an operation, also one behind a [route](routes.md) or a [slot](pages.md#slots) | Yes |
| `event` | To check or report a change that it [subscribes](events.md) to | Yes, but not write |
| `op/render` | To print an output, if the operation declares `renders` | No |
| `op/view` | To describe an output, if the operation declares `view` | No |

Each can also be answered with an [error](errors.md#an-error). [Lines](protocol.md#lines) has what goes around `params` and `result`. In the blocks below each message is one line when it is sent, and `…` stands for what is left out.

## `initialize`

| In `params` | Value |
|---|---|
| `api` | The version of the [API](manifest.md#api-versions) that this rdm has |

The `result` has one member, `manifest`, with the [manifest](manifest.md).

```text exchange
→ {"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"api": "…"}}
← {"jsonrpc": "2.0", "id": 1, "result": {"manifest": {"name": "acme", "version": "1.0.0", "…": "…"}}}
```

## `op/call`

| In `params` | Value |
|---|---|
| `op` | The name of the operation |
| `input` | Its input, which fits the [schema](schemas.md) |
| `context` | The [call context](call-context.md) |
| `deadline_ms` | How many milliseconds it has. See [Deadlines](deadlines.md) |

The `result` is the output itself, any JSON value that fits the schema. Beside `result`, not in it, the answer can have `warnings`, a list of `code` and `message`. [Warnings](operations.md#warnings) shows such an answer, and [the protocol](protocol.md#an-exchange) shows a whole exchange.

## `event`

| In `params` | Value |
|---|---|
| `event` | The [event](events.md#what-is-sent) |
| `deadline_ms` | As above |

The `result` is `"accept"`, or an object with [reasons for a refusal](events.md#the-answer).

```text exchange
→ {"jsonrpc": "2.0", "id": 2, "method": "event", "params": {
     "event": {"event": "validate", "operation": "task.update", "context": {"…": "…"},
               "changes": [{"project": "demo", "kind": "task", "id": "fix-login", "…": "…"}]},
     "deadline_ms": "…"}}
← {"jsonrpc": "2.0", "id": 2, "result": "accept"}
```

## `op/render`

| In `params` | Value |
|---|---|
| `op` | The name of the operation |
| `format` | `human`, `table` or `markdown`: one that the operation declares |
| `output` | What `op/call` returned |
| `deadline_ms` | As above |

The `result` has `text`, which is printed as it is. [Output](output.md#its-own-text) says when this is asked.

```text exchange
→ {"jsonrpc": "2.0", "id": 3, "method": "op/render", "params": {"op": "acme.text", "format": "human", "output": {"a": 1}, "deadline_ms": "…"}}
← {"jsonrpc": "2.0", "id": 3, "result": {"text": "…"}}
```

## `op/view`

`params` is the same without `format`. The `result` has `view`, an object with the list `blocks`. [Blocks](output.md#blocks) has their forms.

```text exchange
→ {"jsonrpc": "2.0", "id": 3, "method": "op/view", "params": {"op": "acme.viewed", "output": {"a": 1}, "deadline_ms": "…"}}
← {"jsonrpc": "2.0", "id": 3, "result": {"view": {"blocks": [{"block": "heading", "level": 1, "text": "T"}, "…"]}}}
```
