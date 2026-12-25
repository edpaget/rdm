# A change review reads the configured source, and `link check` does not

| | |
|---|---|
| **Decided** | 2026-09-18 |
| **Original** | `git show f2730d6435d294fed3e3b687a0811d55898ee49c:docs/change-reviews.md` |

## Decision

When a command runs outside a checkout of the project's source, a change review reads the repository that `source.repo` names, if that is a local directory. `rdm link check` does not: it checks source links only in the checkout it runs in, and otherwise says that it skipped them. The two differ on purpose. [Source repository](../specs/review/source-repository.md) and [link resolution](../specs/plan-data/link-resolution.md#checking) give the rules.

## Why

- **A review pins what it reviews.** It has to name a repository or refuse, and the project names one.
- **`link check` looks for mistakes.** It must not report a link as broken, or as good, because of a repository the user is not looking at. To skip, and say so, is always safe.

## Rejected

**One rule for both.** The difference had looked like an accident, two versions of one search. But a common rule would either make reviews refuse where they need not, or take from `link check` its harmless way out.

## What would reopen this

None was recorded.
