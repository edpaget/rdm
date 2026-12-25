# The kernel knows documents and links, and no feature

| | |
|---|---|
| **Decided** | 2026-12-09 |
| **Original** | `git show a03a1ec6b9469e52fccfb698237fb0ce229051db:docs/extension-architecture.md` |

## Decision

The kernel holds what every feature needs: documents and their kinds, links, tags, changesets, and reading a source repository. What a task, a status, a review or a gate is belongs to an extension. [The kernel](../specs/architecture/kernel.md#what-it-leaves-to-extensions) lists both sides.

## Why

- **Each rule has one owner.** It is reached through the operations and events of that extension, and is not spread over a shared library.
- **A new feature needs no change below it.** An extension adds kinds of document, fields, commands and pages next to those that are there.
- **A kernel tends to grow.** Whatever is hard for an extension could be "just put into the kernel". So a thing is admitted there only as a mechanism that means nothing to it. [Tags](tags-belong-to-the-kernel.md) are the one exception.

## Rejected

- **All rules in one core library,** as it was before. There was one source of truth, but only rdm itself could add to it.
- **Following links in the kernel,** to draw a graph, to order documents or to find cycles. An extension can do that with [all links at hand](edges-are-read-in-bulk.md).

## What would reopen this

None was recorded.
