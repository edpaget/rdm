# `rdm serve` stages writes, and says so on every one

| | |
|---|---|
| **Decided** | 2026-08-07 |
| **Original** | `git show f2730d6435d294fed3e3b687a0811d55898ee49c:docs/scoping-model-decision.md` |

## Decision

A write through `rdm serve` changes the files and does not commit, unless the server runs with `--autocommit`. The server says that a write is uncommitted when it starts, in its log for every write, and in a header of every response to a write. [Mutations are staged](../rest-api.md#mutations-are-staged-not-committed) describes the behavior.

## Why

**Staging** makes a server like any other session: its writes can be grouped into one commit with a message that says what they are for, and they never land another session's work.

**Saying so each time** follows from how long a server runs. A notice printed once at start has scrolled away a week later, and a client may never have seen it. Uncommitted work that nobody knows about gets lost.

## Rejected

- **Committing on every request.** The history fills with one commit for each click, and related changes cannot be grouped. It is right for a server that nobody attends, so `--autocommit` offers it.
- **Leaving the server out of the session model.** Its writes would belong to no session, so no commit would include them and no status would name them.

## What would reopen this

None was recorded. The decision rests on someone being there to commit. Where nobody is, `--autocommit` is the answer.
