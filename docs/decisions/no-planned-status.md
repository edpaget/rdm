# There is no status `planned`

| | |
|---|---|
| **Decided** | 2026-09-13 |
| **Original** | `git show f2730d6435d294fed3e3b687a0811d55898ee49c:docs/plan-review-gate-policy.md` |

## Decision

rdm has no status between `in-progress` and `reviewed` that says a phase or task has been planned. Whether it has an approved plan is read from the [plan](../specs/plan-data/plan-file.md), as with `rdm plan list --implements task/<slug>`. [Statuses](../specs/plan-data/statuses.md) lists those there are.

## Why

- **The plan says it already.** A plan is `draft`, `approved`, `changes-requested` or `superseded`, and gets that from its reviews. A status on the item would say the same a second time, and the two could disagree.
- **Nothing was missing.** Phases had been driven through planning and implementation without one, and no state came up that the statuses could not express.
- **The gate covers the risk.** Work without a plan [cannot become `reviewed`](../specs/review/reviewed-gate.md) where the gate is on.

## Rejected

**A status `planned`,** so that someone who looks at an item in progress sees whether it is being planned or built. That is a real loss, but the status of the plan tells.

## What would reopen this

None was recorded. A new status would also have to be decided for in what `rdm next` picks, and in what counts as finished.
