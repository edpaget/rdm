# Agent sessions are not plan data

| | |
|---|---|
| **Decided** | 2026-12-24 |
| **Original** | `git show 79e96ed868c5fcc354db26c91ade2d925479ff58:docs/agent-sessions.md` |
|  | `git show 79e96ed868c5fcc354db26c91ade2d925479ff58:docs/extension-architecture.md` |

## Decision

rdm keeps what it knows of agent sessions in the user's state directory, and not in the plan repo. A session is no kind of document. [What is recorded](../specs/agents/list.md#what-is-recorded) says where the files are and what they hold.

## Why

- **A session is on one machine.** What finds it again, such as the socket of a tmux server, means nothing on another.
- **A session is in no project.** An agent can be started in any directory, also without a plan repo.

## Rejected

**A kind of document for sessions, in the plan repo.**

## What would reopen this

None was recorded.
