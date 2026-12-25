# Errors

An extension fails with a message for people, a code for programs, and a class that says whose fault it is. When rdm refuses something that an extension asked for, it [says so with a message and a code](#codes-of-the-host).

## An error

| Member | Value |
|---|---|
| `code` | `<extension>.<what>`, such as `acme.no-task`. Only an error that is [passed on](#passing-an-error-on) keeps the name of somebody else |
| `message` | What is wrong, and what to do about it. It is printed as it is |
| `class` | One of the classes below |

A program answers with it in the member `error`, with the number `-32001`:

```text exchange
← {"jsonrpc": "2.0", "id": 2, "error": {
     "code": -32001,
     "message": "no task `nope`",
     "data": {"code": "acme.no-task", "message": "no task `nope`", "class": "not-found"}}}
```

```console
$ rdm acme words nope
error: no task `nope`
# exit 1
```

A command ends with exit 1 for every class, unless the operation has a [hint](command-hints.md) for something else. Any other error number, or a class that is none of these, is reported as a fault of the extension.

## Classes

The server turns the class into a status:

| Class | Use it when | Status |
|---|---|---|
| `invalid-input` | The caller has to change the input | 400 |
| `not-found` | What the input names is not there | 404 |
| `conflict` | Something else has changed in the meantime, or the name is taken | 409 |
| `refused` | The input is right, but the state of things or a rule does not allow it | 409 |
| `upstream` | Something outside this computer failed, such as a git remote or a service | 502 |
| `internal` | The extension itself is wrong. The server keeps the message to itself | 500 |

## Codes of the host

An answer to a `host/…` request can be an error too. `error.message` says what is wrong, and `error.data.code` which of the codes below it is, without `host.`. The class is not in the answer:

```text exchange
← {"jsonrpc": "2.0", "id": 1, "method": "host/get", "params": {"project": "demo", "doc": "task/a/b"}}
→ {"jsonrpc": "2.0", "id": 1, "error": {
     "code": -32000,
     "message": "`task/a/b` names no document: …",
     "data": {"code": "invalid-doc-ref", "doc": "task/a/b"}}}
```

`data` has [more members](#members-of-data) for most codes. The two that are useful to most programs:

- `extension`: an operation that was called failed. `data.error` is the error of that operation, with its `code`, `message` and `class`.
- `kernel`: reading or writing a file failed. `data.kernel.error` says how, for example `revision-unknown`.

A request that is malformed has no `data`: the number is `-32601` for a method that does not exist, and `-32602` for wrong `params`.

| Code | Class | Cause |
|---|---|---|
| `host.unknown-operation` | `not-found` | [No extension offers the operation](operations.md#refusals) |
| `host.invalid-input` | `invalid-input` | The input does not fit the [schema](schemas.md) of the operation |
| `host.invalid-output` | `internal` | The output does not fit it, or is no [answer of a route](routes.md#the-response) |
| `host.extension` | That of the error inside | An operation that was called failed |
| `host.reentrant` | `refused` | An operation was called whose extension [waits for an answer](document-requests.md#calling-an-operation) |
| `host.top-level-only` | `refused` | A [host operation](host-operations.md#only-at-top-level) was called from an extension |
| `host.call-not-served` | `refused` | The server [does not allow the call](document-requests.md#calls-that-are-refused). Its status is 403 |
| `host.document-not-found` | `not-found` | A document to delete or move does not exist |
| `host.invalid-doc-ref` | `invalid-input` | No kind of document has such a name |
| `host.unknown-layout` | `invalid-input` | The kind has no such layout |
| `host.invalid-field` | `invalid-input` | A [contributed field](contributed-fields.md#refusals) has a wrong value |
| `host.no-repository` | `refused` | The call has [no source repository or no worktrees](repository-requests.md#refusals) |
| `host.no-plan-repo` | `refused` | A host operation needs git, and the plan repo has none |
| `host.unknown-slot` | `invalid-input` | [Fragments](document-requests.md#fragments-of-a-page) were asked for a slot that does not exist |
| `host.kernel` | See [below](#errors-of-a-write) | A file could not be read or written |

These come from a write:

| Code | Class | Cause |
|---|---|---|
| `host.write-refused` | `refused` | An extension refused the document at `pre-write` |
| `host.refused` | `refused` | An extension [refused the change](events.md#the-answer) |
| `host.write-in-event` | `refused` | A write while an [event](events.md) is handled |
| `host.write-in-fragment` | `refused` | A write while a [part of a page](pages.md) is made |
| `host.read-only-operation-wrote` | `internal` | The operation does not declare `mutates` |
| `host.nested-call-failed` | That of the nested error | [A nested call failed after it had written](changesets.md#nested-calls) |

And these say that a program did not work:

| Code | Class | Cause |
|---|---|---|
| `host.extension-crashed` | `internal` | It ended, could not be started again, or [broke a rule of the protocol](protocol.md#broken-rules) |
| `host.deadline-exceeded` | `internal` | It [took too long](deadlines.md) |
| `host.extension-unavailable` | `refused` | It crashed earlier in the same command |
| `host.extension-protocol-error` | `internal` | It answered with an error other than `-32001`, or with a class that does not exist. It comes inside a `host.extension` |
| `host.extension-busy` | `refused` | [Its turn did not come](shared-processes.md#waiting) in time. It comes inside a `host.extension` |

A program that cannot be started when a command begins is left out. Its operations are then `host.unknown-operation`.

## Members of `data`

| Code | Members beside `code` |
|---|---|
| `unknown-operation`, `no-plan-repo`, `top-level-only` | `op` |
| `invalid-input`, `invalid-output` | `op`, and `violations`, a list of `pointer` and `problem` |
| `extension` | `extension`, `op`, `error` |
| `reentrant` | `op`, `extension`, and `stack`, the extensions that wait |
| `call-not-served` | `op`, `reason` |
| `document-not-found`, `invalid-doc-ref` | `doc` |
| `unknown-layout` | `kind`, `layout` |
| `invalid-field` | `doc`, `field`, `extension`, `violations` |
| `no-repository` | `role`, `facet` |
| `unknown-slot` | `slot` |
| `kernel` | `kernel`, with `error` and members of its own |
| `write-refused` | `path`, and `doc` if it is a document |
| `refused` | `op`, `event`, `failures` |
| `write-in-event` | `event` |
| `read-only-operation-wrote` | `op`, `paths` |
| `nested-call-failed` | `op`, `nested`, and `source`, the error of the nested call |
| `extension-crashed` | `extension`, `op`, `message` |
| `deadline-exceeded` | `extension`, `op`, `deadline_ms`, `elapsed_ms` |
| `extension-unavailable` | `extension`, `op` |

## Errors of a write

The class of `host.kernel` depends on `data.kernel.error`:

| Class | Values |
|---|---|
| `not-found` | `revision-unknown`, `body-at-revision-missing`, `history-unavailable` |
| `invalid-input` | `invalid-path`, `invalid-tag`, `invalid-revision-input` |
| `refused` | `write-refused`: a write [by its path](document-requests.md#documents) was refused, for the reason in the message |
| `conflict` | `stale-write`: the file [has changed on disk](../plan-data/commit-and-discard.md#refusals) since it was read. It ends the outermost operation, so an extension cannot catch it |
| `internal` | The others, such as `io` and `git` with a `message`, and `frontmatter-parse` with the `problem`, and with `document`, `line` and `column` if they are known |

## Passing an error on

Often an extension cannot go on when a request to rdm has failed, and answers with that error as its own:

- **An operation that was called failed:** `data.error` has all three members. Pass them on as they are.
- **Any other error with `data`:** use `host.` and `data.code` as the code, the message as it is, and a class of your choice. The tables above have the class that rdm itself uses. `internal` is right if the program asked for something wrong, but a server then keeps the message to itself.
- **An error without `data`** is a mistake in the program. Give it a code of your own and the class `internal`.

The function `ask` of the [example](README.md#the-example-extension) does this, with a class of its own for the errors that a caller can do something about. The code matters in one case: an error with the code `host.call-not-served` gets the status 403 from the server, whatever its class is.
