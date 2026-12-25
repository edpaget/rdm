# A write is checked alone and as part of its changeset

| | |
|---|---|
| **Decided** | 2026-12-09 |
| **Original** | `git show a03a1ec6b9469e52fccfb698237fb0ce229051db:docs/extension-architecture.md` |

## Decision

An extension can check a write at two points: `pre-write`, for each document as it is written, and `validate`, once, for everything that the operation changed. A rule that concerns more than one document belongs in `validate`. [The four events](../specs/extensions/events.md#the-four-events) describes them.

## Why

A check for each document alone is not enough:

- **It sees states that never exist.** An operation that writes a phase and then the list in its roadmap is inconsistent between the two.
- **It cannot reach the extension that writes.** That one is in the middle of a call, and cannot be asked at the same time. `validate` comes after the call.
- **It costs a message for each document.**

`pre-write` stays beside it, for a cheap check of one document.

## Rejected

- **`pre-write` alone,** for the reasons above.
- **`validate` alone.** This was recommended, and is enough for every rule. Why both were kept was not recorded.

## What would reopen this

None was recorded.
