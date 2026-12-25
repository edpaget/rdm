# A second provider reviews only when asked

| | |
|---|---|
| **Decided** | 2026-12-09 |
| **Original** | `git show a03a1ec6b9469e52fccfb698237fb0ce229051db:docs/model-profiles.md` |

## Decision

A review can have further reviewers on a model of another provider. They run only when the settings name that model. [A second provider](../specs/lane/model-settings.md#a-second-provider) says how.

## Why

- **There is no model to fall back on.** The tiers of a host would give the model that the other reviewers already use, and the second look would add nothing but its price.
- **It takes an account with that provider,** and sends the code there. Both are for a person to decide.
- **The review does not depend on them.** They add findings, which are checked like any other. If one fails, nothing else changes.

## Rejected

- **A default model of another provider.**
- **Taking over what a preset says for the reviewers.** Then choosing a preset for another reason would turn the second provider on.

## What would reopen this

None was recorded.
