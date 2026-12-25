# Tags belong to the kernel

| | |
|---|---|
| **Decided** | 2026-12-09 |
| **Original** | `git show a03a1ec6b9469e52fccfb698237fb0ce229051db:docs/extension-architecture.md` |

## Decision

Every document of every kind can have `tags`. The kernel reads and writes them, and finds documents by them. No extension owns them. [Tags](../specs/plan-data/tags.md) describes them.

## Why

[The kernel knows no feature](the-kernel-knows-no-feature.md), and tags are the one exception. Nearly every extension lists documents, and wants to do so by tag. Without tags in the kernel, nearly every one would need an extension for tags.

## Rejected

- **An extension for tags.** All others would require it.
- **Fields that an extension adds to every kind.** Such a field could collide with one of any kind, also of one that is added later. So an extension adds a field to a [kind that it names](../specs/extensions/contributed-fields.md#declaring-a-field).

## What would reopen this

None was recorded.
