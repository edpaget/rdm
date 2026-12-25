# Undeclared keys follow the declared ones

| | |
|---|---|
| **Decided** | 2026-12-10 |
| **Original** | `git show a03a1ec6b9469e52fccfb698237fb0ce229051db:docs/extension-architecture.md` |

## Decision

When rdm writes a document, entries of the frontmatter that rdm does not know come after those that it does. Among themselves they keep their order. [Where it goes](../specs/plan-data/undeclared-keys.md#where-it-goes) has the details.

## Why

- **There is no place to keep.** rdm writes its own keys in an order of its own, so a key that stood between two of them has no fixed neighbor.
- **It happens once.** The first write moves such keys. Later ones leave them where they are.
- **The order means nothing.** Whatever depends on the order of keys [deserves to break](../standards/grading.md#grade-1--frontmatter-key-order-carries-no-meaning).

## Rejected

**Keeping each key where it was.** That would be a small change to how a document is written, but nobody gains from it.

## What would reopen this

None was recorded.
