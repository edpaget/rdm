# rdm is developed with its local lane

| | |
|---|---|
| **Decided** | 2026-08-03 |
| **Original** | `git show a03a1ec6b9469e52fccfb698237fb0ce229051db:docs/plugin-distribution.md` |

## Decision

Work on rdm uses the skills and scripts in this repository's `.claude/`. The plugin made from it is not installed here.

## Why

- **The rdm that is being changed has to run.** Every command here is to use the binary built from the checkout. A plugin is made for people who have no source, and looks for an installed one.
- **A change is tried where it is made.** With the plugin, a changed skill would take effect only after it was generated and installed again.
- **The scripts in `.claude/workflows/` are the source.** The shipped copies are made from them.

## Rejected

**Using the plugin like everyone else.** How it works for a user is tried with an installation in a directory of its own.

## What would reopen this

None was recorded.
