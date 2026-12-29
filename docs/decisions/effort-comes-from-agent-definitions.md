# The effort of an agent comes from a definition

| | |
|---|---|
| **Decided** | 2026-09-23 |
| **Original** | `git show a03a1ec6b9469e52fccfb698237fb0ce229051db:docs/workflow-schemas.md` |

## Decision

A planner or an implementer gets its effort through an agent definition, a file that names it. rdm ships one for each effort. The call that starts the agent names the model. [Agent definitions](../specs/lane/agent-definitions.md) describes the files.

## Why

Claude Code's `Agent` tool has a parameter for the model and none for the effort. What an agent really ran at was read from its transcript, with a second agent without the setting beside it:

| Way of asking for a low effort | What it ran at |
|---|---|
| A definition given on the command line | The effort of the session. The setting was accepted and had no effect |
| A definition in `.claude/agents/` | Low |

There is one definition for each effort and not one for each role, because the effort is all that it has to carry.

Workflow scripts can name the effort in the call, and need no definition.

**What a definition cannot do** is make an agent cheap to start. It can take away tools, but not the project's instructions file, which every agent loads. In this repository that was about 19,000 tokens.

## Rejected

**Starting planners and implementers from a workflow script,** which can name an effort. Planning and implementing would then be steps of a script, though [the driver is a skill](drivers-are-skills.md).

## What would reopen this

A parameter for the effort in the `Agent` tool.
