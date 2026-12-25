# Every operation and every kind has an address

| | |
|---|---|
| **Decided** | 2026-12-21 |
| **Original** | `git show a03a1ec6b9469e52fccfb698237fb0ce229051db:docs/extension-architecture.md` |

## Decision

Each operation has an address under `/ops`, and each kind of document one under `/projects/<project>/docs`, all of one form. [Some operations](http-serves-a-stated-list.md) are refused there. The addresses of roadmaps, tasks and reviews stay beside them. [Operations](../specs/server/operations.md#routes) and [Documents](../specs/server/documents.md#routes) list the routes.

## Why

- **An extension is reachable at once.** Its operations have an address without a route of their own, and a kind of document without a page can still be read and linked.
- **A resource cannot be made from a schema.** The schema of an operation says nothing of links between resources, or of which page belongs to a document. So the pages and their addresses are written by hand, by the extension `web`.
- **Clients that use those addresses go on working.**

## Rejected

- **Only the addresses of the resources.** What nobody wrote a route for could not be reached.
- **Only the general ones.** Existing clients would break, and the answers would lose their links.

## What would reopen this

None was recorded.
