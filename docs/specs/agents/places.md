# Places and agents

A session runs as one of three agents in one of three places. You name both, or set defaults. rdm refuses what does not go together, and never picks something else for you ([why](../../decisions/an-option-without-an-equivalent-is-refused.md)).

## Places

| Place | What it is | Agents |
|---|---|---|
| `tmux` | A new window in the tmux session you are in. It needs tmux 3.0 or newer | `claude`, `codex`, `pi` |
| `background` | The agent's own background mode, without a terminal: `claude --bg` | `claude` |
| `editor` | Your editor, which a [command you set](editors.md) asks to open the session | `claude`, `codex`, `pi` |

- **tmux** is the server that the variable `TMUX` names. Outside tmux this place is refused, so start or attach to a tmux session first.
- **Codex has no background place** ([why](../../decisions/codex-has-no-background-place.md)), and pi has no background mode.
- **In the background, Claude Code may work in another directory.** Before it edits files in the main checkout of a git repository, it moves to a worktree of its own under `.claude/worktrees/`. If you launch it in a linked worktree, it stays there. [`rdm agent list`](list.md) shows the directory of the launch.

## Which one is used

The first of these decides:

| | Agent | Place |
|---|---|---|
| 1 | `--agent` | `--place` |
| 2 | `default_agent` | `default_place` |
| 3 | `claude` | `tmux` when `TMUX` is set and not empty, else `background` |

So outside tmux `--agent codex` alone is refused, because the place is then `background`:

```console
$ TMUX= rdm agent launch --dir code --prompt "Fix the failing test" --agent codex
error: codex cannot run in background, so nothing was started: give `--place` one of the places it can run in (tmux, editor); with `--place tmux`, run `rdm agent launch` from inside tmux
# exit 1
```

## What each agent takes

In tmux and in the background:

| | `claude` | `codex` | `pi` |
|---|---|---|---|
| `--name` | Names the session and the window | Names the window, and the session in rdm's list. Codex does not learn it | Names the session and the window |
| `--model` | Yes | Yes | Yes. It can be a pattern, or a model with `:<thinking>` |
| `--permission-mode` | Yes | Refused. Codex has a sandbox and an approval policy instead: set these in its own configuration | Refused. pi has no permission modes |
| [Activity](list.md#activity) | Yes | Always `unknown` | Always `unknown` |

**In an editor** `--model` and `--permission-mode` are refused for each agent, because the editor command does not carry them. What becomes of the name is up to the editor.

What is said here of Codex and pi is as of Codex 0.155.1 and pi 1.11.0.

## Defaults

Your own [global file](../plan-data/configuration.md#files) can name the agent and the place for launches that do not:

```toml
[agents]
default_agent = "claude"
default_place = "background"
```

| Key | Values | Without it |
|---|---|---|
| `default_agent` | `claude`, `codex`, `pi` | `claude` |
| `default_place` | `tmux`, `background`, `editor` | See [above](#which-one-is-used) |

- **They are read when `--agent` or `--place` is missing.** Then a wrong value in either key refuses the launch, and an unknown key in the table is ignored with a warning.
- **A plan repo's `rdm.toml` cannot set them.** It is not read for these two keys.
- **They have to go together.** With `codex` or `pi` and `background`, every launch that names neither is refused.

The same table holds the [editor commands](editors.md#the-commands).

## Environment

| Place | The agent gets |
|---|---|
| `tmux` | The environment of the tmux server, and your `PATH` |
| `background` | What Claude Code makes of yours. rdm runs `claude` in your environment, without `CLAUDE_CODE_CHILD_SESSION` |
| `editor` | What the editor gives it |

So a variable that is set only in your shell, such as `CODEX_HOME`, `PI_CODING_AGENT_DIR` or `CLAUDE_CONFIG_DIR`, does not reach an agent in tmux. Set it there first, with `tmux set-environment`.

**`CLAUDE_CONFIG_DIR` in the background.** Claude Code keeps the sessions of each configuration directory apart, so rdm remembers the value of the launch. For a command that runs with another value, the state of the session is `unknown`, and `focus` and `stop` are [refused](focus-and-stop.md#refusals). The message names the variable. Run the command again with the value of the launch. A command that rdm prints, such as `claude attach`, needs that value too.

Give a full path. rdm takes a relative one from the directory you run rdm in, whatever `--dir` says, so elsewhere it names another configuration.

## Refusals

Nothing is started then. Each exits with 1.

| Message | Cause |
|---|---|
| `` there is no agent `<agent>` … ``, `` there is no place `<place>` … `` | rdm knows none of that name. The message lists the pairs that work |
| `<agent> cannot run in <place> …` | They do not go together. The message lists the places for the agent |
| `this is not a tmux window …` | The place is `tmux`, and `TMUX` is empty or not set |
| ``TMUX is `<value>`, which names no tmux server …`` | The variable holds something that tmux does not write |
| `` <agent> does not take `<option>` … `` | The agent has nothing for it |
| `` the place `editor` cannot pass on `<option>` … `` | `--model` or `--permission-mode` in an editor |
| `` claude has no permission mode `<mode>` … `` | The message lists the modes |
| `cannot read the default agent and place from <path> …` | The global file cannot be read, is not valid, or its `agents` is no table |
| `` cannot use `agents.default_agent` in <path> … ``, `` cannot use `agents.default_place` in <path> … `` | The value is no text, or none of [those there are](#defaults) |
