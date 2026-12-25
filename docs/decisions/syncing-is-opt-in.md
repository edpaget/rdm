# The server syncs only when its owner allows it

| | |
|---|---|
| **Decided** | 2026-12-24 |
| **Original** | `git show a03a1ec6b9469e52fccfb698237fb0ce229051db:docs/rest-api.md` |

## Decision

A request can fetch, pull or push only on a server that was started to allow it. The plan repo cannot switch it on. Adding or removing a remote, and a push that overwrites, are never served. [Syncing](../specs/server/syncing.md#switching-it-on) describes the switch.

## Why

- **It uses what belongs to the owner.** git runs over the network with the keys and passwords of the user that runs the server.
- **It reaches others.** A push sends the plans to everybody who uses the remote. A pull brings in what they wrote.
- **By default everybody may do everything.** A server without access settings asks nobody who they are.

## Rejected

None was recorded. Before this, the server refused every request of the kind.

## What would reopen this

None was recorded.
