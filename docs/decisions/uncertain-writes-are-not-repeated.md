# An uncertain write is reported, not repeated

| | |
|---|---|
| **Decided** | 2026-09-16 |
| **Original** | `git show a03a1ec6b9469e52fccfb698237fb0ce229051db:docs/codex-runtime.md` |

## Decision

When the Codex runtime cannot tell whether a write to the plan repo worked, it stops, says so in the record of the run, and writes nothing more. It never repeats a write or continues an earlier run. [Recovery](../specs/lane/codex-runs.md#recovery) says what a person does then.

## Why

A command can do its work and lose its answer, as when the process is stopped between the two. The runtime then knows no more than that it began. To repeat the write could overwrite what someone did meanwhile, and to go on would build on something that may not be there.

What was meant is written down before each write. So a person can compare it with what the plan repo holds.

A run that only reviews writes nothing there, and can simply be started again.

## Rejected

- **Repeating the write.**
- **Taking the exit status as proof.** A commit can end well and still have left out a file that had gone. So the ratings are read back.

## What would reopen this

None was recorded.
