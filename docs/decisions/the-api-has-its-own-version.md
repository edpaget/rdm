# The extension API has its own version

| | |
|---|---|
| **Decided** | 2026-12-09 |
| **Original** | `git show a03a1ec6b9469e52fccfb698237fb0ce229051db:docs/extension-architecture.md` |

## Decision

The contract between rdm and its extensions has a version that is counted apart from rdm's. An extension names the versions that it works with, and rdm refuses one that does not fit. [API versions](../specs/extensions/manifest.md#api-versions) lists them.

## Why

- **It changes only with the contract.** So a range of versions says what an extension needs, and nothing about the rest of rdm.
- **A mismatch is found before a call.** An extension that needs something newer is refused with a clear message. Otherwise it would run, and a part of it would never be asked.

What is sent between rdm and a program is the contract itself, so the two do not have versions of their own.

## Rejected

**Using the version of rdm.** The original does not weigh it, and names only the separate version.

## What would reopen this

None was recorded.
