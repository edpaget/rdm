# The refuter is at least as strong as the implementer

| | |
|---|---|
| **Decided** | 2026-12-09 |
| **Original** | `git show a03a1ec6b9469e52fccfb698237fb0ce229051db:docs/model-profiles.md` |

## Decision

The refuter, the agent that checks what reviewers found, gets at least the tier at which the item was implemented. The option for this, `--item-tier`, can raise its tier and never lower it. [The refuter's floor](../specs/lane/model-profiles.md#the-refuters-floor) describes it.

## Why

A checker that is weaker than the author it checks makes the result worse. A paper found this (arXiv 2607.21656), and [what rdm measured](refuters-stay-on-the-strongest-model.md) points the same way.

By default the refuter is already strong enough for most items. The rule matters for one that was implemented at the highest tier, and where the settings make the refuter weaker.

**It compares tiers and not models.** A preset that names a model for one of the two steps comes after it. Who names a model means that model.

## Rejected

**Using `--tier`, the option for the tier of a step.** That sets a tier and could also lower it, against the settings.

## What would reopen this

None was recorded.
