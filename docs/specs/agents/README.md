# Agent sessions

`rdm agent` starts an interactive coding agent on a prompt, in a directory that you name, and finds the session again later. You can read along, answer the agent's questions and type to it. [Starting agents](../../guides/agent-sessions.md) is a guide to setting this up.

The agent is Claude Code (`claude`), Codex (`codex`) or pi (`pi`). It runs in a window of tmux, in the background without a terminal, or in your editor. The agent you start must be installed, and tmux for a session in tmux.

## The commands

| Command | What it does |
|---|---|
| `rdm agent launch` | [Starts](launching.md) a session |
| `rdm agent list` | [Lists](list.md) the sessions, whether each is alive and what it is doing |
| `rdm agent focus <session>` | [Goes to](focus-and-stop.md#going-to-it) a session, or says how to attach to it |
| `rdm agent stop <session>` | [Ends](focus-and-stop.md#ending-it) a session, and leaves its directory as it is |
| `rdm agent register` | Puts a session that an editor started by itself [on the list](editors.md#registering-a-session) |
| `rdm agent unregister <session>` | Takes a session in an editor [off the list](editors.md#when-a-session-ends) |

- **Each takes `--format`,** with `human`, `json`, `table` or `markdown`, and [`--no-index`](../server/starting.md#flags). Warnings go to stderr, with `json` as well.
- **None needs a plan repo or a project,** and none changes plan data. But if the plan repo in use [refuses every command](../plan-data/repo-requirements.md#refusals), for example because it needs a newer rdm, these are refused too.
- **They act on the machine they run on.** Each is an operation of the same name, such as `agent.launch`, and `rdm serve` [refuses them](../server/operation-policy.md#local-operations).

## Pages

| Page | Covers |
|---|---|
| [Launching](launching.md) | Starting a session, directories that are not trusted, and starts that are not certain |
| [Prompts](prompts.md) | What a prompt may be, and who can read it |
| [Places and agents](places.md) | Where a session runs and as which agent, the defaults, and the environment it gets |
| [Labels](labels.md) | Launching without starting the same work twice |
| [Listing](list.md) | States, activity, the JSON of a session, and what rdm records |
| [Focus and stop](focus-and-stop.md) | Going to a session, and ending it |
| [Editors](editors.md) | What rdm and an editor have to agree on |

## The example setup

The examples run where this script was run, each page in a fresh copy. `my-editor` stands for a command that asks an editor to open or show a session. This one does nothing and reports success, so no agent is started.

```sh setup
export XDG_CONFIG_HOME="$PWD/config" XDG_STATE_HOME="$PWD/state"
mkdir -p config/rdm code
printf '#!/bin/sh\nexit 0\n' >my-editor && chmod +x my-editor
cat >config/rdm/config.toml <<END
[agents]
editor_command = ["$PWD/my-editor", "open"]
editor_focus_command = ["$PWD/my-editor", "show"]
END
```
