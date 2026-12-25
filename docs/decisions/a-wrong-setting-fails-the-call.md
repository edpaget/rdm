# In pi a wrong setting fails the whole call

| | |
|---|---|
| **Decided** | 2026-12-24 |
| **Original** | `git show a03a1ec6b9469e52fccfb698237fb0ce229051db:docs/pi-support.md` |

## Decision

When a workflow in pi asks for a model that pi does not have, for an effort that the model does not have, or for an option that the extension does not know, the whole call fails. So it does with a wrong time limit. [When a call fails](../specs/lane/pi-agents.md#when-a-call-fails) lists the messages.

## Why

- **The script would hide it.** It is written to carry on when an agent fails. A wrong model would look like one failed reviewer among several, or like all of them at once, and nobody would look for the cause in the settings.
- **pi would hide it.** It lowers an effort that a model does not have, and takes part of a model's name for the whole. The review would run on something else than was asked for.
- **Trying again does not help.** The same setting is wrong for the next agent too.

An agent that worked to its end and gave nothing usable fails alone. [Every other failure](a-tool-failure-parks-nothing.md) ends the call too.

## Rejected

**Going on with the nearest model or effort.**

## What would reopen this

None was recorded.
