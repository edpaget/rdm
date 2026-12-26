# pi

rdm brings [the lane](README.md) to the coding agent pi: with a version of most of its skills, and an extension with the tools that they need. pi can take a phase or a task from its plan to `reviewed`, and work through [a whole roadmap](autopilot.md), with models of any provider that it knows.

## Skills

`rdm agent-config pi --skills` [installs](distribution.md) ten of them: `rdm-roadmap`, `rdm-do`, `rdm-dispatch-phase`, `rdm-autopilot`, `rdm-plan-review`, `rdm-review`, `rdm-estimate`, `rdm-revise`, `rdm-land` and `rdm-sweep`. A person starts one with `/skill:rdm-do`, for example, or asks for what it does.

`rdm-backlog` and `rdm-document` are withheld, because pi cannot run them. If a copy from an older version of rdm is there, the command names it and leaves it, since it may have been changed. pi offers it until someone deletes it.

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
| `Workflow` | Runs [`rdm-wf-review-refute-fix`](code-review-engine.md), [`rdm-wf-plan-review`](plan-review-engine.md), [`rdm-wf-estimate`](batch-engines.md#estimating-a-roadmap) or [`rdm-wf-standards-sweep`](sweep.md), the same files as in Claude Code |
| `Agent` | Starts one agent for a longer job, such as a planner or an implementer, and returns its last message |
| `Skill` | Gives the model the text of a skill, with the arguments for it. A long one comes in parts |

[Agents in pi](pi-agents.md) says how the first two run their agents.

If another extension has a tool with one of these names, pi does not start. One of the two has to be removed.

## After a compaction

pi summarizes a session that gets long, and the instructions of the skills are lost in that. Each request to the model that follows then has one more message. It names the skills that were in use, with their arguments, in the order in which they were entered, and says to load them again before anything else. It stands behind what pi kept of the conversation. The session does not store it, and it is right in a resumed or forked session too. If no skill was in use, nothing is added.

Sessions of a person have this, and so do the agents that `Agent` starts.

| What happened before the compaction | Effect on the skills in use |
|---|---|
| A person typed `/skill:<name>`, also while the model was at work | It is added |
| A person stopped the model and typed `/skill:<name>` next | It is the only one |
| `Skill` gave the first part of a skill | It is added |
| A skill in use was entered again with the same arguments | None |
| A skill in use was entered again with other arguments | It is dropped, with those that `Skill` loaded after it, up to the next one that a person typed. Then it is added |
| `Skill` failed | None |

Nothing tells when a skill has ended, so one that has can be named too. The message therefore says to leave out one whose work has ended or was given up, and one whose instructions are still there in full.

Two skills whose work could go on are not named: one that a person stopped before they typed another, and one whose work had not ended, such as one waiting for an answer, when the same skill was started for something else. A person takes up such work again by giving its command again.

The message does not say where the work stood. That is read from rdm, which has the plan, the reviews, the status and [the record of the run](../plan-data/run-file.md).

## The sessions of a run

For [the costs of a run](roadmap-costs.md), rdm's extension notes each session in which a model is asked, before it is. It names them to every command that pi runs, in `RDM_RUN_SESSION_UUIDS`, and the `rdm run` commands [add them to their run](../plan-data/run-file.md#session). So an agent is in the record from the next of these commands on.

| Who asks the model | Noted is |
|---|---|
| An agent behind pi that is connected over ACP, such as Claude Code | The id of its ACP session. For Claude Code that is the name of the transcript |
| pi itself, for a model of any other provider | The id of pi's session, for which there is no transcript of Claude Code |

This holds for the main session and for every agent that pi starts.

- **The ids are kept with pi's session.** One that is resumed has all of them, a fork those of its past, and a new one none. An id stays as long as the session, so a run can also name a session that was used only before it.
- **The variable has the last 1,000.** The earlier ones are in the record by then.
- **Only commands that pi runs see the current list.** An agent that runs commands in a shell of its own, as Codex can, sees the list as it was when that agent started.

No work stops because a session could not be noted.

Only what Claude Code used is counted. When other agents or models worked on a run too, the report [says so of the run](roadmap-costs.md#runs-that-cannot-be-joined). It does not say so of:

- the summary that pi has written when a session gets long;
- the sessions since the last `rdm run` command, if pi was killed and nobody resumes its session. The run then stays `open (incomplete)`;
- an id that pi could not store or pass on, for example because the disk is full;
- an agent with a shell of its own that goes on with a run of Claude Code, if pi runs no `rdm run` command after it.

## What pi does not get

- **A sandbox.** pi asks nobody before an agent runs a command.

## Settings for Claude behind pi

Claude Code can be the model behind pi, connected over the Agent Client Protocol (ACP). For Claude, a call of `Workflow` or `Agent` is then a call of an MCP tool, and Claude Code gives up on one after a minute. pi runs it to its end all the same, and Claude gets the result only [when it makes the same call again](pi-agents.md#when-the-agent-behind-pi-gives-up).

`rdm agent-config pi --skills` therefore prints settings for pi's `settings.json`, which set three variables for Claude Code:

| Variable | Value | For |
|---|---|---|
| `MCP_TOOL_TIMEOUT` | `604800000`, which is 7 days | One call |
| `MCP_TIMEOUT` | The same | Connecting |
| `CLAUDE_CODE_MCP_TOOL_IDLE_TIMEOUT` | `0`, which is no limit | A call that shows no sign of life |

They hold for every command that Claude runs in pi. The 7 days are then the longest that one workflow or one agent can take.
