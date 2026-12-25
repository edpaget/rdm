# pi

rdm brings [the lane](README.md) to the coding agent pi: with a version of most of its skills, and an extension with the tools that they need. pi can take a phase or a task from its plan to `reviewed`, with models of any provider that it knows.

## Skills

`rdm agent-config pi --skills` [installs](distribution.md) eight of them: `rdm-roadmap`, `rdm-do`, `rdm-dispatch-phase`, `rdm-plan-review`, `rdm-review`, `rdm-estimate`, `rdm-revise` and `rdm-land`. A person starts one with `/skill:rdm-do`, for example, or asks for what it does.

`rdm-autopilot`, `rdm-backlog` and `rdm-document` are withheld, because pi cannot run them. If a copy from an older version of rdm is there, the command names it and leaves it, since it may have been changed. pi offers it until someone deletes it.

An installation for the user and one for the project can be there together. pi then uses the extension that it loads first.

## Which copy of a skill runs

pi also reads `.agents/skills`, where rdm puts its [skills for Codex](distribution.md#what-each-host-gets). Some have the same names and do something else. The first of these that exists is used:

1. a version in `.pi/skills` of the project, or another place that pi prefers over `.agents/skills`;
2. the one that was installed with the extension;
3. the one in `.agents/skills`.

That holds when a person types `/skill:<name>`, when a skill starts another one, and in the list of skills that the model sees.

## Tools

| Tool | Does |
|---|---|
| `Workflow` | Runs [`rdm-wf-review-refute-fix`](code-review-engine.md), [`rdm-wf-plan-review`](plan-review-engine.md) or [`rdm-wf-estimate`](batch-engines.md#estimating-a-roadmap), the same files as in Claude Code |
| `Agent` | Starts one agent for a longer job, such as a planner or an implementer, and returns its last message |
| `Skill` | Gives the model the text of a skill, with the arguments for it. A long one comes in parts |

[Agents in pi](pi-agents.md) says how the first two run their agents.

If another extension has a tool with one of these names, pi does not start. One of the two has to be removed.

## What pi does not get

- **A driver for a whole roadmap.** Someone has to start each phase with `rdm-do` or `rdm-dispatch-phase`.
- **[Costs](run-costs.md).** They are counted from the files of Claude Code. A run that was driven from pi [is listed without any](roadmap-costs.md#runs-that-cannot-be-joined).
- **A sandbox.** pi asks nobody before an agent runs a command.

## Settings for Claude behind pi

Claude Code can be the model behind pi, connected over the Agent Client Protocol (ACP). For Claude, a call of `Workflow` or `Agent` is then a call of an MCP tool, and Claude Code gives up on one after a minute. pi would run it to its end, and Claude would never see the result.

`rdm agent-config pi --skills` therefore prints settings for pi's `settings.json`, which set three variables for Claude Code:

| Variable | Value | For |
|---|---|---|
| `MCP_TOOL_TIMEOUT` | `604800000`, which is 7 days | One call |
| `MCP_TIMEOUT` | The same | Connecting |
| `CLAUDE_CODE_MCP_TOOL_IDLE_TIMEOUT` | `0`, which is no limit | A call that shows no sign of life |

They hold for every command that Claude runs in pi. The 7 days are then the longest that one workflow or one agent can take.
