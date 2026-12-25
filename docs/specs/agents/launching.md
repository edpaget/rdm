# Launching a session

`rdm agent launch` starts a coding agent on a prompt, in a directory. You stay where you are, and the session goes on without rdm. The command prints an id, which is rdm's own and finds the session again.

```console
$ rdm agent launch --dir code --prompt "Fix the failing test" --place editor --name login
Started session <id>.

Agent: claude
Place: editor
Directory: <dir>/code
Name: login
```

With `--format json` it prints `started` and, under `session`, the [keys of a session](list.md#json).

## What it takes

| Option | Meaning |
|---|---|
| `--dir <dir>` | The directory to run in. Required. It must exist, and you must be able to enter it |
| `--prompt <prompt>` | What the agent is to do. Required. [Prompts](prompts.md) says what it may be |
| `--agent <agent>` | `claude`, `codex` or `pi`. Without it, [the default](places.md#which-one-is-used) |
| `--place <place>` | `tmux`, `background` or `editor`. Without it, [the default](places.md#which-one-is-used) |
| `--name <name>` | A name for the session, and for its window in tmux. Several sessions may have the same |
| `--label <label>` | What the session is for. It makes the launch [safe to repeat](labels.md) |
| `--model <model>` | The model, as the agent's own `--model` takes it |
| `--permission-mode <mode>` | The permission mode to start in: `acceptEdits`, `auto`, `bypassPermissions`, `manual`, `dontAsk` or `plan` |

- **Not every agent and place takes the last two,** and a name does not reach every agent: see [what each agent takes](places.md#what-each-agent-takes).
- **rdm passes on no model and no permission mode of its own,** so without these options the agent uses its defaults. It does not check that the agent knows the model.
- **In tmux** the agent gets a new window of the tmux session you are in. When the agent ends, tmux closes the window as it does for any command.

## Directories that are not trusted

An agent may want to know first whether you trust the directory. rdm never answers for you. What happens depends on the place:

- **In tmux** the agent asks in its window, and starts on the prompt when you have answered. Claude Code and Codex ask in a directory that you have not decided about. pi asks where a project brings settings or extensions of its own.
- **In the background** nobody would see the question, so Claude Code refuses and nothing is started. Run `claude` in the directory once, accept the trust prompt, and launch again. Claude Code does not remember trust in your home directory. Launch in another directory, or with `--place tmux`.
- **In an editor** it depends on how the editor runs the agent.

Before version 2.1.281, Claude Code starts in the background without checking. rdm does not look at the version.

## While it starts

What rdm can check itself, it checks before anything opens. If tmux refuses the window, or something fails after it opened, rdm closes what it opened. If it cannot, the message names the window that may still be open.

| Place | The launch waits |
|---|---|
| `tmux` | Until the window is open. It does not look at whether the agent then starts well |
| `background` | Up to 150 seconds for `claude` to start the session, and then about 10 for `claude` to list it |
| `editor` | Up to 20 seconds for your [editor command](editors.md#opening-a-session) to end |

Meanwhile another `launch`, `stop`, `register` or `unregister` waits, for up to 30 seconds, and is then [refused](list.md#refusals). `list` and `focus` do not wait.

## When a start is not certain

Sometimes nobody can say whether a session is running:

- `claude` named no session, but reported no failure either. It said something that rdm does not know, or was still running after 150 seconds.
- `claude` named a session, and did not list it within about 10 seconds.
- The editor command was still running after 20 seconds. rdm then ended it.

The launch fails, and says what is known. The session stays on the list as `unknown` and keeps its label, because a new launch could make a second one. Find out whether it runs, in `claude agents` or in your editor, and then clear it:

| Place | Command | What it does |
|---|---|---|
| `background` | `rdm agent stop <id>` | Ends the session if `claude` had named it. If not, only its record is removed, and a session that does run has to be ended with `claude stop` |
| `editor` | `rdm agent unregister <id>` | Takes it off the list |

If nobody can confirm that the session ended, `stop` warns. In JSON, `stopped` is then `false` and `state` is `unknown`.

It is no failure when `claude` named a session but its list cannot be read. The launch then succeeds with a warning, and the state is `unknown`.

## Refusals

Nothing was started, except where the message says that it is not certain or that a window may still be open. The other pages have the refusals of their subjects.

| Message | Cause | Exit |
|---|---|---|
| `the following required arguments were not provided: …` | `--dir` or `--prompt` is missing | 2 |
| `` `<option>` is empty … `` | The option was given without a value in it. Also from `register` | 1 |
| `` `<option>` holds a control character … `` | The value has a line break, a tab or the like. A prompt may have those. Also from `register` | 1 |
| `` no session can run in `<dir>`: … `` | It does not exist, is no directory, cannot be entered, or has a path that is not UTF-8. Also from `register` | 1 |
| `` `<program>` was not found on PATH … ``, `` `<program>` does not exist … ``, `` `<program>` is not an executable file … ``, `` `<program>` cannot be looked at: … `` | The agent, tmux or the program of the editor command is missing. For a launch in an editor, rdm does not look for the agent | 1 |
| `` claude does not trust `<dir>` … `` | See [above](#directories-that-are-not-trusted) | 1 |
| `the session was not started: …` | tmux, `claude` or the editor command failed, or the session ended at once. The message has what was printed | 1 |
| `it is not certain whether session <id> was started: …` | See [above](#when-a-start-is-not-certain) | 1 |
