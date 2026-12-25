# The binary and the project are arguments of a script

| | |
|---|---|
| **Decided** | 2026-08-02 |
| **Original** | `git show a03a1ec6b9469e52fccfb698237fb0ce229051db:docs/workflow-schemas.md` |

## Decision

A workflow script names no rdm binary and no project. It gets both when it is started, as `rdmBin` and `project`. [The binary and the project](../specs/lane/engines.md#the-binary-and-the-project) says what they may be.

## Why

The scripts are shipped as they stand in this repository, byte for byte. A path or a name of this project in one would run on other people's computers, where it fails or reaches the wrong plan data.

## Rejected

**Placeholders that `rdm agent-config` fills in,** as it does in skills. The file that is shipped is also the one that runs here. With a placeholder in it, it would not run.

## What would reopen this

Shipped scripts that are made by a build step, and so need not be the files that run here.
