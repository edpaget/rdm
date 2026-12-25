# The server has a list of the git operations that it serves

| | |
|---|---|
| **Decided** | 2026-12-19 |
| **Original** | `git show a03a1ec6b9469e52fccfb698237fb0ce229051db:docs/rest-api.md` |

## Decision

The operations on commits, sessions and remotes of the plan repo are served over HTTP only as a list in the server says, some of them without certain inputs. One that is not on the list is refused. [Operation policy](../specs/server/operation-policy.md#the-policy) has the list.

## Why

These operations can reach beyond the client's own work. Some touch what other sessions have not committed, some finish or abort a merge that the owner is working on, and some use the owner's credentials for a remote. Which of them a client may run is a question of each one and its inputs, and not of whether it writes.

With a list, a new operation is refused until somebody has decided about it.

## Rejected

**A mark on each operation that says whether it is served.** It cannot say which inputs are refused. Operations that [act on the machine](../specs/server/operation-policy.md#local-operations) have such a mark, `local`. It says what they do, and holds for operations of extensions too.

## What would reopen this

None was recorded.
