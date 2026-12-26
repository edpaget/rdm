# One review after a conflict

| | |
|---|---|
| **Decided** | 2026-12-26 |

## Decision

When a rebase with conflicts changed approved commits of a roadmap's branch, one change review that names the roadmap covers them, for all phases together. It vouches only for a commit that stands for an approved one. [Roadmap reviews](../specs/review/roadmap-reviews.md) gives the rule.

## Why

- **The question is one.** Whether the branch still does what was approved, on a main branch that has moved, is asked of the resolution as a whole. The phases were each judged before.
- **It cannot let unreviewed work in.** Each commit is held against the approvals of the phases themselves, and one that was never approved stands for nothing.

## Rejected

- **A new review for each phase.** Several reviews would read the same resolution, and a conflict often runs through commits of more than one phase.
- **No review, because each phase had one.** A resolution is new content that nobody has read.
- **Recording the tip of the branch before the rebase**, and comparing with that. It would need a step that is easily forgotten, and it would vouch for unreviewed commits that were on the branch by then.

## What would reopen this

Conflicts that are regularly too large for one review.
