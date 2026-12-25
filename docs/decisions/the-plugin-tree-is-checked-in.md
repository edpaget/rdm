# The plugin is committed as files

| | |
|---|---|
| **Decided** | 2026-08-03 |
| **Original** | `git show a03a1ec6b9469e52fccfb698237fb0ce229051db:docs/plugin-distribution.md` |

## Decision

What `rdm agent-config claude --plugin` writes is committed in this repository, under `plugins/rdm/`. A test compares it with what the command writes now, and leaves out the version number.

## Why

Claude Code installs a plugin from a repository. It copies the files and runs no generator, so they have to be there.

**The version is left out of the comparison** because a release raises it without running the generator. If it counted, a release that left the number in the plugin as it was would fail the tests on the main branch. All else has to be equal to the byte.

The tree is written without the name of a project. With one, every skill would carry the name of rdm's own.

## Rejected

- **Generating it at each release.** Between two releases the committed tree would differ from its sources.
- **Comparing it with the version too.**

## What would reopen this

A way for Claude Code to install a plugin from a release instead of a repository.
