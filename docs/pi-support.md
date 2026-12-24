# pi support

`rdm agent-config pi --skills` installs an extension for the
[pi coding agent](https://github.com/earendil-works/pi). Its `Workflow` tool
runs rdm's workflow scripts, the same files that Claude Code runs, and starts
each of their agents as a `pi` process of its own.

A failure is never reported as a result. When an agent could not run as asked,
because of its model, its effort or one of its options, or when the call is
cancelled, the whole call fails. An agent that exits, runs out of time or gives
no valid answer in three attempts fails by itself, and the script reports it: a
review with a failed reviewer does not approve.

## The model list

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
lower it and say nothing.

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

That is 7 days, enough for 21 agents that hang for their full 8 hours one after
another.

Measured on 2026-12-24 with these settings, pi 1.11.0, pi-acp-provider 2.1.2 and
claude-agent-acp 0.119.2: a review of a change of ten lines, with ten agents on
`acp/claude/opus`, was one `Workflow` call of 75 seconds, and Claude received
its result. The longest of the agents took 26 seconds. Nothing longer has been
measured with the 7-day values. With limits of 30 minutes, a call of 11 minutes
came through.

## Cancelling

Cancelling a call, or ending pi, ends its agents and everything they started,
including commands left running in the background. One kind of process
survives: one that has moved into a session of its own, as `setsid` or a daemon
does, and whose parent has ended. Nothing then connects it to the agent.

If pi itself is killed with SIGKILL, its agents end by themselves, but commands
they left in the background may stay.
