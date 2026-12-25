# Scripts for estimates, tasks and documentation

Three of rdm's [workflow scripts](engines.md) give the same small job to several agents at once: they rate phases, look through tasks, or read what each phase of a roadmap delivered. The agents that rate have a model and an effort of their own, and the others have those of the session.

## Estimating a roadmap

`rdm-wf-estimate` has an agent rate each phase that has neither a difficulty nor a model yet. It returns the commands that store the difficulty, from which rdm gets [the tier of the model](../plan-data/phase-file.md#fields).

| Argument | Required | Meaning |
|---|---|---|
| `roadmap` | yes | The roadmap |
| `phaseList` | yes | What `rdm phase list --roadmap <roadmap> --format json` prints |
| `phase` | no | The number of a phase, to rate it alone |
| `model`, `effort` | yes | What the agents that rate run on: the [profile](model-profiles.md) that `rdm model resolve estimate --format json` prints for the host in use. They are needed also when no phase is left to rate |
| `rdmBin`, `project` | no | [As for the other scripts](engines.md#the-binary-and-the-project) |

A phase that has a rating keeps it, also when `phase` names it.

### The rating

| Field | Required | Type | Meaning |
|---|---|---|---|
| `stem` | yes | string | The file name of the phase |
| `difficulty` | yes | `trivial`, `easy`, `moderate`, `hard` | How hard it is |
| `justification` | yes | string | The reason in one line. It is returned and not stored |

### What `rdm-wf-estimate` returns

| Key | Meaning |
|---|---|
| `roadmap` | The roadmap |
| `estimated` | A list of the ratings, each with its fields and the command that stores it, as a list in `writebackCommands` and as text in `writebackScript` |
| `skipped` | The phases that had a difficulty or a model before |
| `deferred` | Those that have none and were not asked for, because `phase` named another |
| `fetchError`, `listCommand` | `true`, and the command to run, when `phaseList` is missing |

## Grooming the backlog

`rdm-wf-backlog` has an agent look at each kind of finding in the backlog report that is not empty. It proposes commands and changes nothing: a person picks what to run.

| Argument | Required | Meaning |
|---|---|---|
| `report` | yes | What `rdm backlog report --format json` prints |
| `olderThan`, `tag` | no | The `--older-than` and `--tag` for the command that the script names when `report` is missing. They do not filter a report that is there |
| `rdmBin`, `project` | no | [As for the other scripts](engines.md#the-binary-and-the-project) |

### The backlog report

The script needs the four lists, which may be empty.

| Field | Required | Type | Meaning |
|---|---|---|---|
| `stale_tasks` | yes | list of objects | Tasks that have been open for long |
| `stale_tasks[].slug` | yes | string | The task |
| `stale_tasks[].title` | yes | string | Its title |
| `stale_tasks[].status` | yes | string | Its status |
| `stale_tasks[].created` | no | string | The day it was made |
| `stale_tasks[].age_days` | no | whole number | How many days ago that was |
| `stale_tasks[].tags` | no | list of strings | Its tags |
| `duplicate_clusters` | yes | list of objects | Groups of tasks that look alike |
| `duplicate_clusters[].members` | yes | list of objects | The tasks of the group |
| `duplicate_clusters[].members[].slug` | yes | string | The task |
| `duplicate_clusters[].members[].title` | yes | string | Its title |
| `tag_clusters` | yes | list of objects | Groups of tasks with the same tag |
| `tag_clusters[].tag` | yes | string | The tag |
| `tag_clusters[].tasks` | yes | list of objects | The tasks that have it |
| `tag_clusters[].tasks[].slug` | yes | string | The task |
| `tag_clusters[].tasks[].title` | yes | string | Its title |
| `archivable_roadmaps` | yes | list of objects | Roadmaps in which nothing is left to do |
| `archivable_roadmaps[].roadmap` | yes | string | The roadmap |
| `archivable_roadmaps[].title` | yes | string | Its title |
| `archivable_roadmaps[].phase_count` | yes | whole number | How many phases it has |

### The proposals

Each agent answers with these:

| Field | Required | Type | Meaning |
|---|---|---|---|
| `proposals` | yes | list of objects | What to do. The list may be empty |
| `proposals[].command` | yes | string, not empty | The command for it |
| `proposals[].rationale` | yes | string, not empty | The reason |
| `openQuestions` | yes | list of strings | What a person has to look at first. The list may be empty, but no entry in it is |

### What `rdm-wf-backlog` returns

| Key | Meaning |
|---|---|
| `groomed` | `true` when agents have looked at the report. `false` when it was empty or missing |
| `summary` | The proposals by kind and the open questions, as Markdown for a person. A kind whose agent failed is among the questions |
| `fetchError`, `reportCommand` | `true`, and the command to run, when `report` is missing or lacks one of the lists |

## Documenting a roadmap

`rdm-wf-document` drafts a page for users about a finished roadmap. One agent for each phase reads the phase and its commit, and one more writes the page from what they say.

| Argument | Required | Meaning |
|---|---|---|
| `roadmap` | yes | The roadmap |
| `roadmapMeta` | yes | What `rdm roadmap show <roadmap> --format json` prints, with `found: true` added |
| `out` | no | The file for the page. Without it, `docs/<roadmap>.md` |
| `rdmBin`, `project` | no | [As for the other scripts](engines.md#the-binary-and-the-project) |

The agents run in the source repository. A phase whose status is not `done` stops the script, one that is `wont-fix` too.

### The roadmap

Of `roadmapMeta` the script uses these. It works with those of the phases, and starts nothing unless `found` is `true`.

| Field | Required | Type | Meaning |
|---|---|---|---|
| `found` | yes | `true` or `false` | Whether the roadmap exists |
| `slug` | yes | string | The roadmap |
| `title` | yes | string | Its title |
| `phases` | yes | list of objects | Its phases |
| `phases[].stem` | yes | string | The file name of the phase |
| `phases[].title` | yes | string | Its title |
| `phases[].status` | yes | string | Its status |

### The record of a phase

| Field | Required | Type | Meaning |
|---|---|---|---|
| `stem` | yes | string | The file name of the phase |
| `title` | yes | string | Its title |
| `shipped` | yes | string | What the phase delivered, in the agent's own words |
| `commit` | no | string | The commit that is recorded in the phase |
| `hasSha` | yes | `true` or `false` | Whether git could show that commit |
| `fallback` | yes | `true` or `false` | Whether the text of the phase was all there was to go by |
| `gitLog` | no | string | What `git log` prints for the commit |
| `gitDiffStat` | no | string | What `git diff --stat` prints for it |

When an agent fails, the last one has the text of that phase alone to go by.

### The draft

| Field | Required | Type | Meaning |
|---|---|---|---|
| `draft` | yes | string | The page, as Markdown |

### What `rdm-wf-document` returns

| Key | Meaning |
|---|---|
| `roadmap` | The roadmap |
| `aborted` | `true` when there is no draft |
| `incompletePhases` | The phases that are not `done`, when that is the reason |
| `path` | Where the page belongs |
| `draft` | The page |
| `writeCommands`, `writeScript` | Commands that write it there. [The skill does not run them](engines.md#returned-commands) |
| `fetchError` | `true` when something was missing or no draft came of it |
| `roadmapCommand` | The command to run, when `roadmapMeta` is missing or does not say `found: true` |

## Refusals

These end the script with an error, besides [those that all scripts have](engines.md#refused-arguments):

| Message | Cause |
|---|---|
| `estimate: a roadmap slug is required …` | `rdm-wf-estimate` without `roadmap` |
| `estimate: --phase must be a positive integer phase number` | `phase` is no number, or less than 1 |
| `estimate: the rater needs <arguments> …` | `model`, `effort` or both are missing, blank or not text. The message has the command that prints them |
| `estimate: effort must be one of low, medium, high, xhigh, max (got "<text>") …` | `effort` is none of these |
| `backlog: --older-than must be a non-negative integer (got "<text>")` | `olderThan` is no number of days |

These come back in a result:

| Message | Cause |
|---|---|
| ``backlog: no `report` supplied …`` | `report` is missing or lacks one of the lists. The text has the command to run |
| `Nothing to groom …` | The four lists are empty |

`rdm-wf-document` gives its reason in the log of the workflow alone. The result has `aborted`, and the keys above tell the cases apart.
