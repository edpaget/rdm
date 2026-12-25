# References are written as full links

| | |
|---|---|
| **Decided** | 2026-12-09 |
| **Original** | `git show a03a1ec6b9469e52fccfb698237fb0ce229051db:docs/extension-architecture.md` |

## Decision

A field that names another document holds an `rdm:` link, such as `rdm:phase/auth/design`. That includes the `phases` and `dependencies` of a roadmap, which held short names before. Short names are still read, and become links when rdm next writes the document. [Reference fields](../specs/plan-data/reference-fields.md#fields) lists the fields, and those that hold plain names.

## Why

- **Links belong to the plan repo, and not to what is installed.** rdm recognizes an `rdm:` link in any field, declared or not. A short name means something only to who knows the field. If a field of an extension held one, its links would disappear from every list of backlinks when the extension is not there.
- **There is one form to read.** Short names are left as an older spelling, not as a second one that every reader has to know.

## Rejected

- **Leaving `phases` and `dependencies` as they were.** It would have spared a change of the file format. That change is why rdm [raises the minimum version](../specs/plan-data/repo-requirements.md#when-rdm-raises-it) of a plan repo.
- **No longer reading short names.** Existing plan repos have to load as they are.

## What would reopen this

None was recorded.
