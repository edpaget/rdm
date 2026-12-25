# The protocol

rdm runs an extension as a program of its own. The two talk in lines of JSON: rdm writes to the program's stdin and reads from its stdout. The form is that of [JSON-RPC 2.0](https://www.jsonrpc.org/specification).

[Messages](messages.md) has what rdm sends. What the extension can ask for is under [What an extension asks for](README.md#what-an-extension-asks-for).

## The process

- **It is started only if the user [trusts](trust.md) it,** without arguments, in the directory and with the environment that rdm has. A server starts it in the server's directory.
- **It is started when it is needed.** That is at its first operation or event, or when rdm [does not have its manifest](#the-manifest-cache) yet.
- **There is one process at a time.** For a command it lives as long as the command. A [server](shared-processes.md) keeps it for many requests.
- **stdout is for messages only.** Anything else that is printed there ends the call. Write diagnostics to stderr, which the user sees.
- **The end of stdin means that it is over.** The program should then exit. rdm stops it after a second.

Keep nothing in memory that matters. The next command starts a new process, and rdm may stop one at any time.

## Lines

- Each message is one JSON object on one line, in UTF-8. Write a line completely and flush it.
- A request has `jsonrpc`, `id`, `method` and `params`. An answer has `jsonrpc`, the `id` of its request, and either `result` or [`error`](errors.md#an-error).
- `jsonrpc` is always `"2.0"`. `params` is an object, and `{}` for a method that needs nothing.
- `id` is a whole number from 0 on. Each side counts its own requests, so both can use the same number. An extension waits for each answer before it asks again, and can therefore use one number for all its requests, as the example does. Messages without an `id` do not exist here.
- What `params` and `result` hold for each method is in [Messages](messages.md), [Document requests](document-requests.md) and [Repository requests](repository-requests.md). [Values](values.md) has what several of them share.
- Ignore members that you do not know. A later rdm may send more. rdm ignores unknown ones too, but for two answers: that of an [event](events.md#the-answer) and that for a [slot](pages.md#slots). Beside what they can have, another member is an error.

## An exchange

`rdm acme words fix-login` runs the operation of the [example](README.md#the-example-extension). A line with `→` comes from rdm, and one with `←` from the extension. Each is one line when it is sent, and `…` stands for what is left out.

```text exchange
→ {"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"api": "…"}}
← {"jsonrpc": "2.0", "id": 1, "result": {"manifest": {"name": "acme", "…": "…"}}}
→ {"jsonrpc": "2.0", "id": 2, "method": "op/call", "params": {
     "op": "acme.words",
     "input": {"project": "demo", "task": "fix-login"},
     "context": {"actor": "alex", "…": "…"},
     "deadline_ms": 60000}}
← {"jsonrpc": "2.0", "id": 1, "method": "host/get", "params": {"project": "demo", "doc": "task/fix-login"}}
→ {"jsonrpc": "2.0", "id": 1, "result": "---\nproject: demo\ntitle: Fix login\n…\n---\n\nLock the account after five wrong passwords.\n"}
← {"jsonrpc": "2.0", "id": 2, "result": {"words": 7}}
```

## Nested requests

While an extension works on `op/call` or `event`, it can ask rdm for something with a `host/…` request. It sends one, and reads the answer before it does anything else. rdm sends nothing in between, so the next line is that answer.

Here `acme` calls an operation of another extension. rdm runs it, with everything that it brings about, and only then answers:

```mermaid
sequenceDiagram
    participant R as rdm
    participant A as acme
    participant T as tasks
    R->>A: op/call acme.close (id 2)
    A->>R: host/call task.update (id 1)
    R->>T: task.update
    T-->>R: the task
    R-->>A: result (id 1)
    A-->>R: result (id 2)
```

`initialize`, `op/render` and `op/view` have to be answered without asking anything.

## The manifest cache

rdm keeps the manifest of a program, so that it does not start it for every command. The file is in `$XDG_CACHE_HOME/rdm/extensions` or `~/.cache/rdm/extensions`, and can be deleted at any time.

It is read again when the program has another path, size or modification time. If only a file that the program loads has changed, touch the program, or run `rdm ext doctor`, which always asks it.

If the program gives another manifest than the kept one when it starts, that call fails, and the next command reads the new one. An extension that could not give a manifest is asked again each time.

## Broken rules

rdm stops a program that breaks a rule. The operation fails with [`host.extension-crashed`](errors.md#codes-of-the-host), nothing is written, and the message says which it was:

| Message | Cause |
|---|---|
| `it wrote <text> on stdout: not JSON …` | Often a `print` for debugging |
| `it wrote <text> on stdout: a message must carry …`, `a message's id must be …` | `jsonrpc` or a whole number as `id` is missing |
| `it answered request <n>, but request <m> (<method>) was awaited` | |
| `it sent request <method>, which is no host/* method` | |
| `it sent request <method> while answering <method>, which takes none` | A request during `initialize`, `op/render` or `op/view` |
| `a response's warnings are malformed …` | [`warnings`](messages.md#opcall) has another form |
| `it exited (<status>) before answering <method>` | It crashed, or ended too early |

A `host/…` method that does not exist, or wrong `params`, is no broken rule: the extension gets an [error](errors.md#codes-of-the-host) and can go on.
