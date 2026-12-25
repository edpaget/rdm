# A Codex session stays in its own window

| | |
|---|---|
| **Decided** | 2026-12-24 |
| **Original** | `git show 79e96ed868c5fcc354db26c91ade2d925479ff58:docs/agent-sessions.md` |

## Decision

rdm starts Codex with `-c desktop={}`, so that the session runs in the process of its window and not on Codex's shared server. [Ending it](../specs/agents/focus-and-stop.md#ending-it) says what follows for `rdm agent stop`.

## Why

Codex can have one shared server on a machine. While that is running, an ordinary `codex` attaches to it, and its window is only a client. `rdm agent stop` would then close the window and report that the session ended, and the agent would go on. The agent's commands would also get the `PATH` of the server, and not the one of the launch.

Codex does not attach when a setting is overridden on its command line. This override changes nothing: Codex itself does not interpret the table `desktop`, and an empty one is merged into the user's.

**Accepted consequences.**

- `codex agents` does not show such a session as a running one.
- Codex does not document this behavior. It was read in the source of 0.155.1, 0.156.0, 0.157.0 and 0.180.0. If another version puts the session on its shared server all the same, `stop` closes the window and the agent may go on.

## Rejected

**`--no-daemon`,** the option that says this outright. It exists from 0.156.0 on, and an older Codex ends at once on it.

## What would reopen this

A version of Codex that uses its shared server in spite of the override.
