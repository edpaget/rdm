# A write over changed content is refused, by comparing the content

| | |
|---|---|
| **Decided** | 2026-08-08 |
| **Original** | `git show f2730d6435d294fed3e3b687a0811d55898ee49c:docs/lost-update-evaluation.md` |

## Decision

rdm compares contents twice, and refuses when another session has changed them:

- before it writes a file, with what the command read;
- before it commits a file, with what the session wrote. For a file the session deleted, it checks that the file is still gone.

[When a write or a commit is refused](../session-identity.md#when-a-write-or-a-commit-is-refused) describes each refusal, and [Lost-update refusals](../rest-api.md#lost-update-refusals-409-conflict) what the server answers.

## Why

Recording [which session wrote a file](commit-one-sessions-changes.md) keeps two sessions apart only while they write different files. When both change one file, the second write silently removes the first one's edit. This was reproduced, not supposed.

The comparison uses the content and not the session's identifier, so it also catches a change made by an editor, and it is not triggered by two sessions that write the same bytes.

A lock on the working tree now covers the moment between the check and the write. It does not replace the check, because a session reads a file long before it asks for the lock.

**Accepted consequence.** When a refused command is run again, it builds on the other session's edit, so a commit of that file carries both edits under one message. Who made an edit is less exact. No edit is lost.

## Rejected

- **Doing nothing.** An edit disappears without any sign.
- **Checking only at commit.** By then the first edit has already been overwritten on disk.
- **Locks instead of a check,** for the whole repo or for each item. A session that read before it took the lock is still out of date, and a lock held while a person or agent thinks needs rules for owners that have died.
- **Comparing a deleted file with the last commit.** It would refuse a session that created and deleted a file in one batch.
- **Refusing the second session until the first commits.** It could wait forever, and it makes one session's progress depend on another's.

## What would reopen this

None was recorded. The decision rests on sessions sharing one working tree.
