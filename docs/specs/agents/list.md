# Listing sessions

`rdm agent list` shows the sessions that rdm launched and those that an editor registered, the oldest first. It has no options of its own. Each time it asks tmux and Claude Code anew how the sessions are.

```console
$ rdm agent launch --dir code --prompt "Fix the login" --place editor --agent codex --label task/fix-login
Started session <id>.
…
$ rdm agent list
ID                                    Agent  Place   State    Activity  Name  Label           Directory
<id>  codex  editor  unknown  unknown   -     task/fix-login  <dir>/code
```

A session that was neither launched with rdm nor registered is not on the list. If the list is empty, the command prints `No agent sessions.`

## States

| State | In tmux | In the background |
|---|---|---|
| `alive` | The agent is running in its window | It is working, waits for you, or has finished and its process still runs |
| `gone` | The agent ended, its window was closed, or its tmux server is not running any more | It finished and its process has ended, it failed, it was stopped, or Claude Code no longer lists it |
| `unknown` | tmux could not be asked | Claude Code could not be asked, gave an answer that rdm does not know, or has [another configuration](places.md#environment). Or the [start is not certain](launching.md#when-a-start-is-not-certain) |

**In an editor** a session is always `unknown`, because only the editor knows. It stays on the list until it is [unregistered](editors.md#when-a-session-ends).

For the other places a warning on stderr says why a state is `unknown`. A session there that is `gone` stays on the list until you stop it, or use its [label](labels.md#when-a-label-is-free) for a new one.

**Waiting is not ending.** Claude Code may end the process of a background session that has waited for an hour. The session is still `alive`: its work is not over, and attaching resumes it. One that has finished is `gone` once its process has ended, though `claude attach` can still resume the conversation. So its label is free when the work is done.

## Activity

What an `alive` session is doing, as far as its agent says:

| Activity | Meaning |
|---|---|
| `busy` | It is working |
| `waiting` | It waits for you, for an answer or a permission |
| `idle` | It has done what it was asked, and waits for the next prompt |
| `unknown` | The agent did not say, or the session is not `alive` |

- **Codex and pi sessions are always `unknown`.** Nothing is wrong then: neither agent has a supported way for rdm to ask. Whether they are `alive` or `gone` is known as for others.
- **Claude Code says it for tmux and the background.** If it cannot be asked, its sessions in tmux keep their state and lose only the activity. A warning says so.
- **Only `list` asks for the activity of a session in tmux.** `launch` and `focus` give `unknown` for it.

## JSON

```console
$ rdm agent list --format json
{
  "sessions": [
    {
      "activity": "unknown",
      "agent": "codex",
      "directory": "<dir>/code",
      "id": "<id>",
      "label": "task/fix-login",
      "name": null,
      "place": "editor",
      "started_at": "<date>",
      "state": "unknown"
    }
  ]
}
```

| Key | Holds |
|---|---|
| `id` | rdm's id for the session |
| `agent`, `place` | As `--agent` and `--place` take them. A registered session can have any agent |
| `directory` | The full path of the directory that the launch or the editor named |
| `name`, `label` | `null` for a session without one |
| `state`, `activity` | See above |
| `started_at` | When it was launched or registered, in UTC |

The other commands print the same keys, and `launch` puts them under `session`. `focus` adds [`command`](focus-and-stop.md#going-to-it), and `stop` adds [`stopped`](focus-and-stop.md#ending-it).

## What is recorded

What rdm knows of the sessions is kept on this machine, in no plan repo ([why](../../decisions/agent-sessions-are-not-plan-data.md)): in `$XDG_STATE_HOME/rdm/agents`, else `~/.local/state/rdm/agents`. A relative `XDG_STATE_HOME` counts as not set.

- **There is one JSON file for each session,** which only you can read. It holds the keys above without `state` and `activity`. It also has what finds the session again: the socket of its tmux server, Claude Code's id for it with its `CLAUDE_CONFIG_DIR`, or the editor's focus command. The prompt is not in it.
- **The file `lock`** lets one command at a time change the records.
- **If you delete a session's file,** rdm forgets the session, and the agent goes on.
- **A file that rdm cannot read,** or that a newer rdm wrote, is left out of the list with a warning.

## Refusals

These are not about one session, and other commands than `list` meet them too. Each exits with 1.

| Message | Cause |
|---|---|
| `there is nowhere to record sessions …` | Neither `XDG_STATE_HOME` nor `HOME` holds an absolute path |
| `cannot use <path>: …` | The directory of the records, or a file in it, cannot be read or written |
| `` another `rdm agent` command that changes the list of sessions is still running … `` | `launch`, `stop`, `register` or `unregister` waited 30 seconds for [another one](launching.md#while-it-starts) |
| `` <path> cannot be read (…) and may hold the label `<label>` … `` | A `launch` or `register` with a [label](labels.md) met a file that rdm cannot read, and no session with the label is known to run |
