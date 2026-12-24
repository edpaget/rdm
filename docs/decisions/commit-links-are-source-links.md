# A commit is linked as `rdm:src@<sha>`

| | |
|---|---|
| **Decided** | 2026-09-26 |
| **Original** | `git show f2730d6435d294fed3e3b687a0811d55898ee49c:docs/link-grammar.md` |

## Decision

A link to a commit has the form `rdm:src@<sha>`, beside `rdm:src/<path>` for a file. There is no form `rdm:commit/<sha>`. [Links](../specs/plan-data/links.md#source-links) describes the forms.

## Why

- **No new reserved name.** A kind of link is also a name that no roadmap may have. Reserving `commit` would have made an existing roadmap of that name invalid, with every link to it. `src` was reserved already.
- **One series from coarse to fine.** A commit, a file at it, and lines of that file differ only in what follows. A link that cannot be shown exactly can fall back to a coarser one by dropping its end. With two names it would have to change its form.
- **No confusion.** Every other source link has a `/` after `src`, so `src@` cannot be taken for one.

## Rejected

- **`rdm:commit/<sha>`.** It has none of these three advantages.
- **A link to the subject of a review, `rdm:change/<sha>`.** That names a comparison and not a commit. The refusal names the two forms to use instead.
- **A branch or a tag in place of the commit.** It moves, so the link would name something else later. A link to a file can have one.

## What would reopen this

None was recorded.
