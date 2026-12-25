# A check can refuse a write, and not change it

| | |
|---|---|
| **Decided** | 2026-12-12 |
| **Original** | `git show a03a1ec6b9469e52fccfb698237fb0ce229051db:docs/extension-architecture.md` |

## Decision

An extension that is asked about a write answers yes or no. While it is asked, it can read but not write. [The answer](../specs/extensions/events.md#the-answer) describes what it can say.

## Why

- **All are asked about the same change.** What the last extension sees is what the first one saw, and what is written.
- **The one case that seemed to need more does not.** The gate for `reviewed` judges a change of status, and the reason of an override has to go into the same document. The reason now [travels with the call](an-override-travels-in-the-context.md), and the operation that sets the status writes both.

## Rejected

**Letting a check correct the write,** for example by filling in a field. An extension that wants to record something does so in an operation of its own.

## What would reopen this

None was recorded.
