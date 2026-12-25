# A guessed verify command is not configured

| | |
|---|---|
| **Decided** | 2026-09-13 |
| **Original** | `git show f2730d6435d294fed3e3b687a0811d55898ee49c:docs/verify-gate.md` |

## Decision

When a project has set no [verify command](../specs/review/verify-gate.md#the-command), the agent that plans an item works one out from the project's CI configuration and documents. It writes it into the plan of that item. Neither the agent nor rdm sets `dispatch.verify`.

If there is no such command either, the item is parked. Work that could not be verified is not reported as verified.

## Why

- **A guess must not become the rule.** In the configuration it would hold for all later work, and look like a choice that someone made.
- **In the plan it is reviewed.** The plan has to be approved before the work starts, and the command with it.

## Rejected

**Having `rdm verify` look for a command.** It would run what nobody had read.

## What would reopen this

None was recorded.
