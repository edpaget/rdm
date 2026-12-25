# A plan repo cannot set the editor commands

| | |
|---|---|
| **Decided** | 2026-12-24 |
| **Original** | `git show 79e96ed868c5fcc354db26c91ade2d925479ff58:docs/agent-sessions.md` |

## Decision

The commands that open and show a session in an editor are set in the user's own configuration. A plan repo that has one of them in its `rdm.toml` refuses each launch in the editor. [The commands](../specs/agents/editors.md#the-commands) says how they are written.

## Why

Such a command names a program on one person's machine, and depends on the editor that this person uses. The plan repo is shared, so no value in it is right for everyone.

The launch is refused even when the user has a command of their own. So the outcome does not depend on who runs it.

[Who may use a server](access-settings-are-the-owners.md) is likewise set by the user who runs it, and not by the plan repo. There the reason is another one, and the setting is ignored with a warning.

## Rejected

**Reading them from `rdm.toml` as other settings are.** The command of one person would then count on the machine of another.

## What would reopen this

None was recorded.
