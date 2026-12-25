# Work lands by fast-forward

| | |
|---|---|
| **Decided** | 2026-06-30 |
| **Original** | `git show f2730d6435d294fed3e3b687a0811d55898ee49c:docs/landing.md` |

## Decision

A branch is rebased onto the main branch, and the main branch is then moved forward to it. If that is not possible, or a check fails, the landing stops, and the main branch and the work stay as they are. [Landing](../specs/review/landing.md) gives the steps.

## Why

- **The history stays a straight line,** without merge commits.
- **What was checked is what lands.** The checks run on the rebased commits, and a fast-forward adds none.
- **A conflict needs judgment.** The one who lands the work may not know what either side meant.

## Rejected

- **A merge commit where a fast-forward fails.** It would join two states that were never checked together.
- **Forcing it,** by a forced push or a hard reset, which can lose work.
- **Landing without checks** when none can be found for the project.

## What would reopen this

None was recorded.
