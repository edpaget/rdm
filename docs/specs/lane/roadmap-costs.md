# Roadmap costs

`rdm cost report --roadmap <roadmap>` says what the agents used that worked on a roadmap, and which phase took how much. For this it brings two records together: the [runs](../plan-data/run-file.md) in the plan repo, and [the sessions](run-costs.md) that Claude Code keeps on this computer.

## Joining runs to spend

A run names its session and the time at which each phase began and ended. Here is one, for the session of the [example](README.md#the-example-plan-repo):

```markdown projects/demo/runs/2026-01-05-0959-a1b2.md
---
id: 2026-01-05-0959-a1b2
project: demo
driver: autopilot
roadmap: auth
session_uuid: 11111111-2222-4333-8444-555555555555
status: closed
started: 2026-01-05T09:59:00Z
ended: 2026-01-05T10:10:00Z
stop_reason: nothing
units:
- unit: design
  attempt: 1
  started: 2026-01-05T09:59:30Z
  ended: 2026-01-05T10:03:00Z
  outcome: reviewed
---
```

One of the two requests of that session was made while the phase was worked on, and the other after it:

```console
$ rdm cost report --roadmap auth
# Roadmap auth (project demo)

Runs: 1 (1 joined, 0 missing, 0 unjoinable; 0 open (incomplete))

## Tokens by model

model          requests  input  output  cache_write_5m  cache_write_1h  cache_read  total
claude-opus-4  2         150    50      200             0               2200        2600
total          2         150    50      200             0               2200        2600

## Buckets

bucket                   requests  input  output  cache_write_5m  cache_write_1h  cache_read  total
phases                   1         100    20      200             0               1000        1320
run overhead             1         50     30      0               0               1200        1280
unattributed (runs)      0         0      0       0               0               0           0
unattributed (sessions)  0         0      0       0               0               0           0
total                    2         150    50      200             0               2200        2600

## Phases, by total tokens

phase   attempts  wall_clock  requests  input  output  cache_write_5m  cache_write_1h  cache_read  total
design  1         3m30s       1         100    20      200             0               1000        1320
…
```

What was used is placed by time:

- **A request of the main session** goes to the phase that was open when it was made.
- **An agent** goes, with all it used, to the phase that was open when the main session started it. That is how it counts for one phase, however long it ran.
- **An agent of a workflow** goes in the same way by the time at which the workflow returned.

A run that is still open goes on until the next run in the same session, or without end. No request is counted for two phases or two runs.

## Buckets

| Bucket | Holds |
|---|---|
| `phases` | What was used while a phase was open that has ended |
| `run overhead` | What was used in the run outside every phase, such as rating the phases and asking for the next one |
| `unattributed (runs)` | What was used in the run by a workflow agent that ended in an error, or in a phase that has no recorded end |
| `unattributed (sessions)` | What has no time in the main session, so that it is not known to which run it belongs |
| Excluded | What the same sessions used outside the runs of this roadmap. It is in none of the totals |

The first four add up to the total. The parts of both unattributed ones are listed one by one.

## Phases

One line for each phase that was worked on, the most expensive first. `attempts` counts how often it was started, and `wall_clock` adds up the time it was open. Both add up over all runs of the roadmap. When a phase has an attempt without an end, the line says so: the time and the tokens of that attempt are missing in it.

## Runs that cannot be joined

| State | Meaning |
|---|---|
| `joined` | The session was found |
| `missing` | It was not. Claude Code may have deleted it, or the run took place on another computer. The report gives the reason |
| `unjoinable` | The run has no `session_uuid`, as when it was [driven from pi](../plan-data/run-file.md#session) |

A run that is `missing` or `unjoinable` adds nothing to any number, and the others are reported all the same. An open run is joined and marked `open (incomplete)`.

With `--format json` there is one object with the same parts, and with `runs`, `sessions` and `warnings`.

## Refusals

A roadmap for which no run is recorded is no error. The report says `No runs recorded for this roadmap.` and exits with 0. It says the same for a roadmap that does not exist.

| Message | Cause | Exit |
|---|---|---|
| `document is missing frontmatter delimiters (---)` | A file in `runs/` cannot be read. No report is made then | 1 |
| `project not found: <project> …` | `--project` names none | 1 |
| `the following required arguments were not provided: …` | `--roadmap` is missing | 2 |
