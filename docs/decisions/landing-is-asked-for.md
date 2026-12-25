# Landing is asked for

| | |
|---|---|
| **Decided** | 2026-06-30 |
| **Original** | `git show f2730d6435d294fed3e3b687a0811d55898ee49c:docs/landing.md` |

## Decision

Reviewed work stays on its branch until someone asks for it to be landed. They run the skill `rdm-land`, or [land it by hand](../specs/review/landing.md#landing-by-hand). The other skills leave the main branch alone, `rdm-autopilot` among them.

## Why

Landing is the one step that changes the main branch, on which everyone builds. All before it happens on a branch, where a mistake costs little.

## Rejected

**Landing work as soon as it is `reviewed`.**

## What would reopen this

None was recorded.
