# Shared logic is copied into the workflow scripts

| | |
|---|---|
| **Decided** | 2026-07-17 |
| **Original** | `git show a03a1ec6b9469e52fccfb698237fb0ce229051db:docs/workflow-schemas.md` |

## Decision

Logic that several workflow scripts use is written once, as a module. A generator copies it into each script, and a test compares the copies with their source. [`GEN-1`](../standards/generated-files.md#gen-1--a-generated-file-is-never-edited-by-hand) names the commands.

The scripts begin with `rdm-wf-` and the modules do not, because a script appears in Claude Code's list of commands and a module never does.

## Why

A workflow script cannot load another file. This was tried: `import()` is refused, for a file as for a web address, `require` does not exist, and making code from text is switched off. So everything has to be in the script before it starts.

A module can be loaded in Node, which is how its logic is tested without a model.

## Rejected

- **Starting a script from another one** in order to share logic. A script may start another, which may start none, and that one level would be used up.
- **A bundler such as `esbuild`.** It does the same in general, from real imports. For a few marked blocks it is not worth a dependency on Node packages.

## What would reopen this

More modules that build on each other, or a package from outside. Then a bundler takes the generator's place.
