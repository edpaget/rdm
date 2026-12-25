# All links of a project are read at once

| | |
|---|---|
| **Decided** | 2026-12-09 |
| **Original** | `git show a03a1ec6b9469e52fccfb698237fb0ce229051db:docs/extension-architecture.md` |

## Decision

The kernel gives an extension every link of a project in one answer, or those that a filter selects. Following links from document to document, ordering them and finding cycles is left to the extension. [Edges and tags](../specs/extensions/document-requests.md#edges-and-tags) describes the request.

## Why

An extension that draws the dependencies of tasks was tried with two questions only: what does this document link to, and what links to it.

- **It cannot see the whole graph.** It has to start somewhere, and never finds a group of documents that nothing known links to.
- **It is slow in a large project.** Each document costs two more requests, and one answer with everything was much faster.
- **The rest is little work.** Following, ordering and finding cycles took the extension only a few lines of code.

## Rejected

- **Only the two questions,** for the reasons above.
- **Following links in the kernel.** [The kernel knows no feature](the-kernel-knows-no-feature.md), and what a path or an order means depends on the feature.

## What would reopen this

None was recorded.
