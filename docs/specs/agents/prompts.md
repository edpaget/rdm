# Prompts

The prompt of `rdm agent launch` is the text that the agent starts on. rdm hands it over as one argument and changes nothing in it. A prompt that the agent would take for something else is refused.

## How it arrives

Quotes, line breaks, `$` and a `-` at the start stay as they are, once your own shell has passed them on. A long prompt can be kept in a file and given as `--prompt "$(cat prompt.md)"`.

In an editor, your [editor command](editors.md#opening-a-session) gets the prompt unchanged. What the agent then gets is up to the editor.

The agents themselves give a meaning to some first characters. This is as of Codex 0.155.1 and pi 1.11.0:

| Agent | A `/` at the start | To name a skill |
|---|---|---|
| `claude` | Runs the skill or command of that name | `/<skill>` |
| `codex` | Is plain text | `$<skill>` |
| `pi` | Runs a skill, a prompt template or the command of an extension | `/skill:<skill>` |

## Who can read it

The prompt is not secret. It is an argument of the agent's command, so other users of the machine can read it in the list of processes (`ps`) while the session runs. Put a password or a token in a file that only you can read, and name that file in the prompt.

rdm does not [record](list.md#what-is-recorded) the prompt.

## How long it can be

| Place | Limit |
|---|---|
| `tmux` | About 16 kB for the whole command, which the prompt is part of |
| `background`, `editor` | That of the operating system for a command. `rdm agent launch` is such a command itself, so your shell may refuse it before rdm runs |

For more, put the text in a file, and tell the agent in the prompt to read it.

## Refusals

Nothing is started then. The rules for each agent hold in every place, also in an editor, because rdm cannot know how the editor passes the prompt on. They hold as well for a launch whose [label](labels.md) is in use. Each exits with 1.

| Message | Agent | Cause |
|---|---|---|
| `the prompt is empty …` | All | The prompt has nothing in it but blanks |
| `the prompt is a single lowercase word …` | `claude` | It begins with a lowercase letter and has only those and dashes, as in `status`. Claude Code would run its subcommand of that name. Add a word |
| `` the prompt begins with `!` … `` | `codex` | Codex would run the rest as a shell command at once, outside its sandbox and without asking. Put a word before it |
| `` the prompt begins with `@` … `` | `pi` | pi would take it for the name of a file to include. Put a word before it |
| `the prompt is too long to pass on …` | All | It is over the [limit](#how-long-it-can-be) |

What Codex does with `!` was seen in 0.155.1, and is in the source of 0.156.0, 0.157.0 and 0.180.0.

A prompt that is exactly `--offline` is not refused. pi gets it, and also switches to its offline mode.
