# Extensions

An extension adds operations to rdm: commands, checks on what is written, and web pages. It is a program in any language that reads and writes lines of JSON. The [built-in features](../architecture/built-in-extensions.md) of rdm use the same contract.

An extension says in its manifest what it offers. rdm starts it when that is needed, sends it a request, and prints or serves the answer. While it works on a request, the extension can ask rdm for documents and call other operations.

To write one, start with the [example](#the-example-extension) below, and read [Manifest](manifest.md) and [Operations](operations.md).

## The contract

| Page | Covers |
|---|---|
| [Manifest](manifest.md) | What an extension says of itself, and the versions of the API |
| [Registration](registration.md) | Which extensions rdm takes, and why one is refused |
| [Operations](operations.md) | What an operation is, and how it is called |
| [Schemas](schemas.md) | How input and output are described |
| [Output](output.md) | How a result is printed |
| [Command hints](command-hints.md) | How an operation shapes its command |
| [Generated commands](generated-commands.md) | Which commands rdm makes from operations |
| [Contributed fields](contributed-fields.md) | Adding fields to documents of another extension |
| [Changesets](changesets.md) | What is written when an operation ends, and what undoes it |
| [Events](events.md) | Checking and following what others write |
| [Call context](call-context.md) | What a call knows beside its input |
| [Errors](errors.md) | How an extension fails, and which errors it meets |

## What an extension asks for

| Page | Covers |
|---|---|
| [Document requests](document-requests.md) | Reading and writing documents, their links and tags, and calling other operations |
| [Repository requests](repository-requests.md) | Reading the source code, worktrees and other files of the plan repo |
| [Kernel operations](kernel-operations.md) | `doc.list`, `doc.get`, `doc.history`, `doc.tags` and `edge.list`, which work with every kind of document |
| [Host operations](host-operations.md) | Committing, discarding and syncing, which an extension cannot call |

## Programs

| Page | Covers |
|---|---|
| [Protocol](protocol.md) | The process, the form of a line, and which rules end it |
| [Messages](messages.md) | The five requests that rdm sends |
| [Values](values.md) | The forms of documents, links, kinds and files in messages |
| [Deadlines](deadlines.md) | How long an extension has, and what happens then |
| [Trust](trust.md) | Which programs rdm starts, and what they may do |
| [Required extensions](required-extensions.md) | Plan repos that rely on one, and which commands ask extensions at all |
| [Shared processes](shared-processes.md) | One program for many requests of a server |

## Web

| Page | Covers |
|---|---|
| [Routes](routes.md) | Answering HTTP requests, and sending files |
| [Pages](pages.md) | Pages of an extension, and places on the pages of rdm that it fills |

## The example extension

The examples of these pages run in the plan repo and with the extension `acme` that this script makes. Each page starts from a fresh copy.

```sh setup
export HOME="$PWD/home" RDM_ROOT="$PWD/plans" RDM_SESSION=example
rdm init --default-project demo
rdm task create fix-login --title "Fix login" --no-edit --body "Lock the account after five wrong passwords."
rdm commit -m "Example plans"

cat > acme <<'END'
#!/usr/bin/env python3
import json, sys

class Failure(Exception):
    """An error to answer with: its code, message and class."""

def send(message):
    print(json.dumps({"jsonrpc": "2.0", **message}), flush=True)

def ask(method, params):
    """Asks rdm for something in the middle of a request, and gives the result."""
    send({"id": 1, "method": method, "params": params})
    line = sys.stdin.readline()
    if not line:
        sys.exit()  # rdm is gone
    reply = json.loads(line)
    if "error" in reply:
        data = reply["error"].get("data", {})
        inner = data.get("error", {})  # of an operation that was called
        code = inner.get("code") or ("host." + data["code"] if data else "acme.bad-request")
        kind = inner.get("class") or classes.get(data.get("code"), "internal")
        raise Failure(code, reply["error"]["message"], kind)
    return reply["result"]

# What to answer for those errors of rdm that the caller can do something about.
classes = {
    "invalid-doc-ref": "invalid-input", "invalid-field": "invalid-input",
    "document-not-found": "not-found", "no-repository": "refused", "write-refused": "refused",
}

def words(input):
    text = ask("host/get", {"project": input["project"], "doc": "task/" + input["task"]})
    if text is None:
        raise Failure("acme.no-task", f"no task `{input['task']}`", "not-found")
    return {"words": len(text.split("---\n", 2)[2].split())}

manifest = {
    "name": "acme", "version": "1.0.0", "api": "^0.1.7",
    "operations": [{
        "name": "acme.words",
        "summary": "Count the words of a task",
        "input": {
            "type": "object",
            "required": ["project", "task"],
            "properties": {"project": {"type": "string"}, "task": {"type": "string"}},
        },
        "output": {"type": "object", "required": ["words"], "properties": {"words": {"type": "integer"}}},
        "mutates": False,
        "hints": {"positional": ["task"], "project": "project"},
    }],
}
operations = {"acme.words": words}
methods = {
    "initialize": lambda params: {"manifest": manifest},
    "op/call": lambda params: operations[params["op"]](params["input"]),
}

for line in sys.stdin:
    request = json.loads(line)
    answer = {"id": request["id"]}
    try:
        answer["result"] = methods[request["method"]](request["params"])
    except Failure as failure:
        code, message, kind = failure.args
        error = {"code": code, "message": message, "class": kind}
        answer["error"] = {"code": -32001, "message": message, "data": error}
    send(answer)
END
chmod +x acme
rdm ext trust acme --path acme
```

The operation `acme.words` is now a command:

```console
$ rdm acme words fix-login
words: 7
```

## How examples are written

- **A `python` block is a part of `acme`.** Put it above the last loop, the line `for line in sys.stdin:`. A page with several of them builds on the earlier ones. If it uses something that came [after `0.1.7`](manifest.md#api-versions), raise `api` too.
- **A `text exchange` block shows messages** between rdm and an extension. One that rdm sends begins with `→`, one that the extension sends with `←`. A message is sent as one line, and is broken here only for reading. `…` stands for something left out: a text, a value, the rest of a list, or as `"…": "…"` further members.
