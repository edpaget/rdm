# Hidden commits are answered as missing

| | |
|---|---|
| **Decided** | 2026-12-24 |
| **Original** | `git show 79e96ed868c5fcc354db26c91ade2d925479ff58:docs/rest-api.md` |

## Decision

For a client of the server, a commit of a source repository that no branch or tag leads to does not exist. Naming one gets the answer of a revision that is not there, in the same words. A client can write a revision only as a name or an id with steps back from it. [Source revisions](../specs/server/source-revisions.md) says which forms and operations that covers.

## Why

- **Such a commit was not meant to be shared.** A stash holds unfinished work, and a rebase leaves behind what somebody took back.
- **A different answer tells something.** A status for hidden commits would confirm that an id is right, and a client could then find the id piece by piece.
- **So does a search.** git finds `stash^{/text}` by what the message of a commit says. A client that can tell a match from a miss can spell out the message letter by letter. So a revision has one simple form, and its start is checked before any step from it.

A client that needs such a commit needs a branch at it. How long an answer takes is not evened out.

## Rejected

**A status of its own.** The tour once answered 409 for such a commit, and said that nothing led to it. That helps an honest client, and confirms the id to any other.

## What would reopen this

None was recorded.
