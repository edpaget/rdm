# The call context

Beside its input, a call carries who is calling and a few things that the caller knows, such as the format that the result is printed in. An operation reads them in `params["context"]`, and a subscriber in the event:

```python
def call(params):
    if params["op"] == "acme.words" and "actor" not in params["context"]:
        raise Failure("acme.no-actor", "say who you are", "refused")
    return operations[params["op"]](params["input"])

methods["op/call"] = call
```

It has two members:

- `actor`: [who the caller is](#who-the-actor-is). It is missing if that is not known.
- `entries`: an object of the entries below. Those that do not apply are missing, and so is `entries` when there are none.

The context is the same for the whole call. An operation called through `host/call` gets that of the outermost one, and nobody can change it on the way.

## Entries

| Key | Set by | Value |
|---|---|---|
| `adapter.format` | A [generated command](generated-commands.md) | `{"operation": …, "format": …}`: the operation of the command, and `human`, `json`, `table` or `markdown`. `rdm op call` and the server do not set it |
| `adapter.commands` | The command of an operation with the hint [`command_reference`](command-hints.md) | A list of `{"operation": …, "command": …}` for all operations. `command` has the words after `rdm`, or is `null` for an operation without a command |
| `adapter.access` | The server | What the request may do: `read`, `write`, `commit` or `sync`. Each includes those before it |
| `adapter.uncommitted`, `adapter.sync` | The server, for [pages](#entries-of-a-page) | |
| `repo.status-remote` | Commands and the server | The git remote in `remote.default` of the plan repo's `rdm.toml` |
| `repo.default-remote` | Commands and the server | The same, or else the one of the user's own configuration |
| `gate.override` | `--override-gate` | The reason for [passing the gate](../review/reviewed-gate.md) |

With `adapter.format`, compare `operation` with your own operation. When another extension calls yours, the entry is about that one.

`rdm op call` sets an entry with `--context KEY=VALUE`, also one of those above, and that value wins. The value is read as JSON, or as text if it is none:

```console
$ rdm op call acme.words --context acme.depth=2 --input '{"project": "demo", "task": "fix-login"}'
{
  "words": 7
}
```

## Who the actor is

- **For a command** it is `RDM_REVIEW_AUTHOR` if that is set, and otherwise the name of the user on the computer.
- **For the server** it is the user that its access control names. Without access control, it is what the request says in the header `X-Rdm-Actor`, which anybody can write there.

## Calls for somebody else

That `adapter.access` is there, whatever its value, says that the call answers somebody other than the user of the machine. The built-in operations then hold back [commits of a source repository that nothing leads to](../server/source-revisions.md). Without the entry only the tour and the citation operations do, and they say that the commit is there. An operation of yours can [do the same](repository-requests.md#revisions-that-a-request-names).

The server sets the entry on every call, and a command does not. Whoever calls operations for others in another way, such as with `rdm op call` in a service, has to set it on every call, with `--context adapter.access=read`.

## Entries of a page

The server sets these for a `GET` [route](routes.md) that answers in HTML. A page can so say what waits for a commit, although an extension cannot call `repo.status`.

| Key | Value |
|---|---|
| `adapter.uncommitted` | `{"files": [{"path": …, "change": …}]}` with the change `added`, `modified` or `deleted`, or `"unreadable"`. The list is empty if everything is committed |
| `adapter.sync` | `{"known": {"remote": …, "branch": …, "ahead": …, "behind": …}}` as of the last fetch, `{"unknown": {"remote": …}}` before one, or if the remote lacks the branch or none is checked out, `"no-default"` without a default remote, or `"unreadable"`. Only from a server that may synchronise |

`adapter.access` helps a page to leave out a button that would be refused. It is no protection: the server and rdm refuse what the request may not do.

## Refusals

| Message | Cause |
|---|---|
| ``--context `<entry>`: context key `<key>` is not `<namespace>.<name>` in lowercase kebab-case …`` | A key has two parts of lowercase letters, digits and hyphens, with a dot between them |
| ``--context `<entry>` is not KEY=VALUE`` | |

Both end the command with exit 1.
