# When identity is uncertain, split a session rather than merge two

| | |
|---|---|
| **Decided** | 2026-08-07 |
| **Original** | `git show f2730d6435d294fed3e3b687a0811d55898ee49c:docs/scoping-model-decision.md` |

## Decision

rdm works out which session a command belongs to. When it cannot be sure, it treats the command as a session of its own, and never assigns it to a session that may be someone else's. [The shipped stopping rule](../session-identity.md#the-shipped-stopping-rule) says how this is applied.

## Why

The two possible mistakes do not cost the same:

| Mistake | Effect |
|---|---|
| Two sessions are taken for one | One session commits or discards the other's work, which is the fault that [commits for one session](commit-one-sessions-changes.md) exist to prevent |
| One session is taken for two | Work ends up in two changesets. Nothing is lost, and `rdm commit` says where the rest is |

Two choices follow from this:

- **The variable an agent's program sets comes before an inherited lease.** A lease is a file that ties a changeset to a running parent process. When a shell above two sessions held a lease, both inherited it and became one session. The variable is different for each.
- **A lease is created only for the immediate parent process,** never for one further up.

## Rejected

**Creating the lease at the nearest ancestor that is not a shell.** It would give one identity to a session whose commands each run in a new shell. But two scripts started by one agent then reach the same ancestor process, and become one session. A list of programs to pass over does not help, because it would have to name every agent, editor and terminal that can stand above a shell. macOS shows no session identifier for another process that could tell the two apart.

## What would reopen this

None was recorded. An operating system that lets any process read a reliable session identifier of another would remove the uncertainty itself.
