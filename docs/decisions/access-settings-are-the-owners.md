# The plan repo cannot set who may use the server

| | |
|---|---|
| **Decided** | 2026-12-24 |
| **Original** | `git show a03a1ec6b9469e52fccfb698237fb0ce229051db:docs/rest-api.md` |

## Decision

Who may use a server, and for what, is set by flags, variables or the configuration of the user who runs it. The plan repo's `rdm.toml` has no say. The server ignores such a setting there, and warns. [Access settings](../specs/server/access-settings.md#settings) lists the settings.

## Why

`rdm.toml` is a file of the plan repo, and a pull can change it. Whoever can push to the remote could then let themselves into a server that belongs to somebody else.

The same holds for the [names a server answers to](../specs/server/request-forgery.md#hosts), and for [syncing](syncing-is-opt-in.md).

## Rejected

**Reading them from `rdm.toml` as other settings are.** A pull could then widen access without the owner of the server noticing.

## What would reopen this

None was recorded.
