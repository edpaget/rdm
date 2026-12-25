# rdm adds no trust in pi

| | |
|---|---|
| **Decided** | 2026-12-24 |
| **Original** | `git show a03a1ec6b9469e52fccfb698237fb0ce229051db:docs/pi-support.md` |

## Decision

pi loads a project's own extensions and skills only when the user trusts the directory. When rdm's extension starts an agent in another directory, it leaves that decision as the user made it. It does not declare the directory as trusted. [Trust](../specs/lane/pi-agents.md#trust) says what an agent has then.

## Why

A worktree can hold a branch by [someone who is not trusted](../standards/threat-model.md#trust-3--source-text-from-a-projects-outside-contributors-is-not-trusted). An extension in it is code, which runs as soon as an agent starts there and before the model has read a line. That a user trusts the repository does not mean that they trust every branch of it.

What is lost is small: an agent without trust still works, with rdm's own skills. A user who wants more can trust the directory that holds the worktrees.

## Rejected

**Trusting each worktree that rdm makes.** It is convenient, and right for branches of the project's own people. rdm cannot tell those from others.

## What would reopen this

None was recorded.
