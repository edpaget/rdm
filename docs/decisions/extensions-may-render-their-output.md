# rdm prints a result, unless the extension does

| | |
|---|---|
| **Decided** | 2026-12-09 |
| **Original** | `git show a03a1ec6b9469e52fccfb698237fb0ce229051db:docs/extension-architecture.md` |

## Decision

rdm makes a table or a text out of every result, from the schema of the operation. An extension that wants another form describes or writes it, and its version is used. JSON is always the result itself. [Output](../specs/extensions/output.md) describes the ways.

## Why

- **Every operation can be used at once.** A small extension does not have to care about formats.
- **A schema does not say how something reads best.** It was tried, and does not lead to the output of rdm's own commands.

## Rejected

Either of the two alone. With the first, rdm's own commands would have become worse. With the second, an operation whose author wrote no text would have none.

## What would reopen this

None was recorded.
