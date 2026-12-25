# A plan repo without its required extension is refused

| | |
|---|---|
| **Decided** | 2026-12-09 |
| **Original** | `git show a03a1ec6b9469e52fccfb698237fb0ce229051db:docs/extension-architecture.md` |

## Decision

A plan repo can name extensions that it requires. Where one of them is missing, rdm refuses its commands on that plan repo, also those that only read. [When one is missing](../specs/extensions/required-extensions.md#when-one-is-missing) says when that is the case, and [Refusals](../specs/plan-data/repo-requirements.md#refusals) what works all the same.

## Why

An extension can be there to refuse something. If rdm went on without it, the check would be skipped, and nobody would see that. Every gate would be optional.

The commands of `rdm ext` still work, so that there is a way out.

## Rejected

- **Going on without the extension,** for the reason above.
- **Refusing less than everything.** That was recommended. Why it was not chosen was not recorded, beyond the reason above.

## What would reopen this

None was recorded.
