# Escalation raises the effort first

| | |
|---|---|
| **Decided** | 2026-12-09 |
| **Original** | `git show a03a1ec6b9469e52fccfb698237fb0ce229051db:docs/model-profiles.md` |

## Decision

When a step escalates, its effort rises until it reaches a cap. Only then does its tier rise, and with it perhaps the model. The effort never falls on the way. [The ladder](../specs/lane/escalating-steps.md#the-ladder) shows it.

## Why

- **It is the smaller step.** The same model thinks longer about the same problem.
- **Moving up must not make a round weaker.** The next tier can have a lower effort by default than the one reached. So the higher of the two is kept.
- **The cap keeps the price in bounds.** It is `xhigh` by default, so that nothing reaches `max` unless the settings say so.

## Rejected

**The next tier at once.**

## What would reopen this

None was recorded.
