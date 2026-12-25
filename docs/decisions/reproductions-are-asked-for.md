# A review runs code only when the caller says so

| | |
|---|---|
| **Decided** | 2026-12-23 |
| **Original** | `git show a03a1ec6b9469e52fccfb698237fb0ce229051db:docs/workflow-schemas.md` |

## Decision

A review runs the reproductions of the defects it finds only when its caller has said that the project's own people, or agents working for them, wrote every commit under review. Without that nothing is run, and a claimed defect goes to a person. [Who allows it](../specs/lane/reproductions.md#who-allows-it) lists the callers.

## Why

- **To run a reproduction is to run the change,** with the rights of the user. For code of a stranger that must not happen.
- **rdm cannot tell who wrote a change.** The names in a commit prove nothing. The caller can know.
- **To say nothing is safe.** Who forgets the setting gets a review that says why nothing was run and which setting would allow it.

The skill that drives an item always says so, since it reviews what its own agent has just written.

## Rejected

- **Running them by default.** A review of a pull request would then be enough to run its code.
- **Taking a claimed defect as true without running it.** Claims that nobody had tried cost rounds of rework, and that is what the reproductions are for.

## What would reopen this

A sandbox on every host in which foreign code can do no harm.
