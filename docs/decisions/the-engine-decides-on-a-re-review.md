# A rule decides what is reviewed again

| | |
|---|---|
| **Decided** | 2026-11-11 |
| **Original** | `git show a03a1ec6b9469e52fccfb698237fb0ce229051db:docs/workflow-schemas.md` |

## Decision

After the comments of a review were worked through, the review script itself determines whether the change needs no further review, one of the new commits, or a whole one. It goes by the earlier review and the present commit. The agent that drives the item does not choose. [Re-reviews](../specs/lane/re-reviews.md#which-review-is-needed) has the rule.

## Why

- **A whole review for each small fix does not end.** Reviewers meant for a whole item found something new in a small change each time, and each fix called for the next review.
- **A driver that may choose can also leave a review out.** It was allowed to, when the change was only documentation or names of tests. A rule gives the same answer each time.
- **When in doubt it is a whole review.** What the rule cannot place costs more, and lets nothing through.

## Rejected

- **Having the driver pick fewer reviewers.** They still read the whole change.
- **Leaving out the review, with the override of the gate.** This was the exception for small fixes. [The override is for people](the-override-is-for-people.md).

## What would reopen this

None was recorded.
