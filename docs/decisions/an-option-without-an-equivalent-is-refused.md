# An option an agent has nothing for is refused

| | |
|---|---|
| **Decided** | 2026-12-24 |
| **Original** | `git show 79e96ed868c5fcc354db26c91ade2d925479ff58:docs/agent-sessions.md` |

## Decision

When a launch asks for an option or a place that the agent has no equivalent for, rdm refuses it by name and starts nothing. It does not translate the option into something similar, and does not pick another place. [What each agent takes](../specs/agents/places.md#what-each-agent-takes) lists what is refused.

## Why

A guess could give an agent more rights than its user meant. Claude Code has permission modes. Codex has a sandbox and an approval policy, which are two settings, and no pair of them is known to equal one of the modes. pi has no permission modes at all.

**Accepted consequence.** Outside tmux, `--agent codex` alone is refused, because the place is then the background.

## Rejected

- **Mapping a mode to the nearest settings of Codex.**
- **Taking another place that the agent can run in.**

## What would reopen this

None was recorded.
