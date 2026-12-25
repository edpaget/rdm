# Sessions in an editor

With `--place editor`, or `editor` as your [default place](places.md#defaults), rdm runs a command of yours, and that command makes your editor open the session. rdm starts no agent itself and knows no editor. This page is all that the two have to agree on. The guide has an example [for Emacs](../../guides/agent-sessions.md#5-from-emacs) and one [for other editors](../../guides/agent-sessions.md#6-from-another-editor).

```mermaid
sequenceDiagram
    actor you
    participant rdm
    participant command as editor_command
    participant editor
    you->>rdm: rdm agent launch
    rdm->>command: directory, agent, name, prompt, id
    command->>editor: open the session
    editor->>editor: start the agent
    command-->>rdm: exit 0
    rdm-->>you: Started session
    Note over editor: the session ends
    editor->>rdm: rdm agent unregister
```

## The commands

They are set in your own [global file](../plan-data/configuration.md#files):

```toml
[agents]
editor_command = ["emacsclient", "--eval", "--", "(my-agent-open)"]
editor_focus_command = ["emacsclient", "--eval", "--", "(my-agent-focus)"]
```

`editor_command` opens a session, and a launch in the editor needs it. `editor_focus_command` shows a session that is open. `rdm agent focus` fails for a session that was launched without it.

- **Each is a list of strings:** a program and its first arguments. The program is a name on your `PATH` or an absolute path. `~` is not expanded.
- **There is no shell,** so quotes, `$` and `|` mean nothing special. If you need one, name a script.
- **A plan repo cannot set them** ([why](../../decisions/editor-commands-belong-to-the-user.md)). If its `rdm.toml` has one of the two keys, each launch in the editor is refused, even when your own file has a command.

## Opening a session

rdm adds five arguments to `editor_command`, always in this order:

| | Argument | Holds |
|---|---|---|
| 1 | Directory | The full path that the agent is to run in |
| 2 | Agent | `claude`, `codex` or `pi` |
| 3 | Name | The `--name`, or an empty argument |
| 4 | Prompt | The prompt as it was given, with its quotes and line breaks |
| 5 | Session id | rdm's id, which shows and unregisters the session |

The name and the prompt may begin with `-`. If the command reads options, make `--` the last argument that you configure, as above. The editor has to keep the prompt safe in the same way: it passes it to the agent as one argument, after a `--`, and not through a shell.

The command runs in the session's directory, in the environment that you run rdm in, and without input. It should tell the editor to open the session, and end without waiting for the session to be over. How it ends decides about the launch:

| The command | The launch |
|---|---|
| Exits with 0 | The session is open, and on the list |
| Exits with anything else | rdm takes it that nothing was opened. The launch fails with what the command printed, and nothing is on the list |
| Still runs after 20 seconds | rdm ends the command. The [start is not certain](launching.md#when-a-start-is-not-certain) |

So a command must not fail once the session is open.

## Showing a session

`rdm agent focus` runs `editor_focus_command` with the session id as one more argument. rdm keeps this command when it launches the session, so a later change of your configuration does not reach the sessions you have.

The command has 10 seconds. It should bring the session to the front and exit with 0, or fail if the editor has no such session.

```console
$ rdm agent launch --dir code --prompt "Fix the login" --place editor --label task/fix-login
Started session <id>.
…
$ rdm agent focus task/fix-login
The editor was asked to show session <id>.
```

## Registering a session

`rdm agent register` puts a session on the list that the editor started by itself, for example from its own menu. rdm starts nothing. A session that `rdm agent launch` opened is on the list already.

| Argument | Meaning |
|---|---|
| `--dir <dir>` | The directory the agent runs in. Required |
| `--agent <agent>` | The agent. Required. It can be one that rdm does not know |
| `--name <name>` | A name for the session |
| `--label <label>` | What the session is for. It must be [free](labels.md#when-a-label-is-free) |
| `-- <focus>…` | The program that shows the session, and its arguments |

```console
$ rdm agent register --dir code --agent claude --name Login -- "$PWD/my-editor" show 17
Registered session <id>.

Agent: claude
Place: editor
Directory: <dir>/code
Name: Login
```

- **The editor needs the id** to unregister the session. In JSON it is `id`. Put `--format json` before the `--`.
- **`rdm agent focus` runs the command after `--` as it is.** The id is not added, because the editor did not know it yet. So the command names the session in the editor's own way, such as the `17` above. Its program is written like [those in the configuration](#the-commands).
- **Without a command** `rdm agent focus` fails for this session.

## When a session ends

rdm cannot see that. The editor has to run `rdm agent unregister <session>`. This takes the session off the list and ends nothing. It is for sessions in an editor only.

If the editor crashes, or never runs the command, the session stays on the list until you run it.

## What the editor must not do

**Wait for rdm.** Until `editor_command` has ended, a launch lets no other `launch`, `stop`, `register` or `unregister` in. So the command must not run one of these and wait for it.

The editor itself must not wait either. It may be asked to open one session just as another ends. If it stands still until `rdm agent unregister` is done, each waits for the other until the 20 seconds are over. An editor should start these commands and go on.

## Refusals

A launch that these refuse starts nothing, and a registration records nothing.

| Message | Cause | Exit |
|---|---|---|
| `the following required arguments were not provided: …` | `register` without `--agent` or `--dir` | 2 |
| `` `agents.editor_command` is not set in <path> … `` | The launch has no command to run | 1 |
| `` cannot use `agents.editor_command` in <path> … ``, `` cannot use `agents.editor_focus_command` in <path> … `` | The value is no list of strings, is empty, or names its program by a relative path | 1 |
| `cannot read the command that opens a session in your editor from <path> …` | The global file cannot be read, is not valid, or its `agents` is no table | 1 |
| `` the plan repo's `rdm.toml` sets `agents.<key>` … `` | Move the command to your own file | 1 |
| `cannot use the command that is to show the session: …` | `register` was given a program by a relative path, or an empty one | 1 |
| `session <id> is in <place>, not in an editor …` | `unregister` was given a session that `rdm agent stop` has to end | 1 |
