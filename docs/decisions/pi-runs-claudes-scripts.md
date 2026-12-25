# pi runs the same workflow scripts

| | |
|---|---|
| **Decided** | 2026-12-24 |
| **Original** | `git show a03a1ec6b9469e52fccfb698237fb0ce229051db:docs/pi-support.md` |

## Decision

In pi, reviews and estimates run the workflow scripts that Claude Code runs, unchanged. rdm gives pi an extension with a `Workflow` tool that can run them. [pi](../specs/lane/pi.md#tools) lists what it can start.

## Why

- **One review, whoever runs it.** The rules for what holds work back are in the scripts. A second version for pi would come to judge differently.
- **A script asks little of its host:** to start agents, some at the same time, and to wait for them. An extension can do that.

What a script asks for and the extension does not know [fails the call](a-wrong-setting-fails-the-call.md), so that a new option is not lost in pi without a word.

## Rejected

**Scripts of their own for pi,** for the first of these reasons.

## What would reopen this

A script that needs something pi cannot give.
