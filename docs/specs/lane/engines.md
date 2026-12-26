# Workflow scripts

rdm installs six workflow scripts, which its skills start with the `Workflow` tool of the coding agent. A script starts the agents that judge something, and returns what came of it. It runs no command and changes no file itself: it is given what it needs, and returns commands for the caller to run.

## The six

| Script | Does | Skills that start it |
|---|---|---|
| [`rdm-wf-review-refute-fix`](code-review-engine.md) | Reviews a change | `rdm-review`, [`rdm-dispatch-phase`](dispatch.md) |
| [`rdm-wf-plan-review`](plan-review-engine.md) | Reviews a roadmap, a phase, a task or a plan | `rdm-plan-review`, `rdm-dispatch-phase` |
| [`rdm-wf-estimate`](batch-engines.md#estimating-a-roadmap) | Rates how hard phases are | `rdm-estimate`, [`rdm-autopilot`](autopilot.md) |
| [`rdm-wf-backlog`](batch-engines.md#grooming-the-backlog) | Proposes how to tidy up the tasks | `rdm-backlog` |
| [`rdm-wf-document`](batch-engines.md#documenting-a-roadmap) | Drafts documentation of a finished roadmap | `rdm-document` |
| [`rdm-wf-standards-sweep`](sweep.md) | Looks for broken rules in existing code, and proposes tasks | `rdm-sweep` |

Another skill, or a person, can start them too. [Distribution](distribution.md) says which host gets which. On Codex there are no workflow scripts, and [a runtime of rdm's](codex-runtime.md) reviews and estimates instead.

## What the caller supplies

A script gets its arguments as one object. JSON text of such an object is taken as well.

The caller runs the commands for what a script has to know, and passes on their output:

| Script | Argument | From |
|---|---|---|
| `rdm-wf-review-refute-fix` | `source`, `base`, `expectedHead`, `expectedBranch` | [`rdm review source`](code-review-engine.md#arguments) |
| `rdm-wf-review-refute-fix` | `knownDeviations` | [`rdm task list`](old-violations.md#known-deviations) |
| `rdm-wf-plan-review` | `phases`, for a whole roadmap | [`rdm roadmap show`](plan-review-engine.md#arguments) |
| `rdm-wf-estimate` | `phaseList` | `rdm phase list --format json` |
| `rdm-wf-backlog` | `report` | `rdm backlog report --format json` |
| `rdm-wf-document` | `roadmapMeta` | `rdm roadmap show --format json` |
| `rdm-wf-standards-sweep` | `units`, `knownDeviations`, `source` | [Three commands](sweep.md#arguments) |

Without `phases` the document of the roadmap is reviewed alone. Without `knownDeviations` a review goes on, and a sweep does not. Without one of the others no agent is started either, and the message names the command that prints what is missing.

An agent that has to read a document gets the command for it and runs it itself. The text of a phase, a task, a plan or a diff is therefore no part of the arguments.

### Models and efforts

Both review scripts and the sweep take the [profile](model-profiles.md) of each step in two arguments:

| Arguments | Step |
|---|---|
| `findModel`, `findEffort` | `review-find` |
| `verifyModel`, `verifyEffort` | `review-verify` |
| `consolidateModel`, `consolidateEffort` | `review-consolidate` |
| `crossFindModel`, `crossFindEffort` | `review-find-cross`, for a change alone. Without the model there are [no such reviewers](review-pipeline.md#a-second-providers-reviewers) |

Each may be left out. The agent then has the model or the effort of the session.

`rdm-wf-estimate` takes the profile of the step `estimate` in `model` and `effort`, and [refuses to run](batch-engines.md#refusals) without either. The agents of `rdm-wf-backlog` and `rdm-wf-document` always have the model and effort of the session.

## The binary and the project

| Argument | Values | Without it |
|---|---|---|
| `rdmBin` | The command that starts rdm: a name or a path | `rdm`, which the shell looks up in `PATH` |
| `project` | The name of a project | rdm [finds the project](../plan-data/configuration.md) as it does elsewhere |

`rdmBin` stands for rdm in the commands that a script gives to agents or returns. A script does not look whether it exists, and cannot read an environment variable. The skills do that before: they take what follows `--rdm-bin`, else `RDM_BIN`, else `rdm`.

`project` becomes `--project <name>` in the commands that a script makes. `rdm commit` and `rdm worktree throwaway` do not know this option and go without.

## Returned commands

Commands come back as a list and once more as one text, for example in `persistCommands` and `persistScript`. The caller runs the text as it is, in one shell, and looks at the exit status. When a command fails, the rest is not run and the status is not 0. rdm's writes are staged like others, and are committed only where the commands end with `rdm commit`: those that [store a review](recorded-reviews.md#running-the-commands) do.

Some results are not for running as they are:

- What `rdm-wf-backlog` and `rdm-wf-standards-sweep` propose is for a person to choose from.
- `rdm-wf-document` returns a script that writes its draft. The skill writes the file itself instead, because a draft is text of an agent that read other people's work, and could end the script's quoted text early.

## Refused arguments

A script that refuses an argument ends with an error, or with a result that has the message in it. `<script>` in a message is `review-refute-fix`, `plan-review`, `estimate`, `backlog`, `document` or `standards-sweep`.

| Message | Cause |
|---|---|
| `<script>: rdmBin must be a string path to the rdm executable …` | `rdmBin` is something other than text |
| `<script>: project must be a plain project name matching /^[A-Za-z0-9._-]+$/ (got "<text>")` | `project` has another character, such as a space |
| `review: <argument> must be one of low, medium, high, xhigh, max (got "<text>") …` | The effort of a review step is none that Claude Code has. The review does not take place. For a sweep the message begins with `standards-sweep:` |

An argument that a script does not know is ignored without a word. So is an `rdmBin` or `project` for [a change without an item](code-review-engine.md#without-an-item), where no command is made.
