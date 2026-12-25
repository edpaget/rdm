# HTML of an extension is not cleaned

| | |
|---|---|
| **Decided** | 2026-12-09 |
| **Original** | `git show a03a1ec6b9469e52fccfb698237fb0ce229051db:docs/extension-architecture.md` |

## Decision

What a trusted extension answers for a page goes into the page as it is. rdm removes no scripts and escapes nothing. [Markup and scripts](../specs/extensions/pages.md#markup-and-scripts) says what an extension has to do itself.

## Why

- **Cleaning would protect nobody.** The extension already runs as the user of the server. What it cannot do in the page, it can do on the machine.
- **Pages need scripts.** A graph that can be moved is not possible without them.

The danger is another one: a text that somebody else wrote, such as the title of a task. rdm cannot tell it from the markup of the extension. So the extension has to escape it.

## Rejected

**Letting only harmless markup through.** It looks like protection and is none.

## What would reopen this

None was recorded.
