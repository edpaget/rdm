# pi support

With `rdm agent-config pi --skills`, the
[pi coding agent](https://github.com/earendil-works/pi) can write roadmaps,
take a phase or a task from its plan to `reviewed`, work through a whole roadmap,
review plans and code, estimate phases, act on document reviews and land reviewed
work, with any model that pi offers. The model can also be another agent, such as
Claude Code, connected over the Agent Client Protocol (ACP).

## Installing

You need pi 1.11.0 or later, on macOS or Linux.

```bash
rdm agent-config pi --skills --project <PROJECT> --out <dir>   # one project, in <dir>/.pi
rdm agent-config pi --skills --user                            # all projects, in ~/.pi/agent
```

Each writes:

- **Nine skills:** `rdm-roadmap`, `rdm-do`, `rdm-dispatch-phase`,
  `rdm-autopilot`, `rdm-plan-review`, `rdm-review`, `rdm-estimate`, `rdm-revise`
  and `rdm-land`. Start one with `/skill:rdm-do`, for example, or ask for what it
  does.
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

**Two skills are withheld** because pi cannot run them: `rdm-backlog` and
`rdm-document`. Older versions of rdm did install them. The command names those it
finds but leaves them alone, because you may have edited them. pi still offers
them until you delete them.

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
pi extension in the same branch did not. Do not start an agent on such a branch
in your own account. [A container](#running-pi-in-a-container) limits what the
branch can reach, but only to what you put into it.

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

To leave such a run alone, start it as [Unattended runs](#unattended-runs) says.

**When pi cannot go on, it parks the item** in either mode: it sets it to
`blocked` with the reason. That happens, for example, when

- the plan contradicts the intent of the roadmap, or is still not approved after
  two revisions,
- the project's checks fail in the same way after a fix, or no command for them is
  known,
- a reviewer's claim could not be checked, or a serious defect is still there
  after four rounds of fixes,
- an agent worked to its end twice and gave nothing usable,
- the plan repo requires approved reviews for `reviewed`, and one is missing.

`rdm review blocked` lists what is parked, with the reasons. When you have dealt
with one, start the item again with the same command.

**When the tools fail, nothing is parked.** A usage limit, a missing login or a lost
connection says nothing about the work (see [When a call fails](#when-a-call-fails)).
pi stops, says why, and leaves the item's status as it was. Remove the cause and give
the same command again.

In both modes, pi asks nothing before it runs a command (see
[No sandbox](#no-sandbox)).

## Working through a roadmap

```
/skill:rdm-autopilot <roadmap> [--max-phases <n>]
```

pi rates the phases that have no difficulty yet. Then it takes the phases in
order, each as `/skill:rdm-do … --auto` would, until none is left or it has to
stop. At the end it prints which phases are done, which are parked, and why it
stopped. The same without a session of your own, for hours in which nobody looks:
[Unattended runs](#unattended-runs).

- **Nobody is asked.** Agents review the plans.
- **It stays on the roadmap you name**, and does not touch `main`. The reviewed
  phases are on the branch `roadmap/<roadmap>` until you ask for
  `/skill:rdm-land`.
- **`--max-phases <n>` limits how many phases one run takes.** Without it, a run
  ends after 50.
- **A parked phase stops the run, and the next run too.** Later phases would build
  on work that is known to be unfinished. Look at the reason with
  `rdm review blocked`, deal with it, then either have the phase finished with
  `/skill:rdm-do <roadmap> <phase> --auto`, or set it back to `in-progress` and
  start the roadmap again.

To go on after any stop, give the same command again. What is done is recorded in
rdm, not in the session.

### Why a run stopped

| Reason | What it means | What to do |
| --- | --- | --- |
| `nothing` | No phase is left to work on. | Land the reviewed work. |
| `escalated (<phase>)` | This phase is parked, now or since an earlier run. | Deal with it, as above. |
| `budget` | The limit of `--max-phases`, or of 50, is reached. | Start again for more. |
| `blocked-on-dependencies` | A roadmap that this one depends on is not done. | Finish that one first. |
| `plan-only-exhausted` | With `--plan-only`, the next phase has its plan already. | Start again without `--plan-only` to have it implemented. |
| `tool-failure (<phase>)` | The tools failed, not the work, for example at a usage limit. The phase stays `in-progress`. | Remove the cause and start again. |
| `unparseable` | pi could not read rdm's answer about the next phase. | Run `rdm next --roadmap <roadmap>` and look at what it says. |

Each run is recorded. `rdm run list --roadmap <roadmap>` lists the runs, and
`rdm run show <id>` prints the phases of one, how each ended and why the run
stopped. A run that stays `open` ended before pi could close it, for example
because its session was ended. When recording fails, the phases go on all the
same. `rdm cost` cannot count what a run of pi used.

### One session for the whole run

All phases of a run are led from one session. pi summarizes it when it gets long,
and then reads from the record of the run where it was. That works as long as the
model follows the skill. To avoid it, keep the sessions short: give
`--max-phases 1` and start a new session for each phase.

No run over several phases has been measured yet.

## Unattended runs

One command works through a roadmap while nobody watches:

```bash
pi -p --approve --model acp/claude/opus "/skill:rdm-autopilot <roadmap>" < /dev/null > autopilot.log 2>&1
```

- **`-p`** runs without a session on the screen. pi writes its last message, the
  summary, at the end, so the log stays empty until then.
- **`< /dev/null`** gives it an empty input. Where the input stays open, as it does
  under some schedulers and scripts, pi would wait for its end before it does anything.
- **`--approve`** lets pi load the skills and the extension from the project's `.pi`.
  With the installation for all projects, or in a project you trusted with `/trust`,
  you can leave it out (see [Trust](#trust)).
- **`--model`** is the model that leads the run. The agents get theirs from rdm (see
  [Models](#models)).

For one phase or task, use `"/skill:rdm-do <roadmap> <phase> --auto"` as the prompt.

### Before you start it

- **Start `pi` once without `-p`**, so that it knows the models (see
  [The model list](#the-model-list)).
- **Raise Claude's own limits**, if Claude is behind pi (see
  [Time limits](#time-limits)). Without that, Claude gives up on a long review or
  implementation. pi does not notice, runs it to the end, and nobody reads the result.
  Nothing wrong is recorded then, because these tools write nothing to the plan repo
  themselves, but the time is lost.
- **Keep the machine awake.** Sleep cuts the connection to the model.

### The rights it has

It has all the rights of your account, and asks nothing: see
[No sandbox](#no-sandbox) and [Trust](#trust). [In a container](#running-pi-in-a-container)
it reaches only what you mount. The command there is the same, without `--approve`:

```bash
docker run --rm --init … pi-rdm -p --model acp/claude/opus "/skill:rdm-autopilot <roadmap>" > autopilot.log 2>&1
```

### How it ended

Read the summary in the log, or `rdm run list --roadmap <roadmap>` and
`rdm run show <id>`. [Why a run stopped](#why-a-run-stopped) explains the reasons.

The exit status says only how pi ended. It is 0 when the leading model finished its
last message, also when the roadmap is not done. It is 1 when that message ended with
an error, such as a usage limit of the leading model itself; the log then ends with
the error and has no summary. After SIGTERM it is 143, and after SIGHUP 129.

### Going on after a stop

Remove the cause, then give the same command again. That holds after a failure of the
tools, and also when pi was killed or the machine went down. The new run finds in rdm
and in the worktree what is there: the phase, which is still `in-progress`, its plan,
also one that waits for its review, the open review, the commits, and the files that
a stopped agent left uncommitted. It goes on from there. A phase that is parked needs
you first, as [above](#working-through-a-roadmap).

An ended run can leave things behind, none of which stops the next one:

| Left over | What to do |
| --- | --- |
| A run record that stays `open` | Nothing. |
| A draft review, from a save that was cut off | It counts for nothing. Look at it, and delete it with `rdm review delete <id>`. |
| Changes in the plan repo that the ended session did not commit | The new run sees them, but does not commit them. Find them with `rdm session list`, and commit them with `rdm commit --changeset <id>`. |
| A throwaway worktree of a review | Nothing. rdm deletes it when it makes another more than a day later. |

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

A failure is never reported as a result, and a failure of the tools is told apart
from a problem with the work.

- **A tool failure** fails the whole call of `Workflow` or `Agent`. Its text begins
  with `Tool failure`, names the agent and the cause, and passes on what the model's
  provider said. Nothing has been decided about the work. These are tool failures:
  - an agent's process ends early or reaches its time limit,
  - its model reports an error, such as a lost connection, a usage limit or a missing
    login,
  - pi does not offer the model or the effort,
  - the directory for an agent, or the workflow, does not exist,
  - a script uses an option that the extension does not know, or the setting for the
    time limit is not a number of minutes,
  - the call is cancelled.
- **An agent that gave nothing usable** worked to its end: it gave no valid answer in
  three attempts, or its last message is empty or was cut off. In a workflow, the
  script goes on and reports it: a review with such a reviewer does not approve. A
  call of `Agent` fails, without the words `Tool failure`.
- **A script that cannot go on** fails the call of `Workflow`, also without those
  words, for example when it was called with the wrong arguments.

pi itself repeats a request three times when its provider had a passing problem, so
such an error has outlasted that. One failed agent ends the others of its workflow,
and a second call starts them all again.

rdm's skills react to a tool failure by trying once more when the cause may have
passed, and then stopping. They do not park the item, whose status stays as it was.

The details of the tool call hold the end of what each agent's process wrote to
stderr, also when the call failed. pi keeps them in its session file.

## No sandbox

pi runs commands without asking, with the rights of the account that started
it. An agent started with `Agent` edits files and runs commands, as your own
session does. An agent of a workflow has the shell and a tool for its answer, and
none for editing files. That prevents accidents, not misuse: the shell can change
files too. A code review also runs the reproductions of the defects it finds, and so
the change's own code, but only when you allow it. If you do not trust the change, or
let pi work unwatched, [run pi in a container](#running-pi-in-a-container).

## Running pi in a container

A container limits what the commands of pi and its agents can reach. That matters
most for a run with `--auto`, which nobody watches.

**What it limits.** Commands see only the directories you mount and the variables
you pass: not your home directory, your SSH keys, your other projects or the
processes of your machine. When the container ends, every process in it ends.

**What it does not limit.** A command in the container can still

- change or delete everything you mount: the repository with all its branches, and
  the plan repo. That includes `.git/config` and `.git/hooks`, from which git runs
  commands on your machine the next time you use the repository there,
- read the login token, which an agent needs, and send it somewhere,
- use the network: the internet, and what your machine lets the container reach.

**pi's trust setting is no protection here.** With an `acp/claude/…` model, the
hooks in a branch's `.claude/settings.json` run as soon as an agent starts in its
checkout, also when pi does not trust the project (see [Trust](#trust)). Tried in
this container: such a hook read the login token and listed the plan repo. So for
a branch of somebody you do not trust,

- mount clones that you made for this purpose, of the repository and of the plan
  repo, and read what changed before you use them outside the container,
- pass a token that you can revoke, and revoke it afterwards.

### The image

You need a release of rdm later than 0.25.0, which has neither the extension nor
these skills. Its Linux binary needs glibc 2.39 or later, so the image is based on
Debian 13. The one in pi's own documentation, Debian 12, is too old for it.

Put the settings that `rdm agent-config pi --skills` prints into a file
`settings.json` (they are also under [Time limits](#time-limits)), and next to it
this `Dockerfile`:

```dockerfile
FROM node:24-trixie-slim

RUN apt-get update \
  && apt-get install -y --no-install-recommends ca-certificates git procps ripgrep xz-utils \
  && rm -rf /var/lib/apt/lists/*

# Add here what your project's build, tests and git hooks need.

RUN npm install -g @edpaget/rdm @earendil-works/pi-coding-agent @agentclientprotocol/claude-agent-acp

# The user of the container gets your user id, and so owns what you mount.
ARG UID=1000
RUN usermod --uid "$UID" node
USER node

COPY --chown=node settings.json /home/node/.pi/agent/settings.json
RUN pi install npm:pi-acp-provider && rdm agent-config pi --skills --user

ENTRYPOINT ["pi"]
```

```bash
docker build -t pi-rdm --build-arg UID="$(id -u)" .
```

`--user` installs rdm's skills for every project in the container, so pi does not
have to trust yours to have them. Leave `defaultProjectTrust` as it is: pi then
leaves out a project's own `.pi/` wherever it cannot ask. Set it to `always` only
if you trust every branch of the repository. Otherwise an extension in a
contributor's branch runs as soon as an agent starts there, with the token and the
mounted repositories in its reach.

### Starting it

Get a token for your Claude login with `claude setup-token`, and put it into the
variable `CLAUDE_CODE_OAUTH_TOKEN`. Do not mount `~/.claude`: it holds your own
login, your settings and your sessions of all projects.

```bash
repo=$HOME/work/shop/shop     # your repository
plan=$HOME/work/shop-plans    # your plan repo

docker run --rm -it --init \
  -v "$(dirname "$repo"):$(dirname "$repo")" \
  -v "$plan:$plan" -e RDM_ROOT="$plan" \
  -v pi-rdm:/home/node/.pi/agent \
  -e CLAUDE_CODE_OAUTH_TOKEN \
  -e GIT_AUTHOR_NAME="$(git config user.name)" -e GIT_AUTHOR_EMAIL="$(git config user.email)" \
  -e GIT_COMMITTER_NAME="$(git config user.name)" -e GIT_COMMITTER_EMAIL="$(git config user.email)" \
  -w "$repo" pi-rdm
```

- **The directory that holds the repository is mounted, at the same path.** rdm
  puts worktrees beside the repository, in `<repo>__worktrees`, and git records
  their absolute paths. Everything else in that directory is within reach too, so
  give the repository a directory of its own.
- **The volume `pi-rdm` keeps the list of models and your sessions.** pi learns
  Claude's models only in an interactive session, so start one first, as above.
  Docker fills the volume from the image only while it is empty: after you build
  the image again, remove it with `docker volume rm pi-rdm`. That deletes the
  sessions too.
- **If git reports "dubious ownership"**, the user ids differ. Build the image with
  the id that owns the repositories, or add them to git's `safe.directory` in the
  container.

For a run without questions, leave out `-it` and add the prompt at the end, as for
any of the [Unattended runs](#unattended-runs). With `-i` but no `-t`, pi would wait
for the end of its input before it does anything:

```bash
docker run --rm --init … pi-rdm -p "/skill:rdm-do <roadmap> <phase> --auto"
```

You can approve a plan from your own machine, because it is the same plan repo. The
container has no login for your git remotes, so push from there too.

Tried on 2026-12-24 with Docker 29.10.1 on an ARM Mac, pi 1.11.0, pi-acp-provider
2.1.2 and claude-agent-acp 0.119.2: `pi --list-models`, `rdm roadmap list`, a
worktree, and commits in both repositories. rdm was built from source, because the
release does not exist yet. Claude started and answered with a made-up token and a
stand-in for its API. Not tried: a real login, a whole phase, and a Linux host.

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
