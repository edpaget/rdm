# Reviews store bare commit ids

| | |
|---|---|
| **Decided** | 2026-09-26 |
| **Original** | `git show f2730d6435d294fed3e3b687a0811d55898ee49c:docs/change-reviews.md` |

## Decision

A review stores the commits it names as plain ids: `head`, `base` and `applied_commit`. When rdm reads the review, it makes a [link](../specs/plan-data/links.md) of each one that is in the source repository, `rdm:src@<sha>`. [Comment targets](../specs/review/comment-targets.md) says which get one.

## Why

- **The link adds nothing.** It follows from the id and from the repository the commit is in, both of which are stored.
- **The format is a contract.** Files with ids exist, and older releases read them. A link in the same place would need a migration, and two spellings of one commit wherever they are compared.
- **Not each commit is a source commit.** A comment can be answered with a commit of the plan repo, which has no link. Deriving the link applies that rule to old reviews too.

## Rejected

**Storing the link, as `implements` does.** That one is a reference that its author chose, in a field that was new, so there was nothing to migrate.

## What would reopen this

None was recorded.
