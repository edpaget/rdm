# A value without a schema keeps its text

| | |
|---|---|
| **Decided** | 2026-12-09 |
| **Original** | `git show a03a1ec6b9469e52fccfb698237fb0ce229051db:docs/extension-architecture.md` |

## Decision

An entry of the frontmatter that no kind and no extension declares is kept as the text it was written in. Only a declared schema gives a value a type. [Undeclared keys](../specs/plan-data/undeclared-keys.md#what-is-kept) describes what is kept.

## Why

Other tools write into plan files, and so do newer versions of rdm. To read such a value and write it again changes it:

| In the file | After one rewrite |
|---|---|
| `1.10` | `1.1` |
| `1e3` | `1000.0` |
| `0123456` | `"0123456"` |
| `[x, y]` | A list over several lines |

The first is a different version number.

## Rejected

- **Keeping it as a value of a guessed type,** which does the above.
- **Reading each as text.** The reader refuses `1.10` where it expects a text, so the document would not load.

## What would reopen this

None was recorded.
