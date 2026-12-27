# One review after a rebase

| | |
|---|---|
| **Decided** | 2026-12-27 |

## Decision

rdm does not follow commits through a rebase. The range that is about to land is reviewed once more as a whole, against what the phases that land with it claim. [Roadmap reviews](../specs/review/roadmap-reviews.md) gives the rule.

## Why

The question is whether the code that lands does what it should, on a main branch that has moved. It is asked of all the code together, and the answer can change although no line of a commit did.

The approved commits are still there to compare with, so the review does not begin from nothing.

## Rejected

- **Recognizing approved commits after the rebase,** by their patch, by making the rebase again, or by notes on the commits. Each lets some change pass unseen, or stops a commit that did not change.
- **A review for each phase.** All of them would read the same range.
- **No review after a rebase without a conflict.** The parts can fit together as text and not as a program.

## What would reopen this

Ranges that are regularly too large for one review.
