# Using rdm with pi

With the [pi coding agent](https://github.com/earendil-works/pi) you can plan, implement, review, estimate and land, with any model that pi offers. That can also be another agent, such as Claude Code. What rdm brings to pi, and what it leaves out, is in [pi](../specs/lane/pi.md).

**pi asks nobody before it runs a command,** and neither do its agents. If you do not trust a change, or let pi work unwatched, [run it in a container](pi-in-a-container.md).

## Installing

You need pi 1.11.0 or later, on macOS or Linux.

```bash
rdm agent-config pi --skills --project <PROJECT> --out <dir>   # one project, in <dir>/.pi
rdm agent-config pi --skills --user                            # all projects, in ~/.pi/agent
```

- **If it names old skills,** such as `Left … from an older installation`, delete them, unless you still need them. pi offers them although it cannot run them.
- **If pi does not start** and names two extensions, another one has a tool called `Workflow`, `Agent` or `Skill`. Remove one of the two.
- **If pi warns that each skill exists twice,** rdm is installed for the project and for yourself. pi uses the extension that it loads first.

### Trusting a project

pi loads the extensions and skills of a project only if you trust it. An interactive session asks. `pi -p` does not, and leaves them out. Trust the project once with `/trust`, or start pi with `--approve`.

The agents work in worktrees, which are directories of their own. They have rdm's skills there in any case, but the project's own only if you trust the worktree. To trust all worktrees that rdm makes for a repository, start `pi` once in one of them and choose "Trust parent folder", which is `<repo>__worktrees`.

Do not do that if you also check out branches of people you do not trust. An extension in such a branch would run as soon as an agent starts there. With Claude behind pi, [a hook in the branch runs even without trust](../specs/lane/pi-agents.md#trust).

## Connecting Claude

This runs Claude Code behind pi, with your Claude login, over the Agent Client Protocol (ACP). pi stays in control: Claude gets pi's tools and none of its own.

1. Install the provider for pi, and the adapter that makes Claude Code an ACP agent. The adapter must be 0.117.1 or later. An older one can run at another effort than it reports.

   ```bash
   pi install npm:pi-acp-provider
   npm install -g @agentclientprotocol/claude-agent-acp
   ```
2. Add the settings that `rdm agent-config pi --skills` printed to `~/.pi/agent/settings.json`. Without them Claude gives up on a review [after a minute](../specs/lane/pi.md#settings-for-claude-behind-pi).
3. Start `pi` once, so that it learns the models, and choose one, such as `acp/claude/opus`.

The [provider](https://github.com/R-Dson/pi-acp-provider) is not part of rdm. It can connect other ACP agents too. Such an agent may keep its own tools for editing files, which pi cannot take away.

## Choosing models

rdm picks the model and the effort of each step. For pi the defaults are Claude over ACP. To use others, set them in the plan repo's `rdm.toml`:

```toml
[models.profiles.pi.large]
model = "openai/gpt-x"
effort = "high"
```

`rdm model show --host pi` prints what each step gets. See [the model settings](../specs/lane/model-settings.md).

### The model list

`pi --list-models` prints the models, each as `<provider>/<id>`. rdm's settings need the whole name. If a call fails because pi does not offer a model that should be there:

- **For an `acp/…` model,** start `pi` once and look again. An interactive session asks the agent for its models and saves the list. `pi -p` and `pi --list-models` read what was saved.
- **For any other model,** sign in to its provider, or declare it in pi's `models.json`.

If the model does not have the effort, set one that it has.

## Doing one phase or task

```
/skill:rdm-do <roadmap> <phase>
/skill:rdm-do --task <task>
```

Your session has a plan written, and after its approval has it implemented in the worktree of the roadmap or the task. Then it runs the project's checks, has the change reviewed, has defects fixed, and marks the item `reviewed`. [Dispatching a phase](../specs/lane/dispatch.md) describes each step. Nothing is merged: `/skill:rdm-land` does that when you ask for it.

**You approve the plan.** pi prints the commands and ends its reply. Run them in another terminal, or in pi with `!` in front, then tell pi to go on. If you ask for changes, pi has the plan revised and asks again. pi also asks before it records what it did about the comments of a code review.

While it waits, you can end the session. Give the same command in a new one: it finds the plan and goes on from there. With `pi -p`, each such wait ends the run.

**With `--auto`, nobody is asked.** Agents review the plan, and pi works on until the item is `reviewed` or it cannot go on:

```bash
pi -p --approve "/skill:rdm-do <roadmap> <phase> --auto"
```

**When pi cannot go on, it parks the item:** it sets it to `blocked`, with the reason. `rdm review blocked` lists what is parked. [Resuming](../specs/lane/escalation.md#resuming) says how to answer. Then start the item again with the same command.

## When a call fails

The message names the cause, and [the list of causes](../specs/lane/pi-agents.md#when-a-call-fails) explains it. A failure is never reported as a result. If a workflow failed as a whole, there is no review.

To see what an agent's process wrote to stderr, open the details of the tool call. pi keeps them in its session file. Those of a workflow are there only when the script came to its end.

If an agent [reached its time limit](../specs/lane/pi-agents.md#time-limits) though it was still at work, set a longer one.

## Cancelling

Cancel the call or end pi. That ends its agents and the commands they started.

**A process can stay** when it has left the process group of its command and its parent has ended. A daemon does that, and so does a command that was put into the background with `setsid`, `timeout` or job control. End it yourself. If pi itself is killed with `kill -9`, commands in the background may stay too.
