# An override of the gate travels with the call

| | |
|---|---|
| **Decided** | 2026-12-09 |
| **Original** | `git show a03a1ec6b9469e52fccfb698237fb0ce229051db:docs/extension-architecture.md` |

## Decision

The reason that a person gives to pass the gate for `reviewed` is an entry of the call's context, and not an input of an operation. [Entries](../specs/extensions/call-context.md#entries) describes it, and [Gate settings](../specs/review/gate-settings.md#the-override) what it does.

## Why

The gate is one extension. The status is changed by the operations of others. The gate needs two things that are no part of the change: why it should be passed over, and who says so. The context reaches every operation and every check of a call, also those that are called on the way.

## Rejected

- **An input of each operation that can change a status.** One extension would have to add an input to operations of others, and each of them would have to pass on something that it does not use.
- **Letting the gate write the reason into the document that it checks.** [A check changes nothing](a-check-changes-nothing.md).

## What would reopen this

None was recorded.
