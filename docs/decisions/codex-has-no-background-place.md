# Codex is not started in the background

| | |
|---|---|
| **Decided** | 2026-12-24 |
| **Original** | `git show 79e96ed868c5fcc354db26c91ade2d925479ff58:docs/agent-sessions.md` |

## Decision

rdm starts Codex in tmux or in an editor, and not in the background. [Places](../specs/agents/places.md#places) lists where each agent runs.

## Why

A place has to be able to start an interactive session, find it again and end it. Without a terminal, Codex has no supported way to do that from a script. This was read from the help, the documentation and the source of Codex 0.155.1, and 0.180.0 is no different.

## Rejected

Five parts of Codex come near:

| Command | Why it does not serve |
|---|---|
| `codex agents` | A screen for a person, with the sessions on Codex's shared server. It takes no prompt |
| `codex app-server daemon`, `codex remote-control` | Experimental, and they manage the shared server, not a session |
| `codex queue` | Adds a prompt to a session that exists already |
| "Run in background" inside Codex | Leaves a session on the shared server, but only by hand from its window |
| `codex exec` | Does one task without a person and ends. You cannot answer it or type to it |

## What would reopen this

A version of Codex that can start, find and end an interactive session without a terminal.
