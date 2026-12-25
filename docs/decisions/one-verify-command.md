# A project has one verify command

| | |
|---|---|
| **Decided** | 2026-08-30 |
| **Original** | `git show f2730d6435d294fed3e3b687a0811d55898ee49c:docs/verify-gate.md` |

## Decision

`dispatch.verify` holds one command. rdm runs it whole and reads its exit status. It does not split it into steps, choose among them, repeat it, or end it after a time. [Verification](../specs/review/verify-gate.md) says how it runs.

## Why

rdm is no task runner. The order of the steps, what runs in parallel, time limits and the settings of each tool have a place already: a script, `make`, `just`, `hk` or CI. rdm would do the same less well, and for each language again.

With one command, rdm needs to know nothing about a project's tools.

## Rejected

- **A list of commands, or a graph of them.**
- **Running each line of a longer value.** A value of several lines is refused, and the message says to put the steps into a script.

## What would reopen this

None was recorded.
