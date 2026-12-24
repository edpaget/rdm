# pi support

With `rdm agent-config pi --skills`, the
[pi coding agent](https://github.com/earendil-works/pi) can write roadmaps,
review plans and code, estimate phases, act on document reviews and land
reviewed work, with any model that pi offers. The model can also be another
agent, such as Claude Code, connected over the Agent Client Protocol (ACP).

pi cannot implement a phase or task with rdm's skills yet.

## Installing

You need pi 1.11.0 or later, on macOS or Linux.

```bash
rdm agent-config pi --skills --project <PROJECT> --out <dir>   # one project, in <dir>/.pi
rdm agent-config pi --skills --user                            # all projects, in ~/.pi/agent
```

Each writes:

- **Six skills:** `rdm-roadmap`, `rdm-plan-review`, `rdm-review`,
  `rdm-estimate`, `rdm-revise` and `rdm-land`. Start one with
  `/skill:rdm-review`, for example, or ask for what it does.
- **An extension**, in `extensions/rdm/`. Its `Workflow` tool runs rdm's
  workflow scripts, the same files that Claude Code runs, and starts each of
  their agents as a `pi` process of its own.

You can have both installations. pi then uses the extension it loads first, and
warns that each skill exists twice.

**pi loads a project's extensions and skills only if you trust the project.** An
interactive session asks. `pi -p` and the RPC mode do not, and leave them out:
trust the project once with `/trust`, or start pi with `--approve`.

**Five skills are withheld** because pi cannot run them: `rdm-do`,
`rdm-dispatch-phase`, `rdm-autopilot`, `rdm-backlog` and `rdm-document`. Older
versions of rdm did install them. The command names those it finds but leaves
them alone, because you may have edited them. pi still offers them until you
delete them. pi also reads `.agents/skills`, so in a project with rdm's Codex
skills it offers Codex's `rdm-do`, which is not written for pi.

## Connecting Claude

This runs Claude Code behind pi, with your Claude login. pi stays in control:
Claude gets pi's tools and none of its own.

1. Install the ACP provider for pi, and the adapter that makes Claude Code an
   ACP agent. The adapter must be 0.117.1 or later: an older one can run at
   another effort than it reports.

   ```bash
   pi install npm:pi-acp-provider
   npm install -g @agentclientprotocol/claude-agent-acp
   ```
2. Add the settings that `rdm agent-config pi --skills` printed to
   `~/.pi/agent/settings.json`. They are also under [Time limits](#time-limits),
   with the reason for each.
3. Start `pi` once, so that it learns [the models](#the-model-list), and choose
   one, such as `acp/claude/opus`.

pi-acp-provider is a package of its own, not part of rdm. It can connect other
ACP agents too. One of those may keep its own tools for editing files, which pi
cannot take away.

## Models

rdm's skills ask `rdm model resolve <step> --host pi` which model and effort an
agent of a review gets; `rdm-estimate` uses those of your session. The defaults
are Claude over ACP. To use others, set them in the plan repo's `rdm.toml`:

```toml
[models.profiles.pi.large]
model = "openai/gpt-x"
effort = "high"
```

A preset has a side for pi too, `[models.presets.<name>.pi]`. The two presets
that come with rdm do not. See [Model profiles](model-profiles.md).

### The model list

Models are named `<provider>/<id>`, as `pi --list-models` prints them.
`Workflow` accepts only a name from that list, in full. pi itself also takes a
part of a name, and starts with a warning on one it does not know.

A model that is missing makes the tool refresh pi's lists once, for at most 30
seconds, before it fails. If the model is still missing:

- **`acp/…` models come from an agent that runs behind
  [pi-acp-provider](https://github.com/R-Dson/pi-acp-provider)**, and pi learns
  them by asking that agent. An interactive or RPC session does that when it
  starts, and saves the list. `pi -p` and `pi --list-models` only read the
  saved list. Start `pi` once, then look again.
- **Other models** need their provider to be signed in, or declared in pi's
  `models.json`.

An effort that the model does not have also fails the call. pi would otherwise
lower it and say nothing. The efforts are `low`, `medium`, `high`, `xhigh` and
`max`.

rdm treats a model specially when its provider is called `acp`, the name under
which pi-acp-provider registers: the agent behind it, such as Claude Code, reads
the project's instruction files itself, so pi does not send them a second time.
An ACP agent under another provider name gets them twice.

## Time limits

**Each agent of a workflow may run for 8 hours.** The limit ends an agent that
hangs. It is no budget for work: a reviewer that reproduces a defect may build
the project and run its tests. It counts from the start of the agent's process
to its accepted answer, and not while the agent waits for one of the eight
places that run at once. To change it, set
`RDM_PI_WORKFLOW_AGENT_TIMEOUT_MINUTES` in the environment pi starts in, to a
number of minutes up to 35791. `0` removes the limit.

**With Claude behind ACP, Claude's own limits must be raised.** For Claude, one
`Workflow` call is one call of an MCP tool, which Claude gives up on after 60
seconds, and after 300 seconds without a sign of life. pi runs the tool to its
end all the same, and Claude never sees the result. Set this in pi's
`settings.json`:

```json
{ "acp": { "agents": { "claude": { "command": "claude-agent-acp", "env": {
  "MCP_TOOL_TIMEOUT": "604800000", "MCP_TIMEOUT": "604800000",
  "CLAUDE_CODE_MCP_TOOL_IDLE_TIMEOUT": "0" } } } } }
```

`MCP_TOOL_TIMEOUT` is the limit for one call. `MCP_TIMEOUT` is for connecting to
an MCP server, and has only been tried together with the first. The third is
the limit for silence, switched off here. All of them also hold for the commands
that Claude runs in pi, such as a build. The limit is 7 days, enough for 21 agents that hang for their
full 8 hours one after another. If you remove the limit for agents, it is the
only one left.

Measured on 2026-12-24 with these settings, pi 1.11.0, pi-acp-provider 2.1.2 and
claude-agent-acp 0.119.2: a review of a change of ten lines, with ten agents on
`acp/claude/opus`, was one `Workflow` call of 75 seconds, and Claude received
its result. The longest of the agents took 26 seconds. Nothing longer has been
measured with the 7-day values. With limits of 30 minutes, a call of 11 minutes
came through.

## When a call fails

A failure is never reported as a result.

- **The whole call fails** when it is cancelled, or when an agent could not run
  as asked: pi does not offer its model, the model does not have its effort, or
  the script uses an option that the extension does not know. A setting for the
  time limit that is not a number of minutes fails it too. The message names
  what is wrong. Nothing has been reviewed.
- **One agent fails** when its process ends early, its model reports an error,
  it reaches its time limit, or it gives no valid answer in three attempts. The
  script goes on and reports it: a review with a failed reviewer does not
  approve.

When the script finishes, the details of the tool call hold the end of what each
agent's process wrote to stderr. pi keeps them in its session file.

## No sandbox

pi runs commands without asking, with the rights of the account that started
it. An agent of a workflow has the shell and a tool for its answer, and none for
editing files. That prevents accidents, not misuse: the shell can change files
too. A code review also runs the reproductions of the defects it finds, and so
the change's own code, but only when you allow it. Run pi in a container if you
do not trust the change.

## Cancelling

Cancelling a call, or ending pi, ends its agents and the processes they started,
including commands left running in the background. To find these, the extension
keeps a process `yes …/hold-…` in the process group of each command, for as long
as others are in it.

**There is one exception:** a process that has left the process group of its
command, and whose parent has ended, keeps running. A daemon does that, and so
does a command left in the background with `setsid`, `timeout` or job control
(`set -m`). Nothing connects it to the agent any more, so you have to end it
yourself.

If pi itself is killed with SIGKILL, its agents end by themselves, but commands
they left in the background may stay.
