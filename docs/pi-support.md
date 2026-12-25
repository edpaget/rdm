# pi support

With `rdm agent-config pi --skills`, the
[pi coding agent](https://github.com/earendil-works/pi) can write roadmaps,
take a phase or a task from its plan to `reviewed`, review plans and code,
estimate phases, act on document reviews and land reviewed work, with any model
that pi offers. The model can also be another agent, such as Claude Code,
connected over the Agent Client Protocol (ACP).

pi cannot drive a whole roadmap by itself yet, one phase after another.

## Installing

You need pi 1.11.0 or later, on macOS or Linux.

```bash
rdm agent-config pi --skills --project <PROJECT> --out <dir>   # one project, in <dir>/.pi
rdm agent-config pi --skills --user                            # all projects, in ~/.pi/agent
```

Each writes:

- **Eight skills:** `rdm-roadmap`, `rdm-do`, `rdm-dispatch-phase`,
  `rdm-plan-review`, `rdm-review`, `rdm-estimate`, `rdm-revise` and `rdm-land`.
  Start one with `/skill:rdm-do`, for example, or ask for what it does.
- **An extension**, in `extensions/rdm/`, with three tools:
  - `Workflow` runs rdm's workflow scripts, the same files that Claude Code runs,
    and starts each of their agents as a `pi` process of its own.
  - `Agent` starts one agent for a longer job, such as writing a plan or
    implementing it, and waits for its final message. It is a `pi` process of
    its own too, with the model, the effort and the directory that the call
    names, and with all of pi's tools and your MCP servers. It cannot start
    agents itself. Several calls run one after another.
  - `Skill` gives the model the instructions of a skill with the arguments for
    it, so that one skill can use another. An agent started with `Agent` has it
    too. A skill that is too long for one tool result comes in parts.

You can have both installations. pi then uses the extension it loads first, and
warns that each skill exists twice. If another extension of yours has a tool
called `Workflow`, `Agent` or `Skill`, pi does not start and names the two
extensions: remove one of them.

**Three skills are withheld** because pi cannot run them: `rdm-autopilot`,
`rdm-backlog` and `rdm-document`. Older versions of rdm did install them. The
command names those it finds but leaves them alone, because you may have edited
them. pi still offers them until you delete them.

### Skills for Codex

pi also reads `.agents/skills`, where rdm installs its skills for Codex. For a
skill that both installations have, such as `rdm-do`, the extension makes sure
that pi's copy runs: when you type `/skill:rdm-do`, when the model uses `Skill`,
and in the list of skills that the model sees. A version of your own in the
project's `.pi/skills` comes before both.

### Trust

**pi loads a project's extensions and skills only if you trust the project.** An
interactive session asks. `pi -p` and the RPC mode do not, and leave them out:
trust the project once with `/trust`, or start pi with `--approve`.

**An agent started with `Agent` has only the trust you gave pi.** In the
directory of your session it has what the session has. In any other, such as a
worktree, pi decides by what you saved for that directory or one above it, then
by the setting `defaultProjectTrust`. Without either, the agent works, but
without the project's own `.pi/` and `.agents/skills`, even if you trust the
repository the worktree belongs to. It still gets rdm's own skills, with `Skill`.

To trust all worktrees that rdm makes for a repository, start `pi` once in one of
them and choose "Trust parent folder", which is `<repo>__worktrees`. This covers
every branch checked out there later. Do not do it if you also check out the
branches of people you do not trust: an extension in such a branch would run as
soon as an agent starts there.

**pi's trust does not cover an agent behind ACP.** Claude Code reads the
project's own `.claude/settings.json` wherever it starts, and runs the hooks in
it, also in a directory that pi does not trust. So with an `acp/claude/…` model,
a branch can run commands before the model has read a line. Tried on 2026-12-24
with claude-agent-acp 0.119.2: the `SessionStart` hook of a branch ran, while the
pi extension in the same branch did not. For a branch you do not trust, run pi in
a container.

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

## Doing one phase or task

```
/skill:rdm-do <roadmap> <phase>
/skill:rdm-do --task <task>
```

Your session leads the work. It starts one agent that writes a plan, and after
the plan is approved another one that implements it, in the worktree of the
roadmap or the task. Then it runs the project's checks, has the change reviewed,
has confirmed defects fixed, and marks the item `reviewed`. It does not touch
`main`: `/skill:rdm-land` does that when you ask for it. The plan, the reviews
and what became of each comment are in the plan repo.

**You approve the plan.** pi prints the commands for that and ends its reply. Run
them in another terminal, or in pi with `!` in front, then tell pi to go on. You
can also ask for changes there. Then pi has the plan revised and asks you again.
pi also asks before it records what it did about the comments of a code review.
While it waits for you, the item keeps its status, and you can end the session. To
go on in a new one, give the same command again: it finds the plan and continues
from there. With `pi -p`, each such wait ends the run.

**With `--auto`, nobody is asked.** The plan is reviewed by agents instead, and
pi works on until the item is `reviewed` or it cannot go on:

```bash
pi -p --approve "/skill:rdm-do <roadmap> <phase> --auto"
```

**When pi cannot go on, it parks the item** in either mode: it sets it to
`blocked` with the reason. That happens, for example, when

- the plan contradicts the intent of the roadmap, or is still not approved after
  two revisions,
- the project's checks fail in the same way after a fix, or no command for them is
  known,
- a reviewer's claim could not be checked, or a serious defect is still there
  after four rounds of fixes,
- pi does not offer the model, or an agent failed for a reason that another
  attempt does not remove,
- the plan repo requires approved reviews for `reviewed`, and one is missing.

`rdm review blocked` lists what is parked, with the reasons. When you have dealt
with one, start the item again with the same command.

In both modes, pi asks nothing before it runs a command (see
[No sandbox](#no-sandbox)).

## Time limits

**Each agent of a workflow may run for 8 hours.** The limit ends an agent that
hangs. It is no budget for work: a reviewer that reproduces a defect may build
the project and run its tests. It counts from the start of the agent's process
to its accepted answer, and not while the agent waits for one of the eight
places that run at once. To change it, set
`RDM_PI_WORKFLOW_AGENT_TIMEOUT_MINUTES` in the environment pi starts in, to a
number of minutes up to 35791. `0` removes the limit.

**With Claude behind ACP, Claude's own limits must be raised.** For Claude, one
`Workflow` or `Agent` call is one call of an MCP tool, which Claude gives up on
after 60 seconds, and after 300 seconds without a sign of life. pi runs the tool
to its end all the same, and Claude never sees the result. Set this in pi's
`settings.json`:

```json
{ "acp": { "agents": { "claude": { "command": "claude-agent-acp", "env": {
  "MCP_TOOL_TIMEOUT": "604800000", "MCP_TIMEOUT": "604800000",
  "CLAUDE_CODE_MCP_TOOL_IDLE_TIMEOUT": "0" } } } } }
```

`MCP_TOOL_TIMEOUT` is the limit for one call. `MCP_TIMEOUT` is for connecting to
an MCP server, and has only been tried together with the first. The third is the
limit for silence, switched off here. All of them also hold for the commands
that Claude runs in pi, such as a build. The limit is 7 days, enough for 21
agents that hang for their full 8 hours one after another. If you remove the
limit for agents, it is the only one left.

**An agent started with `Agent` has no time limit**, because implementing a phase
can take hours. The variable above does not apply to it. The model can give one
call a limit, `timeout_minutes`, when you ask for one. With Claude behind ACP,
the 7 days are the limit for each such agent.

Measured on 2026-12-24 with these settings, pi 1.11.0, pi-acp-provider 2.1.2 and
claude-agent-acp 0.119.2: a review of a change of ten lines, with ten agents on
`acp/claude/opus`, was one `Workflow` call of 75 seconds, and Claude received
its result. The longest of the agents took 26 seconds. A single tool call that
was silent for 62 minutes came through as well, with Claude Code 2.1.358 and a
stand-in for the model. Nothing longer has been measured.

## When a call fails

A failure is never reported as a result.

- **The whole call fails** when it is cancelled, or when an agent could not run
  as asked: pi does not offer its model, the model does not have its effort, or
  the script uses an option that the extension does not know. A setting for the
  time limit that is not a number of minutes fails it too. The message names
  what is wrong. Nothing has been reviewed.
- **One agent of a workflow fails** when its process ends early, its model reports an error,
  it reaches its time limit, or it gives no valid answer in three attempts. The
  script goes on and reports it: a review with a failed reviewer does not
  approve.

- **A call of `Agent` fails** when it is cancelled, when the directory does not
  exist, when pi does not offer the model or the effort, when the process ends
  early, when the model reports an error, when the limit of the call is reached,
  or when the last message is empty or was cut off. The message names the agent
  and the cause.

The details of the tool call hold the end of what each agent's process wrote to
stderr, for `Workflow` only when the script finishes. pi keeps them in its
session file.

## No sandbox

pi runs commands without asking, with the rights of the account that started
it. An agent started with `Agent` edits files and runs commands, as your own
session does. An agent of a workflow has the shell and a tool for its answer, and
none for editing files. That prevents accidents, not misuse: the shell can change
files too. A code review also runs the reproductions of the defects it finds, and so
the change's own code, but only when you allow it. Run pi in a container if you
do not trust the change.

## Cancelling

Cancelling a call, or ending pi, ends its agents and the processes they started,
including commands left running in the background and the MCP servers of an agent
started with `Agent`. To find the commands, the extension keeps a process
`yes …/hold-…` in the process group of each one, for as long as others are in it.

**There is one exception:** a process that has left the process group of its
command, and whose parent has ended, keeps running. A daemon does that, and so
does a command left in the background with `setsid`, `timeout` or job control
(`set -m`). Nothing connects it to the agent any more, so you have to end it
yourself. An MCP server or another pi extension that an agent started with
`Agent` loads can leave such a process too, and there it is enough that the
process is in a group of its own and has lost its parent.

If pi itself is killed with SIGKILL, its agents end by themselves, but commands
they left in the background may stay.
