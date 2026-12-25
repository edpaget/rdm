# A program is trusted by its path

| | |
|---|---|
| **Decided** | 2026-12-09 |
| **Original** | `git show a03a1ec6b9469e52fccfb698237fb0ce229051db:docs/extension-architecture.md` |

## Decision

A user trusts an extension by naming its program. rdm keeps the path, and no checksum of the content. Whatever program is at that path is the extension. [Trust](../specs/extensions/trust.md#what-a-trusted-program-can-do) says what follows from it.

## Why

- **An update needs no new trust.** The user has chosen how programs are updated, for example by a package manager, and that is enough.
- **The rights on the file are the boundary.** Who may replace the program is decided there, as for every other program that the user runs.

## Rejected

- **Trust by a checksum.** Every update would have to be trusted again.
- **Running what is found on `PATH` by its name.** Nobody would have said yes to it.
- **A path in the plan repo.** Whoever can write there could have a program run on the computers of others. So a plan repo names an extension and its version, and not a program.

## What would reopen this

None was recorded.
