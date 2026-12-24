# Agent sessions

`rdm agent` opens an interactive coding agent on a prompt, in a directory you
name, and finds the session again later: you can list the sessions, go to one,
and end one. The agent runs in a window of its own, where you can read along,
answer its questions and type.

For now the agent is Claude Code (`claude`) and the place it opens in is tmux.
Both must be installed. The four commands need no plan repo and no project,
and they change nothing in the plan repo.

| Command | What it does |
|---|---|
| `rdm agent launch` | opens an agent in a new tmux window |
| `rdm agent list` | lists the sessions, and whether each is alive |
| `rdm agent focus <session>` | goes to a session's window |
| `rdm agent stop <session>` | ends a session and leaves its directory as it is |

## Launching

Run it from inside tmux:

```bash
rdm agent launch --dir ../fbm-parser --prompt "Fix the failing test in parser.rs"
```

```text
Started session 9818143d-a6b0-47ae-80d8-d0d9c71b4481.

Agent: claude
Place: tmux
Directory: /home/me/fbm-parser
```

The agent gets a new window in your tmux session, and you stay in the window
you are in. The window closes when the agent ends.

The prompt reaches the agent as you wrote it: quotes, line breaks and `$` stay
as they are, once your own shell has passed them on. For a long prompt, keep it
in a file and pass `--prompt "$(cat prompt.md)"`.

**The prompt is not secret.** The agent gets it as an argument of its command,
so for as long as the session runs, other users of the machine can read it in
the process list (`ps`). Put a password or a token in a file that only you can
read, and name that file in the prompt instead.

| Option | Meaning |
|---|---|
| `--dir <DIR>` | the directory to run in; it must exist, and you must be able to enter it |
| `--prompt <PROMPT>` | what the agent is to do |
| `--name <NAME>` | a name for the session and its window |
| `--label <LABEL>` | makes the launch safe to repeat, see [Labels](#labels) |
| `--model <MODEL>` | the model to use, as `claude --model` takes it |
| `--permission-mode <MODE>` | the permission mode to start in: `acceptEdits`, `auto`, `bypassPermissions`, `manual`, `dontAsk` or `plan` |
| `--agent <AGENT>` | the agent; `claude` is the only one, and the default |
| `--place <PLACE>` | where to open it; `tmux` is the only one, and the default |

rdm passes no model and no permission mode unless you give one, so Claude Code
uses its own defaults.

**A directory Claude Code does not trust yet** opens with its question whether
you trust it. The agent does not start on the prompt until you answer, so go to
the window and do that first.

### When nothing is started

A launch that cannot work is refused before anything opens, and the message
says why. Among the reasons: `tmux` or `claude` is not on your `PATH`, the
directory does not exist or you cannot enter it, or you are not inside tmux.
If tmux itself refuses the window, or something fails after it opened, rdm
closes what it opened. If it cannot, the message names the window that may
still be open, so that you can close it.

### Labels

A label says what a session is for. While a session with a label is running, a
second launch with that label starts nothing and answers with the running one:

```bash
rdm agent launch --dir ../fbm-parser --prompt "Fix the failing test" --label task/fix-parser
rdm agent launch --dir ../fbm-parser --prompt "Fix the failing test" --label task/fix-parser
```

```text
Session 9818143d-a6b0-47ae-80d8-d0d9c71b4481 already runs under that label: nothing was started.
```

That lets a script or a key binding launch without looking first, even twice at
the same moment. The second launch must be a valid one, but its prompt
and its directory are not used. In JSON, `started` is `false`.

Once the session has ended, the label is free and the next launch starts a new
one. If rdm cannot find out whether the session has ended, it refuses the
launch rather than start a second one.

## Listing

```bash
rdm agent list
rdm agent list --format json
```

```json
{
  "sessions": [
    {
      "agent": "claude",
      "directory": "/home/me/fbm-parser",
      "id": "9818143d-a6b0-47ae-80d8-d0d9c71b4481",
      "label": "task/fix-parser",
      "name": "parser",
      "place": "tmux",
      "started_at": "2026-12-24T17:29:31.544359Z",
      "state": "alive"
    }
  ]
}
```

`name` and `label` are `null` for a session without one. The state is asked of
tmux each time:

| State | Meaning |
|---|---|
| `alive` | the agent is running in its window |
| `gone` | the agent ended, its window was closed, or its tmux server is not running any more |
| `unknown` | tmux could not be asked; a warning says why |

A session that is gone stays in the list until you stop it, or launch again
with its label.

## Going to a session and ending it

```bash
rdm agent focus task/fix-parser
rdm agent stop task/fix-parser
```

Both take a session's id, its label or its name, looked for in that order. If
several sessions match, the one that is alive is meant; if that does not leave
one, the command lists their ids and does nothing.

`focus` selects the session's window. If that window is in another tmux session
than the one you run the command from, your client is switched to it. A window
that is in your session as well is selected there.

`stop` closes the agent's pane, which ends the agent, and removes the session
from the list. It does not touch the directory or anything in it. It ends only
sessions that `rdm agent launch` started: a window you opened yourself is not
found, whatever it is called.

## Which tmux

`launch` uses the tmux server you are in, the one the `TMUX` variable names.
Outside tmux it is refused; start tmux first, or attach to a session.

rdm remembers which server each session is on, so `list`, `focus` and `stop`
also work from another tmux server or from outside tmux. `focus` from outside
selects the window, but you still have to attach to that tmux to see it.

## Where the state lives

What rdm knows of the sessions is kept on this machine, in no plan repo:
`$XDG_STATE_HOME/rdm/agents`, or `~/.local/state/rdm/agents` when that variable
is not set. There is one JSON file for each session, which only you can read,
and a file `lock` that keeps two launches apart.

A session's file holds its id, agent, place, directory, name, label, the time
it was launched and the path of its tmux server's socket. It holds neither the
prompt nor the state, though others can see the prompt [while the session
runs](#launching). If you delete the file, rdm forgets the session; the agent
goes on running.

`rdm serve` refuses these four operations: they act on the machine they run on,
so run the commands there.

## Limits

- **tmux 3.0 or newer** is needed.
- **Long prompts.** tmux takes a command of about 16 kB, and the prompt is part
  of it. A longer one is refused. Write it to a file and tell the agent to read
  that file.
- **One-word prompts.** Claude Code takes a prompt that is a single lowercase
  word, such as `status`, for one of its subcommands, so rdm refuses it. Add a
  word.
