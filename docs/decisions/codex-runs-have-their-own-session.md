# Each Codex run has a session of its own

| | |
|---|---|
| **Decided** | 2026-09-16 |
| **Original** | `git show a03a1ec6b9469e52fccfb698237fb0ce229051db:docs/codex-runtime.md` |

## Decision

A run of the Codex runtime makes up a session for itself, and stages and commits only what belongs to it. The session of the caller is written down and not used. [Codex runs](../specs/lane/codex-runs.md#files) says where both are recorded.

## Why

- **The caller may have staged something.** In the same session, the commit of the run would take it along.
- **A run that was cut off can be looked into.** What it staged stands under its own name, and can be finished or undone without touching other work.

[Commits cover one session's changes](commit-one-sessions-changes.md) in rdm in any case. This makes a run one of them.

## Rejected

**Writing in the session of the caller.**

## What would reopen this

None was recorded.
