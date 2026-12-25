# No step starts at the highest tier

| | |
|---|---|
| **Decided** | 2026-09-23 |
| **Original** | `git show a03a1ec6b9469e52fccfb698237fb0ce229051db:docs/model-profiles.md` |

## Decision

By default no step of the work, and no difficulty of a phase, leads to the tier `frontier`. Someone has to ask for it, or a step has to [escalate](../specs/lane/escalating-steps.md#the-ladder) that far. [Tiers](../specs/lane/model-profiles.md#tiers) lists the ways.

## Why

`frontier` is the strongest profile of a host, and the dearest. Whether an item is worth that is for the person to say who pays for it. A rating by an agent should not decide it unnoticed.

It exists as a tier of its own so that one can ask for it in the usual ways, without naming a model.

## Rejected

**Letting the hardest rating lead to `frontier`.** It gives `large`.

## What would reopen this

None was recorded.
