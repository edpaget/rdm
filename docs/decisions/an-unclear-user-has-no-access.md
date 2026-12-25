# A request whose user is unclear has no access

| | |
|---|---|
| **Decided** | 2026-12-24 |
| **Original** | `git show a03a1ec6b9469e52fccfb698237fb0ce229051db:docs/rest-api.md` |

## Decision

When rdm cannot read who a request is from, it refuses the request. That covers a header that is malformed or there twice, a grant without a known level, and an authorization hook that is down, slow or gives an answer that rdm does not understand. [Proxy headers](../specs/server/proxy-headers.md#refusals) and [the hook](../specs/server/authorization-hook.md#refusals) list the cases.

## Why

A mistake must not leave the server open. Whoever sets up access and misspells something should find a server that lets nobody in, and not one that lets everybody in. For the same reason the server [does not start](../specs/server/access-settings.md#refusals) with settings that do not fit together.

It has a price: while the hook is down, nobody gets in. The server prints what was wrong, so that its owner can find it.

## Rejected

**Using the part that can be read,** such as the other entries of a grant. Nobody knows what the rest was meant to say.

## What would reopen this

None was recorded.
