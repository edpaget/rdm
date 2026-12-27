# Reviewed commits are kept

| | |
|---|---|
| **Decided** | 2026-12-27 |

## Decision

A ref in the source repository [keeps the commits](../specs/review/change-reviews.md#kept-commits) of each submitted change review. The phases and tasks that land [record](../specs/review/landing.md#the-record) what was reviewed, what landed, and the review that approved it.

## Why

A rebase replaces the commits that were approved, and git deletes the old ones in time. Without them, the review after the rebase has nothing to compare with, and later nobody can say how the code that landed differs from the code that was approved.

## Rejected

- **Trailers in the commit messages.** They would publish names from a plan repo that may be private, and change the commits that were reviewed.
- **A kind of document for landings.** The items hold all of it, and are where people look.
- **Deleting the refs when a roadmap is archived.** They cost next to nothing, since most of their commits are on the main branch or share its files.

## What would reopen this

A repository where so many refs slow git down.
