# The driver of an item runs in the main session

| | |
|---|---|
| **Decided** | 2026-09-12 |
| **Original** | `git show a03a1ec6b9469e52fccfb698237fb0ce229051db:docs/workflow-schemas.md` |

## Decision

The skill that drives one phase or task is started with the `Skill` tool, in the session that called it. It is never handed to an agent started with the `Agent` tool. Only work that needs no workflow script is: planning, revising a plan, implementing and fixing. [Who does what](../specs/lane/dispatch.md#who-does-what) lists it.

## Why

The driver starts the reviews, which are workflow scripts. An agent started with the `Agent` tool has no `Workflow` tool. This was tried with two models: the tool is not in the agent's list, and searching for it finds nothing. No setting or wording changes that.

Starting the script as a skill does not help either. The agent then gets a text that tells it to use the `Workflow` tool.

**What follows from it.** The session holds the whole course of each item, and grows with every phase. Agents of its own for the four long jobs keep most of the text out of it.

## Rejected

**Dividing the driver:** an agent decides, and the main session starts the scripts for it. Each review would cost an extra exchange between the two, and the agent could not act on the result by itself.

## What would reopen this

A `Workflow` tool for agents started with `Agent`.
