# A commit covers only the caller's own session

| | |
|---|---|
| **Decided** | 2026-08-07 |
| **Original** | `git show f2730d6435d294fed3e3b687a0811d55898ee49c:docs/scoping-model-decision.md` |

## Decision

rdm records which session wrote each file. `rdm commit`, `rdm status` and `rdm discard` act on what the caller's own session wrote. The whole working tree takes an explicit `--all`. [What a changeset does](../session-identity.md#what-a-changeset-does-at-commit--status--discard-time) describes each command.

## Why

Several sessions, people or agents, often work in one plan repo at once, and they share one working tree. Without this, a session that commits also lands whatever another session had written and not yet committed, under the wrong message.

A session has to be recognised in a way that is the same for all its commands, different from that of any other session, and automatic. An agent that has to be told to set an identifier will sometimes not set it.

## Rejected

- **One commit for every change.** This is simpler: there is no staging area, so there is nothing to race on. It had been tried and dropped, because one piece of work becomes dozens of commits and the history cannot be read. The simplicity does not make up for that.
- **`rdm discard` for the whole tree, with a warning.** Deleting another session's files by default is the same fault as committing them, and a warning does not bring them back.
- **Taking the session from settings, as the project is.** The project comes from a flag, the environment or a configuration file. Two sessions in one repo share those settings, so they would get the same identity.

## What would reopen this

None was recorded. The decision rests on sessions sharing one working tree.
