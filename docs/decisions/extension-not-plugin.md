# It is called an extension

| | |
|---|---|
| **Decided** | 2026-12-09 |
| **Original** | `git show a03a1ec6b9469e52fccfb698237fb0ce229051db:docs/extension-architecture.md` |

## Decision

What adds to rdm is an **extension**. It offers **operations**, follows **events**, fills **slots** of pages, and can add **fields** to a **kind** of document. The command is `rdm ext`, and the crates are `rdm-ext-<name>`.

## Why

The usual words are taken. "Plugin" means [rdm's plugin for Claude Code](../specs/lane/distribution.md#the-plugin). "Hook" means the hooks of git, and those of Claude Code. A reader could not tell which one a sentence is about.

## Rejected

**"Plugin" and "hook".** An [authorization hook](../specs/server/authorization-hook.md) has the word all the same. It came later, and is a service that the server asks, and not a part of an extension.

## What would reopen this

None was recorded.
