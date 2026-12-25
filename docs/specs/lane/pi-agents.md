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

A script runs as in Claude Code. If it gives an agent an option that the extension does not know, [the call fails](#when-a-call-fails).

An answer that does not have the right form, or none at all, is asked for again. After three attempts the agent has failed.

## Roles

A call of `Agent` has to name everything: `description`, `prompt`, `cwd`, `model` and `effort`. Only `timeout_minutes` may be left out. While a role runs, pi shows how long it has been at work and what it wrote last.

## Models and efforts

A model is named `<provider>/<id>`, as `pi --list-models` and `rdm model resolve <step> --host pi` print it. The name has to be complete. If pi does not know it, the extension has pi refresh its lists once, for at most 30 seconds.

An agent of a workflow without a model or an effort has those of the session. pi lowers an effort that a model does not have. The extension [fails the call](#when-a-call-fails) instead.

A model of the provider `acp` is another coding agent, such as Claude Code. It reads the project's instruction files itself, so pi does not send them too.

## Time limits

**An agent of a workflow may run for 8 hours.** The time counts from the start of its process to its accepted answer, and not while it waits for its turn.

`RDM_PI_WORKFLOW_AGENT_TIMEOUT_MINUTES` sets another limit, in the environment in which pi starts: a number of minutes up to 35791, or `0` for none.

**A role [has no limit](../../decisions/roles-have-no-time-limit.md).** The variable does not apply to it. A call can set one with `timeout_minutes`, and does when the user asks for it.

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

## When the agent behind pi gives up

An agent behind ACP, such as Claude Code, can give up on a call of `Workflow` or `Agent`, because of its own time limit or a lost connection. pi runs the call to its end all the same. The agent gets the result when it makes the same call again:

| The same call, made again | What it gets |
|---|---|
| While the first still runs | It waits for the first, and gets its result |
| After the first ended | Its result, until that has arrived once |
| After the first failed | A new run |
| After a result that had arrived | A new run |

Two calls are the same when they are made in the same session with the same parameters, in whatever order. Another prompt or another `worktreeId` makes another call.

A result that is handed over this way has one more text at its end. It says that the result is that of an earlier call and how long ago that ended, and that nothing was started. If a call waits for a run that then fails, it gets the failure.

Such a result is kept only as long as the session is open in pi. It is not kept after the user has stopped the call, or once a model that is not behind ACP has seen it.

pi learns this from the agent's own reports of its calls, or from a turn that ends with an error. With an agent that does not report them as Claude Code does, the call [runs again](../../decisions/in-doubt-a-repeated-call-runs-again.md).

## When a call fails

A failure is never reported as a result, and a failure of the tools is told apart from a problem with the work.

**A tool failure** ends the [whole call](../../decisions/a-wrong-setting-fails-the-call.md) of `Workflow` or `Agent`, whatever other agents found, and [decides nothing about the work](../../decisions/a-tool-failure-parks-nothing.md). The text of the call begins with `Tool failure, not a result:`, names the agent, if it was one, and has the cause:

| Message | Cause |
|---|---|
| `pi ended before the agent had finished (exit code <n>) …` | Its process ended early. The end of what it wrote to stderr follows |
| `the model's reply ended with 'error': …` | What the provider of the model said, for example about a lost connection, a usage limit or a missing login |
| `it reached its time limit of <time> …` | See [Time limits](#time-limits) |
| `pi does not offer the model '<model>' …` | The name is not complete, or the provider is not signed in |
| `'<model>' cannot run at effort '<effort>' …` | The model does not have it |
| `the session has no model` | None is chosen, and the script names none |
| `pi's Workflow tool does not support the option '<option>'` | See [above](#agents-of-a-workflow) |
| `RDM_PI_WORKFLOW_AGENT_TIMEOUT_MINUTES is '<text>', which is not a number of minutes from 0 to 35791` | The setting is wrong |
| `there is no workflow '<name>' …` | pi does not get it, or there is none |
| `the directory '<dir>' does not exist` | A call of `Agent` named it |
| `the workflow '<name>' was cancelled`, `agent '<name>': cancelled` | The user stopped it, or the session ended |

Any other error of the tools counts as one too. The other agents of the workflow are stopped, and a second call starts all of them again. When the provider had a passing problem, pi has by then repeated the request, three times unless its setting `retry.maxRetries` says otherwise.

**An agent that gave nothing usable** worked to its end, but gave [no valid answer](#agents-of-a-workflow), or its last message is empty or was cut off. A script goes on, and deals with it [as in Claude Code](review-pipeline.md#when-an-agent-fails). A call of `Agent` fails, and its text does not say `Tool failure`.

**A script that cannot go on,** for example because its arguments are wrong, fails the call of `Workflow`, also without these words.

The details of the call hold the end of what each agent's process wrote to stderr, also when the call failed. [Dispatching a phase](dispatch.md#when-the-tools-fail) says what rdm's skills do then.

What an agent started ends with it, also when the call is cancelled. A process that has left the process group of its command and lost its parent stays. A daemon is one, and so can be a command that was put into the background with `setsid`, `timeout` or job control.
