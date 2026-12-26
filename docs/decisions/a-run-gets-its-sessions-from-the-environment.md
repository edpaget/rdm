# A run gets its sessions from the environment

| | |
|---|---|
| **Decided** | 2026-12-26 |

## Decision

A host with several sessions for one run, such as pi, puts their ids into an environment variable. The `rdm run` commands that the skills run anyway take them from there and write them. Nothing else writes a session to a run. [Session](../specs/plan-data/run-file.md#session) says which command adds what.

## Why

- **The command names the run.** So the ids need no search for the run that is open, and two sessions at the same time cannot mix theirs.
- **The ids are written with the rest of the run.** They are in the changeset of the session that works on it, land with its commits, and cannot collide with another write.
- **It costs nothing extra.** No process is started, and there is none that could fail.

The price is that a session is in the record only from the next command on. Closing the run is always the last one, so only a run that nobody closes lacks some.

It has one more price: a Claude Code started from a command of pi [names the sessions of that pi too](../specs/plan-data/run-file.md#session). No simple rule prevents that:

- **Ignoring the variable where Claude Code sets its own** does not fit how rdm reads its input. An operation sees the values, and not where they come from.
- **Adding nothing to a run that Claude Code recorded** would hide a loss. When such a run goes on in pi, it would look as if all of it was counted.

[The same nesting](claudes-session-comes-before-pis.md) decides the changeset.

## Rejected

- **The extension runs `rdm` itself.** It would have to know the program, the plan repo, the project and the run, and would write a file that a command of the model may be writing.
- **A file that rdm reads.** The operations are also served over HTTP, where they must not read files of the machine that a request points to.

## What would reopen this

A host that runs commands without handing them its environment.
