# A preset does not change the tier of a step

| | |
|---|---|
| **Decided** | 2026-11-11 |
| **Original** | `git show a03a1ec6b9469e52fccfb698237fb0ce229051db:docs/model-profiles.md` |

## Decision

A preset says what a tier or a step runs on, that is, its model and its effort. Which tier a step gets is worked out as without it. [Presets](../specs/lane/model-settings.md#presets) describes them.

## Why

They answer two questions. How hard a piece of work is does not depend on which models are tried today. So a run with a preset can be compared with one without: the same items are at the same tiers.

A preset also has to say only what is different. One that names a model for a step takes its effort from the tier that the item has.

## Rejected

- **A preset that sets tiers too.** Two places would decide on them.
- **Merging one with a built-in preset of the same name.** The user's replaces it whole, so that all of it can be read in one place.

## What would reopen this

None was recorded.
