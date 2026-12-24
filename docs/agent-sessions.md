# Agent sessions

`rdm agent` opens an interactive coding agent on a prompt, in a directory you
name, and finds the session again later: you can list the sessions, go to one,
and end one. The agent runs in a tmux window of its own, or in the background
without a terminal until you attach to it. In both you can read along, answer
its questions and type.

For now the agent is Claude Code (`claude`), which must be installed. tmux is
needed only for sessions in tmux. The four commands need no plan repo and no
project, and they change nothing in the plan repo.

| Command | What it does |
|---|---|
| `rdm agent launch` | starts an agent in a new tmux window or in the background |
| `rdm agent list` | lists the sessions, whether each is alive and what it is doing |
| `rdm agent focus <session>` | goes to a session's window, or prints the command that attaches to it |
| `rdm agent stop <session>` | ends a session and leaves its directory as it is |

## Launching

```bash
rdm agent launch --dir ../fbm-parser --prompt "Fix the failing test in parser.rs"
```

```text
Started session 9818143d-a6b0-47ae-80d8-d0d9c71b4481.

Agent: claude
Place: tmux
Directory: /home/me/fbm-parser
```

This was run inside tmux, so the agent got a new window there. You stay in the
window you are in. The agent's window closes when the agent ends.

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
| `--name <NAME>` | a name for the session, and for its window if it has one |
| `--label <LABEL>` | makes the launch safe to repeat, see [Labels](#labels) |
| `--model <MODEL>` | the model to use, as `claude --model` takes it |
| `--permission-mode <MODE>` | the permission mode to start in: `acceptEdits`, `auto`, `bypassPermissions`, `manual`, `dontAsk` or `plan` |
| `--agent <AGENT>` | the agent; `claude` is the only one |
| `--place <PLACE>` | where to run it: `tmux` or `background`, see [Places](#places) |

rdm passes no model and no permission mode unless you give one, so Claude Code
uses its own defaults.

### Places

| Place | What it is | Agents |
|---|---|---|
| `tmux` | a new window of the tmux session you are in | `claude` |
| `background` | the agent's own background mode, without a terminal; for Claude Code that is `claude --bg` | `claude` |

Which one a launch uses is decided by the first of these that says something:

1. `--place`
2. `default_place` in your [configuration](#your-defaults)
3. `tmux` if you are inside tmux (`TMUX` is set and not empty), otherwise
   `background`

An agent and a place that do not go together are refused, and the message lists
the places that agent can run in. rdm never picks another place for you.

**In the background, Claude Code may work in another directory.** Before a
background session edits files in the main checkout of a git repository, it
moves to a worktree of its own under `.claude/worktrees/`. One that you launch
in a linked worktree stays there. `rdm agent list` shows the directory you
launched it in.

### Your defaults

`~/.config/rdm/config.toml` can name the agent and the place for launches that
give no flag:

```toml
[agents]
default_agent = "claude"
default_place = "background"
```

Edit the file by hand; `rdm config set` does not know these keys. A plan repo's
`rdm.toml` cannot set them. If the file cannot be read, or a value is no name
rdm knows, a launch starts nothing and names the file and the key. With both
`--agent` and `--place` the file is not read.

### Directories Claude Code does not trust

In a tmux window, Claude Code opens with its question whether you trust the
directory. The agent does not start on the prompt until you answer, so go to
the window and do that first.

In the background nobody would see the question, so Claude Code refuses and
nothing is started. Run `claude` in that directory once, accept the trust
prompt, and launch again. Trust in your home directory is not remembered:
launch in a project's directory instead, or with `--place tmux`. rdm never
accepts trust for you. Claude Code before version 2.1.281 does not check trust
in the background at all.

### When nothing is started

A launch that cannot work is refused before anything opens, and the message
says why. Among the reasons: `claude` is not on your `PATH`, the directory does
not exist or you cannot enter it, or you chose `tmux` and are not inside it or
it is not installed. If tmux itself refuses the window, or something fails
after it opened, rdm closes what it opened. If it cannot, the message names the
window that may still be open, so that you can close it.

### When a start is not certain

In the background rdm depends on what `claude` answers. Sometimes that does not
say whether a session is running: `claude` succeeds with words rdm does not
know, does not end within 150 seconds, or names a session that it does not list
within 10 seconds.

The launch then fails, says that the start is not certain and what `claude`
answered, and keeps the session in the list as `unknown`. Its label is not
given to another session, because that could make a second one. Look in `claude
agents` whether it runs. Then clear it:

```bash
rdm agent stop <id>
```

If `claude` had named the session, `stop` also ends it. Otherwise rdm cannot,
and only removes it from its list: a session that does run has to be ended with
`claude stop`. If nobody can confirm that it ended, a warning says so, and in
JSON `stopped` is `false` and `state` is `unknown`.

### While Claude Code starts

A launch in the background waits until `claude` has started the session, which
can take a while when its service has to start first. Another `launch` or `stop`
waits meanwhile, for up to 30 seconds, and then says that the launcher is busy.
Run it again.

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
      "activity": "busy",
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
tmux, or of Claude Code for a session in the background, each time:

| State | In tmux | In the background |
|---|---|---|
| `alive` | the agent is running in its window | it is working, waits for you, or has finished and its process still runs |
| `gone` | the agent ended, its window was closed, or its tmux server is not running any more | it has finished and has no process any more, it failed, it was stopped, or Claude Code no longer lists it |
| `unknown` | tmux could not be asked | Claude Code could not be asked or gave an unexpected answer, or the [start is not certain](#when-a-start-is-not-certain) |

A warning says why a state is unknown. A session that is gone stays in the list
until you stop it, or launch again with its label.

Claude Code may end the process of a background session that has been waiting
for an hour. Such a session still is `alive`: its work is not over, attaching
resumes it, and a launch with its label must not start a second one. A session
that has *finished* is `gone` once its process has ended, although `claude
attach` can still resume the conversation, because its label should be free
once the work is done.

### Activity

What an alive session is doing, as far as its agent says:

| Activity | Meaning |
|---|---|
| `busy` | it is working |
| `waiting` | it waits for you, for an answer or a permission |
| `idle` | it is done with what it was asked, and waits for the next prompt |
| `unknown` | the agent did not say, or the session is not alive |

It comes from `claude agents --json`, for sessions in both places. If that
fails, sessions in tmux keep their state and lose only their activity, and a
warning says so. Only `list` asks for the activity of a session in tmux;
`launch` and `focus` give `unknown` for it.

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

A session in the background has no window. `focus` changes nothing then and
prints the command that attaches to it, for you to run where you want it:

```text
Session 5b0c6a52-54f3-4d6e-9d2a-0f6f1f7f8f55 runs without a window. Attach to it with: claude attach 7c5dcf5d
```

In JSON that is `command`, which is `null` for a session in tmux.

`stop` ends the agent and removes the session from the list. In tmux it closes
the agent's pane; in the background it runs `claude stop`, which keeps the
conversation, and waits up to 10 seconds until Claude Code lists the session as
ended. If the session does not end, `stop` fails and the session stays in the
list.

`stop` does not touch the directory, its branch or anything in it. That holds
for a worktree Claude Code made for itself too: rdm never runs `claude rm`,
which may delete one. It ends only sessions that `rdm agent launch` started: a
window or a background session you opened yourself is not found, whatever it is
called.

## Which tmux

With the place `tmux`, `launch` uses the tmux server you are in, the one the
`TMUX` variable names. Outside tmux that place is refused; start tmux first, or
attach to a session.

rdm remembers which server each session is on, so `list`, `focus` and `stop`
also work from another tmux server or from outside tmux. `focus` from outside
selects the window, but you still have to attach to that tmux to see it.

## Which Claude Code configuration

Claude Code keeps the sessions of each configuration directory apart, and
`CLAUDE_CONFIG_DIR` selects one. rdm remembers its value for each background
session. Under another value `claude` would answer for other sessions, so
`list` gives the state `unknown` and `focus` and `stop` refuse; the message
names the variable. Run the command again with the value the session was
launched with.

Set it to a full path. rdm takes a relative value from the directory you run
rdm in, whatever `--dir` says, so the same value names another configuration
when you run rdm elsewhere. A `claude` command that rdm prints for you to run,
such as `claude attach`, needs that same directory then.

## Where the state lives

What rdm knows of the sessions is kept on this machine, in no plan repo:
`$XDG_STATE_HOME/rdm/agents`, or `~/.local/state/rdm/agents` when that variable
is not set. There is one JSON file for each session, which only you can read,
and a file `lock` that keeps two launches apart.

A session's file holds its id, agent, place, directory, name, label, the time
it was launched, and what finds it again: the path of its tmux server's socket,
or Claude Code's id for it and the `CLAUDE_CONFIG_DIR` it was launched with. It
holds neither the prompt nor the state, though others can see the prompt [while
the session runs](#launching). If you delete the file, rdm forgets the session;
the agent goes on running.

`rdm serve` refuses these four operations: they act on the machine they run on,
so run the commands there.

## Limits

- **tmux 3.0 or newer** is needed for the place `tmux`.
- **Claude Code 2.1.281 or newer** is needed for the place `background` to
  refuse a [directory you have not
  trusted](#directories-claude-code-does-not-trust). An older one starts there
  without checking, and rdm does not look at the version.
- **Long prompts.** tmux takes a command of about 16 kB, and the prompt is part
  of it. In the background the limit is the operating system's for a command. A
  longer prompt is refused. Write it to a file and tell the agent to read that
  file.
- **One-word prompts.** Claude Code takes a prompt that is a single lowercase
  word, such as `status`, for one of its subcommands, so rdm refuses it. Add a
  word.
