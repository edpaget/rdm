# A commit appends to a changeset's journal, and never rewrites it

| | |
|---|---|
| **Decided** | 2026-09-08 |
| **Original** | `git show f2730d6435d294fed3e3b687a0811d55898ee49c:docs/session-identity.md` |

## Decision

The journal of a session lists the files it wrote. A commit does not remove lines from it. It adds a line that says which entries are now in git. Only a clean-up rewrites a journal, and it does so under a lock that the operating system holds. [Changesets](../specs/plan-data/changesets.md) describes the result.

## Why

A commit used to read the journal, filter it and write it back. That was thought safe because one session would have one process writing. It has not: agents that run at the same time under one harness share a session. What one of them added between the reading and the writing was lost. The file was written, but no changeset claimed it. This was reproduced with 40 commands running at once.

Two processes that each add one line cannot destroy each other's. So the danger is gone, and not only less likely.

The added line repeats the whole entry and not only the path. If the same file was written again in the meantime, its entry differs and stays, so the next commit takes it in.

A clean-up has to rewrite, and cannot know that nobody is writing: a session named by a variable leaves no sign that it is running. So writers and clean-up exclude each other with a lock. The operating system releases it when its owner ends, even if it was killed, so no lock can be left behind and none has to be declared dead. A clean-up that does not get the lock leaves the journal for another time.

**Accepted consequence.** A journal grows until it is cleaned up, also when all its work is committed.

## Rejected

- **A lock around the old way of committing.** rdm's lock for that gives up after a time and goes on. That is enough only where something else catches the mistake, and here nothing did.
- **Cleaning up with each commit.** It is not worth a rewrite.

## What would reopen this

None was recorded.
