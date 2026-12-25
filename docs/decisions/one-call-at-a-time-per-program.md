# A program gets one call at a time

| | |
|---|---|
| **Decided** | 2026-12-21 |
| **Original** | `git show a03a1ec6b9469e52fccfb698237fb0ce229051db:docs/extension-host.md` |

## Decision

Under a server, all requests share one process of an extension, and take turns. A request has the process until its call has ended, with everything that the extension asks for on the way. [Shared processes](../specs/extensions/shared-processes.md#one-call-at-a-time) describes the turns, and what happens to a request that waits too long.

## Why

The protocol has no several calls at once: messages of a call follow each other over one pipe, in both directions. A lock for each process needs nothing from the extension. A program that reads a line and answers it works under a server too.

It has a price: a slow call holds up all others that need the same extension. Calls of other extensions go on.

## Rejected

**Several calls at once over the same pipe.** The protocol does not offer it.

## What would reopen this

A later version of the protocol that lets an extension work on several requests at the same time.
