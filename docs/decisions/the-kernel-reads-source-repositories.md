# The kernel reads source repositories, and never writes them

| | |
|---|---|
| **Decided** | 2026-12-09 |
| **Original** | `git show a03a1ec6b9469e52fccfb698237fb0ce229051db:docs/extension-architecture.md` |

## Decision

Finding a revision, reading a file at it and comparing two revisions of a project's source repository are part of the kernel. None of it changes the repository. `rdm worktree` does, and [goes past the kernel](../specs/review/worktrees.md). [The source repository](../specs/architecture/kernel.md#the-source-repository) lists what can be asked.

## Why

- **Links name source code.** A link such as `rdm:src/<path>` is of the kernel, and it can be checked only by who can read the code.
- **Reviews of a change need it.** They find the text that a comment quotes.

## Rejected

**Leaving it to an extension.** Links to code could then not be checked without it.

## What would reopen this

None was recorded.
