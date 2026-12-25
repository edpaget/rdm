# The plugin has only the definitions that fit everyone

| | |
|---|---|
| **Decided** | 2026-12-10 |
| **Original** | `git show a03a1ec6b9469e52fccfb698237fb0ce229051db:docs/model-profiles.md` |

## Decision

The plugin contains the agent definitions for efforts. A definition for a model that a project chose is written by `rdm agent-config claude --agents`, into the project. [Writing them](../specs/lane/agent-definitions.md#writing-them) lists the commands.

## Why

Such a definition names a model and an effort, and both come from the settings of a plan repo. The plugin is one tree for all, and knows none of them.

The command writes one for each model and effort that the settings can lead to. So it has to run again when they change, which the user is told.

## Rejected

- **Going on with another model when a definition is missing.** The work would run on a model that nobody chose. It is parked instead.
- **Asking users to rename Claude Code's own aliases.** It works, and is described, but allows four models at most and changes the main session too.

## What would reopen this

An `Agent` tool that takes any model in the call.
