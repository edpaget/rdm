# Required extensions

A plan repo can rely on an extension, for example one that checks every change. It then [names it in `rdm.toml`](../plan-data/repo-requirements.md#required-extensions) with a range of versions:

```toml
[extensions.required]
acme = "^1.2"
```

Without such an entry, somebody who does not have the extension works on without it, and nothing is checked.

## Which commands ask an extension

rdm does not start extensions for a command that cannot need them:

| Command | Extensions take part |
|---|---|
| One of the extension itself, `rdm op call`, `rdm op list` | Fully |
| One that changes plan data, such as `rdm task update` | Fully: their [events](events.md) are sent |
| `rdm commit`, `rdm status` and the other [host operations](host-operations.md) | Fully: `rdm commit` sends `post-commit` |
| One that shows a single document, such as `rdm task show` | Only with their [contributed fields](contributed-fields.md) |
| Any other that reads, such as `rdm task list` or `rdm search` | Not at all |
| `rdm --help`, `rdm help` and `rdm agent-config` | Their commands are listed |
| `rdm serve` | Fully, for all requests |
| The other [commands of the CLI itself](generated-commands.md#the-clis-own-commands), such as `rdm info` | Not at all |

Taking part does not mean that the program runs. For a command that needs only the [manifest](protocol.md#the-manifest-cache), the kept one is enough.

## What no extension sees

These changes send no event, also when the extension is required:

| Change | Why |
|---|---|
| `rdm discard`, `rdm session discard` | They put back files that were there before |
| `rdm remote pull`, `rdm resolve` | They bring in documents that were written elsewhere |
| `rdm init`, `rdm bootstrap` | The plan repo is only being made |
| `rdm project create`, `rdm project update`, `rdm config set` | They write `project.md` and `rdm.toml`, which are no documents of a [kind](values.md#the-kinds) |
| A file changed in an editor, or by git | rdm does not take part |

A server with `--autocommit` sends the events of a write, but [no `post-commit`](events.md#the-four-events).

An extension that must not miss anything has to look at the documents itself from time to time.

## When one is missing

An entry is met when an extension of that name is [registered](registration.md) with a version in the range. For a built-in extension it is the version of rdm, whatever program is trusted under that name.

As long as one is missing, commands on this plan repo are refused, those that read as well. [Repo requirements](../plan-data/repo-requirements.md#refusals) has the message, and what works all the same. The message names each missing extension with the reason, and the command to trust it.

An extension that is registered, but fails when it is asked, refuses the [write](events.md#when-a-subscriber-fails) and not the whole plan repo.
