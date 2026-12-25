# A tier stands for a model and an effort on each host

| | |
|---|---|
| **Decided** | 2026-09-23 |
| **Original** | `git show a03a1ec6b9469e52fccfb698237fb0ce229051db:docs/model-profiles.md` |

## Decision

The work of a step is sized with one of four tiers. On each host a tier stands for a model together with an effort. [Model profiles](../specs/lane/model-profiles.md#default-table) has the table.

## Why

- **Effort is a control of its own.** The next step up can be the same model at a higher effort. Tiers that name a model alone cannot say so.
- **An item says how hard it is, and not which model to take.** The rating in a phase still means something when the models are others, or when the work moves to another host.
- **Hosts have models of their own.** Each gets its own row of choices. That a tier is equally strong on two hosts is not claimed.

## Rejected

- **A model for each tier, and no effort.** This is how it was before. The older settings of that kind still work.
- **A setting for the host.** Whoever runs a step knows which host it is, and says so with an option.

## What would reopen this

None was recorded.
