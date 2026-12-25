# A document that awaits a review is not marked

| | |
|---|---|
| **Decided** | 2026-11-11 |
| **Original** | `git show f2730d6435d294fed3e3b687a0811d55898ee49c:docs/plan-review-gate-policy.md` |

## Decision

A new roadmap, phase or task gets no tag or field that says its document still needs a review. Someone reviews it when they want to, and whether it had a review is read from its [reviews](../specs/review/review-lifecycle.md), with `rdm review list --on task/<slug>`.

Before, creating an item set the tag `needs-plan-review`, and a review took it away. An item that still has the tag keeps it, as a tag like any other. The key `plan_review`, `RDM_PLAN_REVIEW` and `rdm task create --no-plan-review` have no effect.

## Why

A review leaves a record with its author, its verdict and its comments. A tag beside it says less, and can disagree with it.

## Rejected

**Removing the tag from the items that have it.** Nothing reads it, and `rdm task update <slug> --remove-tag needs-plan-review` is there for whoever minds.

## What would reopen this

None was recorded.
