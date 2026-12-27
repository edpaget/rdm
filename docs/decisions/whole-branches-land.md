# A branch lands whole or not at all

| | |
|---|---|
| **Decided** | 2026-12-27 |

## Decision

A branch lands with all its commits, and only when approving reviews cover each of them. No part of it lands alone. With the branch of a roadmap all its `reviewed` phases land. [The landing check](../specs/review/land-check.md) gives the rule.

## Why

- **What was checked is what lands.** The project's checks run on the tip of the branch, and the main branch moves to exactly that commit.
- **Which phases are `done` needs no guess.** The phases of a roadmap share a branch, and which commit was the last of one of them cannot always be told.

The price is that an unfinished phase holds back the finished ones, as long as its commits are on the branch.

## Rejected

- **Landing the reviewed part, and leaving the rest on the branch.** The rest then has to move onto the new main branch, which rewrites commits under someone's work, and the part that lands was never the tip that anyone tested.
- **Landing the tip whatever was reviewed.** It brings commits to the main branch that nobody approved.

## What would reopen this

Phases that are parked often, so that finished work waits for them.
