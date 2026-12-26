# Run file

`projects/<project>/runs/<id>.md` records one autonomous run: which driver worked on what, in which sessions, and when each unit of the work began and ended. `rdm run record` writes it, and the other `rdm run` commands fill it in. It has no body.

## Example

```markdown projects/demo/runs/2026-03-14-1530-e5f6.md
---
id: 2026-03-14-1530-e5f6
project: demo
driver: autopilot
roadmap: auth
session_uuid: 0f3c9a1e-1111-4222-8333-444455556666
args: auth --max 3
status: closed
started: 2026-03-14T15:30:12Z
ended: 2026-03-14T16:40:00Z
stop_reason: all phases reviewed
units:
- unit: design
  attempt: 1
  started: 2026-03-14T15:31:00Z
  ended: 2026-03-14T15:58:10Z
  outcome: rework
- unit: design
  attempt: 2
  started: 2026-03-14T15:59:02Z
  ended: 2026-03-14T16:20:44Z
  outcome: reviewed
  rounds:
  - step: implement
    model: opus
    effort: medium
    round: 0
---
```

```console
$ rdm run show 2026-03-14-1530-e5f6
# Run 2026-03-14-1530-e5f6
Driver: autopilot
Target: roadmap/auth
…
design (attempt 2)  2026-03-14T15:59:02.000Z  2026-03-14T16:20:44.000Z  reviewed  round 0 implement: opus @ medium
```

## Fields

| Field | Required | Values | Meaning |
|---|---|---|---|
| `id` | Yes | Text | The id of the run, which is the name of its file |
| `project` | Yes | Text | The slug of the project |
| `driver` | Yes | `autopilot`, `dispatch-phase` | What drove the run |
| `roadmap` | One of the two | Text | The slug of the roadmap it worked on |
| `task` | One of the two | Text | The slug of the task it worked on |
| `session_uuid` | No | Text | See [session](#session) |
| `session_uuids` | No | A list of text | See [session](#session) |
| `args` | No | Text | What the driver was started with |
| `status` | Yes | `open`, `closed`, `abandoned` | See [completeness](#completeness) |
| `started` | Yes | A time | When the run was recorded |
| `ended` | No | A time | When it was closed |
| `stop_reason` | No | Text | Why it stopped |
| `units` | No, but rdm always writes it | A list | See [units](#units) |

The roadmap or task has to exist when the run is recorded, and not later. `rdm run list --roadmap <roadmap>` or `--task <task>` finds a run by the recorded slug. `rdm search` does not search runs.

## Units

A unit is one piece of the work, in the order they were started.

| Field | Required | Values | Meaning |
|---|---|---|---|
| `unit` | Yes | Text | The name of the phase, or the slug of the task |
| `attempt` | Yes | A whole number, from 1 | Which time this run worked on that unit |
| `started` | Yes | A time | From `rdm run unit-start` |
| `ended` | No | A time | From `rdm run unit-end` |
| `outcome` | No | Text | How it ended, from `--outcome`. Any text but an empty one |
| `rounds` | No | A list | See [rounds](#rounds) |

A unit that is started again gets a new entry, with the next `attempt`. Only one unit is open at a time.

## Rounds

A round records which model did a step of the unit. `rdm run round` adds one to the open unit.

| Field | Required | Values | Meaning |
|---|---|---|---|
| `step` | Yes | A step [`rdm model resolve`](../lane/model-profiles.md#steps) knows, such as `implement` | What was done |
| `model` | Yes | Text | The model that was asked for, which may not be the one that answered |
| `effort` | Yes | `low`, `medium`, `high`, `xhigh`, `max` | The effort that was asked for |
| `round` | Yes | A whole number, from 0 | `0` for the first try of a step, more for its revisions |
| `provider` | No | Text | Who ran the model, if it was recorded |

rdm does not check that the numbers grow, and compares no rounds. In JSON every unit has `rounds`, which is empty when there are none.

## Session

| Field | Holds | Comes from |
|---|---|---|
| `session_uuid` | The session of Claude Code that recorded the run | `--session-uuid` of `rdm run record`, else `CLAUDE_CODE_SESSION_ID` |
| `session_uuids` | The sessions that the host of the run noted, in the order first seen | `--session-uuids`, else `RDM_RUN_SESSION_UUIDS`, both separated by commas |

Where Claude Code ran in a session, the id is the name of its transcript, from which [run costs](../lane/run-costs.md#what-is-counted) are counted. It is not the id of [rdm's own session](sessions.md).

Claude Code notes no sessions, so a run in it has only the first field. A run in pi, whose [extension notes them](../lane/pi.md#the-sessions-of-a-run), has only the second. A run has both when Claude Code recorded it and it went on in pi, and when Claude Code was started from a command of pi.

`rdm run record`, `unit-start`, `round`, `unit-end` and `close` each add the noted sessions that the run does not name yet. An empty id is left out. Any other is kept, and one without a transcript is [reported as not counted](../lane/roadmap-costs.md#runs-that-cannot-be-joined). When a run names no session at all, nothing of it can be counted, and `rdm run record` warns of that.

Every program that a command of pi starts inherits `RDM_RUN_SESSION_UUIDS`, but for another pi with the extension. A run of a Claude Code started there therefore names the sessions of that pi too. What they use meanwhile counts for it, unless a run that started later names them as well, and one without a transcript makes it `partial`. `env -u RDM_RUN_SESSION_UUIDS claude` starts one without them.

## Completeness

A run is `open` until `rdm run close` makes it `closed`, or `abandoned` with `--status abandoned`. It stays so from then on.

An open run, and a unit without an end, are shown as incomplete: they are still going on, or were left behind. A run can be closed while a unit is open, and the unit then stays incomplete.

## Refusals

A refused command changes nothing. A missing option or a wrong value of `--driver` exits with 2, everything below with 1.

| Message | Cause |
|---|---|
| `run '<id>' is closed …`, `run '<id>' is abandoned …` | Something is added to a run that has ended, or it is closed again |
| `run '<id>' still has unit '<unit>' (attempt <n>) open …` | A unit is started before the last one ended |
| `run '<id>' has no open unit …` | A unit is ended, or a round recorded, with none open |
| `unit '<unit>' is not part of run '<id>' …` | The unit of a task's run is another task |
| `phase not found: <phase>` | The unit of a roadmap's run is no phase of it |
| `a unit outcome cannot be empty …` | `--outcome` is empty |
| `invalid dispatch step: '<step>' …` | `--step` is not known |
| `invalid reasoning effort: '<effort>' …` | `--effort` is not known |
