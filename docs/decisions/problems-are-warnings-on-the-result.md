# Problems are reported as warnings on the result

| | |
|---|---|
| **Decided** | 2026-12-13 |
| **Original** | `git show a03a1ec6b9469e52fccfb698237fb0ce229051db:docs/extension-architecture.md` |

## Decision

An operation that worked around a problem, such as a setting that it does not know, says so beside its result. The caller at the top gets all warnings once, and shows them in its own way. [Warnings](../specs/extensions/operations.md#warnings) describes them.

## Why

Some settings, such as those for models, mean something only to one extension, so only that one can notice a wrong value. It cannot print it: a command writes to the terminal, but a server answers a request, and a script reads JSON.

## Rejected

- **Letting each extension declare its part of the configuration,** for rdm to check. The shared layer would again hold the form of what one extension owns. It would also help only with settings, and not with other problems.
- **Writing to the terminal from the extension.** A client of the server would never see it.

## What would reopen this

None was recorded.
