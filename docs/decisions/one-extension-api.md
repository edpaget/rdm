# Built-in extensions and programs use one API

| | |
|---|---|
| **Decided** | 2026-12-09 |
| **Original** | `git show a03a1ec6b9469e52fccfb698237fb0ce229051db:docs/extension-architecture.md` |

## Decision

A feature that is built into rdm and an extension that is its own program are written against the same contract: the same manifest, the same operations and events, and the same requests to the host. A built-in extension gets no shortcut to another one. [Extensions](../specs/extensions/README.md) has the contract, and [What a program cannot do](../specs/architecture/built-in-extensions.md#what-a-program-cannot-do) the few differences that remain.

## Why

- **The contract is tried by rdm's own features.** If they went another way, nobody would notice what a program is missing, and those who write programs would get a second-class API.
- **A working program proves something.** What one can do from outside says something about taking rdm apart only if the parts inside are held to the same rules.

## Rejected

**Typed shortcuts for the built-in ones.** They tie features together in ways that a program cannot follow.

## What would reopen this

None was recorded. A third way to run an extension, as WebAssembly, was put off. Nothing here stands in its way.
