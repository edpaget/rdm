# Requests

Most commands and most HTTP requests end in an operation of an extension. The CLI and the server find the operation, give it input, and print or send what it returns. The host in between checks the call, and the rules of a feature are in its extension.

## From a command

1. **Find the plan repo**: from `--root`, the variable `RDM_ROOT`, or the [configuration](../plan-data/configuration.md#which-value-wins).
2. **Check what the repo requires**: [the version of rdm, and the extensions](../plan-data/repo-requirements.md).
3. **Find the command.** Most commands are generated from the operations of extensions. Those of built-in extensions are looked up first. When none matches, the programs of [trusted extensions](../extensions/trust.md) are asked for theirs. [Which commands need them otherwise](../extensions/required-extensions.md#which-commands-ask-an-extension) depends on what the command does.
4. **Turn the arguments into input**, add the default project, and call the operation for the author.
5. **Print the output**, as text or in the format of `--format`. Warnings go to stderr.

A process handles one command and ends. A program that it started for an extension ends with it.

[A few commands](../extensions/generated-commands.md#the-clis-own-commands) are written by hand. `rdm init`, for example, has to work before there is a plan repo, and `rdm serve` starts the server.

## From an HTTP request

1. **Find what answers.** The server has routes of its own, for any operation and any document. The pages are routes of extensions, nearly all of them of the built-in `web`.
2. **Check who asks,** and whether they may do that.
3. **Call the operations** that the answer needs. A page can need several.
4. **Send the answer,** and commit when something changed and the server runs with `--autocommit`.

A request that calls operations gets a host and a store of its own, so it sees what is on the disk now. The program of an extension is [kept for later requests](../extensions/shared-processes.md).

Which extensions are trusted is read when the server starts. One that is trusted later is there after a restart.

## One operation through the host

```mermaid
sequenceDiagram
    participant A as CLI or server
    participant H as Host
    participant E as Extension
    participant O as Other extensions
    participant S as Store
    A->>H: call an operation with JSON input
    H->>H: check the input against its schema
    H->>E: run it
    E->>H: read a document
    H->>S: read, staged changes included
    E->>H: call an operation of another extension
    H->>O: run it, checked in the same way
    O-->>E: output
    E->>H: write a document
    H->>O: pre-write
    H->>S: stage the write
    E-->>H: output
    H->>H: check the output against its schema
    H->>O: validate, with all changed documents
    H->>S: flush
    H->>O: post-write
    H-->>A: output and warnings
```

- **Extensions meet only here.** One calls the other's operation by its name. The host refuses a call that comes back to an extension that is still in the middle of one.
- **A call from inside a call** is part of it. The changes of all of them are flushed together, at the end of the outermost call. [Changesets](../extensions/changesets.md) has the rules.
- **An operation that only reads** ends without `validate`, flush and `post-write`. If it did write, it fails.
- **An extension can refuse the change of another one,** at `pre-write` and at `validate`. Then nothing of the call is written. `post-write` only tells what was written. [Events](../extensions/events.md) has the details.

## Back to the caller

An operation ends with output, and perhaps with warnings, or with an error. An error has a message and one of six [classes](../extensions/errors.md#classes). The CLI prints the message to stderr and exits with a status other than 0. The server turns the class into an HTTP status.
