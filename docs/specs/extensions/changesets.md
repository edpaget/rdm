# Changesets

Everything that one operation writes, also through other operations, is one change. It reaches the disk when the operation has succeeded, or not at all. Then it is in the [changeset](../plan-data/changesets.md) of the session, and waits for `rdm commit`.

[Requests](../architecture/requests.md#one-operation-through-the-host) shows the order of the steps.

## One operation, one changeset

- **"The operation" is the outermost one:** the one that a command, a request to the server or `rdm op call` runs.
- **Its writes are kept back** until its output has been checked and [`validate`](events.md) has passed. Then they are written together.
- **Only a real change counts.** A document that is written with the text that it had is no change, and no `validate` or `post-write` is sent for it.
- **An operation that needs to write declares `mutates`.** One that only calls others that write needs it too.

## Reading and writing

- An operation reads what it has written, and what others wrote before in the same call.
- It has no part in a git commit. Extensions cannot make one from inside an operation.
- A write of a whole document replaces it. Read the document first, change the text, and write it back, so that the rest stays.
- What it does elsewhere, such as writing a file of its own or calling a service, is not undone when the operation fails.

## Nested calls

An extension calls an operation of another one with [`host/call`](document-requests.md#calling-an-operation). The writes of both belong to one change.

A nested call that fails can be handled, for example to do without another extension. That works only if the call had written nothing:

| The nested call fails | The caller |
|---|---|
| Before it writes, or because it cannot be called | Can go on. What was written before stays part of the change |
| After it has written something | Can go on, but the whole operation fails at the end |

The second row exists because rdm cannot take back a part of a change.

## What undoes it all

Nothing is written when:

- the operation answers with an error, or its output does not fit the schema;
- a nested call failed after it had written, whatever the caller made of it;
- an operation that does not declare `mutates` has written;
- an extension refuses the change at [`pre-write` or `validate`](events.md);
- its extension crashes or takes [too long](deadlines.md);
- a file [has changed on disk](../plan-data/commit-and-discard.md#refusals) since the operation read it.

| Message | Cause |
|---|---|
| `operation <operation> is declared read-only but staged writes to <paths> …` | `mutates` is missing |
| `operation <operation> failed because its nested call to <operation> failed after staging writes …` | The message ends with the error of the nested call |
| `operation <operation> was refused on <event> …` | [An extension refused it](events.md#the-answer) |

All of them end a command with exit 1. [Errors](errors.md#codes-of-the-host) has their codes.
