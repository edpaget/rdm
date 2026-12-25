# Agents in pi

rdm's extension for [pi](pi.md) starts each agent as a `pi` process of its own. There are two kinds: the agents that a workflow script starts, which judge something, and roles, such as a planner or an implementer, which do longer work.

| | An agent of a workflow | A role |
|---|---|---|
| Started with | `Workflow` | `Agent` |
| Tools | The shell, and one to give its answer | Those of a pi session, with the user's MCP servers and skills. It has `Skill`, but neither `Workflow` nor `Agent` |
| Works in | The directory of the session | The directory that the call names |
| At once | Eight. The others wait | One. Several calls run one after the other |
| Time limit | [8 hours](#time-limits) | None |
| Returns | An object of the form that the script asks for | Its last message |

Both begin without the conversation that started them. Their rdm commands belong to [the session](../plan-data/sessions.md#pi) of the pi that started them.

## Agents of a workflow

A script runs as in Claude Code. If it gives an agent an option that the extension does not know, the call fails, so that a script does not do something else in pi without anyone noticing.

An answer that does not have the right form, or none at all, is asked for again. After three attempts the agent has failed.

## Roles

A call of `Agent` has to name everything: `description`, `prompt`, `cwd`, `model` and `effort`. Only `timeout_minutes` may be left out. While a role runs, pi shows how long it has been at work and what it wrote last.

## Models and efforts

A model is named `<provider>/<id>`, as `pi --list-models` and `rdm model resolve <step> --host pi` print it. The name has to be complete. If pi does not know it, the extension has pi refresh its lists once, for at most 30 seconds.

An agent of a workflow without a model or an effort has those of the session. pi lowers an effort that a model does not have. The extension [fails the call](#when-a-call-fails) instead.

A model of the provider `acp` is another coding agent, such as Claude Code. It reads the project's instruction files itself, so pi does not send them too.

## Time limits

**An agent of a workflow may run for 8 hours.** That ends one that hangs, and is no budget for the work. The time counts from the start of its process to its accepted answer, and not while it waits for its turn.

`RDM_PI_WORKFLOW_AGENT_TIMEOUT_MINUTES` sets another limit, in the environment in which pi starts: a number of minutes up to 35791, or `0` for none.

**A role has no limit**, because implementing a phase can take hours. The variable does not apply to it. A call can set one with `timeout_minutes`, and does when the user asks for it.

With Claude behind pi, [Claude Code's own limits](pi.md#settings-for-claude-behind-pi) come on top.

## Trust

pi loads the extensions and skills of a project only if the user trusts it. An agent has no more trust than the user gave:

| It works in | pi loads the project's own files |
|---|---|
| The directory of the session | As the session does |
| Another one, such as a worktree | If the user has trusted that directory or one above it, or pi's setting `defaultProjectTrust` allows it |

A role without that trust still works, and has rdm's own skills.

**This does not hold for an agent behind ACP.** Claude Code reads the settings of the checkout it starts in and runs the hooks in them, whatever pi trusts. A branch by [someone who is not trusted](../../standards/threat-model.md#trust-3--source-text-from-a-projects-outside-contributors-is-not-trusted) can run commands that way before the model has read a line.

## Results

A result of up to 48 KiB is returned whole. Of a longer one the model gets the path of a file with all of it, and:

- for a workflow, its `outcome`, `summary` and `reason`;
- for a role, the beginning of its message.

The result of a workflow is in a file in either case.

## When a call fails

**The whole call of `Workflow` fails**, whatever its agents found, when

| Message | Cause |
|---|---|
| `there is no workflow '<name>' …` | pi does not get it, or there is none |
| `pi does not offer the model '<model>' …` | The name is not complete, or the provider is not signed in |
| `'<model>' cannot run at effort '<effort>' …` | The model does not have it |
| `the session has no model` | None is chosen, and the script names none |
| `pi's Workflow tool does not support the option '<option>'` | See [above](#agents-of-a-workflow) |
| `RDM_PI_WORKFLOW_AGENT_TIMEOUT_MINUTES is '<text>', which is not a number of minutes from 0 to 35791` | The setting is wrong |
| `the workflow '<name>' was cancelled` | The user stopped it, or the session ended |

**One agent of a workflow fails** when its process ends early, its model reports an error, it reaches its limit, or it gives no valid answer. The script goes on, and deals with it [as in Claude Code](review-pipeline.md#when-an-agent-fails).

**A call of `Agent` fails** for the same causes, when its directory does not exist, and when its last message is empty or was cut off. The message names the agent and the cause.

What an agent started ends with it, also when the call is cancelled. A process that has left its process group and lost its parent, such as a daemon, stays.
